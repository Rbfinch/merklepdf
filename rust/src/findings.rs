//! Findings of build-time checks, for `verify-manuscript`'s JSON report.
//!
//! Build steps run before the gate, so they leave their findings in the
//! directory `PROV_FINDINGS` names. Nothing is written when it is unset.

use std::io::Write;

/// One row: check, key, message, expected, actual and detail.
#[derive(Default)]
pub struct Finding<'a> {
    pub check: &'a str,
    pub key: &'a str,
    pub message: &'a str,
    pub expected: &'a str,
    pub actual: &'a str,
    pub detail: &'a str,
}

/// Tabs become spaces, and newlines the control character the gate restores.
fn flat(text: &str) -> String {
    text.replace('\t', " ").replace('\n', "\u{1e}")
}

/// Append an error to the findings of `cas-put`. Failing to write it is not
/// an error itself: the message was already shown.
pub fn report(finding: &Finding) {
    let Some(dir) = std::env::var_os("PROV_FINDINGS").filter(|d| !d.is_empty()) else {
        return;
    };
    let Finding {
        check,
        key,
        message,
        expected,
        actual,
        detail,
    } = finding;
    // Columns: severity, check, key, page, message, expected, actual, detail, hint.
    let row = [
        "error", check, key, "", message, expected, actual, detail, "",
    ]
    .map(flat);
    let _ = std::fs::create_dir_all(&dir);
    let file = std::path::Path::new(&dir).join("cas-put.tsv");
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(file)
    {
        let _ = file.write_all((row.join("\t") + "\n").as_bytes());
    }
}
