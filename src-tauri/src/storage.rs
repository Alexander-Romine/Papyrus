use base64::Engine;
use flate2::read::ZlibDecoder;
use rfd::{FileDialog, MessageButtons, MessageDialog, MessageDialogResult, MessageLevel};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TRASH_MAX_AGE_MS: u64 = 30 * 24 * 3600 * 1000;
const HEAD_BYTES: usize = 800;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ImportedFont {
    pub family: String,
    pub file: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomTheme {
    pub bg: String,
    pub text: String,
    pub accent: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub notes_dir: String,
    #[serde(default)]
    pub legacy_dirs: Vec<String>,
    #[serde(default)]
    pub theme: Option<String>,
    #[serde(default)]
    pub font: Option<String>,
    #[serde(default)]
    pub font_size: Option<u32>,
    #[serde(default)]
    pub line_spacing: Option<f64>,
    #[serde(default)]
    pub imported_fonts: Vec<ImportedFont>,
    #[serde(default)]
    pub launch_on_startup: bool,
    #[serde(default)]
    pub custom_theme: Option<CustomTheme>,
    #[serde(default)]
    pub column_width: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSnapshot {
    pub platform: &'static str,
    pub notes_dir: String,
    pub legacy_dirs: Vec<String>,
    pub theme: Option<String>,
    pub font: Option<String>,
    pub font_size: Option<u32>,
    pub line_spacing: Option<f64>,
    pub imported_fonts: Vec<ImportedFont>,
    pub launch_on_startup: bool,
    pub custom_theme: Option<CustomTheme>,
    pub column_width: Option<String>,
    pub browser_url: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FrecencyEntry {
    pub count: u64,
    pub last: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CursorEntry {
    pub pos: usize,
    pub scroll: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwitcherState {
    #[serde(default)]
    pub frecency: HashMap<String, FrecencyEntry>,
    #[serde(default)]
    pub pins: Vec<String>,
    #[serde(default = "default_startup")]
    pub startup: String,
    #[serde(default)]
    pub cursors: HashMap<String, CursorEntry>,
}

fn default_startup() -> String {
    "last".to_string()
}

impl Default for SwitcherState {
    fn default() -> Self {
        Self {
            frecency: HashMap::new(),
            pins: Vec::new(),
            startup: default_startup(),
            cursors: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteEntry {
    pub file_path: String,
    pub name: String,
    pub mtime: u64,
    pub size: u64,
    pub title: String,
    pub preview: String,
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub settings: Mutex<Settings>,
    pub switcher: Mutex<SwitcherState>,
    note_cache: Mutex<HashMap<String, NoteEntry>>,
    switcher_dirty: (Mutex<bool>, Condvar),
    pub browser_url: Mutex<Option<String>>,
}

impl AppState {
    pub fn new() -> Self {
        let data_dir = config_dir().join("Papyrus");
        let _ = fs::create_dir_all(&data_dir);
        let settings = load_settings(&data_dir);
        let switcher = load_switcher(&data_dir);
        let state = Self {
            data_dir,
            settings: Mutex::new(settings),
            switcher: Mutex::new(switcher),
            note_cache: Mutex::new(HashMap::new()),
            switcher_dirty: (Mutex::new(false), Condvar::new()),
            browser_url: Mutex::new(None),
        };
        state.ensure_notes_dir();
        state
    }

    pub fn start_background_tasks(state: Arc<Self>) {
        // Defer non-critical startup work so the HTTP server & window come up first.
        let maint = Arc::clone(&state);
        thread::spawn(move || {
            maint.purge_trash();
            maint.apply_launch_on_startup();
        });
        // Zero-wakeup Condvar flusher: sleeps infinitely while idle (0% CPU).
        thread::spawn(move || {
            let (lock, cvar) = &state.switcher_dirty;
            loop {
                let mut dirty = lock.lock().unwrap();
                while !*dirty {
                    dirty = cvar.wait(dirty).unwrap();
                }
                drop(dirty);
                thread::sleep(Duration::from_secs(2));
                state.flush_switcher();
            }
        });
    }

    pub fn flush_switcher(&self) {
        let (lock, _) = &self.switcher_dirty;
        let should_save = {
            let mut dirty = lock.lock().unwrap();
            if *dirty {
                *dirty = false;
                true
            } else {
                false
            }
        };
        if should_save {
            let st = self.switcher.lock().unwrap();
            self.save_switcher_locked(&st);
        }
    }

    fn mark_switcher_dirty(&self) {
        let (lock, cvar) = &self.switcher_dirty;
        let mut dirty = lock.lock().unwrap();
        if !*dirty {
            *dirty = true;
            cvar.notify_one();
        }
    }

    pub fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn switcher_path(&self) -> PathBuf {
        self.data_dir.join("switcher.json")
    }

    pub fn fonts_dir(&self) -> PathBuf {
        self.data_dir.join("Fonts")
    }

    pub fn notes_dir(&self) -> PathBuf {
        PathBuf::from(&self.settings.lock().unwrap().notes_dir)
    }

    pub fn ensure_notes_dir(&self) {
        let _ = fs::create_dir_all(self.notes_dir());
    }

    fn all_note_dirs(&self) -> Vec<PathBuf> {
        let s = self.settings.lock().unwrap();
        let mut out = Vec::with_capacity(1 + s.legacy_dirs.len());
        for d in std::iter::once(&s.notes_dir).chain(s.legacy_dirs.iter()) {
            let norm = normalize_path(Path::new(d));
            if !out.contains(&norm) {
                out.push(norm);
            }
        }
        out
    }

    pub fn within_note_dirs(&self, file_path: &str) -> bool {
        let target_norm = normalize_path(Path::new(file_path));
        let s = self.settings.lock().unwrap();
        std::iter::once(&s.notes_dir)
            .chain(s.legacy_dirs.iter())
            .any(|dir| {
                let dir_norm = normalize_path(Path::new(dir));
                target_norm.starts_with(&dir_norm) && target_norm != dir_norm
            })
    }

    pub fn save_settings_locked(&self, s: &Settings) {
        if let Ok(json) = serde_json::to_vec_pretty(s) {
            let _ = write_atomic(&self.settings_path(), &json);
        }
    }

    pub fn save_switcher_locked(&self, st: &SwitcherState) {
        if let Ok(json) = serde_json::to_vec(st) {
            let _ = write_atomic(&self.switcher_path(), &json);
        }
    }

    pub fn settings_snapshot(&self) -> SettingsSnapshot {
        let s = self.settings.lock().unwrap().clone();
        let browser_url = self.browser_url.lock().unwrap().clone();
        SettingsSnapshot {
            platform: std::env::consts::OS,
            notes_dir: s.notes_dir,
            legacy_dirs: s.legacy_dirs,
            theme: s.theme,
            font: s.font,
            font_size: s.font_size,
            line_spacing: s.line_spacing,
            imported_fonts: s.imported_fonts,
            launch_on_startup: s.launch_on_startup,
            custom_theme: s.custom_theme,
            column_width: s.column_width,
            browser_url,
        }
    }

    pub fn set_prefs(&self, partial: serde_json::Value) -> serde_json::Value {
        let mut changed = false;
        #[allow(unused_mut)]
        let mut startup_changed = false;
        let mut s = self.settings.lock().unwrap();

        if let Some(obj) = partial.as_object() {
            if let Some(theme) = obj.get("theme").and_then(|v| v.as_str()) {
                if !theme.is_empty() && s.theme.as_deref() != Some(theme) {
                    s.theme = Some(theme.to_string());
                    changed = true;
                }
            }
            if let Some(cw) = obj.get("columnWidth").and_then(|v| v.as_str()) {
                if matches!(cw, "narrow" | "medium" | "wide") {
                    let next = Some(cw.to_string());
                    if s.column_width != next {
                        s.column_width = next;
                        changed = true;
                    }
                }
            }
            if let Some(ct) = obj.get("customTheme").and_then(|v| v.as_object()) {
                let bg = ct.get("bg").and_then(|v| v.as_str()).unwrap_or("");
                let text = ct.get("text").and_then(|v| v.as_str()).unwrap_or("");
                let accent = ct.get("accent").and_then(|v| v.as_str()).unwrap_or("");
                if is_hex_color(bg) && is_hex_color(text) && is_hex_color(accent) {
                    let next = Some(CustomTheme {
                        bg: bg.to_string(),
                        text: text.to_string(),
                        accent: accent.to_string(),
                    });
                    if s.custom_theme != next {
                        s.custom_theme = next;
                        changed = true;
                    }
                }
            }
            #[cfg(windows)]
            if let Some(on) = obj.get("launchOnStartup").and_then(|v| v.as_bool()) {
                if s.launch_on_startup != on {
                    s.launch_on_startup = on;
                    changed = true;
                    startup_changed = true;
                }
            }
            if let Some(font) = obj.get("font").and_then(|v| v.as_str()) {
                let clipped: String = font.chars().take(80).collect();
                if s.font.as_deref() != Some(clipped.as_str()) {
                    s.font = Some(clipped);
                    changed = true;
                }
            }
            if let Some(sz) = obj.get("fontSize").and_then(|v| v.as_f64()) {
                if (10.0..=48.0).contains(&sz) {
                    let v = sz.round() as u32;
                    if s.font_size != Some(v) {
                        s.font_size = Some(v);
                        changed = true;
                    }
                }
            }
            if let Some(ls) = obj.get("lineSpacing").and_then(|v| v.as_f64()) {
                if (1.0..=3.0).contains(&ls) {
                    let v = (ls * 100.0).round() / 100.0;
                    if s.line_spacing != Some(v) {
                        s.line_spacing = Some(v);
                        changed = true;
                    }
                }
            }
            if let Some(arr) = obj.get("importedFonts").and_then(|v| v.as_array()) {
                let mut deduped: Vec<ImportedFont> = Vec::with_capacity(arr.len());
                let mut seen = HashSet::with_capacity(arr.len());
                for item in arr {
                    let family = item.get("family").and_then(|v| v.as_str()).unwrap_or("").trim();
                    let file = item.get("file").and_then(|v| v.as_str()).unwrap_or("");
                    if family.is_empty() || !is_valid_font_filename(file) {
                        continue;
                    }
                    let fam: String = family.chars().take(60).collect();
                    if seen.insert(fam.clone()) {
                        deduped.push(ImportedFont {
                            family: fam,
                            file: file.to_string(),
                        });
                    }
                }
                let keep: HashSet<&str> = deduped.iter().map(|f| f.file.as_str()).collect();
                for old in &s.imported_fonts {
                    if !keep.contains(old.file.as_str()) {
                        let _ = fs::remove_file(self.fonts_dir().join(&old.file));
                    }
                }
                if deduped != s.imported_fonts {
                    s.imported_fonts = deduped;
                    changed = true;
                }
            }
        }

        if changed {
            self.save_settings_locked(&s);
        }
        let resp = serde_json::json!({
            "theme": s.theme,
            "font": s.font,
            "fontSize": s.font_size,
            "lineSpacing": s.line_spacing,
            "launchOnStartup": s.launch_on_startup,
            "customTheme": s.custom_theme,
            "columnWidth": s.column_width,
        });
        drop(s);
        if startup_changed {
            self.apply_launch_on_startup();
        }
        resp
    }

    pub fn apply_launch_on_startup(&self) {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            #[link(name = "advapi32")]
            extern "system" {
                fn RegCreateKeyExW(
                    hkey: isize,
                    sub_key: *const u16,
                    reserved: u32,
                    class: *const u16,
                    options: u32,
                    sam_desired: u32,
                    security_attrs: *const core::ffi::c_void,
                    phk_result: *mut isize,
                    disposition: *mut u32,
                ) -> i32;
                fn RegSetValueExW(
                    hkey: isize,
                    value_name: *const u16,
                    reserved: u32,
                    value_type: u32,
                    data: *const u8,
                    cb_data: u32,
                ) -> i32;
                fn RegDeleteValueW(hkey: isize, value_name: *const u16) -> i32;
                fn RegCloseKey(hkey: isize) -> i32;
            }
            const HKEY_CURRENT_USER: isize = -2147483647; // 0x80000001
            const KEY_SET_VALUE: u32 = 0x0002;
            const REG_SZ: u32 = 1;

            let on = self.settings.lock().unwrap().launch_on_startup;
            let subkey: Vec<u16> = "Software\\Microsoft\\Windows\\CurrentVersion\\Run\0"
                .encode_utf16()
                .collect();
            let name: Vec<u16> = "Papyrus\0".encode_utf16().collect();
            let mut hkey: isize = 0;
            unsafe {
                if RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    subkey.as_ptr(),
                    0,
                    std::ptr::null(),
                    0,
                    KEY_SET_VALUE,
                    std::ptr::null(),
                    &mut hkey,
                    std::ptr::null_mut(),
                ) == 0
                {
                    if on {
                        if let Ok(exe) = std::env::current_exe() {
                            let mut cmd: Vec<u16> = vec![b'"' as u16];
                            cmd.extend(exe.as_os_str().encode_wide());
                            cmd.extend("\" --background-start\0".encode_utf16());
                            let _ = RegSetValueExW(
                                hkey,
                                name.as_ptr(),
                                0,
                                REG_SZ,
                                cmd.as_ptr() as *const u8,
                                (cmd.len() * 2) as u32,
                            );
                        }
                    } else {
                        let _ = RegDeleteValueW(hkey, name.as_ptr());
                    }
                    let _ = RegCloseKey(hkey);
                }
            }
        }
    }

    pub fn save_note(&self, file_path: Option<String>, content: &str) -> Option<String> {
        if content.trim().is_empty() {
            return file_path;
        }
        self.ensure_notes_dir();
        if let Some(fp) = file_path.as_deref() {
            if !fp.is_empty() && self.within_note_dirs(fp) {
                return write_atomic(Path::new(fp), content.as_bytes())
                    .ok()
                    .map(|_| {
                        self.note_cache.lock().unwrap().remove(fp);
                        fp.to_string()
                    });
            }
        }
        let target = new_file_path(&self.notes_dir(), &title_from(content));
        write_atomic(&target, content.as_bytes())
            .ok()
            .map(|_| target.to_string_lossy().to_string())
    }

    pub fn read_note(&self, file_path: &str) -> String {
        if !self.within_note_dirs(file_path) {
            return String::new();
        }
        fs::read_to_string(file_path).unwrap_or_default()
    }

    fn iter_note_files(&self) -> Vec<(PathBuf, String, u64, u64)> {
        let mut out = Vec::new();
        for dir in self.all_note_dirs() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if !is_note_file(&name) {
                    continue;
                }
                let Ok(meta) = entry.metadata() else {
                    continue;
                };
                if !meta.is_file() {
                    continue;
                }
                out.push((entry.path(), name, mtime_ms(&meta), meta.len()));
            }
        }
        out
    }

    pub fn list_notes(&self) -> Vec<NoteEntry> {
        let files = self.iter_note_files();
        let mut cache = self.note_cache.lock().unwrap();
        let mut out = Vec::with_capacity(files.len());
        let mut seen = HashSet::with_capacity(files.len());
        let mut buf = [0u8; HEAD_BYTES];
        for (path, name, mtime, size) in files {
            let fp = path.to_string_lossy().to_string();
            seen.insert(fp.clone());
            if let Some(cached) = cache.get(&fp) {
                if cached.mtime == mtime && cached.size == size {
                    out.push(cached.clone());
                    continue;
                }
            }
            let head = read_head(&path, &mut buf);
            let entry = NoteEntry {
                file_path: fp.clone(),
                title: title_of(&head, &name),
                preview: clean_text(&head).chars().take(200).collect(),
                name,
                mtime,
                size,
            };
            cache.insert(fp, entry.clone());
            out.push(entry);
        }
        cache.retain(|k, _| seen.contains(k));
        drop(cache);
        out.sort_unstable_by(|a, b| b.mtime.cmp(&a.mtime));
        out
    }

    fn trash_dir(&self) -> PathBuf {
        self.notes_dir().join(".trash")
    }

    fn move_to_trash_no_prompt(&self, file_path: &str) -> Option<String> {
        if !self.within_note_dirs(file_path) {
            return None;
        }
        let src = Path::new(file_path);
        let base = src.file_name()?.to_string_lossy().to_string();
        if !is_note_file(&base) {
            return None;
        }
        if src.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) == Some(".trash") {
            return None;
        }
        let tdir = self.trash_dir();
        fs::create_dir_all(&tdir).ok()?;
        let stamp = timestamp_now();
        let dst = unique_path(&tdir, &format!("{stamp} - {base}"));
        if move_file(src, &dst) {
            Some(dst.to_string_lossy().to_string())
        } else {
            None
        }
    }

    pub fn delete_note(&self, file_path: &str) -> serde_json::Value {
        match self.move_to_trash_no_prompt(file_path) {
            Some(dst) => serde_json::Value::String(dst),
            None => serde_json::Value::Bool(false),
        }
    }

    pub fn delete_notes(&self, file_paths: Vec<String>) -> Vec<String> {
        let mut seen = HashSet::with_capacity(file_paths.len());
        file_paths
            .into_iter()
            .filter(|fp| seen.insert(fp.clone()))
            .filter_map(|fp| self.move_to_trash_no_prompt(&fp))
            .collect()
    }

    pub fn list_trash(&self) -> Vec<NoteEntry> {
        let tdir = self.trash_dir();
        let Ok(entries) = fs::read_dir(&tdir) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut buf = [0u8; HEAD_BYTES];
        for entry in entries.flatten() {
            let raw_name = entry.file_name().to_string_lossy().to_string();
            if !is_note_file(&raw_name) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if !meta.is_file() {
                continue;
            }
            let path = entry.path();
            let original = strip_timestamp_prefix(&raw_name);
            let head = read_head(&path, &mut buf);
            out.push(NoteEntry {
                file_path: path.to_string_lossy().to_string(),
                title: title_of(&head, original),
                preview: clean_text(&head).chars().take(200).collect(),
                name: original.to_string(),
                mtime: mtime_ms(&meta),
                size: meta.len(),
            });
        }
        out.sort_unstable_by(|a, b| b.mtime.cmp(&a.mtime));
        out
    }

    pub fn restore_note(&self, file_path: &str) -> serde_json::Value {
        if !self.within_note_dirs(file_path) {
            return serde_json::Value::Bool(false);
        }
        let src = Path::new(file_path);
        if src.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) != Some(".trash") {
            return serde_json::Value::Bool(false);
        }
        let base = match src.file_name() {
            Some(n) => n.to_string_lossy().to_string(),
            None => return serde_json::Value::Bool(false),
        };
        let original = strip_timestamp_prefix(&base);
        if original.is_empty() || original.starts_with('.') {
            return serde_json::Value::Bool(false);
        }
        let dst = unique_path(&self.notes_dir(), original);
        if move_file(src, &dst) {
            serde_json::Value::String(dst.to_string_lossy().to_string())
        } else {
            serde_json::Value::Bool(false)
        }
    }

    pub fn restore_notes(&self, file_paths: Vec<String>) -> Vec<String> {
        file_paths
            .into_iter()
            .filter_map(|fp| self.restore_note(&fp).as_str().map(|s| s.to_string()))
            .collect()
    }

    pub fn duplicate_note(&self, file_path: &str) -> Option<String> {
        if !self.within_note_dirs(file_path) {
            return None;
        }
        let src = Path::new(file_path);
        let parent = src.parent()?;
        let stem = src.file_stem()?.to_string_lossy();
        let ext = src.extension().and_then(|e| e.to_str()).unwrap_or("txt");
        let dst = unique_path(parent, &format!("{stem} (copy).{ext}"));
        fs::copy(src, &dst)
            .ok()
            .map(|_| dst.to_string_lossy().to_string())
    }

    pub fn empty_trash(&self) -> usize {
        let tdir = self.trash_dir();
        let Ok(entries) = fs::read_dir(&tdir) else {
            return 0;
        };
        let mut count = 0usize;
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                if fs::remove_file(&p).is_ok() {
                    count += 1;
                }
            } else if p.is_dir() && fs::remove_dir_all(&p).is_ok() {
                count += 1;
            }
        }
        count
    }

    pub fn orphan_images(&self) -> Vec<PathBuf> {
        let img_dir = self.notes_dir().join("images");
        let Ok(entries) = fs::read_dir(&img_dir) else {
            return Vec::new();
        };
        let mut referenced = HashSet::new();
        for (path, _, _, _) in self.iter_note_files() {
            if let Ok(content) = fs::read_to_string(&path) {
                for m in find_image_refs(&content) {
                    referenced.insert(m.to_string());
                }
            }
        }
        let mut orphans = Vec::new();
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let ref_key = format!("images/{name}");
            if !referenced.contains(&ref_key) {
                orphans.push(p);
            }
        }
        orphans
    }

    pub fn cleanup_orphan_images(&self) -> usize {
        let orphans = self.orphan_images();
        if orphans.is_empty() {
            return 0;
        }
        let trash_imgs = self.trash_dir().join("images");
        let _ = fs::create_dir_all(&trash_imgs);
        let mut moved = 0usize;
        for src in orphans {
            if let Some(name) = src.file_name().and_then(|n| n.to_str()) {
                let dst = unique_path(&trash_imgs, name);
                if move_file(&src, &dst) {
                    moved += 1;
                }
            }
        }
        moved
    }

    pub fn purge_trash(&self) {
        let tdir = self.trash_dir();
        let Ok(entries) = fs::read_dir(&tdir) else {
            return;
        };
        let cutoff = now_ms().saturating_sub(TRASH_MAX_AGE_MS);
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_file() && mtime_ms(&meta) < cutoff {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }

    pub fn switcher_snapshot(&self) -> SwitcherState {
        let mut st = self.switcher.lock().unwrap();
        let pins: HashSet<String> = st.pins.iter().cloned().collect();
        st.frecency
            .retain(|p, _| pins.contains(p) || Path::new(p).exists());
        st.cursors.retain(|p, _| Path::new(p).exists());
        st.clone()
    }

    pub fn touch_note(&self, file_path: &str) -> bool {
        if !self.within_note_dirs(file_path) {
            return false;
        }
        let mut st = self.switcher.lock().unwrap();
        let entry = st.frecency.entry(file_path.to_string()).or_default();
        entry.count += 1;
        entry.last = now_ms();
        self.mark_switcher_dirty();
        true
    }

    pub fn pin_note(&self, file_path: &str, pinned: bool) -> bool {
        if !self.within_note_dirs(file_path) {
            return false;
        }
        let mut st = self.switcher.lock().unwrap();
        if pinned {
            if !st.pins.iter().any(|p| p == file_path) {
                st.pins.push(file_path.to_string());
                self.mark_switcher_dirty();
            }
        } else {
            let before = st.pins.len();
            st.pins.retain(|p| p != file_path);
            if st.pins.len() != before {
                self.mark_switcher_dirty();
            }
        }
        true
    }

    pub fn set_startup(&self, mode: &str) -> String {
        let next = if mode == "new" { "new" } else { "last" }.to_string();
        let mut st = self.switcher.lock().unwrap();
        if st.startup != next {
            st.startup = next.clone();
            self.mark_switcher_dirty();
        }
        next
    }

    pub fn save_cursor(&self, file_path: &str, pos: usize, scroll: i64) -> bool {
        if !self.within_note_dirs(file_path) {
            return false;
        }
        let mut st = self.switcher.lock().unwrap();
        let entry = CursorEntry {
            pos,
            scroll: scroll.max(0),
        };
        if let Some(existing) = st.cursors.get(file_path) {
            if existing.pos == entry.pos && existing.scroll == entry.scroll {
                return true;
            }
        }
        st.cursors.insert(file_path.to_string(), entry);
        self.mark_switcher_dirty();
        true
    }

    pub fn save_image(&self, data_url: &str) -> serde_json::Value {
        let Some((mime_ext, b64)) = parse_image_data_url(data_url) else {
            return serde_json::json!({ "error": "Unsupported image type" });
        };
        let cleaned: Cow<str> = if b64.bytes().any(|b| b.is_ascii_whitespace()) {
            Cow::Owned(b64.chars().filter(|c| !c.is_whitespace()).collect())
        } else {
            Cow::Borrowed(b64)
        };
        let Ok(buf) = base64::engine::general_purpose::STANDARD.decode(cleaned.as_bytes()) else {
            return serde_json::json!({ "error": "Could not read image" });
        };
        if buf.is_empty() {
            return serde_json::json!({ "error": "Empty image" });
        }
        let dir = self.notes_dir().join("images");
        if fs::create_dir_all(&dir).is_err() {
            return serde_json::json!({ "error": "Could not create the images folder" });
        }
        let stamp = timestamp_now();
        let mut file = dir.join(format!("{stamp}.{mime_ext}"));
        let mut i = 2;
        while file.exists() {
            file = dir.join(format!("{stamp}-{i}.{mime_ext}"));
            i += 1;
        }
        if fs::write(&file, buf).is_err() {
            return serde_json::json!({ "error": "Could not write image" });
        }
        let fname = file.file_name().unwrap().to_string_lossy();
        serde_json::json!({ "ref": format!("images/{fname}") })
    }

    pub fn read_image_bytes(&self, ref_path: &str) -> Option<(Vec<u8>, &'static str)> {
        let fname = ref_path.strip_prefix("images/")?;
        if fname.is_empty() || fname.contains('/') || fname.contains('\\') || fname.contains("..") {
            return None;
        }
        let abs = self.notes_dir().join("images").join(fname);
        let bytes = fs::read(&abs).ok()?;
        let ext = abs.extension().and_then(|e| e.to_str()).unwrap_or("");
        let mime = if ext.eq_ignore_ascii_case("png") {
            "image/png"
        } else if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
            "image/jpeg"
        } else if ext.eq_ignore_ascii_case("gif") {
            "image/gif"
        } else if ext.eq_ignore_ascii_case("webp") {
            "image/webp"
        } else {
            "application/octet-stream"
        };
        Some((bytes, mime))
    }

    pub fn read_image_data_url(&self, ref_path: &str) -> Option<String> {
        let (bytes, mime) = self.read_image_bytes(ref_path)?;
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        Some(format!("data:{mime};base64,{b64}"))
    }

    pub fn import_font(&self) -> serde_json::Value {
        let Some(src) = FileDialog::new()
            .set_title("Import a font")
            .add_filter("Font files", &["ttf", "otf", "woff", "woff2"])
            .pick_file()
        else {
            return serde_json::json!({ "cancelled": true });
        };
        let ext = src
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .unwrap_or_default();
        if !matches!(ext.as_str(), "ttf" | "otf" | "woff" | "woff2") {
            return serde_json::json!({ "cancelled": true, "error": "Unsupported file type" });
        }
        let _ = fs::create_dir_all(self.fonts_dir());
        let file = format!("font-{}.{}", now_ms(), ext);
        let dst = self.fonts_dir().join(&file);
        if fs::copy(&src, &dst).is_err() {
            return serde_json::json!({ "cancelled": true, "error": "Copy failed" });
        }
        let bytes = fs::read(&dst).unwrap_or_default();
        let family = family_from_font_file(&bytes)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| font_family_from_filename(&src));
        let family: String = family.trim().chars().take(60).collect();
        serde_json::json!({ "family": family, "file": file })
    }

    pub fn read_font_bytes(&self, file: &str) -> Option<Vec<u8>> {
        if !is_valid_font_filename(file) {
            return None;
        }
        fs::read(self.fonts_dir().join(file)).ok()
    }

    pub fn choose_folder(&self) -> serde_json::Value {
        let old_dir = self.notes_dir();
        let Some(new_dir) = FileDialog::new()
            .set_title("Choose where your notes are saved")
            .set_directory(&old_dir)
            .pick_folder()
        else {
            return serde_json::json!({ "cancelled": true });
        };
        if normalize_path(&new_dir) == normalize_path(&old_dir) {
            return serde_json::json!({ "cancelled": true });
        }
        let _ = fs::create_dir_all(&new_dir);
        let old_notes: Vec<(PathBuf, String)> = fs::read_dir(&old_dir)
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let name = e.file_name().to_string_lossy().to_string();
                        if is_note_file(&name) && e.metadata().map(|m| m.is_file()).unwrap_or(false) {
                            Some((e.path(), name))
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut mode = "move";
        if !old_notes.is_empty() {
            let res = MessageDialog::new()
                .set_level(MessageLevel::Info)
                .set_title("Existing notes")
                .set_description(&format!(
                    "You have {} note(s) in your current folder.\n\nMove them to the new folder?\n(Choose No to leave them searchable where they are.)",
                    old_notes.len()
                ))
                .set_buttons(MessageButtons::YesNoCancel)
                .show();
            match res {
                MessageDialogResult::Yes => mode = "move",
                MessageDialogResult::No => mode = "leave",
                _ => return serde_json::json!({ "cancelled": true }),
            }
        }

        let new_str = new_dir.to_string_lossy().to_string();
        let new_norm = normalize_path(&new_dir);
        let old_norm = normalize_path(&old_dir);
        let mut s = self.settings.lock().unwrap();

        if mode == "move" {
            let mut moved = 0usize;
            for (src, name) in &old_notes {
                let dst = unique_path(&new_dir, name);
                if move_file(src, &dst) {
                    moved += 1;
                }
            }
            let old_images = old_dir.join("images");
            if old_images.is_dir() {
                let new_images = new_dir.join("images");
                if copy_dir_recursive(&old_images, &new_images).is_ok() {
                    let _ = fs::remove_dir_all(&old_images);
                }
            }
            s.legacy_dirs.retain(|d| {
                let n = normalize_path(Path::new(d));
                n != old_norm && n != new_norm
            });
            s.notes_dir = new_str.clone();
            self.save_settings_locked(&s);
            return serde_json::json!({ "notesDir": new_str, "mode": "move", "count": moved });
        }

        if !s.legacy_dirs.iter().any(|d| normalize_path(Path::new(d)) == old_norm) {
            s.legacy_dirs.push(old_dir.to_string_lossy().to_string());
        }
        s.legacy_dirs.retain(|d| normalize_path(Path::new(d)) != new_norm);
        s.notes_dir = new_str.clone();
        self.save_settings_locked(&s);
        serde_json::json!({ "notesDir": new_str, "mode": "leave", "count": old_notes.len() })
    }

    pub fn reveal_note(&self, file_path: &str) {
        if !self.within_note_dirs(file_path) {
            return;
        }
        #[cfg(windows)]
        {
            let _ = Command::new("explorer")
                .arg(format!("/select,{file_path}"))
                .spawn();
        }
        #[cfg(not(windows))]
        {
            if let Some(parent) = Path::new(file_path).parent() {
                open_external(&parent.to_string_lossy());
            }
        }
    }

    pub fn open_folder(&self) {
        self.ensure_notes_dir();
        open_external(&self.notes_dir().to_string_lossy());
    }

    pub fn open_browser(&self) {
        if let Some(url) = self.browser_url.lock().unwrap().clone() {
            open_external(&url);
        }
    }
}

