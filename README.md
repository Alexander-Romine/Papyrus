# Papyrus

A lightweight, distraction-free writing app for Windows built with **Tauri v2**, **Rust**, and vanilla HTML/CSS/JS.

![Papyrus editor with sample text](screenshot.png)

Illustration rendered from the app interface with sample text.

## Features

- Notes save atomically as plain `.txt` files 600ms after you pause typing
- Paste or drop screenshots inline; images live in an `images` folder next to your notes
- Visual Notes browser (`Ctrl+P`) grouped by **Pinned**, **Today**, **Yesterday**, and older dates — newest modified first
- Right-click a note to pin or unpin, duplicate, or move it to Trash. Use **Select** mode to delete or restore multiple notes.
- Settings (`Ctrl+,`) for themes, fonts (system, imported `.ttf/.otf/.woff/.woff2`), line spacing, writing column width, notes folder, and startup mode
- Closed windows stay available in the system tray. Notes in Trash can be restored and are automatically removed after 30 days.
- Embedded localhost server (`127.0.0.1:7331+`) so the same notes work in a browser tab

## Shortcuts

- `Ctrl+N` — New page
- `Ctrl+P` — Notes browser
- `Ctrl+,` — Settings
- `Esc` — Close overlay

## Structure

- `ui/` — Vanilla HTML, CSS, and JavaScript frontend (`slate-tauri.js` for desktop IPC, `slate-http.js` for browser tabs)
- `src-tauri/src/main.rs` — Tauri v2 window, tray icon, and IPC commands
- `src-tauri/src/storage.rs` — Atomic notes storage, trash, pins/cursors, images, font parser, settings, and native dialogs
- `src-tauri/src/server.rs` — Hardened embedded `127.0.0.1:7331+` server for browser access

## Build

Requires Rust (`cargo`) and Microsoft Edge WebView2 (preinstalled on Windows 11).

```powershell
cd src-tauri
cargo build --release
```

The standalone executable is written to `src-tauri/target/release/papyrus.exe`.

## License

[MIT](LICENSE)
