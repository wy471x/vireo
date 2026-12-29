//! Linux host media, diagnostics, NVENC/NVDEC UDP loopback PoC, Wayland Portal ScreenCast,
//! real `uinput` input injection, and `iroh` QUIC Datagram live streaming.

pub mod portal;
pub mod stream;
pub mod uinput;

use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::net::UdpSocket;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use vireo_core::{FrameReassembler, now_micros, packetize_frame};
use vireo_proto::{InputEvent, VideoCodec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureBackend {
    WaylandPortalPipeWire,
    X11Shm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderBackend {
    Nvenc,
    VaApi,
    Software,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputBackend {
    Uinput,
    PortalLibEi,
    ViewOnly,
}

pub trait InputInjector {
    fn backend(&self) -> InputBackend;
    fn inject(&mut self, event: &InputEvent) -> Result<(), String>;
}

/// Checks `/dev/uinput` write permission; falls back cleanly to ViewOnly mode.
pub struct LinuxInputGuard {
    backend: InputBackend,
}

impl LinuxInputGuard {
    pub fn probe() -> Self {
        let writable = OpenOptions::new().write(true).open("/dev/uinput").is_ok();
        Self {
            backend: if writable {
                InputBackend::Uinput
            } else {
                InputBackend::ViewOnly
            },
        }
    }

    pub fn is_writable(&self) -> bool {
        self.backend == InputBackend::Uinput
    }
}

impl InputInjector for LinuxInputGuard {
    fn backend(&self) -> InputBackend {
        self.backend
    }

    fn inject(&mut self, _event: &InputEvent) -> Result<(), String> {
        if self.backend == InputBackend::ViewOnly {
            return Err("view-only mode: /dev/uinput not writable".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct DoctorReport {
    pub desktop: String,
    pub session_type: String,
    pub has_pipewiresrc: bool,
    pub has_nvh264enc: bool,
    pub has_nvh265enc: bool,
    pub has_nvh264dec: bool,
    pub has_glcolorconvert: bool,
    pub uinput_writable: bool,
}

fn gst_has_element(name: &str) -> bool {
    Command::new("gst-inspect-1.0")
        .arg(name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn run_doctor() -> DoctorReport {
    DoctorReport {
        desktop: std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "unknown".into()),
        session_type: std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".into()),
        has_pipewiresrc: gst_has_element("pipewiresrc"),
        has_nvh264enc: gst_has_element("nvh264enc"),
        has_nvh265enc: gst_has_element("nvh265enc"),
        has_nvh264dec: gst_has_element("nvh264dec"),
        has_glcolorconvert: gst_has_element("glcolorconvert"),
        uinput_writable: LinuxInputGuard::probe().is_writable(),
    }
}

#[derive(Debug, Clone)]
pub struct BenchResult {
    pub width: u32,
    pub height: u32,
    pub target_fps: u32,
    pub frames_sent: usize,
    pub frames_decoded: usize,
    pub elapsed_secs: f64,
    pub achieved_fps: f64,
    pub total_bytes: usize,
    pub p50_ms: f64,
    pub p95_ms: f64,
    pub max_ms: f64,
}

/// Runs a real GStreamer NVENC -> Vireo UDP Datagram -> NVDEC loopback benchmark.
pub fn run_nvenc_udp_bench(
    width: u32,
    height: u32,
    fps: u32,
    bitrate_kbps: u32,
    num_frames: usize,
) -> Result<BenchResult, String> {
    let rx_sock = UdpSocket::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    rx_sock
        .set_read_timeout(Some(Duration::from_millis(800)))
        .map_err(|e| e.to_string())?;
    let rx_addr = rx_sock.local_addr().map_err(|e| e.to_string())?;
    let tx_sock = UdpSocket::bind("127.0.0.1:0").map_err(|e| e.to_string())?;

    // Spawn NVDEC receiver pipeline reading raw H.264 Annex-B from stdin.
    let mut dec_child = Command::new("gst-launch-1.0")
        .args([
            "-q",
            "fdsrc",
            "fd=0",
            "!",
            "h264parse",
            "!",
            "nvh264dec",
            "!",
            "fakesink",
            "sync=false",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn nvdec: {e}"))?;
    let mut dec_stdin = dec_child.stdin.take().ok_or("missing dec stdin")?;

    let latencies_us: Arc<Mutex<Vec<u64>>> = Arc::new(Mutex::new(Vec::with_capacity(num_frames)));
    let lat_clone = Arc::clone(&latencies_us);

    let rx_handle = std::thread::spawn(move || -> usize {
        let mut reassembler = FrameReassembler::default();
        let mut buf = [0u8; 2048];
        let mut decoded = 0usize;
        while decoded < num_frames {
            match rx_sock.recv(&mut buf) {
                Ok(n) => {
                    if let Ok(Some(frame)) = reassembler.push(&buf[..n]) {
                        let _ = dec_stdin.write_all(&frame.data);
                        let _ = dec_stdin.flush();
                        let delta = now_micros().saturating_sub(frame.timestamp_us);
                        lat_clone.lock().unwrap().push(delta);
                        decoded += 1;
                    }
                }
                Err(_) => break,
            }
        }
        drop(dec_stdin);
        decoded
    });

    // Spawn NVENC sender pipeline emitting Annex-B H.264 Access Units to stdout.
    let caps = format!(
        "video/x-raw,width={width},height={height},framerate={fps}/1,format=NV12"
    );
    let mut enc_child = Command::new("gst-launch-1.0")
        .args([
            "-q",
            "videotestsrc",
            "is-live=true",
            &format!("num-buffers={num_frames}"),
            "!",
            &caps,
            "!",
            "nvh264enc",
            "preset=low-latency-hq",
            "rc-mode=cbr",
            &format!("bitrate={bitrate_kbps}"),
            "zerolatency=true",
            "gop-size=60",
            "!",
            "h264parse",
            "config-interval=-1",
            "!",
            "video/x-h264,stream-format=byte-stream,alignment=au",
            "!",
            "fdsink",
            "fd=1",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn nvenc: {e}"))?;
    let mut enc_stdout = enc_child.stdout.take().ok_or("missing enc stdout")?;

    let start = Instant::now();
    let mut pending = Vec::<u8>::with_capacity(256 * 1024);
    let mut read_buf = [0u8; 65536];
    let mut frame_id = 0u64;
    let mut total_bytes = 0usize;

    loop {
        let n = enc_stdout.read(&mut read_buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        pending.extend_from_slice(&read_buf[..n]);

        // Extract complete Annex-B NAL units / access units delimited by 00 00 00 01.
        while let Some(next_pos) = find_start_code(&pending, 4) {
            let au: Vec<u8> = pending.drain(..next_pos).collect();
            if au.len() > 4 {
                total_bytes += au.len();
                let is_keyframe = is_idr_nal(&au);
                let ts = now_micros();
                for pkt in packetize_frame(frame_id, ts, VideoCodec::H264, is_keyframe, &au) {
                    let _ = tx_sock.send_to(&pkt, rx_addr);
                }
                frame_id += 1;
            }
        }
    }
    if pending.len() > 4 {
        total_bytes += pending.len();
        let ts = now_micros();
        for pkt in packetize_frame(frame_id, ts, VideoCodec::H264, is_idr_nal(&pending), &pending) {
            let _ = tx_sock.send_to(&pkt, rx_addr);
        }
        frame_id += 1;
    }

    let _ = enc_child.wait();
    let frames_decoded = rx_handle.join().unwrap_or(0);
    let _ = dec_child.wait();
    let elapsed_secs = start.elapsed().as_secs_f64();

    let mut lats = latencies_us.lock().unwrap().clone();
    lats.sort_unstable();
    let pct = |p: f64| -> f64 {
        if lats.is_empty() {
            return 0.0;
        }
        let idx = (((lats.len() - 1) as f64) * p).round() as usize;
        lats[idx] as f64 / 1000.0
    };

    Ok(BenchResult {
        width,
        height,
        target_fps: fps,
        frames_sent: frame_id as usize,
        frames_decoded,
        elapsed_secs,
        achieved_fps: if elapsed_secs > 0.0 {
            frames_decoded as f64 / elapsed_secs
        } else {
            0.0
        },
        total_bytes,
        p50_ms: pct(0.50),
        p95_ms: pct(0.95),
        max_ms: lats.last().copied().unwrap_or(0) as f64 / 1000.0,
    })
}

pub(crate) fn find_start_code(buf: &[u8], from: usize) -> Option<usize> {
    if buf.len() < from + 4 {
        return None;
    }
    buf[from..]
        .windows(4)
        .position(|w| w == [0, 0, 0, 1])
        .map(|pos| pos + from)
}

pub(crate) fn is_idr_nal(au: &[u8]) -> bool {
    au.windows(5).any(|w| w[0..4] == [0, 0, 0, 1] && (w[4] & 0x1F) == 5)
}