/* ------------------------------ helpers ------------------------------ */

fn config_dir() -> PathBuf {
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata);
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg);
    }
    std::env::var_os("HOME")
        .map(|h| PathBuf::from(h).join(".config"))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn default_notes_dir() -> String {
    let base = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("Documents")
        .join("Papyrus")
        .join("Notes")
        .to_string_lossy()
        .to_string()
}

fn open_external(target: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        #[link(name = "shell32")]
        extern "system" {
            fn ShellExecuteW(
                hwnd: isize,
                operation: *const u16,
                file: *const u16,
                parameters: *const u16,
                directory: *const u16,
                show_cmd: i32,
            ) -> isize;
        }
        let op: Vec<u16> = "open\0".encode_utf16().collect();
        let file: Vec<u16> = std::ffi::OsStr::new(target)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let _ = ShellExecuteW(0, op.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(target).spawn();
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = Command::new("xdg-open").arg(target).spawn();
    }
}

fn load_settings(data_dir: &Path) -> Settings {
    let fallback = || Settings {
        notes_dir: default_notes_dir(),
        legacy_dirs: Vec::new(),
        theme: None,
        font: None,
        font_size: None,
        line_spacing: None,
        imported_fonts: Vec::new(),
        launch_on_startup: false,
        custom_theme: None,
        column_width: None,
    };
    let Ok(raw) = fs::read_to_string(data_dir.join("settings.json")) else {
        return fallback();
    };
    let Ok(mut s) = serde_json::from_str::<Settings>(&raw) else {
        return fallback();
    };
    if s.notes_dir.trim().is_empty() {
        s.notes_dir = default_notes_dir();
    }
    s.imported_fonts.retain(|f| is_valid_font_filename(&f.file));
    s
}

