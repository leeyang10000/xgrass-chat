//! Search tools: `glob` and `grep`, implemented in-process with `ignore`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use globset::{Glob, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use regex::Regex;
use serde_json::{json, Value};

use crate::host::HostFs;
use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

const GLOB_MAX_RESULTS: usize = 100;
const GREP_MAX_MATCHES: usize = 250;
const LINE_MAX_BYTES: usize = 2000;

/// `glob` tool.
pub struct GlobTool;

#[async_trait]
impl Tool for GlobTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "glob",
            "Find files, not directories, whose paths match a glob pattern, including hidden and ignored files. Returns up to 100 paths in modification-time order; a larger result is sampled across top-level entries and reports where the complete list was saved. Prefer this over find or grep in the shell, and run independent searches in the same message.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Glob pattern to match file paths against (e.g. \"**/*.ts\", \"src/**/*.test.js\"). A pattern with no \"/\" matches the basename at any depth, so \"*\" and \"*.ts\" both search the whole tree; include a separator to anchor the depth." },
                    "path": { "type": "string", "description": "Directory to search in. Defaults to the session workspace; a relative path resolves against it." }
                },
                "required": ["pattern"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let pattern = match args.get("pattern").and_then(Value::as_str) {
            Some(pattern) if !pattern.is_empty() => pattern,
            _ => return ToolOutcome::failure("glob", "INVALID_ARGUMENTS", "missing pattern"),
        };
        let base = args.get("path").and_then(Value::as_str).unwrap_or(".");
        let base = ctx.host.absolute_path(base);
        let matcher = match Glob::new(pattern) {
            Ok(glob) => glob.compile_matcher(),
            Err(error) => {
                return ToolOutcome::failure("glob", "INVALID_PATTERN", error.to_string())
            }
        };
        let basename_only = !pattern.contains('/') && !pattern.contains('\\');
        let mut matches: Vec<(PathBuf, i64)> = Vec::new();
        for entry in WalkBuilder::new(&base)
            .hidden(false)
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .parents(false)
            .build()
            .flatten()
        {
            let Some(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_file() {
                continue;
            }
            let path = entry.path();
            let relative = path.strip_prefix(&base).unwrap_or(path);
            let candidate = if basename_only {
                relative.file_name().map(Path::new).unwrap_or(relative)
            } else {
                relative
            };
            if !matcher.is_match(candidate) {
                continue;
            }
            let mtime = entry
                .metadata()
                .ok()
                .and_then(|metadata| metadata.modified().ok())
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as i64)
                .unwrap_or(0);
            matches.push((path.to_path_buf(), mtime));
        }
        matches.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| left.0.cmp(&right.0)));
        if matches.is_empty() {
            return ToolOutcome::success("No files found");
        }
        let total = matches.len();
        let selected = if total <= GLOB_MAX_RESULTS {
            (0..total).collect::<Vec<_>>()
        } else {
            sample_across_top_level(&matches, &base, GLOB_MAX_RESULTS)
        };
        let mut text = selected
            .iter()
            .map(|index| display(ctx.host.as_ref(), &matches[*index].0))
            .collect::<Vec<_>>()
            .join("\n");
        if total > GLOB_MAX_RESULTS {
            let full = matches
                .iter()
                .map(|(path, _)| display(ctx.host.as_ref(), path))
                .collect::<Vec<_>>()
                .join("\n");
            if let Ok(path) = ctx.host.create_temp_file().await {
                if ctx
                    .host
                    .write_file(&path.to_string_lossy(), full.as_bytes())
                    .await
                    .is_ok()
                {
                    text.push_str(&format!(
                        "\n\n... showing {GLOB_MAX_RESULTS} of {total} matches. Full list: {}",
                        display(ctx.host.as_ref(), &path)
                    ));
                }
            }
        }
        ToolOutcome::success(text)
    }
}

/// `grep` tool.
pub struct GrepTool;

