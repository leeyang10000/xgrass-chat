//! Skill discovery and invocation.
//!
//! Frontmatter follows the DeepSeek Harness contract, with the app's BOM
//! tolerance: the first line must be exactly `---`, the next exact `---` closes
//! it, `name` and `description` are required, and the boolean spellings are the
//! documented aliases.
//!
//! Project directories win over home directories and duplicate names keep the
//! first one found.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::llm::ToolSchema;
use crate::tool::{Tool, ToolContext, ToolOutcome};

/// One discovered skill.
#[derive(Clone, Debug, PartialEq)]
pub struct Skill {
    pub name: String,
    pub description: String,
    /// Markdown body after the closing frontmatter fence.
    pub content: String,
    pub file_path: PathBuf,
    pub when_to_use: Option<String>,
    pub disable_model_invocation: bool,
    pub user_invocable: bool,
    pub metadata: BTreeMap<String, Value>,
}

/// One rejected skill file.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillDiagnostic {
    pub path: PathBuf,
    pub message: String,
}

/// The discovered catalog.
#[derive(Clone, Debug, Default)]
pub struct SkillCatalog {
    pub skills: Vec<Skill>,
    pub diagnostics: Vec<SkillDiagnostic>,
}

impl SkillCatalog {
    /// Find a skill by exact name.
    pub fn get(&self, name: &str) -> Option<&Skill> {
        self.skills.iter().find(|skill| skill.name == name)
    }
}

/// Directory search order for a workspace and home directory.
pub fn skill_dirs(workdir: &Path, home: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(value) = std::env::var_os("XGRASS_SKILLS_DIR") {
        for path in std::env::split_paths(&value) {
            if !path.as_os_str().is_empty() {
                dirs.push(if path.is_absolute() {
                    path
                } else {
                    workdir.join(path)
                });
            }
        }
    }
    dirs.push(workdir.join(".xgrass-chat/skills"));
    dirs.push(workdir.join(".agents/skills"));
    if let Some(home) = home {
        dirs.push(home.join(".agents/skills"));
    }
    let mut seen = HashSet::new();
    dirs.retain(|path| seen.insert(path.clone()));
    dirs
}

/// Load every skill under `workdir`.
pub fn load_skills(workdir: &Path) -> SkillCatalog {
    load_skills_from(skill_dirs(workdir, home_dir().as_deref()))
}

/// Load every skill from explicit directories, project-first by list order.
pub fn load_skills_from(dirs: Vec<PathBuf>) -> SkillCatalog {
    let mut catalog = SkillCatalog::default();
    let mut names = HashSet::new();
    for dir in dirs {
        if !dir.is_dir() {
            continue;
        }
        let mut files = Vec::new();
        collect_skill_files(&dir, &mut files);
        files.sort();
        for file in files {
            match parse_skill_file(&file) {
                Ok(skill) => {
                    if names.insert(skill.name.clone()) {
                        catalog.skills.push(skill);
                    }
                }
                Err(message) => catalog.diagnostics.push(SkillDiagnostic {
                    path: file,
                    message,
                }),
            }
        }
    }
    catalog
}

fn collect_skill_files(dir: &Path, files: &mut Vec<PathBuf>) {
    // A root-level flat `*.md` collection is the second supported discovery form.
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("md"))
            {
                files.push(path);
            }
        }
    }
    // Every nested `SKILL.md` is a skill.
    for entry in ignore::WalkBuilder::new(dir)
        .hidden(false)
        .ignore(false)
        .git_ignore(false)
        .git_global(false)
        .git_exclude(false)
        .parents(false)
        .max_depth(Some(6))
        .build()
        .flatten()
    {
        let Some(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() {
            continue;
        }
        if entry
            .file_name()
            .to_string_lossy()
            .eq_ignore_ascii_case("SKILL.md")
        {
            files.push(entry.path().to_path_buf());
        }
    }
}

/// Parse and validate one `SKILL.md` (or flat skill file).
pub fn parse_skill_file(path: &Path) -> Result<Skill, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|error| format!("read {}: {error}", path.display()))?;
    parse_skill_source(path, &raw)
}