fn load_switcher(data_dir: &Path) -> SwitcherState {
    let Ok(raw) = fs::read_to_string(data_dir.join("switcher.json")) else {
        return SwitcherState::default();
    };
    let mut st = serde_json::from_str::<SwitcherState>(&raw).unwrap_or_default();
    if st.startup != "new" {
        st.startup = "last".to_string();
    }
    st
}

fn is_note_file(name: &str) -> bool {
    if name.starts_with('.') {
        return false;
    }
    matches!(
        name.rsplit_once('.').map(|(_, e)| e),
        Some(ext) if ext.eq_ignore_ascii_case("txt")
            || ext.eq_ignore_ascii_case("md")
            || ext.eq_ignore_ascii_case("markdown")
    )
}

pub fn is_valid_font_filename(name: &str) -> bool {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        return false;
    }
    let has_ext = matches!(
        name.rsplit_once('.').map(|(_, e)| e),
        Some(ext) if ext.eq_ignore_ascii_case("ttf")
            || ext.eq_ignore_ascii_case("otf")
            || ext.eq_ignore_ascii_case("woff")
            || ext.eq_ignore_ascii_case("woff2")
    );
    has_ext
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn mtime_ms(meta: &fs::Metadata) -> u64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("tmp");
    let tmp = path.with_file_name(format!(".{file_name}.tmp"));
    fs::write(&tmp, bytes)?;
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(_) => {
            let res = fs::write(path, bytes);
            let _ = fs::remove_file(&tmp);
            res
        }
    }
}

