//! Titles and stored instruction text for user-created blank tasks.

/// Placeholder title when the client sends none.
pub(crate) const DEFAULT_DRAFT_TITLE: &str = "新任务";
/// Same cap `dispatch_task` applies to card titles.
const PLACEHOLDER_MAX_CHARS: usize = 80;
/// Length of the title derived from the first message.
const DERIVED_MAX_CHARS: usize = 40;

/// The raw composer input of one message that may start a draft.
#[derive(Debug, Clone, Default)]
pub(crate) struct DraftSeed {
    pub(crate) text: String,
    /// Attachment file names, then referenced workspace paths.
    pub(crate) names: Vec<String>,
}

fn collapse(line: &str) -> String {
    line.split(|ch: char| ch.is_whitespace() || ch.is_control())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn first_line(text: &str) -> Option<String> {
    text.lines().map(collapse).find(|line| !line.is_empty())
}

fn shorten(line: &str) -> String {
    if line.chars().count() <= DERIVED_MAX_CHARS {
        return line.to_string();
    }
    let head: String = line.chars().take(DERIVED_MAX_CHARS).collect();
    format!("{}…", head.trim_end())
}

fn base_name(path: &str) -> String {
    let trimmed = path.trim().trim_end_matches(['/', '\\']);
    collapse(trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed))
}

/// Placeholder stored on a new draft.
pub(crate) fn placeholder_title(raw: Option<&str>) -> String {
    let title: String = collapse(raw.unwrap_or(""))
        .chars()
        .take(PLACEHOLDER_MAX_CHARS)
        .collect();
    let title = title.trim();
    if title.is_empty() {
        DEFAULT_DRAFT_TITLE.to_string()
    } else {
        title.to_string()
    }
}

/// `(task, title)` for the messages that start a draft. Both are non-empty:
/// messages without text fall back to file names, then to the placeholder.
pub(crate) fn started_fields(seeds: &[DraftSeed], placeholder: &str) -> (String, String) {
    let texts: Vec<&str> = seeds
        .iter()
        .map(|seed| seed.text.trim())
        .filter(|text| !text.is_empty())
        .collect();
    let mut names: Vec<String> = Vec::new();
    for name in seeds.iter().flat_map(|seed| &seed.names) {
        let name = base_name(name);
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    let fallback = placeholder_title(Some(placeholder));
    let task = texts.join("\n\n");
    let title = match first_line(&task).or_else(|| names.first().cloned()) {
        Some(line) => shorten(&line),
        None => fallback.clone(),
    };
    let task = if !task.is_empty() {
        task
    } else if !names.is_empty() {
        names.join(", ")
    } else {
        fallback
    };
    (task, title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed(text: &str, names: &[&str]) -> DraftSeed {
        DraftSeed {
            text: text.into(),
            names: names.iter().map(|name| name.to_string()).collect(),
        }
    }

    #[test]
    fn placeholder_defaults_and_caps_by_chars() {
        assert_eq!(placeholder_title(None), "新任务");
        assert_eq!(placeholder_title(Some("  \n ")), "新任务");
        assert_eq!(placeholder_title(Some(" New task ")), "New task");
        assert_eq!(
            placeholder_title(Some(&"题".repeat(200))).chars().count(),
            80
        );
    }

    #[test]
    fn title_comes_from_the_first_non_empty_line() {
        let (task, title) = started_fields(&[seed("\n  整理  周报 \n第二行", &[])], "新任务");
        assert_eq!(task, "整理  周报 \n第二行");
        assert_eq!(title, "整理 周报");
        let (_, title) = started_fields(&[seed(&"长".repeat(60), &[])], "新任务");
        assert_eq!(title, format!("{}…", "长".repeat(40)));
    }

    #[test]
    fn messages_without_text_use_file_names_or_the_placeholder() {
        let fields = started_fields(&[seed(" ", &["a.pdf", "docs/b.md"])], "新任务");
        assert_eq!(fields, ("a.pdf, b.md".into(), "a.pdf".into()));
        let fields = started_fields(&[seed("", &["/"])], "New task");
        assert_eq!(fields, ("New task".into(), "New task".into()));
    }

    #[test]
    fn a_batch_prefers_text_over_file_names() {
        let fields = started_fields(&[seed("", &["a.pdf"]), seed("总结它", &[])], "新任务");
        assert_eq!(fields, ("总结它".into(), "总结它".into()));
    }
}
