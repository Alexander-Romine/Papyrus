# Papyrus

A lightweight, distraction-free writing app for Windows, macOS, and Linux built with **Tauri v2**, **Rust**, and vanilla HTML/CSS/JS.

![Papyrus editor with sample text](screenshot.png)

Illustration rendered from the app interface with sample text.

## Download and install

**[Download the latest Papyrus release](https://github.com/Alexander-Romine/Papyrus/releases/latest)**. Under **Assets**, choose the file for your operating system. [All releases](https://github.com/Alexander-Romine/Papyrus/releases) are available if you need an older version.

### Windows (x64)

1. Download the file ending in `_x64-setup.exe` and run it. The `_x64_en-US.msi` file is an alternative installer.
2. Follow the installer prompts, then open **Papyrus** from the Start menu.

For the portable version, download `Papyrus-Portable-<version>.exe` and run it directly. Windows builds require [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/en-us/microsoft-edge/webview2/).

### macOS (Apple silicon and Intel)

1. Download the file ending in `_universal.dmg` and open it.
2. Drag **Papyrus** into **Applications**, then eject the disk image.
3. Open **Papyrus** from Applications.

The app is ad hoc signed and has no Apple notarization. If macOS blocks the first launch because it cannot verify the developer, confirm you downloaded it from the official release. Then open **System Settings > Privacy & Security**, click **Open Anyway**, and confirm. See [Apple?s instructions for opening an app that hasn?t been notarized](https://support.apple.com/en-us/102445).

### Linux (x86-64)

Packages are built on Ubuntu 22.04. Choose the Debian package for a compatible Debian or Ubuntu system, or use the AppImage to run without installing.

**Debian package.** Download the `_amd64.deb` file. In a terminal opened in your download folder, install it with the following command, replacing the filename if you downloaded a different version. Then launch **Papyrus** from your applications menu.

```sh
sudo apt install ./Papyrus_1.6.3_amd64.deb
```

**AppImage.** Download the `_amd64.AppImage` file. Open a terminal in your download folder, make the file executable, and run it. Use the filename you downloaded.

```sh
chmod +x Papyrus_1.6.3_amd64.AppImage
./Papyrus_1.6.3_amd64.AppImage
```

If you see a FUSE error, follow the [AppImage FUSE guide](https://docs.appimage.org/user-guide/troubleshooting/fuse.html) for your distribution.

## Features

- Notes save atomically as plain `.txt` files 600ms after you pause typing
- Paste or drop screenshots inline; images live in an `images` folder next to your notes
- Visual Notes browser (`Ctrl+P`) grouped by **Pinned**, **Today**, **Yesterday**, and older dates, with the newest edits first
- Right-click a note to pin or unpin, duplicate, or move it to Trash. Use **Select** mode to delete or restore multiple notes.
- Settings (`Ctrl+,`) for themes, fonts (system, imported `.ttf/.otf/.woff/.woff2`), line spacing, writing column width, notes folder, and startup mode
- On Windows, closed windows stay available in the system tray, and Settings can launch Papyrus when you sign in.
- Notes in Trash can be restored and are automatically removed after 30 days.
- Embedded localhost server (`127.0.0.1:7331+`) so the same notes work in a browser tab

## Shortcuts

- Press `Ctrl+N` to create a new page
- Press `Ctrl+P` to open the Notes browser
- Press `Ctrl+,` to open Settings
- Press `Esc` to close an overlay

On macOS, use Command for the Control shortcuts above.

## Structure

- `ui/` contains the vanilla HTML, CSS, and JavaScript frontend (`slate-tauri.js` for desktop IPC, `slate-http.js` for browser tabs)
- `src-tauri/src/main.rs` handles the Tauri v2 window, tray icon, and IPC commands
- `src-tauri/src/storage.rs` handles atomic notes storage, trash, pins/cursors, images, font parser, settings, and native dialogs
- `src-tauri/src/server.rs` runs the embedded `127.0.0.1:7331+` server for browser access

## Build

Install Rust and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your platform.

```powershell
cd src-tauri
cargo build --release
```

The executable is written to `src-tauri/target/release/`. To build an installable package, run `npx @tauri-apps/cli@2.13.1 build` from the repository root.

## License

[MIT](LICENSE)
