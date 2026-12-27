use crate::clipboard::{
    has_clipboard_bitmap, read_clipboard_files, save_image_bytes_or_clipboard_png,
};
use crate::state::{AppSettings, AppState, save_settings};
use base64::Engine;
use core_db::ReconcileOutcome;
use core_indexer::{
    BOUNDED_BATCH_CAPACITY, check_local_models, classify_kind, collect_supported_files_in_dir,
    commit_processed_job, download_manifest_resumable, execute_job, fetch_manifest,
    prune_orphan_thumbnails, reconcile_single_file, start_watcher,
};
use memex_types::{
    AppStatus, AssetKind, BoardDetail, BoardNodeItem, BoardNodeLayoutUpdate, BoardSummary,
    BoardUpdatedPayload, ClipboardInspection, EMBEDDING_DIM, ImportPathsResult, IndexingProgress,
    ModelDownloadProgress, ModelSetupStatus, SearchFilter, SearchResponse, UnitDetail,
    WatchedRootInfo, WorkerRequest, WorkerResponse,
};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::GlobalShortcutExt;
use tauri_specta::Event;

#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct IndexingProgressEvent(pub IndexingProgress);

#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct BoardUpdatedEvent(pub BoardUpdatedPayload);

#[derive(Debug, Clone, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct ModelDownloadProgressEvent(pub ModelDownloadProgress);

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis().min(i64::MAX as u128) as i64)
}

const MAX_PREVIEW_EXCERPT_CHARS: usize = 16_384;
const MAX_COPY_TEXT_BYTES: usize = 2 * 1024 * 1024;

fn truncate_preview_chars(text: &mut String) {
    if let Some((byte_idx, _)) = text.char_indices().nth(MAX_PREVIEW_EXCERPT_CHARS) {
        text.truncate(byte_idx);
        text.push_str("\n\n[… truncated in preview]");
    }
}

fn floor_utf8_boundary(s: &str, max_bytes: usize) -> usize {
    if max_bytes >= s.len() {
        return s.len();
    }
    let mut idx = max_bytes;
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
}

