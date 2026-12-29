//! UniFFI binding layer for Vireo Apple clients (macOS Host/Controller + iOS Controller).
//!
//! Exposes a clean, Swift-idiomatic API over `vireo-core` and `vireo-proto`:
//! - 9-digit pairing code / `vireo://` link helpers
//! - `VireoClientSession`: connects via `iroh` P2P/Relay, reassembles QUIC Datagram video frames
//!   for `VTDecompressionSession`, forwards input/clipboard over the reliable QUIC control stream,
//!   and pushes live `LinkStats` updates to SwiftUI via `VireoSessionDelegate`.
//! - `VireoHostServer` + `VireoHostSession`: registers a macOS Host with `vireo-coord`, accepts
//!   incoming sessions with PIN auth, streams `VTCompressionSession` frames over QUIC Datagrams,
//!   and delivers remote input events to `CGEvent` via `VireoSessionDelegate`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bytes::Bytes;
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tracing::debug;
use vireo_core::{
    CoreError, HostHandle, LinkStats, RelayPreference, TransportConfig, VideoDatagramReassembler,
    VireoConnection, connect_by_code, generate_random_device_code, recv_control_message,
    send_control_message,
};
use vireo_proto::{
    ControlMessage, DeviceCode, InputEvent, LinkPath, VIDEO_DATAGRAM_HEADER_LEN, VideoCodec,
    VideoDatagramHeader, VideoFrameHeader, VireoLink, packetize_video_frame,
};

uniffi::setup_scaffolding!();

const DEFAULT_MAX_DATAGRAM_SIZE: usize = 1200;

fn shared_runtime() -> &'static Runtime {
    static RT: OnceLock<Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("vireo-ffi-rt")
            .build()
            .expect("failed to initialize vireo-ffi tokio runtime")
    })
}

// =============================================================================
// Error & Data Types
// =============================================================================

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    #[error("configuration error: {msg}")]
    Config { msg: String },
    #[error("signaling error: {msg}")]
    Signaling { msg: String },
    #[error("transport error: {msg}")]
    Transport { msg: String },
    #[error("authentication error: {msg}")]
    Auth { msg: String },
    #[error("protocol error: {msg}")]
    Protocol { msg: String },
    #[error("invalid input: {msg}")]
    InvalidInput { msg: String },
    #[error("session is closed")]
    Closed,
}

impl From<CoreError> for FfiError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::Config(msg) => Self::Config { msg },
            CoreError::Signaling(msg) => Self::Signaling { msg },
            CoreError::Transport(msg) => Self::Transport { msg },
            CoreError::Auth(msg) => Self::Auth { msg },
            CoreError::Protocol(msg) => Self::Protocol { msg },
        }
    }
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum FfiRelayPreference {
    PublicN0,
    CustomOnly { urls: Vec<String> },
    CustomWithPublicFallback { urls: Vec<String> },
    Disabled,
}

