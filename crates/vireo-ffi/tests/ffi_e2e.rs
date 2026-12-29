use std::sync::{Arc, Mutex};
use std::time::Duration;

use vireo_ffi::{
    FfiControlEvent, FfiInputEvent, FfiLinkStats, FfiRelayPreference, FfiTransportConfig,
    FfiVideoCodec, FfiVideoFrame, VireoClientSession, VireoHostServer, VireoSessionDelegate,
    parse_device_code, parse_vireo_link,
};

struct RecordingDelegate {
    frames: Arc<Mutex<Vec<FfiVideoFrame>>>,
    controls: Arc<Mutex<Vec<FfiControlEvent>>>,
    stats: Arc<Mutex<Vec<FfiLinkStats>>>,
}

impl RecordingDelegate {
    fn new() -> (
        Box<Self>,
        Arc<Mutex<Vec<FfiVideoFrame>>>,
        Arc<Mutex<Vec<FfiControlEvent>>>,
        Arc<Mutex<Vec<FfiLinkStats>>>,
    ) {
        let frames = Arc::new(Mutex::new(Vec::new()));
        let controls = Arc::new(Mutex::new(Vec::new()));
        let stats = Arc::new(Mutex::new(Vec::new()));
        (
            Box::new(Self {
                frames: Arc::clone(&frames),
                controls: Arc::clone(&controls),
                stats: Arc::clone(&stats),
            }),
            frames,
            controls,
            stats,
        )
    }
}

impl VireoSessionDelegate for RecordingDelegate {
    fn on_video_frame(&self, frame: FfiVideoFrame) {
        self.frames.lock().unwrap().push(frame);
    }

    fn on_control_event(&self, event: FfiControlEvent) {
        self.controls.lock().unwrap().push(event);
    }

    fn on_link_stats(&self, stats: FfiLinkStats) {
        self.stats.lock().unwrap().push(stats);
    }

    fn on_disconnected(&self, _reason: String) {}
}

#[test]
fn ffi_helpers_parse_code_and_link() {
    assert_eq!(parse_device_code("482 910 374".into()).unwrap(), "482-910-374");
    let link =
        parse_vireo_link("vireo://connect/482-910-374?coord=http%3A%2F%2F127.0.0.1%3A8787".into())
            .unwrap();
    assert_eq!(link.code, "482910374");
    assert_eq!(link.code_grouped, "482-910-374");
    assert_eq!(link.coord_url.as_deref(), Some("http://127.0.0.1:8787"));
}

#[test]
fn ffi_host_and_client_e2e_video_and_input() {
    // 1. Start an ephemeral local vireo-coord server on a background tokio runtime.
    let rt = tokio::runtime::Runtime::new().unwrap();
    let coord_url = rt.block_on(async {
        let app = vireo_coord::build_router(vireo_coord::CoordState::default());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    });

    // 2. Start VireoHostServer (same API Swift macOS Host calls).
    let host_cfg = FfiTransportConfig {
        coord_url: Some(coord_url.clone()),
        relay_preference: FfiRelayPreference::Disabled,
        device_name: "WYMacmini-Test".to_string(),
    };
    let host = VireoHostServer::start(host_cfg, Some("777-888-999".to_string())).unwrap();
    assert_eq!(host.device_code_grouped(), "777-888-999");

    let (host_del, _host_frames, host_controls, _host_stats) = RecordingDelegate::new();
    let host_for_thread = Arc::clone(&host);
    let host_join = std::thread::spawn(move || {
        let session = host_for_thread
            .accept_session(Some("4321".to_string()), host_del)
            .unwrap();
        // Send a multi-datagram H.264 keyframe from Host -> Client.
        let payload = vec![0x5Au8; 4200];
        let pkts = session
            .send_video_frame(FfiVideoFrame {
                frame_id: 1,
                timestamp_us: 99_000,
                codec: FfiVideoCodec::H264,
                width: 1920,
                height: 1080,
                is_keyframe: true,
                data: payload.clone(),
            })
            .unwrap();
        assert!(pkts >= 4);
        std::thread::sleep(Duration::from_millis(250));
        session
    });

    // 3. Connect VireoClientSession (same API Swift macOS/iOS Controller calls).
    let (client_del, client_frames, _client_controls, client_stats) = RecordingDelegate::new();
    let client_cfg = FfiTransportConfig {
        coord_url: Some(coord_url),
        relay_preference: FfiRelayPreference::Disabled,
        device_name: "iPhone-Test".to_string(),
    };
    let client = VireoClientSession::connect(
        client_cfg,
        "777-888-999".to_string(),
        Some("4321".to_string()),
        client_del,
    )
    .unwrap();
    assert_eq!(client.peer_name(), "WYMacmini-Test");

    // 4. Send input event from Client -> Host.
    client
        .send_input(FfiInputEvent::MouseMoveAbs { x: 0.5, y: 0.25 })
        .unwrap();

    // 5. Wait for both directions to arrive.
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        if !client_frames.lock().unwrap().is_empty() && !host_controls.lock().unwrap().is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let frames = client_frames.lock().unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].frame_id, 1);
    assert_eq!(frames[0].codec, FfiVideoCodec::H264);
    assert_eq!(frames[0].data.len(), 4200);
    assert!(!client_stats.lock().unwrap().is_empty());

    let controls = host_controls.lock().unwrap();
    assert!(matches!(
        controls.first(),
        Some(FfiControlEvent::Input {
            event: FfiInputEvent::MouseMoveAbs { .. }
        })
    ));

    client.disconnect("test complete".to_string());
    let host_sess = host_join.join().unwrap();
    host_sess.disconnect("test complete".to_string());
    host.shutdown();
}
