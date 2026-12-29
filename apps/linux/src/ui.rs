//! Native GTK4 Linux desktop shell for Vireo M1 (aligned with docs/design/m1-spec.md).
//!
//! Includes:
//! - Dark optical-instrument CSS tokens (#090B0E canvas, #14171D surface, #38BDF8 accent)
//! - Zero-login Home view (9-digit code + PIN connect, Host panel, recent devices, uinput banner)
//! - Settings modal (Coord URL, public relay fallback, quality preset)
//! - Full-bleed Streaming Canvas with live NVDEC frame rendering, GTK4 mouse/keyboard forwarding,
//!   Right Ctrl grab release, and the 5-control Floating HUD Pill.

use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gtk4::gdk;
use gtk4::glib;
use gtk4::prelude::*;
use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;
use vireo_core::{
    HostHandle, RelayPreference, TransportConfig, VideoDatagramReassembler, connect_by_code,
    generate_random_device_code,
};
use vireo_host_linux::run_doctor;
use vireo_host_linux::stream::{HostStreamConfig, VideoSourceKind, run_host_session};
use vireo_proto::{ControlMessage, DeviceCode, InputEvent, LinkPath, VireoLink};

const APP_ID: &str = "dev.vireo.LinuxClient";

const VIREO_CSS: &str = r#"
window, .vireo-root {
    background-color: #14171D;
    color: #F1F5F9;
}
.vireo-canvas-bg {
    background-color: #090B0E;
}
.vireo-card {
    background-color: #1B2028;
    border: 1px solid #2A313D;
    border-radius: 12px;
    padding: 16px;
}
.vireo-banner-warn {
    background-color: rgba(245, 158, 11, 0.14);
    border: 1px solid rgba(245, 158, 11, 0.45);
    border-radius: 10px;
    padding: 10px 14px;
    color: #FDE68A;
}
.vireo-code-hero {
    font-family: monospace;
    font-size: 24px;
    font-weight: 700;
    letter-spacing: 2px;
    font-variant-numeric: tabular-nums;
}
.vireo-mono {
    font-family: monospace;
    font-variant-numeric: tabular-nums;
}
.vireo-accent-btn {
    background-color: #38BDF8;
    color: #090B0E;
    font-weight: 700;
    border-radius: 8px;
    padding: 8px 18px;
}
.vireo-accent-btn:hover {
    background-color: #7DD3FC;
}
.vireo-danger-btn {
    background-color: #EF4444;
    color: #FFFFFF;
    font-weight: 700;
    border-radius: 8px;
    padding: 6px 12px;
}
.vireo-hud-pill {
    background-color: rgba(18, 22, 28, 0.84);
    border: 1px solid rgba(148, 163, 184, 0.25);
    border-radius: 999px;
    padding: 6px 14px;
    margin-top: 12px;
}
.vireo-hud-handle {
    background-color: rgba(148, 163, 184, 0.45);
    border-radius: 999px;
    min-width: 44px;
    min-height: 4px;
    margin-top: 6px;
}
.vireo-toast {
    background-color: rgba(18, 22, 28, 0.90);
    border: 1px solid rgba(56, 189, 248, 0.45);
    border-radius: 8px;
    padding: 8px 14px;
    margin-bottom: 20px;
    color: #E2E8F0;
}
.dot-direct { color: #22C55E; }
.dot-relay  { color: #F59E0B; }
.dot-danger { color: #EF4444; }
.vireo-muted { color: #94A3B8; }
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RecentDevice {
    name: String,
    code: String,
    last_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppSettings {
    coord_url: String,
    allow_public_relay: bool,
    quality_preset: String, // "smooth" | "balanced" | "original"
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            coord_url: "http://127.0.0.1:8787".to_string(),
            allow_public_relay: true,
            quality_preset: "balanced".to_string(),
        }
    }
}

struct SharedFrame {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
    seq: u64,
}

#[derive(Clone)]
struct LiveTelemetry {
    path: LinkPath,
    rtt_ms: u32,
    fps: f64,
    status_text: String,
    connected: bool,
    ended_error: Option<String>,
}

impl Default for LiveTelemetry {
    fn default() -> Self {
        Self {
            path: LinkPath::LanDirect,
            rtt_ms: 0,
            fps: 0.0,
            status_text: "正在连接…".to_string(),
            connected: false,
            ended_error: None,
        }
    }
}

fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("vireo")
}

fn load_settings() -> AppSettings {
    let p = config_dir().join("settings.json");
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_settings(s: &AppSettings) {
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string_pretty(s) {
        let _ = std::fs::write(dir.join("settings.json"), json);
    }
}

fn load_recent_devices() -> Vec<RecentDevice> {
    let p = config_dir().join("recent_devices.json");
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_recent_device(dev: RecentDevice) {
    let mut list = load_recent_devices();
    list.retain(|d| d.code != dev.code);
    list.insert(0, dev);
    list.truncate(6);
    let dir = config_dir();
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(json) = serde_json::to_string_pretty(&list) {
        let _ = std::fs::write(dir.join("recent_devices.json"), json);
    }
}

pub fn run_gtk_ui() {
    let app = gtk4::Application::builder().application_id(APP_ID).build();
    app.connect_activate(build_ui);
    let empty_args: [&str; 0] = [];
    app.run_with_args(&empty_args);
}

fn build_ui(app: &gtk4::Application) {
    if let Some(display) = gdk::Display::default() {
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(VIREO_CSS);
        gtk4::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }

    let settings = Rc::new(RefCell::new(load_settings()));
    let doctor = run_doctor();

    let window = gtk4::ApplicationWindow::builder()
        .application(app)
        .title("Vireo")
        .default_width(820)
        .default_height(560)
        .build();
    window.set_size_request(620, 440);
    window.add_css_class("vireo-root");

    let stack = gtk4::Stack::builder()
        .transition_type(gtk4::StackTransitionType::Crossfade)
        .build();

    // =========================================================================
    // View 1: Zero-Login Home (Controller + Host Card)
    // =========================================================================
    let home_root = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
    home_root.set_margin_top(16);
    home_root.set_margin_bottom(16);
    home_root.set_margin_start(20);
    home_root.set_margin_end(20);

    // Top bar
    let top_bar = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    let title_lbl = gtk4::Label::new(Some("Vireo"));
    title_lbl.add_css_class("title-2");
    title_lbl.set_hexpand(true);
    title_lbl.set_xalign(0.0);

    let settings_btn = gtk4::Button::with_label("⚙ 设置");
    top_bar.append(&title_lbl);
    top_bar.append(&settings_btn);
    home_root.append(&top_bar);

    // Collapsible /dev/uinput warning banner (per m1-spec.md)
    if !doctor.uinput_writable {
        let banner = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
        banner.add_css_class("vireo-banner-warn");
        let warn_lbl = gtk4::Label::new(Some(
            "⚠ 缺少 /dev/uinput 写权限（被控端将降级为仅观看模式）",
        ));
        warn_lbl.set_hexpand(true);
        warn_lbl.set_xalign(0.0);
        let copy_cmd_btn = gtk4::Button::with_label("复制授权命令");
        let dismiss_btn = gtk4::Button::with_label("×");

        let banner_c = banner.clone();
        copy_cmd_btn.connect_clicked(move |_| {
            if let Some(display) = gdk::Display::default() {
                display
                    .clipboard()
                    .set_text("bash ~/Projects/vireo/deploy/udev/setup-uinput.sh");
            }
        });
        dismiss_btn.connect_clicked(move |_| {
            banner_c.set_visible(false);
        });

        banner.append(&warn_lbl);
        banner.append(&copy_cmd_btn);
        banner.append(&dismiss_btn);
        home_root.append(&banner);
    }

    // Two-column main area: Left = Controller connect + Recent devices, Right = Host card
    let columns = gtk4::Box::new(gtk4::Orientation::Horizontal, 16);
    columns.set_vexpand(true);

    // --- Left column: Controller ---
    let left_col = gtk4::Box::new(gtk4::Orientation::Vertical, 14);
    left_col.set_hexpand(true);

    let connect_card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    connect_card.add_css_class("vireo-card");
    let connect_title = gtk4::Label::new(Some("远程控制"));
    connect_title.set_xalign(0.0);
    connect_title.add_css_class("heading");

    let input_row = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let code_entry = gtk4::Entry::builder()
        .placeholder_text("输入 9 位设备码或 vireo:// 链接")
        .hexpand(true)
        .build();
    code_entry.add_css_class("vireo-mono");

    let pin_entry = gtk4::Entry::builder()
        .placeholder_text("PIN (可选)")
        .width_chars(10)
        .visibility(false)
        .build();
    pin_entry.add_css_class("vireo-mono");

    let connect_btn = gtk4::Button::with_label("连 接");
    connect_btn.add_css_class("vireo-accent-btn");

    input_row.append(&code_entry);
    input_row.append(&pin_entry);
    input_row.append(&connect_btn);

    let connect_status = gtk4::Label::new(Some("免登录直连 · LAN / P2P 优先，中继自动兜底"));
    connect_status.set_xalign(0.0);
    connect_status.add_css_class("vireo-muted");

    connect_card.append(&connect_title);
    connect_card.append(&input_row);
    connect_card.append(&connect_status);
    left_col.append(&connect_card);

    // Recent devices section
    let recent_title = gtk4::Label::new(Some("最近设备"));
    recent_title.set_xalign(0.0);
    recent_title.add_css_class("heading");
    left_col.append(&recent_title);

    let recent_flow = gtk4::FlowBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .max_children_per_line(2)
        .row_spacing(10)
        .column_spacing(10)
        .build();
    left_col.append(&recent_flow);

    // --- Right column: Compact Host Tray Card (300px, per m1-spec.md) ---
    let host_card = gtk4::Box::new(gtk4::Orientation::Vertical, 10);
    host_card.add_css_class("vireo-card");
    host_card.set_width_request(290);

    let host_hdr = gtk4::Label::new(Some("● Vireo 被控端 (本机)"));
    host_hdr.set_xalign(0.0);
    host_hdr.add_css_class("heading");

    let host_code_val = Rc::new(RefCell::new(generate_random_device_code()));
    let host_code_lbl = gtk4::Label::new(Some(&host_code_val.borrow().format_grouped()));
    host_code_lbl.add_css_class("vireo-code-hero");
    host_code_lbl.set_xalign(0.0);

    let host_code_actions = gtk4::Box::new(gtk4::Orientation::Horizontal, 8);
    let copy_code_btn = gtk4::Button::with_label("复制设备码");
    let host_pin_entry = gtk4::Entry::builder()
        .placeholder_text("访问密码 (默认 8421)")
        .text("8421")
        .hexpand(true)
        .build();
    host_pin_entry.add_css_class("vireo-mono");
    host_code_actions.append(&copy_code_btn);

    let portal_status_lbl = gtk4::Label::new(Some(if doctor.has_pipewiresrc && doctor.has_nvh264enc {
        "● 画面共享: PipeWire + NVENC 就绪"
    } else {
        "● 画面共享: 缺少 PipeWire/NVENC 插件"
    }));
    portal_status_lbl.set_xalign(0.0);
    portal_status_lbl.add_css_class(if doctor.has_pipewiresrc && doctor.has_nvh264enc {
        "dot-direct"
    } else {
        "dot-danger"
    });

    let uinput_status_lbl = gtk4::Label::new(Some(if doctor.uinput_writable {
        "● 输入注入: uinput 可用"
    } else {
        "● 输入注入: 仅观看 (无 uinput 权限)"
    }));
    uinput_status_lbl.set_xalign(0.0);
    uinput_status_lbl.add_css_class(if doctor.uinput_writable {
        "dot-direct"
    } else {
        "dot-relay"
    });

    let host_toggle_btn = gtk4::Button::with_label("启动被控端");
    host_toggle_btn.add_css_class("vireo-accent-btn");
    let host_state_lbl = gtk4::Label::new(Some("状态: 未启动"));
    host_state_lbl.set_xalign(0.0);
    host_state_lbl.add_css_class("vireo-muted");

    host_card.append(&host_hdr);
    host_card.append(&host_code_lbl);
    host_card.append(&host_pin_entry);
    host_card.append(&host_code_actions);
    host_card.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    host_card.append(&portal_status_lbl);
    host_card.append(&uinput_status_lbl);
    host_card.append(&gtk4::Separator::new(gtk4::Orientation::Horizontal));
    host_card.append(&host_toggle_btn);
    host_card.append(&host_state_lbl);

    columns.append(&left_col);
    columns.append(&host_card);
    home_root.append(&columns);

    // =========================================================================
    // View 2: Streaming Canvas + Floating HUD Pill (5 controls per m1-spec.md)
    // =========================================================================
    let canvas_overlay = gtk4::Overlay::new();
    canvas_overlay.add_css_class("vireo-canvas-bg");
    canvas_overlay.set_hexpand(true);
    canvas_overlay.set_vexpand(true);

    let video_picture = gtk4::Picture::new();
    video_picture.set_hexpand(true);
    video_picture.set_vexpand(true);
    video_picture.set_can_shrink(true);
    video_picture.set_focusable(true);
    canvas_overlay.set_child(Some(&video_picture));

    // Top-center floating HUD container
    let hud_wrap = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
    hud_wrap.set_halign(gtk4::Align::Center);
    hud_wrap.set_valign(gtk4::Align::Start);

    let hud_pill = gtk4::Box::new(gtk4::Orientation::Horizontal, 10);
    hud_pill.add_css_class("vireo-hud-pill");

    let hud_link_lbl = gtk4::Label::new(Some("● 连接中…"));
    hud_link_lbl.add_css_class("vireo-mono");
    hud_link_lbl.add_css_class("dot-direct");

    let quality_combo = gtk4::DropDown::from_strings(&["流畅 720p", "均衡 1080p", "原画 高刷"]);
    quality_combo.set_selected(1);

    let grab_toggle = gtk4::ToggleButton::with_label("⌨ 抓取键盘");
    let fullscreen_btn = gtk4::Button::with_label("⛶");
    let disconnect_btn = gtk4::Button::with_label("断开 ✕");
    disconnect_btn.add_css_class("vireo-danger-btn");

    hud_pill.append(&hud_link_lbl);
    hud_pill.append(&quality_combo);
    hud_pill.append(&grab_toggle);
    hud_pill.append(&fullscreen_btn);
    hud_pill.append(&disconnect_btn);

    let hud_handle = gtk4::Box::new(gtk4::Orientation::Horizontal, 0);
    hud_handle.add_css_class("vireo-hud-handle");
    hud_handle.set_halign(gtk4::Align::Center);
    hud_handle.set_visible(false);

    hud_wrap.append(&hud_pill);
    hud_wrap.append(&hud_handle);
    canvas_overlay.add_overlay(&hud_wrap);

    // Bottom toast (Right Ctrl release hint / relay hot-switch notice)
    let toast_lbl = gtk4::Label::new(Some("已捕获键盘，双击 Right Ctrl 释放"));
    toast_lbl.add_css_class("vireo-toast");
    toast_lbl.set_halign(gtk4::Align::Center);
    toast_lbl.set_valign(gtk4::Align::End);
    toast_lbl.set_visible(false);
    canvas_overlay.add_overlay(&toast_lbl);

    stack.add_named(&home_root, Some("home"));
    stack.add_named(&canvas_overlay, Some("canvas"));
    stack.set_visible_child_name("home");
    window.set_child(Some(&stack));

    // =========================================================================
    // Active Session State (shared between GTK main thread & Tokio worker)
    // =========================================================================
    let shared_frame: Arc<Mutex<Option<SharedFrame>>> = Arc::new(Mutex::new(None));
    let telemetry: Arc<Mutex<LiveTelemetry>> = Arc::new(Mutex::new(LiveTelemetry::default()));
    let input_tx_holder: Rc<RefCell<Option<mpsc::UnboundedSender<InputEvent>>>> =
        Rc::new(RefCell::new(None));
    let cancel_tx_holder: Rc<RefCell<Option<mpsc::UnboundedSender<()>>>> =
        Rc::new(RefCell::new(None));
    let last_rendered_seq = Rc::new(Cell::new(0u64));
    let last_rctrl = Rc::new(Cell::new(Option::<Instant>::None));

    // Copy local host code
    {
        let code_ref = Rc::clone(&host_code_val);
        copy_code_btn.connect_clicked(move |_| {
            if let Some(display) = gdk::Display::default() {
                display
                    .clipboard()
                    .set_text(&code_ref.borrow().format_grouped());
            }
        });
    }

    // Host start/stop
    let host_running = Rc::new(Cell::new(false));
    let host_stop_tx: Rc<RefCell<Option<mpsc::UnboundedSender<()>>>> = Rc::new(RefCell::new(None));
    {
        let host_running_c = Rc::clone(&host_running);
        let host_stop_c = Rc::clone(&host_stop_tx);
        let host_code_c = Rc::clone(&host_code_val);
        let settings_c = Rc::clone(&settings);
        let host_pin_c = host_pin_entry.clone();
        let host_btn_c = host_toggle_btn.clone();
        let host_lbl_c = host_state_lbl.clone();

        host_toggle_btn.connect_clicked(move |_| {
            if host_running_c.get() {
                if let Some(tx) = host_stop_c.borrow_mut().take() {
                    let _ = tx.send(());
                }
                host_running_c.set(false);
                host_btn_c.set_label("启动被控端");
                host_lbl_c.set_text("状态: 已停止");
                return;
            }

            let code = host_code_c.borrow().clone();
            let pin = host_pin_c.text().to_string();
            let st = settings_c.borrow().clone();
            let (tx, mut rx) = mpsc::unbounded_channel::<()>();
            *host_stop_c.borrow_mut() = Some(tx);
            host_running_c.set(true);
            host_btn_c.set_label("停止被控端");
            host_lbl_c.set_text(&format!("状态: 等待连接 ({})…", code.format_grouped()));

            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().expect("tokio rt");
                rt.block_on(async move {
                    let mut tcfg = TransportConfig::default();
                    tcfg.coord_url = Some(st.coord_url);
                    if !st.allow_public_relay {
                        tcfg.relay_preference = RelayPreference::Disabled;
                    }
                    let Ok(host) = HostHandle::start(tcfg, Some(code)).await else {
                        return;
                    };
                    loop {
                        tokio::select! {
                            _ = rx.recv() => break,
                            accepted = host.accept_session(if pin.is_empty() { None } else { Some(pin.as_str()) }) => {
                                if let Ok(conn) = accepted {
                                    let _ = run_host_session(conn, HostStreamConfig {
                                        source: VideoSourceKind::PipeWire,
                                        ..HostStreamConfig::default()
                                    }).await;
                                }
                            }
                        }
                    }
                    host.shutdown().await;
                });
            });
        });
    }

    // Settings dialog
    {
        let settings_c = Rc::clone(&settings);
        let win_c = window.clone();
        settings_btn.connect_clicked(move |_| {
            let dlg = gtk4::Window::builder()
                .title("Vireo 设置")
                .transient_for(&win_c)
                .modal(true)
                .default_width(420)
                .build();
            let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 12);
            vbox.set_margin_top(16);
            vbox.set_margin_bottom(16);
            vbox.set_margin_start(16);
            vbox.set_margin_end(16);

            let cur = settings_c.borrow().clone();
            let coord_lbl = gtk4::Label::new(Some("信令服务地址 (Coord URL)"));
            coord_lbl.set_xalign(0.0);
            let coord_entry = gtk4::Entry::builder().text(&cur.coord_url).build();

            let relay_chk = gtk4::CheckButton::with_label("允许公共中继兜底 (iroh relay)");
            relay_chk.set_active(cur.allow_public_relay);

            let save_btn = gtk4::Button::with_label("保存");
            save_btn.add_css_class("vireo-accent-btn");

            let settings_save = Rc::clone(&settings_c);
            let dlg_c = dlg.clone();
            let coord_entry_c = coord_entry.clone();
            let relay_chk_c = relay_chk.clone();
            save_btn.connect_clicked(move |_| {
                let mut s = settings_save.borrow_mut();
                s.coord_url = coord_entry_c.text().to_string();
                s.allow_public_relay = relay_chk_c.is_active();
                save_settings(&s);
                dlg_c.close();
            });

            vbox.append(&coord_lbl);
            vbox.append(&coord_entry);
            vbox.append(&relay_chk);
            vbox.append(&save_btn);
            dlg.set_child(Some(&vbox));
            dlg.present();
        });
    }

    // Populate recent devices
    let populate_recent = {
        let flow_c = recent_flow.clone();
        let code_entry_c = code_entry.clone();
        Rc::new(move || {
            while let Some(child) = flow_c.first_child() {
                flow_c.remove(&child);
            }
            let list = load_recent_devices();
            if list.is_empty() {
                let empty = gtk4::Label::new(Some("暂无最近连接设备，输入 9 位码即可直连"));
                empty.add_css_class("vireo-muted");
                flow_c.insert(&empty, -1);
                return;
            }
            for dev in list {
                let btn = gtk4::Button::new();
                btn.add_css_class("vireo-card");
                let b = gtk4::Box::new(gtk4::Orientation::Vertical, 4);
                let l1 = gtk4::Label::new(Some(&format!("● {}", dev.name)));
                l1.set_xalign(0.0);
                let l2 = gtk4::Label::new(Some(&format!("{} · {}", dev.code, dev.last_path)));
                l2.set_xalign(0.0);
                l2.add_css_class("vireo-mono");
                l2.add_css_class("vireo-muted");
                b.append(&l1);
                b.append(&l2);
                btn.set_child(Some(&b));

                let ce = code_entry_c.clone();
                let code_str = dev.code.clone();
                btn.connect_clicked(move |_| {
                    ce.set_text(&code_str);
                });
                flow_c.insert(&btn, -1);
            }
        })
    };
    populate_recent();

    // Connect action
    {
        let code_entry_c = code_entry.clone();
        let pin_entry_c = pin_entry.clone();
        let status_c = connect_status.clone();
        let stack_c = stack.clone();
        let settings_c = Rc::clone(&settings);
        let frame_c = Arc::clone(&shared_frame);
        let tele_c = Arc::clone(&telemetry);
        let input_tx_c = Rc::clone(&input_tx_holder);
        let cancel_tx_c = Rc::clone(&cancel_tx_holder);
        let hud_lbl_c = hud_link_lbl.clone();

        connect_btn.connect_clicked(move |_| {
            let raw = code_entry_c.text().to_string();
            let parsed = if raw.trim().starts_with("vireo://connect/") {
                VireoLink::parse(raw.trim()).map(|l| (l.code, l.coord_url))
            } else {
                DeviceCode::parse(&raw)
                    .map(|c| (c, None))
                    .map_err(vireo_proto::ProtoError::InvalidDeviceCode)
            };
            let (code, link_coord) = match parsed {
                Ok(v) => v,
                Err(e) => {
                    status_c.set_text(&format!("设备码格式有误: {e}"));
                    return;
                }
            };

            let pin = pin_entry_c.text().to_string();
            let st = settings_c.borrow().clone();
            let coord_url = link_coord.unwrap_or(st.coord_url);

            let (in_tx, mut in_rx) = mpsc::unbounded_channel::<InputEvent>();
            let (cancel_tx, mut cancel_rx) = mpsc::unbounded_channel::<()>();
            *input_tx_c.borrow_mut() = Some(in_tx);
            *cancel_tx_c.borrow_mut() = Some(cancel_tx);

            {
                let mut t = tele_c.lock().unwrap();
                *t = LiveTelemetry::default();
            }
            hud_lbl_c.set_text("● 正在建立连接…");
            stack_c.set_visible_child_name("canvas");

            let frame_bg = Arc::clone(&frame_c);
            let tele_bg = Arc::clone(&tele_c);

            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().expect("tokio rt");
                rt.block_on(async move {
                    let mut tcfg = TransportConfig::default();
                    tcfg.coord_url = Some(coord_url);
                    if !st.allow_public_relay {
                        tcfg.relay_preference = RelayPreference::Disabled;
                    }

                    let conn = match connect_by_code(
                        &code,
                        if pin.is_empty() { None } else { Some(pin.as_str()) },
                        tcfg,
                    )
                    .await
                    {
                        Ok(c) => c,
                        Err(e) => {
                            let mut t = tele_bg.lock().unwrap();
                            t.ended_error = Some(format!("连接失败: {e}"));
                            return;
                        }
                    };

                    save_recent_device(RecentDevice {
                        name: conn.peer_name.clone(),
                        code: code.format_grouped(),
                        last_path: format!("{:?}", conn.link_stats().path),
                    });

                    {
                        let st = conn.link_stats();
                        let mut t = tele_bg.lock().unwrap();
                        t.connected = true;
                        t.path = st.path;
                        t.rtt_ms = st.rtt_ms;
                    }

                    // Spawn NVDEC -> fixed 1280x720 BGRA pipe for native GTK4 MemoryTexture display
                    let out_w: u32 = 1280;
                    let out_h: u32 = 720;
                    let frame_bytes = (out_w * out_h * 4) as usize;
                    let mut dec_child = match Command::new("gst-launch-1.0")
                        .args([
                            "-q",
                            "fdsrc",
                            "fd=0",
                            "!",
                            "h264parse",
                            "!",
                            "nvh264dec",
                            "!",
                            "videoscale",
                            "!",
                            "videoconvert",
                            "!",
                            &format!("video/x-raw,format=BGRA,width={out_w},height={out_h}"),
                            "!",
                            "fdsink",
                            "fd=1",
                        ])
                        .stdin(Stdio::piped())
                        .stdout(Stdio::piped())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        Ok(c) => c,
                        Err(e) => {
                            let mut t = tele_bg.lock().unwrap();
                            t.ended_error = Some(format!("解码器启动失败: {e}"));
                            return;
                        }
                    };

                    let mut dec_stdin = dec_child.stdin.take().unwrap();
                    let mut dec_stdout = dec_child.stdout.take().unwrap();

                    let frame_reader_ref = Arc::clone(&frame_bg);
                    let tele_reader_ref = Arc::clone(&tele_bg);
                    let reader_thread = std::thread::spawn(move || {
                        let mut buf = vec![0u8; frame_bytes];
                        let mut seq = 0u64;
                        let mut win_frames = 0u32;
                        let mut last = Instant::now();
                        while dec_stdout.read_exact(&mut buf).is_ok() {
                            seq += 1;
                            win_frames += 1;
                            {
                                let mut slot = frame_reader_ref.lock().unwrap();
                                *slot = Some(SharedFrame {
                                    width: out_w,
                                    height: out_h,
                                    bgra: buf.clone(),
                                    seq,
                                });
                            }
                            if last.elapsed() >= Duration::from_secs(1) {
                                let fps = win_frames as f64 / last.elapsed().as_secs_f64();
                                tele_reader_ref.lock().unwrap().fps = fps;
                                win_frames = 0;
                                last = Instant::now();
                            }
                        }
                    });

                    let mut reassembler = VideoDatagramReassembler::default();
                    let mut conn = conn;

                    loop {
                        tokio::select! {
                            _ = cancel_rx.recv() => {
                                let _ = conn.send_control(&ControlMessage::Bye { reason: "user_disconnect".into() }).await;
                                break;
                            }
                            Some(ev) = in_rx.recv() => {
                                let _ = conn.send_control(&ControlMessage::Input { event: ev }).await;
                            }
                            dgram = conn.recv_video_datagram() => {
                                match dgram {
                                    Ok((hdr, payload)) => {
                                        if let Some(frame) = reassembler.push(hdr, payload) {
                                            if dec_stdin.write_all(&frame.data).is_err() {
                                                break;
                                            }
                                            let _ = dec_stdin.flush();
                                        }
                                        let st = conn.link_stats();
                                        let mut t = tele_bg.lock().unwrap();
                                        t.path = st.path;
                                        t.rtt_ms = st.rtt_ms;
                                    }
                                    Err(_) => break,
                                }
                            }
                        }
                    }

                    drop(dec_stdin);
                    let _ = dec_child.kill();
                    let _ = dec_child.wait();
                    let _ = reader_thread.join();
                    conn.close("ui disconnected").await;
                });
            });
        });
    }

    // Disconnect button -> immediately return to Home
    {
        let cancel_tx_c = Rc::clone(&cancel_tx_holder);
        let input_tx_c = Rc::clone(&input_tx_holder);
        let stack_c = stack.clone();
        let win_c = window.clone();
        let populate_c = Rc::clone(&populate_recent);

        disconnect_btn.connect_clicked(move |_| {
            if let Some(tx) = cancel_tx_c.borrow_mut().take() {
                let _ = tx.send(());
            }
            *input_tx_c.borrow_mut() = None;
            win_c.unfullscreen();
            populate_c();
            stack_c.set_visible_child_name("home");
        });
    }

    // Fullscreen toggle
    {
        let win_c = window.clone();
        fullscreen_btn.connect_clicked(move |_| {
            if win_c.is_fullscreen() {
                win_c.unfullscreen();
            } else {
                win_c.fullscreen();
            }
        });
    }

    // Input grab toggle + toast
    {
        let toast_c = toast_lbl.clone();
        let pic_c = video_picture.clone();
        grab_toggle.connect_toggled(move |btn| {
            if btn.is_active() {
                pic_c.grab_focus();
                toast_c.set_text("已捕获键盘，双击 Right Ctrl 释放");
                toast_c.set_visible(true);
                let t = toast_c.clone();
                glib::timeout_add_local_once(Duration::from_secs(2), move || {
                    t.set_visible(false);
                });
            }
        });
    }

    // Mouse motion -> MouseMoveAbs + top-edge HUD reveal
    {
        let motion = gtk4::EventControllerMotion::new();
        let input_tx_c = Rc::clone(&input_tx_holder);
        let pic_c = video_picture.clone();
        let pill_c = hud_pill.clone();
        let handle_c = hud_handle.clone();
        motion.connect_motion(move |_, x, y| {
            if y <= 24.0 {
                pill_c.set_visible(true);
                handle_c.set_visible(false);
            }
            let w = pic_c.width().max(1) as f32;
            let h = pic_c.height().max(1) as f32;
            if let Some(ref tx) = *input_tx_c.borrow() {
                let _ = tx.send(InputEvent::MouseMoveAbs {
                    x: (x as f32 / w).clamp(0.0, 1.0),
                    y: (y as f32 / h).clamp(0.0, 1.0),
                });
            }
        });
        video_picture.add_controller(motion);
    }

    // Mouse buttons -> MouseButton
    {
        let click = gtk4::GestureClick::builder().button(0).build();
        let input_tx_press = Rc::clone(&input_tx_holder);
        let input_tx_rel = Rc::clone(&input_tx_holder);
        click.connect_pressed(move |g, _, _, _| {
            if let Some(ref tx) = *input_tx_press.borrow() {
                let _ = tx.send(InputEvent::MouseButton {
                    button: g.current_button() as u8,
                    pressed: true,
                });
            }
        });
        click.connect_released(move |g, _, _, _| {
            if let Some(ref tx) = *input_tx_rel.borrow() {
                let _ = tx.send(InputEvent::MouseButton {
                    button: g.current_button() as u8,
                    pressed: false,
                });
            }
        });
        video_picture.add_controller(click);
    }

    // Scroll -> MouseWheel
    {
        let scroll = gtk4::EventControllerScroll::new(gtk4::EventControllerScrollFlags::BOTH_AXES);
        let input_tx_c = Rc::clone(&input_tx_holder);
        scroll.connect_scroll(move |_, dx, dy| {
            if let Some(ref tx) = *input_tx_c.borrow() {
                let _ = tx.send(InputEvent::MouseWheel {
                    dx: dx.round() as i32,
                    dy: (-dy).round() as i32,
                });
            }
            glib::Propagation::Proceed
        });
        video_picture.add_controller(scroll);
    }

    // Keyboard -> Key + double-tap Right Ctrl release
    {
        let key_ctrl = gtk4::EventControllerKey::new();
        let input_tx_p = Rc::clone(&input_tx_holder);
        let input_tx_r = Rc::clone(&input_tx_holder);
        let grab_c = grab_toggle.clone();
        let last_rc = Rc::clone(&last_rctrl);

        key_ctrl.connect_key_pressed(move |_, keyval, keycode, _| {
            if keyval == gdk::Key::Control_R {
                let now = Instant::now();
                if let Some(prev) = last_rc.get() {
                    if now.duration_since(prev) <= Duration::from_millis(400) {
                        grab_c.set_active(false);
                        last_rc.set(None);
                        return glib::Propagation::Stop;
                    }
                }
                last_rc.set(Some(now));
            }
            if let Some(ref tx) = *input_tx_p.borrow() {
                let evdev_code = keycode.saturating_sub(8);
                let _ = tx.send(InputEvent::Key {
                    scancode: evdev_code,
                    pressed: true,
                });
            }
            glib::Propagation::Proceed
        });

        key_ctrl.connect_key_released(move |_, _, keycode, _| {
            if let Some(ref tx) = *input_tx_r.borrow() {
                let evdev_code = keycode.saturating_sub(8);
                let _ = tx.send(InputEvent::Key {
                    scancode: evdev_code,
                    pressed: false,
                });
            }
        });
        video_picture.add_controller(key_ctrl);
    }

    // 60Hz GTK frame & telemetry pump
    {
        let frame_c = Arc::clone(&shared_frame);
        let tele_c = Arc::clone(&telemetry);
        let seq_c = Rc::clone(&last_rendered_seq);
        let pic_c = video_picture.clone();
        let hud_lbl_c = hud_link_lbl.clone();
        let stack_c = stack.clone();
        let status_c = connect_status.clone();

        glib::timeout_add_local(Duration::from_millis(16), move || {
            if stack_c.visible_child_name().as_deref() == Some("canvas") {
                if let Ok(guard) = frame_c.lock() {
                    if let Some(ref f) = *guard {
                        if f.seq != seq_c.get() {
                            seq_c.set(f.seq);
                            let bytes = glib::Bytes::from(&f.bgra);
                            let tex = gdk::MemoryTexture::new(
                                f.width as i32,
                                f.height as i32,
                                gdk::MemoryFormat::B8g8r8a8,
                                &bytes,
                                (f.width * 4) as usize,
                            );
                            pic_c.set_paintable(Some(&tex));
                        }
                    }
                }

                if let Ok(mut t) = tele_c.lock() {
                    if let Some(err) = t.ended_error.take() {
                        status_c.set_text(&err);
                        stack_c.set_visible_child_name("home");
                    } else if t.connected {
                        let path_name = match t.path {
                            LinkPath::LanDirect => "LAN",
                            LinkPath::P2pDirect => "P2P",
                            LinkPath::Relay => "Relay",
                        };
                        hud_lbl_c.remove_css_class("dot-direct");
                        hud_lbl_c.remove_css_class("dot-relay");
                        hud_lbl_c.add_css_class(if t.path == LinkPath::Relay {
                            "dot-relay"
                        } else {
                            "dot-direct"
                        });
                        hud_lbl_c.set_text(&format!(
                            "● {} · {}ms · {:.0}fps",
                            path_name, t.rtt_ms, t.fps
                        ));
                    }
                }
            }
            glib::ControlFlow::Continue
        });
    }

    window.present();
}
