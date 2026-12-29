//! `vireo://` deep-link parsing and formatting for one-click pairing.

use url::Url;

use crate::{DeviceCode, ProtoError};

/// Parsed `vireo://connect/<code>[?coord=<url>&relay=<url>]` URI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VireoLink {
    pub code: DeviceCode,
    pub coord_url: Option<String>,
    pub relay_url: Option<String>,
}

impl VireoLink {
    pub fn parse(raw: &str) -> Result<Self, ProtoError> {
        let url = Url::parse(raw).map_err(|e| ProtoError::InvalidLink(e.to_string()))?;
        if url.scheme() != "vireo" {
            return Err(ProtoError::InvalidLink(format!(
                "expected scheme 'vireo', got '{}'",
                url.scheme()
            )));
        }

        // Accept both `vireo://connect/482-910-374` and `vireo://482-910-374`.
        let raw_code = match url.host_str() {
            Some("connect") => url.path().trim_start_matches('/'),
            Some(host) if !host.is_empty() && url.path().trim_matches('/').is_empty() => host,
            _ => {
                return Err(ProtoError::InvalidLink(
                    "missing 9-digit device code in vireo:// link".to_string(),
                ));
            }
        };

        let code = DeviceCode::parse(raw_code).map_err(ProtoError::InvalidDeviceCode)?;
        let mut coord_url = None;
        let mut relay_url = None;
        for (k, v) in url.query_pairs() {
            match k.as_ref() {
                "coord" if !v.is_empty() => coord_url = Some(v.into_owned()),
                "relay" if !v.is_empty() => relay_url = Some(v.into_owned()),
                _ => {}
            }
        }

        Ok(Self {
            code,
            coord_url,
            relay_url,
        })
    }

    pub fn to_uri(&self) -> String {
        let mut url = Url::parse(&format!(
            "vireo://connect/{}",
            self.code.format_grouped()
        ))
        .expect("valid vireo URI");
        {
            let mut pairs = url.query_pairs_mut();
            if let Some(ref coord) = self.coord_url {
                pairs.append_pair("coord", coord);
            }
            if let Some(ref relay) = self.relay_url {
                pairs.append_pair("relay", relay);
            }
        }
        let s = url.to_string();
        s.trim_end_matches('?').to_string()
    }
}