fn slice_to_i8_vec(v: &[i8]) -> Result<[i8; EMBEDDING_DIM], String> {
    if v.len() != EMBEDDING_DIM {
        return Err(format!(
            "expected {EMBEDDING_DIM} i8 values, got {}",
            v.len()
        ));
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

fn file_display_name(rel_path: &str) -> String {
    rel_path
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(rel_path)
        .to_string()
}

/// Runs a blocking closure on Tokio's blocking pool so Tauri commands never stall
/// the Windows Win32 / WebView2 main UI thread.
async fn run_blocking<T, F>(f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| format!("background task failed: {e}"))?
}

fn run_visual_query_from_file(
    state: &Arc<AppState>,
    image_path: &Path,
    delete_after: bool,
    filter: &SearchFilter,
    limit: usize,
) -> Result<SearchResponse, String> {
    let t0 = Instant::now();
    state.refresh_model_config();
    let embed_res = {
        let mut worker = state
            .worker
            .lock()
            .map_err(|_| "worker lock poisoned".to_string())?;
        worker
            .send(&WorkerRequest::EmbedImage {
                path: image_path.to_string_lossy().to_string(),
            })
            .map_err(|e| e.to_string())
    };
    if delete_after {
        let _ = fs::remove_file(image_path);
    }
    let vec_i8 = match embed_res? {
        WorkerResponse::ImageEmbedding { vec_int8 } => slice_to_i8_vec(&vec_int8)?,
        _ => return Err("unexpected worker response for image query".into()),
    };

    let db = state
        .db
        .lock()
        .map_err(|_| "db lock poisoned".to_string())?;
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

/// Coalesced background indexing loop that NEVER holds `state.db.lock()` while
/// `memex-worker.exe` runs GPU/OCR/PDFium inference, keeping Spotlight & Board responsive.
pub fn spawn_background_drain(app: AppHandle, state: Arc<AppState>) {
    state.drain_dirty.store(true, Ordering::SeqCst);
    if state.drain_running.swap(true, Ordering::SeqCst) {
        return;
    }

    std::thread::spawn(move || {
        let mut session_indexed: u64 = 0;
        let mut last_error: Option<String> = None;

        loop {
            state.drain_dirty.store(false, Ordering::SeqCst);
            if state.exiting.load(Ordering::Relaxed) {
                break;
            }

            let (jobs, queued_now) = match state.db.lock() {
                Ok(db) => {
                    let jobs = db
                        .pending_jobs(BOUNDED_BATCH_CAPACITY, now_ms())
                        .unwrap_or_default();
                    let queued = db.stats_counts().map_or(0, |(_, _, p)| p);
                    (jobs, queued)
                }
                Err(_) => break,
            };

            if jobs.is_empty() {
                if !state.drain_dirty.load(Ordering::SeqCst) {
                    break;
                }
                continue;
            }

            state.refresh_model_config();

            for job in jobs {
                if state.exiting.load(Ordering::Relaxed) {
                    break;
                }
                let file_name = file_display_name(&job.rel_path);
                let _ = IndexingProgressEvent(IndexingProgress {
                    active: true,
                    queued: queued_now.max(1),
                    indexed_session: session_indexed,
                    current_file: Some(file_name.clone()),
                    last_error: last_error.clone(),
                })
                .emit(&app);

                // Step 1: Execute heavy inference/extraction WITHOUT holding `state.db.lock()`.
                let exec_res = {
                    match state.worker.lock() {
                        Ok(mut worker) => execute_job(&job, &state.cache_dir, &mut worker),
                        Err(_) => Err(core_indexer::IndexerError::Worker(
                            "worker lock poisoned".into(),
                        )),
                    }
                };

                // Step 2: Acquire `state.db.lock()` briefly to commit units + auto-pin to boards.
                let mut touched_boards: HashSet<i64> = HashSet::new();
                let remaining = match state.db.lock() {
                    Ok(db) => {
                        match exec_res
                            .and_then(|processed| commit_processed_job(&db, &job, processed))
                        {
                            Ok(unit_ids) => {
                                session_indexed += 1;
                                last_error = None;
                                let pin_boards = state.take_board_pins(job.asset_id);
                                if !pin_boards.is_empty() {
                                    let ts = now_ms();
                                    for board_id in pin_boards {
                                        for &uid in &unit_ids {
                                            if db.pin_unit_to_board(board_id, uid, ts).is_ok() {
                                                touched_boards.insert(board_id);
                                            }
                                        }
                                    }
                                }
                            }
                            Err(err) => {
                                let msg = err.to_string();
                                last_error = Some(format!("{file_name}: {msg}"));
                                let backoff_ms =
                                    (10_000i64 << (job.attempts.clamp(0, 6) as u32)).min(600_000);
                                let _ =
                                    db.mark_job_failed(job.asset_id, now_ms() + backoff_ms, &msg);
                            }
                        }
                        db.stats_counts().map_or(0, |(_, _, p)| p)
                    }
                    Err(_) => 0,
                };

                for board_id in touched_boards {
                    let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id }).emit(&app);
                }

                let _ = IndexingProgressEvent(IndexingProgress {
                    active: remaining > 0,
                    queued: remaining,
                    indexed_session: session_indexed,
                    current_file: if remaining > 0 { Some(file_name) } else { None },
                    last_error: last_error.clone(),
                })
                .emit(&app);
            }
        }

        let remaining = state
            .db
            .lock()
            .ok()
            .and_then(|d| d.stats_counts().ok())
            .map_or(0, |(_, _, p)| p);
        let _ = IndexingProgressEvent(IndexingProgress {
            active: false,
            queued: remaining,
            indexed_session: session_indexed,
            current_file: None,
            last_error,
        })
        .emit(&app);

        state.drain_running.store(false, Ordering::SeqCst);
        if state.drain_dirty.swap(false, Ordering::SeqCst) && !state.exiting.load(Ordering::Relaxed)
        {
            spawn_background_drain(app, state);
        }
    });
}

