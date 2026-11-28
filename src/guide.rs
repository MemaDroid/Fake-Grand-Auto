use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct GuideVideo {
    pub path: PathBuf,
    pub name: String,
}

pub fn discover() -> Result<GuideVideo, String> {
    let mut roots = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() { roots.push(parent.to_path_buf()); }
    }
    if let Ok(dir) = std::env::current_dir() { roots.push(dir); }
    let mut checked = Vec::new();
    for root in roots {
        for relative in ["guide", "assets/guide"] {
            let dir = root.join(relative);
            if checked.contains(&dir) { continue; }
            checked.push(dir.clone());
            let Ok(entries) = fs::read_dir(&dir) else { continue };
            let mut videos: Vec<PathBuf> = entries.filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.is_file() && is_video(path))
                .collect();
            videos.sort_by_key(|path| {
                let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
                let preferred = name.eq_ignore_ascii_case("guide.mp4");
                (!preferred, name.to_lowercase())
            });
            if let Some(path) = videos.into_iter().next() {
                let path = fs::canonicalize(&path).map_err(|error| format!("Не удалось открыть видео: {error}"))?;
                let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| "guide".to_owned());
                return Ok(GuideVideo { path, name });
            }
        }
    }
    Err("Видео не найдено. Создайте папку guide рядом с exe".to_owned())
}

fn is_video(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| {
        matches!(ext.to_ascii_lowercase().as_str(), "mp4" | "webm" | "mkv" | "mov" | "avi" | "m4v")
    })
}

#[cfg(not(windows))]
pub fn launch(video: &GuideVideo) -> Result<(), String> {
    let _ = video;
    Err("Встроенный WebView2-плеер доступен в Windows".to_owned())
}

#[cfg(windows)]
pub fn launch(video: &GuideVideo) -> Result<(), String> {
    let video_path = video.path.clone();
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| format!("Не удалось запустить локальный сервер: {error}"))?;
    let port = listener.local_addr().map_err(|error| error.to_string())?.port();
    listener.set_nonblocking(true).map_err(|error| error.to_string())?;
    let running = Arc::new(AtomicBool::new(true));
    let server_running = Arc::clone(&running);
    let server = thread::spawn(move || serve(listener, video_path, server_running));
    let result = crate::guide_webview::launch(video, port);
    running.store(false, Ordering::Relaxed);
    let _ = server.join();
    result
}

fn serve(listener: TcpListener, path: PathBuf, running: Arc<AtomicBool>) {
    while running.load(Ordering::Relaxed) {
        let Ok((mut stream, _)) = listener.accept() else { thread::sleep(Duration::from_millis(30)); continue };
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok();
        stream.set_write_timeout(Some(Duration::from_secs(5))).ok();
        let mut request = [0u8; 2048];
        let read = match stream.read(&mut request) {
            Ok(read) => read,
            Err(_) => continue,
        };
        let request = String::from_utf8_lossy(&request[..read]);
        let range = request.lines().find_map(|line| {
            if line.trim().to_ascii_lowercase().starts_with("range:") { line.split_once(':').map(|(_, value)| value.trim()) } else { None }
        });
        handle_request(&mut stream, &request, &path, range);
    }
}

