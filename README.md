# Papyrus

A lightweight, distraction-free writing app for Windows, macOS, and Linux built with **Tauri v2**, **Rust**, and vanilla HTML/CSS/JS.

![Papyrus editor with sample text](screenshot.png)

Illustration rendered from the app interface with sample text.

## Features

- Notes save atomically as plain `.txt` files 600ms after you pause typing
- Paste or drop screenshots inline; images live in an `images` folder next to your notes
- Visual Notes browser (`Ctrl+P`) grouped by **Pinned**, **Today**, **Yesterday**, and older dates — newest modified first
- Right-click a note to pin or unpin, duplicate, or move it to Trash. Use **Select** mode to delete or restore multiple notes.
- Settings (`Ctrl+,`) for themes, fonts (system, imported `.ttf/.otf/.woff/.woff2`), line spacing, writing column width, notes folder, and startup mode
- On Windows, closed windows stay available in the system tray. Notes in Trash can be restored and are automatically removed after 30 days.
- Embedded localhost server (`127.0.0.1:7331+`) so the same notes work in a browser tab

## Downloads

Choose a package from [GitHub Releases](https://github.com/Alexander-Romine/Papyrus/releases/latest).

- **macOS** uses a universal DMG for Apple silicon and Intel. The GitHub build does not include Apple Developer ID signing or notarization.
- **Linux** includes x86-64 Debian and AppImage packages built on Ubuntu 22.04.
- **Windows** includes x64 EXE and MSI installers and a portable executable.

The in-app launch-on-startup setting is available on Windows.

## Shortcuts

- `Ctrl+N` — New page
- `Ctrl+P` — Notes browser
- `Ctrl+,` — Settings
- `Esc` — Close overlay

On macOS, use Command for the Control shortcuts above.

## Structure

- `ui/` — Vanilla HTML, CSS, and JavaScript frontend (`slate-tauri.js` for desktop IPC, `slate-http.js` for browser tabs)
- `src-tauri/src/main.rs` — Tauri v2 window, tray icon, and IPC commands
- `src-tauri/src/storage.rs` — Atomic notes storage, trash, pins/cursors, images, font parser, settings, and native dialogs
- `src-tauri/src/server.rs` — Hardened embedded `127.0.0.1:7331+` server for browser access

## Build

Install Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform.

```powershell
cd src-tauri
cargo build --release
```

The executable is written to `src-tauri/target/release/`. To build an installable package, run `npx @tauri-apps/cli@2.13.1 build` from the repository root.

## License

[MIT](LICENSE)
