//! Live GStreamer NVENC/NVDEC streaming over authenticated `VireoConnection` (`iroh` QUIC Datagrams).

use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::sync::Notify;
use tracing::{info, warn};
use vireo_core::{
    DEFAULT_MAX_RELAY_BITRATE_KBPS, VideoDatagramReassembler, VireoConnection, now_micros,
};
use vireo_proto::{ControlMessage, LinkPath, VideoCodec, VideoFrameHeader};

use crate::portal::acquire_portal_screencast;
use crate::uinput::LinuxInputDevice;
use crate::{InputInjector, find_start_code, is_idr_nal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VideoSourceKind {
    PipeWire,
    TestPattern,
}

#[derive(Debug, Clone)]
pub struct HostStreamConfig {
    pub source: VideoSourceKind,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
    pub max_frames: Option<usize>,
}

impl Default for HostStreamConfig {
    fn default() -> Self {
        Self {
            source: VideoSourceKind::PipeWire,
            width: 1920,
            height: 1080,
            fps: 60,
            bitrate_kbps: 12000,
            max_frames: None,
        }
    }
}

/// Streams H.264 NVENC video over `VireoConnection` QUIC Datagrams while handling
/// incoming `ControlMessage::Input` events on the reliable control stream.
pub async fn run_host_session(
    mut conn: VireoConnection,
    cfg: HostStreamConfig,
) -> Result<usize, String> {
    let stats = conn.link_stats();
    let effective_bitrate = if stats.path == LinkPath::Relay {
        cfg.bitrate_kbps.min(DEFAULT_MAX_RELAY_BITRATE_KBPS)
    } else {
        cfg.bitrate_kbps
    };

    let (mut enc_child, stream_w, stream_h, _portal_guard) = match cfg.source {
        VideoSourceKind::PipeWire => {
            let portal = acquire_portal_screencast().await?;
            let fd = portal.raw_fd();
            let node_id = portal.node_id;
            let w = portal.width;
            let h = portal.height;
            info!(
                node_id,
                width = w,
                height = h,
                fps = cfg.fps,
                bitrate_kbps = effective_bitrate,
                "acquired Wayland portal ScreenCast stream"
            );
            let child = spawn_pipewire_nvenc(fd, node_id, cfg.fps, effective_bitrate)?;
            (child, w, h, Some(portal))
        }
        VideoSourceKind::TestPattern => {
            let child = spawn_test_nvenc(
                cfg.width,
                cfg.height,
                cfg.fps,
                effective_bitrate,
                cfg.max_frames,
            )?;
            (child, cfg.width, cfg.height, None)
        }
    };

    let enc_stdout = enc_child
        .stdout
        .take()
        .ok_or_else(|| "encoder stdout missing".to_string())?;

    let stop = Arc::new(Notify::new());
    let stop_ctrl = Arc::clone(&stop);
    let raw_conn = conn.raw_connection().clone();

    // Spawn blocking encoder reader -> QUIC Datagram sender.
    let video_task = tokio::task::spawn_blocking(move || -> Result<usize, String> {
        let mut reader = enc_stdout;
        let mut pending = Vec::<u8>::with_capacity(256 * 1024);
        let mut read_buf = [0u8; 65536];
        let mut frame_id = 0u64;

        let max_dgram = raw_conn.max_datagram_size().unwrap_or(1200);
        let mut send_au = |au: &[u8]| -> Result<(), String> {
            let hdr = VideoFrameHeader {
                frame_id,
                timestamp_us: now_micros(),
                codec: VideoCodec::H264,
                width: stream_w,
                height: stream_h,
                is_keyframe: is_idr_nal(au),
            };
            let pkts = vireo_proto::packetize_video_frame(&hdr, au, max_dgram)
                .map_err(|e| e.to_string())?;
            for pkt in pkts {
                raw_conn
                    .send_datagram(bytes::Bytes::from(pkt))
                    .map_err(|e| format!("send_datagram: {e}"))?;
            }
            frame_id += 1;
            Ok(())
        };

        loop {
            let n = reader.read(&mut read_buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            pending.extend_from_slice(&read_buf[..n]);
            while let Some(next_pos) = find_start_code(&pending, 4) {
                let au: Vec<u8> = pending.drain(..next_pos).collect();
                if au.len() > 4 && send_au(&au).is_err() {
                    let _ = enc_child.kill();
                    return Ok(frame_id as usize);
                }
            }
        }
        if pending.len() > 4 {
            let _ = send_au(&pending);
        }
        let _ = enc_child.wait();
        stop_ctrl.notify_one();
        Ok(frame_id as usize)
    });

    // Reliable control loop: receive remote keyboard/mouse events and inject via uinput.
    let mut input = LinuxInputDevice::open_or_view_only();
    info!(backend = ?input.backend(), "host input injector initialized");

    loop {
        tokio::select! {
            _ = stop.notified() => break,
            msg = conn.recv_control() => {
                match msg {
                    Ok(ControlMessage::Input { event }) => {
                        if let Err(e) = input.inject(&event) {
                            warn!(error = %e, "input inject skipped");
                        }
                    }
                    Ok(ControlMessage::Ping { sent_at_us }) => {
                        let _ = conn.send_control(&ControlMessage::Pong { sent_at_us }).await;
                    }
                    Ok(ControlMessage::Bye { reason }) => {
                        info!(%reason, "client disconnected cleanly");
                        break;
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
        }
    }

    let sent = video_task.await.unwrap_or(Ok(0))?;
    conn.close("host session finished").await;
    Ok(sent)
}

#[derive(Debug, Clone)]
pub struct ClientStreamSummary {
    pub frames_decoded: usize,
    pub elapsed_secs: f64,
    pub achieved_fps: f64,
    pub path: LinkPath,
    pub rtt_ms: u32,
}

/// Receives H.264 video frames over `VireoConnection` QUIC Datagrams and decodes them
/// via NVDEC into either a native Wayland/GL window (`headless = false`) or `fakesink` (`headless = true`).
pub async fn run_client_session(
    conn: VireoConnection,
    headless: bool,
    max_frames: Option<usize>,
) -> Result<ClientStreamSummary, String> {
    let sink = if headless { "fakesink" } else { "autovideosink" };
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
            sink,
            "sync=false",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn client nvdec ({sink}): {e}"))?;
    let mut dec_stdin = dec_child.stdin.take().ok_or("missing decoder stdin")?;

    let mut reassembler = VideoDatagramReassembler::default();
    let start = Instant::now();
    let mut last_report = Instant::now();
    let mut frames_decoded = 0usize;
    let mut window_frames = 0usize;

    loop {
        if let Some(limit) = max_frames {
            if frames_decoded >= limit {
                break;
            }
        }

        let recv = tokio::time::timeout(Duration::from_secs(3), conn.recv_video_datagram()).await;
        match recv {
            Ok(Ok((hdr, payload))) => {
                if let Some(frame) = reassembler.push(hdr, payload) {
                    if dec_stdin.write_all(&frame.data).is_err() {
                        break;
                    }
                    let _ = dec_stdin.flush();
                    frames_decoded += 1;
                    window_frames += 1;

                    if last_report.elapsed() >= Duration::from_secs(1) {
                        let st = conn.link_stats();
                        let fps = window_frames as f64 / last_report.elapsed().as_secs_f64();
                        println!(
                            "[vireo] path={:?} rtt={}ms fps={:.1} decoded={} dropped={}",
                            st.path, st.rtt_ms, fps, frames_decoded, reassembler.dropped_frames
                        );
                        window_frames = 0;
                        last_report = Instant::now();
                    }
                }
            }
            Ok(Err(_)) | Err(_) => break,
        }
    }

    let final_stats = conn.link_stats();
    drop(dec_stdin);
    let _ = dec_child.wait();
    conn.close("client closed").await;

    let elapsed_secs = start.elapsed().as_secs_f64();
    Ok(ClientStreamSummary {
        frames_decoded,
        elapsed_secs,
        achieved_fps: if elapsed_secs > 0.0 {
            frames_decoded as f64 / elapsed_secs
        } else {
            0.0
        },
        path: final_stats.path,
        rtt_ms: final_stats.rtt_ms,
    })
}

fn spawn_pipewire_nvenc(
    pipewire_fd: i32,
    node_id: u32,
    fps: u32,
    bitrate_kbps: u32,
) -> Result<Child, String> {
    // Clear FD_CLOEXEC in pre_exec so gst-launch-1.0 inherits the Portal PipeWire fd.
    let mut cmd = Command::new("gst-launch-1.0");
    cmd.args([
        "-q",
        "pipewiresrc",
        &format!("fd={pipewire_fd}"),
        &format!("path={node_id}"),
        "do-timestamp=true",
        "keepalive-time=1000",
        "!",
        "videoconvert",
        "!",
        &format!("video/x-raw,format=NV12,framerate={fps}/1"),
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
    .stderr(Stdio::null());

    unsafe {
        cmd.pre_exec(move || {
            let flags = libc::fcntl(pipewire_fd, libc::F_GETFD);
            if flags >= 0 {
                libc::fcntl(pipewire_fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC);
            }
            Ok(())
        });
    }

    cmd.spawn().map_err(|e| format!("spawn pipewire nvenc: {e}"))
}

fn spawn_test_nvenc(
    width: u32,
    height: u32,
    fps: u32,
    bitrate_kbps: u32,
    max_frames: Option<usize>,
) -> Result<Child, String> {
    let mut args = vec!["-q".to_string(), "videotestsrc".to_string(), "is-live=true".to_string()];
    if let Some(n) = max_frames {
        args.push(format!("num-buffers={n}"));
    }
    args.extend([
        "!".into(),
        format!("video/x-raw,width={width},height={height},framerate={fps}/1,format=NV12"),
        "!".into(),
        "nvh264enc".into(),
        "preset=low-latency-hq".into(),
        "rc-mode=cbr".into(),
        format!("bitrate={bitrate_kbps}"),
        "zerolatency=true".into(),
        "gop-size=60".into(),
        "!".into(),
        "h264parse".into(),
        "config-interval=-1".into(),
        "!".into(),
        "video/x-h264,stream-format=byte-stream,alignment=au".into(),
        "!".into(),
        "fdsink".into(),
        "fd=1".into(),
    ]);

    Command::new("gst-launch-1.0")
        .args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("spawn test nvenc: {e}"))
}
