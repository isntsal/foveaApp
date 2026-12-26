use core_db::MemexDb;
use core_indexer::{DEFAULT_MANIFEST_URL, OcrDevice, WorkerClient, WorkerConfig, resolve_vision_model_path};
use notify_debouncer_full::{Debouncer, RecommendedCache};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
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
    map: HashMap<String, [i8; 768]>,
    order: VecDeque<String>,
}

impl QueryVecCache {
    pub fn new() -> Self {
        Self {
            map: HashMap::with_capacity(MAX_QUERY_CACHE),
            order: VecDeque::with_capacity(MAX_QUERY_CACHE),
        }
    }

    pub fn get(&self, key: &str) -> Option<[i8; 768]> {
        self.map.get(key).copied()
    }

    pub fn insert(&mut self, key: String, vec: [i8; 768]) {
        if let std::collections::hash_map::Entry::Occupied(mut e) = self.map.entry(key.clone()) {
            e.insert(vec);
            return;
        }
        if self.order.len() >= MAX_QUERY_CACHE
            && let Some(old) = self.order.pop_front()
        {
            self.map.remove(&old);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, vec);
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
    pub models_dir: PathBuf,
    pub manifest_url: String,
    pub pdfium_dll: PathBuf,
    pub worker_exe: PathBuf,
    pub using_pruned_text: bool,
    pub db: Mutex<MemexDb>,
    pub worker: Mutex<WorkerClient>,
    pub query_cache: Mutex<QueryVecCache>,
    pub watchers: Mutex<HashMap<i64, Debouncer<notify::RecommendedWatcher, RecommendedCache>>>,
    pub shortcut: Mutex<String>,
    pub exiting: AtomicBool,
    pub download_active: AtomicBool,
    pub download_cancel: Arc<AtomicBool>,
    pub thumb_semaphore: Arc<Semaphore>,
}

fn is_dev_target_binary() -> bool {
    std::env::current_exe()
        .ok()
        .is_some_and(|p| p.to_string_lossy().to_ascii_lowercase().contains(r"\target\"))
}

fn env_path_pair(primary: &str, legacy: &str) -> Option<PathBuf> {
    std::env::var(primary)
        .or_else(|_| std::env::var(legacy))
        .ok()
        .map(PathBuf::from)
}

fn default_worker_exe() -> PathBuf {
    if let Some(p) = env_path_pair("FOVEA_WORKER_EXE", "MEMEX_WORKER_EXE")
        && p.exists()
    {
        return p;
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join("memex-worker.exe");
        if sibling.exists() {
            return sibling;
        }
        let res = dir.join("resources").join("memex-worker.exe");
        if res.exists() {
            return res;
        }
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
    {
        let sibling = dir.join("pdfium.dll");
        if sibling.exists() {
            return sibling;
        }
        let res = dir.join("resources").join("pdfium.dll");
        if res.exists() {
            return res;
        }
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
        let models_dir = env_path_pair("FOVEA_MODELS_DIR", "MEMEX_MODELS_DIR").unwrap_or_else(|| {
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

        let pruned_model = models_dir.join("text_model_pruned_int8.onnx");
        let pruned_tok = models_dir.join("tokenizer_pruned.json");
        let using_pruned_text = pruned_model.exists() && pruned_tok.exists();
        let vision_model = resolve_vision_model_path(&models_dir);

        let worker = WorkerClient::new(WorkerConfig {
            worker_exe: worker_exe.clone(),
            models_dir: models_dir.clone(),
            pdfium_dll: pdfium_dll.clone(),
            idle_timeout_secs: 60,
            ocr_device: OcrDevice::Cpu,
            text_model: using_pruned_text.then_some(pruned_model),
            tokenizer: using_pruned_text.then_some(pruned_tok),
            vision_model,
        });

        Ok(Self {
            data_dir,
            cache_dir,
            models_dir,
            manifest_url,
            pdfium_dll,
            worker_exe,
            using_pruned_text,
            db: Mutex::new(db),
            worker: Mutex::new(worker),
            query_cache: Mutex::new(QueryVecCache::new()),
            watchers: Mutex::new(HashMap::new()),
            shortcut: Mutex::new(settings.shortcut),
            exiting: AtomicBool::new(false),
            download_active: AtomicBool::new(false),
            download_cancel: Arc::new(AtomicBool::new(false)),
            thumb_semaphore: Arc::new(Semaphore::new(crate::thumb_protocol::MAX_CONCURRENT_THUMBS)),
        })
    }
}
