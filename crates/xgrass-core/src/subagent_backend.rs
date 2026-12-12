//! Subagent orchestration for the root conversation.
//!
//! Each child gets its own JSONL session, tool pipeline, inbox and driver loop.
//! The backend is the shell seam the harness `SubagentBackend` trait expects:
//! it knows how to start a child, list children, relay messages, wait for the
//! next root input, and interrupt a child.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use serde_json::{json, Value};
use tokio::sync::{mpsc, Notify};
use tokio_util::sync::CancellationToken;

use xgrass_harness::agent::{AgentEvent, AgentLoop, EventSink, SendMode, TurnEndReason};
use xgrass_harness::host::{HostShell, StdHostShell};
use xgrass_harness::llm::{ContentBlock, Message, ModelProfile, ProviderRoute};
use xgrass_harness::plan_todo::PlanMode;
use xgrass_harness::session::{
    read_session_events, Session, SessionHeader, SessionStoreConfig, SurfaceOp,
};
use xgrass_harness::subagent::{
    agent_message, subagent_settled_notice, SubagentBackend, SubagentInfo, SubagentSpec,
    SubagentStatus,
};

use crate::chat::{assemble_pipeline, KbCompactionArchiver, PendingLog, PipelineEnv};
use crate::events::ChatEvent;

/// One live or settled child.
#[derive(Clone)]
struct Child {
    name: String,
    description: String,
    session_id: String,
    status: Arc<Mutex<SubagentStatus>>,
    external: Arc<Mutex<Vec<(Message, SendMode)>>>,
    notify: Arc<Notify>,
    cancel: CancellationToken,
    interrupted: Arc<AtomicBool>,
}

/// Real child-session backend used by `ChatService`.
pub struct ChatSubagentBackend {
    env: PipelineEnv,
    route: ProviderRoute,
    profile: ModelProfile,
    system_prompt: String,
    root_session: Arc<Mutex<Option<String>>>,
    wakeup: mpsc::UnboundedSender<Message>,
    cwd: String,
    session_store: SessionStoreConfig,
    pending_log: PendingLog,
    children: Mutex<BTreeMap<String, Child>>,
    root_inbox: Arc<Mutex<VecDeque<Value>>>,
    root_notify: Arc<Notify>,
    waiters: Arc<AtomicUsize>,
    max_depth: u32,
    max_concurrency: usize,
}

impl ChatSubagentBackend {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        env: PipelineEnv,
        route: ProviderRoute,
        profile: ModelProfile,
        system_prompt: String,
        root_session: Arc<Mutex<Option<String>>>,
        wakeup: mpsc::UnboundedSender<Message>,
        cwd: String,
        session_store: SessionStoreConfig,
        pending_log: PendingLog,
    ) -> Self {
        Self {
            env,
            route,
            profile,
            system_prompt,
            root_session,
            wakeup,
            cwd,
            session_store,
            pending_log,
            children: Mutex::new(BTreeMap::new()),
            root_inbox: Arc::new(Mutex::new(VecDeque::new())),
            root_notify: Arc::new(Notify::new()),
            waiters: Arc::new(AtomicUsize::new(0)),
            max_depth: xgrass_harness::subagent::DEFAULT_MAX_DEPTH,
            max_concurrency: xgrass_harness::subagent::DEFAULT_MAX_CONCURRENCY,
        }
    }

    fn parent_id(&self) -> String {
        self.root_session
            .lock()
            .expect("root session lock")
            .clone()
            .unwrap_or_default()
    }

    fn running_count(&self) -> usize {
        self.children
            .lock()
            .expect("children lock")
            .values()
            .filter(|child| {
                *child.status.lock().expect("subagent status lock") == SubagentStatus::Running
            })
            .count()
    }

    fn seed_fork(&self, session: &mut Session, fork: bool) {
        if !fork {
            return;
        }
        let parent = self.parent_id();
        if parent.is_empty() {
            return;
        }
        let Ok((_header, events)) =
            read_session_events(&self.session_store, Some(&self.cwd), &parent)
        else {
            return;
        };
        // Only complete turns are inherited; an open turn is deliberately cut.
        let Some(cutoff) = events
            .iter()
            .filter(|event| event.kind == "turn/end")
            .map(|event| event.seq)
            .max()
        else {
            return;
        };
        for event in &events {
            if event.seq <= cutoff && event.surface_op.is_some() {
                let _ = session.append_surface(
                    event.kind.clone(),
                    event.data.clone(),
                    SurfaceOp::Append,
                );
            }
        }
    }
}

