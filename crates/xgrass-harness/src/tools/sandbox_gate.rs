//! Sandbox escalation gate.
//!
//! `sandbox_permissions` / `justification` are transport-level arguments: the
//! gate strips them before the tool runs, asks the approval seam for a stronger
//! mode, and binds the granted bypass to the exact tool-call id.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::Value;

use crate::llm::codes;
use crate::tool::{ToolCallRequest, ToolContext, ToolGate, ToolOutcome};

/// One escalation request handed to the user-facing approval seam.
#[derive(Clone, Debug)]
pub struct SandboxEscalationRequest {
    /// Provider call id the bypass will be bound to.
    pub call_id: String,
    /// Tool being invoked.
    pub tool_name: String,
    /// Current sandbox mode.
    pub current_mode: String,
    /// Requested stronger mode.
    pub requested_mode: String,
    /// Non-empty reason from the model.
    pub justification: String,
}

/// Approval seam the shell adapts to its `approval-ask` UI.
#[async_trait]
pub trait SandboxApproval: Send + Sync {
    /// Current mode key (`read-only`, `workspace-write`, `danger-full-access`).
    fn current_mode(&self) -> String;

    /// Ask the user whether to grant `request`. Must return false on cancellation.
    async fn approve(&self, request: SandboxEscalationRequest) -> bool;

    /// Bind a granted bypass to `call_id`.
    fn begin_escalation(&self, call_id: &str);

    /// Release the bypass bound to `call_id`.
    fn end_escalation(&self, call_id: &str);
}

/// Gate implementing DSH's escalation semantics.
pub struct SandboxEscalationGate {
    approval: Arc<dyn SandboxApproval>,
    granted: Mutex<HashSet<String>>,
}

impl SandboxEscalationGate {
    /// Build the gate over one approval seam.
    pub fn new(approval: Arc<dyn SandboxApproval>) -> Self {
        Self {
            approval,
            granted: Mutex::new(HashSet::new()),
        }
    }

}

#[async_trait]
impl ToolGate for SandboxEscalationGate {
    async fn before(
        &self,
        _ctx: &ToolContext,
        call: &ToolCallRequest,
        arguments: &mut Value,
    ) -> Result<(), ToolOutcome> {
        let Some(object) = arguments.as_object_mut() else {
            return Ok(());
        };
        let requested = object
            .get("sandbox_permissions")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let justification = object
            .get("justification")
            .and_then(Value::as_str)
            .map(str::to_owned);
        object.remove("sandbox_permissions");
        object.remove("justification");

        let current = self.approval.current_mode();
        let Some(requested) = requested else {
            if justification.is_some() {
                return Err(ToolOutcome::failure(
                    &call.name,
                    "INVALID_ARGUMENTS",
                    "justification requires sandbox_permissions",
                ));
            }
            return Ok(());
        };

        if mode_rank(&requested) <= mode_rank(&current) {
            return Ok(());
        }
        let justification = justification.unwrap_or_default();
        if justification.trim().is_empty() {
            return Err(ToolOutcome::failure(
                &call.name,
                "INVALID_ARGUMENTS",
                "sandbox_permissions requires a non-empty justification",
            ));
        }
        let approved = self
            .approval
            .approve(SandboxEscalationRequest {
                call_id: call.id.clone(),
                tool_name: call.name.clone(),
                current_mode: current,
                requested_mode: requested,
                justification,
            })
            .await;
        if !approved {
            return Err(ToolOutcome::failure(
                &call.name,
                codes::TOOL_DENIED,
                "sandbox escalation was denied",
            ));
        }
        self.approval.begin_escalation(&call.id);
        self.granted
            .lock()
            .expect("granted lock")
            .insert(call.id.clone());
        Ok(())
    }

    async fn after(
        &self,
        _ctx: &ToolContext,
        call: &ToolCallRequest,
        outcome: ToolOutcome,
    ) -> ToolOutcome {
        if self
            .granted
            .lock()
            .expect("granted lock")
            .remove(&call.id)
        {
            self.approval.end_escalation(&call.id);
        }
        outcome
    }
}

fn mode_rank(mode: &str) -> u8 {
    match mode {
        "danger-full-access" | "full" | "full-access" | "danger" => 2,
        "workspace-write" | "workspace" => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TestApproval {
        allow: bool,
        begun: AtomicUsize,
        ended: AtomicUsize,
    }

    #[async_trait]
    impl SandboxApproval for TestApproval {
        fn current_mode(&self) -> String {
            "workspace-write".into()
        }

        async fn approve(&self, _request: SandboxEscalationRequest) -> bool {
            self.allow
        }

        fn begin_escalation(&self, _call_id: &str) {
            self.begun.fetch_add(1, Ordering::SeqCst);
        }

        fn end_escalation(&self, _call_id: &str) {
            self.ended.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn call(name: &str) -> ToolCallRequest {
        ToolCallRequest {
            id: "call-1".into(),
            name: name.into(),
            arguments: "{}".into(),
        }
    }

    fn context() -> ToolContext {
        let root = std::env::temp_dir();
        ToolContext {
            call_id: "call-1".into(),
            cwd: root.clone(),
            host: Arc::new(crate::host::StdHostFs::new(&root)),
            shell: Arc::new(crate::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    #[tokio::test]
    async fn stronger_modes_need_approval_and_bind_to_the_call() {
        let approval = Arc::new(TestApproval {
            allow: true,
            begun: AtomicUsize::new(0),
            ended: AtomicUsize::new(0),
        });
        let gate = SandboxEscalationGate::new(approval.clone());
        let mut args = serde_json::json!({
            "sandbox_permissions": "danger-full-access",
            "justification": "need to install a system package"
        });
        gate.before(&context(), &call("bash"), &mut args).await.unwrap();
        assert!(args.get("sandbox_permissions").is_none());
        assert!(args.get("justification").is_none());
        assert_eq!(approval.begun.load(Ordering::SeqCst), 1);
        gate.after(&context(), &call("bash"), ToolOutcome::success("ok"))
            .await;
        assert_eq!(approval.ended.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn weaker_modes_are_no_ops_and_justification_alone_is_rejected() {
        let approval = Arc::new(TestApproval {
            allow: true,
            begun: AtomicUsize::new(0),
            ended: AtomicUsize::new(0),
        });
        let gate = SandboxEscalationGate::new(approval);
        let mut args = serde_json::json!({ "sandbox_permissions": "read-only" });
        gate.before(&context(), &call("bash"), &mut args).await.unwrap();
        let mut args = serde_json::json!({ "justification": "why" });
        let outcome = gate
            .before(&context(), &call("bash"), &mut args)
            .await
            .unwrap_err();
        assert_eq!(outcome.error.unwrap().code, "INVALID_ARGUMENTS");
    }

    #[tokio::test]
    async fn denial_rejects_without_granting() {
        let approval = Arc::new(TestApproval {
            allow: false,
            begun: AtomicUsize::new(0),
            ended: AtomicUsize::new(0),
        });
        let gate = SandboxEscalationGate::new(approval.clone());
        let mut args = serde_json::json!({
            "sandbox_permissions": "danger-full-access",
            "justification": "why"
        });
        let outcome = gate
            .before(&context(), &call("bash"), &mut args)
            .await
            .unwrap_err();
        assert_eq!(outcome.error.unwrap().code, codes::TOOL_DENIED);
        assert_eq!(approval.begun.load(Ordering::SeqCst), 0);
    }
}
