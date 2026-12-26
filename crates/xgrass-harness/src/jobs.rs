//! Jobs: bounded-output background work with first-wins settlement and
//! completion notifications.
//!
//! Semantics mirror DeepSeek Harness `packages/jobs`:
//! ids are `<kind>-<short-uuid>`, statuses are `running | stopping | completed |
//! killed | failed`, settlement causes are `producer | kill | teardown`, and
//! the first settlement wins. Output is kept in a bounded byte ring; a read
//! that starts below the retained window is lossy rather than an error.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::session::now_ms;
use crate::tool::{Tool, ToolContext, ToolOutcome};

const OUTPUT_RING_BYTES: usize = 1024 * 1024;
const INLINE_OUTPUT_BYTES: usize = 2048;

/// Lifecycle state of one job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Running,
    Stopping,
    Completed,
    Killed,
    Failed,
}

impl JobStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Killed | Self::Failed)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Completed => "completed",
            Self::Killed => "killed",
            Self::Failed => "failed",
        }
    }
}

/// Why a job settled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobCause {
    Producer,
    Kill,
    Teardown,
}

impl JobCause {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Producer => "producer",
            Self::Kill => "kill",
            Self::Teardown => "teardown",
        }
    }
}

/// What a job's work future reports when it ends.
#[derive(Clone, Debug)]
pub struct JobCompletion {
    pub status: JobStatus,
    pub cause: JobCause,
    pub exit_code: Option<i32>,
    /// Tail appended after the job finished.
    pub output_tail: String,
}

impl JobCompletion {
    pub fn completed(exit_code: i32, output_tail: impl Into<String>) -> Self {
        Self {
            status: if exit_code == 0 {
                JobStatus::Completed
            } else {
                JobStatus::Failed
            },
            cause: JobCause::Producer,
            exit_code: Some(exit_code),
            output_tail: output_tail.into(),
        }
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            status: JobStatus::Failed,
            cause: JobCause::Producer,
            exit_code: None,
            output_tail: message.into(),
        }
    }

    pub fn killed() -> Self {
        Self {
            status: JobStatus::Killed,
            cause: JobCause::Kill,
            exit_code: None,
            output_tail: String::new(),
        }
    }
}

/// One completion notification for the owning agent.
#[derive(Clone, Debug)]
pub struct JobNotification {
    pub job_id: String,
    pub kind: String,
    pub label: String,
    pub status: JobStatus,
    pub cause: JobCause,
    pub detail: Option<String>,
    pub inline_output: Option<String>,
}

/// The agent-side delivery seam (`followup` when idle, `inject` when busy).
#[async_trait]
pub trait JobNotifier: Send + Sync {
    async fn deliver(&self, notification: JobNotification);
}

struct OutputRing {
    text: String,
    /// Bytes dropped from the front of `text`.
    dropped: usize,
}

impl OutputRing {
    fn new() -> Self {
        Self {
            text: String::new(),
            dropped: 0,
        }
    }

    fn append(&mut self, chunk: &str) {
        self.text.push_str(chunk);
        if self.text.len() > OUTPUT_RING_BYTES {
            let excess = self.text.len() - OUTPUT_RING_BYTES;
            let mut cut = excess;
            while cut < self.text.len() && !self.text.is_char_boundary(cut) {
                cut += 1;
            }
            self.text.drain(..cut);
            self.dropped += cut;
        }
    }

    fn read_from(&self, cursor: usize) -> (String, usize, bool) {
        let actual = cursor.saturating_sub(self.dropped);
        if actual >= self.text.len() {
            return (
                String::new(),
                cursor.max(self.dropped + self.text.len()),
                false,
            );
        }
        let lossy = cursor < self.dropped;
        let text = self.text[actual..].to_string();
        let next = self.dropped + self.text.len();
        (text, next, lossy)
    }

    fn len(&self) -> usize {
        self.dropped + self.text.len()
    }
}

struct JobState {
    status: JobStatus,
    cause: Option<JobCause>,
    finished_at: Option<i64>,
    exit_code: Option<i32>,
}

