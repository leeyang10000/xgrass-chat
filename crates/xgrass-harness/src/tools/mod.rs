//! Built-in harness tools.

pub mod date;
pub mod fs;
pub mod kb;
pub mod memory;
pub mod orchestrator;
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

/// Which optional tools a composition registers.
#[derive(Clone, Default)]
pub struct BuiltinToolOptions {
    /// Register the PowerShell tool.
    pub pwsh: bool,
    /// Register `read_image` (only when the routed model accepts images).
    pub read_image: bool,
    /// Jobs registry enabling background shells and the `job_*` tools.
    pub jobs: Option<Arc<JobRegistry>>,
}

impl BuiltinToolOptions {
    /// Defaults for the current platform.
    pub fn platform() -> Self {
        Self {
            pwsh: cfg!(windows),
            read_image: false,
            jobs: None,
        }
    }
}

/// Register every built-in filesystem/search/shell tool.
pub fn register_builtin_tools(pipeline: &mut ToolPipeline, options: BuiltinToolOptions) {
    pipeline.register(Arc::new(fs::ReadTool));
    pipeline.register(Arc::new(fs::WriteTool));
    pipeline.register(Arc::new(fs::EditTool));
    pipeline.register(Arc::new(fs::ApplyPatchTool));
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
