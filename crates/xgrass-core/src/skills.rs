//! Skill discovery, validation, and settings-file editing.
//!
//! Parsing lives in `xgrass-harness`; this module owns the workspace directory
//! policy and the settings-page helpers.

use std::collections::HashSet;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::config::Config;
use xgrass_harness::skills::{load_skills_from, SkillCatalog};
use zip::ZipArchive;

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
    let template = format!("---\nname: {name}\ndescription: {description_line}\n---\n\n{body}");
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

const MAX_SKILL_ZIP_BYTES: u64 = 32 * 1024 * 1024;
const MAX_SKILL_ZIP_ENTRIES: usize = 2000;
const MAX_SKILL_ZIP_ENTRY_BYTES: u64 = 8 * 1024 * 1024;
const MAX_SKILL_ZIP_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// Names imported into `.xgrass-chat/skills` and names left untouched.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillImportResult {
    pub imported: Vec<String>,
    pub skipped: Vec<String>,
}

/// A parsed `npx skills add …` line, GitHub shorthand, or download URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillAddRequest {
    pub source: SkillAddSource,
    pub skills: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillAddSource {
    GitHub {
        owner: String,
        repo: String,
        rev: Option<String>,
        path: Option<String>,
    },
    Url(String),
}

/// Parse a pasted install line: `npx skills add owner/repo -y`, `owner/repo`,
/// or a GitHub / zip URL.
pub fn parse_skills_add(raw: &str) -> Result<SkillAddRequest, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("请粘贴 npx skills add 命令，或 owner/repo".into());
    }
    if looks_like_url(trimmed) {
        return Ok(SkillAddRequest {
            source: parse_url_source(trimmed)?,
            skills: Vec::new(),
        });
    }
    let tokens = tokenize_command(trimmed);
    if tokens.is_empty() {
        return Err("请粘贴 npx skills add 命令，或 owner/repo".into());
    }
    let mut index = 0usize;
    if tokens[index].eq_ignore_ascii_case("npx") {
        index += 1;
    }
    if index < tokens.len() && tokens[index].eq_ignore_ascii_case("skills") {
        index += 1;
        if index < tokens.len()
            && (tokens[index].eq_ignore_ascii_case("add")
                || tokens[index].eq_ignore_ascii_case("a"))
        {
            index += 1;
        }
    }
    let mut source: Option<String> = None;
    let mut skills = Vec::new();
    while index < tokens.len() {
        let token = &tokens[index];
        if token == "-y"
            || token == "--yes"
            || token == "-g"
            || token == "--global"
            || token == "--copy"
            || token == "--all"
        {
            index += 1;
            continue;
        }
        if token == "-l" || token == "--list" {
            return Err("不支持 --list，请直接导入该仓库".into());
        }
        if token == "-a" || token == "--agent" || token == "--rename" || token == "--exclude" {
            index += 2;
            continue;
        }
        if let Some(agent) = token.strip_prefix("--agent=") {
            let _ = agent;
            index += 1;
            continue;
        }
        if token == "-s" || token == "--skill" {
            if let Some(name) = tokens.get(index + 1) {
                if !name.starts_with('-') {
                    skills.push(name.to_string());
                    index += 2;
                    continue;
                }
            }
            return Err("--skill 需要技能名称".into());
        }
        if let Some(name) = token.strip_prefix("--skill=") {
            skills.push(name.to_string());
            index += 1;
            continue;
        }
        if token.starts_with('-') {
            index += 1;
            continue;
        }
        if source.is_some() {
            return Err("命令里只能有一个安装源".into());
        }
        source = Some(token.clone());
        index += 1;
    }
    let source = source.ok_or_else(|| "命令里缺少 owner/repo 或 URL".to_string())?;
    Ok(SkillAddRequest {
        source: parse_source_token(&source)?,
        skills,
    })
}

/// Unpack a skill zip into the workspace skills directory.
pub fn import_zip(
    config: &Config,
    bytes: &[u8],
    skill_filter: &[String],
    path_prefix: Option<&str>,
) -> Result<SkillImportResult, String> {
    if bytes.len() as u64 > MAX_SKILL_ZIP_BYTES {
        return Err("zip 超过 32 MB".into());
    }
    let temp = std::env::temp_dir().join(format!(
        "xgrass-skill-import-{}",
        uuid::Uuid::new_v4().simple()
    ));
    let extract = || -> Result<SkillImportResult, String> {
        extract_skill_zip(bytes, &temp)?;
        install_extracted_skills(config, &temp, skill_filter, path_prefix)
    };
    let result = extract();
    let _ = std::fs::remove_dir_all(&temp);
    result
}

