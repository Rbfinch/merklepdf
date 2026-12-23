//! Findings: what they hold, how they are shown and the JSON report.

use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value, json};

/// How to fix each kind of finding, for those that bring no advice of their
/// own. These are all the check ids there are, except `config` and `gate`,
/// which only this program reports.
#[rustfmt::skip]
pub const HINTS: &[(&str, &str)] = &[
    ("signature", "an author must look at this: restore the author list, or remove the signature's file and sign again"),
    ("unsigned", "only an author can sign, with mpdf sign; an agent must not"),
    ("sign-state", "use the manuscript/mpdf.typ of this version of mpdf, with #show: paper.with(...)"),
    ("compile", "fix the error at key (file:line:col) in the manuscript; detail holds Typst's full message"),
    ("figure-marker", "place every image with #verified-fig(key, caption, alt: \"...\")"),
    ("allow-datasets", "list only dataset keys registered in mpdf.toml, or remove #allow-datasets"),
    ("artifact", "cite only keys in build/provenance.json; run mpdf build to make them"),
    ("execution", "fix the step that failed (see message) and run mpdf build"),
    ("stale", "run mpdf build so the manifest and the citations agree"),
    ("integrity", "a stored object was altered: remove .cas and provenance.db, then run mpdf build"),
    ("dataset-root", "cite values derived from one dataset, or declare the datasets with #allow-datasets(...)"),
    ("claim", "the data contradict this sentence: rewrite it and its test, or fix the analysis"),
    ("lint-number", "cite it with #metric(), back it with #claim(), or mark a deliberate constant with #literal[]"),
    ("lint-number-word", "write it with #metric(key, words: true), or mark deliberate text with #literal[]"),
    ("lint-comparison", "put the sentence in #claim(\"test\")[...] so the data backs it, or mark deliberate text with #literal[]"),
    ("lint-path", "name it with #source(\"path\") or #computed-by(key, \"path\"), or mark deliberate text with #literal[]"),
    ("lint-inactive", "use the paper template (#show: paper.with(...)) or #show: lint-numbers"),
    ("literal-reason", "say why nothing computes it: #literal(reason: \"...\")[...]; if a step can compute it, cite it with #metric() instead"),
    ("coverage", "back it with #metric(), a phrase such as #direction(), #claim(\"test\")[...], a reference to a verified figure, #computed-by(), #source() or @reference; if nothing can, mark the whole sentence with #statement[] (a definition, a method or another plain fact) or #interpretation[] (a judgement) for the author to approve, or remove it"),
    ("strict-section", "use the words of a heading in paper(strict: ...), or remove the name"),
    ("method", "name a file the step really used (actual lists them), or correct the key"),
    ("method-stale", "run mpdf build so the step runs again with the current file"),
    ("metric-limit", "fix the query that computes the metric, or correct its declared limits"),
    ("estimate", "fix the step that computes the value and its interval, or the unit of one of them"),
    ("estimate-alone", "write it once as #estimate(key), which shows the interval, or cite both ends with #metric()"),
    ("typst-warning", "fix the cause at key; warnings are errors in a verified paper"),
    ("figure-unreferenced", "label the figure or table and refer to it with @label in the text"),
    ("figure-alt", "pass alt: \"...\" to #verified-fig, describing what the figure shows"),
    ("font-embedding", "use fonts from the pinned font path (bin/toolchain check)"),
    ("bibliography", "place the bibliography with #verified-bibliography()"),
    ("reference-unverified", "add the work by DOI to manuscript/references.tsv and run mpdf references"),
    ("reference-retracted", "remove the citation or replace the work; MPDF_RETRACTED=warn if the paper discusses the retraction"),
    ("reference-concern", "read the expression of concern (actual) before relying on the work"),
    ("reference-updated", "read the notice (actual) and check it does not change what you cite the work for"),
    ("reference-unused", "cite the reference with @key, or remove it from manuscript/references.tsv"),
    ("metric-description", "add a description column to the metrics table that computes the key"),
    ("kat", "fix the analysis step, or the hand-worked answer if it is wrong; then run mpdf kat"),
    ("kat-report", "run mpdf kat"),
    ("kat-coverage", "add a hand-worked answer to kat/<name>/metrics.tsv or a formula to kat/oracle.awk"),
    ("relaxed", "copy manuscript/mpdf.typ and style.css from a folder made by mpdf init, or use the paper template"),
    ("lock", "if the change is intended run mpdf accept; otherwise find what changed the result"),
    ("data-contract", "fix the dataset at the CSV line in key, or change its .schema deliberately"),
    ("reference-list", "fix the line of manuscript/references.tsv named in key (expected vs actual)"),
    ("step", "fix the step named in key; detail holds the end of its error output"),
    ("manifest", "fix the metrics table or published output named in the message, then run mpdf build"),
    ("build", "fix the build error; detail holds the end of the build's output"),
    ("setup", "run mpdf build first"),
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Severity {
    Error,
    Warning,
    Note,
}

/// One thing to look at.
#[derive(Debug, Default, Clone)]
pub struct Finding {
    pub check: String,
    pub key: String,
    pub page: String,
    pub message: String,
    pub expected: String,
    pub actual: String,
    pub detail: String,
    pub hint: String,
}

impl Finding {
    pub fn new(check: &str, key: &str, message: impl Into<String>) -> Self {
        Self {
            check: check.into(),
            key: key.into(),
            message: message.into(),
            ..Self::default()
        }
    }

    pub fn page(mut self, page: &str) -> Self {
        self.page = page.into();
        self
    }

    pub fn values(mut self, expected: &str, actual: &str) -> Self {
        self.expected = expected.into();
        self.actual = actual.into();
        self
    }

    pub fn detail(mut self, detail: &str) -> Self {
        self.detail = detail.into();
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
}

/// The gate gave up: what it could not go on without has been reported.
#[derive(Debug)]
pub struct Stop;

/// Everything found so far.
pub struct Report<'a> {
    out: &'a mut dyn Write,
    findings: Vec<(Severity, Finding)>,
    pub fails: usize,
    pub summary: Value,
}

impl<'a> Report<'a> {
    pub fn new(out: &'a mut dyn Write) -> Self {
        Self {
            out,
            findings: Vec::new(),
            fails: 0,
            summary: json!({}),
        }
    }

    /// Show a line that is not a finding.
    pub fn say(&mut self, line: &str) {
        let _ = writeln!(self.out, "{line}");
    }

    pub fn add(&mut self, severity: Severity, finding: Finding) {
        let word = match severity {
            Severity::Error => "FAIL",
            Severity::Warning => "WARN",
            Severity::Note => "note",
        };
        self.say(&format!("verify: {word}: {}", finding.message));
        self.record(severity, finding);
    }

    pub fn error(&mut self, finding: Finding) {
        self.add(Severity::Error, finding);
    }

    /// Add a finding without showing it.
    pub fn record(&mut self, severity: Severity, finding: Finding) {
        self.fails += usize::from(severity == Severity::Error);
        self.findings.push((severity, finding));
    }

    /// Report a problem that ends the run.
    pub fn stop<T>(&mut self, check: &str, message: impl Into<String>) -> Result<T, Stop> {
        self.error(Finding::new(check, "", message));
        Err(Stop)
    }

    /// Whether nothing is wrong but results that the author has not accepted.
    pub fn only_unaccepted(&self) -> bool {
        let mut errors = self.findings.iter().filter(|(s, _)| *s == Severity::Error);
        errors.all(|(_, finding)| finding.check == "lock")
    }

    /// The report for `--json`.
    pub fn json(&self, document: &str) -> Value {
        let findings: Vec<Value> = self.findings.iter().map(|(s, f)| fields(*s, f)).collect();
        json!({
            "schema": "merklepdf/verify-v1", "document": document, "ok": self.fails == 0,
            "summary": self.summary, "findings": findings,
        })
    }
}

/// A finding as it appears in the JSON report.
pub fn fields(severity: Severity, finding: &Finding) -> Value {
    let advice = HINTS
        .iter()
        .find(|(check, _)| *check == finding.check)
        .map(|(_, hint)| *hint);
    let hint = if finding.hint.is_empty() {
        advice.unwrap_or("")
    } else {
        &finding.hint
    };
    let severity = match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Note => "note",
    };
    let texts = [
        ("severity", severity),
        ("check", &finding.check),
        ("key", &finding.key),
        ("message", &finding.message),
        ("expected", &finding.expected),
        ("actual", &finding.actual),
        ("detail", &finding.detail),
        ("hint", hint),
    ];
    let mut fields = Map::new();
    for (name, text) in texts {
        let text = text.replace('\t', " ");
        let text = text.trim_end_matches('\n');
        if !text.is_empty() {
            fields.insert(name.into(), text.into());
        }
    }
    if let Ok(page) = finding.page.parse::<u64>() {
        fields.insert("page".into(), page.into());
    }
    fields.into()
}

