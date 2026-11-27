use serde::Deserialize;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OllamaLoadedModel {
    pub name: String,
    pub size_vram: u64,
    pub size_total: u64,
}

#[derive(Deserialize)]
struct OllamaPsResponse {
    #[serde(default)]
    models: Vec<OllamaPsModel>,
}

#[derive(Deserialize)]
struct OllamaPsModel {
    #[serde(default)]
    name: String,
    #[serde(default)]
    size_vram: u64,
    #[serde(default)]
    size: u64,
}

fn decode_http_body(raw: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(raw).ok()?;
    let (headers, body) = text.split_once("\r\n\r\n")?;
    let is_chunked = headers
        .lines()
        .any(|line| line.to_ascii_lowercase().contains("transfer-encoding: chunked"));
    if !is_chunked {
        return Some(body.to_string());
    }

    let mut decoded = String::new();
    let mut rest = body;
    loop {
        let (size_line, after_size) = rest.split_once("\r\n")?;
        let hex_part = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(hex_part, 16).ok()?;
        if chunk_len == 0 {
            break;
        }
        if after_size.len() < chunk_len {
            return None;
        }
        decoded.push_str(&after_size[..chunk_len]);
        rest = after_size[chunk_len..].strip_prefix("\r\n")?;
    }
    Some(decoded)
}

fn parse_ollama_ps_json(body: &str) -> Option<Vec<OllamaLoadedModel>> {
    let parsed: OllamaPsResponse = serde_json::from_str(body.trim()).ok()?;
    Some(
        parsed
            .models
            .into_iter()
            .filter(|m| !m.name.is_empty())
            .map(|m| OllamaLoadedModel {
                name: m.name,
                size_vram: m.size_vram,
                size_total: m.size,
            })
            .collect(),
    )
}

pub fn list_loaded_models() -> Option<Vec<OllamaLoadedModel>> {
    let addr: SocketAddr = "127.0.0.1:11434".parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(250)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(300)));

    let req = b"GET /api/ps HTTP/1.1\r\nHost: 127.0.0.1:11434\r\nConnection: close\r\n\r\n";
    stream.write_all(req).ok()?;

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).ok()?;
    let body = decode_http_body(&raw)?;
    parse_ollama_ps_json(&body)
}

pub fn unload_model(model: &str) -> Result<(), String> {
    let addr: SocketAddr = "127.0.0.1:11434"
        .parse()
        .map_err(|e| format!("Invalid address: {e}"))?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(400))
        .map_err(|_| "Ollama daemon is not running on 127.0.0.1:11434.".to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));

    let payload = serde_json::json!({
        "model": model,
        "keep_alive": 0
    })
    .to_string();
    let req = format!(
        "POST /api/generate HTTP/1.1\r\nHost: 127.0.0.1:11434\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        payload.len(),
        payload
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("Failed sending unload request: {e}"))?;

    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("Failed reading Ollama response: {e}"))?;
    let status_line = std::str::from_utf8(&raw)
        .ok()
        .and_then(|s| s.lines().next())
        .unwrap_or("");
    if status_line.contains("200 OK") {
        Ok(())
    } else {
        Err(format!("Ollama unload failed ({status_line})."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chunked_and_plain_ollama_ps_responses() {
        let json = r#"{"models":[{"name":"qwen2.5:14b","size":9000000000,"size_vram":8500000000}]}"#;
        let plain = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{json}");
        let chunked = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{json}\r\n0\r\n\r\n",
            json.len()
        );

        let expected = vec![OllamaLoadedModel {
            name: "qwen2.5:14b".to_string(),
            size_vram: 8_500_000_000,
            size_total: 9_000_000_000,
        }];

        let b1 = decode_http_body(plain.as_bytes()).unwrap();
        let b2 = decode_http_body(chunked.as_bytes()).unwrap();
        assert_eq!(parse_ollama_ps_json(&b1).unwrap(), expected);
        assert_eq!(parse_ollama_ps_json(&b2).unwrap(), expected);
    }
}
