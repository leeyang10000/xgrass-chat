//! Document text extraction for knowledge-base ingestion.

use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use xgrass_harness::host::RuntimePaths;

use super::KbError;

const EXTRACT_SCRIPT: &str = include_str!("kb_extract.py");
const EXTRACT_TIMEOUT: Duration = Duration::from_secs(120);

/// Supported source formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DocKind {
    Pdf,
    Docx,
    Pptx,
    Markdown,
    Text,
}

impl DocKind {
    /// Classify by extension; `None` means unsupported.
    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "pdf" => Some(Self::Pdf),
            "docx" => Some(Self::Docx),
            "pptx" => Some(Self::Pptx),
            "md" | "markdown" => Some(Self::Markdown),
            "txt" => Some(Self::Text),
            _ => None,
        }
    }

    /// Human label used in error messages.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
            Self::Docx => "DOCX",
            Self::Pptx => "PPTX",
            Self::Markdown => "Markdown",
            Self::Text => "text",
        }
    }
}

/// One outline entry read from PDF bookmarks.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct OutlineNode {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub page: Option<u32>,
    #[serde(default)]
    pub children: Vec<OutlineNode>,
}

/// Raw extraction result. Markdown/text sources carry `text`; paged sources
/// carry `pages` and may carry a PDF outline.
#[derive(Clone, Debug, Default)]
pub struct ExtractedDocument {
    pub pages: Vec<String>,
    pub outline: Vec<OutlineNode>,
    pub text: Option<String>,
}

/// Extractor seam so tests can index without Python.
#[async_trait]
pub trait KbExtractor: Send + Sync {
    /// Extract page text (and PDF bookmarks) from one file.
    async fn extract(
        &self,
        path: &Path,
        kind: DocKind,
        runtime: &RuntimePaths,
    ) -> Result<ExtractedDocument, KbError>;
}

/// Production extractor: UTF-8 for Markdown/text, bundled Python for
/// PDF/DOCX/PPTX.
#[derive(Default)]
pub struct PythonExtractor;

#[async_trait]
impl KbExtractor for PythonExtractor {
    async fn extract(
        &self,
        path: &Path,
        kind: DocKind,
        runtime: &RuntimePaths,
    ) -> Result<ExtractedDocument, KbError> {
        match kind {
            DocKind::Markdown | DocKind::Text => {
                let bytes = tokio::fs::read(path).await.map_err(|error| {
                    KbError::new(
                        "DOCUMENT_READ_FAILED",
                        format!("cannot read {}: {error}", path.display()),
                    )
                })?;
                let text = String::from_utf8_lossy(&bytes).into_owned();
                Ok(ExtractedDocument {
                    text: Some(text),
                    ..Default::default()
                })
            }
            _ => run_python(path, kind, runtime).await,
        }
    }
}

async fn run_python(
    path: &Path,
    kind: DocKind,
    runtime: &RuntimePaths,
) -> Result<ExtractedDocument, KbError> {
    let Some(python) = runtime.python.clone().filter(|python| python.is_file()) else {
        return Err(KbError::new(
            "RUNTIME_UNAVAILABLE",
            "the bundled Python runtime is not ready yet; finish the first-run runtime setup",
        ));
    };
    let mut command = tokio::process::Command::new(&python);
    command
        .arg("-c")
        .arg(EXTRACT_SCRIPT)
        .arg(path)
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

    let output = match tokio::time::timeout(EXTRACT_TIMEOUT, command.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) => {
            return Err(KbError::new(
                "DOCUMENT_EXTRACT_FAILED",
                format!("cannot run the bundled Python: {error}"),
            ))
        }
        Err(_) => {
            return Err(KbError::new(
                "DOCUMENT_EXTRACT_FAILED",
                format!(
                    "extracting the {} exceeded {} seconds",
                    kind.label(),
                    EXTRACT_TIMEOUT.as_secs()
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
        return Err(KbError::new(
            "DOCUMENT_EXTRACT_FAILED",
            format!("could not extract text from {}: {detail}", path.display()),
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).map_err(|error| {
        KbError::new(
            "DOCUMENT_EXTRACT_FAILED",
            format!("the extractor returned invalid JSON: {error}"),
        )
    })?;
    let pages = value
        .get("pages")
        .and_then(serde_json::Value::as_array)
        .map(|pages| {
            pages
                .iter()
                .map(|page| page.as_str().unwrap_or_default().to_owned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let outline = value
        .get("outline")
        .cloned()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default();
    Ok(ExtractedDocument {
        pages,
        outline,
        text: None,
    })
}
