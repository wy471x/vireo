//! WebSocket <-> Vireo `iroh` session bridge.
//!
//! Bridges each browser WebSocket connection at `/ws/session` to a native Vireo `iroh` host:
//! - Resolves the 9-digit pairing code (or `vireo://` link) through `vireo-coord`
//! - Completes the channel-bound HMAC PIN handshake over QUIC
//! - Reassembles host QUIC video datagrams into compact binary WebSocket frames (`VWVF`)
//! - Translates browser JSON input/clipboard/keyframe messages to `ControlMessage`
//! - Streams periodic `LinkStats` telemetry (path, RTT, live FPS, measured bitrate, resolution)

use std::sync::Arc;
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};
use vireo_core::{
    CoordClient, CoreError, DEFAULT_MAX_RELAY_BITRATE_KBPS, RelayPreference, TransportConfig,
    VideoDatagramReassembler, connect_by_addr, payload_to_endpoint_addr, recv_control_message,
    send_control_message,
};
use vireo_proto::{
    ControlMessage, DeviceCode, InputEvent, VIDEO_DATAGRAM_HEADER_LEN, VideoCodec,
    VideoDatagramHeader, VireoLink,
};

use crate::GatewayState;
use crate::keymap::{dom_code_to_evdev, swap_meta_and_ctrl};
use crate::protocol::{ClientWsMessage, ServerWsMessage, encode_ws_video_frame};

const WS_OUTBOUND_CAPACITY: usize = 64;
const CONTROL_OUTBOUND_CAPACITY: usize = 128;
const TELEMETRY_INTERVAL: Duration = Duration::from_millis(500);

struct SessionGuard {
    state: GatewayState,
}

impl SessionGuard {
    fn enter(state: GatewayState) -> Self {
        state.active_sessions.fetch_add(1, Ordering::Relaxed);
        Self { state }
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.state.active_sessions.fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Default)]
struct VideoTelemetryCounters {
    frames_in_window: AtomicU32,
    bytes_in_window: AtomicU64,
    dropped_frames: AtomicU64,
    width: AtomicU16,
    height: AtomicU16,
    codec_tag: AtomicU8,
}

impl VideoTelemetryCounters {
    fn record_frame(&self, bytes: usize, width: u16, height: u16, codec: VideoCodec, dropped: u64) {
        self.frames_in_window.fetch_add(1, Ordering::Relaxed);
        self.bytes_in_window
            .fetch_add(bytes as u64, Ordering::Relaxed);
        self.dropped_frames.store(dropped, Ordering::Relaxed);
        if width > 0 {
            self.width.store(width, Ordering::Relaxed);
        }
        if height > 0 {
            self.height.store(height, Ordering::Relaxed);
        }
        self.codec_tag.store(codec as u8, Ordering::Relaxed);
    }

    fn take_window(&self) -> (u32, u64, u16, u16, Option<VideoCodec>, u64) {
        let frames = self.frames_in_window.swap(0, Ordering::Relaxed);
        let bytes = self.bytes_in_window.swap(0, Ordering::Relaxed);
        let width = self.width.load(Ordering::Relaxed);
        let height = self.height.load(Ordering::Relaxed);
        let codec = VideoCodec::from_u8(self.codec_tag.load(Ordering::Relaxed));
        let dropped = self.dropped_frames.load(Ordering::Relaxed);
        (frames, bytes, width, height, codec, dropped)
    }
}