/// Parse one skill's source text.
pub fn parse_skill_source(path: &Path, raw: &str) -> Result<Skill, String> {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = normalized.split_inclusive('\n');
    let first = lines.next().unwrap_or_default();
    if first.trim_end_matches('\n') != "---" {
        return Err("frontmatter must start with ---".into());
    }
    let mut yaml = String::new();
    let mut closed = false;
    for line in lines.by_ref() {
        if line.trim_end_matches('\n') == "---" {
            closed = true;
            break;
        }
        yaml.push_str(line);
    }
    if !closed {
        return Err("frontmatter has no closing ---".into());
    }
    let body: String = lines.collect::<String>().trim().to_string();
    let frontmatter: Value = yaml_serde::from_str(&yaml)
        .map_err(|error| format!("invalid frontmatter YAML: {error}"))?;
    let object = frontmatter
        .as_object()
        .ok_or_else(|| "frontmatter must be an object".to_string())?;

    for legacy in ["disableModelInvocation", "modelInvocable", "userInvocable"] {
        if object.contains_key(legacy) {
            return Err(format!(
                "frontmatter key {legacy} is retired; use the kebab-case key"
            ));
        }
    }
    let name = object
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "frontmatter requires a non-empty name".to_string())?;
    if !is_valid_name(name) {
        return Err(format!(
            "skill name {name:?} must be lowercase letters/digits separated by single hyphens"
        ));
    }
    let description = object
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| "frontmatter requires a non-empty description".to_string())?;
    let when_to_use = object
        .get("whenToUse")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let disable_model_invocation =
        parse_optional_bool(object, "disable-model-invocation")?.unwrap_or(false);
    let user_invocable = parse_optional_bool(object, "user-invocable")?.unwrap_or(true);
    let metadata = match object.get("metadata") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(Value::Object(map)) => map
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
        Some(_) => return Err("metadata must be an object".into()),
    };
    Ok(Skill {
        name: name.to_string(),
        description: description.to_string(),
        content: body,
        file_path: path.to_path_buf(),
        when_to_use,
        disable_model_invocation,
        user_invocable,
        metadata,
    })
}

fn parse_optional_bool(
    object: &serde_json::Map<String, Value>,
    key: &str,
) -> Result<Option<bool>, String> {
    let Some(value) = object.get(key) else {
        return Ok(None);
    };
    match value {
        Value::Bool(value) => Ok(Some(*value)),
        Value::Number(number) if number.as_u64() == Some(1) => Ok(Some(true)),
        Value::Number(number) if number.as_u64() == Some(0) => Ok(Some(false)),
        Value::String(value) => match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(Some(true)),
            "0" | "false" | "no" | "off" => Ok(Some(false)),
            other => Err(format!("{key} has invalid boolean value {other:?}")),
        },
        _ => Err(format!("{key} must be a boolean")),
    }
}

fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
        && !name.contains("--")
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        })
}

/// Format the `<available_skills>` catalog wrapped in a system reminder.
/// Returns an empty string when nothing is model-invocable, so callers can
/// skip the wrapper entirely.
pub fn format_skills_for_system_prompt(skills: &[Skill]) -> String {
    let invocable: Vec<&Skill> = skills
        .iter()
        .filter(|skill| !skill.disable_model_invocation)
        .collect();
    if invocable.is_empty() {
        return String::new();
    }
    let mut output = String::from("<system-reminder>\n<available_skills>\n");
    for skill in invocable {
        let description: String = skill.description.chars().take(500).collect();
        output.push_str(&format!("- `{}`: {}\n", skill.name, description));
    }
    output.push_str("</available_skills>\n</system-reminder>");
    output
}

/// Render one skill invocation as a model-facing message body.
pub fn format_skill_invocation(skill: &Skill) -> String {
    let mut resources = String::new();
    if let Some(dir) = skill.file_path.parent() {
        if let Ok(entries) = std::fs::read_dir(dir) {
            let mut paths: Vec<String> = entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_file() && path != &skill.file_path)
                .map(|path| {
                    path.strip_prefix(dir)
                        .unwrap_or(&path)
                        .to_string_lossy()
                        .replace('\\', "/")
                })
                .collect();
            paths.sort();
            for path in paths {
                resources.push_str(&format!("- {path}\n"));
            }
        }
    }
    format!(
        "<skill_content name=\"{}\">\n<skill_resources>\n{}</skill_resources>\n<skill_instructions>\n{}\n</skill_instructions>\n</skill_content>",
        skill.name, resources, skill.content
    )
}

/// `/name` gesture: find user-invocable skill names in a user text.
pub fn skill_slash_names(text: &str, catalog: &SkillCatalog) -> Vec<Skill> {
    let mut names = Vec::new();
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'/' {
            let start = index + 1;
            let mut end = start;
            while end < bytes.len()
                && (bytes[end].is_ascii_lowercase()
                    || bytes[end].is_ascii_digit()
                    || bytes[end] == b'-')
            {
                end += 1;
            }
            let boundary_before = index == 0 || bytes[index - 1].is_ascii_whitespace();
            let boundary_after = end == bytes.len()
                || bytes[end].is_ascii_whitespace()
                || bytes[end] == b'\n'
                || bytes[end] == b'\r';
            if boundary_before && boundary_after && end > start {
                let name = &text[start..end];
                if let Some(skill) = catalog
                    .skills
                    .iter()
                    .find(|skill| skill.name == name && skill.user_invocable)
                {
                    names.push(skill.clone());
                }
            }
            index = end.max(index + 1);
        } else {
            index += 1;
        }
    }
    names
}

/// `skill` tool. The catalog can gain runtime skills (for example
/// `computer-use`) after the pipeline is built; lookups take the lock.
pub struct SkillTool {
    catalog: Arc<Mutex<SkillCatalog>>,
}