/// Attaches a live NTFS watcher for `dir` (if not already attached) and reconciles
/// all supported files on a background thread WITHOUT holding `db.lock()` during disk hashing.
pub fn attach_watcher_and_scan_root(
    app: AppHandle,
    state: Arc<AppState>,
    root_id: i64,
    dir: PathBuf,
) {
    let already_watching = state
        .watchers
        .lock()
        .ok()
        .is_some_and(|ws| ws.contains_key(&root_id));

    if !already_watching && let Ok((debouncer, rx)) = start_watcher(&dir) {
        if let Ok(mut ws) = state.watchers.lock() {
            ws.insert(root_id, debouncer);
        }
        let app_bg = app.clone();
        let st_bg = Arc::clone(&state);
        let dir_bg = dir.clone();
        std::thread::spawn(move || {
            while let Ok(res) = rx.recv() {
                if st_bg.exiting.load(Ordering::Relaxed) {
                    break;
                }
                if let Ok(events) = res {
                    let changed = st_bg
                        .db
                        .lock()
                        .ok()
                        .and_then(|db| {
                            core_indexer::watcher::apply_debounced_events(
                                &db,
                                root_id,
                                &dir_bg,
                                &events,
                                now_ms(),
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

    std::thread::spawn(move || {
        let files = collect_supported_files_in_dir(&dir);
        let mut seen_rel = HashSet::with_capacity(files.len());
        let mut any_queued = false;
        let mut aborted = false;
        for full in files {
            if state.exiting.load(Ordering::Relaxed) {
                aborted = true;
                break;
            }
            let Some(kind) = classify_kind(&full) else {
                continue;
            };
            let Ok(rel) = full.strip_prefix(&dir) else {
                continue;
            };
            let rel_path = rel.to_string_lossy().replace('\\', "/");
            seen_rel.insert(rel_path.clone());
            // Read file metadata + BLAKE3 hash WITHOUT locking SQLite.
            let Ok(id) = core_indexer::read_file_identity_with_retry(&full) else {
                continue;
            };
            let outcome = state.db.lock().ok().and_then(|db| {
                db.reconcile_or_upsert_asset(&core_db::AssetInput {
                    root_id,
                    rel_path,
                    kind,
                    volume_serial: id.volume_serial,
                    file_id_128: id.file_id_128,
                    size_bytes: id.size_bytes,
                    mtime_ns: id.mtime_ns,
                    blake3_hash: id.blake3_hash,
                })
                .ok()
            });
            if matches!(outcome, Some(ReconcileOutcome::NeedsIngest { .. })) {
                any_queued = true;
            }
        }
        if let Ok(db) = state.db.lock() {
            let ts = now_ms();
            if !aborted
                && dir.is_dir()
                && let Ok(active_rels) = db.list_active_rel_paths_for_root(root_id)
            {
                for db_rel in active_rels {
                    if !seen_rel.contains(&db_rel) {
                        let _ = db.mark_missing(root_id, &db_rel, ts);
                    }
                }
            }
            let _ = db.purge_expired_tombstones(ts - core_indexer::TOMBSTONE_WINDOW_MS);
        }
        if any_queued {
            spawn_background_drain(app, state);
        }
    });
}

fn register_watched_folder_sync(
    app: &AppHandle,
    state: &Arc<AppState>,
    path: &str,
) -> Result<WatchedRootInfo, String> {
    let dir = PathBuf::from(path);
    if !dir.is_dir() {
        return Err(format!("Folder does not exist: {path}"));
    }
    let canonical = fs::canonicalize(&dir).unwrap_or(dir);
    let clean_path = strip_win_verbatim_prefix(&canonical);

    let (root_id, info) = {
        let db = state
            .db
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        let id = db.register_root(&clean_path).map_err(|e| e.to_string())?;
        let info = db
            .list_roots_with_counts()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or_else(|| "root disappeared after insert".to_string())?;
        (id, info)
    };

    attach_watcher_and_scan_root(app.clone(), Arc::clone(state), root_id, clean_path);
    Ok(info)
}

fn strip_win_verbatim_prefix(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p.to_path_buf()
    }
}

fn import_paths_sync(
    app: &AppHandle,
    state: &Arc<AppState>,
    raw_paths: Vec<String>,
    pin_board_id: Option<i64>,
) -> Result<ImportPathsResult, String> {
    let mut out = ImportPathsResult {
        folders_added: 0,
        files_queued: 0,
        files_already_indexed: 0,
        unsupported_skipped: 0,
        pinned_immediately: 0,
        pending_pin_assets: 0,
    };

    let target_board_id = if let Some(bid) = pin_board_id {
        Some(bid)
    } else {
        None
    };

    // Snapshot active watched roots (`enabled == true`) so files inside them reuse their root.
    let active_roots: Vec<(i64, PathBuf)> = {
        let db = state
            .db
            .lock()
            .map_err(|_| "db lock poisoned".to_string())?;
        db.list_roots_with_counts()
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|r| r.enabled)
            .map(|r| (r.id, PathBuf::from(r.path)))
            .collect()
    };

    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut board_touched = false;

    for raw in raw_paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let path = PathBuf::from(trimmed);
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        let clean = strip_win_verbatim_prefix(&canonical);
        let dedup_key = clean.to_string_lossy().to_ascii_lowercase();
        if !seen_paths.insert(dedup_key) {
            continue;
        }

        if clean.is_dir() {
            if register_watched_folder_sync(app, state, &clean.to_string_lossy()).is_ok() {
                out.folders_added += 1;
            }
            continue;
        }

        if !clean.is_file() || classify_kind(&clean).is_none() {
            out.unsupported_skipped += 1;
            continue;
        }

        let Some(parent) = clean.parent() else {
            out.unsupported_skipped += 1;
            continue;
        };

        // Prefer matching active watched root if file lives inside one; otherwise register
        // its parent directory as a non-recursive file-reference root (Zero-Lock-In).
        let matched_root = active_roots
            .iter()
            .filter(|(_, root_p)| clean.starts_with(root_p))
            .max_by_key(|(_, root_p)| root_p.as_os_str().len())
            .cloned();

        let (root_id, root_path) = if let Some((id, rp)) = matched_root {
            (id, rp)
        } else {
            let db = state
                .db
                .lock()
                .map_err(|_| "db lock poisoned".to_string())?;
            let id = db.register_file_root(parent).map_err(|e| e.to_string())?;
            (id, parent.to_path_buf())
        };

        // Reconcile single file (computes FileID/BLAKE3 in-place, never moves original).
        let outcome = {
            let db = state
                .db
                .lock()
                .map_err(|_| "db lock poisoned".to_string())?;
            reconcile_single_file(&db, root_id, &root_path, &clean).map_err(|e| e.to_string())?
        };

        let Some(outcome) = outcome else {
            out.unsupported_skipped += 1;
            continue;
        };

        match outcome {
            ReconcileOutcome::NeedsIngest { asset_id } => {
                out.files_queued += 1;
                if let Some(board_id) = target_board_id {
                    state.queue_board_pin(asset_id, board_id);
                    out.pending_pin_assets += 1;
                }
            }
            ReconcileOutcome::Unchanged { asset_id }
            | ReconcileOutcome::ReconciledMove { asset_id } => {
                out.files_already_indexed += 1;
                if let Some(board_id) = target_board_id {
                    let db = state
                        .db
                        .lock()
                        .map_err(|_| "db lock poisoned".to_string())?;
                    let unit_ids = db
                        .list_unit_ids_for_asset(asset_id)
                        .map_err(|e| e.to_string())?;
                    if unit_ids.is_empty() {
                        // Asset exists in table but has not finished indexing yet.
                        state.queue_board_pin(asset_id, board_id);
                        out.pending_pin_assets += 1;
                    } else {
                        let ts = now_ms();
                        for uid in unit_ids {
                            if db.pin_unit_to_board(board_id, uid, ts).is_ok() {
                                out.pinned_immediately += 1;
                                board_touched = true;
                            }
                        }
                    }
                }
            }
        }
    }

    if board_touched && let Some(board_id) = target_board_id {
        let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id }).emit(app);
    }

    if out.files_queued > 0 || out.pending_pin_assets > 0 {
        spawn_background_drain(app.clone(), Arc::clone(state));
    }

    Ok(out)
}

#[tauri::command]
pub async fn get_app_status(state: State<'_, Arc<AppState>>) -> Result<AppStatus, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        let watched_roots = db.list_roots_with_counts().map_err(|e| e.to_string())?;
        let (total_assets, total_units, pending_jobs) =
            db.stats_counts().map_err(|e| e.to_string())?;
        drop(db);
        let shortcut = st
            .shortcut
            .lock()
            .map_err(|_| "shortcut lock poisoned".to_string())?
            .clone();
        let worker_active = st
            .worker
            .try_lock()
            .map(|mut w| w.is_running())
            .unwrap_or(true);
        Ok(AppStatus {
            shortcut,
            watched_roots,
            total_assets,
            total_units,
            pending_jobs,
            worker_active,
            using_pruned_text: st.using_pruned_text.load(Ordering::Relaxed),
        })
    })
    .await
}

#[tauri::command]
pub async fn search_assets(
    state: State<'_, Arc<AppState>>,
    query: String,
    filter: SearchFilter,
    limit: u32,
) -> Result<SearchResponse, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let t0 = Instant::now();
        let trimmed = query.trim().to_string();
        let cap = (limit as usize).clamp(1, 100);

        if trimmed.is_empty() {
            let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
            let hits = db.recent_units(&filter, cap).map_err(|e| e.to_string())?;
            let (_, total_units, _) = db.stats_counts().map_err(|e| e.to_string())?;
            return Ok(SearchResponse {
                hits,
                elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
                used_semantic: false,
                total_indexed_units: total_units,
            });
        }

        // Fast-path: never wake memex-worker.exe if the library has zero indexed units.
        {
            let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
            let (_, total_units, _) = db.stats_counts().map_err(|e| e.to_string())?;
            if total_units == 0 {
                return Ok(SearchResponse {
                    hits: Vec::new(),
                    elapsed_ms: t0.elapsed().as_secs_f64() * 1000.0,
                    used_semantic: false,
                    total_indexed_units: 0,
                });
            }
        }

        let needs_semantic = trimmed.chars().any(|c| c.is_alphabetic());
        let cached_vec = if needs_semantic {
            st.query_cache.lock().ok().and_then(|mut c| c.get(&trimmed))
        } else {
            None
        };

        let q_vec = if !needs_semantic {
            None
        } else if let Some(v) = cached_vec {
            Some(v)
        } else if st.worker_exe.exists() {
            st.refresh_model_config();
            // Dedicated text-only query worker guarantees instant search (~20 ms)
            // even while background indexing holds `st.worker` for a multi-page PDF.
            let mut worker = st
                .query_worker
                .lock()
                .map_err(|_| "query worker lock poisoned".to_string())?;
            match worker.send(&WorkerRequest::EmbedText {
                query: trimmed.clone(),
            }) {
                Ok(WorkerResponse::TextEmbedding { vec_int8 }) => {
                    let arr = slice_to_i8_vec(&vec_int8)?;
                    if let Ok(mut c) = st.query_cache.lock() {
                        c.insert(trimmed.clone(), arr);
                    }
                    Some(arr)
                }
                _ => None,
            }
        } else {
            None
        };

        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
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
    })
    .await
}

