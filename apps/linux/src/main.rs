use std::net::UdpSocket;

use vireo_core::{SessionConfig, coord_lookup, coord_register};
use vireo_host_linux::{run_doctor, run_nvenc_udp_bench};
use vireo_proto::DeviceCode;

fn print_help() {
    println!("Vireo — low-latency open-source native remote desktop");
    println!("Usage:");
    println!("  vireo doctor                                   Check Hyprland/Wayland, GStreamer NVENC, and /dev/uinput");
    println!("  vireo bench [--fps 60] [--frames 120]          Run local NVENC -> UDP datagram -> NVDEC latency PoC");
    println!("  vireo host [--coord http://127.0.0.1:8787]     Register 9-digit code and wait for handshake");
    println!("  vireo connect <9-digit-code> [--coord URL]     Resolve 9-digit code and perform UDP handshake");
}

fn parse_flag(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 || args[1] == "--help" || args[1] == "-h" {
        print_help();
        return;
    }

    match args[1].as_str() {
        "doctor" => {
            let r = run_doctor();
            println!("Vireo Linux Doctor");
            println!("  Desktop / Session : {} / {}", r.desktop, r.session_type);
            println!("  pipewiresrc       : {}", if r.has_pipewiresrc { "OK" } else { "MISSING" });
            println!("  nvh264enc         : {}", if r.has_nvh264enc { "OK" } else { "MISSING" });
            println!("  nvh265enc         : {}", if r.has_nvh265enc { "OK" } else { "MISSING" });
            println!("  nvh264dec         : {}", if r.has_nvh264dec { "OK" } else { "MISSING" });
            println!("  glcolorconvert    : {}", if r.has_glcolorconvert { "OK" } else { "MISSING" });
            println!(
                "  /dev/uinput       : {}",
                if r.uinput_writable {
                    "OK (full control)"
                } else {
                    "VIEW-ONLY (run deploy/udev/setup-uinput.sh)"
                }
            );
        }
        "bench" => {
            let width = parse_flag(&args, "--width").and_then(|v| v.parse().ok()).unwrap_or(1920);
            let height = parse_flag(&args, "--height").and_then(|v| v.parse().ok()).unwrap_or(1080);
            let fps = parse_flag(&args, "--fps").and_then(|v| v.parse().ok()).unwrap_or(60);
            let frames = parse_flag(&args, "--frames").and_then(|v| v.parse().ok()).unwrap_or(120);
            let bitrate = parse_flag(&args, "--bitrate").and_then(|v| v.parse().ok()).unwrap_or(12000);

            match run_nvenc_udp_bench(width, height, fps, bitrate, frames) {
                Ok(res) => {
                    println!(
                        "Vireo M1.1 Bench: {}x{}@{}fps | sent={} decoded={} | achieved={:.1}fps | bytes={} | p50={:.2}ms p95={:.2}ms max={:.2}ms",
                        res.width,
                        res.height,
                        res.target_fps,
                        res.frames_sent,
                        res.frames_decoded,
                        res.achieved_fps,
                        res.total_bytes,
                        res.p50_ms,
                        res.p95_ms,
                        res.max_ms
                    );
                }
                Err(e) => {
                    eprintln!("bench failed: {e}");
                    std::process::exit(1);
                }
            }
        }
        "host" => {
            let mut cfg = SessionConfig::default();
            if let Some(url) = parse_flag(&args, "--coord") {
                cfg.coord_url = url;
            }
            if let Some(code_raw) = parse_flag(&args, "--code") {
                cfg.device_code = DeviceCode::parse(&code_raw).expect("invalid --code");
            }
            let sock = UdpSocket::bind("127.0.0.1:0").expect("bind host udp");
            let endpoint = sock.local_addr().unwrap().to_string();
            coord_register(&cfg.coord_url, &cfg.device_code, &endpoint)
                .expect("coord register failed");
            println!(
                "Vireo Host ready: code={} endpoint={} coord={}",
                cfg.device_code.format_grouped(),
                endpoint,
                cfg.coord_url
            );

            let mut buf = [0u8; 256];
            if let Ok((n, peer)) = sock.recv_from(&mut buf) {
                let msg = String::from_utf8_lossy(&buf[..n]);
                println!("Accepted peer {peer}: {msg}");
                let _ = sock.send_to(b"VIREO_OK_LAN_DIRECT", peer);
            }
        }
        "connect" => {
            let raw_code = args.get(2).expect("missing 9-digit device code");
            let code = DeviceCode::parse(raw_code).expect("invalid 9-digit code");
            let coord_url = parse_flag(&args, "--coord")
                .unwrap_or_else(|| "http://127.0.0.1:8787".to_string());
            let endpoint = coord_lookup(&coord_url, &code).expect("coord lookup failed");
            let sock = UdpSocket::bind("127.0.0.1:0").expect("bind client udp");
            sock.send_to(b"VIREO_HELLO", &endpoint).expect("send hello");
            let mut buf = [0u8; 256];
            let (n, _) = sock.recv_from(&mut buf).expect("recv handshake reply");
            println!(
                "Connected to {} ({}) -> {}",
                code.format_grouped(),
                endpoint,
                String::from_utf8_lossy(&buf[..n])
            );
        }
        other => {
            eprintln!("unknown subcommand: {other}");
            print_help();
            std::process::exit(1);
        }
    }
}
