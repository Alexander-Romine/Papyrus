#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod server;
mod storage;

use base64::Engine;
use serde::{Deserialize, Serialize};
use std::fs;
use std::sync::{Arc, Mutex};
use storage::{AppState, NoteEntry, SettingsSnapshot, SwitcherState};
use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State, WindowEvent};

type SharedState = Arc<AppState>;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct WindowState {
    width: Option<f64>,
    height: Option<f64>,
    x: Option<f64>,
    y: Option<f64>,
}

struct UiCache {
    last_bg: Mutex<String>,
    last_win_state: Mutex<WindowState>,
}

#[tauri::command]
fn save_note(state: State<'_, SharedState>, file_path: Option<String>, content: String) -> Option<String> {
    state.save_note(file_path, &content)
}

#[tauri::command]
fn list_notes(state: State<'_, SharedState>) -> Vec<NoteEntry> {
    state.list_notes()
}

#[tauri::command]
fn list_trash(state: State<'_, SharedState>) -> Vec<NoteEntry> {
    state.list_trash()
}

#[tauri::command]
fn read_note(state: State<'_, SharedState>, file_path: String) -> String {
    state.read_note(&file_path)
}

#[tauri::command]
fn delete_note(state: State<'_, SharedState>, file_path: String) -> serde_json::Value {
    state.delete_note(&file_path)
}

#[tauri::command]
fn delete_notes(state: State<'_, SharedState>, file_paths: Vec<String>) -> Vec<String> {
    state.delete_notes(file_paths)
}

#[tauri::command]
fn restore_note(state: State<'_, SharedState>, file_path: String) -> serde_json::Value {
    state.restore_note(&file_path)
}

#[tauri::command]
fn restore_notes(state: State<'_, SharedState>, file_paths: Vec<String>) -> Vec<String> {
    state.restore_notes(file_paths)
}

#[tauri::command]
fn duplicate_note(state: State<'_, SharedState>, file_path: String) -> Option<String> {
    state.duplicate_note(&file_path)
}

#[tauri::command]
fn empty_trash(state: State<'_, SharedState>) -> usize {
    state.empty_trash()
}

#[tauri::command]
fn orphan_images_count(state: State<'_, SharedState>) -> usize {
    state.orphan_images().len()
}

#[tauri::command]
fn cleanup_orphan_images(state: State<'_, SharedState>) -> usize {
    state.cleanup_orphan_images()
}

#[tauri::command]
fn switcher_state(state: State<'_, SharedState>) -> SwitcherState {
    state.switcher_snapshot()
}

#[tauri::command]
fn touch_note(state: State<'_, SharedState>, file_path: String) -> bool {
    state.touch_note(&file_path)
}

#[tauri::command]
fn pin_note(state: State<'_, SharedState>, file_path: String, pinned: bool) -> bool {
    state.pin_note(&file_path, pinned)
}

#[tauri::command]
fn set_startup(state: State<'_, SharedState>, mode: String) -> String {
    state.set_startup(&mode)
}

#[tauri::command]
fn save_cursor(state: State<'_, SharedState>, file_path: String, pos: usize, scroll: i64) -> bool {
    state.save_cursor(&file_path, pos, scroll)
}

#[tauri::command]
fn save_image(state: State<'_, SharedState>, data_url: String) -> serde_json::Value {
    state.save_image(&data_url)
}

#[tauri::command]
fn read_image(state: State<'_, SharedState>, ref_path: String) -> Option<String> {
    state.read_image_data_url(&ref_path)
}

#[tauri::command]
fn reveal_note(state: State<'_, SharedState>, file_path: String) {
    state.reveal_note(&file_path);
}

#[tauri::command]
fn open_folder(state: State<'_, SharedState>) {
    state.open_folder();
}

#[tauri::command]
fn import_font(state: State<'_, SharedState>) -> serde_json::Value {
    state.import_font()
}

#[tauri::command]
fn read_font(state: State<'_, SharedState>, file: String) -> Option<String> {
    state
        .read_font_bytes(&file)
        .map(|b| base64::engine::general_purpose::STANDARD.encode(b))
}

#[tauri::command]
fn get_settings(state: State<'_, SharedState>) -> SettingsSnapshot {
    state.settings_snapshot()
}

#[tauri::command]
fn set_prefs(state: State<'_, SharedState>, partial: serde_json::Value) -> serde_json::Value {
    state.set_prefs(partial)
}

#[tauri::command]
fn choose_folder(state: State<'_, SharedState>) -> serde_json::Value {
    state.choose_folder()
}

#[tauri::command]
fn open_browser(state: State<'_, SharedState>) {
    state.open_browser();
}

#[tauri::command]
fn win_minimize(window: tauri::WebviewWindow) {
    let _ = window.minimize();
}

#[tauri::command]
fn win_toggle_maximize(window: tauri::WebviewWindow) {
    if window.is_maximized().unwrap_or(false) {
        let _ = window.unmaximize();
    } else {
        let _ = window.maximize();
    }
}

#[tauri::command]
fn win_close(window: tauri::WebviewWindow) {
    let _ = window.close();
}

#[tauri::command]
fn win_start_drag(window: tauri::WebviewWindow) {
    let _ = window.start_dragging();
}

fn parse_hex(color: &str) -> Option<(u8, u8, u8)> {
    if color.len() != 7 || !color.starts_with('#') {
        return None;
    }
    Some((
        u8::from_str_radix(&color[1..3], 16).ok()?,
        u8::from_str_radix(&color[3..5], 16).ok()?,
        u8::from_str_radix(&color[5..7], 16).ok()?,
    ))
}