fn timestamp_now() -> String {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct SystemTimeWin {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            milliseconds: u16,
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn GetLocalTime(lp: *mut SystemTimeWin);
        }
        let mut st = SystemTimeWin {
            year: 0,
            month: 0,
            day_of_week: 0,
            day: 0,
            hour: 0,
            minute: 0,
            second: 0,
            milliseconds: 0,
        };
        unsafe { GetLocalTime(&mut st) };
        format!(
            "{:04}-{:02}-{:02} {:02}{:02}{:02}",
            st.year, st.month, st.day, st.hour, st.minute, st.second
        )
    }
    #[cfg(not(windows))]
    {
        now_ms().to_string()
    }
}

fn is_hex_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn find_image_refs(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(pos) = text[i..].find("](images/") {
        let ref_start = i + pos + 2; // points at "images/..."
        let paren_start = ref_start - 1;
        let mut depth = 0i32;
        let mut end = None;
        for (off, ch) in text[paren_start..].char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(paren_start + off);
                        break;
                    }
                }
                '\n' => break,
                _ => {}
            }
        }
        if let Some(e) = end {
            out.push(&text[ref_start..e]);
            i = e + 1;
        } else {
            i = ref_start;
        }
    }
    out
}

fn strip_image_markers(text: &str) -> Cow<'_, str> {
    if !text.contains("![") {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(pos) = text[i..].find("![") {
        let start = i + pos;
        out.push_str(&text[i..start]);
        if let Some(mid) = text[start..].find("](images/") {
            if !text[start..start + mid].contains('\n') {
                let after_mid = start + mid + 1; // points at '('
                let mut depth = 0i32;
                let mut end = None;
                for (off, ch) in text[after_mid..].char_indices() {
                    match ch {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                end = Some(after_mid + off + 1);
                                break;
                            }
                        }
                        '\n' => break,
                        _ => {}
                    }
                }
                if let Some(e) = end {
                    out.push_str("[image]");
                    i = e;
                    continue;
                }
            }
        }
        out.push_str("![");
        i = start + 2;
    }
    out.push_str(&text[i..]);
    Cow::Owned(out)
}

