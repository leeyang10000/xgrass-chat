//! Control-channel messages (one WSS per active node, JSON text, <= 16 KiB).

use serde::{Deserialize, Serialize};

use crate::PROTOCOL;

/// Maximum UTF-8 byte length of one encoded control message.
pub const CONTROL_MAX_BYTES: usize = 16 * 1024;

/// Stable error / close code vocabulary. Servers and clients only ever emit
/// these enumerations; arbitrary local exception text never crosses the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    Offline,
    Revoked,
    Busy,
    OpenTimeout,
    UnsupportedProtocol,
    UpstreamFailed,
    Cancelled,
    Forbidden,
    BadRequest,
    TooLarge,
    Timeout,
    RateLimited,
    Banned,
    RemoteDenied,
    Internal,
    Rejected,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Offline => "offline",
            Self::Revoked => "revoked",
            Self::Busy => "busy",
            Self::OpenTimeout => "open_timeout",
            Self::UnsupportedProtocol => "unsupported_protocol",
            Self::UpstreamFailed => "upstream_failed",
            Self::Cancelled => "cancelled",
            Self::Forbidden => "forbidden",
            Self::BadRequest => "bad_request",
            Self::TooLarge => "too_large",
            Self::Timeout => "timeout",
            Self::RateLimited => "rate_limited",
            Self::Banned => "banned",
            Self::RemoteDenied => "remote_denied",
            Self::Internal => "internal",
            Self::Rejected => "rejected",
        }
    }
}

impl std::fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Deterministic WebSocket close codes for protocol violations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseCode {
    /// Normal closure / host shut down locally.
    Normal = 1000,
    /// Client is going away.
    GoingAway = 1001,
    /// Text/binary frame is not valid for the negotiated phase.
    ProtocolError = 1002,
    /// Unsupported payload type.
    UnsupportedData = 1003,
    /// Message exceeded the negotiated size limit.
    MessageTooBig = 1009,
    /// Endpoint policy rejection (for example revoked credential).
    PolicyViolation = 1008,
    /// Heartbeat / handshake timeout.
    Timeout = 4000,
    /// Message arrived out of order or did not match the active session.
    OutOfOrder = 4001,
    /// Control message exceeded 16 KiB.
    ControlTooLarge = 4002,
    /// Unsupported protocol version or subprotocol.
    UnsupportedProtocol = 4003,
}

/// Host capability declaration sent in `hello`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct HelloCapabilities {
    #[serde(default)]
    pub http: bool,
    #[serde(default)]
    pub sse: bool,
    #[serde(default)]
    pub apps: bool,
    #[serde(default)]
    pub apps_ws: bool,
    #[serde(default)]
    pub attachments: bool,
}

/// The only request kinds that may open a data channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    Check,
    Http,
    AppWs,
}

impl RequestKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Http => "http",
            Self::AppWs => "app_ws",
        }
    }
}

/// Control-channel message. Host -> Server: hello, ready, checked, reject,
/// cancel, close. Server -> Host: welcome, active, check, open, cancel, close.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ControlMessage {
    Hello {
        protocol: String,
        policy_epoch: u64,
        capabilities: HelloCapabilities,
    },
    Welcome {
        session_id: String,
        generation: u64,
        policy_epoch: u64,
        public_origin: String,
        heartbeat_ms: u64,
        timeout_ms: u64,
    },
    Ready {},
    Check {
        nonce: String,
    },
    Checked {
        nonce: String,
    },
    Active {},
    Open {
        request_id: String,
        kind: RequestKind,
        grant: String,
        deadline_ms: u64,
    },
    Reject {
        request_id: String,
        code: ErrorCode,
    },
    Cancel {
        request_id: String,
    },
    Close {
        code: ErrorCode,
    },
}

impl ControlMessage {
    pub fn validate(&self) -> Result<(), ErrorCode> {
        match self {
            Self::Hello {
                protocol,
                capabilities,
                ..
            } => {
                if protocol != PROTOCOL {
                    return Err(ErrorCode::UnsupportedProtocol);
                }
                if !capabilities.http && !capabilities.apps_ws && !capabilities.sse {
                    return Err(ErrorCode::BadRequest);
                }
                Ok(())
            }
            Self::Welcome {
                session_id,
                generation,
                public_origin,
                heartbeat_ms,
                timeout_ms,
                ..
            } => {
                if session_id.is_empty()
                    || session_id.len() > 128
                    || *generation == 0
                    || *heartbeat_ms < 1000
                    || *timeout_ms <= *heartbeat_ms
                    || *timeout_ms > 120_000
                    || !public_origin.starts_with("https://")
                {
                    return Err(ErrorCode::BadRequest);
                }
                Ok(())
            }
            Self::Check { nonce } | Self::Checked { nonce } => validate_nonce(nonce),
            Self::Open {
                request_id,
                kind,
                grant,
                deadline_ms,
            } => {
                if *kind == RequestKind::Check {
                    return Err(ErrorCode::BadRequest);
                }
                if !valid_request_id(request_id)
                    || !valid_grant(grant)
                    || *deadline_ms == 0
                    || *deadline_ms > 60_000
                {
                    return Err(ErrorCode::BadRequest);
                }
                Ok(())
            }
            Self::Reject { request_id, .. } | Self::Cancel { request_id } => {
                if valid_request_id(request_id) {
                    Ok(())
                } else {
                    Err(ErrorCode::BadRequest)
                }
            }
            Self::Close { .. } | Self::Ready {} | Self::Active {} => Ok(()),
        }
    }

