//! Skill discovery for the single conversation.
//!
//! Skills are standard `SKILL.md` files with YAML frontmatter. The harness
//! loader handles traversal, ignore files, frontmatter validation and
//! diagnostics; we own the directory policy and tolerate the UTF-8 BOM that
//! Windows editors commonly prepend.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use rpi_harness::skills::{load_skills_with_source_observer, LoadSkillsResult};
use rpi_harness::types::Skill;
use rpi_tools::ExecutionEnv;
use serde_json::Value;

use crate::config::Config;

/// Project-first directory order, matching the rpi CLI convention.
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
        let skill_dir = dir.join(".rpi/skills/windows-note");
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
}