#[tauri::command]
pub async fn search_by_image_bytes(
    state: State<'_, Arc<AppState>>,
    bytes_base64: String,
    filter: SearchFilter,
    limit: u32,
) -> Result<SearchResponse, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(bytes_base64.trim())
            .map_err(|e| format!("invalid image base64: {e}"))?;
        let tmp = st
            .cache_dir
            .join(format!("query_paste_{}.bin", now_nanos()));
        fs::write(&tmp, raw).map_err(|e| e.to_string())?;
        run_visual_query_from_file(&st, &tmp, true, &filter, limit as usize)
    })
    .await
}

#[tauri::command]
pub async fn search_by_image_path(
    state: State<'_, Arc<AppState>>,
    path: String,
    filter: SearchFilter,
    limit: u32,
) -> Result<SearchResponse, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let p = PathBuf::from(&path);
        if !p.is_file() {
            return Err(format!("Image file not found: {path}"));
        }
        run_visual_query_from_file(&st, &p, false, &filter, limit as usize)
    })
    .await
}

#[tauri::command]
pub async fn search_by_clipboard_image(
    state: State<'_, Arc<AppState>>,
    filter: SearchFilter,
    limit: u32,
) -> Result<SearchResponse, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let tmp = st
            .cache_dir
            .join(format!("query_clipboard_{}.png", now_nanos()));
        save_image_bytes_or_clipboard_png(None, &tmp)?;
        run_visual_query_from_file(&st, &tmp, true, &filter, limit as usize)
    })
    .await
}