pub async fn handle_ws_session(socket: WebSocket, state: GatewayState) {
    let _guard = SessionGuard::enter(state.clone());
    let (mut ws_sink, mut ws_stream) = socket.split();

    // Wait for initial Connect message (allow Ping while idle).
    let connect_req = loop {
        match ws_stream.next().await {
            Some(Ok(Message::Text(text))) => match serde_json::from_str::<ClientWsMessage>(&text) {
                Ok(ClientWsMessage::Ping { ts_ms }) => {
                    if send_json(&mut ws_sink, &ServerWsMessage::Pong { ts_ms })
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                Ok(msg @ ClientWsMessage::Connect { .. }) => break msg,
                Ok(_) => {
                    let _ = send_json(
                        &mut ws_sink,
                        &ServerWsMessage::Error {
                            code: "not_connected".to_string(),
                            message: "Send a 'connect' message first".to_string(),
                            fatal: false,
                        },
                    )
                    .await;
                }
                Err(e) => {
                    let _ = send_json(
                        &mut ws_sink,
                        &ServerWsMessage::Error {
                            code: "invalid_json".to_string(),
                            message: format!("Invalid JSON message: {e}"),
                            fatal: false,
                        },
                    )
                    .await;
                }
            },
            Some(Ok(Message::Ping(payload))) => {
                if ws_sink.send(Message::Pong(payload)).await.is_err() {
                    return;
                }
            }
            Some(Ok(Message::Close(_))) | None => return,
            Some(Ok(_)) => {}
            Some(Err(e)) => {
                debug!(error = %e, "websocket closed before connect");
                return;
            }
        }
    };

    let ClientWsMessage::Connect {
        code: raw_code,
        pin,
        coord_url,
        relay_url,
        allow_public_relay,
        max_bitrate_kbps,
        client_name,
    } = connect_req
    else {
        unreachable!()
    };

    // Step 1/4: Parse 9-digit code or vireo:// link & resolve via coordinator.
    let (device_code, link_coord, link_relay) = match parse_target(&raw_code) {
        Ok(parsed) => parsed,
        Err(msg) => {
            let _ = send_json(
                &mut ws_sink,
                &ServerWsMessage::Error {
                    code: "invalid_code".to_string(),
                    message: msg,
                    fatal: true,
                },
            )
            .await;
            return;
        }
    };

    let effective_coord = coord_url
        .filter(|s| !s.trim().is_empty())
        .or(link_coord)
        .unwrap_or_else(|| state.config.default_coord_url.clone());

    let effective_relay = relay_url
        .filter(|s| !s.trim().is_empty())
        .or(link_relay)
        .or_else(|| state.config.default_relay_url.clone());

    let allow_public = allow_public_relay.unwrap_or(state.config.allow_public_relay);
    let relay_preference = resolve_relay_preference(effective_relay, allow_public);

    if send_json(
        &mut ws_sink,
        &ServerWsMessage::Progress {
            step: 1,
            total: 4,
            stage: "resolving".to_string(),
            message: format!(
                "Resolving device {} via coordinator…",
                device_code.format_grouped()
            ),
        },
    )
    .await
    .is_err()
    {
        return;
    }

    let coord_client = match CoordClient::new(&effective_coord) {
        Ok(c) => c,
        Err(e) => {
            send_fatal_error(&mut ws_sink, "invalid_coord", e.to_string()).await;
            return;
        }
    };

    let resolved = match coord_client.resolve(&device_code).await {
        Ok(r) => r,
        Err(e) => {
            send_fatal_error(&mut ws_sink, "resolve_failed", e.to_string()).await;
            return;
        }
    };

    let endpoint_addr = match payload_to_endpoint_addr(&resolved.endpoint_addr) {
        Ok(a) => a,
        Err(e) => {
            send_fatal_error(&mut ws_sink, "resolve_failed", e.to_string()).await;
            return;
        }
    };

    // Step 2/4: Probe LAN / P2P / Relay & dial iroh host.
    if send_json(
        &mut ws_sink,
        &ServerWsMessage::Progress {
            step: 2,
            total: 4,
            stage: "connecting".to_string(),
            message: format!(
                "Probing optimal path to {} (LAN / P2P / Relay)…",
                resolved.device_name
            ),
        },
    )
    .await
    .is_err()
    {
        return;
    }

    let mut tcfg = TransportConfig {
        device_name: client_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "vireo-web".to_string()),
        coord_url: Some(effective_coord),
        relay_preference,
        ..TransportConfig::default()
    };

    if let Some(cap) = max_bitrate_kbps.filter(|&v| v > 0) {
        tcfg.max_direct_bitrate_kbps = cap;
        tcfg.max_relay_bitrate_kbps = cap.min(DEFAULT_MAX_RELAY_BITRATE_KBPS);
    }

    // Step 3/4: Authenticate session (channel-bound HMAC-SHA256 PIN proof).
    if send_json(
        &mut ws_sink,
        &ServerWsMessage::Progress {
            step: 3,
            total: 4,
            stage: "authenticating".to_string(),
            message: "Establishing encrypted QUIC session & verifying PIN…".to_string(),
        },
    )
    .await
    .is_err()
    {
        return;
    }

    let vireo_conn = match connect_by_addr(endpoint_addr, pin.as_deref(), tcfg).await {
        Ok(c) => c,
        Err(e) => {
            let err_code = match e {
                CoreError::Auth(_) => "auth_failed",
                CoreError::Signaling(_) => "resolve_failed",
                CoreError::Config(_) => "config_error",
                CoreError::Protocol(_) => "protocol_error",
                CoreError::Transport(_) => "connect_failed",
            };
            send_fatal_error(&mut ws_sink, err_code, e.to_string()).await;
            return;
        }
    };

    let initial_stats = vireo_conn.link_stats();
    let remote_id = vireo_conn.remote_id().to_string();
    let peer_name = vireo_conn.peer_name.clone();
    let negotiated_cap = vireo_conn.negotiated_max_bitrate_kbps;

    info!(
        code = %device_code.format_grouped(),
        peer = %peer_name,
        path = ?initial_stats.path,
        rtt_ms = initial_stats.rtt_ms,
        "web bridge connected to Vireo host"
    );

    if send_json(
        &mut ws_sink,
        &ServerWsMessage::Connected {
            peer_name: peer_name.clone(),
            device_code: device_code.format_grouped(),
            endpoint_id: remote_id,
            path: initial_stats.path,
            rtt_ms: initial_stats.rtt_ms,
            negotiated_max_bitrate_kbps: negotiated_cap,
        },
    )
    .await
    .is_err()
    {
        vireo_conn.close("browser disconnected during handshake").await;
        return;
    }

    if send_json(
        &mut ws_sink,
        &ServerWsMessage::Progress {
            step: 4,
            total: 4,
            stage: "first_frame".to_string(),
            message: "Waiting for first video frame…".to_string(),
        },
    )
    .await
    .is_err()
    {
        vireo_conn.close("browser disconnected").await;
        return;
    }

    // Split Vireo connection into concurrent full-duplex pipelines.
    let parts = vireo_conn.into_parts();
    let mut control_send = parts.control_send;
    let mut control_recv = parts.control_recv;
    let mut link_stats_rx = parts.link_stats_rx;
    let quic_conn = parts.conn;
    let endpoint = parts.endpoint;

    let (ws_out_tx, mut ws_out_rx) = mpsc::channel::<Message>(WS_OUTBOUND_CAPACITY);
    let (ctrl_out_tx, mut ctrl_out_rx) = mpsc::channel::<ControlMessage>(CONTROL_OUTBOUND_CAPACITY);
    let counters = Arc::new(VideoTelemetryCounters::default());

    // Immediately request a keyframe so browser WebCodecs decoder starts cleanly.
    let _ = ctrl_out_tx.try_send(ControlMessage::RequestKeyframe);

    // Emit initial LinkStats right away so HUD and E2E tests don't wait for the first timer tick.
    enqueue_json(
        &ws_out_tx,
        &ServerWsMessage::LinkStats {
            path: initial_stats.path,
            rtt_ms: initial_stats.rtt_ms,
            fps: 0.0,
            bitrate_kbps: 0,
            bitrate_cap_kbps: initial_stats.bitrate_kbps,
            width: 0,
            height: 0,
            codec: None,
            dropped_frames: 0,
        },
    );

    // Task 1: Forward outbound WS messages to browser sink.
    let ws_writer_task = tokio::spawn(async move {
        while let Some(msg) = ws_out_rx.recv().await {
            if ws_sink.send(msg).await.is_err() {
                break;
            }
        }
        let _ = ws_sink.close().await;
    });

    // Task 2: Forward outbound ControlMessages to host QUIC control stream.
    let ctrl_writer_task = tokio::spawn(async move {
        while let Some(msg) = ctrl_out_rx.recv().await {
            if let Err(e) = send_control_message(&mut control_send, &msg).await {
                debug!(error = %e, "host control stream write closed");
                break;
            }
        }
    });

    // Task 3: Receive host QUIC video datagrams, reassemble, and send binary VWVF frames to browser.
    let video_conn = quic_conn.clone();
    let video_ws_tx = ws_out_tx.clone();
    let video_counters = Arc::clone(&counters);
    let video_task = tokio::spawn(async move {
        let mut reassembler = VideoDatagramReassembler::default();
        loop {
            let data = match video_conn.read_datagram().await {
                Ok(d) => d,
                Err(e) => {
                    debug!(error = %e, "host video datagram reader ended");
                    break;
                }
            };
            let hdr = match VideoDatagramHeader::from_bytes(&data) {
                Ok(h) => h,
                Err(e) => {
                    warn!(error = %e, "dropped malformed video datagram");
                    continue;
                }
            };
            let payload = data.slice(VIDEO_DATAGRAM_HEADER_LEN..);
            if let Some(frame) = reassembler.push(hdr, payload) {
                video_counters.record_frame(
                    frame.data.len(),
                    frame.width,
                    frame.height,
                    frame.codec,
                    reassembler.dropped_frames,
                );
                let encoded = encode_ws_video_frame(&frame);
                let ws_msg = Message::Binary(encoded.into());
                if frame.is_keyframe {
                    // Always prefer delivering keyframes even under brief backpressure.
                    if video_ws_tx.send(ws_msg).await.is_err() {
                        break;
                    }
                } else {
                    match video_ws_tx.try_send(ws_msg) {
                        Ok(()) => {}
                        Err(mpsc::error::TrySendError::Full(_)) => {
                            // Drop delta frame under WS congestion to keep latency low.
                        }
                        Err(mpsc::error::TrySendError::Closed(_)) => break,
                    }
                }
            }
        }
    });

    // Task 4: Read incoming host ControlMessages (clipboard, ping, bye).
    let host_ctrl_ws_tx = ws_out_tx.clone();
    let host_ctrl_out_tx = ctrl_out_tx.clone();
    let host_ctrl_task = tokio::spawn(async move {
        loop {
            match recv_control_message(&mut control_recv).await {
                Ok(ControlMessage::Clipboard { text }) => {
                    enqueue_json(&host_ctrl_ws_tx, &ServerWsMessage::Clipboard { text });
                }
                Ok(ControlMessage::Ping { sent_at_us }) => {
                    let _ = host_ctrl_out_tx
                        .try_send(ControlMessage::Pong { sent_at_us });
                }
                Ok(ControlMessage::Bye { reason }) => {
                    enqueue_json(&host_ctrl_ws_tx, &ServerWsMessage::Disconnected { reason });
                    break;
                }
                Ok(ControlMessage::PathTelemetry {
                    path,
                    rtt_ms,
                    bitrate_cap_kbps,
                }) => {
                    debug!(?path, rtt_ms, ?bitrate_cap_kbps, "received host path telemetry");
                }
                Ok(_) => {}
                Err(e) => {
                    debug!(error = %e, "host control stream closed");
                    enqueue_json(
                        &host_ctrl_ws_tx,
                        &ServerWsMessage::Disconnected {
                            reason: "Host connection closed".to_string(),
                        },
                    );
                    break;
                }
            }
        }
    });

    // Task 5: Periodic telemetry pusher (LinkStats every 500ms + immediate on path hot-switch).
    let stats_ws_tx = ws_out_tx.clone();
    let stats_counters = Arc::clone(&counters);
    let telemetry_task = tokio::spawn(async move {
        let mut ticker = tokio::time::interval(TELEMETRY_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        ticker.tick().await;
        let mut last_tick = Instant::now();

        loop {
            tokio::select! {
                _ = ticker.tick() => {}
                res = link_stats_rx.changed() => {
                    if res.is_err() {
                        break;
                    }
                }
            }

            let elapsed = last_tick.elapsed().as_secs_f64().max(0.05);
            last_tick = Instant::now();
            let stats = *link_stats_rx.borrow();
            let (frames, bytes, width, height, codec, dropped_frames) = stats_counters.take_window();
            let fps = (frames as f64 / elapsed) as f32;
            let bitrate_kbps = ((bytes as f64 * 8.0) / elapsed / 1000.0).round() as u32;

            let msg = ServerWsMessage::LinkStats {
                path: stats.path,
                rtt_ms: stats.rtt_ms,
                fps,
                bitrate_kbps,
                bitrate_cap_kbps: stats.bitrate_kbps,
                width,
                height,
                codec,
                dropped_frames,
            };
            if let Ok(json) = serde_json::to_string(&msg) {
                if stats_ws_tx.send(Message::Text(json.into())).await.is_err() {
                    break;
                }
            }
        }
    });

    // Foreground loop: Read Browser -> Host WebSocket messages until either side terminates.
    let mut disconnect_reason = "browser closed websocket".to_string();
    let mut host_ctrl_handle = host_ctrl_task;
    let mut video_handle = video_task;

    loop {
        tokio::select! {
            _ = &mut host_ctrl_handle => {
                disconnect_reason = "host control closed".to_string();
                break;
            }
            _ = &mut video_handle => {
                disconnect_reason = "host datagram transport closed".to_string();
                break;
            }
            next = ws_stream.next() => {
                match next {
                    Some(Ok(Message::Text(text))) => {
                        match serde_json::from_str::<ClientWsMessage>(&text) {
                            Ok(ClientWsMessage::MouseMoveAbs { x, y }) => {
                                let _ = ctrl_out_tx.try_send(ControlMessage::Input {
                                    event: InputEvent::MouseMoveAbs { x, y },
                                });
                            }
                            Ok(ClientWsMessage::MouseMoveRel { dx, dy }) => {
                                let _ = ctrl_out_tx.try_send(ControlMessage::Input {
                                    event: InputEvent::MouseMoveRel { dx, dy },
                                });
                            }
                            Ok(ClientWsMessage::MouseButton { button, pressed }) => {
                                let _ = ctrl_out_tx.send(ControlMessage::Input {
                                    event: InputEvent::MouseButton { button, pressed },
                                }).await;
                            }
                            Ok(ClientWsMessage::MouseWheel { dx, dy }) => {
                                let _ = ctrl_out_tx.try_send(ControlMessage::Input {
                                    event: InputEvent::MouseWheel { dx, dy },
                                });
                            }
                            Ok(ClientWsMessage::Key { code, scancode, pressed, swap_cmd_ctrl }) => {
                                let resolved_scancode = scancode
                                    .map(|s| if swap_cmd_ctrl { swap_meta_and_ctrl(s) } else { s })
                                    .or_else(|| {
                                        code.as_deref()
                                            .and_then(|c| dom_code_to_evdev(c, swap_cmd_ctrl))
                                    });
                                if let Some(sc) = resolved_scancode {
                                    let _ = ctrl_out_tx.send(ControlMessage::Input {
                                        event: InputEvent::Key { scancode: sc, pressed },
                                    }).await;
                                } else {
                                    debug!(?code, "unmapped DOM key code ignored");
                                }
                            }
                            Ok(ClientWsMessage::Clipboard { text }) => {
                                let _ = ctrl_out_tx.send(ControlMessage::Clipboard { text }).await;
                            }
                            Ok(ClientWsMessage::RequestKeyframe) => {
                                let _ = ctrl_out_tx.send(ControlMessage::RequestKeyframe).await;
                            }
                            Ok(ClientWsMessage::Ping { ts_ms }) => {
                                enqueue_json(&ws_out_tx, &ServerWsMessage::Pong { ts_ms });
                            }
                            Ok(ClientWsMessage::Disconnect { reason }) => {
                                let r = reason.unwrap_or_else(|| "User disconnected".to_string());
                                let _ = ctrl_out_tx
                                    .send(ControlMessage::Bye { reason: r.clone() })
                                    .await;
                                enqueue_json(&ws_out_tx, &ServerWsMessage::Disconnected { reason: r.clone() });
                                disconnect_reason = r;
                                break;
                            }
                            Ok(ClientWsMessage::Connect { .. }) => {
                                enqueue_json(
                                    &ws_out_tx,
                                    &ServerWsMessage::Error {
                                        code: "already_connected".to_string(),
                                        message: "Session is already connected".to_string(),
                                        fatal: false,
                                    },
                                );
                            }
                            Err(e) => {
                                enqueue_json(
                                    &ws_out_tx,
                                    &ServerWsMessage::Error {
                                        code: "invalid_json".to_string(),
                                        message: format!("Malformed client message: {e}"),
                                        fatal: false,
                                    },
                                );
                            }
                        }
                    }
                    Some(Ok(Message::Ping(payload))) => {
                        let _ = ws_out_tx.try_send(Message::Pong(payload));
                    }
                    Some(Ok(Message::Close(_))) | None => {
                        let _ = ctrl_out_tx
                            .try_send(ControlMessage::Bye {
                                reason: "Web client disconnected".to_string(),
                            });
                        break;
                    }
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        debug!(error = %e, "browser websocket read error");
                        break;
                    }
                }
            }
        }
    }

    // Tear down all background tasks and iroh endpoint cleanly.
    telemetry_task.abort();
    host_ctrl_handle.abort();
    video_handle.abort();
    drop(ctrl_out_tx);
    let _ = tokio::time::timeout(Duration::from_millis(200), ctrl_writer_task).await;

    quic_conn.close(0u32.into(), disconnect_reason.as_bytes());
    if let Some(ep) = endpoint {
        ep.close().await;
    }

    drop(ws_out_tx);
    let _ = tokio::time::timeout(Duration::from_millis(300), ws_writer_task).await;
    info!(peer = %peer_name, reason = %disconnect_reason, "web bridge session closed");
}

