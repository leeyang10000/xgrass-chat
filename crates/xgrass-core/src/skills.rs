//! Skill discovery for the single conversation.
//!
//! Skills are standard `SKILL.md` files with YAML frontmatter. The harness
//! loader handles traversal, ignore files, frontmatter validation and
//! diagnostics; we own the directory policy and tolerate the UTF-8 BOM that
//! Windows editors commonly prepend.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rpi_harness::skills::{load_skills_with_source_observer, LoadSkillsResult};
use rpi_harness::types::Skill;
use rpi_tools::ExecutionEnv;
use serde_json::Value;

use crate::config::Config;

/// Project-first directory order: the branded `.xgrass-chat/skills` comes
/// first, then the legacy rpi/agents/claude layouts stay readable.
pub fn dirs(config: &Config) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(value) = std::env::var_os("XGRASS_SKILLS_DIR") {
        for path in std::env::split_paths(&value) {
            if !path.as_os_str().is_empty() {
                dirs.push(if path.is_absolute() {
                    path
                } else {
                    config.workdir.join(path)
                });
            }
        }
    }
    dirs.push(config.xgrass_dir().join("skills"));
    // Legacy layouts are read-only fallbacks; new skills are only written to
    // `.xgrass-chat/skills`.
    dirs.push(config.workdir.join(".rpi/skills"));
    dirs.push(config.workdir.join(".agents/skills"));
    dirs.push(config.workdir.join(".claude/skills"));

    if let Some(home) = home_dir() {
        dirs.push(home.join(".rpi/agent/skills"));
        dirs.push(home.join(".agents/skills"));
        dirs.push(home.join(".claude/skills"));
    }

    let mut seen = HashSet::new();
    dirs.retain(|path| seen.insert(path.clone()));
    dirs
}

pub async fn load(config: &Config, env: &Arc<dyn ExecutionEnv>) -> LoadSkillsResult {
    let paths: Vec<String> = dirs(config)
        .into_iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect();

    let observed = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let sink = Arc::clone(&observed);
    let observer = move |path: &str, source: &str| {
        if source.starts_with('\u{feff}') {
            sink.lock()
                .expect("skill observer lock")
                .push((path.to_string(), source.to_string()));
        }
    };
    let mut result = load_skills_with_source_observer(env, &paths, &observer).await;

    // The harness parser rejects a leading BOM before the opening `---` on
    // some versions. Recover those files from the exact source the loader saw.
    let recovered = observed.lock().expect("skill observer lock").clone();
    let mut recovered_paths = HashSet::new();
    for (path, source) in recovered {
        if let Some(skill) = parse_bom_skill(&path, &source) {
            if !result.skills.iter().any(|value| value.name == skill.name) {
                result.skills.push(skill);
            }
            recovered_paths.insert(path);
        }
    }
    if !recovered_paths.is_empty() {
        result
            .diagnostics
            .retain(|diagnostic| !recovered_paths.contains(&diagnostic.path));
    }

    // Project-first precedence on duplicate names.
    let mut names = HashSet::new();
    result
        .skills
        .retain(|skill| names.insert(skill.name.clone()));
    result
}

fn parse_bom_skill(path: &str, source: &str) -> Option<Skill> {
    let text = source.strip_prefix('\u{feff}').unwrap_or(source);
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    if !normalized.starts_with("---") {
        return None;
    }
    let end = normalized[3..].find("\n---")? + 3;
    let yaml = normalized.get(4..end)?;
    let body = normalized.get(end + 4..)?.trim().to_string();
    let frontmatter: Value = yaml_serde::from_str(yaml).ok()?;
    let description = frontmatter
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())?
        .to_string();
    let name = frontmatter
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
        .or_else(|| {
            std::path::Path::new(path)
                .parent()
                .and_then(std::path::Path::file_name)
                .map(|value| value.to_string_lossy().into_owned())
        })?;
    let disable = frontmatter
        .get("disable-model-invocation")
        .or_else(|| frontmatter.get("disableModelInvocation"))
        .and_then(Value::as_bool);
    Some(Skill {
        name,
        description,
        content: body,
        file_path: path.to_string(),
        disable_model_invocation: disable,
    })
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

/// The project skill directory the settings page manages.
pub fn workspace_dir(config: &Config) -> PathBuf {
    config.xgrass_dir().join("skills")
}

/// Validate a kebab-case skill name: lowercase letters and digits separated by
/// single hyphens. It doubles as the directory name under `.xgrass-chat/skills`.
pub fn validate_name(raw: &str) -> Result<String, String> {
    let name = raw.trim().to_ascii_lowercase();
    if name.is_empty() {
        return Err("技能名不能为空".into());
    }
    let mut previous_hyphen = false;
    let mut first = true;
    for ch in name.chars() {
        match ch {
            'a'..='z' | '0'..='9' => previous_hyphen = false,
            '-' if !first && !previous_hyphen => previous_hyphen = true,
            _ => return Err("技能名只能是小写字母、数字和单个连字符".into()),
        }
        first = false;
    }
    if previous_hyphen {
        return Err("技能名不能以连字符结尾".into());
    }
    Ok(name)
}

/// Write a minimal `SKILL.md` template and return its path.
pub fn create(config: &Config, raw_name: &str) -> Result<PathBuf, String> {
    let name = validate_name(raw_name)?;
    let dir = workspace_dir(config).join(&name);
    let path = dir.join("SKILL.md");
    if path.exists() {
        return Err(format!("技能 {name} 已存在"));
    }
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("创建 {} 失败：{error}", dir.display()))?;
    let template = format!(
        "---\nname: {name}\ndescription: TODO: 说明什么时候使用这个技能。\n---\n\n# {name}\n\n在这里写下技能步骤。引用文件时使用相对本目录的路径。\n"
    );
    std::fs::write(&path, template)
        .map_err(|error| format!("写入 {} 失败：{error}", path.display()))?;
    Ok(path)
}

