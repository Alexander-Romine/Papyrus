use crate::storage::{is_valid_font_filename, AppState};
use std::borrow::Cow;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Duration;
use tauri::AppHandle;

const PORT_BASE: u16 = 7331;
const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;
const MAX_HEADERS: usize = 64;
const IO_TIMEOUT: Duration = Duration::from_secs(10);

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();

pub fn set_app_handle(handle: AppHandle) {
    let _ = APP_HANDLE.set(handle);
}

fn serve_embedded_asset(stream: &mut TcpStream, path: &str, content_type: &str, cache_control: &str) -> std::io::Result<()> {
    let key = if path == "/" { "index.html" } else { path.trim_start_matches('/') };
    if let Some(app) = APP_HANDLE.get() {
        if let Some(asset) = app.asset_resolver().get(key.to_string()) {
            return write_response(stream, 200, content_type, &asset.bytes, cache_control);
        }
    }
    write_response(stream, 404, "text/plain; charset=utf-8", b"Not found", "no-store")
}

pub fn start_server(state: Arc<AppState>) {
    for offset in 0..10 {
        let port = PORT_BASE + offset;
        if let Ok(listener) = TcpListener::bind(("127.0.0.1", port)) {
            let url = format!("http://localhost:{port}");
            *state.browser_url.lock().unwrap() = Some(url);
            thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let st = Arc::clone(&state);
                    thread::spawn(move || {
                        let _ = handle_client(stream, st, port);
                    });
                }
            });
            return;
        }
    }
}

fn is_allowed_host(host: &str, port: u16) -> bool {
    let local = format!("localhost:{port}");
    let ip = format!("127.0.0.1:{port}");
    host.eq_ignore_ascii_case(&local) || host.eq_ignore_ascii_case(&ip)
}

fn is_allowed_origin(origin: &str, port: u16) -> bool {
    let local = format!("http://localhost:{port}");
    let ip = format!("http://127.0.0.1:{port}");
    origin.eq_ignore_ascii_case(&local) || origin.eq_ignore_ascii_case(&ip)
}