#[async_trait]
impl SubagentBackend for ChatSubagentBackend {
    fn root_session(&self) -> String {
        self.parent_id()
    }

    async fn spawn(&self, spec: SubagentSpec) -> Result<(), String> {
        if spec.depth > self.max_depth {
            return Err(format!(
                "delegation depth {} exceeds the maximum of {}",
                spec.depth, self.max_depth
            ));
        }
        if self.running_count() >= self.max_concurrency {
            return Err(format!(
                "at most {} subagents may run at once",
                self.max_concurrency
            ));
        }
        let parent = self.parent_id();
        let child_id = uuid::Uuid::new_v4().to_string();
        let mut header = SessionHeader::new(child_id.clone(), Some(self.cwd.clone()));
        header.parent_session = Some(parent);
        header.origin = Some("subagent".into());
        header.delegation_depth = spec.depth;
        header.is_seeded = spec.fork;
        let mut session = Session::create(self.session_store.clone(), header)
            .map_err(|error| error.to_string())?;
        self.seed_fork(&mut session, spec.fork);

        let status = Arc::new(Mutex::new(SubagentStatus::Running));
        let interrupted = Arc::new(AtomicBool::new(false));
        let last_reason = Arc::new(Mutex::new(None::<String>));
        let sink = subagent_sink(
            self.env.events.clone(),
            spec.name.clone(),
            child_id.clone(),
            last_reason.clone(),
        );

        let pipeline = assemble_pipeline(&self.env, Arc::new(PlanMode::new(false)), None, true);
        let mut agent = AgentLoop::new(
            session,
            self.env.llm.clone(),
            self.route.clone(),
            self.profile.clone(),
            pipeline,
            self.env.host.clone(),
            Arc::new(StdHostShell::with_runtime(self.env.runtime.clone())) as Arc<dyn HostShell>,
            self.system_prompt.clone(),
            sink,
        );
        let requested = self
            .env
            .config
            .thinking_explicit
            .then_some(self.env.config.thinking);
        let effort = crate::reasoning::resolve(
            &self.env.config.provider,
            &self.env.config.model,
            self.env.config.reasoning_efforts.as_ref(),
            requested,
        )
        .ok()
        .and_then(|resolved| resolved.wire);
        agent.set_reasoning_effort(effort);
        let cancel = CancellationToken::new();
        agent.set_cancel_token(cancel.clone());
        agent.set_memory_snapshot(Arc::new(self.env.memories.clone()));
        agent.set_compaction_archiver(Arc::new(KbCompactionArchiver::new(
            self.env.config.data_dir.clone(),
            self.env.runtime.clone(),
            self.env.llm.clone(),
            self.route.clone(),
            self.profile.clone(),
        )));

        let external: Arc<Mutex<Vec<(Message, SendMode)>>> = Arc::new(Mutex::new(Vec::new()));
        agent.set_external_inbox(external.clone());
        external
            .lock()
            .expect("child external lock")
            .push((Message::user(spec.prompt.clone()), SendMode::NextTurn));
        let notify = Arc::new(Notify::new());
        notify.notify_one();

        let child = Child {
            name: spec.name.clone(),
            description: spec.description.clone(),
            session_id: child_id.clone(),
            status: status.clone(),
            external: external.clone(),
            notify: notify.clone(),
            cancel: cancel.clone(),
            interrupted: interrupted.clone(),
        };
        self.children
            .lock()
            .expect("children lock")
            .insert(spec.name.clone(), child);

        let settle = SettleTarget {
            name: spec.name.clone(),
            child_id: child_id.clone(),
            events: self.env.events.clone(),
            wakeup: self.wakeup.clone(),
            inbox: self.root_inbox.clone(),
            notify: self.root_notify.clone(),
            waiters: self.waiters.clone(),
            pending_log: self.pending_log.clone(),
        };
        let events = self.env.events.clone();
        let name = spec.name.clone();
        let _ = events.send(ChatEvent::Subagent {
            agent: json!({
                "name": name,
                "childId": child_id,
                "status": SubagentStatus::Running.as_str(),
                "description": spec.description,
            }),
        });

        tokio::spawn(run_child(
            agent,
            external,
            notify,
            cancel,
            status,
            interrupted,
            last_reason,
            settle,
        ));
        Ok(())
    }

