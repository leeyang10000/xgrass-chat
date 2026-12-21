//! Data-channel protocol: structured single business request/response over an
//! independent WSS connection. Binary HTTP body chunks are sent raw, never
//! base64; head JSON carries ordered header pairs to preserve repeats such as
//! multiple `Set-Cookie`.

use serde::{Deserialize, Serialize};

use crate::control::{valid_request_id, ErrorCode};
use crate::limits::{HEAD_MAX_BYTES, HTTP_CHUNK_MAX, URI_MAX_BYTES, WS_MESSAGE_MAX};

pub const STATUS_MIN: u16 = 100;
pub const RESPONSE_STATUS_MAX: u16 = 599;

/// Ordered name/value pairs. Repeated names (for example `set-cookie`) are
/// preserved as separate entries in arrival order.
pub type HeaderPairs = Vec<(String, String)>;

/// JSON text messages on a data connection (before body chunks / typed WS
/// frames). The `type` tag is lowercase snake_case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DataMessage {
    RequestHead {
        request_id: String,
        method: String,
        path_and_query: String,
        headers: HeaderPairs,
    },
    RequestEnd {
        request_id: String,
    },
    ResponseHead {
        request_id: String,
        status: u16,
        headers: HeaderPairs,
    },
    ResponseEnd {
        request_id: String,
    },
    /// App WebSocket pre-upgrade request. Only allow-listed headers and cookie
    /// pairs are carried; the Host performs the real upgrade upstream.
    WsOpen {
        request_id: String,
        path_and_query: String,
        origin: Option<String>,
        cookie: Option<String>,
        protocols: Vec<String>,
    },
    WsAccept {
        request_id: String,
        subprotocol: Option<String>,
    },
    WsReject {
        request_id: String,
        code: ErrorCode,
    },
    Cancel {
        request_id: String,
    },
    Error {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
        code: ErrorCode,
    },
}

impl DataMessage {
    pub fn validate(&self) -> Result<(), ErrorCode> {
        match self {
            Self::RequestHead {
                request_id,
                method,
                path_and_query,
                headers,
            } => {
                validate_request_id(request_id)?;
                validate_method(method)?;
                validate_path_and_query(path_and_query)?;
                validate_headers(headers)?;
                Ok(())
            }
            Self::RequestEnd { request_id }
            | Self::ResponseEnd { request_id }
            | Self::Cancel { request_id } => validate_request_id(request_id),
            Self::ResponseHead {
                request_id,
                status,
                headers,
            } => {
                validate_request_id(request_id)?;
                // HTTP data channels must never advertise a 101 switching
                // protocol; Apps WS upgrades use the dedicated ws_* messages.
                if !(STATUS_MIN..=RESPONSE_STATUS_MAX).contains(status) || *status == 101 {
                    return Err(ErrorCode::BadRequest);
                }
                validate_headers(headers)
            }
            Self::WsOpen {
                request_id,
                path_and_query,
                origin,
                cookie,
                protocols,
            } => {
                validate_request_id(request_id)?;
                validate_path_and_query(path_and_query)?;
                if let Some(origin) = origin {
                    if origin.len() > 512 || origin.chars().any(|c| c.is_control()) {
                        return Err(ErrorCode::BadRequest);
                    }
                }
                if let Some(cookie) = cookie {
                    if cookie.len() > 8192 || cookie.chars().any(|c| c.is_control()) {
                        return Err(ErrorCode::BadRequest);
                    }
                }
                if protocols.len() > 16
                    || protocols.iter().any(|item| {
                        item.is_empty()
                            || item.len() > 128
                            || !item
                                .bytes()
                                .all(|b| b.is_ascii_graphic() && !matches!(b, b',' | b' '))
                    })
                {
                    return Err(ErrorCode::BadRequest);
                }
                Ok(())
            }
            Self::WsAccept {
                request_id,
                subprotocol,
            } => {
                validate_request_id(request_id)?;
                if let Some(protocol) = subprotocol {
                    if protocol.is_empty() || protocol.len() > 128 {
                        return Err(ErrorCode::BadRequest);
                    }
                }
                Ok(())
            }
            Self::WsReject { request_id, .. } => validate_request_id(request_id),
            Self::Error { request_id, .. } => match request_id {
                Some(id) => validate_request_id(id),
                None => Ok(()),
            },
        }
    }

    pub fn encode(&self) -> Result<String, ErrorCode> {
        self.validate()?;
        let text = serde_json::to_string(self).map_err(|_| ErrorCode::BadRequest)?;
        if text.len() > HEAD_MAX_BYTES {
            return Err(ErrorCode::TooLarge);
        }
        Ok(text)
    }

