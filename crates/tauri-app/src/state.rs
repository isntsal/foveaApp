use core_db::MemexDb;
use core_indexer::{
    DEFAULT_MANIFEST_URL, OcrDevice, WorkerClient, WorkerConfig, resolve_vision_model_path,
};
use notify_debouncer_full::{Debouncer, RecommendedCache};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::Semaphore;

pub const DEFAULT_SHORTCUT: &str = "alt+space";
const MAX_QUERY_CACHE: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub shortcut: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            shortcut: DEFAULT_SHORTCUT.to_string(),
        }
    }
}

pub struct QueryVecCache {
    map: HashMap<String, ([i8; 768], Option<u32>)>,
    order: VecDeque<String>,
}

impl QueryVecCache {
    pub fn new() -> Self {
        Self {
            map: HashMap::with_capacity(MAX_QUERY_CACHE),
            order: VecDeque::with_capacity(MAX_QUERY_CACHE),
        }
    }

    fn touch(&mut self, key: &str) {
        if let Some(pos) = self.order.iter().position(|k| k == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.to_string());
    }

    pub fn get(&mut self, key: &str) -> Option<([i8; 768], Option<u32>)> {
        let entry = self.map.get(key).copied()?;
        self.touch(key);
        Some(entry)
    }

    pub fn insert(&mut self, key: String, vec: [i8; 768], query_tokens: Option<u32>) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.map.entry(key.clone()) {
            e.insert((vec, query_tokens));
            self.touch(&key);
            return;
        }
        if self.order.len() >= MAX_QUERY_CACHE
            && let Some(old) = self.order.pop_front()
        {
            self.map.remove(&old);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, (vec, query_tokens));
    }

    pub fn clear(&mut self) {
        self.map.clear();
        self.order.clear();
    }
}

impl Default for QueryVecCache {
    fn default() -> Self {
        Self::new()
    }
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub clips_dir: PathBuf,
    pub models_dir: PathBuf,
    pub manifest_url: String,
    pub pdfium_dll: PathBuf,
    pub worker_exe: PathBuf,
    pub using_pruned_text: AtomicBool,
    pub db: Mutex<MemexDb>,
    pub worker: Mutex<WorkerClient>,
    pub query_worker: Mutex<WorkerClient>,
    pub query_cache: Mutex<QueryVecCache>,
    pub watchers: Mutex<HashMap<i64, Debouncer<notify::RecommendedWatcher, RecommendedCache>>>,
    pub pending_board_pins: Mutex<HashMap<i64, Vec<i64>>>,
    pub window_create_lock: Mutex<()>,
    pub shortcut: Mutex<String>,
    pub exiting: AtomicBool,
    pub drain_running: AtomicBool,
    pub drain_dirty: AtomicBool,
    pub download_active: AtomicBool,
    pub download_cancel: Arc<AtomicBool>,
    pub thumb_semaphore: Arc<Semaphore>,
}

