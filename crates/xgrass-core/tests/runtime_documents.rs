//! End-to-end document extraction through the app-managed runtime.
//!
//! Heavy and network-dependent, so it is ignored by default. Run it after the
//! first-run runtime exists (or let this test install it):
//!
//! ```text
//! cargo test -p xgrass-core --test runtime_documents -- --ignored --nocapture
//! ```

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use serde_json::json;
use xgrass_core::runtime::{ensure_runtime, RuntimeLayout};
use xgrass_harness::host::{RuntimePaths, StdHostFs, StdHostShell};
use xgrass_harness::tool::{Tool, ToolContext};
use xgrass_harness::tools::fs::ReadTool;

fn test_dir(name: &str) -> PathBuf {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/runtime-tests")
        .join(name);
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    base
}

fn generate_fixtures(python: &Path, dir: &Path) {
    let script = r#"
import sys
from pathlib import Path
from pypdf import PdfWriter
from docx import Document
from openpyxl import Workbook
from pptx import Presentation

out = Path(sys.argv[1])
writer = PdfWriter()
writer.add_blank_page(width=200, height=200)
# A blank page has no text, so the assertion only checks that PDF extraction
# runs without error; the other formats carry the searchable text.
with open(out / "blank.pdf", "wb") as handle:
    writer.write(handle)

document = Document()
document.add_paragraph("Hello DOCX")
document.save(out / "sample.docx")

workbook = Workbook()
workbook.active["A1"] = "Hello XLSX"
workbook.save(out / "sample.xlsx")

presentation = Presentation()
slide = presentation.slides.add_slide(presentation.slide_layouts[1])
slide.shapes.title.text = "Hello PPTX"
presentation.save(out / "sample.pptx")
"#;
    let output = Command::new(python)
        .arg("-c")
        .arg(script)
        .arg(dir)
        .output()
        .expect("run fixture generator");
    assert!(
        output.status.success(),
        "fixture generation failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn context(dir: &Path, runtime: RuntimePaths) -> ToolContext {
    ToolContext {
        call_id: "c1".into(),
        cwd: dir.to_path_buf(),
        host: Arc::new(StdHostFs::new(dir).with_runtime(Arc::new(runtime))),
        shell: Arc::new(StdHostShell::default()),
        cancel: None,
        plan_mode: false,
    }
}

#[tokio::test]
#[ignore = "installs the runtime and needs network access"]
async fn read_extracts_pdf_docx_xlsx_and_pptx() {
    let data_dir = test_dir("data");
    let runtime_dir = data_dir.clone();
    let layout = tokio::task::spawn_blocking(move || {
        let layout = RuntimeLayout::for_data_dir(&runtime_dir);
        ensure_runtime(&layout).expect("install runtime");
        layout
    })
    .await
    .expect("runtime install task");
    let python = layout.python();
    assert!(
        python.is_file(),
        "venv python missing at {}",
        python.display()
    );

    let docs = test_dir("docs");
    generate_fixtures(&python, &docs);
    let ctx = context(&docs, layout.paths());

    let pdf = ReadTool
        .execute(&ctx, json!({ "file_path": "blank.pdf" }))
        .await;
    assert!(pdf.error.is_none(), "pdf: {:?}", pdf.error);

    for (file, expected) in [
        ("sample.docx", "Hello DOCX"),
        ("sample.xlsx", "Hello XLSX"),
        ("sample.pptx", "Hello PPTX"),
    ] {
        let outcome = ReadTool.execute(&ctx, json!({ "file_path": file })).await;
        assert!(outcome.error.is_none(), "{file}: {:?}", outcome.error);
        let text = outcome.content[0].as_text().unwrap_or_default();
        assert!(
            text.contains(expected),
            "{file} output did not contain {expected:?}: {text}"
        );
    }

    let _ = std::fs::remove_dir_all(&data_dir);
    let _ = std::fs::remove_dir_all(&docs);
}