    pub fn decode(text: &str) -> Result<Self, ErrorCode> {
        if text.len() > HEAD_MAX_BYTES {
            return Err(ErrorCode::TooLarge);
        }
        let message: Self = serde_json::from_str(text).map_err(|_| ErrorCode::BadRequest)?;
        message.validate()?;
        Ok(message)
    }
}

pub fn validate_request_id(id: &str) -> Result<(), ErrorCode> {
    if valid_request_id(id) {
        Ok(())
    } else {
        Err(ErrorCode::BadRequest)
    }
}

pub fn validate_method(method: &str) -> Result<(), ErrorCode> {
    if matches!(
        method,
        "GET" | "HEAD" | "POST" | "OPTIONS" | "PUT" | "PATCH" | "DELETE"
    ) {
        Ok(())
    } else {
        Err(ErrorCode::BadRequest)
    }
}

pub fn validate_path_and_query(target: &str) -> Result<(), ErrorCode> {
    if target.len() > URI_MAX_BYTES
        || !target.starts_with('/')
        || target.starts_with("//")
        || target
            .bytes()
            .any(|byte| byte <= 0x20 || byte == 0x7f || byte == b'\\' || byte == b'#')
        || target.contains("://")
    {
        return Err(ErrorCode::BadRequest);
    }
    Ok(())
}

pub fn validate_headers(headers: &HeaderPairs) -> Result<(), ErrorCode> {
    let mut total = 0usize;
    for (name, value) in headers {
        if !valid_header_name(name)
            || value
                .bytes()
                .any(|byte| byte == b'\r' || byte == b'\n' || byte == 0)
        {
            return Err(ErrorCode::BadRequest);
        }
        if value.len() > 16 * 1024 {
            return Err(ErrorCode::TooLarge);
        }
        total = total.saturating_add(name.len()).saturating_add(value.len());
        if total > HEAD_MAX_BYTES {
            return Err(ErrorCode::TooLarge);
        }
    }
    Ok(())
}

pub fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_')
        })
}

