use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::env;
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const DEFAULT_PORT: u16 = 48721;
const MAX_UPLOAD_BYTES: u64 = 16 * 1024 * 1024 * 1024; // 16 GB safety ceiling

#[derive(Debug, Clone)]
pub struct ReceivedOffloadFile {
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
    pub received_at: String,
}

pub struct OffloadServerHandle {
    pub port: u16,
    pub local_ip: String,
    pub pin: String,
    pub offload_dir: PathBuf,
    pub offer: Arc<Mutex<Option<(String, File)>>>,
    stop: Arc<AtomicBool>,
    received: Arc<Mutex<Vec<ReceivedOffloadFile>>>,
}

impl OffloadServerHandle {
    pub fn url(&self) -> String {
        format!("http://{}:{}", self.local_ip, self.port)
    }

    pub fn received_snapshot(&self) -> Vec<ReceivedOffloadFile> {
        self.received
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn stop(&self) {
        self.offer.lock().unwrap().take();
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], self.port)),
            Duration::from_millis(150),
        );
    }
}

impl Drop for OffloadServerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn detect_lan_ipv4() -> String {
    if let Ok(sock) = UdpSocket::bind("0.0.0.0:0")
        && sock.connect("1.1.1.1:80").is_ok()
        && let Ok(addr) = sock.local_addr()
        && addr.ip().is_ipv4()
        && !addr.ip().is_loopback()
    {
        return addr.ip().to_string();
    }
    "127.0.0.1".to_owned()
}

pub fn default_offload_dir() -> PathBuf {
    let base = env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(env::temp_dir);
    let dir = base.join("Downloads").join("DiskManagement-Offload");
    let _ = fs::create_dir_all(&dir);
    dir
}

fn generate_pin() -> Result<String, String> {
    getrandom::u32().map(|n| format!("{:06}", 100000 + n % 900000)).map_err(|e| e.to_string())
}

fn sanitize_filename(raw: &str) -> String {
    let trimmed = Path::new(raw)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("upload.bin");
    let clean: String = trimmed
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control()
            {
                '_'
            } else {
                c
            }
        })
        .collect();
    let final_name = clean.trim_matches(['.', ' ']).to_owned();
    if final_name.is_empty() {
        "offloaded_file.bin".to_owned()
    } else {
        final_name
    }
}

fn unique_dest_path(dir: &Path, clean_name: &str) -> PathBuf {
    let candidate = dir.join(clean_name);
    if !candidate.exists() {
        return candidate;
    }
    let stem = Path::new(clean_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = Path::new(clean_name)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    for idx in 1..=999 {
        let next = if ext.is_empty() {
            format!("{stem}_{idx}")
        } else {
            format!("{stem}_{idx}.{ext}")
        };
        let p = dir.join(next);
        if !p.exists() {
            return p;
        }
    }
    dir.join(format!(
        "{stem}_{}.bin",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ))
}

fn write_http_response(stream: &mut TcpStream, status: &str, json_body: &str) {
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        json_body.len(),
        json_body
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn read_http_head(reader: &mut BufReader<&mut TcpStream>) -> Option<(String, String, HashMap<String, String>, Vec<u8>)> {
    let mut raw = Vec::with_capacity(4096);
    let mut chunk = [0u8; 2048];
    let header_end;
    loop {
        if raw.len() > 32 * 1024 {
            return None;
        }
        let n = reader.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        raw.extend_from_slice(&chunk[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos;
            break;
        }
    }
    let header_text = std::str::from_utf8(&raw[..header_end]).ok()?;
    let mut lines = header_text.split("\r\n");
    let request_line = lines.next()?;
    let mut req_parts = request_line.split_whitespace();
    let method = req_parts.next()?.to_ascii_uppercase();
    let target = req_parts.next()?.to_owned();

    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_owned());
        }
    }
    let leftover = raw[header_end + 4..].to_vec();
    Some((method, target, headers, leftover))
}

