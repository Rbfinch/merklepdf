//! Findings of build-time checks, for `verify-manuscript`'s JSON report.
//!
//! Build steps run before the gate, so they leave their findings in the
//! directory `PROV_FINDINGS` names. Nothing is written when there is none.

use std::io::Write;
use std::path::{Path, PathBuf};

/// One row of the report.
#[derive(Default)]
pub struct Finding<'a> {
    pub check: &'a str,
    pub key: &'a str,
    pub message: &'a str,
    pub expected: &'a str,
    pub actual: &'a str,
    pub detail: &'a str,
    /// How to fix it. When empty, the report uses its advice for the check.
    pub hint: &'a str,
}

/// Tabs become spaces, and newlines the control character the gate restores.
fn flat(text: &str) -> String {
    text.replace('\t', " ").replace('\n', "\u{1e}")
}

/// The directory `PROV_FINDINGS` names, if any.
pub fn directory() -> Option<PathBuf> {
    std::env::var_os("PROV_FINDINGS")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

/// Append an error to `FILE.tsv` in the findings directory. Failing to write
/// it is not an error itself: the message was already shown.
pub fn report(dir: Option<&Path>, file: &str, finding: &Finding) {
    let Some(dir) = dir else { return };
    let Finding {
        check,
        key,
        message,
        expected,
        actual,
        detail,
        hint,
    } = finding;
    // Columns: severity, check, key, page, message, expected, actual, detail, hint.
    let row = [
        "error", check, key, "", message, expected, actual, detail, hint,
    ]
    .map(flat);
    let _ = std::fs::create_dir_all(dir);
    let file = dir.join(format!("{file}.tsv"));
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(file)
    {
        let _ = file.write_all((row.join("\t") + "\n").as_bytes());
    }
}

/// Show why a script's work stopped, as its shell version does, and leave a
/// finding of `check`.
pub fn fail(script: &str, check: &str, message: &str, dir: Option<&Path>, out: &mut dyn Write) {
    let _ = writeln!(out, "{script}: error: {message}");
    let message = format!("{script}: {message}");
    let finding = Finding {
        check,
        message: &message,
        ..Default::default()
    };
    report(dir, script, &finding);
}

/// Split a line as the shell's `read` does with a tab in `IFS`: several tabs
/// count as one, and the last field takes the rest of the line.
pub(crate) fn read_fields<const N: usize>(line: &str) -> [&str; N] {
    let mut rest = line.trim_matches('\t');
    std::array::from_fn(|i| {
        let (field, after) = match rest.split_once('\t') {
            Some((field, after)) if i + 1 < N => (field, after.trim_start_matches('\t')),
            _ => (rest, ""),
        };
        rest = after;
        field
    })
}
