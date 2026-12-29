//! End-to-end Vireo Host and Client session lifecycle:
//! 9-digit code registration/resolution, `iroh` P2P/Relay connection, channel-bound PIN auth,
//! reliable QUIC control stream, and unreliable QUIC Datagram video transport.

use std::time::Duration;

use bytes::Bytes;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr, EndpointId};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing::{debug, info, warn};
use vireo_proto::{
    ControlMessage, DEFAULT_TTL_SECS, DeviceCode, MAX_CONTROL_FRAME_BYTES,
    VIDEO_DATAGRAM_HEADER_LEN, VIREO_ALPN, VIREO_PROTOCOL_VERSION, VideoDatagramHeader,
    VideoFrameHeader, packetize_video_frame,
};

use crate::auth::{
    compute_pin_proof, generate_nonce_hex, generate_random_device_code, verify_pin_proof,
};
use crate::coord::{CoordClient, payload_to_endpoint_addr};
use crate::iroh_transport::{
    RelayPreference, TransportConfig, build_endpoint, spawn_path_watcher,
};
use crate::{CoreError, LinkStats};

const DEFAULT_MAX_DATAGRAM_SIZE: usize = 1200;

/// Writes a length-prefixed JSON `ControlMessage` onto a reliable QUIC `SendStream`.
pub async fn send_control_message(
    send: &mut SendStream,
    msg: &ControlMessage,
) -> Result<(), CoreError> {
    let body = serde_json::to_vec(msg)
        .map_err(|e| CoreError::Protocol(format!("failed to serialize control message: {e}")))?;
    if body.len() > MAX_CONTROL_FRAME_BYTES {
        return Err(CoreError::Protocol(format!(
            "control frame too large: {} bytes",
            body.len()
        )));
    }
    let len = (body.len() as u32).to_be_bytes();
    send.write_all(&len)
        .await
        .map_err(|e| CoreError::Transport(format!("control stream write len failed: {e}")))?;
    send.write_all(&body)
        .await
        .map_err(|e| CoreError::Transport(format!("control stream write body failed: {e}")))?;
    Ok(())
}

/// Reads a length-prefixed JSON `ControlMessage` from a reliable QUIC `RecvStream`.
pub async fn recv_control_message(recv: &mut RecvStream) -> Result<ControlMessage, CoreError> {
    let mut len_buf = [0u8; 4];
    recv.read_exact(&mut len_buf)
        .await
        .map_err(|e| CoreError::Transport(format!("control stream read len failed: {e}")))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_CONTROL_FRAME_BYTES {
        return Err(CoreError::Protocol(format!(
            "incoming control frame exceeds limit ({len} > {MAX_CONTROL_FRAME_BYTES})"
        )));
    }
    let mut body = vec![0u8; len];
    recv.read_exact(&mut body)
        .await
        .map_err(|e| CoreError::Transport(format!("control stream read body failed: {e}")))?;
    serde_json::from_slice(&body)
        .map_err(|e| CoreError::Protocol(format!("invalid control message JSON: {e}")))
}

/// An authenticated Vireo QUIC session over `iroh` with dual channels:
/// - reliable bi-directional QUIC stream for input, clipboard, and control messages
/// - unreliable QUIC datagrams for low-latency video frames
/// - live `LinkStats` watcher tracking LAN / P2P / Relay hot-switches
pub struct VireoConnection {
    endpoint: Option<Endpoint>,
    conn: Connection,
    control_send: SendStream,
    control_recv: RecvStream,
    link_stats_rx: watch::Receiver<LinkStats>,
    pub peer_name: String,
    pub negotiated_max_bitrate_kbps: u32,
}

impl VireoConnection {
    pub fn remote_id(&self) -> EndpointId {
        self.conn.remote_id()
    }

    pub fn link_stats(&self) -> LinkStats {
        *self.link_stats_rx.borrow()
    }

    pub fn subscribe_link_stats(&self) -> watch::Receiver<LinkStats> {
        self.link_stats_rx.clone()
    }

    pub fn raw_connection(&self) -> &Connection {
        &self.conn
    }

    pub async fn send_control(&mut self, msg: &ControlMessage) -> Result<(), CoreError> {
        send_control_message(&mut self.control_send, msg).await
    }

    pub async fn recv_control(&mut self) -> Result<ControlMessage, CoreError> {
        recv_control_message(&mut self.control_recv).await
    }

