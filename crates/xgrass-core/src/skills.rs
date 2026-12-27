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

/// Resolve the bundled `built-in-skills/` directory: `XGRASS_BUILTIN_SKILLS`
/// → `exe/resources/built-in-skills` → macOS `Contents/Resources/built-in-skills`
/// → repo `built-in-skills/` in dev builds. Cargo `target/` snapshots are
/// ignored when the repo tree exists.
pub fn builtin_skills_dir() -> Option<PathBuf> {
    crate::config::resolve_bundled_dir("XGRASS_BUILTIN_SKILLS", "built-in-skills")
}

/// Load bundled host skills directly from disk without copying them into
/// `.xgrass-chat/skills` or SQLite. Read fresh on every call so an app update
/// (or a test fixture) is reflected on the next load.
pub fn load_builtin() -> SkillCatalog {
    match builtin_skills_dir() {
        Some(dir) => load_builtin_from(&dir),
        None => SkillCatalog::default(),
    }
}

/// Load built-in skills from one explicit directory using the harness parser.
pub fn load_builtin_from(dir: &Path) -> SkillCatalog {
    load_skills_from(vec![dir.to_path_buf()])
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
    create_with_details(config, raw_name, None, None)
}

/// Create a workspace skill directory with optional user-supplied frontmatter
/// description and body. Description is collapsed to one line so it cannot
/// break out of YAML frontmatter; content is written as the Markdown body.
pub fn create_with_details(
    config: &Config,
    raw_name: &str,
    description: Option<&str>,
    content: Option<&str>,
) -> Result<PathBuf, String> {
    let name = validate_name(raw_name)?;
    if let Some(description) = description {
        if description.chars().count() > 2000 {
            return Err("技能说明过长".into());
        }
    }
    if let Some(content) = content {
        if content.len() > 256 * 1024 {
            return Err("技能内容过长".into());
        }
    }
    let dir = workspace_dir(config).join(&name);
    let path = dir.join("SKILL.md");
    if path.exists() {
        return Err(format!("技能 {name} 已存在"));
    }
    let description_line = description
        .map(|value| value.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "TODO: Describe when to use this skill.".into());
    let body = content
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(|value| {
            let mut text = value.to_string();
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text
        })
        .unwrap_or_else(|| {
            format!(
                "# {name}\n\nWrite the skill steps here. Use paths relative to this directory when referencing files.\n"
            )
        });
    std::fs::create_dir_all(&dir)
        .map_err(|error| format!("创建 {} 失败：{error}", dir.display()))?;
    let template = format!(
        "---\nname: {name}\ndescription: {description_line}\n---\n\n{body}"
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
    fn builtin_skills_reload_from_disk_on_each_load() {
        let dir = temp_dir();
        let skill_dir = dir.join("app-development");
        std::fs::create_dir_all(&skill_dir).unwrap();
        let file = skill_dir.join("SKILL.md");
        std::fs::write(
            &file,
            "---\nname: app-development\ndescription: First manual\n---\nFirst body.\n",
        )
        .unwrap();
        let first = load_builtin_from(&dir);
        let skill = first.get("app-development").expect("builtin skill loaded");
        assert_eq!(skill.description, "First manual");
        assert_eq!(skill.content, "First body.");
        assert_eq!(skill.file_path, file);

        std::fs::write(
            &file,
            "---\nname: app-development\ndescription: Second manual\n---\nSecond body.\n",
        )
        .unwrap();
        let second = load_builtin_from(&dir);
        let skill = second.get("app-development").expect("builtin reloaded");
        assert_eq!(skill.description, "Second manual");
        assert_eq!(skill.content, "Second body.");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bundled_app_development_skill_is_english() {
        let catalog = load_builtin();
        let skill = catalog
            .get("app-development")
            .expect("bundled app-development skill");
        assert!(
            !skill
                .description
                .chars()
                .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
            "frontmatter description must be English: {}",
            skill.description
        );
        assert!(
            !skill
                .content
                .chars()
                .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
            "skill body must be English"
        );
        assert!(skill.description.contains("app tool"));
        assert!(skill.content.contains("xgrassChatVersionRequirement"));
        assert!(skill
            .content
            .contains("Flexible layout, visible bounds and visual acceptance"));
        assert!(skill
            .content
            .contains("Lead initiates, workers execute and verify"));
        assert!(
            skill.content.contains("ui-ux-pro-max"),
            "app-development must point at the built-in ui-ux-pro-max skill"
        );
        assert!(
            skill.description.contains("ui-ux-pro-max"),
            "frontmatter must mention ui-ux-pro-max for UI work"
        );
    }

    #[test]
    fn bundled_ui_ux_pro_max_skill_is_english_and_has_xgrass_overlay() {
        let catalog = load_builtin();
        assert!(
            catalog.get("app-development").is_some() && catalog.get("ui-ux-pro-max").is_some(),
            "both built-in skills must load"
        );
        let skill = catalog
            .get("ui-ux-pro-max")
            .expect("bundled ui-ux-pro-max skill");
        assert!(
            !skill
                .description
                .chars()
                .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
            "frontmatter description must be English: {}",
            skill.description
        );
        assert!(
            !skill
                .content
                .chars()
                .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
            "skill body must be English"
        );
        assert!(skill.description.contains("xgrass.md"));
        assert!(skill.content.contains("xgrass.md"));
        let overlay = skill.file_path.parent().unwrap().join("xgrass.md");
        let overlay_text = std::fs::read_to_string(&overlay).expect("xgrass.md overlay");
        assert!(
            !overlay_text
                .chars()
                .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
            "xgrass.md must be English"
        );
        assert!(overlay_text.contains("Host tokens"));
        assert!(overlay_text.contains("--bg"));
        assert!(overlay_text.contains("No raw hex"));
    }

    #[test]
    fn bundled_logo_design_skill_is_english_and_referenced_by_app_development() {
        let catalog = load_builtin();
        let skill = catalog
            .get("logo-design")
            .expect("bundled logo-design skill");
        assert!(
            !skill
                .description
                .chars()
                .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
            "frontmatter description must be English: {}",
            skill.description
        );
        assert!(
            !skill
                .content
                .chars()
                .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
            "skill body must be English"
        );
        let dir = skill.file_path.parent().unwrap();
        assert!(dir.join("scripts/svg_audit.py").is_file());
        assert!(dir.join("LICENSE").is_file());
        assert!(dir.join("TRADEMARKS.md").is_file());
        // Upstream lite layout: catalog metadata only, no third-party logo SVGs.
        assert!(dir.join("assets/library/catalog.json").is_file());
        assert!(!dir.join("assets/library/svg").exists());
        assert!(!dir.join("assets/library/gallery.html").exists());
        let guide = catalog
            .get("app-development")
            .expect("bundled app-development skill");
        assert!(
            guide.content.contains("`logo-design`"),
            "app-development must point at the built-in logo-design skill"
        );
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

        let detail = create_with_details(
            &config,
            "Weekly-Review",
            Some("Review notes\nwith a line break"),
            Some("Read the notes first.\n\n- Check owners\n"),
        )
        .unwrap();
        let detail_text = std::fs::read_to_string(&detail).unwrap();
        assert!(detail_text.contains("name: weekly-review"));
        assert!(detail_text.contains("description: Review notes with a line break"));
        assert!(detail_text.contains("Read the notes first."));
        assert!(detail_text.ends_with("Check owners\n"));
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
