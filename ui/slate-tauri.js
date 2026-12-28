// Tauri desktop bridge: exposes window.slate via window.__TAURI__.core.invoke.
// In a regular browser tab window.__TAURI__ is absent and slate-http.js handles
// the same API against the embedded localhost server.
(() => {
  'use strict';
  if (window.slate || !window.__TAURI__ || !window.__TAURI__.core) return;

  const invoke = window.__TAURI__.core.invoke;
  const listen = window.__TAURI__.event && window.__TAURI__.event.listen;

  let localBaseUrl = null;
  invoke('get_settings')
    .then((s) => {
      if (s && s.platform === 'windows') localBaseUrl = s.browserUrl;
    })
    .catch(() => {});

  const base64ToBytes = (b64) => {
    const bin = atob(b64);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i += 1) out[i] = bin.charCodeAt(i);
    return out.buffer;
  };

  window.slate = {
    isDesktop: true,
    saveNote: (filePath, content) => invoke('save_note', { filePath: filePath || null, content }),
    flushSync: (filePath, content) => {
      invoke('save_note', { filePath: filePath || null, content }).catch(() => {});
    },
    listNotes: () => invoke('list_notes'),
    listTrash: () => invoke('list_trash'),
    readNote: (filePath) => invoke('read_note', { filePath }),
    deleteNote: (filePath) => invoke('delete_note', { filePath }),
    deleteNotes: (filePaths) => invoke('delete_notes', { filePaths }),
    restoreNote: (filePath) => invoke('restore_note', { filePath }),
    restoreNotes: (filePaths) => invoke('restore_notes', { filePaths }),
    duplicateNote: (filePath) => invoke('duplicate_note', { filePath }),
    emptyTrash: () => invoke('empty_trash'),
    orphanImagesCount: () => invoke('orphan_images_count'),
    cleanupOrphanImages: () => invoke('cleanup_orphan_images'),
    switcherState: () => invoke('switcher_state'),
    touchNote: (filePath) => invoke('touch_note', { filePath }),
    pinNote: (filePath, pinned) => invoke('pin_note', { filePath, pinned }),
    setStartup: (mode) => invoke('set_startup', { mode }),
    saveCursor: (filePath, pos, scroll) => invoke('save_cursor', { filePath, pos, scroll }),
    saveImage: (dataUrl) => invoke('save_image', { dataUrl }),
    // Prefer raw binary URL from embedded localhost server (zero base64 overhead).
    readImage: (refPath) =>
      localBaseUrl
        ? Promise.resolve(`${localBaseUrl}/api/image?path=${encodeURIComponent(refPath)}`)
        : invoke('read_image', { refPath }),
    revealNote: (filePath) => invoke('reveal_note', { filePath }),
    openFolder: () => invoke('open_folder'),
    importFont: () => invoke('import_font'),
    readFont: (file) =>
      localBaseUrl
        ? fetch(`${localBaseUrl}/fonts/${encodeURIComponent(file)}`)
            .then((r) => (r.ok ? r.arrayBuffer() : null))
            .catch(() => invoke('read_font', { file }).then((b64) => (b64 && b64.length ? base64ToBytes(b64) : null)))
        : invoke('read_font', { file }).then((b64) => (b64 && b64.length ? base64ToBytes(b64) : null)),
    getSettings: () =>
      invoke('get_settings').then((s) => {
        if (s && s.platform === 'windows') localBaseUrl = s.browserUrl;
        return s;
      }),
    setPrefs: (partial) => invoke('set_prefs', { partial }),
    chooseFolder: () => invoke('choose_folder'),
    openBrowser: () => invoke('open_browser'),
    setWindowBg: (color, textColor) =>
      invoke('set_window_bg', { color, textColor: textColor || null }).catch(() => {}),
    winMinimize: () => invoke('win_minimize').catch(() => {}),
    winToggleMaximize: () => invoke('win_toggle_maximize').catch(() => {}),
    winClose: () => invoke('win_close').catch(() => {}),
    winStartDrag: () => invoke('win_start_drag').catch(() => {}),
    onFlush: (cb) => {
      if (listen) listen('app:flush', () => cb());
    },
    onNewNote: (cb) => {
      if (listen) listen('app:new-note', () => cb());
    },
  };
})();
