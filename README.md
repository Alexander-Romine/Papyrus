# Papyrus

A lightweight, distraction-free writing app for Windows built with **Tauri v2**, **Rust**, and vanilla HTML/CSS/JS.

![Papyrus screenshot](screenshot.png)

## Features

- Notes save atomically as plain `.txt` files 600ms after you pause typing
- Paste or drop screenshots inline; images live in an `images` folder next to your notes
- Visual Notes browser (`Ctrl+P`) grouped by **Pinned**, **Today**, **Yesterday**, and older dates — newest modified first
- Hover checkboxes & **Select** mode for fast multi-delete and batch restore from **Trash**
- Settings (`Ctrl+,`) for themes, fonts (system, imported `.ttf/.otf/.woff/.woff2`), line spacing, notes folder, and startup mode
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