/// Typed binary frames used after `ws_accept` for an Apps WebSocket. The first
/// byte is the kind tag; remaining bytes are the UTF-8 text / binary payload,
/// or a 2-byte big-endian close code plus optional UTF-8 reason for `Close`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsFrame {
    Text(String),
    Binary(Vec<u8>),
    Close { code: u16, reason: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WsFrameKind {
    Text = 0,
    Binary = 1,
    Close = 2,
}

impl WsFrame {
    pub fn encode(&self) -> Result<Vec<u8>, ErrorCode> {
        match self {
            Self::Text(text) => {
                if text.len() > WS_MESSAGE_MAX {
                    return Err(ErrorCode::TooLarge);
                }
                let mut out = Vec::with_capacity(1 + text.len());
                out.push(WsFrameKind::Text as u8);
                out.extend_from_slice(text.as_bytes());
                Ok(out)
            }
            Self::Binary(bytes) => {
                if bytes.len() > WS_MESSAGE_MAX {
                    return Err(ErrorCode::TooLarge);
                }
                let mut out = Vec::with_capacity(1 + bytes.len());
                out.push(WsFrameKind::Binary as u8);
                out.extend_from_slice(bytes);
                Ok(out)
            }
            Self::Close { code, reason } => {
                if reason.len() > 123 || reason.chars().any(|c| c.is_control()) {
                    return Err(ErrorCode::BadRequest);
                }
                let mut out = Vec::with_capacity(3 + reason.len());
                out.push(WsFrameKind::Close as u8);
                out.extend_from_slice(&code.to_be_bytes());
                out.extend_from_slice(reason.as_bytes());
                Ok(out)
            }
        }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ErrorCode> {
        let Some((&tag, payload)) = bytes.split_first() else {
            return Err(ErrorCode::BadRequest);
        };
        if payload.len() > WS_MESSAGE_MAX {
            return Err(ErrorCode::TooLarge);
        }
        match tag {
            tag if tag == WsFrameKind::Text as u8 => {
                let text = std::str::from_utf8(payload).map_err(|_| ErrorCode::BadRequest)?;
                Ok(Self::Text(text.to_string()))
            }
            tag if tag == WsFrameKind::Binary as u8 => Ok(Self::Binary(payload.to_vec())),
            tag if tag == WsFrameKind::Close as u8 => {
                if payload.len() < 2 {
                    return Err(ErrorCode::BadRequest);
                }
                let code = u16::from_be_bytes([payload[0], payload[1]]);
                let reason =
                    std::str::from_utf8(&payload[2..]).map_err(|_| ErrorCode::BadRequest)?;
                if reason.len() > 123 || reason.chars().any(|c| c.is_control()) {
                    return Err(ErrorCode::BadRequest);
                }
                Ok(Self::Close {
                    code,
                    reason: reason.to_string(),
                })
            }
            _ => Err(ErrorCode::BadRequest),
        }
    }
}

/// Validate one raw binary HTTP body chunk.
pub fn validate_body_chunk(bytes: &[u8]) -> Result<(), ErrorCode> {
    if bytes.len() > HTTP_CHUNK_MAX {
        Err(ErrorCode::TooLarge)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heads_round_trip_and_preserve_duplicate_headers() {
        let message = DataMessage::ResponseHead {
            request_id: "req_0123456789abcdef".into(),
            status: 200,
            headers: vec![
                ("set-cookie".into(), "a=1; Path=/apps/release/one".into()),
                ("set-cookie".into(), "b=2; Path=/apps/release/one".into()),
                ("content-type".into(), "text/event-stream".into()),
            ],
        };
        let text = message.encode().unwrap();
        assert_eq!(DataMessage::decode(&text).unwrap(), message);
        let reparsed: DataMessage = serde_json::from_str(&text).unwrap();
        match reparsed {
            DataMessage::ResponseHead { headers, .. } => {
                assert_eq!(headers.iter().filter(|(n, _)| n == "set-cookie").count(), 2);
            }
            _ => panic!("wrong message"),
        }
    }

    #[test]
    fn rejects_absolute_uri_bad_status_injection_and_oversize_heads() {
        let bad_target = DataMessage::RequestHead {
            request_id: "req_0123456789abcdef".into(),
            method: "GET".into(),
            path_and_query: "http://evil.example/api/meta".into(),
            headers: vec![],
        };
        assert!(bad_target.encode().is_err());

        let switching = DataMessage::ResponseHead {
            request_id: "req_0123456789abcdef".into(),
            status: 101,
            headers: vec![],
        };
        assert_eq!(switching.encode().unwrap_err(), ErrorCode::BadRequest);
        for status in [0, 99, 101, 600, 9999] {
            assert!(DataMessage::ResponseHead {
                request_id: "req_0123456789abcdef".into(),
                status,
                headers: vec![],
            }
            .encode()
            .is_err());
        }

        let injected = DataMessage::RequestHead {
            request_id: "req_0123456789abcdef".into(),
            method: "GET".into(),
            path_and_query: "/api/meta".into(),
            headers: vec![("x-test".into(), "ok\r\nx-evil: 1".into())],
        };
        assert!(injected.encode().is_err());

        let huge = DataMessage::RequestHead {
            request_id: "req_0123456789abcdef".into(),
            method: "GET".into(),
            path_and_query: "/api/meta".into(),
            headers: vec![("accept".into(), "a".repeat(HEAD_MAX_BYTES + 1))],
        };
        assert_eq!(huge.encode().unwrap_err(), ErrorCode::TooLarge);
    }

    #[test]
    fn ws_frames_encode_kinds_and_limits() {
        for frame in [
            WsFrame::Text("hello".into()),
            WsFrame::Binary(vec![0, 1, 255]),
            WsFrame::Close {
                code: 1000,
                reason: "done".into(),
            },
        ] {
            let bytes = frame.encode().unwrap();
            assert_eq!(WsFrame::decode(&bytes).unwrap(), frame);
        }
        assert_eq!(
            WsFrame::Text("x".repeat(WS_MESSAGE_MAX + 1))
                .encode()
                .unwrap_err(),
            ErrorCode::TooLarge
        );
        assert_eq!(WsFrame::decode(&[]).unwrap_err(), ErrorCode::BadRequest);
        assert_eq!(
            WsFrame::decode(&[3, 1, 2]).unwrap_err(),
            ErrorCode::BadRequest
        );
        assert_eq!(WsFrame::decode(&[2, 0]).unwrap_err(), ErrorCode::BadRequest);
    }

    #[test]
    fn body_chunk_limit_is_64_kib() {
        assert!(validate_body_chunk(&vec![0u8; HTTP_CHUNK_MAX]).is_ok());
        assert_eq!(
            validate_body_chunk(&vec![0u8; HTTP_CHUNK_MAX + 1]).unwrap_err(),
            ErrorCode::TooLarge
        );
    }
}