    /// Packetizes and sends an encoded video frame over unreliable QUIC datagrams.
    /// Returns the number of datagrams transmitted.
    pub fn send_video_frame(
        &self,
        header: &VideoFrameHeader,
        payload: &[u8],
    ) -> Result<usize, CoreError> {
        let max_size = self
            .conn
            .max_datagram_size()
            .unwrap_or(DEFAULT_MAX_DATAGRAM_SIZE);
        let packets = packetize_video_frame(header, payload, max_size)
            .map_err(|e| CoreError::Protocol(e.to_string()))?;
        let count = packets.len();
        for pkt in packets {
            self.conn
                .send_datagram(Bytes::from(pkt))
                .map_err(|e| CoreError::Transport(format!("send_datagram failed: {e}")))?;
        }
        Ok(count)
    }

    /// Receives the next video datagram fragment and decodes its compact header.
    pub async fn recv_video_datagram(&self) -> Result<(VideoDatagramHeader, Bytes), CoreError> {
        let data = self
            .conn
            .read_datagram()
            .await
            .map_err(|e| CoreError::Transport(format!("read_datagram failed: {e}")))?;
        let header = VideoDatagramHeader::from_bytes(&data)
            .map_err(|e| CoreError::Protocol(e.to_string()))?;
        let payload = data.slice(VIDEO_DATAGRAM_HEADER_LEN..);
        Ok((header, payload))
    }

    /// Gracefully closes the session (and client-owned endpoint if present).
    pub async fn close(self, reason: &str) {
        self.conn.close(0u32.into(), reason.as_bytes());
        if let Some(ep) = self.endpoint {
            ep.close().await;
        }
    }

    /// Splits the connection into its owned components for concurrent full-duplex I/O
    /// (e.g. UniFFI background reader/writer tasks).
    pub fn into_parts(self) -> VireoConnectionParts {
        VireoConnectionParts {
            endpoint: self.endpoint,
            conn: self.conn,
            control_send: self.control_send,
            control_recv: self.control_recv,
            link_stats_rx: self.link_stats_rx,
            peer_name: self.peer_name,
            negotiated_max_bitrate_kbps: self.negotiated_max_bitrate_kbps,
        }
    }
}

/// Owned split parts of a `VireoConnection` for concurrent control send/recv + datagram pumps.
pub struct VireoConnectionParts {
    pub endpoint: Option<Endpoint>,
    pub conn: Connection,
    pub control_send: SendStream,
    pub control_recv: RecvStream,
    pub link_stats_rx: watch::Receiver<LinkStats>,
    pub peer_name: String,
    pub negotiated_max_bitrate_kbps: u32,
}

/// Running Vireo Host handle: owns the `iroh::Endpoint`, its 9-digit pairing code,
/// and the background coordinator heartbeat task.
pub struct HostHandle {
    endpoint: Endpoint,
    code: DeviceCode,
    cfg: TransportConfig,
    coord: Option<CoordClient>,
    heartbeat_task: Option<JoinHandle<()>>,
}

impl HostHandle {
    /// Starts a Vireo Host, binds its `iroh::Endpoint`, and (when `cfg.coord_url` is set)
    /// registers its 9-digit device code and spawns the periodic heartbeat loop.
    pub async fn start(
        cfg: TransportConfig,
        preferred_code: Option<DeviceCode>,
    ) -> Result<Self, CoreError> {
        let endpoint = build_endpoint(&cfg, vec![VIREO_ALPN.to_vec()]).await?;

        if !matches!(cfg.relay_preference, RelayPreference::Disabled) {
            let _ = tokio::time::timeout(Duration::from_secs(5), endpoint.online()).await;
        }

        let code = preferred_code.unwrap_or_else(generate_random_device_code);
        let mut coord_client = None;
        let mut heartbeat_task = None;

        if let Some(ref coord_url) = cfg.coord_url {
            let client = CoordClient::new(coord_url)?;
            let addr = endpoint.addr();
            let reg = client
                .register(
                    &code,
                    cfg.device_name.clone(),
                    &addr,
                    endpoint.secret_key(),
                    Some(DEFAULT_TTL_SECS),
                )
                .await?;
            info!(
                code = %code.format_grouped(),
                endpoint_id = %endpoint.id(),
                ttl_secs = reg.ttl_secs,
                "registered host with coordinator"
            );

            let hb_client = client.clone();
            let hb_code = code.clone();
            let hb_ep = endpoint.clone();
            let interval_secs = (reg.ttl_secs / 2).max(15);
            heartbeat_task = Some(tokio::spawn(async move {
                let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
                ticker.tick().await;
                loop {
                    ticker.tick().await;
                    let current_addr = hb_ep.addr();
                    match hb_client
                        .heartbeat(
                            &hb_code,
                            &current_addr,
                            hb_ep.secret_key(),
                            Some(DEFAULT_TTL_SECS),
                        )
                        .await
                    {
                        Ok(r) => debug!(
                            code = %hb_code.format_grouped(),
                            expires_at_ms = r.expires_at_ms,
                            "coordinator heartbeat ok"
                        ),
                        Err(e) => warn!(
                            code = %hb_code.format_grouped(),
                            error = %e,
                            "coordinator heartbeat failed"
                        ),
                    }
                }
            }));

            coord_client = Some(client);
        }

        Ok(Self {
            endpoint,
            code,
            cfg,
            coord: coord_client,
            heartbeat_task,
        })
    }

