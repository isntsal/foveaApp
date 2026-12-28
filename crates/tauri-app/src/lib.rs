pub mod clipboard;
pub mod commands;
pub mod state;
pub mod thumb_protocol;

use commands::{
    BoardUpdatedEvent, CollectionsUpdatedEvent, IndexingProgressEvent, ModelDownloadProgressEvent,
    add_watched_folder, assign_assets_to_collection, attach_watcher_and_scan_root,
    cancel_model_download, copy_unit_text, create_board, create_collection, create_saved_search,
    delete_board, delete_collection, delete_saved_search, detect_default_screenshots_dir,
    dismiss_canvas, dismiss_spotlight, export_board_markdown, export_collection_markdown,
    export_collection_to_folder, get_app_status, get_board_detail, get_model_status,
    get_unit_detail, import_paths, inspect_clipboard, list_boards, list_collections,
    list_saved_searches, merge_boards, merge_collections, open_canvas, open_collection_in_board,
    open_spotlight, open_unit, pick_files_and_add, pick_files_for_collection, pick_folder_and_add,
    pin_unit_to_board, pin_units_to_board, populate_board_from_collection,
    populate_board_from_index, quit_app, remove_assets_from_collection, remove_board_node,
    remove_watched_folder, rename_board, rename_collection, reveal_unit,
    save_clipboard_image_and_index, search_assets, search_by_clipboard_image,
    search_by_image_bytes, search_by_image_path, set_collection_color, set_global_shortcut,
    spawn_background_drain, start_model_download, transfer_paths_to_collection,
    update_board_node_note, update_board_nodes_layout,
};
use memex_types::BoardUpdatedPayload;
use specta_typescript::Typescript;
use state::AppState;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_specta::{Builder, ErrorHandlingMode, Event, collect_commands, collect_events};

pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .error_handling(ErrorHandlingMode::Result)
        .dangerously_cast_bigints_to_number()
        .commands(collect_commands![
            get_app_status,
            search_assets,
            search_by_image_bytes,
            search_by_image_path,
            search_by_clipboard_image,
            inspect_clipboard,
            import_paths,
            save_clipboard_image_and_index,
            get_unit_detail,
            copy_unit_text,
            open_unit,
            reveal_unit,
            pick_folder_and_add,
            pick_files_and_add,
            add_watched_folder,
            remove_watched_folder,
            set_global_shortcut,
            dismiss_spotlight,
            list_boards,
            create_board,
            rename_board,
            delete_board,
            get_board_detail,
            pin_unit_to_board,
            populate_board_from_index,
            update_board_nodes_layout,
            update_board_node_note,
            remove_board_node,
            open_canvas,
            open_spotlight,
            dismiss_canvas,
            quit_app,
            get_model_status,
            start_model_download,
            cancel_model_download,
            list_collections,
            create_collection,
            rename_collection,
            set_collection_color,
            delete_collection,
            assign_assets_to_collection,
            remove_assets_from_collection,
            transfer_paths_to_collection,
            pick_files_for_collection,
            export_collection_to_folder,
            merge_collections,
            merge_boards,
            open_collection_in_board,
            populate_board_from_collection,
            pin_units_to_board,
            list_saved_searches,
            create_saved_search,
            delete_saved_search,
            detect_default_screenshots_dir,
            export_board_markdown,
            export_collection_markdown,
        ])
        .events(collect_events![
            IndexingProgressEvent,
            BoardUpdatedEvent,
            ModelDownloadProgressEvent,
            CollectionsUpdatedEvent
        ])
}

pub fn export_bindings(builder: &Builder<tauri::Wry>, out_path: &Path) {
    builder
        .export(Typescript::default(), out_path)
        .expect("failed to export tauri-specta TypeScript bindings");
}

fn center_window_on_cursor_monitor(app: &AppHandle, win: &tauri::WebviewWindow) {
    let Ok(cursor) = app.cursor_position() else {
        return;
    };
    let Ok(Some(monitor)) = app.monitor_from_point(cursor.x, cursor.y) else {
        return;
    };
    let work = monitor.work_area();
    let size = win
        .outer_size()
        .unwrap_or(tauri::PhysicalSize::new(940, 620));
    let max_dx = (work.size.width as i32 - size.width as i32).max(0);
    let max_dy = (work.size.height as i32 - size.height as i32).max(0);
    let target_x = work.position.x + (max_dx / 2);
    let target_y = work.position.y + (max_dy / 2);
    let _ = win.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
        target_x, target_y,
    )));
}

