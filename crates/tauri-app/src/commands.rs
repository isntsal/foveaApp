use crate::state::{AppSettings, AppState, save_settings};
use base64::Engine;
use core_indexer::{
    check_local_models, download_manifest_resumable, drain_pending_jobs, fetch_manifest,
    reconcile_directory_diff, start_watcher,
};
use memex_types::{
    AppStatus, AssetKind, BoardDetail, BoardNodeItem, BoardNodeLayoutUpdate, BoardSummary,
    BoardUpdatedPayload, EMBEDDING_DIM, IndexingProgress, ModelDownloadProgress, ModelSetupStatus,
    SearchFilter, SearchResponse, UnitDetail, WatchedRootInfo, WorkerRequest, WorkerResponse,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use tauri_specta::Event;

#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct IndexingProgressEvent(pub IndexingProgress);

#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct BoardUpdatedEvent(pub BoardUpdatedPayload);

#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct ModelDownloadProgressEvent(pub ModelDownloadProgress);

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(i64::MAX as u128) as i64)
}

fn slice_to_i8_vec(v: &[i8]) -> Result<[i8; EMBEDDING_DIM], String> {
    if v.len() != EMBEDDING_DIM {
        return Err(format!("expected {EMBEDDING_DIM} i8 values, got {}", v.len()));
    }
    let mut out = [0i8; EMBEDDING_DIM];
    out.copy_from_slice(v);
    Ok(out)
}

fn encode_file_url_for_pdf(abs_path: &str, page_1_indexed: i32) -> String {
    let forward = abs_path.replace('\\', "/");
    let mut encoded = String::with_capacity(forward.len() + 32);
    for b in forward.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b':' | b'-' | b'_' | b'.') {
            encoded.push(b as char);
        } else {
            use core::fmt::Write;
            let _ = write!(&mut encoded, "%{b:02X}");
        }
    }
    format!("file:///{encoded}#page={page_1_indexed}")
}

#[tauri::command]
pub fn get_app_status(state: State<'_, Arc<AppState>>) -> Result<AppStatus, String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    let watched_roots = db.list_roots_with_counts().map_err(|e| e.to_string())?;
    let (total_assets, total_units, pending_jobs) = db.stats_counts().map_err(|e| e.to_string())?;
    let shortcut = state
        .shortcut
        .lock()
        .map_err(|_| "shortcut lock poisoned".to_string())?
        .clone();
    Ok(AppStatus {
        shortcut,
        watched_roots,
        total_assets,
        total_units,
        pending_jobs,
        worker_active: false,
        using_pruned_text: state.using_pruned_text,
    })
}

#[tauri::command]
pub fn search_assets(
    state: State<'_, Arc<AppState>>,
    query: String,
    filter: SearchFilter,
    limit: u32,
) -> Result<SearchResponse, String> {
    let t0 = Instant::now();
    let trimmed = query.trim().to_string();
    let cap = (limit as usize).clamp(1, 100);

    if trimmed.is_empty() {
        let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        let hits = db.recent_units(&filter, cap).map_err(|e| e.to_string())?;
        let (_, total_units, _) = db.stats_counts().map_err(|e| e.to_string())?;
        return Ok(SearchResponse {
            hits,
            elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
            used_semantic: false,
            total_indexed_units: total_units,
        });
    }

    let cached_vec = state
        .query_cache
        .lock()
        .ok()
        .and_then(|c| c.get(&trimmed));

    let q_vec = if let Some(v) = cached_vec {
        Some(v)
    } else if state.worker_exe.exists() {
        let mut worker = state
            .worker
            .lock()
            .map_err(|_| "worker lock poisoned".to_string())?;
        match worker.send(&WorkerRequest::EmbedText {
            query: trimmed.clone(),
        }) {
            Ok(WorkerResponse::TextEmbedding { vec_int8, .. }) => {
                let arr = slice_to_i8_vec(&vec_int8)?;
                if let Ok(mut c) = state.query_cache.lock() {
                    c.insert(trimmed.clone(), arr);
                }
                Some(arr)
            }
            _ => None,
        }
    } else {
        None
    };

    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    let hits = db
        .search_hybrid(&trimmed, q_vec.as_ref(), &filter, cap)
        .map_err(|e| e.to_string())?;
    let (_, total_units, _) = db.stats_counts().map_err(|e| e.to_string())?;
    Ok(SearchResponse {
        hits,
        elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
        used_semantic: q_vec.is_some(),
        total_indexed_units: total_units,
    })
}