    async fn list(&self) -> Vec<SubagentInfo> {
        self.children
            .lock()
            .expect("children lock")
            .values()
            .map(|child| SubagentInfo {
                name: child.name.clone(),
                status: child.status.lock().expect("subagent status lock").clone(),
                description: Some(child.description.clone()),
            })
            .collect()
    }

    async fn send(&self, name: &str, message: &str) -> Result<String, String> {
        let child = self
            .children
            .lock()
            .expect("children lock")
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no such subagent {name:?}"))?;
        if child.interrupted.load(Ordering::SeqCst) {
            return Err(format!("subagent {name:?} was interrupted"));
        }
        let running =
            *child.status.lock().expect("subagent status lock") == SubagentStatus::Running;
        let delivered = agent_message("lead", message);
        let id = delivered.id().to_string();
        let mode = if running {
            SendMode::NextStep
        } else {
            SendMode::NextTurn
        };
        child
            .external
            .lock()
            .expect("child external lock")
            .push((delivered, mode));
        child.notify.notify_one();
        let _ = self.env.events.send(ChatEvent::Subagent {
            agent: json!({
                "name": child.name,
                "childId": child.session_id,
                "status": if running { "running" } else { "inactive" },
                "event": "message",
                "messageId": id,
            }),
        });
        Ok(id)
    }

    async fn wait(&self, _name: &str, timeout: Duration) -> Result<Option<Value>, String> {
        self.waiters.fetch_add(1, Ordering::SeqCst);
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(value) = self.root_inbox.lock().expect("root inbox lock").pop_front() {
                self.waiters.fetch_sub(1, Ordering::SeqCst);
                return Ok(Some(value));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            if tokio::time::timeout(remaining, self.root_notify.notified())
                .await
                .is_err()
            {
                break;
            }
        }
        self.waiters.fetch_sub(1, Ordering::SeqCst);
        Ok(None)
    }

    async fn interrupt(&self, name: &str) -> Result<(), String> {
        let child = self
            .children
            .lock()
            .expect("children lock")
            .get(name)
            .cloned()
            .ok_or_else(|| format!("no such subagent {name:?}"))?;
        child.interrupted.store(true, Ordering::SeqCst);
        child.cancel.cancel();
        *child.status.lock().expect("subagent status lock") = SubagentStatus::Inactive;
        let _ = self.env.events.send(ChatEvent::Subagent {
            agent: json!({
                "name": child.name,
                "childId": child.session_id,
                "status": "inactive",
                "event": "interrupted",
            }),
        });
        Ok(())
    }

    fn max_depth(&self) -> u32 {
        self.max_depth
    }

    fn max_concurrency(&self) -> usize {
        self.max_concurrency
    }
}

fn stop_reason(reason: &TurnEndReason) -> &'static str {
    match reason {
        TurnEndReason::Completed => "completed",
        TurnEndReason::Aborted { .. } => "aborted",
        TurnEndReason::Blocked => "blocked",
        TurnEndReason::Error { .. } => "error",
        TurnEndReason::MaxTokens => "max-tokens",
        TurnEndReason::Interrupted => "interrupted",
        TurnEndReason::Forked => "forked",
    }
}

fn subagent_sink(
    events: tokio::sync::broadcast::Sender<ChatEvent>,
    name: String,
    child_id: String,
    last_reason: Arc<Mutex<Option<String>>>,
) -> EventSink {
    Arc::new(move |event: AgentEvent| {
        let base = json!({ "name": name, "childId": child_id });
        let payload = match event {
            AgentEvent::TurnStart { turn } => {
                json!({ "status": "running", "event": "turn-start", "turn": turn })
            }
            AgentEvent::TurnEnd { turn, reason } => {
                let stop = stop_reason(&reason).to_string();
                *last_reason.lock().expect("subagent reason lock") = Some(stop.clone());
                json!({
                    "status": "inactive",
                    "event": "turn-end",
                    "turn": turn,
                    "reason": stop,
                })
            }
            AgentEvent::TextDelta { text, .. } => {
                json!({ "status": "running", "event": "text-delta", "text": text })
            }
            AgentEvent::ReasoningDelta { text, .. } => {
                json!({ "status": "running", "event": "reasoning-delta", "text": text })
            }
            AgentEvent::ToolStart { name, .. } => {
                json!({ "status": "running", "event": "tool-start", "tool": name })
            }
            AgentEvent::ToolEnd { name, .. } => {
                json!({ "status": "running", "event": "tool-end", "tool": name })
            }
            AgentEvent::Error { message } => {
                json!({ "status": "running", "event": "error", "message": message })
            }
            _ => return,
        };
        let mut agent = base;
        if let (Some(target), Some(source)) = (agent.as_object_mut(), payload.as_object()) {
            for (key, value) in source {
                target.insert(key.clone(), value.clone());
            }
        }
        let _ = events.send(ChatEvent::Subagent { agent });
    })
}