/// Must only be called from `setup()` or a background thread / async command — NEVER
/// from a synchronous command or OS event handler (deadlocks WebView2 on Windows).
pub fn show_spotlight_blocking(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<Arc<AppState>>();
    let _guard = state
        .window_create_lock
        .lock()
        .map_err(|_| "window lock poisoned".to_string())?;

    if let Some(win) = app.get_webview_window("spotlight") {
        center_window_on_cursor_monitor(app, &win);
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return Ok(());
    }

    let win = WebviewWindowBuilder::new(app, "spotlight", WebviewUrl::App("index.html".into()))
        .title("Fovea")
        .inner_size(940.0, 620.0)
        .min_inner_size(680.0, 460.0)
        .center()
        .decorations(true)
        .focused(true)
        .build()
        .map_err(|e| format!("failed to open Spotlight window: {e}"))?;
    center_window_on_cursor_monitor(app, &win);
    Ok(())
}

/// Must only be called from `setup()` or a background thread / async command — NEVER
/// from a synchronous command or OS event handler (deadlocks WebView2 on Windows).
pub fn show_canvas_blocking(app: &AppHandle, board_id: Option<i64>) -> Result<(), String> {
    let state = app.state::<Arc<AppState>>();
    let _guard = state
        .window_create_lock
        .lock()
        .map_err(|_| "window lock poisoned".to_string())?;

    if let Some(win) = app.get_webview_window("canvas") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        if let Some(id) = board_id {
            let _ = BoardUpdatedEvent(BoardUpdatedPayload { board_id: id }).emit(app);
        }
        return Ok(());
    }

    let url = match board_id {
        Some(id) => format!("index.html#canvas?board={id}"),
        None => "index.html#canvas".to_string(),
    };

    WebviewWindowBuilder::new(app, "canvas", WebviewUrl::App(url.into()))
        .title("Fovea — Spatial Board")
        .inner_size(1280.0, 820.0)
        .min_inner_size(800.0, 560.0)
        .center()
        .decorations(true)
        .focused(true)
        .build()
        .map_err(|e| format!("failed to open Spatial Board window: {e}"))?;
    Ok(())
}

pub fn show_spotlight_async(app: AppHandle) {
    std::thread::spawn(move || {
        if let Err(err) = show_spotlight_blocking(&app) {
            eprintln!("[warn] {err}");
        }
    });
}

pub fn show_canvas_async(app: AppHandle, board_id: Option<i64>) {
    std::thread::spawn(move || {
        if let Err(err) = show_canvas_blocking(&app, board_id) {
            eprintln!("[warn] {err}");
        }
    });
}

pub fn toggle_spotlight_async(app: AppHandle) {
    std::thread::spawn(move || {
        if let Some(win) = app.get_webview_window("spotlight") {
            if win.is_focused().unwrap_or(false) {
                let _ = win.close();
            } else {
                center_window_on_cursor_monitor(&app, &win);
                let _ = win.unminimize();
                let _ = win.show();
                let _ = win.set_focus();
            }
        } else if let Err(err) = show_spotlight_blocking(&app) {
            eprintln!("[warn] {err}");
        }
    });
}

pub fn quit_fovea(app: &AppHandle) {
    let st = app.state::<Arc<AppState>>();
    st.exiting.store(true, Ordering::SeqCst);
    st.download_cancel.store(true, Ordering::Relaxed);
    if let Ok(mut w) = st.worker.try_lock() {
        w.shutdown();
    }
    if let Ok(mut qw) = st.query_worker.try_lock() {
        qw.shutdown();
    }
    for (_, win) in app.webview_windows() {
        let _ = win.destroy();
    }
    app.exit(0);
}

const TRAY_ICON_DARK_PNG: &[u8] = include_bytes!("../icons/tray-icon-dark.png");
const TRAY_ICON_LIGHT_PNG: &[u8] = include_bytes!("../icons/tray-icon-light.png");