fn run_visual_query_from_file(
    state: &Arc<AppState>,
    temp_path: &PathBuf,
    filter: &SearchFilter,
    limit: usize,
) -> Result<SearchResponse, String> {
    let t0 = Instant::now();
    let vec_i8 = {
        let mut worker = state
            .worker
            .lock()
            .map_err(|_| "worker lock poisoned".to_string())?;
        match worker
            .send(&WorkerRequest::EmbedImage {
                path: temp_path.to_string_lossy().to_string(),
            })
            .map_err(|e| e.to_string())?
        {
            WorkerResponse::ImageEmbedding { vec_int8 } => slice_to_i8_vec(&vec_int8)?,
            _ => return Err("unexpected worker response for image query".into()),
        }
    };
    let _ = fs::remove_file(temp_path);

    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    let hits = db
        .search_hybrid("", Some(&vec_i8), filter, limit.clamp(1, 100))
        .map_err(|e| e.to_string())?;
    let (_, total_units, _) = db.stats_counts().map_err(|e| e.to_string())?;
    Ok(SearchResponse {
        hits,
        elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
        used_semantic: true,
        total_indexed_units: total_units,
    })
}

#[tauri::command]
pub fn search_by_image_bytes(
    state: State<'_, Arc<AppState>>,
    bytes_base64: String,
    filter: SearchFilter,
    limit: u32,
) -> Result<SearchResponse, String> {
    let raw = base64::engine::general_purpose::STANDARD
        .decode(bytes_base64.trim())
        .map_err(|e| format!("invalid image base64: {e}"))?;
    let tmp = state.cache_dir.join("query_paste.bin");
    fs::write(&tmp, raw).map_err(|e| e.to_string())?;
    run_visual_query_from_file(state.inner(), &tmp, &filter, limit as usize)
}

#[tauri::command]
pub fn search_by_clipboard_image(
    state: State<'_, Arc<AppState>>,
    filter: SearchFilter,
    limit: u32,
) -> Result<SearchResponse, String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    let img_data = clipboard.get_image().map_err(|e| e.to_string())?;
    let rgba = image::RgbaImage::from_raw(
        img_data.width as u32,
        img_data.height as u32,
        img_data.bytes.into_owned(),
    )
    .ok_or_else(|| "invalid clipboard image buffer".to_string())?;
    let tmp = state.cache_dir.join("query_clipboard.png");
    rgba.save(&tmp).map_err(|e| e.to_string())?;
    run_visual_query_from_file(state.inner(), &tmp, &filter, limit as usize)
}