struct SettleTarget {
    name: String,
    child_id: String,
    events: tokio::sync::broadcast::Sender<ChatEvent>,
    wakeup: mpsc::UnboundedSender<Message>,
    inbox: Arc<Mutex<VecDeque<Value>>>,
    notify: Arc<Notify>,
    waiters: Arc<AtomicUsize>,
    pending_log: PendingLog,
}

impl SettleTarget {
    async fn deliver(&self, agent: &AgentLoop, last_reason: &Arc<Mutex<Option<String>>>) {
        let reason = last_reason
            .lock()
            .expect("subagent reason lock")
            .take()
            .unwrap_or_else(|| "completed".into());
        let closing = closing_message(agent);
        let text: Option<String> = closing
            .as_deref()
            .map(|value| value.chars().take(4096).collect());
        // The parent owns the session lease while it runs, so queue this
        // log-only event; `ChatService::flush_pending_log` writes it on the
        // next turn boundary.
        self.pending_log.lock().expect("pending log lock").push((
            "subagent/settled".into(),
            json!({
                "name": self.name.clone(),
                "childId": self.child_id.clone(),
                "status": "inactive",
                "reason": reason.clone(),
                "text": text,
                "tools": child_tool_names(agent),
            }),
        ));
        let notice = subagent_settled_notice(&self.name, &reason, closing.as_deref(), None, None);
        let _ = self.events.send(ChatEvent::SubagentSettled {
            agent: json!({
                "name": self.name,
                "childId": self.child_id,
                "status": "inactive",
                "stopReason": reason,
                "closingMessage": closing,
            }),
        });
        if self.waiters.load(Ordering::SeqCst) > 0 {
            let payload = json!({
                "type": "subagent-settled",
                "agent": self.name,
                "childId": self.child_id,
                "stopReason": reason,
                "closingMessage": closing,
                "message": notice.text("\n"),
            });
            self.inbox
                .lock()
                .expect("root inbox lock")
                .push_back(payload);
            self.notify.notify_one();
        } else {
            let _ = self.wakeup.send(notice);
        }
    }
}

/// Unique tool names the child invoked, in first-use order.
fn child_tool_names(agent: &AgentLoop) -> Vec<String> {
    let mut names = Vec::new();
    for event in agent.session().events() {
        if event.kind != "tool/call" {
            continue;
        }
        let Some(name) = event.data.get("name").and_then(Value::as_str) else {
            continue;
        };
        if !names.iter().any(|seen| seen == name) {
            names.push(name.to_string());
        }
    }
    names
}

fn closing_message(agent: &AgentLoop) -> Option<String> {
    let messages = agent.session().derive_messages();
    for message in messages.iter().rev() {
        if message.role() != "assistant" {
            continue;
        }
        let text = message
            .content()
            .iter()
            .filter_map(ContentBlock::as_text)
            .collect::<Vec<_>>()
            .join("");
        if !text.trim().is_empty() {
            return Some(text);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
async fn run_child(
    mut agent: AgentLoop,
    external: Arc<Mutex<Vec<(Message, SendMode)>>>,
    work: Arc<Notify>,
    cancel: CancellationToken,
    status: Arc<Mutex<SubagentStatus>>,
    interrupted: Arc<AtomicBool>,
    last_reason: Arc<Mutex<Option<String>>>,
    settle: SettleTarget,
) {
    loop {
        if cancel.is_cancelled() {
            break;
        }
        agent.drain_external_into_inbox();
        if !agent.has_pending() {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = work.notified() => continue,
            }
        }
        if cancel.is_cancelled() {
            break;
        }
        *status.lock().expect("subagent status lock") = SubagentStatus::Running;
        let _ = agent.run().await;
        *status.lock().expect("subagent status lock") = SubagentStatus::Inactive;
        if !interrupted.load(Ordering::SeqCst) {
            settle.deliver(&agent, &last_reason).await;
        }
    }
    *status.lock().expect("subagent status lock") = SubagentStatus::Inactive;
    let _ = external;
}