/// The findings that the build left in a directory, one TSV file per program.
pub fn left_by_build(dir: &Path) -> Vec<(Severity, Finding)> {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let hidden = path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with('.'));
            !hidden && path.extension().is_some_and(|e| e == "tsv") && path.is_file()
        })
        .collect();
    files.sort();
    // First what went wrong in a step, then what may only follow from it.
    let order = ["put", "check-data", "config", "manifest"];
    files.sort_by_key(|file| {
        let name = file.file_stem().and_then(|name| name.to_str());
        order
            .iter()
            .position(|first| name == Some(first))
            .unwrap_or(order.len())
    });
    let text: Vec<String> = files
        .iter()
        .filter_map(|file| std::fs::read(file).ok())
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .collect();
    let lines = text
        .iter()
        .flat_map(|text| text.split('\n'))
        .filter(|line| !line.is_empty());
    lines
        .map(|line| {
            let mut columns = line.split('\t').map(|text| text.replace('\u{1e}', "\n"));
            let mut next = || columns.next().unwrap_or_default();
            let severity = match next().as_str() {
                "error" => Severity::Error,
                "warning" => Severity::Warning,
                _ => Severity::Note,
            };
            let finding = Finding {
                check: next(),
                key: next(),
                page: next(),
                message: next(),
                expected: next(),
                actual: next(),
                detail: next(),
                hint: next(),
            };
            (severity, finding)
        })
        .collect()
}
