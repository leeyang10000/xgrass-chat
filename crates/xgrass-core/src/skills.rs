//! Skill discovery, validation, and settings-file editing.
//!
//! Parsing lives in `xgrass-harness`; this module owns the workspace directory
//! policy and the settings-page helpers.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::config::Config;
use xgrass_harness::skills::{load_skills_from, SkillCatalog};

/// Project-first directory order: `XGRASS_SKILLS_DIR`, `.xgrass-chat/skills`,
/// `.agents/skills`, then `~/.agents/skills`.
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
    dirs.push(config.workdir.join(".agents/skills"));
    if let Some(home) = home_dir() {
        dirs.push(home.join(".agents/skills"));
    }
    let mut seen = HashSet::new();
    dirs.retain(|path| seen.insert(path.clone()));
    dirs
}

/// Load every skill using the harness parser.
pub fn load(config: &Config) -> SkillCatalog {
    load_skills_from(dirs(config))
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
        "---\nname: {name}\ndescription: TODO: Describe when to use this skill.\n---\n\n# {name}\n\nWrite the skill steps here. Use paths relative to this directory when referencing files.\n"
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
    use std::path::PathBuf;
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
            thinking: crate::config::ThinkingLevel::Off,
            thinking_explicit: false,
            reasoning_efforts: None,
            context_window: None,
            detected_context_window: None,
            permission: xgrass_sandbox::SandboxMode::default(),
            workdir: dir.clone(),
            data_dir: dir.join("data"),
            apps_root: None,
            port: 0,
            web_search_provider: String::new(),
            web_search_mode: "balanced".into(),
            web_search_api_key: None,
            browser_enabled: false,
            browser_headless: true,
            browser_executable_path: None,
            cua_enabled: false,
            cua_allow_system_input: false,
            context_size_k: 262,
            http_proxy: None,
            retry_mode: None,
        }
    }

    #[test]
    fn loads_a_project_skill_and_formats_the_listing() {
        let dir = temp_dir();
        let skill_dir = dir.join(".xgrass-chat/skills/review");
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            "---\nname: review\ndescription: Review code changes\n---\nRead the diff carefully.\n",
        )
        .unwrap();
        let config = config_for(&dir);
        let catalog = load(&config);
        let skill = catalog.get("review").expect("project skill loaded");
        assert!(skill.content.contains("Read the diff carefully."));
        let listing = xgrass_harness::skills::format_skills_for_system_prompt(&catalog.skills);
        assert!(listing.contains("`review`"));
        assert!(listing.contains("Review code changes"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retired_directories_are_not_scanned() {
        // Legacy hidden layouts may still exist on disk; they must not load.
        let dir = temp_dir();
        std::fs::create_dir_all(dir.join(".rpi/skills/a")).unwrap();
        std::fs::create_dir_all(dir.join(".claude/skills/b")).unwrap();
        let config = config_for(&dir);
        let dirs = dirs(&config);
        assert!(!dirs
            .iter()
            .any(|path| path.to_string_lossy().contains(".rpi")));
        assert!(!dirs
            .iter()
            .any(|path| path.to_string_lossy().contains(".claude")));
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
        assert!(text.contains("TODO: Describe when to use this skill."));
        assert!(text.contains("Write the skill steps here."));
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
        let _ = std::fs::remove_dir_all(&dir);
    }
}