fn fold_whitespace(s: &str, out: &mut String) {
    let mut pending_space = false;
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(ch);
        }
    }
}

fn title_from(content: &str) -> String {
    for line in content.lines() {
        let stripped = strip_image_markers(line);
        let mut out = String::new();
        if stripped.contains("[image]") {
            fold_whitespace(&stripped.replace("[image]", ""), &mut out);
        } else {
            fold_whitespace(&stripped, &mut out);
        }
        if !out.is_empty() {
            return out;
        }
    }
    String::new()
}

fn clean_text(s: &str) -> String {
    let stripped = strip_image_markers(s);
    let mut out = String::with_capacity(stripped.len().min(256));
    fold_whitespace(&stripped, &mut out);
    out
}

fn strip_timestamp_prefix(name: &str) -> &str {
    let b = name.as_bytes();
    if b.len() >= 20
        && b[4] == b'-'
        && b[7] == b'-'
        && b[10] == b' '
        && &b[17..20] == b" - "
        && b[0..4].iter().all(|c| c.is_ascii_digit())
        && b[5..7].iter().all(|c| c.is_ascii_digit())
        && b[8..10].iter().all(|c| c.is_ascii_digit())
        && b[11..17].iter().all(|c| c.is_ascii_digit())
    {
        &name[20..]
    } else {
        name
    }
}