#[cfg(windows)]
fn is_windows_taskbar_light() -> bool {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize\0"
        .encode_utf16()
        .collect();
    let value_name: Vec<u16> = "SystemUsesLightTheme\0".encode_utf16().collect();
    let mut data: u32 = 0;
    let mut data_len = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            value_name.as_ptr(),
            RRF_RT_REG_DWORD,
            std::ptr::null_mut(),
            (&mut data as *mut u32).cast(),
            &mut data_len,
        )
    };
    status == ERROR_SUCCESS && data == 1
}

#[cfg(not(windows))]
fn is_windows_taskbar_light() -> bool {
    false
}

fn load_tray_icon(app: &tauri::App) -> Option<tauri::image::Image<'static>> {
    let bytes = if is_windows_taskbar_light() {
        TRAY_ICON_LIGHT_PNG
    } else {
        TRAY_ICON_DARK_PNG
    };
    tauri::image::Image::from_bytes(bytes)
        .map(tauri::image::Image::to_owned)
        .ok()
        .or_else(|| {
            app.default_window_icon()
                .map(|img| tauri::image::Image::to_owned(img.clone()))
        })
}

pub fn run() {
    let start_in_tray = std::env::args().any(|a| a == "--tray");
    let start_canvas = std::env::args().any(|a| a == "--canvas");
    let app_state = Arc::new(AppState::initialize().expect("failed to initialize Fovea state"));
    let state_for_proto = Arc::clone(&app_state);
    let state_for_exit = Arc::clone(&app_state);
    let state_for_setup = Arc::clone(&app_state);

    let builder = specta_builder();
    #[cfg(debug_assertions)]
    {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/bindings.ts");
        export_bindings(&builder, &out);
    }

    let app = tauri::Builder::default()
        .manage(Arc::clone(&app_state))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state == ShortcutState::Pressed {
                        toggle_spotlight_async(app.clone());
                    }
                })
                .build(),
        )
        .register_asynchronous_uri_scheme_protocol("thumb", move |_ctx, req, responder| {
            thumb_protocol::handle_thumb_request(
                state_for_proto.cache_dir.clone(),
                Arc::clone(&state_for_proto.thumb_semaphore),
                req,
                responder,
            );
        })
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app)?;

            // System tray with Open Spotlight, Open Spatial Board, and Quit Fovea.
            let open_item = MenuItem::with_id(app, "open", "Open Spotlight", true, None::<&str>)?;
            let canvas_item =
                MenuItem::with_id(app, "canvas", "Open Spatial Board", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "Quit Fovea", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&open_item, &canvas_item, &quit_item])?;

            let mut tray = TrayIconBuilder::with_id("fovea-tray")
                .tooltip("Fovea — Local Visual Memory (running in tray)")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, ev| match ev.id.as_ref() {
                    "open" => show_spotlight_async(app.clone()),
                    "canvas" => show_canvas_async(app.clone(), None),
                    "quit" => quit_fovea(app),
                    _ => {}
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = ev
                    {
                        toggle_spotlight_async(tray.app_handle().clone());
                    }
                });
            if let Some(icon) = load_tray_icon(app) {
                tray = tray.icon(icon);
            }
            tray.build(app)?;

            // Register global shortcut (default Alt+Space) gracefully without panicking on conflict.
            let sc = state_for_setup
                .shortcut
                .lock()
                .map(|s| s.clone())
                .unwrap_or_else(|_| state::DEFAULT_SHORTCUT.to_string());
            if let Err(err) = app.global_shortcut().register(sc.as_str()) {
                eprintln!("[warn] global shortcut '{sc}' unavailable: {err}");
            }

            // 60s idle watchdog for the disposable memex-worker.exe subprocesses.
            let wd_state = Arc::clone(&state_for_setup);
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(10));
                    if wd_state.exiting.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(mut w) = wd_state.worker.try_lock() {
                        w.shutdown_if_idle(Duration::from_secs(60));
                    }
                    if let Ok(mut qw) = wd_state.query_worker.try_lock() {
                        qw.shutdown_if_idle(Duration::from_secs(60));
                    }
                }
            });

            // Restore live NTFS watchers for all previously added watched folders on startup
            // and resume any leftover pending ingest jobs without blocking window launch.
            let boot_app = app.handle().clone();
            let boot_state = Arc::clone(&state_for_setup);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                let roots = boot_state
                    .db
                    .lock()
                    .ok()
                    .and_then(|db| db.list_roots_with_counts().ok())
                    .unwrap_or_default();
                for r in roots {
                    if boot_state.exiting.load(Ordering::Relaxed) {
                        break;
                    }
                    if r.enabled {
                        let dir = PathBuf::from(&r.path);
                        if dir.is_dir() {
                            attach_watcher_and_scan_root(
                                boot_app.clone(),
                                Arc::clone(&boot_state),
                                r.id,
                                dir,
                            );
                        }
                    } else {
                        let rels = boot_state
                            .db
                            .lock()
                            .ok()
                            .and_then(|db| db.list_active_rel_paths_for_root(r.id).ok())
                            .unwrap_or_default();
                        let root_path = PathBuf::from(&r.path);
                        let mut missing_rels = Vec::new();
                        for rel in rels {
                            let full = root_path.join(rel.replace('/', "\\"));
                            let volume_present = full.ancestors().last().is_none_or(|a| a.exists());
                            if volume_present && !full.is_file() {
                                missing_rels.push(rel);
                            }
                        }
                        if !missing_rels.is_empty()
                            && let Ok(db) = boot_state.db.lock()
                        {
                            let ts = commands::now_ms();
                            for rel in missing_rels {
                                let _ = db.mark_missing(r.id, &rel, ts);
                            }
                        }
                    }
                }
                let active_keys = boot_state.db.lock().ok().and_then(|db| {
                    let _ = db.purge_expired_tombstones(
                        commands::now_ms() - core_indexer::TOMBSTONE_WINDOW_MS,
                    );
                    db.list_active_thumb_keys().ok()
                });
                if let Some(keys) = active_keys {
                    let _ = core_indexer::prune_orphan_thumbnails(
                        &boot_state.cache_dir,
                        &keys,
                        Some(Duration::from_secs(60)),
                    );
                }
                spawn_background_drain(boot_app, boot_state);
            });

            if start_canvas {
                let _ = show_canvas_blocking(app.handle(), None);
            } else if !start_in_tray {
                let _ = show_spotlight_blocking(app.handle());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building Fovea Tauri application");

    app.run(move |_app, event| {
        if let RunEvent::ExitRequested { api, .. } = event
            && !state_for_exit.exiting.load(Ordering::Relaxed)
        {
            // Keep Fovea idling silently in the tray with zero WebView2 windows.
            api.prevent_exit();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn export_bindings_to_disk() {
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/src/bindings.ts");
        if let Some(parent) = out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        export_bindings(&specta_builder(), &out);
    }

    #[test]
    fn brand_and_tray_icons_are_valid() {
        for (label, bytes) in [("dark", TRAY_ICON_DARK_PNG), ("light", TRAY_ICON_LIGHT_PNG)] {
            let img = tauri::image::Image::from_bytes(bytes)
                .unwrap_or_else(|e| panic!("failed to decode {label} tray icon: {e}"));
            assert_eq!(img.width(), 64, "{label} tray width");
            assert_eq!(img.height(), 64, "{label} tray height");
            let rgba = img.rgba();
            assert_eq!(rgba[3], 0, "{label} tray corner (0,0) must be transparent");
            let center_alpha = rgba[((32 * 64) + 32) * 4 + 3];
            assert_eq!(
                center_alpha, 255,
                "{label} tray iris center (32,32) must be opaque"
            );
        }

        let icons_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("icons");
        let ico_bytes =
            std::fs::read(icons_dir.join("icon.ico")).expect("icon.ico must exist and be readable");
        assert!(ico_bytes.len() > 6, "icon.ico too short");
        assert_eq!(
            &ico_bytes[0..6],
            &[0, 0, 1, 0, 7, 0],
            "icon.ico must contain 7 layers (16, 24, 32, 48, 64, 128, 256)"
        );

        for (file, expected_dim) in [
            ("32x32.png", 32u32),
            ("128x128.png", 128u32),
            ("128x128@2x.png", 256u32),
            ("icon.png", 512u32),
        ] {
            let opened = image::open(icons_dir.join(file))
                .unwrap_or_else(|e| panic!("failed to open {file}: {e}"));
            assert_eq!(opened.width(), expected_dim, "{file} width");
            assert_eq!(opened.height(), expected_dim, "{file} height");
        }
    }
}
