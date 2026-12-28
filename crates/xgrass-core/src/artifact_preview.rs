//! Server-side parsers for Library artifact previews.
//!
//! Spreadsheets (xlsx) go through calamine; Word/PowerPoint packages are read
//! as zip + OOXML with quick-xml. Everything here takes bytes already checked
//! by the artifact store (workspace containment, size cap) and returns JSON
//! fragments; no HTML from the document is ever passed through unescaped.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use base64::Engine;
use calamine::{open_workbook_auto_from_rs, Reader};
use quick_xml::events::{BytesStart, Event};
use quick_xml::Reader as XmlReader;
use serde_json::{json, Value};
use zip::ZipArchive;

pub const MAX_SHEET_ROWS: usize = 200;
pub const MAX_SHEET_COLUMNS: usize = 80;
pub const MAX_SLIDES: usize = 300;
pub const MAX_SLIDE_IMAGES: usize = 8;

const MAX_OFFICE_XML_BYTES: u64 = 16 * 1024 * 1024;
const MAX_OFFICE_IMAGE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_DOCX_IMAGES: usize = 200;
const MAX_DOCX_TOTAL_IMAGE_BYTES: u64 = 24 * 1024 * 1024;
const MAX_SLIDE_TOTAL_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

const DOCX_STYLESHEET: &str = concat!(
    "html,body{margin:0;padding:0;background:#ffffff;color:#1f2328}",
    "body{padding:18px 20px;font-family:-apple-system,BlinkMacSystemFont,\"Segoe UI\",",
    "\"Microsoft YaHei UI\",\"PingFang SC\",sans-serif;font-size:14px;line-height:1.6;",
    "overflow-wrap:anywhere;word-break:break-word}",
    "p{margin:0 0 10px}",
    "h1,h2,h3,h4,h5,h6{margin:16px 0 8px;line-height:1.3;font-weight:650}",
    "h1{font-size:22px}h2{font-size:19px}h3{font-size:17px}h4{font-size:15px}h5,h6{font-size:14px}",
    "table{border-collapse:collapse;width:100%;margin:10px 0;font-size:13px}",
    "td,th{border:0.5px solid #d0d7de;padding:5px 8px;vertical-align:top}",
    "img{max-width:100%;height:auto}",
    "a{color:#0969da;text-decoration:underline}"
);

/// Preview a spreadsheet workbook with row/column caps matching the chat preview.
pub fn preview_xlsx(bytes: &[u8]) -> Result<Value, String> {
    let cursor = Cursor::new(bytes.to_vec());
    let mut workbook = open_workbook_auto_from_rs(cursor)
        .map_err(|error| format!("cannot read workbook: {error}"))?;
    let names = workbook.sheet_names();
    let mut sheets = Vec::new();
    let mut any_truncated = false;
    for name in names {
        let Ok(range) = workbook.worksheet_range(&name) else {
            continue;
        };
        let (height, width) = range.get_size();
        let row_limit = height.min(MAX_SHEET_ROWS);
        let column_limit = width.min(MAX_SHEET_COLUMNS);
        let rows_truncated = height > MAX_SHEET_ROWS;
        let columns_truncated = width > MAX_SHEET_COLUMNS;
        let truncated = rows_truncated || columns_truncated;
        any_truncated |= truncated;
        let mut rows = Vec::with_capacity(row_limit);
        for row in range.rows().take(row_limit) {
            let mut cells: Vec<String> = row
                .iter()
                .take(column_limit)
                .map(|cell| cell.to_string())
                .collect();
            while cells.last().is_some_and(|cell| cell.is_empty()) {
                cells.pop();
            }
            rows.push(cells);
        }
        sheets.push(json!({
            "name": name,
            "rows": rows,
            "truncated": truncated,
            "rowsTruncated": rows_truncated,
            "columnsTruncated": columns_truncated,
        }));
    }
    Ok(json!({
        "sheets": sheets,
        "truncated": any_truncated,
    }))
}