#[tauri::command]
pub async fn inspect_clipboard() -> Result<ClipboardInspection, String> {
    run_blocking(|| {
        let file_paths: Vec<String> = read_clipboard_files()
            .into_iter()
            .map(|p| p.to_string_lossy().to_string())
            .collect();
        let has_bitmap = if file_paths.is_empty() {
            has_clipboard_bitmap()
        } else {
            false
        };
        Ok(ClipboardInspection {
            file_paths,
            has_bitmap,
        })
    })
    .await
}

#[tauri::command]
pub async fn import_paths(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    paths: Vec<String>,
    pin_board_id: Option<i64>,
) -> Result<ImportPathsResult, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || import_paths_sync(&app, &st, paths, pin_board_id)).await
}

#[tauri::command]
pub async fn save_clipboard_image_and_index(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    bytes_base64: Option<String>,
    pin_board_id: Option<i64>,
) -> Result<ImportPathsResult, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let raw_opt = match bytes_base64 {
            Some(ref b64) if !b64.trim().is_empty() => Some(
                base64::engine::general_purpose::STANDARD
                    .decode(b64.trim())
                    .map_err(|e| format!("invalid image base64: {e}"))?,
            ),
            _ => None,
        };
        fs::create_dir_all(&st.clips_dir).map_err(|e| e.to_string())?;
        let dest = st.clips_dir.join(format!("clip_{}.png", now_ms()));
        save_image_bytes_or_clipboard_png(raw_opt.as_deref(), &dest)?;
        import_paths_sync(
            &app,
            &st,
            vec![dest.to_string_lossy().to_string()],
            pin_board_id,
        )
    })
    .await
}

#[tauri::command]
pub async fn get_unit_detail(
    state: State<'_, Arc<AppState>>,
    unit_id: i64,
) -> Result<Option<UnitDetail>, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        let mut detail = db.get_unit_detail(unit_id).map_err(|e| e.to_string())?;
        if let Some(ref mut d) = detail {
            truncate_preview_chars(&mut d.extracted_text);
        }
        Ok(detail)
    })
    .await
}

#[tauri::command]
pub async fn copy_unit_text(
    state: State<'_, Arc<AppState>>,
    unit_id: i64,
) -> Result<String, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let detail = {
            let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
            db.get_unit_detail(unit_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "unit not found".to_string())?
        };
        let (payload, label) = if detail.extracted_text.trim().is_empty() {
            (detail.abs_path, "Copied file path".to_string())
        } else if detail.extracted_text.len() > MAX_COPY_TEXT_BYTES {
            let cut = floor_utf8_boundary(&detail.extracted_text, MAX_COPY_TEXT_BYTES);
            (
                detail.extracted_text[..cut].to_string(),
                "Copied text".to_string(),
            )
        } else {
            (detail.extracted_text, "Copied text".to_string())
        };
        let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
        clipboard.set_text(payload).map_err(|e| e.to_string())?;
        Ok(label)
    })
    .await
}