/// One running or settled job.
pub struct Job {
    id: String,
    kind: String,
    label: String,
    started_at: i64,
    state: Mutex<JobState>,
    output: Mutex<OutputRing>,
    consumed: Mutex<usize>,
    cancel: tokio_util::sync::CancellationToken,
    done: tokio::sync::watch::Sender<bool>,
    awaited: AtomicBool,
    killed_by_model: AtomicBool,
    teardown: AtomicBool,
    notifier: Option<Arc<dyn JobNotifier>>,
    task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl Job {
    /// Job identity.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Job kind (`bash`, `pwsh`, `pty-send`, …).
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// Human label.
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Cancellation token observed by the work.
    pub fn cancel_token(&self) -> tokio_util::sync::CancellationToken {
        self.cancel.clone()
    }

    /// Append live output.
    pub fn append_output(&self, chunk: &str) {
        self.output.lock().expect("job output lock").append(chunk);
    }

    /// Current status.
    pub fn status(&self) -> JobStatus {
        self.state.lock().expect("job state lock").status
    }

    /// Whether the job reached a terminal state.
    pub fn is_terminal(&self) -> bool {
        self.status().is_terminal()
    }

    /// Mark the job observed so settlement does not notify.
    pub fn mark_awaited(&self) {
        self.awaited.store(true, Ordering::SeqCst);
    }

    /// Read output after the per-job cursor and advance it.
    pub fn read_new_output(&self) -> (String, bool) {
        let mut consumed = self.consumed.lock().expect("job consumed lock");
        let output = self.output.lock().expect("job output lock");
        let (text, next, lossy) = output.read_from(*consumed);
        *consumed = next;
        (text, lossy)
    }

    fn notification_output(&self) -> (Option<String>, bool) {
        let mut consumed = self.consumed.lock().expect("job consumed lock");
        let output = self.output.lock().expect("job output lock");
        // A notice without inline text must leave the unread window for job_output.
        if output.len().saturating_sub((*consumed).max(output.dropped)) > INLINE_OUTPUT_BYTES {
            return (None, *consumed < output.dropped);
        }
        let (text, next, lossy) = output.read_from(*consumed);
        *consumed = next;
        (Some(text), lossy)
    }

    /// Read the whole retained tail without advancing the cursor.
    pub fn peek_tail(&self, limit: usize) -> String {
        let output = self.output.lock().expect("job output lock");
        let start = output.len().saturating_sub(limit);
        output.read_from(start).0
    }

    /// Hand a timed-out foreground command back to the notifier. Settlement must
    /// not race between taking the partial output and enabling notification.
    pub(crate) fn promote_if_running(&self, limit: usize) -> Option<String> {
        let state = self.state.lock().expect("job state lock");
        if state.status.is_terminal() {
            return None;
        }
        let mut consumed = self.consumed.lock().expect("job consumed lock");
        let output = self.output.lock().expect("job output lock");
        let mut start = output.text.len().saturating_sub(limit);
        while !output.text.is_char_boundary(start) {
            start += 1;
        }
        *consumed = output.len();
        self.awaited.store(false, Ordering::SeqCst);
        Some(output.text[start..].to_string())
    }

    /// Consume output up to the current end (the caller already returned it).
    pub fn consume_all(&self) {
        let mut consumed = self.consumed.lock().expect("job consumed lock");
        *consumed = self.output.lock().expect("job output lock").len();
    }

    /// Snapshot for `job_list`.
    pub fn snapshot(&self) -> Value {
        let state = self.state.lock().expect("job state lock");
        self.snapshot_from(&state)
    }

    fn snapshot_from(&self, state: &JobState) -> Value {
        json!({
            "jobId": self.id,
            "kind": self.kind,
            "label": self.label,
            "status": state.status.as_str(),
            "startedAt": self.started_at,
            "finishedAt": state.finished_at,
            "cause": state.cause.map(JobCause::as_str),
            "exitCode": state.exit_code,
        })
    }

    /// Wait until the job settles.
    pub async fn wait(&self) {
        let mut rx = self.done.subscribe();
        loop {
            if self.is_terminal() {
                return;
            }
            if *rx.borrow() {
                return;
            }
            if rx.changed().await.is_err() {
                return;
            }
        }
    }

    /// Wait until the job settles or `timeout` elapses.
    pub async fn wait_timeout(&self, timeout: Duration) {
        let _ = tokio::time::timeout(timeout, self.wait()).await;
    }

    fn settle(&self, mut completion: JobCompletion) {
        {
            let mut state = self.state.lock().expect("job state lock");
            if state.status.is_terminal() {
                return;
            }
            if self.teardown.load(Ordering::SeqCst) {
                completion.status = JobStatus::Killed;
                completion.cause = JobCause::Teardown;
            } else if self.killed_by_model.load(Ordering::SeqCst) {
                completion.status = JobStatus::Killed;
                completion.cause = JobCause::Kill;
            }
            if !completion.output_tail.is_empty() {
                self.output
                    .lock()
                    .expect("job output lock")
                    .append(&completion.output_tail);
            }
            state.status = completion.status;
            state.cause = Some(completion.cause);
            state.finished_at = Some(now_ms());
            state.exit_code = completion.exit_code;
        }
        let _ = self.done.send(true);

        if completion.status.is_terminal()
            && completion.cause != JobCause::Kill
            && !self.awaited.load(Ordering::SeqCst)
            && !self.killed_by_model.load(Ordering::SeqCst)
        {
            if let Some(notifier) = &self.notifier {
                let (inline_output, lossy) = self.notification_output();
                let detail =
                    lossy.then(|| "output was truncated before the first read".to_string());
                let notification = JobNotification {
                    job_id: self.id.clone(),
                    kind: self.kind.clone(),
                    label: self.label.clone(),
                    status: completion.status,
                    cause: completion.cause,
                    detail,
                    inline_output,
                };
                let notifier = notifier.clone();
                tokio::spawn(async move {
                    notifier.deliver(notification).await;
                });
            }
        }
    }
}

/// Registry of every job in one session.
pub struct JobRegistry {
    jobs: Mutex<BTreeMap<String, Arc<Job>>>,
    notifier: Option<Arc<dyn JobNotifier>>,
    shutdown: tokio_util::sync::CancellationToken,
}

impl JobRegistry {
    /// Build a registry, optionally with a completion notifier.
    pub fn new(notifier: Option<Arc<dyn JobNotifier>>) -> Arc<Self> {
        Arc::new(Self {
            jobs: Mutex::new(BTreeMap::new()),
            notifier,
            shutdown: tokio_util::sync::CancellationToken::new(),
        })
    }

