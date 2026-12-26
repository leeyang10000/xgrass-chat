//! Summary-route selection for compaction, aligned with DSH's answered-route
//! projection.
//!
//! A compaction request should summarize with the model that last actually
//! answered, not with a newly selected model whose request has not produced an
//! assistant message yet (for example right after an overflow). When no such
//! route can be resolved, the caller keeps the current route.

use std::sync::Arc;

use super::region;
use crate::llm::{Message, ModelProfile, ProviderRoute};
use crate::session::Session;

/// The provider/model that produced the latest landed assistant message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnsweredRoute {
    pub provider: String,
    pub model: String,
}

/// A fully reconstructed route and profile for one summary request.
#[derive(Clone, Debug)]
pub struct SummaryRoute {
    pub route: ProviderRoute,
    pub profile: ModelProfile,
}

/// Resolve a historical provider/model pair against the saved provider settings.
/// Returning `None` means the route is unusable (provider deleted, no
/// credential, no endpoint) and the caller must fall back to the current route.
pub type SummaryRouteResolver = Arc<dyn Fn(&str, &str) -> Option<SummaryRoute> + Send + Sync>;

/// The provider/model of the latest landed `assistant/message` produced by a
/// model. Requests rejected by a provider never log an assistant message, so an
/// overflowed new model does not replace this route.
pub fn answered_route(session: &Session) -> Option<AnsweredRoute> {
    answered_route_parts(session.events())
}

/// Event-slice counterpart of [`answered_route`] for read-only snapshots.
pub fn answered_route_parts(events: &[crate::session::SessionEvent]) -> Option<AnsweredRoute> {
    for event in events.iter().rev() {
        if event.kind != "assistant/message" {
            continue;
        }
        let Some(Message::Assistant { source, .. }) = region::event_message(event) else {
            continue;
        };
        if source.kind != "model" {
            continue;
        }
        let provider = source.provider.as_deref().unwrap_or_default().trim();
        let model = source.model.as_deref().unwrap_or_default().trim();
        if provider.is_empty() || model.is_empty() {
            return None;
        }
        return Some(AnsweredRoute {
            provider: provider.to_string(),
            model: model.to_string(),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::ContentBlock;
    use crate::session::{SessionHeader, SessionStoreConfig};
    use serde_json::json;

    fn temp_session(name: &str) -> Session {
        let root = std::env::temp_dir().join(format!(
            "xgrass-compaction-route-{name}-{}-{}",
            std::process::id(),
            crate::session::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let config = SessionStoreConfig::new(root.join("sessions"));
        Session::create(config, SessionHeader::new("s1", None)).unwrap()
    }

    fn push_assistant(session: &mut Session, provider: &str, model: &str) {
        let message = Message::assistant(vec![ContentBlock::text("answer")], provider, model);
        session
            .append_surface(
                "assistant/message",
                json!({ "message": message }),
                crate::session::SurfaceOp::Append,
            )
            .unwrap();
    }

    #[test]
    fn the_latest_model_message_wins() {
        let mut session = temp_session("latest");
        push_assistant(&mut session, "old", "old-model");
        push_assistant(&mut session, "new", "new-model");
        assert_eq!(
            answered_route(&session),
            Some(AnsweredRoute {
                provider: "new".into(),
                model: "new-model".into(),
            })
        );
    }

    #[test]
    fn a_session_without_an_assistant_has_no_route() {
        let mut session = temp_session("none");
        session
            .append_surface(
                "user/message",
                serde_json::to_value(Message::user("hello")).unwrap(),
                crate::session::SurfaceOp::Append,
            )
            .unwrap();
        assert_eq!(answered_route(&session), None);
    }

    #[test]
    fn a_non_model_assistant_does_not_set_the_route() {
        let mut session = temp_session("injected");
        let message = Message::injected(
            crate::llm::MessageSource::kind("compact-checkpoint"),
            vec![ContentBlock::text("summary")],
        );
        session
            .append_surface(
                "user/message",
                serde_json::to_value(message).unwrap(),
                crate::session::SurfaceOp::Append,
            )
            .unwrap();
        assert_eq!(answered_route(&session), None);
    }

    #[test]
    fn a_malformed_latest_assistant_falls_back_instead_of_going_further_back() {
        let mut session = temp_session("malformed");
        push_assistant(&mut session, "old", "old-model");
        let message = Message::Assistant {
            id: "a2".into(),
            content: vec![ContentBlock::text("answer")],
            source: crate::llm::MessageSource::kind("model"),
        };
        session
            .append_surface(
                "assistant/message",
                json!({ "message": message }),
                crate::session::SurfaceOp::Append,
            )
            .unwrap();
        assert_eq!(answered_route(&session), None);
    }
}
