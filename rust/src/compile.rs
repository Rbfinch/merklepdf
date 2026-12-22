//! Compile the paper once, then export it.

use typst::diag::{SourceDiagnostic, SourceResult, Warned};
use typst::foundations::Datetime;
use typst_html::{HtmlDocument, HtmlOptions};
use typst_kit::diagnostics::{DiagnosticFormat, emit, termcolor::NoColor};
use typst_layout::PagedDocument;
use typst_pdf::{PdfOptions, Timestamp};

use crate::world::ProjectWorld;

/// Typst's messages, formatted as its command-line tool prints them.
#[derive(Debug, Clone)]
pub struct CompileError(pub String);

/// The laid-out paper and any warnings.
pub struct Paper {
    pub document: PagedDocument,
    pub warnings: Vec<SourceDiagnostic>,
}

/// Lay out the paper. The result serves the PDF and the checks alike.
pub fn compile(world: &ProjectWorld) -> Result<Paper, CompileError> {
    let Warned { output, warnings } = typst::compile::<PagedDocument>(world);
    let document = output
        .map_err(|errors| CompileError(render(world, warnings.iter().chain(errors.iter()))))?;
    Ok(Paper {
        document,
        warnings: warnings.into_iter().collect(),
    })
}

/// The PDF, with its creation time fixed at the epoch.
pub fn pdf(world: &ProjectWorld, paper: &Paper) -> Result<Vec<u8>, CompileError> {
    let epoch = Datetime::from_ymd_hms(1970, 1, 1, 0, 0, 0).expect("a valid date");
    let options = PdfOptions {
        timestamp: Some(Timestamp::new_utc(epoch)),
        ..Default::default()
    };
    checked(world, typst_pdf::pdf(&paper.document, &options))
}

/// The HTML version. Typst lays it out separately, for its own target.
pub fn html(world: &ProjectWorld) -> Result<String, CompileError> {
    let document = checked(world, typst::compile::<HtmlDocument>(world).output)?;
    checked(world, typst_html::html(&document, &HtmlOptions::default()))
}

/// Drop cached results that the last ten compiles did not use, so a process
/// that stays open does not grow.
pub fn forget_unused() {
    typst::comemo::evict(10);
}

pub(crate) fn checked<T>(world: &ProjectWorld, result: SourceResult<T>) -> Result<T, CompileError> {
    result.map_err(|errors| CompileError(render(world, &errors)))
}

/// Diagnostics as text, without colour.
pub fn render<'a>(
    world: &ProjectWorld,
    diagnostics: impl IntoIterator<Item = &'a SourceDiagnostic>,
) -> String {
    let mut out = NoColor::new(Vec::new());
    if let Err(error) = emit(&mut out, world, diagnostics, DiagnosticFormat::Human) {
        return format!("could not format Typst's messages: {error}");
    }
    String::from_utf8_lossy(&out.into_inner()).into_owned()
}