impl From<FfiRelayPreference> for RelayPreference {
    fn from(pref: FfiRelayPreference) -> Self {
        match pref {
            FfiRelayPreference::PublicN0 => Self::PublicN0,
            FfiRelayPreference::CustomOnly { urls } => Self::CustomOnly(urls),
            FfiRelayPreference::CustomWithPublicFallback { urls } => {
                Self::CustomWithPublicFallback(urls)
            }
            FfiRelayPreference::Disabled => Self::Disabled,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTransportConfig {
    pub coord_url: Option<String>,
    pub relay_preference: FfiRelayPreference,
    pub device_name: String,
}

impl From<FfiTransportConfig> for TransportConfig {
    fn from(cfg: FfiTransportConfig) -> Self {
        Self {
            coord_url: cfg.coord_url,
            relay_preference: cfg.relay_preference.into(),
            device_name: cfg.device_name,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiVideoCodec {
    H264,
    Hevc,
    Av1,
}

impl From<VideoCodec> for FfiVideoCodec {
    fn from(c: VideoCodec) -> Self {
        match c {
            VideoCodec::H264 => Self::H264,
            VideoCodec::Hevc => Self::Hevc,
            VideoCodec::Av1 => Self::Av1,
        }
    }
}

impl From<FfiVideoCodec> for VideoCodec {
    fn from(c: FfiVideoCodec) -> Self {
        match c {
            FfiVideoCodec::H264 => Self::H264,
            FfiVideoCodec::Hevc => Self::Hevc,
            FfiVideoCodec::Av1 => Self::Av1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FfiLinkPath {
    LanDirect,
    P2pDirect,
    Relay,
}

impl From<LinkPath> for FfiLinkPath {
    fn from(p: LinkPath) -> Self {
        match p {
            LinkPath::LanDirect => Self::LanDirect,
            LinkPath::P2pDirect => Self::P2pDirect,
            LinkPath::Relay => Self::Relay,
        }
    }
}

impl From<FfiLinkPath> for LinkPath {
    fn from(p: FfiLinkPath) -> Self {
        match p {
            FfiLinkPath::LanDirect => Self::LanDirect,
            FfiLinkPath::P2pDirect => Self::P2pDirect,
            FfiLinkPath::Relay => Self::Relay,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct FfiLinkStats {
    pub path: FfiLinkPath,
    pub rtt_ms: u32,
    pub bitrate_kbps: u32,
    pub fps: u16,
}

impl From<LinkStats> for FfiLinkStats {
    fn from(s: LinkStats) -> Self {
        Self {
            path: s.path.into(),
            rtt_ms: s.rtt_ms,
            bitrate_kbps: s.bitrate_kbps,
            fps: s.fps,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiVireoLink {
    pub code: String,
    pub code_grouped: String,
    pub coord_url: Option<String>,
    pub relay_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiVideoFrame {
    pub frame_id: u64,
    pub timestamp_us: u64,
    pub codec: FfiVideoCodec,
    pub width: u32,
    pub height: u32,
    pub is_keyframe: bool,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum FfiInputEvent {
    MouseMoveAbs { x: f32, y: f32 },
    MouseMoveRel { dx: i32, dy: i32 },
    MouseButton { button: u8, pressed: bool },
    MouseWheel { dx: i32, dy: i32 },
    Key { scancode: u32, pressed: bool },
}

impl From<FfiInputEvent> for InputEvent {
    fn from(e: FfiInputEvent) -> Self {
        match e {
            FfiInputEvent::MouseMoveAbs { x, y } => Self::MouseMoveAbs { x, y },
            FfiInputEvent::MouseMoveRel { dx, dy } => Self::MouseMoveRel { dx, dy },
            FfiInputEvent::MouseButton { button, pressed } => {
                Self::MouseButton { button, pressed }
            }
            FfiInputEvent::MouseWheel { dx, dy } => Self::MouseWheel { dx, dy },
            FfiInputEvent::Key { scancode, pressed } => Self::Key { scancode, pressed },
        }
    }
}

impl From<InputEvent> for FfiInputEvent {
    fn from(e: InputEvent) -> Self {
        match e {
            InputEvent::MouseMoveAbs { x, y } => Self::MouseMoveAbs { x, y },
            InputEvent::MouseMoveRel { dx, dy } => Self::MouseMoveRel { dx, dy },
            InputEvent::MouseButton { button, pressed } => Self::MouseButton { button, pressed },
            InputEvent::MouseWheel { dx, dy } => Self::MouseWheel { dx, dy },
            InputEvent::Key { scancode, pressed } => Self::Key { scancode, pressed },
        }
    }
}

#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum FfiControlEvent {
    Input {
        event: FfiInputEvent,
    },
    Clipboard {
        text: String,
    },
    RequestKeyframe,
    PathTelemetry {
        path: FfiLinkPath,
        rtt_ms: u32,
        bitrate_cap_kbps: Option<u32>,
    },
    Bye {
        reason: String,
    },
}

// =============================================================================
// Callback Interface for SwiftUI / VideoToolbox / CGEvent
// =============================================================================

#[uniffi::export(callback_interface)]
pub trait VireoSessionDelegate: Send + Sync {
    fn on_video_frame(&self, frame: FfiVideoFrame);
    fn on_control_event(&self, event: FfiControlEvent);
    fn on_link_stats(&self, stats: FfiLinkStats);
    fn on_disconnected(&self, reason: String);
}

// =============================================================================
// Top-level Utility Functions
// =============================================================================

#[uniffi::export]
pub fn parse_device_code(raw: String) -> Result<String, FfiError> {
    let code = DeviceCode::parse(&raw).map_err(|msg| FfiError::InvalidInput { msg })?;
    Ok(code.format_grouped())
}

#[uniffi::export]
pub fn parse_vireo_link(uri: String) -> Result<FfiVireoLink, FfiError> {
    let link = VireoLink::parse(&uri).map_err(|e| FfiError::InvalidInput { msg: e.to_string() })?;
    Ok(FfiVireoLink {
        code: link.code.as_digits().to_string(),
        code_grouped: link.code.format_grouped(),
        coord_url: link.coord_url,
        relay_url: link.relay_url,
    })
}

#[uniffi::export]
pub fn generate_device_code() -> String {
    generate_random_device_code().format_grouped()
}

// =============================================================================
// Internal Shared Active Session Pump
// =============================================================================

struct ActiveSessionInner {
    peer_name: String,
    remote_endpoint_id: String,
    negotiated_max_bitrate_kbps: u32,
    conn: iroh::endpoint::Connection,
    endpoint: Mutex<Option<iroh::Endpoint>>,
    link_stats_rx: watch::Receiver<LinkStats>,
    control_tx: mpsc::UnboundedSender<ControlMessage>,
    closed: Arc<AtomicBool>,
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl ActiveSessionInner {
    fn from_connection(
        vconn: VireoConnection,
        delegate: Arc<dyn VireoSessionDelegate>,
        enable_video_recv: bool,
    ) -> Self {
        let parts = vconn.into_parts();
        let remote_endpoint_id = parts.conn.remote_id().to_string();
        let (control_tx, mut control_rx) = mpsc::unbounded_channel::<ControlMessage>();
        let closed = Arc::new(AtomicBool::new(false));
        let rt = shared_runtime();

        let mut tasks = Vec::new();

        // 1. Outbound reliable control stream writer
        let mut send_stream = parts.control_send;
        tasks.push(rt.spawn(async move {
            while let Some(msg) = control_rx.recv().await {
                if let Err(e) = send_control_message(&mut send_stream, &msg).await {
                    debug!(error = %e, "control stream writer stopped");
                    break;
                }
            }
        }));

        // 2. Inbound reliable control stream reader
        let mut recv_stream = parts.control_recv;
        let del_ctrl = Arc::clone(&delegate);
        let closed_ctrl = Arc::clone(&closed);
        tasks.push(rt.spawn(async move {
            loop {
                match recv_control_message(&mut recv_stream).await {
                    Ok(ControlMessage::Input { event }) => {
                        del_ctrl.on_control_event(FfiControlEvent::Input {
                            event: event.into(),
                        });
                    }
                    Ok(ControlMessage::Clipboard { text }) => {
                        del_ctrl.on_control_event(FfiControlEvent::Clipboard { text });
                    }
                    Ok(ControlMessage::RequestKeyframe) => {
                        del_ctrl.on_control_event(FfiControlEvent::RequestKeyframe);
                    }
                    Ok(ControlMessage::PathTelemetry {
                        path,
                        rtt_ms,
                        bitrate_cap_kbps,
                    }) => {
                        del_ctrl.on_control_event(FfiControlEvent::PathTelemetry {
                            path: path.into(),
                            rtt_ms,
                            bitrate_cap_kbps,
                        });
                    }
                    Ok(ControlMessage::Bye { reason }) => {
                        del_ctrl.on_control_event(FfiControlEvent::Bye {
                            reason: reason.clone(),
                        });
                        if !closed_ctrl.swap(true, Ordering::SeqCst) {
                            del_ctrl.on_disconnected(reason);
                        }
                        break;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        if !closed_ctrl.swap(true, Ordering::SeqCst) {
                            del_ctrl.on_disconnected(e.to_string());
                        }
                        break;
                    }
                }
            }
        }));

        // 3. Live LinkStats watcher (LAN / P2P / Relay hot-switch + RTT)
        let mut stats_rx = parts.link_stats_rx.clone();
        let del_stats = Arc::clone(&delegate);
        tasks.push(rt.spawn(async move {
            del_stats.on_link_stats((*stats_rx.borrow()).into());
            while stats_rx.changed().await.is_ok() {
                del_stats.on_link_stats((*stats_rx.borrow()).into());
            }
        }));

        // 4. Optional inbound QUIC Datagram video receiver + frame reassembler
        if enable_video_recv {
            let conn_vid = parts.conn.clone();
            let del_vid = Arc::clone(&delegate);
            let closed_vid = Arc::clone(&closed);
            tasks.push(rt.spawn(async move {
                let mut reassembler = VideoDatagramReassembler::default();
                loop {
                    match conn_vid.read_datagram().await {
                        Ok(data) => {
                            if let Ok(hdr) = VideoDatagramHeader::from_bytes(&data) {
                                let payload = data.slice(VIDEO_DATAGRAM_HEADER_LEN..);
                                if let Some(frame) = reassembler.push(hdr, payload) {
                                    del_vid.on_video_frame(FfiVideoFrame {
                                        frame_id: frame.frame_id,
                                        timestamp_us: frame.timestamp_us,
                                        codec: frame.codec.into(),
                                        width: frame.width as u32,
                                        height: frame.height as u32,
                                        is_keyframe: frame.is_keyframe,
                                        data: frame.data,
                                    });
                                }
                            }
                        }
                        Err(e) => {
                            if !closed_vid.swap(true, Ordering::SeqCst) {
                                del_vid.on_disconnected(e.to_string());
                            }
                            break;
                        }
                    }
                }
            }));
        }

        Self {
            peer_name: parts.peer_name,
            remote_endpoint_id,
            negotiated_max_bitrate_kbps: parts.negotiated_max_bitrate_kbps,
            conn: parts.conn,
            endpoint: Mutex::new(parts.endpoint),
            link_stats_rx: parts.link_stats_rx,
            control_tx,
            closed,
            tasks: Mutex::new(tasks),
        }
    }

    fn send_control(&self, msg: ControlMessage) -> Result<(), FfiError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(FfiError::Closed);
        }
        self.control_tx.send(msg).map_err(|_| FfiError::Closed)
    }

    fn send_video_frame(&self, frame: FfiVideoFrame) -> Result<u32, FfiError> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(FfiError::Closed);
        }
        let header = VideoFrameHeader {
            frame_id: frame.frame_id,
            timestamp_us: frame.timestamp_us,
            codec: frame.codec.into(),
            width: frame.width,
            height: frame.height,
            is_keyframe: frame.is_keyframe,
        };
        let max_size = self
            .conn
            .max_datagram_size()
            .unwrap_or(DEFAULT_MAX_DATAGRAM_SIZE);
        let packets = packetize_video_frame(&header, &frame.data, max_size)
            .map_err(|e| FfiError::Protocol { msg: e.to_string() })?;
        let count = packets.len() as u32;
        for pkt in packets {
            self.conn
                .send_datagram(Bytes::from(pkt))
                .map_err(|e| FfiError::Transport {
                    msg: format!("send_datagram failed: {e}"),
                })?;
        }
        Ok(count)
    }

    fn current_link_stats(&self) -> FfiLinkStats {
        (*self.link_stats_rx.borrow()).into()
    }

    fn disconnect(&self, reason: String) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        let _ = self.control_tx.send(ControlMessage::Bye {
            reason: reason.clone(),
        });
        self.conn.close(0u32.into(), reason.as_bytes());
        if let Ok(mut tasks) = self.tasks.lock() {
            for handle in tasks.drain(..) {
                handle.abort();
            }
        }
        let ep_opt = self.endpoint.lock().ok().and_then(|mut g| g.take());
        if let Some(ep) = ep_opt {
            shared_runtime().spawn(async move {
                ep.close().await;
            });
        }
    }
}

impl Drop for ActiveSessionInner {
    fn drop(&mut self) {
        self.disconnect("dropped".to_string());
    }
}

// =============================================================================
// Client Session (macOS + iOS Controller)
// =============================================================================

#[derive(uniffi::Object)]
pub struct VireoClientSession {
    inner: ActiveSessionInner,
}

#[uniffi::export]
impl VireoClientSession {
    /// Connects to a Vireo Host by 9-digit device code or `vireo://` link.
    #[uniffi::constructor]
    pub fn connect(
        config: FfiTransportConfig,
        code_or_uri: String,
        pin: Option<String>,
        delegate: Box<dyn VireoSessionDelegate>,
    ) -> Result<Arc<Self>, FfiError> {
        let mut tcfg: TransportConfig = config.into();
        let code = if code_or_uri.trim().starts_with("vireo://") {
            let link = VireoLink::parse(&code_or_uri).map_err(|e| FfiError::InvalidInput {
                msg: e.to_string(),
            })?;
            if let Some(c) = link.coord_url {
                tcfg.coord_url = Some(c);
            }
            if let Some(r) = link.relay_url {
                tcfg.relay_preference = RelayPreference::CustomWithPublicFallback(vec![r]);
            }
            link.code
        } else {
            DeviceCode::parse(&code_or_uri).map_err(|msg| FfiError::InvalidInput { msg })?
        };

        let vconn = shared_runtime()
            .block_on(connect_by_code(&code, pin.as_deref(), tcfg))
            .map_err(FfiError::from)?;

        let delegate: Arc<dyn VireoSessionDelegate> = Arc::from(delegate);
        let inner = ActiveSessionInner::from_connection(vconn, delegate, true);
        Ok(Arc::new(Self { inner }))
    }

    pub fn peer_name(&self) -> String {
        self.inner.peer_name.clone()
    }

    pub fn remote_endpoint_id(&self) -> String {
        self.inner.remote_endpoint_id.clone()
    }

    pub fn negotiated_max_bitrate_kbps(&self) -> u32 {
        self.inner.negotiated_max_bitrate_kbps
    }

    pub fn current_link_stats(&self) -> FfiLinkStats {
        self.inner.current_link_stats()
    }

    pub fn send_input(&self, event: FfiInputEvent) -> Result<(), FfiError> {
        self.inner.send_control(ControlMessage::Input {
            event: event.into(),
        })
    }

    pub fn send_clipboard(&self, text: String) -> Result<(), FfiError> {
        self.inner.send_control(ControlMessage::Clipboard { text })
    }

    pub fn request_keyframe(&self) -> Result<(), FfiError> {
        self.inner.send_control(ControlMessage::RequestKeyframe)
    }

    pub fn disconnect(&self, reason: String) {
        self.inner.disconnect(reason);
    }
}

// =============================================================================
// Host Server & Active Host Session (macOS Host)
// =============================================================================

#[derive(uniffi::Object)]
pub struct VireoHostServer {
    handle: Mutex<Option<HostHandle>>,
    code_digits: String,
    code_grouped: String,
    endpoint_id: String,
}

#[uniffi::export]
impl VireoHostServer {
    /// Starts a Vireo Host, binds its `iroh` endpoint, and registers its 9-digit code with `vireo-coord`.
    #[uniffi::constructor]
    pub fn start(
        config: FfiTransportConfig,
        preferred_code: Option<String>,
    ) -> Result<Arc<Self>, FfiError> {
        let parsed_code = match preferred_code {
            Some(raw) if !raw.trim().is_empty() => {
                Some(DeviceCode::parse(&raw).map_err(|msg| FfiError::InvalidInput { msg })?)
            }
            _ => None,
        };
        let tcfg: TransportConfig = config.into();
        let handle = shared_runtime()
            .block_on(HostHandle::start(tcfg, parsed_code))
            .map_err(FfiError::from)?;

        let code_digits = handle.device_code().as_digits().to_string();
        let code_grouped = handle.device_code().format_grouped();
        let endpoint_id = handle.endpoint_id().to_string();

        Ok(Arc::new(Self {
            handle: Mutex::new(Some(handle)),
            code_digits,
            code_grouped,
            endpoint_id,
        }))
    }

    pub fn device_code(&self) -> String {
        self.code_digits.clone()
    }

    pub fn device_code_grouped(&self) -> String {
        self.code_grouped.clone()
    }

    pub fn endpoint_id(&self) -> String {
        self.endpoint_id.clone()
    }

    /// Blocks until the next controller connects and passes PIN authentication.
    pub fn accept_session(
        &self,
        expected_pin: Option<String>,
        delegate: Box<dyn VireoSessionDelegate>,
    ) -> Result<Arc<VireoHostSession>, FfiError> {
        let guard = self.handle.lock().map_err(|_| FfiError::Closed)?;
        let handle = guard.as_ref().ok_or(FfiError::Closed)?;
        let vconn = shared_runtime()
            .block_on(handle.accept_session(expected_pin.as_deref()))
            .map_err(FfiError::from)?;
        drop(guard);

        let delegate: Arc<dyn VireoSessionDelegate> = Arc::from(delegate);
        let inner = ActiveSessionInner::from_connection(vconn, delegate, false);
        Ok(Arc::new(VireoHostSession { inner }))
    }

    pub fn shutdown(&self) {
        let handle_opt = self.handle.lock().ok().and_then(|mut g| g.take());
        if let Some(handle) = handle_opt {
            shared_runtime().block_on(handle.shutdown());
        }
    }
}

#[derive(uniffi::Object)]
pub struct VireoHostSession {
    inner: ActiveSessionInner,
}

#[uniffi::export]
impl VireoHostSession {
    pub fn peer_name(&self) -> String {
        self.inner.peer_name.clone()
    }

    pub fn remote_endpoint_id(&self) -> String {
        self.inner.remote_endpoint_id.clone()
    }

    pub fn negotiated_max_bitrate_kbps(&self) -> u32 {
        self.inner.negotiated_max_bitrate_kbps
    }

    pub fn current_link_stats(&self) -> FfiLinkStats {
        self.inner.current_link_stats()
    }

    /// Packetizes and transmits an encoded H.264/HEVC/AV1 frame over QUIC Datagrams.
    /// Returns the number of datagrams sent.
    pub fn send_video_frame(&self, frame: FfiVideoFrame) -> Result<u32, FfiError> {
        self.inner.send_video_frame(frame)
    }

    pub fn send_clipboard(&self, text: String) -> Result<(), FfiError> {
        self.inner.send_control(ControlMessage::Clipboard { text })
    }

    pub fn disconnect(&self, reason: String) {
        self.inner.disconnect(reason);
    }
}