fn title_of(head: &str, name: &str) -> String {
    let t = title_from(head);
    if !t.is_empty() {
        return t;
    }
    let stem = name
        .strip_suffix(".txt")
        .or_else(|| name.strip_suffix(".md"))
        .or_else(|| name.strip_suffix(".markdown"))
        .unwrap_or(name);
    let cleaned = strip_timestamp_prefix(stem).trim();
    if cleaned.is_empty() {
        "Untitled".to_string()
    } else {
        cleaned.to_string()
    }
}

fn sanitize_title(title: &str) -> String {
    let mut out = String::with_capacity(title.len().min(44));
    let mut pending_space = false;
    let mut count = 0usize;
    for ch in title.chars() {
        let invalid = matches!(ch, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
            || ch.is_control()
            || ch.is_whitespace();
        if invalid {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            if count >= 43 {
                break;
            }
            out.push(' ');
            count += 1;
            pending_space = false;
        }
        if count >= 44 {
            break;
        }
        out.push(ch);
        count += 1;
    }
    out
}

fn new_file_path(dir: &Path, title: &str) -> PathBuf {
    let stamp = timestamp_now();
    let t = sanitize_title(title);
    let base = if t.is_empty() {
        format!("{stamp}.txt")
    } else {
        format!("{stamp} - {t}.txt")
    };
    unique_path(dir, &base)
}

fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let p = Path::new(name);
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("txt");
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or(name);
    let mut candidate = dir.join(format!("{stem}.{ext}"));
    let mut i = 2;
    while candidate.exists() {
        candidate = dir.join(format!("{stem} ({i}).{ext}"));
        i += 1;
    }
    candidate
}

