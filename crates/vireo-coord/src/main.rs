//! Lightweight 9-digit device-code rendezvous coordinator (HTTP/1.1 JSON, zero external deps).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vireo_core::extract_json_string;
use vireo_proto::DeviceCode;

const RECORD_TTL: Duration = Duration::from_secs(300);

#[derive(Clone)]
struct PeerRecord {
    endpoint: String,
    relay: String,
    updated_at: Instant,
}

type Store = Arc<Mutex<HashMap<String, PeerRecord>>>;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut listen = "0.0.0.0:8787".to_string();
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--listen" && i + 1 < args.len() {
            listen = args[i + 1].clone();
            i += 2;
        } else {
            i += 1;
        }
    }

    let listener = TcpListener::bind(&listen).expect("failed to bind vireo-coord listener");
    println!("vireo-coord listening on http://{listen}");
    let store: Store = Arc::new(Mutex::new(HashMap::new()));

    for stream in listener.incoming().flatten() {
        let store = Arc::clone(&store);
        std::thread::spawn(move || handle_conn(stream, store));
    }
}

fn handle_conn(mut stream: TcpStream, store: Store) {
    stream.set_read_timeout(Some(Duration::from_secs(3))).ok();
    let mut buf = [0u8; 4096];
    let n = match stream.read(&mut buf) {
        Ok(n) if n > 0 => n,
        _ => return,
    };
    let req = String::from_utf8_lossy(&buf[..n]);
    let mut lines = req.lines();
    let first = lines.next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("");
    let body = req.split_once("\r\n\r\n").map(|(_, b)| b).unwrap_or("");

    let (status, resp_body) = match (method, path) {
        ("GET", "/healthz") => (200, r#"{"status":"ok"}"#.to_string()),
        ("POST", "/v1/register") => {
            let code_raw = extract_json_string(body, "code").unwrap_or_default();
            let endpoint = extract_json_string(body, "endpoint").unwrap_or_default();
            let relay = extract_json_string(body, "relay").unwrap_or_else(|| "iroh-default".into());
            match DeviceCode::parse(&code_raw) {
                Ok(code) if !endpoint.is_empty() => {
                    let mut guard = store.lock().unwrap();
                    guard.retain(|_, v| v.updated_at.elapsed() < RECORD_TTL);
                    guard.insert(
                        code.as_digits().to_string(),
                        PeerRecord {
                            endpoint,
                            relay,
                            updated_at: Instant::now(),
                        },
                    );
                    (200, format!(r#"{{"ok":true,"code":"{}"}}"#, code.format_grouped()))
                }
                _ => (400, r#"{"error":"invalid code or endpoint"}"#.to_string()),
            }
        }
        ("GET", p) if p.starts_with("/v1/lookup/") => {
            let raw = &p["/v1/lookup/".len()..];
            match DeviceCode::parse(raw) {
                Ok(code) => {
                    let mut guard = store.lock().unwrap();
                    guard.retain(|_, v| v.updated_at.elapsed() < RECORD_TTL);
                    if let Some(rec) = guard.get(code.as_digits()) {
                        (
                            200,
                            format!(
                                r#"{{"code":"{}","endpoint":"{}","relay":"{}"}}"#,
                                code.as_digits(),
                                rec.endpoint,
                                rec.relay
                            ),
                        )
                    } else {
                        (404, r#"{"error":"not_found"}"#.to_string())
                    }
                }
                Err(_) => (400, r#"{"error":"invalid_code"}"#.to_string()),
            }
        }
        _ => (404, r#"{"error":"route_not_found"}"#.to_string()),
    };

    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Error",
    };
    let resp = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
        resp_body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}