fn handle_client(stream: TcpStream, state: Arc<AppState>, port: u16) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_nodelay(true);

    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    if request_line.len() > MAX_HEADER_LINE_BYTES {
        let mut s = reader.into_inner();
        return write_response(&mut s, 400, "text/plain; charset=utf-8", b"Bad Request", "no-store");
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("");
    if method.is_empty() || raw_target.is_empty() {
        let mut s = reader.into_inner();
        return write_response(&mut s, 400, "text/plain; charset=utf-8", b"Bad Request", "no-store");
    }
    let method = method.to_string();
    let raw_target = raw_target.to_string();

    // Only keep the three headers we actually inspect — reuse one String buffer for zero per-header allocs.
    let mut host = String::new();
    let mut origin: Option<String> = None;
    let mut content_length: usize = 0;
    let mut header_count = 0usize;
    let mut line = String::with_capacity(256);
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        if line.len() > MAX_HEADER_LINE_BYTES || header_count >= MAX_HEADERS {
            let mut s = reader.into_inner();
            return write_response(&mut s, 400, "text/plain; charset=utf-8", b"Bad Request", "no-store");
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        header_count += 1;
        if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            let val = v.trim();
            if key.eq_ignore_ascii_case("host") {
                host.clear();
                host.push_str(val);
            } else if key.eq_ignore_ascii_case("origin") {
                origin = Some(val.to_string());
            } else if key.eq_ignore_ascii_case("content-length") {
                content_length = match val.parse::<usize>() {
                    Ok(n) => n,
                    Err(_) => {
                        let mut s = reader.into_inner();
                        return write_response(&mut s, 400, "text/plain; charset=utf-8", b"Invalid Content-Length", "no-store");
                    }
                };
            }
        }
    }

    if !is_allowed_host(&host, port) {
        let mut s = reader.into_inner();
        return write_response(&mut s, 403, "text/plain; charset=utf-8", b"Forbidden", "no-store");
    }
    if method == "POST" {
        if let Some(ref o) = origin {
            if !is_allowed_origin(o, port) {
                let mut s = reader.into_inner();
                return write_response(&mut s, 403, "text/plain; charset=utf-8", b"Forbidden", "no-store");
            }
        }
    }

    let (path, query) = raw_target.split_once('?').unwrap_or((raw_target.as_str(), ""));

    if method == "GET" {
        let mut s = reader.into_inner();
        return match path {
            "/" | "/index.html" => serve_embedded_asset(&mut s, "/index.html", "text/html; charset=utf-8", "private, max-age=60"),
            "/style.css" => serve_embedded_asset(&mut s, "/style.css", "text/css; charset=utf-8", "private, max-age=60"),
            "/renderer.js" => serve_embedded_asset(&mut s, "/renderer.js", "text/javascript; charset=utf-8", "private, max-age=60"),
            "/slate-tauri.js" => serve_embedded_asset(&mut s, "/slate-tauri.js", "text/javascript; charset=utf-8", "private, max-age=60"),
            "/slate-http.js" => serve_embedded_asset(&mut s, "/slate-http.js", "text/javascript; charset=utf-8", "private, max-age=60"),
            "/icon.ico" => serve_embedded_asset(&mut s, "/icon.ico", "image/x-icon", "no-store"),
            "/favicon.png" => serve_embedded_asset(&mut s, "/favicon.png", "image/png", "no-store"),
            "/api/ping" => {
                let url = state.browser_url.lock().unwrap().clone().unwrap_or_default();
                let body = format!("{{\"ok\":true,\"app\":\"Papyrus\",\"browserUrl\":{}}}", serde_json::to_string(&url).unwrap_or_else(|_| "null".to_string()));
                write_response(&mut s, 200, "application/json; charset=utf-8", body.as_bytes(), "no-store")
            }
            "/api/notes" => write_json(&mut s, 200, &state.list_notes()),
            "/api/trash" => write_json(&mut s, 200, &state.list_trash()),
            "/api/note" => {
                let fp = query_param(query, "path");
                write_json(&mut s, 200, &serde_json::json!({ "content": state.read_note(&fp) }))
            }
            "/api/image" => {
                let ref_path = query_param(query, "path");
                match state.read_image_bytes(&ref_path) {
                    Some((bytes, mime)) => write_response(&mut s, 200, mime, &bytes, "no-store"),
                    None => write_response(&mut s, 404, "text/plain; charset=utf-8", b"Not found", "no-store"),
                }
            }
            "/api/settings" => write_json(&mut s, 200, &state.settings_snapshot()),
            "/api/switcher-state" => write_json(&mut s, 200, &state.switcher_snapshot()),
            _ if path.starts_with("/fonts/") => {
                let file = url_decode(&path["/fonts/".len()..]);
                if is_valid_font_filename(&file) {
                    if let Some(bytes) = state.read_font_bytes(&file) {
                        return write_response(&mut s, 200, "application/octet-stream", &bytes, "private, max-age=3600");
                    }
                }
                write_response(&mut s, 404, "text/plain; charset=utf-8", b"Not found", "no-store")
            }
            _ => write_response(&mut s, 404, "text/plain; charset=utf-8", b"Not found", "no-store"),
        };
    }

    if method == "POST" {
        if content_length > MAX_BODY_BYTES {
            let mut s = reader.into_inner();
            return write_response(&mut s, 413, "text/plain; charset=utf-8", b"Payload too large", "no-store");
        }
        let mut body = vec![0u8; content_length];
        if content_length > 0 {
            reader.read_exact(&mut body)?;
        }
        let mut s = reader.into_inner();
        let data: serde_json::Value = serde_json::from_slice(&body).unwrap_or_else(|_| serde_json::json!({}));

        return match path {
            "/api/save" | "/api/flush" => {
                let fp = data.get("filePath").and_then(|v| v.as_str()).map(|v| v.to_string());
                let content = data.get("content").and_then(|v| v.as_str()).unwrap_or("");
                let saved = state.save_note(fp, content);
                let failed = !content.trim().is_empty() && saved.is_none();
                write_json(
                    &mut s,
                    if failed { 500 } else { 200 },
                    &serde_json::json!({ "filePath": saved, "error": if failed { Some("Save failed") } else { None } }),
                )
            }
            "/api/delete" => {
                let fp = data.get("filePath").and_then(|v| v.as_str()).unwrap_or("");
                write_json(&mut s, 200, &serde_json::json!({ "deleted": state.delete_note(fp) }))
            }
            "/api/delete-many" => {
                let fps = string_vec_field(&data, "filePaths");
                write_json(&mut s, 200, &serde_json::json!({ "deleted": state.delete_notes(fps) }))
            }
            "/api/restore" => {
                let fp = data.get("filePath").and_then(|v| v.as_str()).unwrap_or("");
                write_json(&mut s, 200, &serde_json::json!({ "restored": state.restore_note(fp) }))
            }
            "/api/restore-many" => {
                let fps = string_vec_field(&data, "filePaths");
                write_json(&mut s, 200, &serde_json::json!({ "restored": state.restore_notes(fps) }))
            }
            "/api/duplicate" => {
                let fp = data.get("filePath").and_then(|v| v.as_str()).unwrap_or("");
                write_json(&mut s, 200, &serde_json::json!({ "filePath": state.duplicate_note(fp) }))
            }
            "/api/empty-trash" => {
                write_json(&mut s, 200, &serde_json::json!({ "removed": state.empty_trash() }))
            }
            "/api/orphan-images" => {
                write_json(&mut s, 200, &serde_json::json!({ "count": state.orphan_images().len() }))
            }
            "/api/cleanup-images" => {
                write_json(&mut s, 200, &serde_json::json!({ "moved": state.cleanup_orphan_images() }))
            }
            "/api/switcher-touch" => {
                let fp = data.get("filePath").and_then(|v| v.as_str()).unwrap_or("");
                write_json(&mut s, 200, &serde_json::json!({ "ok": state.touch_note(fp) }))
            }
            "/api/switcher-pin" => {
                let fp = data.get("filePath").and_then(|v| v.as_str()).unwrap_or("");
                let pinned = data.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false);
                write_json(&mut s, 200, &serde_json::json!({ "ok": state.pin_note(fp, pinned) }))
            }
            "/api/switcher-startup" => {
                let mode = data.get("startup").and_then(|v| v.as_str()).unwrap_or("last");
                write_json(&mut s, 200, &serde_json::json!({ "startup": state.set_startup(mode) }))
            }
            "/api/switcher-cursor" => {
                let fp = data.get("filePath").and_then(|v| v.as_str()).unwrap_or("");
                let pos = data.get("pos").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let scroll = data.get("scroll").and_then(|v| v.as_i64()).unwrap_or(0);
                write_json(&mut s, 200, &serde_json::json!({ "ok": state.save_cursor(fp, pos, scroll) }))
            }
            "/api/reveal" => {
                if let Some(fp) = data.get("filePath").and_then(|v| v.as_str()) {
                    state.reveal_note(fp);
                }
                write_json(&mut s, 200, &serde_json::json!({ "ok": true }))
            }
            "/api/open-folder" => {
                state.open_folder();
                write_json(&mut s, 200, &serde_json::json!({ "ok": true }))
            }
            "/api/prefs" => write_json(&mut s, 200, &state.set_prefs(data)),
            "/api/save-image" => {
                let d = data.get("data").and_then(|v| v.as_str()).unwrap_or("");
                write_json(&mut s, 200, &state.save_image(d))
            }
            "/api/import-font" => write_json(&mut s, 200, &state.import_font()),
            "/api/choose-folder" => write_json(&mut s, 200, &state.choose_folder()),
            _ => write_response(&mut s, 404, "text/plain; charset=utf-8", b"Not found", "no-store"),
        };
    }

    let mut s = reader.into_inner();
    write_response(&mut s, 405, "text/plain; charset=utf-8", b"Method Not Allowed", "no-store")
}

