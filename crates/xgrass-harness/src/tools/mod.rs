//! Built-in harness tools.

pub mod app;
pub mod date;
pub mod fs;
pub mod kb;
pub mod memory;
pub mod orchestrator;
pub mod path_lock;
pub mod present;
pub mod product;
pub mod sandbox_gate;
pub mod search;
pub mod shell;
pub mod work_models;
pub mod worker;

use std::sync::Arc;

use crate::jobs::JobRegistry;
use crate::tool::ToolPipeline;
use crate::workspace_changes::{TurnRecorder, WorkspaceChangesGate};

/// Which optional tools a composition registers.
#[derive(Clone, Default)]
pub struct BuiltinToolOptions {
    /// Register the PowerShell tool.
    pub pwsh: bool,
    /// Register `read_image`. Lead and workers always expose it so attachment
    /// paths from `imageRead=tool` can be inspected.
    pub read_image: bool,
    /// Jobs registry enabling background shells and the `job_*` tools.
    pub jobs: Option<Arc<JobRegistry>>,
    /// Shared turn recorder whose gate captures file-tool targets before they
    /// mutate files.
    pub workspace_changes: Option<Arc<TurnRecorder>>,
}

impl BuiltinToolOptions {
    /// Defaults for the current platform.
    pub fn platform() -> Self {
        Self {
            pwsh: cfg!(windows),
            read_image: true,
            jobs: None,
            workspace_changes: None,
        }
    }
}

/// Register every built-in filesystem/search/shell tool.
pub fn register_builtin_tools(pipeline: &mut ToolPipeline, options: BuiltinToolOptions) {
    pipeline.register(Arc::new(fs::ReadTool));
    pipeline.register(Arc::new(fs::WriteTool));
    pipeline.register(Arc::new(fs::EditTool));
    pipeline.register(Arc::new(fs::ApplyPatchTool));
    if let Some(recorder) = options.workspace_changes.clone() {
        pipeline.add_gate(Arc::new(WorkspaceChangesGate::new(recorder)));
    }
    pipeline.register(Arc::new(present::PresentTool));
    pipeline.register(Arc::new(search::GlobTool));
    pipeline.register(Arc::new(search::GrepTool));
    pipeline.register(Arc::new(shell::BashTool::new(options.jobs.clone())));
    if options.pwsh {
        pipeline.register(Arc::new(shell::PwshTool::new(options.jobs.clone())));
    }
    if options.read_image {
        pipeline.register(Arc::new(fs::ReadImageTool));
    }
    if let Some(jobs) = options.jobs.clone() {
        crate::jobs::register_job_tools(pipeline, jobs);
    }
}

/// Build a pipeline with the default built-in tools and no gates.
pub fn builtin_pipeline(options: BuiltinToolOptions) -> ToolPipeline {
    let mut pipeline = ToolPipeline::new();
    register_builtin_tools(&mut pipeline, options);
    pipeline
}
