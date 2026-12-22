//! Native Rust application-layer relay server (single-instance, in-memory
//! live state, MySQL only for authorization/domains/version/usage).

pub mod access;
pub mod config;
pub mod control;
pub mod ingress;
pub mod registry;
pub mod store;
pub mod stream;
pub mod usage;

pub use config::{RelayConfig, RelayRuntimePolicy};
pub use registry::RelayRegistry;
pub use usage::UsageMeter;

use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use crate::ServerState;

pub fn spawn_maintenance(state: ServerState, shutdown: CancellationToken) {
    // Expired pending grants / data connects.
    {
        let registry = state.relay.clone();
        let shutdown = shutdown.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(500)) => {}
                    _ = shutdown.cancelled() => break,
                }
                registry.sweep_expired_grants();
            }
        });
    }
    // 5-second policy revalidation and access-session sweeper.
    {
        let state = state.clone();
        let shutdown = shutdown.clone();
        tokio::spawn(async move {
            let interval = Duration::from_secs(state.relay.config.policy_revalidate_secs.max(1));
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(interval) => {}
                    _ = shutdown.cancelled() => break,
                }
                revalidate_all(&state).await;
            }
        });
    }
    state
        .relay
        .access
        .start(state.relay.clone(), state.store.clone());
}

pub async fn revalidate_all(state: &ServerState) {
    let sessions = state.relay.sessions_list();
    for session in sessions {
        let authorized = control::authorize_control(state, &session.harness_id)
            .await
            .ok()
            .is_some_and(|auth| auth.policy_epoch == session.policy_epoch);
        if !authorized {
            state.relay.cancel_harness(&session.harness_id);
            state
                .relay
                .access
                .cancel_harness(&state.store, &session.harness_id)
                .await;
        }
    }
    state
        .relay
        .access
        .revalidate_all(&state.relay, &state.store)
        .await;
}
