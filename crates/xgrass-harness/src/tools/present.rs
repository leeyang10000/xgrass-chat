//! `present` tool: declare existing files as the current turn's deliverables.

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::host::FileErrorCode;
use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// Maximum files one call may declare, matching DSH's default.
const MAX_FILES: usize = 8;

/// `present` tool.
pub struct PresentTool;

impl PresentTool {
    fn invalid(message: impl Into<String>) -> ToolOutcome {
        ToolOutcome::failure("present", "INVALID_ARGUMENTS", message)
    }
}

#[async_trait]
impl Tool for PresentTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "present",
            "Declare existing files as final deliverables for the user. Hosts may show presented files only after your turn ends, so call it once the files are final. If the user needs to review files earlier, such as before a tool call that waits for their answer, link them in your message instead. Use it when the user needs a separate file, especially Office documents, spreadsheets, and slide decks; prefer your final response when that suffices. The user opens the current files; their contents are not copied.",
            json!({
                "type": "object",
                "properties": {
                    "files": {
                        "type": "array",
                        "description": "Usually the 1-2 most important deliverables; at most 4 per call.",
                        "minItems": 1,
                        "maxItems": MAX_FILES,
                        "items": {
                            "type": "object",
                            "additionalProperties": false,
                            "properties": {
                                "path": { "type": "string", "description": "Path of an existing regular file. Relative paths use the session working directory." },
                                "description": { "type": "string", "description": "Brief description for the user." }
                            },
                            "required": ["path"]
                        }
                    }
                },
                "required": ["files"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(raw) = args.get("files").and_then(Value::as_array) else {
            return Self::invalid("files must be an array");
        };
        if raw.is_empty() || raw.len() > MAX_FILES {
            return Self::invalid(format!("present accepts 1 to {MAX_FILES} files"));
        }
        let mut presented = Vec::with_capacity(raw.len());
        let mut lines = Vec::with_capacity(raw.len());
        for entry in raw {
            let Some(path) = entry.get("path").and_then(Value::as_str) else {
                return Self::invalid("each presented file needs a path");
            };
            let path = path.trim();
            if path.is_empty() {
                return Self::invalid("present requires a non-empty file path");
            }
            let description = match entry.get("description") {
                None | Some(Value::Null) => None,
                Some(Value::String(value)) => {
                    let value = value.trim();
                    if value.is_empty() {
                        None
                    } else {
                        Some(value.to_string())
                    }
                }
                Some(_) => {
                    return Self::invalid(format!("description for {path} must be a string"))
                }
            };
            let info = match ctx.host.file_info(path).await {
                Ok(info) => info,
                Err(error) => {
                    let message = match error.code {
                        FileErrorCode::NotFound => format!(
                            "Cannot present {path}: file not found. Check the path, create the file if needed, and retry once."
                        ),
                        _ => format!("Cannot present {path}: {}", error.message),
                    };
                    return ToolOutcome::failure("present", "FS_NOT_FOUND", message);
                }
            };
            if !info.is_file || info.is_dir {
                return ToolOutcome::failure(
                    "present",
                    "FS_NOT_REGULAR_FILE",
                    format!("Cannot present {path}: not a regular file"),
                );
            }
            let absolute = match ctx.host.canonical_path(path).await {
                Ok(path) => path,
                Err(error) => {
                    return ToolOutcome::failure(
                        "present",
                        "FS_NOT_FOUND",
                        format!("Cannot present {path}: {}", error.message),
                    )
                }
            };
            let absolute = absolute.to_string_lossy().into_owned();
            let mut file = json!({ "path": absolute });
            if let Some(description) = description {
                file["description"] = json!(description);
            }
            lines.push(format!("Presented {absolute}"));
            presented.push(file);
        }
        ToolOutcome::success(lines.join("\n")).with_meta(json!({ "files": presented }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    fn root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xgrass-present-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn ctx(root: &Path) -> ToolContext {
        ToolContext {
            call_id: "c1".into(),
            cwd: root.to_path_buf(),
            host: Arc::new(StdHostFs::new(root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    #[tokio::test]
    async fn present_reports_absolute_paths_and_descriptions() {
        let dir = root();
        std::fs::write(dir.join("report.md"), "# Report\n").unwrap();
        let outcome = PresentTool
            .execute(
                &ctx(&dir),
                json!({
                    "files": [
                        { "path": "report.md", "description": "Final report" },
                        { "path": "report.md" }
                    ]
                }),
            )
            .await;
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        let expected = std::fs::canonicalize(dir.join("report.md"))
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let text = outcome.content[0].as_text().unwrap();
        assert_eq!(text, format!("Presented {expected}\nPresented {expected}"));
        let meta = outcome.meta.expect("present meta");
        let files = meta["files"].as_array().expect("files array");
        assert_eq!(files.len(), 2);
        assert_eq!(files[0]["path"], expected);
        assert_eq!(files[0]["description"], "Final report");
        assert_eq!(files[1]["path"], expected);
        assert!(files[1].get("description").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn present_fails_for_missing_files_and_directories() {
        let dir = root();
        let outcome = PresentTool
            .execute(&ctx(&dir), json!({ "files": [{ "path": "missing.txt" }] }))
            .await;
        assert_eq!(outcome.error.unwrap().code, "FS_NOT_FOUND");
        assert!(outcome.content[0]
            .as_text()
            .unwrap()
            .contains("file not found"));

        std::fs::create_dir(dir.join("folder")).unwrap();
        let outcome = PresentTool
            .execute(&ctx(&dir), json!({ "files": [{ "path": "folder" }] }))
            .await;
        assert_eq!(outcome.error.unwrap().code, "FS_NOT_REGULAR_FILE");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn present_rejects_empty_and_oversized_lists() {
        let dir = root();
        let outcome = PresentTool
            .execute(&ctx(&dir), json!({ "files": [] }))
            .await;
        assert_eq!(outcome.error.unwrap().code, "INVALID_ARGUMENTS");

        let files: Vec<Value> = (0..=MAX_FILES)
            .map(|index| json!({ "path": format!("{index}.txt") }))
            .collect();
        let outcome = PresentTool
            .execute(&ctx(&dir), json!({ "files": files }))
            .await;
        assert_eq!(outcome.error.unwrap().code, "INVALID_ARGUMENTS");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