#[cfg(windows)]
fn find_msedge_exe() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    for env_key in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
        if let Ok(base) = std::env::var(env_key) {
            candidates.push(
                PathBuf::from(base)
                    .join("Microsoft")
                    .join("Edge")
                    .join("Application")
                    .join("msedge.exe"),
            );
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            candidates.push(dir.join("msedge.exe"));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

#[cfg(windows)]
fn reveal_in_explorer_shell(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{CoInitializeEx, CoUninitialize};
    use windows_sys::Win32::UI::Shell::{ILCreateFromPathW, ILFree, SHOpenFolderAndSelectItems};

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let init_hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED);
        let should_uninit = init_hr >= 0;
        let pidl = ILCreateFromPathW(wide.as_ptr());
        let ok = if !pidl.is_null() {
            let hr = SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0);
            ILFree(pidl);
            hr >= 0
        } else {
            false
        };
        if should_uninit {
            CoUninitialize();
        }
        ok
    }
}

#[tauri::command]
pub async fn open_unit(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    unit_id: i64,
) -> Result<(), String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let detail = {
            let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
            db.get_unit_detail(unit_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "unit not found".to_string())?
        };
        if detail.kind == AssetKind::Pdf {
            #[cfg(windows)]
            if let Some(edge_exe) = find_msedge_exe() {
                let url = encode_file_url_for_pdf(&detail.abs_path, detail.unit_index + 1);
                if Command::new(edge_exe).arg(&url).spawn().is_ok() {
                    return Ok(());
                }
            }
        }
        use tauri_plugin_opener::OpenerExt;
        app.opener()
            .open_path(&detail.abs_path, None::<&str>)
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn reveal_unit(state: State<'_, Arc<AppState>>, unit_id: i64) -> Result<(), String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let detail = {
            let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
            db.get_unit_detail(unit_id)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "unit not found".to_string())?
        };
        let target = PathBuf::from(&detail.abs_path);
        if !target.exists() {
            return Err(format!("File no longer exists: {}", detail.abs_path));
        }
        #[cfg(windows)]
        if reveal_in_explorer_shell(&target) {
            return Ok(());
        }
        Command::new("explorer.exe")
            .arg(format!("/select,{}", detail.abs_path))
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
}

/// Opens the native Windows Explorer folder picker starting in the user's local
/// Documents directory (owned by the Spotlight window so it stays on top) and
/// immediately starts indexing the selected folder in the background.
#[tauri::command]
pub async fn pick_folder_and_add(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    lang: Option<String>,
) -> Result<Option<WatchedRootInfo>, String> {
    let st = Arc::clone(state.inner());
    let is_es = lang
        .as_deref()
        .is_some_and(|l| l.eq_ignore_ascii_case("es"));
    run_blocking(move || {
        let title = if is_es {
            "Elige una carpeta para vigilar (Windows oculta archivos aquí — pulsa Seleccionar carpeta)"
        } else {
            "Choose a folder to watch (files are hidden here — click Select Folder)"
        };
        let mut builder = app.dialog().file().set_title(title);

        if let Some(win) = app.get_webview_window("spotlight") {
            builder = builder.set_parent(&win);
        }

        if let Ok(docs) = app.path().document_dir()
            && docs.is_dir()
        {
            builder = builder.set_directory(docs);
        } else if let Ok(home) = app.path().home_dir()
            && home.is_dir()
        {
            builder = builder.set_directory(home);
        }

        let Some(picked) = builder.blocking_pick_folder() else {
            return Ok(None);
        };
        let path = picked
            .into_path()
            .map_err(|e| format!("could not resolve selected folder: {e}"))?;
        let info = register_watched_folder_sync(&app, &st, &path.to_string_lossy())?;
        Ok(Some(info))
    })
    .await
}