/// Install one Markdown skill (`SKILL.md` or a plain `.md` file).
pub fn import_markdown(
    config: &Config,
    text: &str,
    file_stem: Option<&str>,
) -> Result<SkillImportResult, String> {
    if text.len() > 256 * 1024 {
        return Err("Markdown 超过 256 KB".into());
    }
    let trimmed = text.trim_start_matches('\u{feff}');
    if trimmed.trim().is_empty() {
        return Err("Markdown 文件是空的".into());
    }
    let (name, body) =
        match xgrass_harness::skills::parse_skill_source(Path::new("SKILL.md"), trimmed) {
            Ok(skill) => (skill.name, trimmed.to_string()),
            Err(_) => {
                let Some(name) = fallback_markdown_name(file_stem, trimmed) else {
                    return Err(
                    "Markdown 缺少 name 与 description 的 frontmatter，且无法从文件名生成技能名"
                        .into(),
                );
                };
                (name.clone(), wrap_plain_markdown(&name, trimmed))
            }
        };
    let dest_dir = workspace_dir(config).join(&name);
    if dest_dir.exists() {
        return Err(format!("技能 {name} 已存在"));
    }
    std::fs::create_dir_all(&dest_dir)
        .map_err(|error| format!("创建 {} 失败：{error}", dest_dir.display()))?;
    let path = dest_dir.join("SKILL.md");
    let mut output = body;
    if !output.ends_with('\n') {
        output.push('\n');
    }
    std::fs::write(&path, output)
        .map_err(|error| format!("写入 {} 失败：{error}", path.display()))?;
    Ok(SkillImportResult {
        imported: vec![name],
        skipped: Vec::new(),
    })
}

pub fn looks_like_zip(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[0] == b'P' && bytes[1] == b'K'
}

pub fn looks_like_markdown_skill(raw: &str) -> bool {
    let text = raw.trim_start_matches('\u{feff}').trim_start();
    text.starts_with("---") || text.starts_with('#')
}

fn fallback_markdown_name(file_stem: Option<&str>, body: &str) -> Option<String> {
    if let Some(stem) = file_stem.map(str::trim).filter(|value| !value.is_empty()) {
        if let Ok(name) = validate_name(stem) {
            if name != "skill" {
                return Some(name);
            }
        }
    }
    first_markdown_heading(body).and_then(|title| slug_from_heading(&title))
}

fn slug_from_heading(title: &str) -> Option<String> {
    let mut slug = String::new();
    let mut hyphen = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            if hyphen && !slug.is_empty() {
                slug.push('-');
            }
            hyphen = false;
            slug.push(ch.to_ascii_lowercase());
        } else if !slug.is_empty() {
            hyphen = true;
        }
    }
    if slug.is_empty() {
        return None;
    }
    validate_name(&slug).ok()
}

fn wrap_plain_markdown(name: &str, body: &str) -> String {
    let description =
        first_markdown_heading(body).unwrap_or_else(|| "Imported markdown skill.".to_string());
    format!(
        "---\nname: {name}\ndescription: {description}\n---\n\n{}\n",
        body.trim()
    )
}

fn first_markdown_heading(body: &str) -> Option<String> {
    for line in body.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix('#') else {
            continue;
        };
        let title = rest.trim_start_matches('#').trim();
        if title.is_empty() {
            continue;
        }
        let collapsed = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.chars().count() > 2000 {
            return Some(collapsed.chars().take(2000).collect());
        }
        return Some(collapsed);
    }
    None
}

/// Download a GitHub repo or zip URL and install every discovered skill.
pub async fn import_from_source(
    config: &Config,
    raw: &str,
    proxy: Option<&str>,
) -> Result<SkillImportResult, String> {
    let request = parse_skills_add(raw)?;
    let bytes = download_skill_source(&request.source, proxy).await?;
    import_zip(
        config,
        &bytes,
        &request.skills,
        match &request.source {
            SkillAddSource::GitHub { path, .. } => path.as_deref(),
            SkillAddSource::Url(_) => None,
        },
    )
}