/// Preview a PowerPoint deck as slide text plus embedded images, matching the
/// chat preview's 300-slide / 8-image-per-slide caps.
pub fn preview_pptx(bytes: &[u8]) -> Result<Value, String> {
    let mut archive = open_zip(bytes)?;
    let mut slide_names: Vec<(u32, String)> = archive
        .file_names()
        .filter_map(|name| name.ok())
        .filter_map(|name| slide_number(&name).map(|number| (number, name.into_owned())))
        .collect();
    slide_names.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.cmp(&right.1)));
    let total = slide_names.len();
    let truncated = total > MAX_SLIDES;
    let mut budget = ImageBudget::new(MAX_SLIDES * MAX_SLIDE_IMAGES, MAX_SLIDE_TOTAL_IMAGE_BYTES);
    let mut slides = Vec::with_capacity(total.min(MAX_SLIDES));
    for (number, name) in slide_names.into_iter().take(MAX_SLIDES) {
        let Some(xml) = read_zip_text(&mut archive, &name, MAX_OFFICE_XML_BYTES)? else {
            continue;
        };
        let lines = pptx_paragraph_lines(&xml)?;
        let images = pptx_slide_images(&mut archive, number, &mut budget)?;
        slides.push(json!({
            "index": number,
            "lines": lines,
            "images": images,
        }));
    }
    Ok(json!({
        "slides": slides,
        "truncated": truncated,
    }))
}

/// Preview a Word document as a self-contained, script-free HTML document.
/// Text is escaped and only a fixed allowlist of tags is emitted.
pub fn preview_docx(bytes: &[u8]) -> Result<Value, String> {
    let mut archive = open_zip(bytes)?;
    let styles = match read_zip_text(&mut archive, "word/styles.xml", MAX_OFFICE_XML_BYTES)? {
        Some(xml) => parse_style_names(&xml)?,
        None => HashMap::new(),
    };
    let rels = match read_zip_text(
        &mut archive,
        "word/_rels/document.xml.rels",
        MAX_OFFICE_XML_BYTES,
    )? {
        Some(xml) => parse_relationships(&xml)?,
        None => HashMap::new(),
    };
    let Some(document) = read_zip_text(&mut archive, "word/document.xml", MAX_OFFICE_XML_BYTES)?
    else {
        return Err("document.xml is missing from the package".into());
    };
    let mut budget = ImageBudget::new(MAX_DOCX_IMAGES, MAX_DOCX_TOTAL_IMAGE_BYTES);
    let body = render_docx_body(&document, &styles, &rels, &mut archive, &mut budget)?;
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><style>{DOCX_STYLESHEET}</style></head><body>{body}</body></html>"
    );
    Ok(json!({ "html": html }))
}

fn open_zip(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>, String> {
    ZipArchive::new(Cursor::new(bytes)).map_err(|error| format!("cannot open package: {error}"))
}

fn read_zip_bytes(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    limit: u64,
) -> Result<Option<Vec<u8>>, String> {
    let mut entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(zip::result::ZipError::FileNotFound) => return Ok(None),
        Err(error) => return Err(format!("cannot read {name}: {error}")),
    };
    if entry.size() > limit {
        return Err(format!("{name} is too large to preview"));
    }
    let mut bytes = Vec::new();
    entry
        .by_ref()
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("cannot read {name}: {error}"))?;
    if bytes.len() as u64 > limit {
        return Err(format!("{name} is too large to preview"));
    }
    Ok(Some(bytes))
}