/// Opens the native Windows multi-file picker showing all supported images, PDFs,
/// and notes so users can visually see and select one or many files directly
/// (Zero-Lock-In: files stay where they are on disk).
#[tauri::command]
pub async fn pick_files_and_add(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    pin_board_id: Option<i64>,
    lang: Option<String>,
) -> Result<Option<ImportPathsResult>, String> {
    let st = Arc::clone(state.inner());
    let is_es = lang
        .as_deref()
        .is_some_and(|l| l.eq_ignore_ascii_case("es"));
    run_blocking(move || {
        let title = if is_es {
            "Selecciona imágenes, PDFs o notas para añadir a Fovea"
        } else {
            "Select images, PDFs, or notes to add to Fovea"
        };
        let all_label = if is_es {
            "Archivos compatibles (Imágenes, PDF, Notas)"
        } else {
            "Supported files (Images, PDF, Notes)"
        };
        let img_label = if is_es {
            "Imágenes (PNG, JPG, WebP)"
        } else {
            "Images (PNG, JPG, WebP)"
        };
        let pdf_label = if is_es {
            "Documentos PDF"
        } else {
            "PDF Documents"
        };
        let txt_label = if is_es {
            "Notas de texto y código"
        } else {
            "Text & Code Notes"
        };
        let mut builder = app
            .dialog()
            .file()
            .set_title(title)
            .add_filter(
                all_label,
                &[
                    "png", "jpg", "jpeg", "webp", "pdf", "md", "txt", "rs", "py", "ts", "js",
                    "json", "toml", "sql", "yaml", "yml", "html", "css", "svelte",
                ],
            )
            .add_filter(img_label, &["png", "jpg", "jpeg", "webp"])
            .add_filter(pdf_label, &["pdf"])
            .add_filter(
                txt_label,
                &[
                    "md", "txt", "rs", "py", "ts", "js", "json", "toml", "sql", "yaml", "yml",
                    "html", "css", "svelte",
                ],
            );

        let parent_label = if pin_board_id.is_some() {
            "canvas"
        } else {
            "spotlight"
        };
        if let Some(win) = app.get_webview_window(parent_label) {
            builder = builder.set_parent(&win);
        }

        if let Ok(pics) = app.path().picture_dir()
            && pics.is_dir()
        {
            builder = builder.set_directory(pics);
        } else if let Ok(docs) = app.path().document_dir()
            && docs.is_dir()
        {
            builder = builder.set_directory(docs);
        }

        let Some(picked) = builder.blocking_pick_files() else {
            return Ok(None);
        };
        let mut paths = Vec::with_capacity(picked.len());
        for fp in picked {
            if let Ok(p) = fp.into_path() {
                paths.push(p.to_string_lossy().to_string());
            }
        }
        if paths.is_empty() {
            return Ok(None);
        }
        let res = import_paths_sync(&app, &st, paths, pin_board_id)?;
        Ok(Some(res))
    })
    .await
}

/// Programmatic IPC helper to attach a watched folder directly by path
/// (UI uses `pick_folder_and_add` / `import_paths`).
#[tauri::command]
pub async fn add_watched_folder(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    path: String,
) -> Result<WatchedRootInfo, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || register_watched_folder_sync(&app, &st, &path)).await
}

#[tauri::command]
pub async fn remove_watched_folder(
    state: State<'_, Arc<AppState>>,
    root_id: i64,
) -> Result<(), String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        if let Ok(mut ws) = st.watchers.lock() {
            ws.remove(&root_id);
        }
        let active_keys = {
            let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
            db.remove_root(root_id).map_err(|e| e.to_string())?;
            db.list_active_thumb_keys().map_err(|e| e.to_string())?
        };
        let min_age = if st.drain_running.load(Ordering::Relaxed) {
            Some(Duration::from_secs(60))
        } else {
            None
        };
        let _ = prune_orphan_thumbnails(&st.cache_dir, &active_keys, min_age);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn set_global_shortcut(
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
    if let Err(e) = app.global_shortcut().register(cleaned.as_str()) {
        // Restore previous shortcut if the new combination is invalid or reserved.
        let _ = app.global_shortcut().register(old.as_str());
        return Err(format!("Could not register shortcut '{cleaned}': {e}"));
    }
    *state
        .shortcut
        .lock()
        .map_err(|_| "shortcut lock poisoned".to_string())? = cleaned.clone();
    save_settings(
        &state.data_dir,
        &AppSettings {
            shortcut: cleaned.clone(),
        },
    )?;
    Ok(cleaned)
}

#[tauri::command]
pub async fn dismiss_spotlight(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("spotlight") {
        // Destroy the WebView2 window rather than hiding so Chromium frees 100% of GPU/DOM RAM in tray.
        win.close().map_err(|e| e.to_string())?;
    }
    Ok(())
}

// --- Spatial Board Commands ---

#[tauri::command]
pub async fn list_boards(state: State<'_, Arc<AppState>>) -> Result<Vec<BoardSummary>, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        let _ = db
            .ensure_default_board(now_ms())
            .map_err(|e| e.to_string())?;
        db.list_boards().map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn create_board(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    name: String,
) -> Result<BoardSummary, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        let board = db
            .create_board(&name, now_ms())
            .map_err(|e| e.to_string())?;
        drop(db);
        let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id: board.id }).emit(&app);
        Ok(board)
    })
    .await
}

