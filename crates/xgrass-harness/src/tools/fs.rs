//! Model-facing filesystem tools: read, write, edit, apply_patch, read_image.

use std::path::Path;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::host::FileErrorCode;
use crate::llm::{AttachmentRef, ContentBlock, ToolSchema};
use crate::tool::{Tool, ToolContext, ToolOutcome};

const READ_LINE_LIMIT: usize = 2000;
const READ_WINDOW_BYTES: usize = 50 * 1024;

fn arg_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, ToolOutcome> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(name_hint(key), format!("missing string argument \"{key}\"")))
}

fn arg_u64(args: &Value, key: &str) -> Option<u64> {
    args.get(key).and_then(Value::as_u64)
}

fn arg_bool(args: &Value, key: &str) -> bool {
    args.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn invalid(tool: &str, message: impl Into<String>) -> ToolOutcome {
    ToolOutcome::failure(tool, "INVALID_ARGUMENTS", message)
}

fn name_hint(key: &str) -> &str {
    if key == "file_path" {
        "read"
    } else {
        "tool"
    }
}

fn file_error(tool: &str, code: &str, error: crate::host::FileError) -> ToolOutcome {
    let message = match &error.path {
        Some(path) => format!("{code}: {}: {}", path.display(), error.message),
        None => format!("{code}: {}", error.message),
    };
    ToolOutcome::failure(tool, code, message)
}

fn map_file_code(error: &crate::host::FileError, read: bool) -> &'static str {
    match error.code {
        FileErrorCode::NotFound if read => "FS_NOT_FOUND",
        FileErrorCode::PermissionDenied => "FS_PERMISSION_DENIED",
        FileErrorCode::InvalidPath => "FS_INVALID_PATH",
        _ if read => "FS_READ_FAILED",
        _ => "FS_WRITE_FAILED",
    }
}

fn display_path(host: &dyn crate::host::HostFs, path: &Path) -> String {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        host.cwd().join(path)
    };
    let display = absolute
        .strip_prefix(host.cwd())
        .unwrap_or(&absolute)
        .to_string_lossy()
        .replace('\\', "/");
    if display.is_empty() {
        ".".to_string()
    } else {
        display
    }
}

/// `read` tool.
pub struct ReadTool;

#[async_trait]
impl Tool for ReadTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "read",
            "Read a text file as line-numbered content. PDF, DOCX, XLSX and PPTX files are converted to text by the bundled Python runtime; use `read_image` for images. For a large file pass `offset` and `limit` to read just the range you need. The line-number prefix is not part of the file; never include it in `edit` or `apply_patch` text.",
            json!({
                "type": "object",
                "properties": {
                    "file_path": { "type": "string", "description": "Path to read, resolved by the filesystem backend." },
                    "offset": { "type": "number", "description": "1-based first line to return. Defaults to 1." },
                    "limit": { "type": "number", "description": "Maximum number of lines to return. Defaults to 2000." }
                },
                "required": ["file_path"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let path = match arg_str(&args, "file_path") {
            Ok(path) => path,
            Err(outcome) => return outcome,
        };
        let offset = arg_u64(&args, "offset").unwrap_or(1).max(1) as usize;
        let limit = arg_u64(&args, "limit")
            .unwrap_or(READ_LINE_LIMIT as u64)
            .clamp(1, READ_LINE_LIMIT as u64) as usize;
        let document = document_kind(path);
        let text = if document.is_some() {
            match read_document(ctx, path).await {
                Ok(text) => text,
                Err(outcome) => return outcome,
            }
        } else {
            match ctx.host.read_text_file(path).await {
                Ok(text) => text,
                Err(error) => {
                    let code = map_file_code(&error, true);
                    return file_error("read", code, error);
                }
            }
        };
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        if total == 0 {
            let display = display_path(ctx.host.as_ref(), Path::new(path));
            return ToolOutcome::success(format!(
                "<path>{display}</path>\n<type>file</type>\n<content>\n</content>\nEnd of file - total 0 lines"
            ));
        }
        if offset > total {
            return ToolOutcome::failure(
                "read",
                "FS_NOT_FOUND",
                format!("offset {offset} is beyond the end of the file ({total} lines)"),
            );
        }
        let start = offset - 1;
        let end = (start + limit).min(total);
        let display = display_path(ctx.host.as_ref(), Path::new(path));
        let mut content = String::new();
        let mut bytes = 0usize;
        let mut capped = false;
        for (index, line) in lines[start..end].iter().enumerate() {
            let line = truncate_line(line);
            let entry = format!("{}: {}\n", start + index + 1, line);
            if bytes + entry.len() > READ_WINDOW_BYTES {
                capped = true;
                break;
            }
            bytes += entry.len();
            content.push_str(&entry);
        }
        let note = if capped {
            format!(
                "Output capped at {READ_WINDOW_BYTES} bytes. Use offset={} to continue.",
                start + 1 + content.lines().count()
            )
        } else if end < total {
            format!(
                "Showing lines {}-{} of {total}. Use offset={} to continue.",
                start + 1,
                end,
                end + 1
            )
        } else {
            format!("End of file - total {total} lines")
        };
        ToolOutcome::success(format!(
            "<path>{display}</path>\n<type>file</type>\n<content>\n{content}</content>\n{note}"
        ))
    }
}

fn truncate_line(line: &str) -> String {
    if line.chars().count() <= READ_LINE_LIMIT {
        return line.to_string();
    }
    let truncated: String = line.chars().take(READ_LINE_LIMIT).collect();
    format!("{truncated}... (line truncated to {READ_LINE_LIMIT} chars)")
}

/// Extensions the `read` tool converts with the bundled Python runtime.
fn document_kind(path: &str) -> Option<&'static str> {
    let extension = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "pdf" => Some("PDF"),
        "docx" => Some("DOCX"),
        "xlsx" => Some("XLSX"),
        "pptx" => Some("PPTX"),
        _ => None,
    }
}