    pub fn device_code(&self) -> &DeviceCode {
        &self.code
    }

    pub fn endpoint_id(&self) -> EndpointId {
        self.endpoint.id()
    }

    pub fn endpoint_addr(&self) -> EndpointAddr {
        self.endpoint.addr()
    }

    /// Accepts the next incoming client connection and runs the Vireo v1 challenge-response handshake.
    pub async fn accept_session(
        &self,
        expected_pin: Option<&str>,
    ) -> Result<VireoConnection, CoreError> {
        let incoming = self
            .endpoint
            .accept()
            .await
            .ok_or_else(|| CoreError::Transport("host endpoint closed".to_string()))?;
        let conn = incoming
            .await
            .map_err(|e| CoreError::Transport(format!("incoming iroh handshake failed: {e}")))?;

        let (mut control_send, mut control_recv) = conn
            .accept_bi()
            .await
            .map_err(|e| CoreError::Transport(format!("failed to accept control stream: {e}")))?;

        let hello = recv_control_message(&mut control_recv).await?;
        let (client_name, client_nonce_hex) = match hello {
            ControlMessage::Hello {
                client_name,
                protocol_version,
                client_nonce_hex,
            } => {
                if protocol_version != VIREO_PROTOCOL_VERSION {
                    let _ = send_control_message(
                        &mut control_send,
                        &ControlMessage::AuthResult {
                            accepted: false,
                            reason: Some(format!(
                                "unsupported protocol version {protocol_version}"
                            )),
                            negotiated_max_bitrate_kbps: 0,
                        },
                    )
                    .await;
                    return Err(CoreError::Protocol(format!(
                        "unsupported client protocol version {protocol_version}"
                    )));
                }
                (client_name, client_nonce_hex)
            }
            other => {
                return Err(CoreError::Protocol(format!(
                    "expected Hello, got {other:?}"
                )));
            }
        };

        let host_nonce_hex = generate_nonce_hex();
        let pin_required = expected_pin.is_some_and(|p| !p.is_empty());
        send_control_message(
            &mut control_send,
            &ControlMessage::Challenge {
                host_name: self.cfg.device_name.clone(),
                host_nonce_hex: host_nonce_hex.clone(),
                pin_required,
            },
        )
        .await?;

        let auth_resp = recv_control_message(&mut control_recv).await?;
        let pin_proof_hex = match auth_resp {
            ControlMessage::AuthResponse { pin_proof_hex } => pin_proof_hex,
            other => {
                return Err(CoreError::Protocol(format!(
                    "expected AuthResponse, got {other:?}"
                )));
            }
        };

        let host_id_hex = hex::encode(self.endpoint.id().as_bytes());
        let client_id_hex = hex::encode(conn.remote_id().as_bytes());
        let accepted = match expected_pin {
            Some(pin) if !pin.is_empty() => verify_pin_proof(
                pin,
                &host_id_hex,
                &client_id_hex,
                &host_nonce_hex,
                &client_nonce_hex,
                &pin_proof_hex,
            ),
            _ => true,
        };

        let link_stats_rx = spawn_path_watcher(conn.clone(), self.cfg.clone());
        let initial_stats = *link_stats_rx.borrow();

        if !accepted {
            let _ = send_control_message(
                &mut control_send,
                &ControlMessage::AuthResult {
                    accepted: false,
                    reason: Some("invalid access PIN".to_string()),
                    negotiated_max_bitrate_kbps: 0,
                },
            )
            .await;
            return Err(CoreError::Auth("client provided invalid PIN".to_string()));
        }

        send_control_message(
            &mut control_send,
            &ControlMessage::AuthResult {
                accepted: true,
                reason: None,
                negotiated_max_bitrate_kbps: initial_stats.bitrate_kbps,
            },
        )
        .await?;

        info!(
            client = %client_name,
            remote_id = %conn.remote_id(),
            path = ?initial_stats.path,
            "host accepted Vireo session"
        );

        Ok(VireoConnection {
            endpoint: None,
            conn,
            control_send,
            control_recv,
            link_stats_rx,
            peer_name: client_name,
            negotiated_max_bitrate_kbps: initial_stats.bitrate_kbps,
        })
    }