fn is_dev_target_binary() -> bool {
    std::env::current_exe().ok().is_some_and(|p| {
        p.to_string_lossy()
            .to_ascii_lowercase()
            .contains(r"\target\")
    })
}

fn env_path_pair(primary: &str, legacy: &str) -> Option<PathBuf> {
    std::env::var(primary)
        .or_else(|_| std::env::var(legacy))
        .ok()
        .map(PathBuf::from)
}

fn resolve_bundled_path(exe_dir: &Path, filename: &str) -> Option<PathBuf> {
    let sibling = exe_dir.join(filename);
    if sibling.exists() {
        return Some(sibling);
    }
    let res = exe_dir.join("resources").join(filename);
    if res.exists() {
        return Some(res);
    }
    None
}

fn default_worker_exe() -> PathBuf {
    if let Some(p) = env_path_pair("FOVEA_WORKER_EXE", "MEMEX_WORKER_EXE")
        && p.exists()
    {
        return p;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && let Some(found) = resolve_bundled_path(dir, "memex-worker.exe")
    {
        return found;
    }
    local_dev_root()
        .join("target")
        .join("release")
        .join("memex-worker.exe")
}

fn default_pdfium_dll() -> PathBuf {
    if let Some(p) = env_path_pair("FOVEA_PDFIUM_DLL", "MEMEX_PDFIUM_DLL")
        && p.exists()
    {
        return p;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && let Some(found) = resolve_bundled_path(dir, "pdfium.dll")
    {
        return found;
    }
    local_dev_root().join("bin").join("pdfium.dll")
}

fn local_dev_root() -> PathBuf {
    if let Ok(custom) = std::env::var("FOVEA_DEV_DIR") {
        return PathBuf::from(custom);
    }
    std::env::var("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join("memex-dev"))
        .unwrap_or_else(|_| std::env::temp_dir().join("memex-dev"))
}

fn local_appdata_fovea(sub: &str) -> PathBuf {
    std::env::var("LOCALAPPDATA")
        .map(|base| PathBuf::from(base).join("Fovea").join(sub))
        .unwrap_or_else(|_| std::env::temp_dir().join("Fovea").join(sub))
}

fn load_settings(data_dir: &Path) -> AppSettings {
    let p = data_dir.join("settings.json");
    fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(data_dir: &Path, settings: &AppSettings) -> Result<(), String> {
    fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    fs::write(data_dir.join("settings.json"), json).map_err(|e| e.to_string())
}

fn build_worker_config(
    worker_exe: &Path,
    models_dir: &Path,
    pdfium_dll: &Path,
) -> (WorkerConfig, bool) {
    let pruned_model = models_dir.join("text_model_pruned_int8.onnx");
    let pruned_tok = models_dir.join("tokenizer_pruned.json");
    let using_pruned_text = pruned_model.is_file() && pruned_tok.is_file();
    let vision_model = resolve_vision_model_path(models_dir);

    let cfg = WorkerConfig {
        worker_exe: worker_exe.to_path_buf(),
        models_dir: models_dir.to_path_buf(),
        pdfium_dll: pdfium_dll.to_path_buf(),
        idle_timeout_secs: 60,
        ocr_device: OcrDevice::Cpu,
        text_model: using_pruned_text.then_some(pruned_model),
        tokenizer: using_pruned_text.then_some(pruned_tok),
        vision_model,
    };
    (cfg, using_pruned_text)
}

impl AppState {
    pub fn initialize() -> Result<Self, String> {
        let dev_mode = is_dev_target_binary();
        let data_dir = env_path_pair("FOVEA_DATA_DIR", "MEMEX_DATA_DIR").unwrap_or_else(|| {
            let dev_dir = local_dev_root().join("app_data");
            if dev_mode && dev_dir.exists() {
                dev_dir
            } else {
                local_appdata_fovea("data")
            }
        });
        let cache_dir = data_dir.join("cache");
        let clips_dir = data_dir.join("clips");
        let models_dir =
            env_path_pair("FOVEA_MODELS_DIR", "MEMEX_MODELS_DIR").unwrap_or_else(|| {
                let dev_models = local_dev_root().join("models");
                if dev_mode && dev_models.exists() {
                    dev_models
                } else {
                    local_appdata_fovea("models")
                }
            });
        let manifest_url = std::env::var("FOVEA_MANIFEST_URL")
            .unwrap_or_else(|_| DEFAULT_MANIFEST_URL.to_string());
        let pdfium_dll = default_pdfium_dll();
        let worker_exe = default_worker_exe();

        fs::create_dir_all(&cache_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&models_dir).map_err(|e| e.to_string())?;
        let db = MemexDb::open(&data_dir).map_err(|e| e.to_string())?;
        let settings = load_settings(&data_dir);

        let (worker_cfg, using_pruned_text) =
            build_worker_config(&worker_exe, &models_dir, &pdfium_dll);
        let worker = WorkerClient::new(worker_cfg.clone());
        let query_worker = WorkerClient::new(worker_cfg);

        Ok(Self {
            data_dir,
            cache_dir,
            clips_dir,
            models_dir,
            manifest_url,
            pdfium_dll,
            worker_exe,
            using_pruned_text: AtomicBool::new(using_pruned_text),
            db: Mutex::new(db),
            worker: Mutex::new(worker),
            query_worker: Mutex::new(query_worker),
            query_cache: Mutex::new(QueryVecCache::new()),
            watchers: Mutex::new(HashMap::new()),
            pending_board_pins: Mutex::new(HashMap::new()),
            window_create_lock: Mutex::new(()),
            shortcut: Mutex::new(settings.shortcut),
            exiting: AtomicBool::new(false),
            drain_running: AtomicBool::new(false),
            drain_dirty: AtomicBool::new(false),
            download_active: AtomicBool::new(false),
            download_cancel: Arc::new(AtomicBool::new(false)),
            thumb_semaphore: Arc::new(Semaphore::new(crate::thumb_protocol::MAX_CONCURRENT_THUMBS)),
        })
    }

    /// Re-evaluates downloaded model files in `models_dir` and updates `WorkerClient`
    /// so first-run downloads work immediately without restarting Fovea.
    /// Uses `try_lock()` so read-only startup checks (`get_model_status`) NEVER block
    /// UI mounting while a background indexing job is using the worker.
    pub fn refresh_model_config(&self) {
        let (cfg, using_pruned_text) =
            build_worker_config(&self.worker_exe, &self.models_dir, &self.pdfium_dll);
        self.using_pruned_text
            .store(using_pruned_text, Ordering::Relaxed);
        let mut changed = false;
        if let Ok(mut w) = self.worker.try_lock() {
            changed |= w.update_config(cfg.clone());
        }
        if let Ok(mut qw) = self.query_worker.try_lock() {
            changed |= qw.update_config(cfg);
        }
        if changed && let Ok(mut cache) = self.query_cache.try_lock() {
            cache.clear();
        }
    }

    pub fn queue_board_pin(&self, asset_id: i64, board_id: i64) {
        if let Ok(mut pins) = self.pending_board_pins.lock() {
            let entry = pins.entry(asset_id).or_default();
            if !entry.contains(&board_id) {
                entry.push(board_id);
            }
        }
    }

    pub fn take_board_pins(&self, asset_id: i64) -> Vec<i64> {
        self.pending_board_pins
            .lock()
            .ok()
            .and_then(|mut pins| pins.remove(&asset_id))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_vec_cache_evicts_least_recently_used_and_clears() {
        let mut cache = QueryVecCache::new();
        for i in 0..MAX_QUERY_CACHE {
            let mut v = [0i8; 768];
            v[0] = i as i8;
            cache.insert(format!("q{i}"), v, Some(1));
        }
        // Touch q0 so q1 becomes the least recently used entry.
        assert_eq!(cache.get("q0").unwrap().0[0], 0);
        assert_eq!(cache.get("q0").unwrap().1, Some(1));
        cache.insert("new".into(), [99i8; 768], Some(2));
        assert!(cache.get("q0").is_some());
        assert!(cache.get("q1").is_none());
        assert!(cache.get("new").is_some());

        cache.clear();
        assert!(cache.get("q0").is_none());
    }

    #[test]
    fn resolve_bundled_path_prefers_sibling_then_resources() {
        let base = std::env::temp_dir().join(format!(
            "fovea_bundle_resolve_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let res_dir = base.join("resources");
        fs::create_dir_all(&res_dir).unwrap();

        assert!(resolve_bundled_path(&base, "pdfium.dll").is_none());

        let in_res = res_dir.join("pdfium.dll");
        fs::write(&in_res, b"res").unwrap();
        assert_eq!(resolve_bundled_path(&base, "pdfium.dll"), Some(in_res));

        let sibling = base.join("pdfium.dll");
        fs::write(&sibling, b"sib").unwrap();
        assert_eq!(resolve_bundled_path(&base, "pdfium.dll"), Some(sibling));

        let _ = fs::remove_dir_all(&base);
    }
}
