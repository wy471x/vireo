mod ui;

use vireo_core::{HostHandle, RelayPreference, TransportConfig, connect_by_code};
use vireo_host_linux::stream::{
    HostStreamConfig, VideoSourceKind, run_client_session, run_host_session,
};
use vireo_host_linux::{run_doctor, run_nvenc_udp_bench};
use vireo_proto::{DeviceCode, VireoLink};

fn print_help() {
    println!("Vireo — low-latency open-source native remote desktop");
    println!("Usage:");
    println!("  vireo [ui]                                                  Launch native GTK4 desktop app");
    println!("  vireo doctor                                                Check Hyprland/Wayland, NVENC/NVDEC, and /dev/uinput");
    println!("  vireo bench [--fps 60] [--frames 120]                       Run local NVENC -> UDP -> NVDEC latency benchmark");
    println!("  vireo host [--coord URL] [--code 9-digits] [--pin PIN]      Start iroh host + live streaming");
    println!("             [--source pipewire|test] [--fps 60] [--frames N]");
    println!("  vireo connect <9-digit|vireo://...> [--coord URL] [--pin P] Connect over iroh and open live NVDEC window");
    println!("                [--headless] [--max-frames N]");
}

fn parse_flag(args: &[String], flag: &str) -> Option<String> {
    args.windows(2).find(|w| w[0] == flag).map(|w| w[1].clone())
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

#[tokio::main]
async fn main() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .try_init();

    let args: Vec<String> = std::env::args().collect();
    if args.len() < 2 || args[1] == "ui" {
        ui::run_gtk_ui();
        return;
    }
    if args[1] == "--help" || args[1] == "-h" {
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
            let coord_url = parse_flag(&args, "--coord")
                .unwrap_or_else(|| "http://127.0.0.1:8787".to_string());
            let preferred_code = parse_flag(&args, "--code")
                .map(|c| DeviceCode::parse(&c).expect("invalid --code"));
            let pin = parse_flag(&args, "--pin");
            let source = match parse_flag(&args, "--source").as_deref() {
                Some("test") => VideoSourceKind::TestPattern,
                _ => VideoSourceKind::PipeWire,
            };
            let fps = parse_flag(&args, "--fps").and_then(|v| v.parse().ok()).unwrap_or(60);
            let bitrate_kbps = parse_flag(&args, "--bitrate")
                .and_then(|v| v.parse().ok())
                .unwrap_or(12000);
            let max_frames = parse_flag(&args, "--frames").and_then(|v| v.parse().ok());
            let no_relay = has_flag(&args, "--no-relay");

            let mut tcfg = TransportConfig::default();
            tcfg.coord_url = Some(coord_url.clone());
            if no_relay {
                tcfg.relay_preference = RelayPreference::Disabled;
            }

            let host = HostHandle::start(tcfg, preferred_code)
                .await
                .expect("failed to start Vireo host");
            let link = VireoLink {
                code: host.device_code().clone(),
                coord_url: Some(coord_url),
                relay_url: None,
            };
            println!(
                "Vireo Host ready | code={} | link={} | endpoint={}",
                host.device_code().format_grouped(),
                link.to_uri(),
                host.endpoint_id()
            );

            let conn = host
                .accept_session(pin.as_deref())
                .await
                .expect("failed to accept session");
            let stream_cfg = HostStreamConfig {
                source,
                fps,
                bitrate_kbps,
                max_frames,
                ..HostStreamConfig::default()
            };
            match run_host_session(conn, stream_cfg).await {
                Ok(sent) => println!("Host session finished (sent {sent} video AUs)"),
                Err(e) => {
                    eprintln!("host stream error: {e}");
                    host.shutdown().await;
                    std::process::exit(1);
                }
            }
            host.shutdown().await;
        }
        "connect" => {
            let raw_target = args.get(2).expect("missing 9-digit device code or vireo:// link");
            let (code, link_coord) = if raw_target.starts_with("vireo://connect/") {
                let link = VireoLink::parse(raw_target).expect("invalid vireo:// link");
                (link.code, link.coord_url)
            } else {
                (DeviceCode::parse(raw_target).expect("invalid 9-digit code"), None)
            };
            let coord_url = parse_flag(&args, "--coord")
                .or(link_coord)
                .unwrap_or_else(|| "http://127.0.0.1:8787".to_string());
            let pin = parse_flag(&args, "--pin");
            let headless = has_flag(&args, "--headless");
            let max_frames = parse_flag(&args, "--max-frames").and_then(|v| v.parse().ok());
            let no_relay = has_flag(&args, "--no-relay");

            let mut tcfg = TransportConfig::default();
            tcfg.coord_url = Some(coord_url);
            if no_relay {
                tcfg.relay_preference = RelayPreference::Disabled;
            }

            let conn = connect_by_code(&code, pin.as_deref(), tcfg)
                .await
                .expect("failed to connect to Vireo host");
            println!(
                "Connected to {} ({}) | path={:?} | rtt={}ms",
                conn.peer_name,
                code.format_grouped(),
                conn.link_stats().path,
                conn.link_stats().rtt_ms
            );

            match run_client_session(conn, headless, max_frames).await {
                Ok(sum) => println!(
                    "Client session finished: decoded={} frames | achieved={:.1}fps | path={:?} | rtt={}ms",
                    sum.frames_decoded, sum.achieved_fps, sum.path, sum.rtt_ms
                ),
                Err(e) => {
                    eprintln!("client stream error: {e}");
                    std::process::exit(1);
                }
            }
        }
        other => {
            eprintln!("unknown subcommand: {other}");
            print_help();
            std::process::exit(1);
        }
    }
}