    /// Stops heartbeat, unregisters the 9-digit code from the coordinator, and closes the endpoint.
    pub async fn shutdown(self) {
        if let Some(task) = self.heartbeat_task {
            task.abort();
        }
        if let Some(coord) = self.coord {
            if let Err(e) = coord.unregister(&self.code, self.endpoint.secret_key()).await {
                warn!(error = %e, "failed to unregister device code on shutdown");
            }
        }
        self.endpoint.close().await;
    }
}

/// Resolves a 9-digit device code via the configured coordinator and establishes
/// an authenticated Vireo session over `iroh`.
pub async fn connect_by_code(
    code: &DeviceCode,
    pin: Option<&str>,
    cfg: TransportConfig,
) -> Result<VireoConnection, CoreError> {
    let coord_url = cfg
        .coord_url
        .as_deref()
        .ok_or_else(|| CoreError::Config("coord_url is required for 9-digit code connect".into()))?;
    let coord = CoordClient::new(coord_url)?;
    let resolved = coord.resolve(code).await?;
    let addr = payload_to_endpoint_addr(&resolved.endpoint_addr)?;
    connect_by_addr(addr, pin, cfg).await
}

/// Connects directly to a known `iroh::EndpointAddr` and completes the Vireo v1 handshake.
pub async fn connect_by_addr(
    addr: EndpointAddr,
    pin: Option<&str>,
    cfg: TransportConfig,
) -> Result<VireoConnection, CoreError> {
    let endpoint = build_endpoint(&cfg, vec![]).await?;
    let conn = endpoint
        .connect(addr, VIREO_ALPN)
        .await
        .map_err(|e| CoreError::Transport(format!("iroh connect failed: {e}")))?;

    let (mut control_send, mut control_recv) = conn
        .open_bi()
        .await
        .map_err(|e| CoreError::Transport(format!("failed to open control stream: {e}")))?;

    let client_nonce_hex = generate_nonce_hex();
    send_control_message(
        &mut control_send,
        &ControlMessage::Hello {
            client_name: cfg.device_name.clone(),
            protocol_version: VIREO_PROTOCOL_VERSION,
            client_nonce_hex: client_nonce_hex.clone(),
        },
    )
    .await?;

    let challenge = recv_control_message(&mut control_recv).await?;
    let (host_name, host_nonce_hex, pin_required) = match challenge {
        ControlMessage::Challenge {
            host_name,
            host_nonce_hex,
            pin_required,
        } => (host_name, host_nonce_hex, pin_required),
        other => {
            endpoint.close().await;
            return Err(CoreError::Protocol(format!(
                "expected Challenge, got {other:?}"
            )));
        }
    };

    let pin_proof_hex = if pin_required {
        let pin_str = pin.ok_or_else(|| {
            CoreError::Auth("host requires an access PIN, none provided".to_string())
        })?;
        let host_id_hex = hex::encode(conn.remote_id().as_bytes());
        let client_id_hex = hex::encode(endpoint.id().as_bytes());
        compute_pin_proof(
            pin_str,
            &host_id_hex,
            &client_id_hex,
            &host_nonce_hex,
            &client_nonce_hex,
        )
    } else {
        String::new()
    };

    send_control_message(&mut control_send, &ControlMessage::AuthResponse { pin_proof_hex })
        .await?;

    let auth_result = recv_control_message(&mut control_recv).await?;
    let negotiated_max_bitrate_kbps = match auth_result {
        ControlMessage::AuthResult {
            accepted: true,
            negotiated_max_bitrate_kbps,
            ..
        } => negotiated_max_bitrate_kbps,
        ControlMessage::AuthResult {
            accepted: false,
            reason,
            ..
        } => {
            endpoint.close().await;
            return Err(CoreError::Auth(
                reason.unwrap_or_else(|| "authentication rejected by host".to_string()),
            ));
        }
        other => {
            endpoint.close().await;
            return Err(CoreError::Protocol(format!(
                "expected AuthResult, got {other:?}"
            )));
        }
    };

    let link_stats_rx = spawn_path_watcher(conn.clone(), cfg);
    let initial_stats = *link_stats_rx.borrow();
    info!(
        host = %host_name,
        remote_id = %conn.remote_id(),
        path = ?initial_stats.path,
        "client connected to Vireo host"
    );

    Ok(VireoConnection {
        endpoint: Some(endpoint),
        conn,
        control_send,
        control_recv,
        link_stats_rx,
        peer_name: host_name,
        negotiated_max_bitrate_kbps,
    })
}