impl SkillTool {
    /// Build the tool over a shared catalog.
    pub fn new(catalog: Arc<Mutex<SkillCatalog>>) -> Self {
        Self { catalog }
    }

    /// Handle so a worker can insert a runtime skill after preload.
    pub fn catalog(&self) -> Arc<Mutex<SkillCatalog>> {
        self.catalog.clone()
    }
}

#[async_trait]
impl Tool for SkillTool {
    fn schema(&self) -> ToolSchema {
        ToolSchema::new(
            "skill",
            "Load a skill's instructions by name. Only names listed in <available_skills> may be invoked.",
            json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Exact skill name from <available_skills>." }
                },
                "required": ["name"]
            }),
        )
    }

    async fn execute(&self, _ctx: &ToolContext, args: Value) -> ToolOutcome {
        let Some(name) = args.get("name").and_then(Value::as_str) else {
            return ToolOutcome::failure("skill", "INVALID_ARGUMENTS", "missing name");
        };
        let catalog = self
            .catalog
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some(skill) = catalog.get(name).cloned() else {
            return ToolOutcome::failure(
                "skill",
                "SKILL_NOT_FOUND",
                format!("skill {name:?} is not registered"),
            );
        };
        drop(catalog);
        if skill.disable_model_invocation {
            return ToolOutcome::failure(
                "skill",
                "SKILL_NOT_INVOCABLE",
                format!("skill {name:?} is not invocable by the model"),
            );
        }
        ToolOutcome::success(format_skill_invocation(&skill))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("xgrass-skills-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_frontmatter_bools_and_body() {
        let path = Path::new("SKILL.md");
        let skill = parse_skill_source(
            path,
            "---\nname: review\ndescription: Review code\nwhenToUse: when diffing\ndisable-model-invocation: 'yes'\nuser-invocable: 0\nmetadata:\n  owner: team\n---\nBody\n",
        )
        .unwrap();
        assert_eq!(skill.name, "review");
        assert!(skill.disable_model_invocation);
        assert!(!skill.user_invocable);
        assert_eq!(skill.metadata.get("owner").unwrap(), "team");
        assert_eq!(skill.content, "Body");
    }

    #[test]
    fn rejects_legacy_keys_and_bad_bools() {
        let path = Path::new("SKILL.md");
        assert!(parse_skill_source(
            path,
            "---\nname: a\ndescription: b\ndisableModelInvocation: true\n---\n"
        )
        .is_err());
        assert!(parse_skill_source(
            path,
            "---\nname: a\ndescription: b\nuser-invocable: maybe\n---\n"
        )
        .is_err());
        assert!(parse_skill_source(path, "---\nname: Bad Name\ndescription: b\n---\n").is_err());
    }

    #[test]
    fn project_first_duplicates_win_and_bom_is_tolerated() {
        let dir = root();
        let project = dir.join(".xgrass-chat/skills");
        let home = dir.join("home/.agents/skills");
        std::fs::create_dir_all(project.join("one")).unwrap();
        std::fs::create_dir_all(home.join("one")).unwrap();
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"---\nname: one\ndescription: project\n---\nP\n");
        std::fs::write(project.join("one/SKILL.md"), bytes).unwrap();
        std::fs::write(
            home.join("one/SKILL.md"),
            "---\nname: one\ndescription: home\n---\nH\n",
        )
        .unwrap();
        std::fs::write(
            project.join("note.md"),
            "---\nname: note\ndescription: flat\n---\nN\n",
        )
        .unwrap();
        let catalog = load_skills_from(vec![project, home]);
        assert_eq!(catalog.skills.len(), 2);
        assert_eq!(catalog.get("one").unwrap().description, "project");
        assert!(catalog.get("note").is_some());
        let listing = format_skills_for_system_prompt(&catalog.skills);
        assert!(listing.contains("- `one`: project"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn slash_names_only_match_whole_user_tokens() {
        let catalog = SkillCatalog {
            skills: vec![Skill {
                name: "review".into(),
                description: "d".into(),
                content: "c".into(),
                file_path: PathBuf::from("x"),
                when_to_use: None,
                disable_model_invocation: false,
                user_invocable: true,
                metadata: BTreeMap::new(),
            }],
            diagnostics: Vec::new(),
        };
        assert_eq!(skill_slash_names("/review please", &catalog).len(), 1);
        assert_eq!(skill_slash_names("path/to/review", &catalog).len(), 0);
        assert_eq!(skill_slash_names("/unknown", &catalog).len(), 0);
    }

    #[test]
    fn an_empty_or_model_hidden_catalog_emits_no_wrapper() {
        assert!(format_skills_for_system_prompt(&[]).is_empty());
        let hidden = vec![Skill {
            name: "review".into(),
            description: "d".into(),
            content: "c".into(),
            file_path: PathBuf::from("x"),
            when_to_use: None,
            disable_model_invocation: true,
            user_invocable: true,
            metadata: BTreeMap::new(),
        }];
        assert!(format_skills_for_system_prompt(&hidden).is_empty());
    }
}
