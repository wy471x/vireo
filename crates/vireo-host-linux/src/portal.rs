//! Wayland `xdg-desktop-portal` ScreenCast acquisition with `persist_mode` restore-token caching.

use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;

use ashpd::desktop::PersistMode;
use ashpd::desktop::screencast::{CursorMode, Screencast, SourceType};

pub struct PortalScreenCast {
    pub pipewire_fd: OwnedFd,
    pub node_id: u32,
    pub width: u32,
    pub height: u32,
    pub restore_token: Option<String>,
}

impl PortalScreenCast {
    pub fn raw_fd(&self) -> i32 {
        self.pipewire_fd.as_raw_fd()
    }
}

fn token_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("vireo").join("portal_restore_token"))
}

fn load_restore_token() -> Option<String> {
    let p = token_path()?;
    std::fs::read_to_string(p)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn save_restore_token(token: &str) {
    if let Some(p) = token_path() {
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(p, token);
    }
}

/// Opens an `xdg-desktop-portal` ScreenCast session (Hyprland/GNOME/KDE Wayland),
/// reusing any cached `restore_token` to avoid repeated permission popups.
pub async fn acquire_portal_screencast() -> Result<PortalScreenCast, String> {
    let proxy = Screencast::new()
        .await
        .map_err(|e| format!("ScreenCast portal unavailable: {e}"))?;
    let session = proxy
        .create_session()
        .await
        .map_err(|e| format!("portal create_session failed: {e}"))?;

    let cached_token = load_restore_token();
    proxy
        .select_sources(
            &session,
            CursorMode::Embedded,
            SourceType::Monitor.into(),
            false,
            cached_token.as_deref(),
            PersistMode::ExplicitlyRevoked,
        )
        .await
        .map_err(|e| format!("portal select_sources failed: {e}"))?;

    let response = proxy
        .start(&session, None)
        .await
        .map_err(|e| format!("portal start failed: {e}"))?
        .response()
        .map_err(|e| format!("portal start response error: {e}"))?;

    let restore_token = response.restore_token().map(|s| s.to_string());
    if let Some(ref tok) = restore_token {
        save_restore_token(tok);
    }

    let stream = response
        .streams()
        .first()
        .ok_or_else(|| "portal returned no video streams".to_string())?;
    let node_id = stream.pipe_wire_node_id();
    let (width, height) = stream
        .size()
        .map(|(w, h)| (w.max(1) as u32, h.max(1) as u32))
        .unwrap_or((1920, 1080));

    let pipewire_fd = proxy
        .open_pipe_wire_remote(&session)
        .await
        .map_err(|e| format!("open_pipe_wire_remote failed: {e}"))?;

    Ok(PortalScreenCast {
        pipewire_fd,
        node_id,
        width,
        height,
        restore_token,
    })
}