const DOCUMENT_EXTRACT_SCRIPT: &str = include_str!("extract_document.py");
const DOCUMENT_EXTRACT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// Run the bundled Python extractor and return its UTF-8 text.
async fn read_document(ctx: &ToolContext, path: &str) -> Result<String, ToolOutcome> {
    let kind = document_kind(path).unwrap_or("document");
    let Some(runtime) = ctx.host.runtime() else {
        return Err(ToolOutcome::failure(
            "read",
            "RUNTIME_UNAVAILABLE",
            format!(
                "cannot extract {kind} text: the bundled Python runtime is not ready yet. \
                 Finish the first-run runtime setup, or convert {path} to text."
            ),
        ));
    };
    let Some(python) = runtime.python.clone().filter(|python| python.is_file()) else {
        return Err(ToolOutcome::failure(
            "read",
            "RUNTIME_UNAVAILABLE",
            format!(
                "cannot extract {kind} text: the bundled Python runtime is not ready yet. \
                 Finish the first-run runtime setup, or convert {path} to text."
            ),
        ));
    };
    let absolute = ctx.host.absolute_path(path);
    let mut command = tokio::process::Command::new(&python);
    command
        .arg("-c")
        .arg(DOCUMENT_EXTRACT_SCRIPT)
        .arg(&absolute)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .env("PYTHONIOENCODING", "utf-8")
        .env("PYTHONUTF8", "1")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH");
    if let Some(venv) = &runtime.virtual_env {
        command.env("VIRTUAL_ENV", venv);
    }
    #[cfg(windows)]
    command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW

    let output = match tokio::time::timeout(DOCUMENT_EXTRACT_TIMEOUT, command.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            return Err(ToolOutcome::failure(
                "read",
                "DOCUMENT_EXTRACT_FAILED",
                format!("cannot run the bundled Python for {path}: {error}"),
            ))
        }
        Err(_) => {
            return Err(ToolOutcome::failure(
                "read",
                "DOCUMENT_EXTRACT_FAILED",
                format!(
                    "extracting {path} exceeded {} seconds",
                    DOCUMENT_EXTRACT_TIMEOUT.as_secs()
                ),
            ))
        }
    };
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        let detail = if detail.is_empty() {
            format!("python exited with {}", output.status)
        } else {
            detail.to_string()
        };
        return Err(ToolOutcome::failure(
            "read",
            "DOCUMENT_EXTRACT_FAILED",
            format!("could not extract text from {path}: {detail}"),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// `write` tool.
pub struct WriteTool;

#[async_trait]
impl Tool for WriteTool {
    fn schema(&self) -> ToolSchema {
        sandboxed_schema(
            "write",
            "Create a new file or deliberately replace one completely. For changes to an existing file prefer `edit` or `apply_patch`.",
            json!({
                "type": "object",
                "properties": {
                    "file_path": { "type": "string", "description": "Path to write, resolved by the filesystem backend. Provide `file_path` before `content` in the arguments." },
                    "content": { "type": "string", "description": "Full UTF-8 text content to write." }
                },
                "required": ["file_path", "content"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let path = match arg_str(&args, "file_path") {
            Ok(path) => path,
            Err(outcome) => return outcome,
        };
        let content = match arg_str(&args, "content") {
            Ok(content) => content,
            Err(outcome) => return outcome,
        };
        match ctx.host.write_file(path, content.as_bytes()).await {
            Ok(()) => ToolOutcome::success(format!(
                "Wrote {} bytes to {}",
                content.len(),
                display_path(ctx.host.as_ref(), Path::new(path))
            )),
            Err(error) => {
                let code = map_file_code(&error, false);
                file_error("write", code, error)
            }
        }
    }
}

/// `edit` tool.
pub struct EditTool;

#[async_trait]
impl Tool for EditTool {
    fn schema(&self) -> ToolSchema {
        sandboxed_schema(
            "edit",
            "Edit an existing UTF-8 text file by replacing literal text. Read the file first. `old_string` must match exactly, including whitespace and indentation, and be unique: add surrounding lines when it is not.",
            json!({
                "type": "object",
                "properties": {
                    "file_path": { "type": "string", "description": "Path to edit, resolved by the filesystem backend. Provide `file_path` before `old_string` and `new_string` in the arguments." },
                    "old_string": { "type": "string", "description": "Literal text to replace." },
                    "new_string": { "type": "string", "description": "Literal replacement text. Use an empty string to delete the match." },
                    "replace_all": { "type": "boolean", "description": "Replace all matches. Defaults to false; when false, old_string must appear exactly once." }
                },
                "required": ["file_path", "old_string", "new_string"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let path = match arg_str(&args, "file_path") {
            Ok(path) => path,
            Err(outcome) => return outcome,
        };
        let old = match arg_str(&args, "old_string") {
            Ok(old) => old,
            Err(outcome) => return outcome,
        };
        let new = match arg_str(&args, "new_string") {
            Ok(new) => new,
            Err(outcome) => return outcome,
        };
        let replace_all = arg_bool(&args, "replace_all");
        if old.is_empty() {
            return ToolOutcome::failure(
                "edit",
                "INVALID_ARGUMENTS",
                "old_string must not be empty",
            );
        }
        // Parallel workers share one workspace: hold the file's lock from the
        // read to the write so a concurrent edit cannot be silently dropped.
        let _guard = super::path_lock::lock(&ctx.host.absolute_path(path)).await;
        let text = match ctx.host.read_text_file(path).await {
            Ok(text) => text,
            Err(error) => {
                let code = map_file_code(&error, true);
                return file_error("edit", code, error);
            }
        };
        let count = text.matches(old).count();
        if count == 0 {
            return ToolOutcome::failure(
                "edit",
                "EDIT_NOT_FOUND",
                format!("old_string was not found in {path}"),
            );
        }
        if count > 1 && !replace_all {
            return ToolOutcome::failure(
                "edit",
                "EDIT_MULTIPLE_MATCHES",
                format!(
                    "old_string appears {count} times in {path}; add context or set replace_all"
                ),
            );
        }
        let updated = if replace_all {
            text.replace(old, new)
        } else {
            text.replacen(old, new, 1)
        };
        match ctx.host.write_file(path, updated.as_bytes()).await {
            Ok(()) => ToolOutcome::success(format!(
                "Edited {} ({} replacement{})",
                display_path(ctx.host.as_ref(), Path::new(path)),
                if replace_all { count } else { 1 },
                if replace_all && count != 1 { "s" } else { "" }
            )),
            Err(error) => {
                let code = map_file_code(&error, false);
                file_error("edit", code, error)
            }
        }
    }
}

fn sandboxed_schema(name: &str, description: &str, mut parameters: Value) -> ToolSchema {
    if let Some(properties) = parameters
        .get_mut("properties")
        .and_then(Value::as_object_mut)
    {
        properties.insert(
            "sandbox_permissions".into(),
            json!({
                "type": "string",
                "enum": ["read-only", "workspace-write", "danger-full-access"],
                "description": "Request a stronger sandbox mode for this call. A request at or below the current mode is a no-op; a stronger mode requires user approval and a non-empty justification."
            }),
        );
        properties.insert(
            "justification".into(),
            json!({
                "type": "string",
                "description": "One-sentence reason shown to the user when requesting stronger sandbox permissions."
            }),
        );
    }
    ToolSchema::new(name, description, parameters)
}

/// `apply_patch` tool.
pub struct ApplyPatchTool;

#[async_trait]
impl Tool for ApplyPatchTool {
    fn schema(&self) -> ToolSchema {
        sandboxed_schema(
            "apply_patch",
            "Create, update, delete, or move UTF-8 text files with one patch; prefer it over multiple edit calls when a change spans several files or separated regions. Context lines must match the current file exactly. Operations run in order and stop at the first failure: each file is written whole or not at all, but files applied before the failure stay changed. If it fails, re-read that region once and resubmit only the failed file and the ones after it, never the whole patch.",
            json!({
                "type": "object",
                "properties": {
                    "input": { "type": "string", "description": "Patch text: start with *** Begin Patch and end with *** End Patch. Use *** Add File: path with + lines; *** Update File: path, optionally followed by *** Move to: path, with @@ or @@ context and space-prefixed context, + added, or - removed lines; *** End of File anchors the last hunk to the file end. Use *** Delete File: path to delete. Paths are relative to the Session working directory." }
                },
                "required": ["input"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let input = match arg_str(&args, "input") {
            Ok(input) => input,
            Err(outcome) => return outcome,
        };
        let operations = match parse_patch(input) {
            Ok(operations) => operations,
            Err(message) => return ToolOutcome::failure("apply_patch", "PATCH_INVALID", message),
        };
        // Lock every file the patch touches, in a fixed order, before the
        // first read; concurrent patches on the same file then run one at a time.
        let touched: Vec<std::path::PathBuf> = operations
            .iter()
            .flat_map(|operation| match operation {
                PatchOp::Add { path, .. } | PatchOp::Delete { path } => {
                    vec![ctx.host.absolute_path(path)]
                }
                PatchOp::Update { path, move_to, .. } => {
                    let mut paths = vec![ctx.host.absolute_path(path)];
                    if let Some(target) = move_to {
                        paths.push(ctx.host.absolute_path(target));
                    }
                    paths
                }
            })
            .collect();
        let _guards = super::path_lock::lock_many(&touched).await;
        let mut applied: Vec<String> = Vec::new();
        for operation in operations {
            match apply_operation(ctx, &operation).await {
                Ok(()) => applied.push(operation_path(&operation)),
                Err(message) => {
                    let note = if applied.is_empty() {
                        "No earlier operation in this patch was applied.".to_string()
                    } else {
                        format!("Already applied, do not resend: {}.", applied.join(", "))
                    };
                    let message = message.strip_suffix('.').unwrap_or(&message);
                    return ToolOutcome::failure(
                        "apply_patch",
                        "PATCH_FAILED",
                        format!("{message}. {note}"),
                    );
                }
            }
        }
        ToolOutcome::success("Applied patch")
    }
}

/// Every path an `apply_patch` input touches, including the move target of an
/// update. Invalid patches yield their parse error so callers can skip capture.
pub(crate) fn patch_paths(input: &str) -> Result<Vec<String>, String> {
    let operations = parse_patch(input)?;
    let mut paths = Vec::new();
    for operation in operations {
        match operation {
            PatchOp::Add { path, .. } | PatchOp::Delete { path } => paths.push(path),
            PatchOp::Update { path, move_to, .. } => {
                paths.push(path);
                if let Some(target) = move_to {
                    paths.push(target);
                }
            }
        }
    }
    Ok(paths)
}

enum PatchOp {
    Add {
        path: String,
        lines: Vec<String>,
    },
    Delete {
        path: String,
    },
    Update {
        path: String,
        move_to: Option<String>,
        hunks: Vec<Hunk>,
    },
}

fn operation_path(operation: &PatchOp) -> String {
    match operation {
        PatchOp::Add { path, .. } | PatchOp::Delete { path } => path.clone(),
        PatchOp::Update { path, move_to, .. } => move_to.clone().unwrap_or_else(|| path.clone()),
    }
}

struct Hunk {
    lines: Vec<(char, String)>,
    end_of_file: bool,
}

fn parse_patch(input: &str) -> Result<Vec<PatchOp>, String> {
    let lines: Vec<&str> = input.lines().collect();
    if lines.first().map(|line| line.trim()) != Some("*** Begin Patch") {
        return Err("patch must start with *** Begin Patch".into());
    }
    if lines.last().map(|line| line.trim()) != Some("*** End Patch") {
        return Err("patch must end with *** End Patch".into());
    }
    let mut operations = Vec::new();
    let mut index = 1;
    while index < lines.len() - 1 {
        let line = lines[index];
        if let Some(path) = line.strip_prefix("*** Add File: ") {
            index += 1;
            let mut content = Vec::new();
            while index < lines.len() - 1 && !lines[index].starts_with("*** ") {
                let entry = lines[index];
                content.push(entry.strip_prefix('+').unwrap_or(entry).to_string());
                index += 1;
            }
            operations.push(PatchOp::Add {
                path: path.to_string(),
                lines: content,
            });
        } else if let Some(path) = line.strip_prefix("*** Delete File: ") {
            operations.push(PatchOp::Delete {
                path: path.to_string(),
            });
            index += 1;
        } else if let Some(path) = line.strip_prefix("*** Update File: ") {
            index += 1;
            let mut move_to = None;
            if index < lines.len() - 1 {
                if let Some(target) = lines[index].strip_prefix("*** Move to: ") {
                    move_to = Some(target.to_string());
                    index += 1;
                }
            }
            let mut hunks: Vec<Hunk> = Vec::new();
            let mut current: Option<Hunk> = None;
            while index < lines.len() - 1 {
                let entry = lines[index];
                if entry.starts_with("*** ") && !entry.starts_with("*** End of File") {
                    break;
                }
                if entry.starts_with("@@") {
                    if let Some(hunk) = current.take() {
                        hunks.push(hunk);
                    }
                    current = Some(Hunk {
                        lines: Vec::new(),
                        end_of_file: false,
                    });
                } else if entry == "*** End of File" {
                    if let Some(hunk) = current.as_mut() {
                        hunk.end_of_file = true;
                    }
                } else {
                    let hunk = current
                        .as_mut()
                        .ok_or_else(|| "patch hunk line before its @@ header".to_string())?;
                    let mut chars = entry.chars();
                    let prefix = chars.next().unwrap_or(' ');
                    let rest = chars.as_str().to_string();
                    match prefix {
                        ' ' | '+' | '-' => hunk.lines.push((prefix, rest)),
                        _ => hunk.lines.push((' ', entry.to_string())),
                    }
                }
                index += 1;
            }
            if let Some(hunk) = current.take() {
                hunks.push(hunk);
            }
            if hunks.is_empty() {
                return Err(format!("update for {path} has no hunks"));
            }
            operations.push(PatchOp::Update {
                path: path.to_string(),
                move_to,
                hunks,
            });
        } else if line.trim().is_empty() {
            index += 1;
        } else {
            return Err(format!("unrecognized patch line: {line}"));
        }
    }
    Ok(operations)
}

async fn apply_operation(ctx: &ToolContext, operation: &PatchOp) -> Result<(), String> {
    match operation {
        PatchOp::Add { path, lines } => {
            let mut content = lines.join("\n");
            if !content.is_empty() {
                content.push('\n');
            }
            ctx.host
                .write_new_file(path, content.as_bytes())
                .await
                .map_err(|error| format!("add {path}: {}", error.message))
        }
        PatchOp::Delete { path } => ctx
            .host
            .remove(path)
            .await
            .map_err(|error| format!("delete {path}: {}", error.message)),
        PatchOp::Update {
            path,
            move_to,
            hunks,
        } => {
            let text = ctx
                .host
                .read_text_file(path)
                .await
                .map_err(|error| format!("read {path}: {}", error.message))?;
            let had_trailing_newline = text.ends_with('\n');
            let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
            for hunk in hunks {
                apply_hunk(&mut lines, hunk, path)?;
            }
            let mut updated = lines.join("\n");
            if had_trailing_newline {
                updated.push('\n');
            }
            let target = move_to.as_deref().unwrap_or(path);
            if move_to.is_some() {
                ctx.host
                    .write_new_file(target, updated.as_bytes())
                    .await
                    .map_err(|error| format!("move {path} -> {target}: {}", error.message))?;
                ctx.host
                    .remove(path)
                    .await
                    .map_err(|error| format!("remove {path}: {}", error.message))?;
            } else {
                ctx.host
                    .write_file(path, updated.as_bytes())
                    .await
                    .map_err(|error| format!("write {path}: {}", error.message))?;
            }
            Ok(())
        }
    }
}

fn apply_hunk(lines: &mut Vec<String>, hunk: &Hunk, path: &str) -> Result<(), String> {
    let old: Vec<String> = hunk
        .lines
        .iter()
        .filter(|(prefix, _)| *prefix == ' ' || *prefix == '-')
        .map(|(_, text)| text.clone())
        .collect();
    let new: Vec<String> = hunk
        .lines
        .iter()
        .filter(|(prefix, _)| *prefix == ' ' || *prefix == '+')
        .map(|(_, text)| text.clone())
        .collect();
    if old.is_empty() {
        return Err(format!("empty hunk in {path}"));
    }
    let mut matches = Vec::new();
    if old.len() <= lines.len() {
        for start in 0..=lines.len() - old.len() {
            if lines[start..start + old.len()] == old[..] {
                matches.push(start);
            }
        }
    }
    if hunk.end_of_file {
        matches.retain(|start| *start + old.len() == lines.len());
    }
    let start = match matches.len() {
        0 => return Err(format!("hunk context was not found in {path}")),
        1 => matches[0],
        _ => return Err(format!("hunk context is ambiguous in {path}")),
    };
    lines.splice(start..start + old.len(), new);
    Ok(())
}

/// `read_image` tool.
pub struct ReadImageTool;

#[async_trait]
impl Tool for ReadImageTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "read_image",
            "Read a PNG/JPEG/WebP/GIF file and return the image itself. Large images are downscaled automatically; do not install image libraries or create thumbnails to inspect an image.",
            json!({
                "type": "object",
                "properties": {
                    "file_path": { "type": "string", "description": "Path to the image file, resolved by the filesystem backend." }
                },
                "required": ["file_path"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let path = match arg_str(&args, "file_path") {
            Ok(path) => path,
            Err(outcome) => return outcome,
        };
        let bytes = match ctx.host.read_binary_file(path).await {
            Ok(bytes) => bytes,
            Err(error) => {
                let code = map_file_code(&error, true);
                return file_error("read_image", code, error);
            }
        };
        let (media_type, extension) = match sniff_image(&bytes) {
            Some(value) => value,
            None => {
                return ToolOutcome::failure(
                    "read_image",
                    "INVALID_IMAGE",
                    format!("{path} is not a PNG, JPEG, WebP or GIF image"),
                )
            }
        };
        use base64::Engine;
        let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
        let display = display_path(ctx.host.as_ref(), Path::new(path));
        let attachment = AttachmentRef {
            id: uuid::Uuid::new_v4().to_string(),
            media_type: Some(media_type.to_string()),
            bytes: Some(bytes.len() as u64),
            path: Some(display.clone()),
            width: None,
            height: None,
            data: Some(data),
            extra: Default::default(),
        };
        let _ = extension;
        ToolOutcome::blocks(vec![
            ContentBlock::text(format!(
                "Read image {display} ({media_type}, {} bytes).",
                bytes.len()
            )),
            ContentBlock::Image {
                attachment,
                offloaded: None,
            },
        ])
    }
}

/// Detect PNG/JPEG/GIF/WebP from magic bytes. `None` if the payload is not a
/// raster the `read_image` tool and direct-inline path accept.
pub fn sniff_image(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some(("image/png", "png"));
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(("image/jpeg", "jpg"));
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some(("image/gif", "gif"));
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some(("image/webp", "webp"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use std::sync::Arc;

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

    fn root() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("xgrass-fs-tools-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn read_numbers_lines_and_reports_the_tail() {
        let dir = root();
        std::fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        let outcome = ReadTool
            .execute(
                &ctx(&dir),
                json!({ "file_path": "a.txt", "offset": 2, "limit": 1 }),
            )
            .await;
        let text = outcome.content[0].as_text().unwrap();
        assert!(text.contains("2: two"));
        assert!(text.contains("Showing lines 2-2 of 3. Use offset=3 to continue."));
        let outcome = ReadTool
            .execute(&ctx(&dir), json!({ "file_path": "a.txt" }))
            .await;
        assert!(outcome.content[0]
            .as_text()
            .unwrap()
            .contains("End of file - total 3 lines"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn read_reports_a_missing_runtime_for_documents() {
        let dir = root();
        std::fs::write(dir.join("report.pdf"), b"%PDF-1.4\n").unwrap();
        let outcome = ReadTool
            .execute(&ctx(&dir), json!({ "file_path": "report.pdf" }))
            .await;
        let error = outcome.error.expect("documents need the runtime");
        assert_eq!(error.code, "RUNTIME_UNAVAILABLE");
        assert!(error
            .reason
            .as_deref()
            .unwrap_or_default()
            .contains("bundled Python runtime"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn document_extensions_are_recognised_case_insensitively() {
        assert_eq!(document_kind("a.PDF"), Some("PDF"));
        assert_eq!(document_kind("b.docx"), Some("DOCX"));
        assert_eq!(document_kind("c.xlsx"), Some("XLSX"));
        assert_eq!(document_kind("d.pptx"), Some("PPTX"));
        assert!(document_kind("e.txt").is_none());
    }

    #[tokio::test]
    async fn write_and_edit_follow_literal_semantics() {
        let dir = root();
        WriteTool
            .execute(
                &ctx(&dir),
                json!({ "file_path": "b.txt", "content": "hello world\nhello" }),
            )
            .await;
        let outcome = EditTool
            .execute(
                &ctx(&dir),
                json!({ "file_path": "b.txt", "old_string": "hello", "new_string": "hi" }),
            )
            .await;
        assert_eq!(outcome.error.unwrap().code, "EDIT_MULTIPLE_MATCHES");
        let outcome = EditTool
            .execute(
                &ctx(&dir),
                json!({ "file_path": "b.txt", "old_string": "hello", "new_string": "hi", "replace_all": true }),
            )
            .await;
        assert!(outcome.error.is_none());
        assert_eq!(
            std::fs::read_to_string(dir.join("b.txt")).unwrap(),
            "hi world\nhi"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn parallel_edits_to_one_file_all_land() {
        let dir = root();
        let lines: Vec<String> = (0..24).map(|index| format!("line-{index}-old")).collect();
        std::fs::write(dir.join("shared.txt"), lines.join("\n")).unwrap();
        let mut tasks = Vec::new();
        for index in 0..24 {
            let dir = dir.clone();
            tasks.push(tokio::spawn(async move {
                EditTool
                    .execute(
                        &ctx(&dir),
                        json!({
                            "file_path": dir.join("shared.txt").to_string_lossy(),
                            "old_string": format!("line-{index}-old"),
                            "new_string": format!("line-{index}-new"),
                        }),
                    )
                    .await
            }));
        }
        for task in tasks {
            let outcome = task.await.unwrap();
            assert!(outcome.error.is_none(), "{:?}", outcome.error);
        }
        let text = std::fs::read_to_string(dir.join("shared.txt")).unwrap();
        for index in 0..24 {
            assert!(
                text.contains(&format!("line-{index}-new")),
                "lost edit {index}"
            );
            assert!(
                !text.contains(&format!("line-{index}-old")),
                "stale line {index}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn parallel_patches_to_one_file_all_land() {
        let dir = root();
        let lines: Vec<String> = (0..12).map(|index| format!("row-{index}-old")).collect();
        std::fs::write(dir.join("table.txt"), format!("{}\n", lines.join("\n"))).unwrap();
        let mut tasks = Vec::new();
        for index in 0..12 {
            let dir = dir.clone();
            tasks.push(tokio::spawn(async move {
                let patch = format!(
                    "*** Begin Patch\n*** Update File: {}\n@@\n-row-{index}-old\n+row-{index}-new\n*** End Patch",
                    dir.join("table.txt").to_string_lossy()
                );
                ApplyPatchTool
                    .execute(&ctx(&dir), json!({ "input": patch }))
                    .await
            }));
        }
        for task in tasks {
            let outcome = task.await.unwrap();
            assert!(outcome.error.is_none(), "{:?}", outcome.error);
        }
        let text = std::fs::read_to_string(dir.join("table.txt")).unwrap();
        for index in 0..12 {
            assert!(
                text.contains(&format!("row-{index}-new")),
                "lost patch {index}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn apply_patch_adds_updates_and_deletes() {
        let dir = root();
        let patch = "*** Begin Patch\n*** Add File: one.txt\n+hello\n+world\n*** Update File: one.txt\n@@\n hello\n-world\n+there\n*** Add File: two.txt\n+second\n*** Delete File: two.txt\n*** End Patch";
        let outcome = ApplyPatchTool
            .execute(&ctx(&dir), json!({ "input": patch }))
            .await;
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        assert_eq!(
            std::fs::read_to_string(dir.join("one.txt")).unwrap(),
            "hello\nthere\n"
        );
        assert!(!dir.join("two.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn apply_patch_failure_names_operations_that_already_applied() {
        let dir = root();
        let patch = "*** Begin Patch\n*** Add File: first.txt\n+ok\n*** Update File: missing.txt\n@@\n-old\n+new\n*** End Patch";
        let outcome = ApplyPatchTool
            .execute(&ctx(&dir), json!({ "input": patch }))
            .await;
        let reason = outcome.error.unwrap().reason.unwrap();
        assert!(reason.contains("Already applied"), "{reason}");
        assert!(reason.contains("first.txt"), "{reason}");
        assert!(dir.join("first.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn apply_patch_failure_on_first_operation_says_none_applied() {
        let dir = root();
        let patch = "*** Begin Patch\n*** Update File: missing.txt\n@@\n-old\n+new\n*** End Patch";
        let outcome = ApplyPatchTool
            .execute(&ctx(&dir), json!({ "input": patch }))
            .await;
        let reason = outcome.error.unwrap().reason.unwrap();
        assert!(reason.contains("No earlier operation"), "{reason}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn coding_tool_descriptions_guide_selection_and_edits() {
        assert!(ReadTool
            .schema()
            .description
            .contains("line-number prefix is not part of the file"));
        assert!(WriteTool
            .schema()
            .description
            .contains("prefer `edit` or `apply_patch`"));
        assert!(EditTool.schema().description.contains("must match exactly"));
        assert!(ApplyPatchTool
            .schema()
            .description
            .contains("Context lines must match"));
    }

    #[tokio::test]
    async fn read_image_sniffs_magic_bytes() {
        let dir = root();
        std::fs::write(
            dir.join("p.png"),
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 1, 2, 3],
        )
        .unwrap();
        let outcome = ReadImageTool
            .execute(&ctx(&dir), json!({ "file_path": "p.png" }))
            .await;
        assert!(outcome.error.is_none());
        assert!(
            outcome.content.iter().any(
                |block| matches!(block, ContentBlock::Text { text } if text.contains("p.png"))
            ),
            "read_image should caption the path: {:?}",
            outcome.content
        );
        match outcome
            .content
            .iter()
            .find(|block| matches!(block, ContentBlock::Image { .. }))
        {
            Some(ContentBlock::Image { attachment, .. }) => {
                assert_eq!(attachment.media_type.as_deref(), Some("image/png"));
                assert!(attachment.data.is_some());
            }
            _ => panic!("expected an image block"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