#[tauri::command]
fn set_window_bg(window: tauri::WebviewWindow, cache: State<'_, UiCache>, color: String, text_color: Option<String>) {
    let Some(bg) = parse_hex(&color) else {
        return;
    };
    let fg_str = text_color.as_deref().unwrap_or("");
    let cache_key = format!("{color}|{fg_str}");
    let mut last = cache.last_bg.lock().unwrap();
    if *last == cache_key {
        return;
    }
    let _ = window.set_background_color(Some(tauri::window::Color(bg.0, bg.1, bg.2, 255)));
    *last = cache_key;
}

fn load_window_state(state: &AppState) -> WindowState {
    fs::read_to_string(state.data_dir.join("window-state.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_window_state(window: &tauri::Window, state: &AppState, cache: &UiCache) {
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    if let (Ok(size), Ok(pos)) = (window.outer_size(), window.outer_position()) {
        let scale = window.scale_factor().unwrap_or(1.0);
        let ws = WindowState {
            width: Some((size.width as f64 / scale).round()),
            height: Some((size.height as f64 / scale).round()),
            x: Some((pos.x as f64 / scale).round()),
            y: Some((pos.y as f64 / scale).round()),
        };
        let mut prev = cache.last_win_state.lock().unwrap();
        if *prev == ws {
            return;
        }
        if let Ok(json) = serde_json::to_vec(&ws) {
            let _ = fs::write(state.data_dir.join("window-state.json"), json);
            *prev = ws;
        }
    }
}

#[cfg(windows)]
fn trim_working_set() {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn SetProcessWorkingSetSize(process: isize, min: usize, max: usize) -> i32;
    }
    unsafe {
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        return;
    }
    // Window was destroyed on close-to-tray to free WebView2 RAM — recreate maximized cleanly.
    if let Some(cfg) = app.config().app.windows.first() {
        if let Ok(win) = tauri::WebviewWindowBuilder::from_config(app, cfg).and_then(|b| b.build()) {
            let _ = win.maximize();
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
}

fn main() {
    let state = Arc::new(AppState::new());
    let initial_ws = load_window_state(&state);
    server::start_server(Arc::clone(&state));
    AppState::start_background_tasks(Arc::clone(&state));
    let hide_on_launch = std::env::args().any(|a| a == "--background-start" || a == "--open-to-browser");

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app);
            let _ = app.emit("app:new-note", ());
        }))
        .manage(Arc::clone(&state))
        .manage(UiCache {
            last_bg: Mutex::new(String::new()),
            last_win_state: Mutex::new(initial_ws.clone()),
        })
        .invoke_handler(tauri::generate_handler![
            save_note,
            list_notes,
            list_trash,
            read_note,
            delete_note,
            delete_notes,
            restore_note,
            restore_notes,
            duplicate_note,
            empty_trash,
            orphan_images_count,
            cleanup_orphan_images,
            switcher_state,
            touch_note,
            pin_note,
            set_startup,
            save_cursor,
            save_image,
            read_image,
            reveal_note,
            open_folder,
            import_font,
            read_font,
            get_settings,
            set_prefs,
            choose_folder,
            open_browser,
            set_window_bg,
            win_minimize,
            win_toggle_maximize,
            win_close,
            win_start_drag,
        ])
        .setup(move |app| {
            server::set_app_handle(app.handle().clone());
            if let Some(win) = app.get_webview_window("main") {
                if !hide_on_launch {
                    let _ = win.maximize();
                    let _ = win.show();
                    let _ = win.set_focus();
                } else {
                    // Background start: keep tray + localhost alive with ZERO WebView2 RAM.
                    let _ = win.destroy();
                    #[cfg(windows)]
                    trim_working_set();
                }
            }

            let open_item = MenuItemBuilder::with_id("open", "Open Papyrus").build(app)?;
            let sep = PredefinedMenuItem::separator(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "Quit").build(app)?;
            let menu = MenuBuilder::new(app)
                .items(&[&open_item, &sep, &quit_item])
                .build()?;

            if let Some(icon) = app.default_window_icon().cloned() {
                let _ = TrayIconBuilder::new()
                    .icon(icon)
                    .tooltip("Papyrus")
                    .menu(&menu)
                    .on_menu_event(|app, event| match event.id().as_ref() {
                        "open" => show_main(app),
                        "quit" => {
                            let st = app.state::<SharedState>();
                            let _ = app.emit("app:flush", ());
                            st.flush_switcher();
                            app.exit(0);
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            show_main(tray.app_handle());
                        }
                    })
                    .build(app)?;
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<SharedState>();
                let cache = window.state::<UiCache>();
                let _ = window.emit("app:flush", ());
                state.flush_switcher();
                save_window_state(window, &state, &cache);
                let _ = window.hide();
                let win_clone = window.clone();
                std::thread::spawn(move || {
                    // Let any final in-flight save finish, then destroy WebView2 to free ~200+ MB RAM.
                    std::thread::sleep(std::time::Duration::from_millis(250));
                    #[cfg(windows)]
                    {
                        let _ = win_clone.destroy();
                        trim_working_set();
                    }
                    #[cfg(not(windows))]
                    win_clone.app_handle().exit(0);
                });
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while running Papyrus")
        .run(|_app, _event| {
            // Keep the process alive in the tray (and serving localhost:7331) when
            // the window is destroyed to free WebView2 memory.
            #[cfg(windows)]
            if let tauri::RunEvent::ExitRequested { api, code, .. } = _event {
                if code.is_none() {
                    api.prevent_exit();
                }
            }
        });
}
