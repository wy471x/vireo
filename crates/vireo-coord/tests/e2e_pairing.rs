//! End-to-end integration test for M1.2:
//! 1. Starts an in-process `vireo-coord` HTTP signaling server.
//! 2. Starts a Vireo Host (`HostHandle`) with a real `iroh::Endpoint` and registers its 9-digit code.
//! 3. Connects a Vireo Client via `connect_by_code` (9-digit code resolution -> `iroh` P2P dial ->
//!    channel-bound Ed25519 + PIN handshake).
//! 4. Verifies reliable QUIC control messages (`InputEvent`), unreliable QUIC Datagram video frames,
//!    `LinkPath` detection (`LanDirect`), wrong-PIN rejection, and code unregister on shutdown.

use tokio::net::TcpListener;
use vireo_coord::{CoordState, build_router};
use vireo_core::{CoordClient, HostHandle, TransportConfig, connect_by_code};
use vireo_proto::{ControlMessage, DeviceCode, InputEvent, LinkPath, VideoCodec, VideoFrameHeader};

async fn spawn_test_coord() -> String {
    let state = CoordState::new();
    let app = build_router(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn nine_digit_code_pairing_control_and_video_datagrams() {
    let coord_url = spawn_test_coord().await;

    let mut host_cfg = TransportConfig::lan_only("linux-host-4060ti");
    host_cfg.coord_url = Some(coord_url.clone());

    let preferred_code = DeviceCode::parse("482-910-374").unwrap();
    let host = HostHandle::start(host_cfg, Some(preferred_code.clone()))
        .await
        .expect("host start");
    assert_eq!(host.device_code().format_grouped(), "482-910-374");

    // Verify wrong PIN is rejected cleanly.
    let mut bad_client_cfg = TransportConfig::lan_only("bad-client");
    bad_client_cfg.coord_url = Some(coord_url.clone());
    let (host_res, bad_client_res) = tokio::join!(
        host.accept_session(Some("8421")),
        connect_by_code(&preferred_code, Some("0000"), bad_client_cfg)
    );
    assert!(host_res.is_err(), "host must reject invalid PIN");
    assert!(bad_client_res.is_err(), "client must fail on invalid PIN");

    // Now connect with the valid 9-digit code + PIN.
    let mut client_cfg = TransportConfig::lan_only("linux-client");
    client_cfg.coord_url = Some(coord_url.clone());
    let (host_conn, client_conn) = tokio::join!(
        host.accept_session(Some("8421")),
        connect_by_code(&preferred_code, Some("8421"), client_cfg)
    );
    let mut host_conn = host_conn.expect("host accept valid session");
    let mut client_conn = client_conn.expect("client connect valid session");

    assert_eq!(host_conn.peer_name, "linux-client");
    assert_eq!(client_conn.peer_name, "linux-host-4060ti");
    assert!(
        matches!(
            client_conn.link_stats().path,
            LinkPath::LanDirect | LinkPath::P2pDirect
        ),
        "expected direct path, got {:?}",
        client_conn.link_stats().path
    );
    assert_eq!(client_conn.negotiated_max_bitrate_kbps, 80_000);

    // Reliable QUIC control stream: Client -> Host InputEvent.
    let input = InputEvent::MouseMoveRel { dx: 12, dy: -4 };
    client_conn
        .send_control(&ControlMessage::Input {
            event: input.clone(),
        })
        .await
        .unwrap();
    let received = host_conn.recv_control().await.unwrap();
    assert_eq!(received, ControlMessage::Input { event: input });

    // Unreliable QUIC Datagram: Host -> Client encoded video frame.
    let frame_hdr = VideoFrameHeader {
        frame_id: 7,
        timestamp_us: 16_667,
        codec: VideoCodec::H264,
        width: 1920,
        height: 1080,
        is_keyframe: true,
    };
    let payload = vec![0x5Au8; 2000];
    let sent_frags = host_conn.send_video_frame(&frame_hdr, &payload).unwrap();
    assert!(sent_frags >= 2);

    let mut received_bytes = 0usize;
    for _ in 0..sent_frags {
        let (dg_hdr, dg_payload) = client_conn.recv_video_datagram().await.unwrap();
        assert_eq!(dg_hdr.frame_id, 7);
        assert_eq!(dg_hdr.frag_count as usize, sent_frags);
        assert!(dg_hdr.is_keyframe);
        received_bytes += dg_payload.len();
    }
    assert_eq!(received_bytes, payload.len());

    client_conn.close("test done").await;
    host_conn.close("test done").await;

    // Graceful host shutdown must unregister the 9-digit code.
    host.shutdown().await;
    let coord = CoordClient::new(&coord_url).unwrap();
    assert!(
        coord.resolve(&preferred_code).await.is_err(),
        "code should be removed after host shutdown"
    );
}