#[tauri::command]
pub fn get_unit_detail(
    state: State<'_, Arc<AppState>>,
    unit_id: i64,
) -> Result<Option<UnitDetail>, String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    db.get_unit_detail(unit_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn copy_unit_text(state: State<'_, Arc<AppState>>, unit_id: i64) -> Result<String, String> {
    let detail = {
        let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        db.get_unit_detail(unit_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "unit not found".to_string())?
    };
    let (payload, label) = if detail.extracted_text.trim().is_empty() {
        (detail.abs_path, "Copied file path".to_string())
    } else {
        (detail.extracted_text, "Copied text".to_string())
    };
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard.set_text(payload).map_err(|e| e.to_string())?;
    Ok(label)
}

#[tauri::command]
pub fn open_unit(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    unit_id: i64,
) -> Result<(), String> {
    let detail = {
        let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        db.get_unit_detail(unit_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "unit not found".to_string())?
    };
    if detail.kind == AssetKind::Pdf {
        let url = encode_file_url_for_pdf(&detail.abs_path, detail.unit_index + 1);
        let edge_ok = Command::new("cmd")
            .args(["/C", "start", "", "msedge", &url])
            .spawn()
            .is_ok();
        if edge_ok {
            return Ok(());
        }
    }
    use tauri_plugin_opener::OpenerExt;
    app.opener()
        .open_path(&detail.abs_path, None::<&str>)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn reveal_unit(state: State<'_, Arc<AppState>>, unit_id: i64) -> Result<(), String> {
    let detail = {
        let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        db.get_unit_detail(unit_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "unit not found".to_string())?
    };
    Command::new("explorer.exe")
        .arg(format!("/select,{}", detail.abs_path))
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn spawn_background_drain(app: AppHandle, state: Arc<AppState>) {
    std::thread::spawn(move || {
        let mut last_error: Option<String> = None;
        let (queued_before, _, _) = state
            .db
            .lock()
            .ok()
            .and_then(|d| d.stats_counts().ok())
            .map(|(_, _, p)| (p, 0u64, 0u64))
            .unwrap_or((0, 0, 0));
        if queued_before == 0 {
            return;
        }
        let _ = IndexingProgressEvent(IndexingProgress {
            active: true,
            queued: queued_before,
            indexed_session: 0,
            current_file: None,
            last_error: None,
        })
        .emit(&app);

        let drain_res = (|| -> Result<u64, String> {
            let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
            let mut worker = state
                .worker
                .lock()
                .map_err(|_| "worker lock poisoned".to_string())?;
            let st = drain_pending_jobs(&db, &state.cache_dir, &mut worker, now_ms())
                .map_err(|e| e.to_string())?;
            Ok((st.images_indexed + st.pdfs_indexed + st.text_indexed) as u64)
        })();

        let indexed = match drain_res {
            Ok(n) => n,
            Err(err) => {
                last_error = Some(err);
                0
            }
        };
        let remaining = state
            .db
            .lock()
            .ok()
            .and_then(|d| d.stats_counts().ok())
            .map_or(0, |(_, _, p)| p);
        let _ = IndexingProgressEvent(IndexingProgress {
            active: false,
            queued: remaining,
            indexed_session: indexed,
            current_file: None,
            last_error,
        })
        .emit(&app);
    });
}

#[tauri::command]
pub fn add_watched_folder(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<WatchedRootInfo, String> {
    let dir = PathBuf::from(&path);
    if !dir.is_dir() {
        return Err(format!("Folder does not exist: {path}"));
    }
    let root_id = {
        let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        let id = db.register_root(&dir).map_err(|e| e.to_string())?;
        let _ = reconcile_directory_diff(&db, id, &dir, now_ms()).map_err(|e| e.to_string())?;
        id
    };

    if let Ok((debouncer, rx)) = start_watcher(&dir) {
        if let Ok(mut ws) = state.watchers.lock() {
            ws.insert(root_id, debouncer);
        }
        let app_bg = app.clone();
        let st_bg = Arc::clone(state.inner());
        let dir_bg = dir.clone();
        std::thread::spawn(move || {
            while let Ok(res) = rx.recv() {
                if let Ok(events) = res {
                    let changed = st_bg
                        .db
                        .lock()
                        .ok()
                        .and_then(|db| {
                            core_indexer::watcher::apply_debounced_events(
                                &db, root_id, &dir_bg, &events, now_ms(),
                            )
                            .ok()
                        })
                        .map_or(0, |(_, _, n)| n);
                    if changed > 0 {
                        spawn_background_drain(app_bg.clone(), Arc::clone(&st_bg));
                    }
                }
            }
        });
    }

    spawn_background_drain(app, Arc::clone(state.inner()));

    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    let info = db
        .list_roots_with_counts()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|r| r.id == root_id)
        .ok_or_else(|| "root disappeared after insert".to_string())?;
    Ok(info)
}

#[tauri::command]
pub fn remove_watched_folder(
    state: State<'_, Arc<AppState>>,
    root_id: i64,
) -> Result<(), String> {
    if let Ok(mut ws) = state.watchers.lock() {
        ws.remove(&root_id);
    }
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    db.remove_root(root_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn set_global_shortcut(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    shortcut: String,
) -> Result<String, String> {
    let cleaned = shortcut.trim().to_lowercase();
    if cleaned.is_empty() {
        return Err("Shortcut cannot be empty".into());
    }
    let old = state
        .shortcut
        .lock()
        .map_err(|_| "shortcut lock poisoned".to_string())?
        .clone();
    let _ = app.global_shortcut().unregister(old.as_str());
    app.global_shortcut()
        .register(cleaned.as_str())
        .map_err(|e| format!("Could not register shortcut '{cleaned}': {e}"))?;
    *state
        .shortcut
        .lock()
        .map_err(|_| "shortcut lock poisoned".to_string())? = cleaned.clone();
    save_settings(&state.data_dir, &AppSettings { shortcut: cleaned.clone() })?;
    Ok(cleaned)
}

#[tauri::command]
pub fn dismiss_spotlight(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("spotlight") {
        // Destroy the WebView2 window rather than hiding so Chromium frees 100% of GPU/DOM RAM in tray.
        win.close().map_err(|e| e.to_string())?;
    }
    Ok(())
}

// --- Spatial Board Commands ---

#[tauri::command]
pub fn list_boards(state: State<'_, Arc<AppState>>) -> Result<Vec<BoardSummary>, String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    let _ = db.ensure_default_board(now_ms()).map_err(|e| e.to_string())?;
    db.list_boards().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn create_board(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    name: String,
) -> Result<BoardSummary, String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    let board = db.create_board(&name, now_ms()).map_err(|e| e.to_string())?;
    drop(db);
    let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id: board.id }).emit(&app);
    Ok(board)
}

#[tauri::command]
pub fn rename_board(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    board_id: i64,
    name: String,
) -> Result<(), String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    db.rename_board(board_id, &name, now_ms())
        .map_err(|e| e.to_string())?;
    drop(db);
    let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id }).emit(&app);
    Ok(())
}