fn looks_like_url(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn tokenize_command(raw: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in raw.chars() {
        match quote {
            Some(mark) if ch == mark => quote = None,
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            None => current.push(ch),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

fn parse_source_token(token: &str) -> Result<SkillAddSource, String> {
    if looks_like_url(token) {
        return parse_url_source(token);
    }
    parse_github_shorthand(token)
}

fn parse_url_source(url: &str) -> Result<SkillAddSource, String> {
    let trimmed = url.trim();
    if let Some(rest) = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("https://www.github.com/"))
    {
        return parse_github_path(rest);
    }
    if trimmed.to_ascii_lowercase().ends_with(".zip")
        || trimmed.contains("codeload.github.com")
        || trimmed.contains("/archive/")
    {
        return Ok(SkillAddSource::Url(trimmed.to_string()));
    }
    Err("只支持 GitHub 仓库或 zip 下载地址".into())
}

fn parse_github_path(rest: &str) -> Result<SkillAddSource, String> {
    let rest = rest.trim_end_matches('/');
    let mut parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    if parts.len() < 2 {
        return Err("GitHub 地址需要 owner/repo".into());
    }
    let owner = parts.remove(0).to_string();
    let mut repo = parts.remove(0).to_string();
    if let Some(stripped) = repo.strip_suffix(".git") {
        repo = stripped.to_string();
    }
    let mut rev = None;
    let mut path = None;
    if parts.first().copied() == Some("tree") || parts.first().copied() == Some("blob") {
        parts.remove(0);
        if parts.is_empty() {
            return Err("GitHub tree 地址缺少分支或路径".into());
        }
        rev = Some(parts.remove(0).to_string());
        if !parts.is_empty() {
            let joined = parts.join("/");
            path = Some(if parts.last().copied() == Some("SKILL.md") {
                parts[..parts.len() - 1].join("/")
            } else {
                joined
            });
        }
    }
    Ok(SkillAddSource::GitHub {
        owner,
        repo,
        rev,
        path,
    })
}

fn parse_github_shorthand(token: &str) -> Result<SkillAddSource, String> {
    let (spec, rev) = match token.split_once('@') {
        Some((spec, rev)) if !rev.is_empty() => (spec, Some(rev.to_string())),
        _ => (token, None),
    };
    let mut parts = spec.split('/');
    let owner = parts.next().unwrap_or_default();
    let repo = parts.next().unwrap_or_default();
    if owner.is_empty()
        || repo.is_empty()
        || parts.next().is_some()
        || !is_github_name(owner)
        || !is_github_name(repo.trim_end_matches(".git"))
    {
        return Err("安装源必须是 owner/repo，例如 vercel-labs/agent-skills".into());
    }
    let repo = repo.trim_end_matches(".git").to_string();
    Ok(SkillAddSource::GitHub {
        owner: owner.to_string(),
        repo,
        rev,
        path: None,
    })
}

fn is_github_name(value: &str) -> bool {
    let bytes = value.as_bytes();
    (1..=100).contains(&bytes.len())
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

async fn download_skill_source(
    source: &SkillAddSource,
    proxy: Option<&str>,
) -> Result<Vec<u8>, String> {
    match source {
        SkillAddSource::Url(url) => download_bytes(url, proxy).await,
        SkillAddSource::GitHub {
            owner, repo, rev, ..
        } => download_github_zip(owner, repo, rev.as_deref(), proxy).await,
    }
}

async fn download_github_zip(
    owner: &str,
    repo: &str,
    rev: Option<&str>,
    proxy: Option<&str>,
) -> Result<Vec<u8>, String> {
    let mut urls = Vec::new();
    if let Some(rev) = rev {
        urls.push(format!(
            "https://codeload.github.com/{owner}/{repo}/zip/refs/tags/{rev}"
        ));
        urls.push(format!(
            "https://codeload.github.com/{owner}/{repo}/zip/refs/heads/{rev}"
        ));
        urls.push(format!(
            "https://codeload.github.com/{owner}/{repo}/zip/{rev}"
        ));
    } else {
        urls.push(format!(
            "https://codeload.github.com/{owner}/{repo}/zip/refs/heads/main"
        ));
        urls.push(format!(
            "https://codeload.github.com/{owner}/{repo}/zip/refs/heads/master"
        ));
    }
    let mut last_error = String::new();
    for url in urls {
        match download_bytes(&url, proxy).await {
            Ok(bytes) => return Ok(bytes),
            Err(error) => last_error = error,
        }
    }
    Err(format!("无法下载 {owner}/{repo}：{last_error}"))
}

async fn download_bytes(url: &str, proxy: Option<&str>) -> Result<Vec<u8>, String> {
    let mut builder = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(90))
        .redirect(reqwest::redirect::Policy::limited(5))
        .user_agent(concat!("xgrass/", env!("CARGO_PKG_VERSION")));
    if let Some(proxy) = proxy.map(str::trim).filter(|value| !value.is_empty()) {
        let proxy = reqwest::Proxy::all(proxy)
            .map_err(|error| format!("invalid proxy address: {error}"))?;
        builder = builder.proxy(proxy);
    } else {
        builder = builder.no_proxy();
    }
    let client = builder.build().map_err(|error| error.to_string())?;
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| format!("下载失败：{error}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!("HTTP {status}"));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("读取下载内容失败：{error}"))?;
    if bytes.len() as u64 > MAX_SKILL_ZIP_BYTES {
        return Err("下载内容超过 32 MB".into());
    }
    Ok(bytes.to_vec())
}

fn extract_skill_zip(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|error| format!("不是有效的 zip：{error}"))?;
    if archive.len() > MAX_SKILL_ZIP_ENTRIES {
        return Err(format!(
            "zip 条目过多（{} > {MAX_SKILL_ZIP_ENTRIES}）",
            archive.len()
        ));
    }
    std::fs::create_dir_all(dest).map_err(|error| format!("创建临时目录失败：{error}"))?;
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| format!("读取 zip 条目失败：{error}"))?;
        let raw_name = entry
            .name()
            .map_err(|error| format!("zip 条目名无效：{error}"))?
            .to_string();
        let Some(relative) = enclosed_skill_path(&raw_name) else {
            return Err(format!("zip 路径不安全：{raw_name}"));
        };
        if entry.is_symlink()
            || entry
                .unix_mode()
                .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(format!("zip 含有符号链接：{raw_name}"));
        }
        let size = entry.size();
        if size > MAX_SKILL_ZIP_ENTRY_BYTES {
            return Err(format!("zip 条目过大：{raw_name}"));
        }
        total = total.saturating_add(size);
        if total > MAX_SKILL_ZIP_TOTAL_BYTES {
            return Err("解压后超过 64 MB".into());
        }
        let target = dest.join(&relative);
        if !target.starts_with(dest) {
            return Err(format!("zip 路径不安全：{raw_name}"));
        }
        if raw_name.ends_with('/') || entry.is_dir() {
            std::fs::create_dir_all(&target)
                .map_err(|error| format!("创建 {} 失败：{error}", target.display()))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("创建 {} 失败：{error}", parent.display()))?;
        }
        let mut file = std::fs::File::create(&target)
            .map_err(|error| format!("写入 {} 失败：{error}", target.display()))?;
        std::io::copy(&mut entry, &mut file)
            .map_err(|error| format!("写入 {} 失败：{error}", target.display()))?;
    }
    Ok(())
}

