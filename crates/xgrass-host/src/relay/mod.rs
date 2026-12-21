//! Outbound Host control/data WSS client and request dispatcher (native
//! application-layer relay).

pub mod client;
pub mod dispatch;
pub mod manager;

pub use manager::{RelayManager, RelayStatusView, ServerRelayInfo};