/// Set `disable-model-invocation` in a skill's frontmatter, preserving the
/// BOM and the rest of the file. The line ending style of the source is kept.
pub fn set_disable_model_invocation(path: &Path, disabled: bool) -> Result<(), String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|error| format!("读取 {} 失败：{error}", path.display()))?;
    let (bom, text) = match raw.strip_prefix('\u{feff}') {
        Some(rest) => (true, rest),
        None => (false, raw.as_str()),
    };
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    if lines.first().map(|line| line.trim()) != Some("---") {
        return Err("SKILL.md 缺少 frontmatter".into());
    }
    let Some(close) = lines
        .iter()
        .enumerate()
        .skip(1)
        .find(|(_, line)| line.trim() == "---")
        .map(|(index, _)| index)
    else {
        return Err("SKILL.md 的 frontmatter 没有结束标记".into());
    };
    let key = lines
        .iter()
        .enumerate()
        .take(close)
        .skip(1)
        .find(|(_, line)| {
            let line = line.trim_start();
            line.starts_with("disable-model-invocation:")
                || line.starts_with("disableModelInvocation:")
        })
        .map(|(index, _)| index);
    match key {
        Some(index) => lines[index] = format!("disable-model-invocation: {disabled}"),
        None => lines.insert(close, format!("disable-model-invocation: {disabled}")),
    }
    let mut output = lines.join(newline);
    output.push_str(newline);
    if bom {
        output.insert(0, '\u{feff}');
    }
    std::fs::write(path, output).map_err(|error| format!("写入 {} 失败：{error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rpi_ai::types::ThinkingLevel;
    use rpi_harness::skills::format_skills_for_system_prompt;
    use rpi_tools::OsExecutionEnv;
    use uuid::Uuid;

    fn temp_dir() -> PathBuf {
        std::env::temp_dir().join(format!("xgrass-skills-{}", Uuid::new_v4()))
    }

    fn config_for(dir: &PathBuf) -> Config {
        Config {
            provider: "test".into(),
            api_key: None,
            base_url: String::new(),
            model: "test".into(),
            thinking: ThinkingLevel::Off,
            permission: xgrass_sandbox::SandboxMode::default(),
            workdir: dir.clone(),
            data_dir: dir.join("data"),
            port: 0,
            web_search_provider: String::new(),
            web_search_mode: "balanced".into(),
            web_search_api_key: None,
        }
    }

    #[tokio::test]
    async fn loads_skill_md_and_formats_the_listing() {
        let dir = temp_dir();
        // The legacy `.rpi/skills` directory is still readable.
        let skill_dir = dir.join(".rpi/skills/review");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: review\ndescription: Review code changes\n---\nRead the diff carefully.\n",
        )
        .unwrap();

        let config = config_for(&dir);
        let env: Arc<dyn ExecutionEnv> = Arc::new(OsExecutionEnv::with_cwd(dir.clone()));
        let result = load(&config, &env).await;
        let skill = result
            .skills
            .iter()
            .find(|skill| skill.name == "review")
            .expect("project skill loaded");
        assert!(skill.content.contains("Read the diff carefully."));
        let listing = format_skills_for_system_prompt(&result.skills);
        assert!(listing.contains("<name>review</name>"));
        assert!(listing.contains("Review code changes"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn recovers_a_utf8_bom_skill() {
        let dir = temp_dir();
        let skill_dir = dir.join(".xgrass-chat/skills/windows-note");
        std::fs::create_dir_all(&skill_dir).unwrap();
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(
            b"---\nname: windows-note\ndescription: Written by a Windows editor\n---\nUse CRLF safely.\n",
        );
        std::fs::write(skill_dir.join("SKILL.md"), bytes).unwrap();

        let config = config_for(&dir);
        let env: Arc<dyn ExecutionEnv> = Arc::new(OsExecutionEnv::with_cwd(dir.clone()));
        let result = load(&config, &env).await;
        let skill = result
            .skills
            .iter()
            .find(|skill| skill.name == "windows-note")
            .expect("BOM skill recovered");
        assert!(skill.content.contains("Use CRLF safely."));
        assert!(result
            .diagnostics
            .iter()
            .all(|diagnostic| !diagnostic.path.ends_with("windows-note/SKILL.md")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn template_creation_writes_a_loadable_skill() {
        let dir = temp_dir();
        let config = config_for(&dir);
        let path = create(&config, " Release-Notes ").unwrap();
        assert!(path.ends_with(".xgrass-chat/skills/release-notes/SKILL.md"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("name: release-notes"));
        assert!(text.contains("description:"));
        assert!(create(&config, "release-notes").is_err());
        assert!(create(&config, "Bad Name").is_err());
        assert!(create(&config, "trailing-").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn toggling_disable_model_invocation_preserves_bom_and_body() {
        let dir = temp_dir();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("SKILL.md");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(b"---\nname: note\ndescription: Note\r\n---\r\nbody\r\n");
        std::fs::write(&path, bytes).unwrap();

        set_disable_model_invocation(&path, true).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with('\u{feff}'));
        assert!(text.contains("disable-model-invocation: true"));
        assert!(text.contains("body"));
        assert!(text.contains("\r\n"));

        set_disable_model_invocation(&path, false).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text.matches("disable-model-invocation:").count(),
            1,
            "the key is replaced, not duplicated"
        );
        assert!(text.contains("disable-model-invocation: false"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
