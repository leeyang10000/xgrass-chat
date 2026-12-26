//! Optional single-path WebRTC encoder for the built-in Browser preview.
//!
//! Direct media lives on the Docker Linux node. Signaling reuses the already
//! authenticated `/browser/stream` WebSocket. Default builds (desktop, native
//! Harness, Server) stay JPEG-only: the GStreamer pipeline is compiled only
//! with `--features browser-webrtc` on Linux.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
use std::sync::OnceLock;
#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
use std::time::Duration;
use std::time::Instant;

#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
use gstreamer as gst;
#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
use serde_json::json;
use serde_json::Value;
use tokio::sync::mpsc;
use xgrass_app::AppError;

pub const WEBRTC_CAPABILITY: &str = "webrtc-v1";
pub const BINARY_JPEG_CAPABILITY: &str = "binary-jpeg-v1";
pub const VISIBILITY_CAPABILITY: &str = "visibility-v1";
pub const RTC_UNSUPPORTED: &str = "RTC_UNSUPPORTED";
pub const RTC_BUSY: &str = "RTC_BUSY";
#[allow(dead_code)]
pub const RTC_FAILED: &str = "RTC_FAILED";

const DEFAULT_WIDTH: i32 = 1280;
const DEFAULT_HEIGHT: i32 = 720;
const DEFAULT_FPS: i32 = 20;
const DEFAULT_BITRATE: i32 = 1_200_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebrtcMode {
    Off,
    Auto,
}

impl WebrtcMode {
    pub fn from_env() -> Self {
        match std::env::var("XGRASS_BROWSER_WEBRTC")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "auto" => Self::Auto,
            _ => Self::Off,
        }
    }

    pub fn enabled(self) -> bool {
        matches!(self, Self::Auto)
    }
}

/// STUN URLs are administrator-configured only. Empty, TURN, or credentialed
/// values are ignored so a page cannot point the node at an arbitrary server.
#[cfg_attr(
    not(all(feature = "browser-webrtc", target_os = "linux")),
    allow(dead_code)
)]
pub fn stun_url_from_env() -> Option<String> {
    normalize_stun_url(&std::env::var("XGRASS_BROWSER_STUN_URL").unwrap_or_default())
}

pub fn normalize_stun_url(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let (secure, rest) = if let Some(rest) = raw.strip_prefix("stuns:") {
        (true, rest)
    } else if let Some(rest) = raw.strip_prefix("stun:") {
        (false, rest)
    } else {
        return None;
    };
    let rest = rest.trim_start_matches('/');
    if rest.is_empty() || rest.contains('@') || rest.contains(' ') || rest.contains('\\') {
        return None;
    }
    let host = rest
        .split(['?', '#', '/'])
        .next()
        .unwrap_or_default()
        .trim();
    if host.is_empty() || host.starts_with('[') && !host.contains(']') {
        return None;
    }
    let scheme = if secure { "stuns" } else { "stun" };
    Some(format!("{scheme}://{host}"))
}

pub fn encoder_available() -> bool {
    #[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
    {
        static AVAIL: OnceLock<bool> = OnceLock::new();
        *AVAIL.get_or_init(gst_plugins_available)
    }
    #[cfg(not(all(feature = "browser-webrtc", target_os = "linux")))]
    {
        false
    }
}

pub fn advertised_capabilities() -> Vec<String> {
    advertised_capabilities_for(WebrtcMode::from_env(), encoder_available())
}

pub fn advertised_capabilities_for(mode: WebrtcMode, available: bool) -> Vec<String> {
    let mut caps = vec![
        BINARY_JPEG_CAPABILITY.to_string(),
        VISIBILITY_CAPABILITY.to_string(),
    ];
    if mode.enabled() && available {
        caps.push(WEBRTC_CAPABILITY.to_string());
    }
    caps
}