#[tauri::command]
pub async fn rename_board(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    board_id: i64,
    name: String,
) -> Result<(), String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        db.rename_board(board_id, &name, now_ms())
            .map_err(|e| e.to_string())?;
        drop(db);
        let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id }).emit(&app);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn delete_board(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    board_id: i64,
) -> Result<(), String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        db.delete_board(board_id).map_err(|e| e.to_string())?;
        let next = db
            .ensure_default_board(now_ms())
            .map_err(|e| e.to_string())?;
        drop(db);
        let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id: next.id }).emit(&app);
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn get_board_detail(
    state: State<'_, Arc<AppState>>,
    board_id: Option<i64>,
) -> Result<Option<BoardDetail>, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        let target_id = match board_id {
            Some(id) => id,
            None => {
                db.ensure_default_board(now_ms())
                    .map_err(|e| e.to_string())?
                    .id
            }
        };
        db.get_board_detail(target_id).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn pin_unit_to_board(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    unit_id: i64,
    board_id: Option<i64>,
) -> Result<BoardNodeItem, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        let target_id = match board_id {
            Some(id) => id,
            None => {
                db.ensure_default_board(now_ms())
                    .map_err(|e| e.to_string())?
                    .id
            }
        };
        let node = db
            .pin_unit_to_board(target_id, unit_id, now_ms())
            .map_err(|e| e.to_string())?;
        drop(db);
        let _ = BoardUpdatedEvent(BoardUpdatedPayload {
            board_id: target_id,
        })
        .emit(&app);
        Ok(node)
    })
    .await
}

#[tauri::command]
pub async fn populate_board_from_index(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    board_id: i64,
    limit: u32,
) -> Result<u64, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        let inserted = db
            .populate_board_from_indexed(board_id, (limit as usize).clamp(1, 5000), now_ms())
            .map_err(|e| e.to_string())?;
        drop(db);
        let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id }).emit(&app);
        Ok(inserted as u64)
    })
    .await
}

#[tauri::command]
pub async fn update_board_nodes_layout(
    state: State<'_, Arc<AppState>>,
    board_id: i64,
    updates: Vec<BoardNodeLayoutUpdate>,
) -> Result<u64, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        let changed = db
            .update_board_nodes_layout(board_id, &updates, now_ms())
            .map_err(|e| e.to_string())?;
        Ok(changed as u64)
    })
    .await
}

#[tauri::command]
pub async fn update_board_node_note(
    state: State<'_, Arc<AppState>>,
    node_id: i64,
    note: Option<String>,
) -> Result<(), String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        db.update_board_node_note(node_id, note.as_deref(), now_ms())
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn remove_board_node(
    state: State<'_, Arc<AppState>>,
    node_id: i64,
) -> Result<(), String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let db = st.db.lock().map_err(|_| "db lock poisoned".to_string())?;
        db.remove_board_node(node_id, now_ms())
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn open_canvas(app: AppHandle, board_id: Option<i64>) -> Result<(), String> {
    // Async command + blocking pool avoids the Tauri v2 Windows WebView2 window-creation deadlock.
    run_blocking(move || crate::show_canvas_blocking(&app, board_id)).await
}

#[tauri::command]
pub async fn open_spotlight(app: AppHandle) -> Result<(), String> {
    // Async command + blocking pool avoids the Tauri v2 Windows WebView2 window-creation deadlock.
    run_blocking(move || crate::show_spotlight_blocking(&app)).await
}

#[tauri::command]
pub async fn dismiss_canvas(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("canvas") {
        // Destroy the WebView2 window so Chromium frees 100% of WebGL2/GPU VRAM in tray.
        win.close().map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub async fn quit_app(app: AppHandle) -> Result<(), String> {
    crate::quit_fovea(&app);
    Ok(())
}

// --- First-Run Model Setup & Resumable CDN Download ---

#[tauri::command]
pub async fn get_model_status(state: State<'_, Arc<AppState>>) -> Result<ModelSetupStatus, String> {
    let st = Arc::clone(state.inner());
    run_blocking(move || {
        let status = check_local_models(&st.models_dir, &st.manifest_url);
        if status.ready {
            st.refresh_model_config();
        }
        Ok(status)
    })
    .await
}

#[tauri::command]
pub async fn start_model_download(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    manifest_url: Option<String>,
) -> Result<(), String> {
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
                match res {
                    Ok(status) => {
                        if status.ready {
                            st.refresh_model_config();
                        }
                    }
                    Err(err) => emit_err(err.to_string()),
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
pub async fn cancel_model_download(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.download_cancel.store(true, Ordering::Relaxed);
    Ok(())
}