#[async_trait]
impl Tool for GrepTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "grep",
            "Search file contents with a ripgrep regular expression. Returns matching lines with line numbers, grouped by file. Returns up to 250 matches; a larger result reports where the complete match list was saved. Prefer this over find or grep in the shell, and run independent searches in the same message.",
            json!({
                "type": "object",
                "properties": {
                    "pattern": { "type": "string", "description": "Regular expression to search for (ripgrep syntax)." },
                    "path": { "type": "string", "description": "File or directory to search. Defaults to the session workspace; a relative path resolves against it." },
                    "include": { "type": "string", "description": "One glob filter for which files to search (e.g. \"*.ts\", \"*.{js,jsx}\"). Not a list; negation is not supported." }
                },
                "required": ["pattern"]
            }),
        )
    }

    async fn execute(&self, ctx: &ToolContext, args: Value) -> ToolOutcome {
        let pattern = match args.get("pattern").and_then(Value::as_str) {
            Some(pattern) if !pattern.is_empty() => pattern,
            _ => return ToolOutcome::failure("grep", "INVALID_ARGUMENTS", "missing pattern"),
        };
        let regex = match Regex::new(pattern) {
            Ok(regex) => regex,
            Err(error) => {
                return ToolOutcome::failure("grep", "INVALID_PATTERN", error.to_string())
            }
        };
        let include = args.get("include").and_then(Value::as_str);
        let include_set = match include {
            Some(include) => match build_include(include) {
                Ok(set) => Some(set),
                Err(message) => return ToolOutcome::failure("grep", "INVALID_PATTERN", message),
            },
            None => None,
        };
        let base = args.get("path").and_then(Value::as_str).unwrap_or(".");
        let base = ctx.host.absolute_path(base);
        let mut files: Vec<PathBuf> = Vec::new();
        if base.is_file() {
            files.push(base.clone());
        } else {
            for entry in WalkBuilder::new(&base)
                .hidden(false)
                .ignore(false)
                .git_ignore(false)
                .git_global(false)
                .git_exclude(false)
                .parents(false)
                .build()
                .flatten()
            {
                let Some(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_file() {
                    files.push(entry.path().to_path_buf());
                }
            }
        }
        let basename_only = include
            .map(|include| !include.contains('/') && !include.contains('\\'))
            .unwrap_or(false);
        let mut matches: BTreeMap<String, Vec<(usize, String)>> = BTreeMap::new();
        let mut total = 0usize;
        for file in files {
            if let Some(set) = &include_set {
                let relative = file.strip_prefix(&base).unwrap_or(&file);
                let candidate = if basename_only {
                    relative.file_name().map(Path::new).unwrap_or(relative)
                } else {
                    relative
                };
                if !set.is_match(candidate) {
                    continue;
                }
            }
            let Ok(bytes) = std::fs::read(&file) else {
                continue;
            };
            if bytes.contains(&0) {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            for (index, line) in text.lines().enumerate() {
                if regex.is_match(line) {
                    total += 1;
                    if total <= GREP_MAX_MATCHES {
                        matches
                            .entry(display(ctx.host.as_ref(), &file))
                            .or_default()
                            .push((index + 1, truncate_line(line)));
                    }
                }
            }
        }
        if total == 0 {
            return ToolOutcome::success("No matches found");
        }
        let mut text = format_matches(&matches);
        if total > GREP_MAX_MATCHES {
            let mut full = text.clone();
            full.push_str(&format!(
                "\n\n... showing {GREP_MAX_MATCHES} of {total} matches."
            ));
            if let Ok(path) = ctx.host.create_temp_file().await {
                if ctx
                    .host
                    .write_file(&path.to_string_lossy(), full.as_bytes())
                    .await
                    .is_ok()
                {
                    text.push_str(&format!(
                        "\n\n... showing {GREP_MAX_MATCHES} of {total} matches. Full list: {}",
                        display(ctx.host.as_ref(), &path)
                    ));
                }
            }
        }
        ToolOutcome::success(text)
    }
}

/// Pick at most `limit` results spread across the base's top-level entries.
/// Matches are already mtime-ordered within each group; round-robin keeps the
/// sample representative instead of letting one directory dominate.
fn sample_across_top_level(matches: &[(PathBuf, i64)], base: &Path, limit: usize) -> Vec<usize> {
    let mut groups: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (index, (path, _)) in matches.iter().enumerate() {
        let relative = path.strip_prefix(base).unwrap_or(path);
        let key = relative
            .components()
            .next()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .unwrap_or_default();
        groups.entry(key).or_default().push(index);
    }
    let mut selected = Vec::with_capacity(limit.min(matches.len()));
    let mut depth = 0usize;
    loop {
        let mut added = false;
        for indices in groups.values() {
            if let Some(index) = indices.get(depth) {
                if selected.len() >= limit {
                    return selected;
                }
                selected.push(*index);
                added = true;
            }
        }
        if !added {
            break;
        }
        depth += 1;
    }
    selected
}

fn build_include(include: &str) -> Result<GlobSet, String> {
    if include.contains('!') {
        return Err("include does not support negation".into());
    }
    let mut depth = 0usize;
    for ch in include.chars() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                return Err("include accepts one glob, not a comma-separated list".into())
            }
            _ => {}
        }
    }
    let mut builder = GlobSetBuilder::new();
    builder.add(Glob::new(include).map_err(|error| error.to_string())?);
    builder.build().map_err(|error| error.to_string())
}