fn handle_request(stream: &mut TcpStream, request: &str, path: &Path, range: Option<&str>) {
    if request.starts_with("GET /video ") || request.starts_with("HEAD /video ") {
        let head = request.starts_with("HEAD ");
        let Ok(mut file) = fs::File::open(path) else { return };
        let Ok(length) = file.metadata().map(|meta| meta.len() as usize) else { return };
        if length == 0 {
            let header = "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n";
            stream.write_all(header.as_bytes()).ok();
            return;
        }
        let (start, end, status) = parse_range(range, length);
        if status == "416 Range Not Satisfiable" {
            let header = format!("HTTP/1.1 {status}\r\nContent-Range: bytes */{length}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            stream.write_all(header.as_bytes()).ok();
            return;
        }
        if file.seek(SeekFrom::Start(start as u64)).is_err() { return; }
        let content_type = match path.extension().and_then(|ext| ext.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("webm") => "video/webm", Some("mov") => "video/quicktime", Some("m4v") => "video/mp4",
            Some("mkv") => "video/x-matroska", Some("avi") => "video/x-msvideo", _ => "video/mp4",
        };
        let content_range = if status == "206 Partial Content" { format!("Content-Range: bytes {start}-{end}/{length}\r\n") } else { String::new() };
        let header = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nAccept-Ranges: bytes\r\n{content_range}Content-Length: {}\r\nConnection: close\r\n\r\n", end - start + 1);
        stream.write_all(header.as_bytes()).ok();
        if head { return; }
        let mut remaining = end - start + 1;
        let mut buffer = [0u8; 64 * 1024];
        while remaining > 0 {
            let count = remaining.min(buffer.len());
            let Ok(read) = file.read(&mut buffer[..count]) else { break };
            if read == 0 || stream.write_all(&buffer[..read]).is_err() { break; }
            remaining -= read;
        }
        return;
    }
    let html = "<!doctype html><html><head><meta charset=\"utf-8\"><style>html,body{margin:0;background:#05070c;color:#dce8f4;font:15px system-ui}header{height:52px;display:flex;align-items:center;padding:0 20px;background:#101725}video{width:100%;height:calc(100vh - 52px);background:#000}</style></head><body><header><b>FGA / ГАЙД</b></header><video controls playsinline src=\"/video\"></video></body></html>";
    let header = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", html.len());
    stream.write_all(header.as_bytes()).ok();
    stream.write_all(html.as_bytes()).ok();
}

fn parse_range(range: Option<&str>, length: usize) -> (usize, usize, &'static str) {
    let invalid = (0, 0, "416 Range Not Satisfiable");
    if length == 0 { return invalid; }
    let Some(range) = range else { return (0, length - 1, "200 OK") };
    let Some(value) = range.strip_prefix("bytes=") else { return invalid };
    let Some((first, last)) = value.split_once('-') else { return invalid };
    let suffix = first.is_empty();
    let start = if suffix {
        let Some(amount) = last.parse::<usize>().ok() else { return invalid };
        if amount == 0 { return invalid; }
        length.saturating_sub(amount)
    } else {
        let Some(start) = first.parse::<usize>().ok() else { return invalid };
        if start >= length { return invalid; }
        start
    };
    let end = if last.is_empty() || suffix { length - 1 } else {
        let Some(end) = last.parse::<usize>().ok() else { return invalid };
        end.min(length - 1)
    };
    if end < start { return invalid; }
    (start, end, "206 Partial Content")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_requests_support_full_open_suffix_and_invalid_values() {
        assert_eq!(parse_range(None, 10), (0, 9, "200 OK"));
        assert_eq!(parse_range(Some("bytes=2-5"), 10), (2, 5, "206 Partial Content"));
        assert_eq!(parse_range(Some("bytes=7-"), 10), (7, 9, "206 Partial Content"));
        assert_eq!(parse_range(Some("bytes=7-99"), 10), (7, 9, "206 Partial Content"));
        assert_eq!(parse_range(Some("bytes=-3"), 10), (7, 9, "206 Partial Content"));
        for invalid in ["bytes=10-12", "bytes=5-2", "bytes=-0", "bytes=abc", "items=0-1"] {
            assert_eq!(parse_range(Some(invalid), 10).2, "416 Range Not Satisfiable");
        }
        assert_eq!(parse_range(None, 0).2, "416 Range Not Satisfiable");
    }

    #[test]
    fn video_response_streams_only_the_requested_range() {
        struct TempVideo(PathBuf);
        impl Drop for TempVideo {
            fn drop(&mut self) { let _ = fs::remove_file(&self.0); }
        }
        let nonce = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|time| time.as_nanos()).unwrap_or(0);
        let path = std::env::temp_dir().join(format!("fga-guide-test-{}-{nonce}.mp4", std::process::id()));
        fs::write(&path, b"abcdef").unwrap();
        let video = TempVideo(path);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let server_path = video.0.clone();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            handle_request(&mut stream, "GET /video HTTP/1.1\r\nRange: bytes=2-4\r\n\r\n", &server_path, Some("bytes=2-4"));
        });
        let mut stream = TcpStream::connect(address).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        server.join().unwrap();
        assert!(response.starts_with("HTTP/1.1 206 Partial Content\r\n"));
        assert!(response.contains("Content-Range: bytes 2-4/6\r\n"));
        assert!(response.ends_with("cde"));
    }
}