/// One encoder lease per node. A second independent connection cannot steal
/// the active session; the same stream may renegotiate and replace its rtcId.
#[derive(Default)]
pub struct RtcRegistry {
    inner: Mutex<RtcRegistryInner>,
}

#[derive(Default)]
struct RtcRegistryInner {
    holder: Option<RtcHolder>,
}

#[derive(Clone, Debug)]
struct RtcHolder {
    stream_id: u64,
    rtc_id: String,
}

impl RtcRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn try_acquire(&self, stream_id: u64, rtc_id: String) -> Result<(), AppError> {
        let mut inner = self.inner.lock().expect("rtc registry");
        if let Some(holder) = inner.holder.as_ref() {
            if holder.stream_id != stream_id {
                return Err(AppError::new(
                    RTC_BUSY,
                    "the node encoder is already leased by another browser stream",
                ));
            }
        }
        inner.holder = Some(RtcHolder { stream_id, rtc_id });
        Ok(())
    }

    pub fn matches(&self, stream_id: u64, rtc_id: &str) -> bool {
        self.inner
            .lock()
            .expect("rtc registry")
            .holder
            .as_ref()
            .is_some_and(|holder| holder.stream_id == stream_id && holder.rtc_id == rtc_id)
    }

    pub fn release(&self, stream_id: u64, rtc_id: Option<&str>) -> bool {
        let mut inner = self.inner.lock().expect("rtc registry");
        let Some(holder) = inner.holder.as_ref() else {
            return false;
        };
        if holder.stream_id != stream_id {
            return false;
        }
        if let Some(rtc_id) = rtc_id {
            if holder.rtc_id != rtc_id {
                return false;
            }
        }
        inner.holder = None;
        true
    }

    pub fn holder_rtc_id(&self, stream_id: u64) -> Option<String> {
        self.inner
            .lock()
            .expect("rtc registry")
            .holder
            .as_ref()
            .and_then(|holder| (holder.stream_id == stream_id).then(|| holder.rtc_id.clone()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderTier {
    Hd,
    Sd,
    Low,
}

impl EncoderTier {
    fn width(self) -> i32 {
        match self {
            Self::Hd => DEFAULT_WIDTH,
            Self::Sd => 960,
            Self::Low => 960,
        }
    }

    fn height(self) -> i32 {
        match self {
            Self::Hd => DEFAULT_HEIGHT,
            Self::Sd => 540,
            Self::Low => 540,
        }
    }

    fn fps(self) -> i32 {
        match self {
            Self::Hd | Self::Sd => DEFAULT_FPS,
            Self::Low => 12,
        }
    }

    fn bitrate(self) -> i32 {
        match self {
            Self::Hd => DEFAULT_BITRATE,
            Self::Sd => 700_000,
            Self::Low => 400_000,
        }
    }
}

/// Live encoder bound to one `rtcId`. Without the Linux GStreamer feature this
/// type still exists so signaling can fail closed with `RTC_UNSUPPORTED`.
pub struct RtcSession {
    #[allow(dead_code)]
    pub rtc_id: String,
    #[allow(dead_code)]
    pub tab_id: String,
    pub seq: u64,
    started: Instant,
    presented: AtomicBool,
    frames_pushed: AtomicU64,
    #[allow(dead_code)]
    last_push_ns: AtomicU64,
    #[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
    gst: Option<GstRtc>,
}

impl RtcSession {
    pub fn negotiate(
        rtc_id: String,
        offer_sdp: &str,
        tab_id: &str,
        seq: u64,
        ice_tx: mpsc::Sender<Value>,
    ) -> Result<(Self, String), AppError> {
        if !WebrtcMode::from_env().enabled() || !encoder_available() {
            return Err(AppError::new(
                RTC_UNSUPPORTED,
                "WebRTC direct preview is not available on this node",
            ));
        }
        #[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
        {
            let gst = GstRtc::start(offer_sdp, &rtc_id, ice_tx)?;
            let answer = gst.answer_sdp.clone();
            Ok((
                Self {
                    rtc_id,
                    tab_id: tab_id.to_string(),
                    seq,
                    started: Instant::now(),
                    presented: AtomicBool::new(false),
                    frames_pushed: AtomicU64::new(0),
                    last_push_ns: AtomicU64::new(0),
                    gst: Some(gst),
                },
                answer,
            ))
        }
        #[cfg(not(all(feature = "browser-webrtc", target_os = "linux")))]
        {
            let _ = (offer_sdp, ice_tx, rtc_id, tab_id, seq);
            Err(AppError::new(
                RTC_UNSUPPORTED,
                "WebRTC direct preview is not available on this node",
            ))
        }
    }

    pub fn add_ice(&self, candidate: &str, sdp_m_line_index: u32) {
        #[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
        if let Some(gst) = self.gst.as_ref() {
            gst.add_ice(candidate, sdp_m_line_index);
        }
        #[cfg(not(all(feature = "browser-webrtc", target_os = "linux")))]
        {
            let _ = (candidate, sdp_m_line_index);
        }
    }

    pub fn push_jpeg(&self, jpeg: &[u8]) {
        if jpeg.len() < 2 || jpeg[0] != 0xff || jpeg[1] != 0xd8 {
            return;
        }
        let pts = self.started.elapsed();
        #[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
        if let Some(gst) = self.gst.as_ref() {
            gst.push_jpeg(jpeg, pts);
        }
        #[cfg(not(all(feature = "browser-webrtc", target_os = "linux")))]
        {
            let _ = pts;
        }
        self.frames_pushed.fetch_add(1, Ordering::Relaxed);
        self.last_push_ns.store(
            pts.as_nanos().min(u128::from(u64::MAX)) as u64,
            Ordering::Relaxed,
        );
    }

    pub fn request_keyframe(&self) {
        #[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
        if let Some(gst) = self.gst.as_ref() {
            gst.request_keyframe();
        }
    }

    pub fn mark_presented(&self) {
        self.presented.store(true, Ordering::Relaxed);
        self.request_keyframe();
    }

    #[allow(dead_code)]
    pub fn is_presented(&self) -> bool {
        self.presented.load(Ordering::Relaxed)
    }

    #[allow(dead_code)]
    pub fn frames_pushed(&self) -> u64 {
        self.frames_pushed.load(Ordering::Relaxed)
    }

    #[allow(dead_code)]
    pub fn set_tier(&self, tier: EncoderTier) {
        #[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
        if let Some(gst) = self.gst.as_ref() {
            gst.set_tier(tier);
        }
        #[cfg(not(all(feature = "browser-webrtc", target_os = "linux")))]
        {
            let _ = tier;
        }
    }

    pub fn stop(&self) {
        #[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
        if let Some(gst) = self.gst.as_ref() {
            gst.stop();
        }
    }
}

impl Drop for RtcSession {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
fn gst_plugins_available() -> bool {
    if gst::init().is_err() {
        return false;
    }
    ensure_glib_loop();
    const NEEDED: &[&str] = &[
        "webrtcbin",
        "appsrc",
        "jpegdec",
        "videoconvert",
        "videoscale",
        "capsfilter",
        "vp8enc",
        "rtpvp8pay",
    ];
    NEEDED
        .iter()
        .all(|name| gst::ElementFactory::find(name).is_some())
}

#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
fn ensure_glib_loop() {
    static START: std::sync::Once = std::sync::Once::new();
    START.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("browser-rtc-glib".into())
            .spawn(|| {
                let ctx = glib::MainContext::default();
                let _guard = ctx.acquire();
                glib::MainLoop::new(Some(&ctx), false).run();
            });
    });
}

#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
struct GstRtc {
    pipeline: gst::Pipeline,
    appsrc: Mutex<gstreamer_app::AppSrc>,
    webrtc: gst::Element,
    encoder: gst::Element,
    outcaps: gst::Element,
    answer_sdp: String,
}

#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
impl GstRtc {
    fn start(offer_sdp: &str, rtc_id: &str, ice_tx: mpsc::Sender<Value>) -> Result<Self, AppError> {
        gst::init().map_err(|error| {
            AppError::new(RTC_FAILED, format!("gstreamer init failed: {error}"))
        })?;
        ensure_glib_loop();
        use gstreamer::prelude::*;
        let pipeline = gst::parse::launch(
            "appsrc name=src is-live=true format=time block=false max-buffers=1 \
             ! jpegdec \
             ! videoconvert \
             ! videoscale add-borders=true \
             ! capsfilter name=outcaps \
             ! vp8enc name=encoder deadline=1 cpu-used=8 lag-in-frames=0 keyframe-max-dist=40 \
             ! rtpvp8pay pt=96 picture-id-mode=15-bit \
             ! webrtcbin name=sendrecv bundle-policy=max-bundle",
        )
        .map_err(|error| AppError::new(RTC_FAILED, format!("webrtc pipeline: {error}")))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| AppError::new(RTC_FAILED, "webrtc pipeline is not a gst pipeline"))?;
        let appsrc = pipeline
            .by_name("src")
            .ok_or_else(|| AppError::new(RTC_FAILED, "webrtc appsrc missing"))?
            .downcast::<gstreamer_app::AppSrc>()
            .map_err(|_| AppError::new(RTC_FAILED, "webrtc appsrc type"))?;
        appsrc.set_format(gst::Format::Time);
        appsrc.set_is_live(true);
        appsrc.set_block(false);
        appsrc.set_property("max-buffers", 1u32);
        appsrc.set_property_from_str("leaky-type", "downstream");
        appsrc.set_caps(Some(&gst::Caps::builder("image/jpeg").build()));
        let encoder = pipeline
            .by_name("encoder")
            .ok_or_else(|| AppError::new(RTC_FAILED, "vp8enc missing"))?;
        encoder.set_property("target-bitrate", DEFAULT_BITRATE);
        let outcaps = pipeline
            .by_name("outcaps")
            .ok_or_else(|| AppError::new(RTC_FAILED, "capsfilter missing"))?;
        outcaps.set_property(
            "caps",
            gst::Caps::builder("video/x-raw")
                .field("format", "I420")
                .field("width", DEFAULT_WIDTH)
                .field("height", DEFAULT_HEIGHT)
                .field("framerate", gst::Fraction::new(DEFAULT_FPS, 1))
                .build(),
        );
        let webrtc = pipeline
            .by_name("sendrecv")
            .ok_or_else(|| AppError::new(RTC_FAILED, "webrtcbin missing"))?;
        if let Some(stun) = stun_url_from_env() {
            webrtc.set_property_from_str("stun-server", &stun);
        }
        let rtc_id_owned = rtc_id.to_string();
        let ice_out = ice_tx.clone();
        webrtc.connect("on-ice-candidate", false, move |values| {
            let mline = values.get(1).and_then(|v| v.get::<u32>().ok()).unwrap_or(0);
            let candidate = values
                .get(2)
                .and_then(|v| v.get::<String>().ok())
                .unwrap_or_default();
            if candidate.is_empty() {
                return None;
            }
            let _ = ice_out.try_send(json!({
                "type": "rtcIce",
                "rtcId": rtc_id_owned,
                "candidate": {
                    "candidate": candidate,
                    "sdpMLineIndex": mline,
                }
            }));
            None
        });
        pipeline
            .set_state(gst::State::Playing)
            .map_err(|error| AppError::new(RTC_FAILED, format!("webrtc play: {error}")))?;
        let answer = create_answer(&webrtc, offer_sdp)?;
        Ok(Self {
            pipeline,
            appsrc: Mutex::new(appsrc),
            webrtc,
            encoder,
            outcaps,
            answer_sdp: answer,
        })
    }

    fn add_ice(&self, candidate: &str, sdp_m_line_index: u32) {
        use gstreamer::prelude::*;
        if candidate.is_empty() {
            return;
        }
        let candidate = candidate.to_string();
        let _ = self
            .webrtc
            .emit_by_name::<()>("add-ice-candidate", &[&sdp_m_line_index, &candidate]);
    }

    fn push_jpeg(&self, jpeg: &[u8], pts: Duration) {
        use gstreamer::prelude::*;
        let Ok(appsrc) = self.appsrc.lock() else {
            return;
        };
        let mut buffer = gst::Buffer::from_mut_slice(jpeg.to_vec());
        if let Some(buffer) = buffer.get_mut() {
            buffer.set_pts(gst::ClockTime::from_nseconds(
                u64::try_from(pts.as_nanos()).unwrap_or(u64::MAX),
            ));
            buffer.set_duration(gst::ClockTime::from_mseconds(50));
        }
        let _ = appsrc.push_buffer(buffer);
    }

    fn request_keyframe(&self) {
        use gstreamer::prelude::*;
        let event = gst::event::CustomUpstream::new(
            gst::Structure::builder("GstForceKeyUnit")
                .field("all-headers", true)
                .build(),
        );
        let _ = self.encoder.send_event(event);
    }

    fn set_tier(&self, tier: EncoderTier) {
        use gstreamer::prelude::*;
        self.outcaps.set_property(
            "caps",
            gst::Caps::builder("video/x-raw")
                .field("format", "I420")
                .field("width", tier.width())
                .field("height", tier.height())
                .field("framerate", gst::Fraction::new(tier.fps(), 1))
                .build(),
        );
        self.encoder.set_property("target-bitrate", tier.bitrate());
    }

    fn stop(&self) {
        use gstreamer::prelude::*;
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
fn create_answer(webrtc: &gst::Element, offer_sdp: &str) -> Result<String, AppError> {
    use gstreamer::prelude::*;
    let sdp = gstreamer_sdp::SDPMessage::parse_buffer(offer_sdp.as_bytes())
        .map_err(|_| AppError::new(RTC_FAILED, "client offer is not valid SDP"))?;
    let offer = gstreamer_webrtc::WebRTCSessionDescription::new(
        gstreamer_webrtc::WebRTCSDPType::Offer,
        sdp,
    );
    wait_promise(webrtc, "set-remote-description", &offer, None)?;
    let reply = wait_create_answer(webrtc)?;
    let answer = reply
        .get::<gstreamer_webrtc::WebRTCSessionDescription>("answer")
        .map_err(|_| AppError::new(RTC_FAILED, "webrtcbin did not return an answer"))?;
    let promise = gst::Promise::new();
    let _ = webrtc.emit_by_name::<()>("set-local-description", &[&answer, &promise]);
    let _ = promise.wait();
    answer
        .sdp()
        .as_text()
        .map_err(|_| AppError::new(RTC_FAILED, "webrtc answer SDP is not text"))
}

#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
fn wait_promise(
    webrtc: &gst::Element,
    method: &str,
    desc: &gstreamer_webrtc::WebRTCSessionDescription,
    extra: Option<&gst::Structure>,
) -> Result<(), AppError> {
    use gstreamer::prelude::*;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let promise = gst::Promise::with_change_func(move |reply| {
        let _ = tx.send(reply.map(|value| value.map(|s| s.to_owned())));
    });
    if extra.is_some() {
        let _ = webrtc.emit_by_name::<()>(method, &[desc, &promise]);
    } else {
        let _ = webrtc.emit_by_name::<()>(method, &[desc, &promise]);
    }
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(_)) => Ok(()),
        Ok(Err(_)) => Err(AppError::new(RTC_FAILED, format!("{method} failed"))),
        Err(_) => Err(AppError::new(RTC_FAILED, format!("{method} timed out"))),
    }
}

#[cfg(all(feature = "browser-webrtc", target_os = "linux"))]
fn wait_create_answer(webrtc: &gst::Element) -> Result<gst::Structure, AppError> {
    use gstreamer::prelude::*;
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    let promise = gst::Promise::with_change_func(move |reply| {
        let _ = tx.send(reply.map(|value| value.map(|s| s.to_owned())));
    });
    let options = gst::Structure::new_empty("options");
    let _ = webrtc.emit_by_name::<()>("create-answer", &[&options, &promise]);
    match rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(Some(structure))) => Ok(structure),
        Ok(Ok(None)) => Err(AppError::new(RTC_FAILED, "create-answer returned empty")),
        Ok(Err(_)) => Err(AppError::new(RTC_FAILED, "create-answer failed")),
        Err(_) => Err(AppError::new(RTC_FAILED, "create-answer timed out")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stun_url_accepts_stun_only_and_rejects_credentials() {
        assert_eq!(
            normalize_stun_url("stun:stun.example.test:3478"),
            Some("stun://stun.example.test:3478".into())
        );
        assert_eq!(
            normalize_stun_url("stuns://stun.example.test:5349"),
            Some("stuns://stun.example.test:5349".into())
        );
        assert!(normalize_stun_url("").is_none());
        assert!(normalize_stun_url("turn:turn.example.test:3478").is_none());
        assert!(normalize_stun_url("stun:user:pass@stun.example.test").is_none());
        assert!(normalize_stun_url("https://stun.example.test").is_none());
    }

    #[test]
    fn webrtc_capability_requires_auto_and_available_encoder() {
        let off = advertised_capabilities_for(WebrtcMode::Off, true);
        assert!(off.iter().any(|cap| cap == BINARY_JPEG_CAPABILITY));
        assert!(!off.iter().any(|cap| cap == WEBRTC_CAPABILITY));
        let auto_missing = advertised_capabilities_for(WebrtcMode::Auto, false);
        assert!(!auto_missing.iter().any(|cap| cap == WEBRTC_CAPABILITY));
        let auto = advertised_capabilities_for(WebrtcMode::Auto, true);
        assert!(auto.iter().any(|cap| cap == WEBRTC_CAPABILITY));
        assert!(auto.iter().any(|cap| cap == VISIBILITY_CAPABILITY));
    }

    #[test]
    fn encoder_lease_is_exclusive_and_same_stream_may_renegotiate() {
        let registry = RtcRegistry::new();
        registry
            .try_acquire(1, "rtc-a".into())
            .expect("first lease");
        let busy = registry.try_acquire(2, "rtc-b".into()).unwrap_err();
        assert_eq!(busy.code, RTC_BUSY);
        registry
            .try_acquire(1, "rtc-c".into())
            .expect("renegotiate");
        assert!(registry.matches(1, "rtc-c"));
        assert!(!registry.matches(1, "rtc-a"));
        assert!(!registry.release(2, Some("rtc-c")));
        assert!(registry.release(1, Some("rtc-c")));
        registry
            .try_acquire(2, "rtc-d".into())
            .expect("after release");
        assert!(registry.release(2, None));
        assert!(registry.holder_rtc_id(1).is_none());
    }

    #[test]
    fn encoder_tiers_keep_aspect_and_lower_bitrate() {
        assert_eq!(EncoderTier::Hd.width(), 1280);
        assert_eq!(EncoderTier::Sd.height(), 540);
        assert!(EncoderTier::Low.fps() < EncoderTier::Hd.fps());
        assert!(EncoderTier::Low.bitrate() < EncoderTier::Sd.bitrate());
    }

    #[test]
    fn default_build_does_not_claim_webrtc_without_plugins() {
        assert!(!encoder_available() || cfg!(all(feature = "browser-webrtc", target_os = "linux")));
        if !encoder_available() {
            let caps = advertised_capabilities_for(WebrtcMode::Auto, encoder_available());
            assert!(!caps.iter().any(|cap| cap == WEBRTC_CAPABILITY));
        }
    }
}