fn parse_target(raw: &str) -> Result<(DeviceCode, Option<String>, Option<String>), String> {
    let trimmed = raw.trim();
    if trimmed.starts_with("vireo://connect/") {
        let link = VireoLink::parse(trimmed).map_err(|e| e.to_string())?;
        Ok((link.code, link.coord_url, link.relay_url))
    } else {
        let code = DeviceCode::parse(trimmed)?;
        Ok((code, None, None))
    }
}

fn resolve_relay_preference(relay_url: Option<String>, allow_public_relay: bool) -> RelayPreference {
    match relay_url.as_deref().map(str::trim) {
        Some(s) if s.eq_ignore_ascii_case("disabled") || s.eq_ignore_ascii_case("none") => {
            RelayPreference::Disabled
        }
        Some(url) if !url.is_empty() => {
            if allow_public_relay {
                RelayPreference::CustomWithPublicFallback(vec![url.to_string()])
            } else {
                RelayPreference::CustomOnly(vec![url.to_string()])
            }
        }
        _ => {
            if allow_public_relay {
                RelayPreference::PublicN0
            } else {
                RelayPreference::Disabled
            }
        }
    }
}

async fn send_json(
    sink: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    msg: &ServerWsMessage,
) -> Result<(), ()> {
    let text = serde_json::to_string(msg).map_err(|_| ())?;
    sink.send(Message::Text(text.into())).await.map_err(|_| ())
}

async fn send_fatal_error(
    sink: &mut futures_util::stream::SplitSink<WebSocket, Message>,
    code: &str,
    message: String,
) {
    let _ = send_json(
        sink,
        &ServerWsMessage::Error {
            code: code.to_string(),
            message,
            fatal: true,
        },
    )
    .await;
    let _ = sink.close().await;
}

fn enqueue_json(tx: &mpsc::Sender<Message>, msg: &ServerWsMessage) {
    if let Ok(text) = serde_json::to_string(msg) {
        let _ = tx.try_send(Message::Text(text.into()));
    }
}