fn format_matches(matches: &BTreeMap<String, Vec<(usize, String)>>) -> String {
    let mut out = Vec::new();
    for (path, lines) in matches {
        out.push(path.clone());
        for (line, text) in lines {
            out.push(format!("  {line}: {text}"));
        }
    }
    out.join("\n")
}

fn truncate_line(line: &str) -> String {
    if line.len() <= LINE_MAX_BYTES {
        return line.to_string();
    }
    let mut end = LINE_MAX_BYTES;
    while end > 0 && !line.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}... (line truncated)", &line[..end])
}

fn display(host: &dyn HostFs, path: &Path) -> String {
    path.strip_prefix(host.cwd())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{StdHostFs, StdHostShell};
    use std::sync::Arc;

    fn context(root: &Path) -> ToolContext {
        ToolContext {
            call_id: "c".into(),
            cwd: root.to_path_buf(),
            host: Arc::new(StdHostFs::new(root)),
            shell: Arc::new(StdHostShell::default()),
            cancel: None,
            plan_mode: false,
        }
    }

    fn root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xgrass-search-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::write(dir.join("src/a.ts"), "alpha\nbeta\n").unwrap();
        std::fs::write(dir.join("src/b.js"), "alpha\n").unwrap();
        std::fs::write(dir.join(".hidden/c.ts"), "alpha\n").unwrap();
        dir
    }

    #[test]
    fn search_tool_descriptions_encourage_parallel_preferred_searches() {
        assert!(GrepTool.schema().description.contains("same message"));
        assert!(GlobTool.schema().description.contains("same message"));
    }

    #[tokio::test]
    async fn glob_finds_basenames_at_any_depth_including_hidden() {
        let dir = root();
        let outcome = GlobTool
            .execute(&context(&dir), json!({ "pattern": "*.ts" }))
            .await;
        let text = outcome.content[0].as_text().unwrap();
        assert!(text.contains("src/a.ts"), "{text}");
        assert!(text.contains(".hidden/c.ts"), "{text}");
        assert!(!text.contains("b.js"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn oversized_glob_samples_every_top_level_entry() {
        let dir = std::env::temp_dir().join(format!("xgrass-glob-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("big")).unwrap();
        std::fs::create_dir_all(dir.join("small")).unwrap();
        for index in 0..GLOB_MAX_RESULTS + 20 {
            std::fs::write(dir.join("big").join(format!("f{index}.ts")), "x").unwrap();
        }
        std::fs::write(dir.join("small/one.ts"), "x").unwrap();
        let outcome = GlobTool
            .execute(&context(&dir), json!({ "pattern": "*.ts" }))
            .await;
        let text = outcome.content[0].as_text().unwrap();
        assert!(text.contains("small/one.ts"), "{text}");
        assert!(text.contains("big/f"), "{text}");
        let shown = text
            .lines()
            .filter(|line| line.starts_with("big/") || line.starts_with("small/"))
            .count();
        assert_eq!(shown, GLOB_MAX_RESULTS, "expected a full sample");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn grep_groups_matches_and_honors_one_include_glob() {
        let dir = root();
        let outcome = GrepTool
            .execute(
                &context(&dir),
                json!({ "pattern": "alpha", "include": "*.ts" }),
            )
            .await;
        let text = outcome.content[0].as_text().unwrap();
        assert!(text.contains("src/a.ts"), "{text}");
        assert!(!text.contains("b.js"), "{text}");
        assert!(text.contains("1: alpha"), "{text}");
        let outcome = GrepTool
            .execute(
                &context(&dir),
                json!({ "pattern": "alpha", "include": "!*.ts" }),
            )
            .await;
        assert_eq!(outcome.error.unwrap().code, "INVALID_PATTERN");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