fn move_file(src: &Path, dst: &Path) -> bool {
    if fs::rename(src, dst).is_ok() {
        return true;
    }
    if fs::copy(src, dst).is_ok() && fs::remove_file(src).is_ok() {
        return true;
    }
    false
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        if entry.metadata()?.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn read_head(path: &Path, buf: &mut [u8; HEAD_BYTES]) -> String {
    let Ok(mut f) = File::open(path) else {
        return String::new();
    };
    let n = f.read(buf).unwrap_or(0);
    // Avoid splitting a multi-byte UTF-8 sequence at the buffer boundary.
    match std::str::from_utf8(&buf[..n]) {
        Ok(s) => s.to_string(),
        Err(err) => {
            let valid = err.valid_up_to();
            if valid == n {
                String::from_utf8_lossy(&buf[..n]).to_string()
            } else {
                String::from_utf8_lossy(&buf[..valid]).to_string()
            }
        }
    }
}

fn parse_image_data_url(data_url: &str) -> Option<(&'static str, &str)> {
    let rest = data_url.strip_prefix("data:image/")?;
    let (kind, b64) = rest.split_once(";base64,")?;
    let ext = if kind.eq_ignore_ascii_case("png") {
        "png"
    } else if kind.eq_ignore_ascii_case("jpg") || kind.eq_ignore_ascii_case("jpeg") {
        "jpg"
    } else if kind.eq_ignore_ascii_case("gif") {
        "gif"
    } else if kind.eq_ignore_ascii_case("webp") {
        "webp"
    } else {
        return None;
    };
    Some((ext, b64))
}

/* ------------------------------ font name parser ------------------------------ */

fn family_from_name_table(t: &[u8]) -> Option<String> {
    if t.len() < 6 {
        return None;
    }
    let count = u16::from_be_bytes([t[2], t[3]]) as usize;
    let str_off = u16::from_be_bytes([t[4], t[5]]) as usize;
    let mut fallback = None;
    for i in 0..count {
        let rec = 6 + i * 12;
        if rec + 12 > t.len() {
            break;
        }
        let platform = u16::from_be_bytes([t[rec], t[rec + 1]]);
        let name_id = u16::from_be_bytes([t[rec + 6], t[rec + 7]]);
        let len = u16::from_be_bytes([t[rec + 8], t[rec + 9]]) as usize;
        let off = u16::from_be_bytes([t[rec + 10], t[rec + 11]]) as usize;
        if (name_id != 1 && name_id != 4) || (platform != 3 && platform != 1) {
            continue;
        }
        let start = str_off + off;
        if len == 0 || start + len > t.len() {
            continue;
        }
        let name = if platform == 3 {
            if len % 2 != 0 {
                continue;
            }
            let utf16: Vec<u16> = t[start..start + len]
                .chunks_exact(2)
                .map(|c| u16::from_be_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&utf16)
        } else {
            t[start..start + len].iter().map(|&b| b as char).collect()
        };
        let cleaned = name.replace('\0', "").trim().to_string();
        if cleaned.is_empty() {
            continue;
        }
        if platform == 3 && name_id == 1 {
            return Some(cleaned);
        }
        if fallback.is_none() {
            fallback = Some(cleaned);
        }
    }
    fallback
}

fn family_from_font_file(buf: &[u8]) -> Option<String> {
    if buf.len() < 12 {
        return None;
    }
    match &buf[0..4] {
        b"wOFF" => {
            let num = u16::from_be_bytes([buf[12], buf[13]]) as usize;
            for i in 0..num {
                let rec = 44 + i * 20;
                if rec + 20 > buf.len() {
                    break;
                }
                if &buf[rec..rec + 4] == b"name" {
                    let off = u32::from_be_bytes([buf[rec + 4], buf[rec + 5], buf[rec + 6], buf[rec + 7]]) as usize;
                    let comp = u32::from_be_bytes([buf[rec + 8], buf[rec + 9], buf[rec + 10], buf[rec + 11]]) as usize;
                    let orig = u32::from_be_bytes([buf[rec + 12], buf[rec + 13], buf[rec + 14], buf[rec + 15]]) as usize;
                    if off + comp > buf.len() {
                        return None;
                    }
                    let raw = &buf[off..off + comp];
                    if comp < orig {
                        let mut dec = ZlibDecoder::new(raw);
                        let mut out = Vec::new();
                        dec.read_to_end(&mut out).ok()?;
                        return family_from_name_table(&out);
                    }
                    return family_from_name_table(raw);
                }
            }
            None
        }
        b"wOF2" | b"ttcf" => None,
        _ => {
            let num = u16::from_be_bytes([buf[4], buf[5]]) as usize;
            for i in 0..num {
                let rec = 12 + i * 16;
                if rec + 16 > buf.len() {
                    return None;
                }
                if &buf[rec..rec + 4] == b"name" {
                    let off = u32::from_be_bytes([buf[rec + 8], buf[rec + 9], buf[rec + 10], buf[rec + 11]]) as usize;
                    let len = u32::from_be_bytes([buf[rec + 12], buf[rec + 13], buf[rec + 14], buf[rec + 15]]) as usize;
                    if off + len > buf.len() {
                        return None;
                    }
                    return family_from_name_table(&buf[off..off + len]);
                }
            }
            None
        }
    }
}

fn font_family_from_filename(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported Font");
    let mut out = String::new();
    let replaced = stem.replace(['-', '_'], " ");
    fold_whitespace(&replaced, &mut out);
    if out.is_empty() {
        "Imported Font".to_string()
    } else {
        out.chars().take(60).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_and_title_helpers() {
        assert_eq!(strip_image_markers("plain text").as_ref(), "plain text");
        assert_eq!(
            strip_image_markers("a ![img](images/foo (2).png) b").as_ref(),
            "a [image] b"
        );
        assert_eq!(
            strip_image_markers("![a](images/x (1).png) and ![b](images/y.jpg)").as_ref(),
            "[image] and [image]"
        );
        assert_eq!(
            strip_image_markers("![broken\nnext](images/y.jpg)").as_ref(),
            "![broken\nnext](images/y.jpg)"
        );
        assert_eq!(title_from("\n\n  Hello   world  \nsecond"), "Hello world");
        assert_eq!(title_of("", "2026-10-27 134038 - My Note.txt"), "My Note");
        assert_eq!(title_of("![img](images/a.png)\n", "2026-10-27 134038.txt"), "2026-10-27 134038");
        assert_eq!(sanitize_title("My: Bad*Title?/Name"), "My Bad Title Name");
        assert_eq!(clean_text("one   two\n\tthree"), "one two three");
    }

    #[test]
    fn filename_helpers() {
        assert!(is_note_file("note.TXT"));
        assert!(is_note_file("note.md"));
        assert!(is_note_file("note.markdown"));
        assert!(!is_note_file("app.exe"));
        assert!(!is_note_file(".hidden.txt"));
        assert!(is_valid_font_filename("Lexend-Regular.woff2"));
        assert!(!is_valid_font_filename("../evil.ttf"));
        assert_eq!(strip_timestamp_prefix("2026-10-27 134038 - Hello.txt"), "Hello.txt");
        assert_eq!(parse_image_data_url("data:image/JPEG;base64,AAAA"), Some(("jpg", "AAAA")));
        assert_eq!(parse_image_data_url("data:image/svg+xml;base64,AAAA"), None);
    }
}