    /// Start a job. `work` receives the job handle so it can append output.
    pub fn start<F, Fut>(self: &Arc<Self>, kind: &str, label: &str, work: F) -> Arc<Job>
    where
        F: FnOnce(Arc<Job>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = JobCompletion> + Send,
    {
        self.start_with_cancel(kind, label, None, work)
    }

    /// Start a job whose cancel token is a child of `parent` when supplied
    /// (and of the registry shutdown token otherwise). A parent abort then
    /// cancels the work even before a waiter arms its own select.
    pub fn start_with_cancel<F, Fut>(
        self: &Arc<Self>,
        kind: &str,
        label: &str,
        parent: Option<tokio_util::sync::CancellationToken>,
        work: F,
    ) -> Arc<Job>
    where
        F: FnOnce(Arc<Job>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = JobCompletion> + Send,
    {
        self.start_job(kind, label, parent, false, work)
    }

    pub(crate) fn start_job<F, Fut>(
        self: &Arc<Self>,
        kind: &str,
        label: &str,
        parent: Option<tokio_util::sync::CancellationToken>,
        foreground: bool,
        work: F,
    ) -> Arc<Job>
    where
        F: FnOnce(Arc<Job>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = JobCompletion> + Send,
    {
        let id = format!("{kind}-{}", &uuid::Uuid::new_v4().simple().to_string()[..8]);
        let (done, _) = tokio::sync::watch::channel(false);
        let job = Arc::new(Job {
            id: id.clone(),
            kind: kind.to_string(),
            label: label.to_string(),
            started_at: now_ms(),
            state: Mutex::new(JobState {
                status: JobStatus::Running,
                cause: None,
                finished_at: None,
                exit_code: None,
            }),
            output: Mutex::new(OutputRing::new()),
            consumed: Mutex::new(0),
            cancel: parent
                .unwrap_or_else(|| self.shutdown.clone())
                .child_token(),
            done,
            awaited: AtomicBool::new(foreground),
            killed_by_model: AtomicBool::new(false),
            teardown: AtomicBool::new(false),
            notifier: self.notifier.clone(),
            task: Mutex::new(None),
        });
        let work_job = job.clone();
        let handle = tokio::spawn(async move {
            let completion = work(work_job.clone()).await;
            work_job.settle(completion);
        });
        *job.task.lock().expect("job task lock") = Some(handle);
        self.jobs.lock().expect("jobs lock").insert(id, job.clone());
        job
    }

    /// Find one job.
    pub fn get(&self, id: &str) -> Option<Arc<Job>> {
        self.jobs.lock().expect("jobs lock").get(id).cloned()
    }

    /// All jobs, ordered by id.
    pub fn list(&self) -> Vec<Arc<Job>> {
        self.jobs
            .lock()
            .expect("jobs lock")
            .values()
            .cloned()
            .collect()
    }

    /// Stop one job. The first settlement still wins.
    pub fn kill(&self, id: &str, by_model: bool) -> Result<Arc<Job>, String> {
        let job = self.get(id).ok_or_else(|| format!("unknown job {id:?}"))?;
        if job.is_terminal() {
            return Ok(job);
        }
        if by_model {
            job.killed_by_model.store(true, Ordering::SeqCst);
        }
        {
            let mut state = job.state.lock().expect("job state lock");
            if !state.status.is_terminal() {
                state.status = JobStatus::Stopping;
            }
        }
        job.cancel.cancel();
        Ok(job)
    }

    /// Cancel every job and wait for compliant producers (bounded).
    pub async fn shutdown(&self) {
        self.shutdown.cancel();
        for job in self.list() {
            if job.is_terminal() {
                continue;
            }
            job.teardown.store(true, Ordering::SeqCst);
            job.cancel.cancel();
        }
        for job in self.list() {
            job.wait_timeout(Duration::from_secs(5)).await;
        }
    }
}

/// `job_list` tool.
pub struct JobListTool {
    registry: Arc<JobRegistry>,
}

/// `job_output` tool.
pub struct JobOutputTool {
    registry: Arc<JobRegistry>,
}

/// `job_kill` tool.
pub struct JobKillTool {
    registry: Arc<JobRegistry>,
}

impl JobListTool {
    pub fn new(registry: Arc<JobRegistry>) -> Self {
        Self { registry }
    }
}
impl JobOutputTool {
    pub fn new(registry: Arc<JobRegistry>) -> Self {
        Self { registry }
    }
}
impl JobKillTool {
    pub fn new(registry: Arc<JobRegistry>) -> Self {
        Self { registry }
    }
}

#[async_trait]
impl Tool for JobListTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "job_list",
            "List background jobs started by this session, including completed ones.",
            json!({ "type": "object", "properties": {} }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, _args: Value) -> ToolOutcome {
        let jobs: Vec<Value> = self
            .registry
            .list()
            .iter()
            .map(|job| job.snapshot())
            .collect();
        ToolOutcome::success(
            serde_json::to_string_pretty(&json!({ "jobs": jobs })).unwrap_or_default(),
        )
    }
}

#[async_trait]
impl Tool for JobOutputTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "job_output",
            "Read unread output and status when the completion notice is insufficient. With wait=true, wait up to timeout_ms; a timeout does not mean the job finished.",
            json!({
                "type": "object",
                "properties": {
                    "job_id": { "type": "string", "description": "Job id." },
                    "wait": { "type": "boolean", "description": "Wait for the job to settle before reading. Defaults to false." },
                    "timeout_ms": { "type": "number", "description": "Maximum wait in milliseconds, default 30000 and at most 600000." }
                },
                "required": ["job_id"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(id) = args.get("job_id").and_then(Value::as_str) else {
            return ToolOutcome::failure("job_output", "INVALID_ARGUMENTS", "missing job_id");
        };
        let Some(job) = self.registry.get(id) else {
            return ToolOutcome::failure(
                "job_output",
                "JOB_NOT_FOUND",
                format!("unknown job {id:?}"),
            );
        };
        // An explicit waiter owns the unread output, even if the producer settles
        // before the wait future resumes.
        job.mark_awaited();
        if args.get("wait").and_then(Value::as_bool).unwrap_or(false) {
            let timeout = args
                .get("timeout_ms")
                .and_then(Value::as_u64)
                .unwrap_or(30_000)
                .clamp(1, 600_000);
            let cancel = ctx.cancel.clone();
            let cancelled = async {
                match &cancel {
                    Some(token) => token.cancelled().await,
                    None => std::future::pending().await,
                }
            };
            tokio::pin!(cancelled);
            tokio::select! {
                _ = job.wait_timeout(Duration::from_millis(timeout)) => {}
                _ = &mut cancelled => {
                    job.mark_awaited();
                    let _ = self.registry.kill(job.id(), false);
                    job.wait_timeout(Duration::from_millis(500)).await;
                    return ToolOutcome::failure("job_output", "ABORTED", "command aborted");
                }
            }
        }
        let (snapshot, (text, lossy)) = {
            let state = job.state.lock().expect("job state lock");
            let output = job.read_new_output();
            if !state.status.is_terminal() {
                job.awaited.store(false, Ordering::SeqCst);
            }
            (job.snapshot_from(&state), output)
        };
        let mut result = json!({
            "job": snapshot,
            "output": text,
        });
        if lossy {
            result["outputTruncated"] = json!(true);
        }
        ToolOutcome::success(serde_json::to_string_pretty(&result).unwrap_or_default())
    }
}

#[async_trait]
impl Tool for JobKillTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "job_kill",
            "Stop a background job.",
            json!({
                "type": "object",
                "properties": {
                    "job_id": { "type": "string", "description": "Job id." },
                    "reason": { "type": "string", "description": "Optional reason recorded for diagnostics." }
                },
                "required": ["job_id"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(id) = args.get("job_id").and_then(Value::as_str) else {
            return ToolOutcome::failure("job_kill", "INVALID_ARGUMENTS", "missing job_id");
        };
        match self.registry.kill(id, true) {
            Ok(job) => {
                job.mark_awaited();
                ToolOutcome::success(
                    serde_json::to_string_pretty(&json!({
                        "jobId": id,
                        "status": job.status().as_str(),
                        "reason": args.get("reason").and_then(Value::as_str),
                    }))
                    .unwrap_or_default(),
                )
            }
            Err(message) => ToolOutcome::failure("job_kill", "JOB_NOT_FOUND", message),
        }
    }
}

/// Register the three job tools.
pub fn register_job_tools(pipeline: &mut crate::tool::ToolPipeline, registry: Arc<JobRegistry>) {
    pipeline.register(Arc::new(JobListTool::new(registry.clone())));
    pipeline.register(Arc::new(JobOutputTool::new(registry.clone())));
    pipeline.register(Arc::new(JobKillTool::new(registry)));
}

/// The system-prompt section explaining background jobs.
pub fn jobs_system_prompt_section() -> &'static str {
    "tool:jobs\nRun short commands directly. Batch independent long commands in one bash or pwsh \
     call with `commands[]`. Track job ids and wait for required results, not just startup. \
     Use completion notices directly when sufficient; use `job_output` only for missing output \
     or status (wait=true to block). Do not busy-poll, sleep or restart a running job. \
     Use `job_kill` to stop a job."
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct CountingNotifier {
        count: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl JobNotifier for CountingNotifier {
        async fn deliver(&self, _notification: JobNotification) {
            self.count.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn context() -> ToolContext {
        let root = std::env::temp_dir();
        ToolContext {
            call_id: "c".into(),
            cwd: root.clone(),
            host: Arc::new(crate::host::StdHostFs::new(&root)),
            shell: Arc::new(crate::host::StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    struct Notices(tokio::sync::mpsc::UnboundedSender<JobNotification>);

    #[async_trait]
    impl JobNotifier for Notices {
        async fn deliver(&self, notification: JobNotification) {
            self.0.send(notification).unwrap();
        }
    }

    #[tokio::test]
    async fn notices_only_consume_output_they_deliver() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let registry = JobRegistry::new(Some(Arc::new(Notices(tx))));
        let tool = JobOutputTool::new(registry.clone());
        for size in [
            INLINE_OUTPUT_BYTES,
            INLINE_OUTPUT_BYTES + 1,
            OUTPUT_RING_BYTES + 1,
        ] {
            let job = registry.start("bash", "checks", move |_| async move {
                JobCompletion::completed(1, "x".repeat(size))
            });
            let notice = tokio::time::timeout(Duration::from_secs(2), rx.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(notice.job_id, job.id());
            assert_eq!(notice.status, JobStatus::Failed);
            assert_eq!(notice.detail.is_some(), size > OUTPUT_RING_BYTES);
            let args = json!({ "job_id": job.id() });
            let first = tool.execute(&context(), args.clone()).await;
            let result: Value = serde_json::from_str(first.content[0].as_text().unwrap()).unwrap();
            assert_eq!(result["job"]["exitCode"], 1);
            if size <= INLINE_OUTPUT_BYTES {
                assert_eq!(notice.inline_output, Some("x".repeat(size)));
                assert_eq!(result["output"], "");
            } else {
                assert!(notice.inline_output.is_none());
                assert_eq!(result["output"], "x".repeat(size.min(OUTPUT_RING_BYTES)));
                assert_eq!(result["outputTruncated"] == true, size > OUTPUT_RING_BYTES);
            }
            let second = tool.execute(&context(), args).await;
            let result: Value = serde_json::from_str(second.content[0].as_text().unwrap()).unwrap();
            assert_eq!(result["output"], "");
        }
    }

    #[tokio::test]
    async fn partial_read_preserves_notification_and_waiter_receives_short_result() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let registry = JobRegistry::new(Some(Arc::new(Notices(tx))));
        let tool = JobOutputTool::new(registry.clone());
        for wait in [false, true] {
            let (finish, ready) = tokio::sync::oneshot::channel();
            let job = registry.start("bash", "check", move |_| async move {
                ready.await.unwrap();
                JobCompletion::completed(0, "done")
            });
            job.append_output("started");
            let ctx = context();
            let read = tool.execute(&ctx, json!({ "job_id": job.id(), "wait": wait }));
            let (outcome, _) = tokio::join!(biased; read, async { finish.send(()).unwrap() });
            let result: Value =
                serde_json::from_str(outcome.content[0].as_text().unwrap()).unwrap();
            if wait {
                assert_eq!(result["job"]["status"], "completed");
                assert_eq!(result["output"], "starteddone");
            } else {
                assert_eq!(result["job"]["status"], "running");
                assert_eq!(result["output"], "started");
                let notice = tokio::time::timeout(Duration::from_secs(2), rx.recv())
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(notice.inline_output.as_deref(), Some("done"));
            }
        }
    }

    #[tokio::test]
    async fn foreground_owns_output_until_promoted() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let registry = JobRegistry::new(Some(Arc::new(Notices(tx))));
        let direct = registry.start_job("bash", "direct", None, true, |_| async {
            JobCompletion::completed(0, "direct result")
        });
        direct.wait().await;
        assert!(direct.promote_if_running(1024).is_none());
        assert_eq!(direct.read_new_output().0, "direct result");

        let (finish, wait) = tokio::sync::oneshot::channel();
        let slow = registry.start_job("bash", "slow", None, true, move |_| async move {
            wait.await.unwrap();
            JobCompletion::completed(0, "final result")
        });
        slow.append_output("first part");
        assert_eq!(slow.promote_if_running(1024).as_deref(), Some("first part"));
        finish.send(()).unwrap();
        let notice = tokio::time::timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(notice.job_id, slow.id());
        assert_eq!(notice.inline_output.as_deref(), Some("final result"));
    }

    #[tokio::test]
    async fn jobs_keep_output_and_notify_once() {
        let count = Arc::new(AtomicUsize::new(0));
        let registry = JobRegistry::new(Some(Arc::new(CountingNotifier {
            count: count.clone(),
        })));
        let job = registry.start("bash", "say hi", |job| async move {
            job.append_output("hello");
            JobCompletion::completed(0, "")
        });
        let id = job.id().to_string();
        job.wait().await;
        assert_eq!(job.status(), JobStatus::Completed);
        assert!(job.peek_tail(1024).contains("hello"));
        let list = JobListTool::new(registry.clone())
            .execute(&context(), json!({}))
            .await;
        assert!(list.content[0].as_text().unwrap().contains(&id));
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn killed_jobs_get_the_kill_cause_and_do_not_notify() {
        let count = Arc::new(AtomicUsize::new(0));
        let registry = JobRegistry::new(Some(Arc::new(CountingNotifier {
            count: count.clone(),
        })));
        let job = registry.start("bash", "wait", |job| async move {
            job.cancel_token().cancelled().await;
            JobCompletion::completed(0, "")
        });
        registry.kill(job.id(), true).unwrap();
        job.wait().await;
        assert_eq!(job.status(), JobStatus::Killed);
        assert_eq!(job.snapshot()["cause"], "kill");
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn job_output_reads_incrementally() {
        let registry = JobRegistry::new(None);
        let job = registry.start("bash", "lines", |job| async move {
            job.append_output("one\n");
            job.append_output("two\n");
            JobCompletion::completed(0, "")
        });
        job.wait().await;
        let tool = JobOutputTool::new(registry.clone());
        let first = tool
            .execute(&context(), json!({ "job_id": job.id() }))
            .await;
        assert!(first.content[0].as_text().unwrap().contains("one"));
        let second = tool
            .execute(&context(), json!({ "job_id": job.id() }))
            .await;
        assert!(!second.content[0].as_text().unwrap().contains("one"));
    }

    #[tokio::test]
    async fn job_output_wait_stops_on_cancel() {
        let registry = JobRegistry::new(None);
        let job = registry.start("bash", "sleep", |job| async move {
            let cancel = job.cancel_token();
            tokio::select! {
                _ = cancel.cancelled() => JobCompletion::killed(),
                _ = tokio::time::sleep(Duration::from_secs(30)) => JobCompletion::completed(0, ""),
            }
        });
        let cancel = tokio_util::sync::CancellationToken::new();
        let token = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            token.cancel();
        });
        let mut ctx = context();
        ctx.cancel = Some(cancel);
        let started = std::time::Instant::now();
        let outcome = JobOutputTool::new(registry.clone())
            .execute(
                &ctx,
                json!({ "job_id": job.id(), "wait": true, "timeout_ms": 30_000 }),
            )
            .await;
        assert!(outcome.is_error);
        assert_eq!(outcome.error.unwrap().code, "ABORTED");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "abort took {:?}",
            started.elapsed()
        );
        job.wait().await;
        assert_eq!(job.status(), JobStatus::Killed);
    }

    #[tokio::test]
    async fn the_output_ring_reports_lossy_reads() {
        let registry = JobRegistry::new(None);
        let job = registry.start("bash", "big", |job| async move {
            let chunk = "a".repeat(OUTPUT_RING_BYTES + 10);
            job.append_output(&chunk);
            JobCompletion::completed(0, "")
        });
        job.wait().await;
        let (text, lossy) = job.read_new_output();
        assert!(lossy);
        assert_eq!(text.len(), OUTPUT_RING_BYTES);
    }
}