fn handle_client(
    mut stream: TcpStream,
    expected_pin: &str,
    offload_dir: &Path,
    received: &std::sync::Arc<Mutex<Vec<ReceivedOffloadFile>>>,
    offer: &Mutex<Option<(String, File)>>,
    attempts: &std::sync::atomic::AtomicUsize,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(120)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));

    let (method, target, headers, leftover) = {
        let mut reader = BufReader::new(&mut stream);
        let Some(head) = read_http_head(&mut reader) else {
            return;
        };
        head
    };

    let token_ok = headers
        .get("x-dm-token")
        .is_some_and(|t| t.trim() == expected_pin);
    if attempts.load(Ordering::Relaxed) >= 10 {
        write_http_response(&mut stream, "429 Too Many Requests", "{}");
        return;
    }
    if !token_ok {
        attempts.fetch_add(1, Ordering::Relaxed);
        write_http_response(&mut stream, "401 Unauthorized", r#"{"ok":false,"error":"Invalid PIN token"}"#);
        return;
    }

    if method == "GET" && target == "/download" {
        let Some((name, mut file)) = offer.lock().unwrap().take() else {
            write_http_response(&mut stream, "404 Not Found", "{}");
            return;
        };
        let Ok(meta) = file.metadata() else { return };
        let mut left = meta.len();
        if left > MAX_UPLOAD_BYTES { return; }
        let safe = sanitize_filename(&name);
        if write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nX-DM-Filename: {}\r\nConnection: close\r\n\r\n", left+32, safe).is_err() { return; }
        let mut hash = Sha256::new();
        let mut buf = [0; 65536];
        while left > 0 {
            let Ok(n) = file.read(&mut buf[..left.min(65536) as usize]) else { return };
            if n == 0 || stream.write_all(&buf[..n]).is_err() { return; }
            hash.update(&buf[..n]);
            left -= n as u64;
        }
        let _ = stream.write_all(&hash.finalize());
        return;
    }
    if method == "GET" && target.starts_with("/ping") {
        write_http_response(
            &mut stream,
            "200 OK",
            concat!(r#"{"ok":true,"app":"DiskManagement","version":""#, env!("CARGO_PKG_VERSION"), r#""}"#),
        );
        return;
    }

    if method == "POST" && target.starts_with("/upload") {
        let content_len = headers
            .get("content-length")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        if content_len == 0 || content_len > MAX_UPLOAD_BYTES {
            write_http_response(
                &mut stream,
                "400 Bad Request",
                r#"{"ok":false,"error":"Missing or out-of-range Content-Length"}"#,
            );
            return;
        }

        let raw_name = headers
            .get("x-dm-filename")
            .map(String::as_str)
            .unwrap_or("offload.bin");
        let clean_name = sanitize_filename(raw_name);
        let expected_sha = headers
            .get("x-dm-sha256")
            .map(|s| s.trim().to_ascii_lowercase());

        if let Err(e) = fs::create_dir_all(offload_dir) {
            write_http_response(
                &mut stream,
                "500 Internal Server Error",
                &format!(r#"{{"ok":false,"error":"{e}"}}"#),
            );
            return;
        }

        let dest = unique_dest_path(offload_dir, &clean_name);
        let part = dest.with_extension("dm_part");
        let Ok(mut out_file) = File::create(&part) else {
            write_http_response(
                &mut stream,
                "500 Internal Server Error",
                r#"{"ok":false,"error":"Cannot create destination file"}"#,
            );
            return;
        };

        let mut hasher = Sha256::new();
        let mut written = 0u64;

        let initial_take = (leftover.len() as u64).min(content_len) as usize;
        if initial_take > 0 {
            if out_file.write_all(&leftover[..initial_take]).is_err() {
                drop(out_file);
                let _ = fs::remove_file(&part);
                return;
            }
            hasher.update(&leftover[..initial_take]);
            written += initial_take as u64;
        }

        let mut buf = [0u8; 64 * 1024];
        while written < content_len {
            let to_read = (content_len - written).min(buf.len() as u64) as usize;
            match stream.read(&mut buf[..to_read]) {
                Ok(0) | Err(_) => {
                    drop(out_file);
                    let _ = fs::remove_file(&part);
                    return;
                }
                Ok(n) => {
                    if out_file.write_all(&buf[..n]).is_err() {
                        drop(out_file);
                        let _ = fs::remove_file(&part);
                        return;
                    }
                    hasher.update(&buf[..n]);
                    written += n as u64;
                }
            }
        }
        let _ = out_file.flush();
        drop(out_file);

        let actual_sha: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();

        if let Some(ref exp) = expected_sha
            && !exp.is_empty()
            && *exp != actual_sha
        {
            let _ = fs::remove_file(&part);
            write_http_response(
                &mut stream,
                "400 Bad Request",
                r#"{"ok":false,"error":"SHA-256 verification failed"}"#,
            );
            return;
        }

        if fs::rename(&part, &dest).is_err() {
            let _ = fs::remove_file(&part);
            write_http_response(
                &mut stream,
                "500 Internal Server Error",
                r#"{"ok":false,"error":"Failed finalizing file"}"#,
            );
            return;
        }

        let final_name = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&clean_name)
            .to_owned();
        if let Ok(mut guard) = received.lock() {
            guard.insert(
                0,
                ReceivedOffloadFile {
                    name: final_name.clone(),
                    path: dest,
                    bytes: written,
                    sha256: actual_sha.clone(),
                    received_at: chrono::Local::now().format("%H:%M:%S").to_string(),
                },
            );
            guard.truncate(50);
        }

        write_http_response(
            &mut stream,
            "200 OK",
            &format!(
                r#"{{"ok":true,"sha256":"{}","bytes":{},"name":"{}"}}"#,
                actual_sha,
                written,
                final_name.replace('"', "_")
            ),
        );
        return;
    }

    write_http_response(
        &mut stream,
        "404 Not Found",
        r#"{"ok":false,"error":"Unknown route"}"#,
    );
}

pub fn start_offload_server_in(
    offload_dir: PathBuf,
    preferred_port: u16,
) -> Result<OffloadServerHandle, String> {
    let listener = TcpListener::bind(("0.0.0.0", preferred_port))
        .or_else(|_| TcpListener::bind(("0.0.0.0", 0)))
        .map_err(|e| format!("Could not start LAN receiver: {e}"))?;
    let port = listener
        .local_addr()
        .map(|a| a.port())
        .map_err(|e| format!("Failed reading bound port: {e}"))?;

    let pin = generate_pin()?;
    let offer = Arc::new(Mutex::new(None));
    let offered = offer.clone();
    let failures = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let local_ip = detect_lan_ipv4();
    let stop = Arc::new(AtomicBool::new(false));
    let received = Arc::new(Mutex::new(Vec::new()));

    let stop_c = Arc::clone(&stop);
    let rec_c = Arc::clone(&received);
    let pin_c = pin.clone();
    let dir_c = offload_dir.clone();

    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            if stop_c.load(Ordering::Relaxed) {
                break;
            }
            let p = pin_c.clone();
            let d = dir_c.clone();
            let r = Arc::clone(&rec_c);
            let offer = offered.clone();
            let attempts = failures.clone();
            thread::spawn(move || {
                handle_client(stream, &p, &d, &r, &offer, &attempts);
            });
        }
    });

    Ok(OffloadServerHandle {
        port,
        local_ip,
        pin,
        offload_dir,
        offer,
        stop,
        received,
    })
}