fn enclosed_skill_path(name: &str) -> Option<PathBuf> {
    if name.contains('\\') || name.starts_with('/') || name.starts_with([':', '~']) {
        return None;
    }
    let mut out = PathBuf::new();
    for part in name.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." || part.contains(':') {
            return None;
        }
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

fn install_extracted_skills(
    config: &Config,
    extracted: &Path,
    skill_filter: &[String],
    path_prefix: Option<&str>,
) -> Result<SkillImportResult, String> {
    let mut skill_files = Vec::new();
    collect_extracted_skill_files(extracted, extracted, &mut skill_files);
    skill_files.sort_by_key(|path| path.components().count());
    let mut roots: Vec<PathBuf> = Vec::new();
    for file in &skill_files {
        let Some(root) = file.parent() else {
            continue;
        };
        if roots.iter().any(|kept| root.starts_with(kept)) {
            continue;
        }
        if let Some(prefix) = path_prefix
            .map(normalize_zip_prefix)
            .filter(|value| !value.is_empty())
        {
            let relative = root
                .strip_prefix(extracted)
                .unwrap_or(root)
                .to_string_lossy()
                .replace('\\', "/");
            if relative != prefix && !relative.starts_with(&(prefix.clone() + "/")) {
                continue;
            }
        }
        roots.push(root.to_path_buf());
    }
    if roots.is_empty() {
        return Err("zip 里没有找到 SKILL.md".into());
    }
    let dest_root = workspace_dir(config);
    std::fs::create_dir_all(&dest_root)
        .map_err(|error| format!("创建 {} 失败：{error}", dest_root.display()))?;
    let filter: Vec<String> = skill_filter
        .iter()
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .collect();
    let mut result = SkillImportResult::default();
    let mut seen = HashSet::new();
    for root in roots {
        let Ok(name) = skill_name_for_dir(&root) else {
            continue;
        };
        if !filter.is_empty() && !filter.iter().any(|wanted| wanted == &name) {
            continue;
        }
        if !seen.insert(name.clone()) {
            result.skipped.push(name);
            continue;
        }
        let dest = dest_root.join(&name);
        if dest.exists() {
            result.skipped.push(name);
            continue;
        }
        copy_dir(&root, &dest)?;
        result.imported.push(name);
    }
    if result.imported.is_empty() && result.skipped.is_empty() {
        return Err("没有匹配的技能可导入".into());
    }
    result.imported.sort();
    result.skipped.sort();
    if result.imported.is_empty() {
        return Err(format!("技能已存在：{}", result.skipped.join("、")));
    }
    Ok(result)
}