fn write_json<T: serde::Serialize>(stream: &mut TcpStream, status: u16, value: &T) -> std::io::Result<()> {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    write_response(stream, status, "application/json; charset=utf-8", &body, "no-store")
}

fn write_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    cache_control: &str,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        _ => "Error",
    };
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: {cache_control}\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn string_vec_field(data: &serde_json::Value, key: &str) -> Vec<String> {
    data.get(key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn query_param<'a>(query: &'a str, target: &str) -> Cow<'a, str> {
    if query.is_empty() {
        return Cow::Borrowed("");
    }
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == target {
                return url_decode(v);
            }
        }
    }
    Cow::Borrowed("")
}

fn url_decode(input: &str) -> Cow<'_, str> {
    if !input.contains('%') && !input.contains('+') {
        return Cow::Borrowed(input);
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    Cow::Owned(String::from_utf8_lossy(&out).to_string())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_origin_guards() {
        assert!(is_allowed_host("localhost:7331", 7331));
        assert!(is_allowed_host("127.0.0.1:7331", 7331));
        assert!(!is_allowed_host("evil.com:7331", 7331));
        assert!(is_allowed_origin("http://localhost:7331", 7331));
        assert!(!is_allowed_origin("https://evil.com", 7331));
    }

    #[test]
    fn query_and_decode_helpers() {
        assert_eq!(url_decode("plain.txt").as_ref(), "plain.txt");
        assert_eq!(url_decode("a+b%20c").as_ref(), "a b c");
        assert_eq!(query_param("q=hello%20world&x=1", "q").as_ref(), "hello world");
        assert_eq!(query_param("q=hello", "missing").as_ref(), "");
    }
}