#[tauri::command]
pub fn delete_board(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    board_id: i64,
) -> Result<(), String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    db.delete_board(board_id).map_err(|e| e.to_string())?;
    let next = db.ensure_default_board(now_ms()).map_err(|e| e.to_string())?;
    drop(db);
    let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id: next.id }).emit(&app);
    Ok(())
}

#[tauri::command]
pub fn get_board_detail(
    state: State<'_, Arc<AppState>>,
    board_id: Option<i64>,
) -> Result<Option<BoardDetail>, String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    let target_id = match board_id {
        Some(id) => id,
        None => db.ensure_default_board(now_ms()).map_err(|e| e.to_string())?.id,
    };
    db.get_board_detail(target_id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn pin_unit_to_board(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    unit_id: i64,
    board_id: Option<i64>,
) -> Result<BoardNodeItem, String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    let target_id = match board_id {
        Some(id) => id,
        None => db.ensure_default_board(now_ms()).map_err(|e| e.to_string())?.id,
    };
    let node = db
        .pin_unit_to_board(target_id, unit_id, now_ms())
        .map_err(|e| e.to_string())?;
    drop(db);
    let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id: target_id }).emit(&app);
    Ok(node)
}

#[tauri::command]
pub fn populate_board_from_index(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    board_id: i64,
    limit: u32,
) -> Result<u64, String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    let inserted = db
        .populate_board_from_indexed(board_id, (limit as usize).clamp(1, 5000), now_ms())
        .map_err(|e| e.to_string())?;
    drop(db);
    let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id }).emit(&app);
    Ok(inserted as u64)
}

#[tauri::command]
pub fn update_board_nodes_layout(
    state: State<'_, Arc<AppState>>,
    board_id: i64,
    updates: Vec<BoardNodeLayoutUpdate>,
) -> Result<u64, String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    let changed = db
        .update_board_nodes_layout(board_id, &updates, now_ms())
        .map_err(|e| e.to_string())?;
    Ok(changed as u64)
}

#[tauri::command]
pub fn update_board_node_note(
    state: State<'_, Arc<AppState>>,
    node_id: i64,
    note: Option<String>,
) -> Result<(), String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    db.update_board_node_note(node_id, note.as_deref(), now_ms())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn remove_board_node(
    state: State<'_, Arc<AppState>>,
    node_id: i64,
) -> Result<(), String> {
    let db = state.db.lock().map_err(|_| "db lock poisoned".to_string())?;
    db.remove_board_node(node_id, now_ms())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_canvas(app: AppHandle, board_id: Option<i64>) -> Result<(), String> {
    crate::show_canvas(&app, board_id);
    Ok(())
}

#[tauri::command]
pub fn open_spotlight(app: AppHandle) -> Result<(), String> {
    crate::show_spotlight(&app);
    Ok(())
}

#[tauri::command]
pub fn dismiss_canvas(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("canvas") {
        // Destroy the WebView2 window so Chromium frees 100% of WebGL2/GPU VRAM in tray.
        win.close().map_err(|e| e.to_string())?;
    }
    Ok(())
}

// --- First-Run Model Setup & Resumable CDN Download ---

#[tauri::command]
pub fn get_model_status(state: State<'_, Arc<AppState>>) -> Result<ModelSetupStatus, String> {
    Ok(check_local_models(&state.models_dir, &state.manifest_url))
}

#[tauri::command]
pub fn start_model_download(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    manifest_url: Option<String>,
) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    if state.download_active.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    state.download_cancel.store(false, Ordering::Relaxed);
    let url = manifest_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| state.manifest_url.clone());
    let models_dir = state.models_dir.clone();
    let cancel = Arc::clone(&state.download_cancel);
    let st = Arc::clone(state.inner());

    std::thread::spawn(move || {
        let emit_err = |msg: String| {
            let _ = ModelDownloadProgressEvent(ModelDownloadProgress {
                active: false,
                paused: false,
                completed: false,
                current_file: None,
                current_stage: "Error".into(),
                file_bytes_done: 0,
                file_bytes_total: 0,
                total_bytes_done: 0,
                total_bytes: 0,
                verified_count: 0,
                total_count: 0,
                error: Some(msg),
            })
            .emit(&app);
        };

        match fetch_manifest(&url) {
            Ok(manifest) => {
                let res = download_manifest_resumable(&manifest, &models_dir, &cancel, |prog| {
                    let _ = ModelDownloadProgressEvent(prog).emit(&app);
                });
                if let Err(err) = res {
                    emit_err(err.to_string());
                }
            }
            Err(err) => {
                emit_err(err.to_string());
            }
        }
        st.download_active.store(false, Ordering::SeqCst);
    });
    Ok(())
}

#[tauri::command]
pub fn cancel_model_download(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    state.download_cancel.store(true, Ordering::Relaxed);
    Ok(())
}