pub fn start_offload_server() -> Result<OffloadServerHandle, String> {
    start_offload_server_in(default_offload_dir(), DEFAULT_PORT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires an Android sender"]
    fn android_live_receiver() {
        let dir = PathBuf::from(env::var_os("DM_RECEIVE").unwrap());
        let srv = start_offload_server_in(dir.clone(), 0).unwrap();
        fs::write(dir.join("fixture.bin"), b"download fixture").unwrap();
        *srv.offer.lock().unwrap() = Some(("fixture.bin".into(), File::open(dir.join("fixture.bin")).unwrap()));
        fs::write(dir.join("connection.txt"), format!("{} {}", srv.port, srv.pin)).unwrap();
        for _ in 0..180 {
            if !srv.received_snapshot().is_empty() {
                assert_eq!(fs::read(dir.join("a.bin")).unwrap(), b"abc");
                return;
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        panic!("No Android upload");
    }

    #[test]
    fn offload_server_validates_pin_and_verifies_sha256_upload() {
        let dir = env::temp_dir().join(format!("dm-offload-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let srv = start_offload_server_in(dir.clone(), 0).unwrap();

        // Bad token -> 401
        let mut s1 = TcpStream::connect(("127.0.0.1", srv.port)).unwrap();
        s1.write_all(b"GET /ping HTTP/1.1\r\nHost: localhost\r\nX-DM-Token: 000000\r\n\r\n")
            .unwrap();
        let mut resp1 = String::new();
        s1.read_to_string(&mut resp1).unwrap();
        assert!(resp1.contains("401 Unauthorized"));

        // Valid upload with matching SHA-256
        let payload = b"diskmanagement-wifi-offload-test-payload";
        let sha: String = Sha256::digest(payload)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut s2 = TcpStream::connect(("127.0.0.1", srv.port)).unwrap();
        let req = format!(
            "POST /upload HTTP/1.1\r\nHost: localhost\r\nX-DM-Token: {}\r\nX-DM-Filename: clip.mp4\r\nX-DM-Sha256: {}\r\nContent-Length: {}\r\n\r\n",
            srv.pin,
            sha,
            payload.len()
        );
        s2.write_all(req.as_bytes()).unwrap();
        s2.write_all(payload).unwrap();
        s2.flush().unwrap();

        let mut resp2 = String::new();
        s2.read_to_string(&mut resp2).unwrap();
        assert!(resp2.contains("200 OK"));
        assert!(resp2.contains(&sha));
        assert_eq!(fs::read(dir.join("clip.mp4")).unwrap(), payload);

        srv.stop();
        let _ = fs::remove_dir_all(&dir);
    }
}