fn collect_extracted_skill_files(root: &Path, dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_extracted_skill_files(root, &path, files);
        } else if path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("SKILL.md"))
        {
            files.push(path);
        }
    }
}

fn skill_name_for_dir(dir: &Path) -> Result<String, String> {
    if let Some(folder) = dir.file_name().and_then(|name| name.to_str()) {
        if let Ok(name) = validate_name(folder) {
            return Ok(name);
        }
    }
    let text = std::fs::read_to_string(dir.join("SKILL.md"))
        .map_err(|error| format!("读取 SKILL.md 失败：{error}"))?;
    if let Some(name) = frontmatter_name(&text) {
        return validate_name(&name);
    }
    Err("无法确定技能名".into())
}

fn frontmatter_name(text: &str) -> Option<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    for line in lines {
        if line.trim() == "---" {
            break;
        }
        let line = line.trim();
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.trim() != "name" {
            continue;
        }
        let name = value
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .trim()
            .to_string();
        if !name.is_empty() {
            return Some(name);
        }
    }
    None
}

fn normalize_zip_prefix(prefix: &str) -> String {
    prefix.trim().trim_matches('/').replace('\\', "/")
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|error| format!("创建 {} 失败：{error}", to.display()))?;
    let mut pending = vec![from.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let entries = std::fs::read_dir(&dir)
            .map_err(|error| format!("读取 {} 失败：{error}", dir.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("读取目录失败：{error}"))?;
            let source = entry.path();
            let relative = source
                .strip_prefix(from)
                .map_err(|_| "复制技能时路径逃逸".to_string())?;
            let dest = to.join(relative);
            if source.is_dir() {
                std::fs::create_dir_all(&dest)
                    .map_err(|error| format!("创建 {} 失败：{error}", dest.display()))?;
                pending.push(source);
            } else {
                if let Some(parent) = dest.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|error| format!("创建 {} 失败：{error}", parent.display()))?;
                }
                std::fs::copy(&source, &dest)
                    .map_err(|error| format!("复制 {} 失败：{error}", source.display()))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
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
            embedded_root: None,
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

    #[test]
    fn parse_skills_add_accepts_npx_github_and_url() {
        let parsed =
            parse_skills_add("npx skills add gamedev-skills/awesome-gamedev-agent-skills -y")
                .unwrap();
        assert_eq!(
            parsed.source,
            SkillAddSource::GitHub {
                owner: "gamedev-skills".into(),
                repo: "awesome-gamedev-agent-skills".into(),
                rev: None,
                path: None,
            }
        );
        let parsed = parse_skills_add(
            "npx skills add vercel-labs/agent-skills --skill frontend-design -a claude-code",
        )
        .unwrap();
        assert_eq!(parsed.skills, vec!["frontend-design"]);
        let parsed = parse_skills_add("owner/repo@v1.2.3").unwrap();
        match parsed.source {
            SkillAddSource::GitHub { repo, rev, .. } => {
                assert_eq!(repo, "repo");
                assert_eq!(rev.as_deref(), Some("v1.2.3"));
            }
            other => panic!("{other:?}"),
        }
        let parsed = parse_skills_add(
            "https://github.com/vercel-labs/agent-skills/tree/main/skills/web-design-guidelines",
        )
        .unwrap();
        match parsed.source {
            SkillAddSource::GitHub {
                owner, path, rev, ..
            } => {
                assert_eq!(owner, "vercel-labs");
                assert_eq!(rev.as_deref(), Some("main"));
                assert_eq!(path.as_deref(), Some("skills/web-design-guidelines"));
            }
            other => panic!("{other:?}"),
        }
        assert!(parse_skills_add("npx skills add --list owner/repo").is_err());
        assert!(parse_skills_add("not a source").is_err());
    }

    fn skill_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, body) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn import_zip_copies_nested_skills_and_skips_existing() {
        let dir = temp_dir();
        let config = config_for(&dir);
        let bytes = skill_zip(&[
            (
                "pack-main/skills/review/SKILL.md",
                "---\nname: review\ndescription: Review diffs\n---\nCheck the diff.\n",
            ),
            ("pack-main/skills/review/notes.md", "extra\n"),
            (
                "pack-main/skills/release-notes/SKILL.md",
                "---\nname: release-notes\ndescription: Notes\n---\nWrite notes.\n",
            ),
        ]);
        let first = import_zip(&config, &bytes, &[], None).unwrap();
        assert_eq!(first.imported, vec!["release-notes", "review"]);
        assert!(first.skipped.is_empty());
        let review = dir.join(".xgrass-chat/skills/review/SKILL.md");
        assert!(std::fs::read_to_string(&review)
            .unwrap()
            .contains("Check the diff."));
        assert!(dir.join(".xgrass-chat/skills/review/notes.md").is_file());

        let again = import_zip(&config, &bytes, &[], None);
        assert!(again.unwrap_err().contains("已存在"));

        let filtered = import_zip(
            &config,
            &skill_zip(&[(
                "other/SKILL.md",
                "---\nname: other\ndescription: Other\n---\nBody.\n",
            )]),
            &["missing".into()],
            None,
        );
        assert!(filtered.unwrap_err().contains("没有匹配"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_zip_rejects_path_escape() {
        let dir = temp_dir();
        let config = config_for(&dir);
        let bytes = skill_zip(&[(
            "../escape/SKILL.md",
            "---\nname: escape\ndescription: x\n---\n",
        )]);
        assert!(import_zip(&config, &bytes, &[], None)
            .unwrap_err()
            .contains("不安全"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_markdown_uses_frontmatter_name() {
        let dir = temp_dir();
        let config = config_for(&dir);
        let result = import_markdown(
            &config,
            "---\nname: weekly-review\ndescription: Review notes\n---\n\nCheck owners.\n",
            Some("ignored"),
        )
        .unwrap();
        assert_eq!(result.imported, vec!["weekly-review"]);
        let text = std::fs::read_to_string(dir.join(".xgrass-chat/skills/weekly-review/SKILL.md"))
            .unwrap();
        assert!(text.contains("Check owners."));
        let again = import_markdown(
            &config,
            "---\nname: weekly-review\ndescription: Review notes\n---\n\nCheck owners.\n",
            None,
        );
        assert!(again.unwrap_err().contains("已存在"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_markdown_wraps_plain_file_from_stem() {
        let dir = temp_dir();
        let config = config_for(&dir);
        let result = import_markdown(
            &config,
            "# Release notes\n\nWrite the changelog.\n",
            Some("release-notes"),
        )
        .unwrap();
        assert_eq!(result.imported, vec!["release-notes"]);
        let text = std::fs::read_to_string(dir.join(".xgrass-chat/skills/release-notes/SKILL.md"))
            .unwrap();
        assert!(text.contains("name: release-notes"));
        assert!(text.contains("description: Release notes"));
        assert!(text.contains("Write the changelog."));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_markdown_slugs_heading_when_stem_is_skill() {
        let dir = temp_dir();
        let config = config_for(&dir);
        let result = import_markdown(
            &config,
            "# Weekly Review\n\nDo the review.\n",
            Some("SKILL"),
        )
        .unwrap();
        assert_eq!(result.imported, vec!["weekly-review"]);
        assert!(looks_like_markdown_skill("---\nname: x\n"));
        assert!(looks_like_markdown_skill("# Title"));
        assert!(!looks_like_markdown_skill("npx skills add owner/repo -y"));
        assert!(looks_like_zip(b"PK\x03\x04rest"));
        assert!(!looks_like_zip(b"# Title\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