    pub fn encode(&self) -> Result<String, ErrorCode> {
        self.validate()?;
        let text = serde_json::to_string(self).map_err(|_| ErrorCode::BadRequest)?;
        if text.len() > CONTROL_MAX_BYTES {
            return Err(ErrorCode::TooLarge);
        }
        Ok(text)
    }

    pub fn decode(text: &str) -> Result<Self, ErrorCode> {
        if text.len() > CONTROL_MAX_BYTES {
            return Err(ErrorCode::TooLarge);
        }
        let message: Self =
            serde_json::from_str(text).map_err(|_| ErrorCode::UnsupportedProtocol)?;
        message.validate()?;
        Ok(message)
    }

    pub fn close_code_for(error: ErrorCode) -> CloseCode {
        match error {
            ErrorCode::TooLarge => CloseCode::ControlTooLarge,
            ErrorCode::UnsupportedProtocol => CloseCode::UnsupportedProtocol,
            ErrorCode::Revoked | ErrorCode::Banned | ErrorCode::RemoteDenied => {
                CloseCode::PolicyViolation
            }
            ErrorCode::Timeout | ErrorCode::OpenTimeout => CloseCode::Timeout,
            ErrorCode::Cancelled | ErrorCode::Offline => CloseCode::Normal,
            _ => CloseCode::OutOfOrder,
        }
    }
}

pub fn validate_nonce(nonce: &str) -> Result<(), ErrorCode> {
    if nonce.len() < 16
        || nonce.len() > 128
        || !nonce
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return Err(ErrorCode::BadRequest);
    }
    Ok(())
}

pub fn valid_request_id(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

pub fn valid_grant(grant: &str) -> bool {
    (32..=128).contains(&grant.len())
        && grant
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hello() -> ControlMessage {
        ControlMessage::Hello {
            protocol: PROTOCOL.to_string(),
            policy_epoch: 3,
            capabilities: HelloCapabilities {
                http: true,
                sse: true,
                apps: true,
                apps_ws: true,
                attachments: true,
            },
        }
    }

    #[test]
    fn control_messages_round_trip() {
        let text = hello().encode().unwrap();
        assert!(text.contains("\"type\":\"hello\""));
        assert!(text.contains("\"protocol\":\"xgrass_relay_v1\""));
        assert_eq!(ControlMessage::decode(&text).unwrap(), hello());

        let open = ControlMessage::Open {
            request_id: "req_0123456789abcdef".into(),
            kind: RequestKind::Http,
            grant: "g".repeat(43),
            deadline_ms: 10_000,
        };
        assert_eq!(
            ControlMessage::decode(&open.encode().unwrap()).unwrap(),
            open
        );
    }

    #[test]
    fn control_rejects_unknown_version_oversize_and_unknown_type() {
        let bad_version = ControlMessage::Hello {
            protocol: "frp_http_v1".into(),
            policy_epoch: 0,
            capabilities: HelloCapabilities {
                http: true,
                ..Default::default()
            },
        };
        assert_eq!(
            bad_version.encode().unwrap_err(),
            ErrorCode::UnsupportedProtocol
        );
        assert_eq!(
            ControlMessage::decode(r#"{"type":"mystery"}"#).unwrap_err(),
            ErrorCode::UnsupportedProtocol
        );
        let huge = format!(
            r#"{{"type":"check","nonce":"{}"}}"#,
            "a".repeat(CONTROL_MAX_BYTES)
        );
        assert_eq!(
            ControlMessage::decode(&huge).unwrap_err(),
            ErrorCode::TooLarge
        );
        // Check messages are never valid `open` kinds.
        let open_check = ControlMessage::Open {
            request_id: "req_0123456789abcdef".into(),
            kind: RequestKind::Check,
            grant: "g".repeat(43),
            deadline_ms: 10_000,
        };
        assert_eq!(open_check.encode().unwrap_err(), ErrorCode::BadRequest);
    }

    #[test]
    fn nonce_and_grant_validation_reject_weak_values() {
        assert!(validate_nonce("short").is_err());
        assert!(validate_nonce("abcdefghijklmnop").is_ok());
        assert!(!valid_grant("too-short"));
        assert!(valid_grant(&"a".repeat(43)));
        assert!(!valid_grant("bad/grant"));
    }
}
