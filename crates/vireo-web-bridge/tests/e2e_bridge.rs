//! End-to-end integration test for `vireo-web-bridge`:
//! local `vireo-coord` + loopback `iroh` Vireo host + real WebSocket client
//! verifying 9-digit pairing + PIN auth, binary video frame delivery (VWVF),
//! browser -> host input roundtrip (DOM code -> evdev + mouse + clipboard),
//! and periodic `LinkStats` telemetry delivery.

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message as TungMessage;
use vireo_coord::{CoordState, build_router as build_coord_router};
use vireo_core::{HostHandle, RelayPreference, TransportConfig, now_micros};
use vireo_proto::{ControlMessage, DeviceCode, InputEvent, LinkPath, VideoCodec, VideoFrameHeader};
use vireo_web_bridge::{
    ClientWsMessage, GatewayConfig, ServerWsMessage, build_router as build_gateway_router,
    decode_ws_video_frame,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn e2e_ws_bridge_pairing_video_input_and_telemetry() {
    // 1. Start local vireo-coord on ephemeral port.
    let coord_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let coord_addr = coord_listener.local_addr().unwrap();
    let coord_url = format!("http://{coord_addr}");
    let coord_app = build_coord_router(CoordState::new());
    let coord_task = tokio::spawn(async move {
        let _ = axum::serve(coord_listener, coord_app).await;
    });

    // 2. Start loopback Vireo iroh Host registered under 9-digit code + PIN.
    let host_code = DeviceCode::parse("482-910-374").unwrap();
    let host_pin = "847291";
    let mut host_cfg = TransportConfig::lan_only("test-linux-host");
    host_cfg.coord_url = Some(coord_url.clone());
    host_cfg.relay_preference = RelayPreference::Disabled;

    let host = HostHandle::start(host_cfg, Some(host_code.clone()))
        .await
        .expect("start loopback host");

    // Fake Annex-B H.264 IDR payload (large enough to fragment across multiple QUIC datagrams).
    let mut expected_annexb = vec![0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xC0, 0x1F];
    expected_annexb.extend_from_slice(&[0x00, 0x00, 0x00, 0x01, 0x68, 0xCE, 0x3C, 0x80]);
    expected_annexb.extend_from_slice(&[0x00, 0x00, 0x00, 0x01, 0x65]);
    expected_annexb.extend((0..3200).map(|i| (i % 251) as u8));
    let host_payload = expected_annexb.clone();

    let (host_events_tx, host_events_rx) = oneshot::channel::<Vec<ControlMessage>>();
    let host_task = tokio::spawn(async move {
        let mut conn = host
            .accept_session(Some(host_pin))
            .await
            .expect("host accept session");

        // Send a multi-datagram keyframe + a follow-up delta frame over QUIC datagrams.
        let kf_hdr = VideoFrameHeader {
            frame_id: 1,
            timestamp_us: now_micros(),
            codec: VideoCodec::H264,
            width: 1920,
            height: 1080,
            is_keyframe: true,
        };
        conn.send_video_frame(&kf_hdr, &host_payload)
            .expect("send keyframe");

        // Collect control messages sent by the browser via the WebSocket bridge.
        let mut received = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while tokio::time::Instant::now() < deadline {
            let next = tokio::time::timeout(Duration::from_secs(2), conn.recv_control()).await;
            match next {
                Ok(Ok(msg)) => {
                    let is_bye = matches!(msg, ControlMessage::Bye { .. });
                    if matches!(msg, ControlMessage::RequestKeyframe) {
                        // Respond to RequestKeyframe with frame_id = 2.
                        let kf2 = VideoFrameHeader {
                            frame_id: 2,
                            timestamp_us: now_micros(),
                            codec: VideoCodec::H264,
                            width: 1920,
                            height: 1080,
                            is_keyframe: true,
                        };
                        let _ = conn.send_video_frame(&kf2, &host_payload);
                    }
                    received.push(msg);
                    if is_bye {
                        break;
                    }
                }
                _ => break,
            }
        }
        let _ = host_events_tx.send(received);
        conn.close("test finished").await;
        host.shutdown().await;
    });

    // 3. Start vireo-web-gateway on ephemeral port.
    let gw_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let gw_addr = gw_listener.local_addr().unwrap();
    let gw_app = build_gateway_router(GatewayConfig {
        web_dir: None,
        default_coord_url: coord_url.clone(),
        default_relay_url: Some("disabled".to_string()),
        allow_public_relay: false,
    });
    let gw_task = tokio::spawn(async move {
        let _ = axum::serve(gw_listener, gw_app).await;
    });

    // 4. Connect real WebSocket client to /ws/session.
    let ws_url = format!("ws://{gw_addr}/ws/session");
    let (mut ws, _) = connect_async(&ws_url).await.expect("connect websocket");

    // Send Connect message with formatted 9-digit code + PIN.
    let connect_msg = ClientWsMessage::Connect {
        code: "482-910-374".to_string(),
        pin: Some(host_pin.to_string()),
        coord_url: None,
        relay_url: None,
        allow_public_relay: Some(false),
        max_bitrate_kbps: Some(15_000),
        client_name: Some("e2e-browser".to_string()),
    };
    ws.send(TungMessage::Text(
        serde_json::to_string(&connect_msg).unwrap().into(),
    ))
    .await
    .unwrap();

    // Expect Progress events, Connected event, LinkStats event, and binary VWVF video frame.
    let mut saw_connected = false;
    let mut saw_link_stats = false;
    let mut saw_video_frame = false;

    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);
    while tokio::time::Instant::now() < deadline && !(saw_connected && saw_link_stats && saw_video_frame) {
        let msg = tokio::time::timeout(Duration::from_secs(3), ws.next())
            .await
            .expect("timed out waiting for gateway ws message")
            .expect("ws stream ended")
            .expect("ws read error");

        match msg {
            TungMessage::Text(text) => {
                let parsed: ServerWsMessage = serde_json::from_str(&text).unwrap();
                match parsed {
                    ServerWsMessage::Connected {
                        peer_name,
                        device_code,
                        path,
                        ..
                    } => {
                        assert_eq!(peer_name, "test-linux-host");
                        assert_eq!(device_code, "482-910-374");
                        assert_eq!(path, LinkPath::LanDirect);
                        saw_connected = true;
                    }
                    ServerWsMessage::LinkStats { path, .. } => {
                        assert_eq!(path, LinkPath::LanDirect);
                        saw_link_stats = true;
                    }
                    ServerWsMessage::Error { message, .. } => {
                        panic!("unexpected gateway error: {message}");
                    }
                    _ => {}
                }
            }
            TungMessage::Binary(bin) => {
                let (hdr, payload) = decode_ws_video_frame(&bin).expect("valid VWVF frame");
                assert_eq!(hdr.codec, VideoCodec::H264);
                assert!(hdr.is_keyframe);
                assert_eq!(hdr.width, 1920);
                assert_eq!(hdr.height, 1080);
                assert_eq!(payload, expected_annexb.as_slice());
                saw_video_frame = true;
            }
            _ => {}
        }
    }

    assert!(saw_connected, "expected Connected JSON event");
    assert!(saw_link_stats, "expected LinkStats JSON telemetry");
    assert!(saw_video_frame, "expected binary VWVF video frame");

    // 5. Send browser input events (mouse abs, mouse button, wheel, DOM keycode, clipboard, disconnect).
    let client_events = [
        ClientWsMessage::MouseMoveAbs { x: 0.5, y: 0.25 },
        ClientWsMessage::MouseButton {
            button: 1,
            pressed: true,
        },
        ClientWsMessage::MouseWheel { dx: 0, dy: -3 },
        ClientWsMessage::Key {
            code: Some("KeyA".to_string()),
            scancode: None,
            pressed: true,
            swap_cmd_ctrl: false,
        },
        ClientWsMessage::Clipboard {
            text: "hello-vireo-web".to_string(),
        },
        ClientWsMessage::Disconnect {
            reason: Some("e2e complete".to_string()),
        },
    ];

    for ev in &client_events {
        ws.send(TungMessage::Text(
            serde_json::to_string(ev).unwrap().into(),
        ))
        .await
        .unwrap();
    }

    // 6. Verify host received all translated protocol events over native QUIC control stream.
    let received = tokio::time::timeout(Duration::from_secs(5), host_events_rx)
        .await
        .expect("timed out waiting for host events")
        .expect("host channel closed");

    assert!(
        received.contains(&ControlMessage::Input {
            event: InputEvent::MouseMoveAbs { x: 0.5, y: 0.25 },
        }),
        "missing MouseMoveAbs in {received:?}"
    );
    assert!(
        received.contains(&ControlMessage::Input {
            event: InputEvent::MouseButton {
                button: 1,
                pressed: true,
            },
        }),
        "missing MouseButton in {received:?}"
    );
    assert!(
        received.contains(&ControlMessage::Input {
            event: InputEvent::MouseWheel { dx: 0, dy: -3 },
        }),
        "missing MouseWheel in {received:?}"
    );
    assert!(
        received.contains(&ControlMessage::Input {
            event: InputEvent::Key {
                scancode: 30, // Linux evdev KEY_A
                pressed: true,
            },
        }),
        "missing mapped KeyA -> evdev 30 in {received:?}"
    );
    assert!(
        received.contains(&ControlMessage::Clipboard {
            text: "hello-vireo-web".to_string(),
        }),
        "missing Clipboard in {received:?}"
    );

    let _ = host_task.await;
    gw_task.abort();
    coord_task.abort();
}
