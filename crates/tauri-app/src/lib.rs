pub mod commands;
pub mod state;
pub mod thumb_protocol;

use commands::{
    BoardUpdatedEvent, IndexingProgressEvent, ModelDownloadProgressEvent, add_watched_folder,
    cancel_model_download, copy_unit_text, create_board, delete_board, dismiss_canvas,
    dismiss_spotlight, get_app_status, get_board_detail, get_model_status, get_unit_detail,
    list_boards, open_canvas, open_spotlight, open_unit, pin_unit_to_board,
    populate_board_from_index, remove_board_node, remove_watched_folder, rename_board,
    reveal_unit, search_assets, search_by_clipboard_image, search_by_image_bytes,
    set_global_shortcut, start_model_download, update_board_node_note, update_board_nodes_layout,
};
use specta_typescript::Typescript;
use state::AppState;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tauri_specta::{Builder, ErrorHandlingMode, collect_commands, collect_events};

pub fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .error_handling(ErrorHandlingMode::Result)
        .dangerously_cast_bigints_to_number()
        .commands(collect_commands![
            get_app_status,
            search_assets,
            search_by_image_bytes,
            search_by_clipboard_image,
            get_unit_detail,
            copy_unit_text,
            open_unit,
            reveal_unit,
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
            get_model_status,
            start_model_download,
            cancel_model_download,
        ])
        .events(collect_events![
            IndexingProgressEvent,
            BoardUpdatedEvent,
            ModelDownloadProgressEvent
        ])
}

pub fn export_bindings(builder: &Builder<tauri::Wry>, out_path: &Path) {
    builder
        .export(Typescript::default(), out_path)
        .expect("failed to export tauri-specta TypeScript bindings");
}

pub fn show_spotlight(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("spotlight") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }

    let _ = WebviewWindowBuilder::new(app, "spotlight", WebviewUrl::App("index.html".into()))
        .title("Fovea")
        .inner_size(940.0, 620.0)
        .min_inner_size(680.0, 460.0)
        .center()
        .decorations(true)
        .focused(true)
        .build();
}

pub fn show_canvas(app: &AppHandle, board_id: Option<i64>) {
    if let Some(win) = app.get_webview_window("canvas") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }

    let url = match board_id {
        Some(id) => format!("index.html#canvas?board={id}"),
        None => "index.html#canvas".to_string(),
    };

    let _ = WebviewWindowBuilder::new(app, "canvas", WebviewUrl::App(url.into()))
        .title("Fovea — Spatial Board")
        .inner_size(1280.0, 820.0)
        .min_inner_size(800.0, 560.0)
        .center()
        .decorations(true)
        .focused(true)
        .build();
}

pub fn toggle_spotlight(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("spotlight") {
        if win.is_focused().unwrap_or(false) {
            let _ = win.close();
        } else {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
    } else {
        show_spotlight(app);
    }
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
                        toggle_spotlight(app);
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
                .tooltip("Fovea — Local Visual Memory")
                .menu(&menu)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, ev| match ev.id.as_ref() {
                    "open" => show_spotlight(app),
                    "canvas" => show_canvas(app, None),
                    "quit" => {
                        let st = app.state::<Arc<AppState>>();
                        st.exiting.store(true, Ordering::Relaxed);
                        if let Ok(mut w) = st.worker.lock() {
                            w.shutdown();
                        }
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, ev| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = ev
                    {
                        toggle_spotlight(tray.app_handle());
                    }
                });
            if let Some(icon) = app.default_window_icon().cloned() {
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

            // 60s idle watchdog for the disposable memex-worker.exe subprocess.
            let wd_state = Arc::clone(&state_for_setup);
            std::thread::spawn(move || {
                loop {
                    std::thread::sleep(Duration::from_secs(10));
                    if wd_state.exiting.load(Ordering::Relaxed) {
                        break;
                    }
                    if let Ok(mut w) = wd_state.worker.lock() {
                        w.shutdown_if_idle(Duration::from_secs(60));
                    }
                }
            });

            if start_canvas {
                show_canvas(app.handle(), None);
            } else if !start_in_tray {
                show_spotlight(app.handle());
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
}