fn read_zip_text(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    limit: u64,
) -> Result<Option<String>, String> {
    match read_zip_bytes(archive, name, limit)? {
        Some(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        None => Ok(None),
    }
}

fn slide_number(name: &str) -> Option<u32> {
    let rest = name
        .strip_prefix("ppt/slides/slide")?
        .strip_suffix(".xml")?;
    if rest.is_empty() || !rest.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    rest.parse::<u32>().ok()
}

fn xml_error(error: impl std::fmt::Display) -> String {
    format!("invalid XML in package: {error}")
}

fn attr_value(
    element: &BytesStart<'_>,
    reader: &XmlReader<&[u8]>,
    wanted: &[u8],
) -> Result<Option<String>, String> {
    for attribute in element.attributes() {
        let attribute = attribute.map_err(xml_error)?;
        if attribute.key.local_name().as_ref() == wanted {
            let value = attribute
                .decode_and_unescape_value(reader)
                .map_err(xml_error)?;
            return Ok(Some(value.into_owned()));
        }
    }
    Ok(None)
}

fn flag_on(element: &BytesStart<'_>, reader: &XmlReader<&[u8]>) -> Result<bool, String> {
    match attr_value(element, reader, b"val")? {
        None => Ok(true),
        Some(value) => {
            let normalized = value.trim().to_ascii_lowercase();
            Ok(!matches!(
                normalized.as_str(),
                "0" | "false" | "off" | "none" | "no"
            ))
        }
    }
}

/// Extract slide paragraph lines: join every `a:t` inside one `a:p`, trim
/// paragraphs, and fall back to individual `a:t` runs when no paragraph wraps
/// them (matching the chat preview's DOMParser logic).
fn pptx_paragraph_lines(xml: &str) -> Result<Vec<String>, String> {
    let mut reader = XmlReader::from_str(xml);
    reader.trim_text(false);
    let mut paragraphs = Vec::new();
    let mut all_texts = Vec::new();
    let mut current_p: Option<String> = None;
    let mut p_depth = 0usize;
    let mut current_t = String::new();
    let mut in_t = false;
    loop {
        let event = reader.read_event().map_err(xml_error)?;
        match event {
            Event::Start(element) => match element.local_name().as_ref() {
                b"p" => {
                    if current_p.is_none() {
                        current_p = Some(String::new());
                        p_depth = 1;
                    } else {
                        p_depth += 1;
                    }
                }
                b"t" => {
                    in_t = true;
                    current_t.clear();
                }
                _ => {}
            },
            Event::Empty(element) => {
                if element.local_name().as_ref() == b"p" {
                    // Empty paragraph has no text.
                }
            }
            Event::Text(text) if in_t => {
                current_t.push_str(&text.unescape().map_err(xml_error)?);
            }
            Event::CData(data) if in_t => {
                current_t.push_str(&String::from_utf8_lossy(data.as_ref()));
            }
            Event::End(element) => match element.local_name().as_ref() {
                b"t" => {
                    if in_t {
                        in_t = false;
                        let trimmed = current_t.trim();
                        if !trimmed.is_empty() {
                            all_texts.push(trimmed.to_string());
                        }
                        if let Some(buffer) = current_p.as_mut() {
                            buffer.push_str(&current_t);
                        }
                    }
                }
                b"p" => {
                    if p_depth > 0 {
                        p_depth -= 1;
                        if p_depth == 0 {
                            if let Some(buffer) = current_p.take() {
                                let line = buffer.trim();
                                if !line.is_empty() {
                                    paragraphs.push(line.to_string());
                                }
                            }
                        }
                    }
                }
                _ => {}
            },
            Event::Eof => break,
            _ => {}
        }
    }
    if paragraphs.is_empty() {
        Ok(all_texts)
    } else {
        Ok(paragraphs)
    }
}

struct Relationship {
    kind: String,
    target: String,
    external: bool,
}

fn parse_relationships(xml: &str) -> Result<HashMap<String, Relationship>, String> {
    let mut reader = XmlReader::from_str(xml);
    reader.trim_text(true);
    let mut rels = HashMap::new();
    loop {
        let event = reader.read_event().map_err(xml_error)?;
        let element = match &event {
            Event::Start(element) | Event::Empty(element) => element,
            Event::Eof => break,
            _ => continue,
        };
        if element.local_name().as_ref() != b"Relationship" {
            continue;
        }
        let Some(id) = attr_value(element, &reader, b"Id")? else {
            continue;
        };
        let kind = attr_value(element, &reader, b"Type")?.unwrap_or_default();
        let target = attr_value(element, &reader, b"Target")?.unwrap_or_default();
        let external = attr_value(element, &reader, b"TargetMode")?
            .is_some_and(|mode| mode.eq_ignore_ascii_case("external"));
        rels.insert(
            id,
            Relationship {
                kind,
                target,
                external,
            },
        );
    }
    Ok(rels)
}

fn parse_style_names(xml: &str) -> Result<HashMap<String, String>, String> {
    let mut reader = XmlReader::from_str(xml);
    reader.trim_text(true);
    let mut names = HashMap::new();
    let mut current_id: Option<String> = None;
    let mut current_name: Option<String> = None;
    loop {
        let event = reader.read_event().map_err(xml_error)?;
        match event {
            Event::Start(element) => match element.local_name().as_ref() {
                b"style" => {
                    current_id = attr_value(&element, &reader, b"styleId")?;
                    current_name = None;
                }
                b"name" => {
                    if current_id.is_some() {
                        if let Some(value) = attr_value(&element, &reader, b"val")? {
                            current_name = Some(value);
                        }
                    }
                }
                _ => {}
            },
            Event::Empty(element) => {
                if element.local_name().as_ref() == b"name" && current_id.is_some() {
                    if let Some(value) = attr_value(&element, &reader, b"val")? {
                        current_name = Some(value);
                    }
                }
            }
            Event::End(element) => {
                if element.local_name().as_ref() == b"style" {
                    if let (Some(id), Some(name)) = (current_id.take(), current_name.take()) {
                        names.insert(id, name.to_ascii_lowercase());
                    }
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(names)
}

fn pptx_slide_images(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    slide: u32,
    budget: &mut ImageBudget,
) -> Result<Vec<String>, String> {
    let rels_path = format!("ppt/slides/_rels/slide{slide}.xml.rels");
    let Some(xml) = read_zip_text(archive, &rels_path, MAX_OFFICE_XML_BYTES)? else {
        return Ok(Vec::new());
    };
    let rels = parse_relationships(&xml)?;
    let base = format!("ppt/slides/slide{slide}.xml");
    let mut targets: Vec<String> = Vec::new();
    for rel in rels.values() {
        if !rel.kind.ends_with("/image") || rel.external || rel.target.is_empty() {
            continue;
        }
        let Some(path) = resolve_part_target(&base, &rel.target) else {
            continue;
        };
        if !targets.contains(&path) {
            targets.push(path);
        }
        if targets.len() >= MAX_SLIDE_IMAGES {
            break;
        }
    }
    let mut images = Vec::new();
    for path in targets {
        if let Some(uri) = load_zip_image_data_uri(archive, &path, budget) {
            images.push(uri);
        }
    }
    Ok(images)
}

struct ImageBudget {
    count: usize,
    count_limit: usize,
    bytes: u64,
    byte_limit: u64,
}

impl ImageBudget {
    fn new(count_limit: usize, byte_limit: u64) -> Self {
        Self {
            count: 0,
            count_limit,
            bytes: 0,
            byte_limit,
        }
    }

    fn take(&mut self, bytes: u64) -> bool {
        if self.count >= self.count_limit || self.bytes.saturating_add(bytes) > self.byte_limit {
            return false;
        }
        self.count += 1;
        self.bytes += bytes;
        true
    }
}

fn image_mime_for_path(path: &str) -> Option<&'static str> {
    let extension = path.rsplit('.').next()?.to_ascii_lowercase();
    Some(match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

fn load_zip_image_data_uri(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    path: &str,
    budget: &mut ImageBudget,
) -> Option<String> {
    if budget.count >= budget.count_limit {
        return None;
    }
    let mime = image_mime_for_path(path)?;
    let remaining = budget.byte_limit.saturating_sub(budget.bytes);
    let limit = MAX_OFFICE_IMAGE_BYTES.min(remaining);
    if limit == 0 {
        return None;
    }
    let bytes = read_zip_bytes(archive, path, limit).ok().flatten()?;
    if bytes.is_empty() || !budget.take(bytes.len() as u64) {
        return None;
    }
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{mime};base64,{encoded}"))
}

/// Resolve an OOXML relationship target relative to the part that owns it.
/// Targets never escape the package root.
fn resolve_part_target(base_part: &str, target: &str) -> Option<String> {
    let target = target.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    if !target.starts_with('/') {
        let mut base_parts: Vec<&str> = base_part
            .split('/')
            .filter(|part| !part.is_empty())
            .collect();
        base_parts.pop()?;
        parts.extend(base_parts);
    }
    for segment in target.trim_start_matches('/').split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn heading_level(style_id: Option<&str>, styles: &HashMap<String, String>) -> Option<u8> {
    let id = style_id?.trim();
    if id.is_empty() {
        return None;
    }
    let lower = id.to_ascii_lowercase();
    let mut candidates = vec![lower];
    if let Some(name) = styles.get(id) {
        candidates.push(name.clone());
    }
    for candidate in candidates {
        let compact: String = candidate
            .chars()
            .filter(|character| {
                !character.is_whitespace() && *character != '-' && *character != '_'
            })
            .collect();
        if compact == "title" {
            return Some(1);
        }
        if let Some(rest) = compact.strip_prefix("heading") {
            if let Ok(level) = rest.parse::<u8>() {
                if (1..=6).contains(&level) {
                    return Some(level);
                }
            }
        }
    }
    None
}

fn escape_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for character in raw.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\u{00a0}' => out.push_str("&nbsp;"),
            other => out.push(other),
        }
    }
    out
}

fn escape_attr(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for character in raw.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

fn safe_href(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.starts_with('#') {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

struct ParaState {
    style_id: Option<String>,
    html: String,
}

#[derive(Default)]
struct RunState {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    started: bool,
}

fn append_inline(para: &mut ParaState, run: &mut Option<RunState>, html: &str) {
    if html.is_empty() {
        return;
    }
    if let Some(state) = run.as_mut() {
        if !state.started {
            state.started = true;
            if state.bold {
                para.html.push_str("<strong>");
            }
            if state.italic {
                para.html.push_str("<em>");
            }
            if state.underline {
                para.html.push_str("<u>");
            }
            if state.strike {
                para.html.push_str("<s>");
            }
        }
    }
    para.html.push_str(html);
}

fn close_run_formatting(para: &mut ParaState, state: &RunState) {
    if !state.started {
        return;
    }
    if state.strike {
        para.html.push_str("</s>");
    }
    if state.underline {
        para.html.push_str("</u>");
    }
    if state.italic {
        para.html.push_str("</em>");
    }
    if state.bold {
        para.html.push_str("</strong>");
    }
}

fn apply_run_flag(
    run: &mut Option<RunState>,
    name: &[u8],
    element: &BytesStart<'_>,
    reader: &XmlReader<&[u8]>,
) -> Result<bool, String> {
    let Some(state) = run.as_mut() else {
        return Ok(false);
    };
    let on = flag_on(element, reader)?;
    match name {
        b"b" => state.bold = on,
        b"i" => state.italic = on,
        b"u" => state.underline = on,
        b"strike" => state.strike = on,
        _ => return Ok(false),
    }
    Ok(true)
}

fn append_image(
    para: &mut ParaState,
    run: &mut Option<RunState>,
    rels: &HashMap<String, Relationship>,
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    budget: &mut ImageBudget,
    rel_id: Option<String>,
) {
    let Some(rel_id) = rel_id else {
        return;
    };
    let Some(rel) = rels.get(&rel_id) else {
        return;
    };
    if rel.external {
        return;
    }
    let Some(path) = resolve_part_target("word/document.xml", &rel.target) else {
        return;
    };
    if let Some(uri) = load_zip_image_data_uri(archive, &path, budget) {
        append_inline(
            para,
            run,
            &format!("<img src=\"{}\" alt=\"\">", escape_attr(&uri)),
        );
    }
}

fn render_docx_body(
    xml: &str,
    styles: &HashMap<String, String>,
    rels: &HashMap<String, Relationship>,
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    budget: &mut ImageBudget,
) -> Result<String, String> {
    let mut reader = XmlReader::from_str(xml);
    reader.trim_text(false);
    let mut out = String::new();
    let mut para: Option<ParaState> = None;
    let mut para_depth = 0usize;
    let mut run: Option<RunState> = None;
    let mut in_paragraph_props = false;
    let mut in_text = false;
    let mut links: Vec<bool> = Vec::new();

    loop {
        let event = reader.read_event().map_err(xml_error)?;
        match event {
            Event::Start(element) => {
                let local = element.local_name();
                let name = local.as_ref();
                match name {
                    b"p" => {
                        if para.is_none() {
                            para = Some(ParaState {
                                style_id: None,
                                html: String::new(),
                            });
                            para_depth = 1;
                        } else {
                            para_depth += 1;
                        }
                    }
                    b"pPr" => {
                        if run.is_none() && para.is_some() {
                            in_paragraph_props = true;
                        }
                    }
                    b"pStyle" => {
                        if in_paragraph_props {
                            if let (Some(para), Some(style)) =
                                (para.as_mut(), attr_value(&element, &reader, b"val")?)
                            {
                                if para.style_id.is_none() {
                                    para.style_id = Some(style);
                                }
                            }
                        }
                    }
                    b"r" => {
                        if para.is_some() {
                            run = Some(RunState::default());
                        }
                    }
                    b"t" => {
                        if para.is_some() {
                            in_text = true;
                        }
                    }
                    b"br" => {
                        if let Some(para) = para.as_mut() {
                            append_inline(para, &mut run, "<br>");
                        }
                    }
                    b"tab" => {
                        if let Some(para) = para.as_mut() {
                            append_inline(para, &mut run, "&emsp;");
                        }
                    }
                    b"b" | b"i" | b"u" | b"strike" => {
                        apply_run_flag(&mut run, name, &element, &reader)?;
                    }
                    b"hyperlink" => {
                        let rel_id = attr_value(&element, &reader, b"id")?;
                        let anchor = attr_value(&element, &reader, b"anchor")?;
                        let mut href: Option<String> = None;
                        if let Some(id) = rel_id {
                            if let Some(rel) = rels.get(&id) {
                                if safe_href(&rel.target) {
                                    href = Some(rel.target.trim().to_string());
                                }
                            }
                        }
                        if href.is_none() {
                            if let Some(anchor) = anchor {
                                let anchor = anchor.trim();
                                if !anchor.is_empty() {
                                    href = Some(format!("#{anchor}"));
                                }
                            }
                        }
                        let opened = match (href, para.as_mut()) {
                            (Some(href), Some(para)) if safe_href(&href) => {
                                para.html.push_str(&format!(
                                    "<a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">",
                                    escape_attr(&href)
                                ));
                                true
                            }
                            _ => false,
                        };
                        links.push(opened);
                    }
                    b"tbl" => out.push_str("<table>"),
                    b"tr" => out.push_str("<tr>"),
                    b"tc" => out.push_str("<td>"),
                    b"blip" => {
                        if let Some(para) = para.as_mut() {
                            append_image(
                                para,
                                &mut run,
                                rels,
                                archive,
                                budget,
                                attr_value(&element, &reader, b"embed")?,
                            );
                        }
                    }
                    b"imagedata" => {
                        if let Some(para) = para.as_mut() {
                            append_image(
                                para,
                                &mut run,
                                rels,
                                archive,
                                budget,
                                attr_value(&element, &reader, b"id")?,
                            );
                        }
                    }
                    _ => {}
                }
            }
            Event::Empty(element) => {
                let local = element.local_name();
                let name = local.as_ref();
                match name {
                    b"pStyle" => {
                        if in_paragraph_props {
                            if let (Some(para), Some(style)) =
                                (para.as_mut(), attr_value(&element, &reader, b"val")?)
                            {
                                if para.style_id.is_none() {
                                    para.style_id = Some(style);
                                }
                            }
                        }
                    }
                    b"b" | b"i" | b"u" | b"strike" => {
                        apply_run_flag(&mut run, name, &element, &reader)?;
                    }
                    b"br" => {
                        if let Some(para) = para.as_mut() {
                            append_inline(para, &mut run, "<br>");
                        }
                    }
                    b"tab" => {
                        if let Some(para) = para.as_mut() {
                            append_inline(para, &mut run, "&emsp;");
                        }
                    }
                    b"blip" => {
                        if let Some(para) = para.as_mut() {
                            append_image(
                                para,
                                &mut run,
                                rels,
                                archive,
                                budget,
                                attr_value(&element, &reader, b"embed")?,
                            );
                        }
                    }
                    b"imagedata" => {
                        if let Some(para) = para.as_mut() {
                            append_image(
                                para,
                                &mut run,
                                rels,
                                archive,
                                budget,
                                attr_value(&element, &reader, b"id")?,
                            );
                        }
                    }
                    _ => {}
                }
            }
            Event::Text(text) if in_text => {
                if let Some(para) = para.as_mut() {
                    let decoded = text.unescape().map_err(xml_error)?;
                    let escaped = escape_text(&decoded);
                    append_inline(para, &mut run, &escaped);
                }
            }
            Event::CData(data) if in_text => {
                if let Some(para) = para.as_mut() {
                    let raw = String::from_utf8_lossy(data.as_ref());
                    let escaped = escape_text(&raw);
                    append_inline(para, &mut run, &escaped);
                }
            }
            Event::End(element) => {
                let local = element.local_name();
                let name = local.as_ref();
                match name {
                    b"pPr" => in_paragraph_props = false,
                    b"t" => in_text = false,
                    b"r" => {
                        if let Some(state) = run.take() {
                            if let Some(para) = para.as_mut() {
                                close_run_formatting(para, &state);
                            }
                        }
                    }
                    b"p" => {
                        if para_depth > 0 {
                            para_depth -= 1;
                            if para_depth == 0 {
                                if let Some(state) = para.take() {
                                    let html = state.html.trim();
                                    if !html.is_empty() {
                                        let level =
                                            heading_level(state.style_id.as_deref(), styles);
                                        match level {
                                            Some(level) => {
                                                out.push_str(&format!(
                                                    "<h{level}>{html}</h{level}>"
                                                ));
                                            }
                                            None => {
                                                out.push_str("<p>");
                                                out.push_str(html);
                                                out.push_str("</p>");
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    b"hyperlink" => {
                        if let Some(opened) = links.pop() {
                            if opened {
                                if let Some(para) = para.as_mut() {
                                    para.html.push_str("</a>");
                                }
                            }
                        }
                    }
                    b"tbl" => out.push_str("</table>"),
                    b"tr" => out.push_str("</tr>"),
                    b"tc" => out.push_str("</td>"),
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn xlsx_bytes() -> Vec<u8> {
        zip_bytes(&[
            (
                "[Content_Types].xml",
                br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
                <Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
                  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
                  <Default Extension="xml" ContentType="application/xml"/>
                  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
                  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
                </Types>"#,
            ),
            (
                "_rels/.rels",
                br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
                <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
                </Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
                <workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
                  <sheets><sheet name="Data" sheetId="1" r:id="rId1"/></sheets>
                </workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
                <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
                </Relationships>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
                <worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
                  <sheetData>
                    <row r="1">
                      <c r="A1" t="inlineStr"><is><t>Name</t></is></c>
                      <c r="B1"><v>42</v></c>
                    </row>
                    <row r="2">
                      <c r="A2" t="inlineStr"><is><t>Alice</t></is></c>
                      <c r="B2"><v>7.5</v></c>
                    </row>
                  </sheetData>
                </worksheet>"#,
            ),
        ])
    }

    #[test]
    fn xlsx_small_table_returns_sheets_and_cells() {
        let value = preview_xlsx(&xlsx_bytes()).unwrap();
        assert_eq!(value["truncated"], false);
        let sheets = value["sheets"].as_array().unwrap();
        assert_eq!(sheets.len(), 1);
        assert_eq!(sheets[0]["name"], "Data");
        assert_eq!(sheets[0]["rows"][0][0], "Name");
        assert_eq!(sheets[0]["rows"][0][1], "42");
        assert_eq!(sheets[0]["rows"][1][0], "Alice");
        assert_eq!(sheets[0]["rows"][1][1], "7.5");
    }

    fn column_name(mut index: usize) -> String {
        let mut name = String::new();
        loop {
            name.insert(0, (b'A' + (index % 26) as u8) as char);
            if index < 26 {
                break name;
            }
            index = index / 26 - 1;
        }
    }

    #[test]
    fn xlsx_caps_rows_and_columns() {
        let mut sheet = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData>"#,
        );
        for row in 1..=(MAX_SHEET_ROWS + 5) {
            sheet.push_str(&format!("<row r=\"{row}\">"));
            for column in 0..=MAX_SHEET_COLUMNS {
                let name = format!("{}{}", column_name(column), row);
                sheet.push_str(&format!("<c r=\"{name}\"><v>{column}</v></c>"));
            }
            sheet.push_str("</row>");
        }
        sheet.push_str("</sheetData></worksheet>");
        let bytes = zip_bytes(&[
            (
                "[Content_Types].xml",
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
                  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
                  <Default Extension="xml" ContentType="application/xml"/>
                  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
                  <Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>
                </Types>"#,
            ),
            (
                "_rels/.rels",
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
                </Relationships>"#,
            ),
            (
                "xl/workbook.xml",
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
                  <sheets><sheet name="Big" sheetId="1" r:id="rId1"/></sheets>
                </workbook>"#,
            ),
            (
                "xl/_rels/workbook.xml.rels",
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
                </Relationships>"#,
            ),
            ("xl/worksheets/sheet1.xml", sheet.as_bytes()),
        ]);
        let value = preview_xlsx(&bytes).unwrap();
        let sheet = &value["sheets"][0];
        assert_eq!(sheet["rows"].as_array().unwrap().len(), MAX_SHEET_ROWS);
        assert_eq!(
            sheet["rows"][0].as_array().unwrap().len(),
            MAX_SHEET_COLUMNS
        );
        assert_eq!(sheet["rowsTruncated"], true);
        assert_eq!(sheet["columnsTruncated"], true);
        assert_eq!(value["truncated"], true);
    }

    fn docx_bytes() -> Vec<u8> {
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x02\x00\x00\x00\x03\x08\x06\x00\x00\x00";
        zip_bytes(&[
            (
                "word/document.xml",
                br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
                <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing">
                  <w:body>
                    <w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>Report title</w:t></w:r></w:p>
                    <w:p>
                      <w:r><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r>
                      <w:r><w:t> &lt;script&gt;alert(1)&lt;/script&gt;</w:t></w:r>
                    </w:p>
                    <w:p><w:r><w:drawing><wp:inline><a:graphic><a:graphicData><a:blip r:embed="rIdImg"/></a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>
                    <w:tbl>
                      <w:tr>
                        <w:tc><w:p><w:r><w:t>A1</w:t></w:r></w:p></w:tc>
                        <w:tc><w:p><w:r><w:t>B1</w:t></w:r></w:p></w:tc>
                      </w:tr>
                    </w:tbl>
                  </w:body>
                </w:document>"#,
            ),
            (
                "word/styles.xml",
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
                  <w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style>
                </w:styles>"#,
            ),
            (
                "word/_rels/document.xml.rels",
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                  <Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="media/image1.png"/>
                </Relationships>"#,
            ),
            ("word/media/image1.png", png),
        ])
    }

    #[test]
    fn docx_renderer_escapes_text_and_emits_allowed_markup() {
        let value = preview_docx(&docx_bytes()).unwrap();
        let html = value["html"].as_str().unwrap();
        assert!(html.contains("<h1>Report title</h1>"));
        assert!(html.contains("<strong>Bold</strong>"));
        assert!(html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(!html.contains("<script>"));
        assert!(html.contains("<table>"));
        assert!(html.contains("<td><p>A1</p></td>"));
        assert!(html.contains("<img src=\"data:image/png;base64,"));
        assert!(!html.contains("<w:"));
    }

    fn pptx_bytes() -> Vec<u8> {
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x02\x00\x00\x00\x03\x08\x06\x00\x00\x00";
        zip_bytes(&[
            (
                "ppt/slides/slide1.xml",
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
                  <p:cSld><p:spTree><p:sp><p:txBody>
                    <a:p><a:r><a:t>Hello slide</a:t></a:r></a:p>
                    <a:p><a:r><a:t>Second line</a:t></a:r></a:p>
                  </p:txBody></p:sp></p:spTree></p:cSld>
                </p:sld>"#,
            ),
            (
                "ppt/slides/_rels/slide1.xml.rels",
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
                  <Relationship Id="rIdImg" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/image" Target="../media/image1.png"/>
                </Relationships>"#,
            ),
            ("ppt/media/image1.png", png),
            (
                "ppt/slides/slide2.xml",
                br#"<?xml version="1.0" encoding="UTF-8"?>
                <p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
                  <p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Only text</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld>
                </p:sld>"#,
            ),
        ])
    }

    #[test]
    fn pptx_returns_slide_lines_and_embedded_images() {
        let value = preview_pptx(&pptx_bytes()).unwrap();
        assert_eq!(value["truncated"], false);
        let slides = value["slides"].as_array().unwrap();
        assert_eq!(slides.len(), 2);
        assert_eq!(slides[0]["index"], 1);
        assert_eq!(slides[0]["lines"][0], "Hello slide");
        assert_eq!(slides[0]["lines"][1], "Second line");
        let images = slides[0]["images"].as_array().unwrap();
        assert_eq!(images.len(), 1);
        assert!(images[0]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert_eq!(slides[1]["index"], 2);
        assert_eq!(slides[1]["lines"][0], "Only text");
        assert!(slides[1]["images"].as_array().unwrap().is_empty());
    }

    #[test]
    fn part_targets_resolve_without_escaping_package_root() {
        assert_eq!(
            resolve_part_target("ppt/slides/slide1.xml", "../media/image1.png").as_deref(),
            Some("ppt/media/image1.png")
        );
        assert_eq!(
            resolve_part_target("word/document.xml", "media/image1.png").as_deref(),
            Some("word/media/image1.png")
        );
        assert_eq!(
            resolve_part_target("word/document.xml", "/word/media/image1.png").as_deref(),
            Some("word/media/image1.png")
        );
        assert_eq!(
            resolve_part_target("word/document.xml", "../../evil.png"),
            None
        );
    }
}
