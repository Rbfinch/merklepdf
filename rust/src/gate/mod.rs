//! The gate: decides whether a paper is verified.
//!
//! The checks work on plain data (the document's facts, the manifest and the
//! store), so they need no Typst library. A paper is verified when:
//!
//! 1. every cited hash is a known artifact in the store;
//! 2. every cited artifact that is not a dataset was made by a step that
//!    succeeded, and no step upstream of it failed;
//! 3. every citation is the current one for its key, and the dataset root it
//!    claims is the recorded one;
//! 4. every cited object still has the hash it is named after;
//! 5. all citations come from one dataset, or from those the paper names with
//!    `#allow-datasets`. The same bytes can come from several datasets, so a
//!    citation may have several roots;
//! 6. every image figure is a cited artifact;
//! 7. every `#claim()` is true;
//! 8. no number, number word, comparison or file path in the text goes around
//!    the helpers (`MPDF_LINT`);
//! 9. the bibliography is the generated one, no cited work is retracted
//!    (`MPDF_RETRACTED`), and works without a DOI are counted
//!    (`MPDF_UNVERIFIED_REFS`). `MPDF_REFS_SNAP` names the snapshot;
//! 10. the known-answer tests passed and cover every cited metric (`MPDF_KAT`;
//!     `KAT_REPORT` names their report);
//! 11. what the paper shows is what its results lock says (`MPDF_LOCK`;
//!     `MPDF_LOCK_FILE` names the lock). `require` also fails without a lock,
//!     and `update` writes it when every other check passes;
//! 12. the scripts named in the Methods text are the ones that ran, and have not
//!     changed since;
//! 13. every metric is within its declared limits;
//! 14. Typst gave no warnings, images have alt text, figures and tables are
//!     referred to, and the PDF (`MPDF_PDF`) has its fonts embedded
//!     (`MPDF_HYGIENE`);
//! 15. every sentence of a strict section has an anchor, or a mark that the author
//!     vouches for it (`MPDF_COVERAGE`);
//! 16. a value with an interval lies in it;
//! 17. the signatures of a paper with an author list are right, and the paper
//!     shows whether it is signed.
//!
//! A setting is `error`, `warn` or `off`. Findings of the steps that ran before
//! the gate (`--findings`, `--build-log`) join the report. When the build
//! failed they are all it holds, since the paper cannot be checked then.

pub mod evaluation;
pub mod report;

mod citations;
mod document;
mod estimates;
mod prose;
mod references;
mod results;
pub mod review;
mod signatures;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use rusqlite::types::ValueRef;
use serde_json::{Value, json};

use crate::config::{Config, Paper};
use crate::json;
use crate::project;
use crate::put::place;
use crate::signatures::Signatures;
use crate::store::Store;
use evaluation::Evaluation;
use report::{Finding, Report, Severity, Stop};
pub(crate) use results::sha256;
use review::Review;

/// What to check, and how strictly.
#[derive(Debug, Clone)]
pub struct Settings {
    pub document: String,
    pub db: PathBuf,
    pub cas: PathBuf,
    pub manifest: PathBuf,
    /// Typst's root folder.
    pub root: String,
    /// The folder with the figures' font, and whether claims get a tick: as for
    /// the paper itself.
    pub font_dir: Option<PathBuf>,
    pub claim_marks: bool,
    /// The paper is verified as a project, so it needs a results lock.
    pub project: bool,
    /// Steps that do not run in a folder of their own.
    pub not_isolated: Vec<String>,
    /// Also list what only a person can judge.
    pub review: bool,
    /// The paper's signatures, if it has an author list. An error says why they
    /// cannot be checked.
    pub signatures: Result<Option<Signatures>, String>,
    /// Fail unless every listed author has signed the paper as it is.
    pub signed: bool,
    pub pdf: PathBuf,
    pub lock_file: PathBuf,
    pub snapshot: PathBuf,
    pub kat_report: PathBuf,
    pub lint: String,
    pub kat: String,
    pub lock: String,
    pub retracted: String,
    pub hygiene: String,
    pub coverage: String,
    pub unverified: String,
    /// Findings that the build left.
    pub findings: Option<PathBuf>,
    /// The log of a build that failed.
    pub build_log: Option<PathBuf>,
    /// Variables for the programs the gate runs.
    pub environment: Vec<(&'static str, PathBuf)>,
}

impl Settings {
    /// The settings in the environment.
    pub fn from_environment(document: &str) -> Result<Self, String> {
        let policy = |name: &str, default: &str, allowed: &[&str], listed: &str| {
            let value = place(name, default).to_string_lossy().into_owned();
            if allowed.contains(&value.as_str()) {
                Ok(value)
            } else {
                Err(format!("{name} must be {listed} (got '{value}')"))
            }
        };
        const THREE: (&[&str], &str) = (&["error", "warn", "off"], "error, warn or off");
        let stem = Path::new(document)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let stem = stem.strip_suffix(".typ").unwrap_or(&stem).to_string();
        let lock = document.strip_suffix(".typ").unwrap_or(document);
        Ok(Self {
            lint: policy("MPDF_LINT", "error", THREE.0, THREE.1)?,
            kat: policy("MPDF_KAT", "warn", THREE.0, THREE.1)?,
            lock: policy(
                "MPDF_LOCK",
                "error",
                &["require", "error", "warn", "off", "update"],
                "require, error, warn, off or update",
            )?,
            retracted: policy(
                "MPDF_RETRACTED",
                "error",
                &["error", "warn"],
                "error or warn",
            )?,
            hygiene: policy("MPDF_HYGIENE", "error", THREE.0, THREE.1)?,
            coverage: policy("MPDF_COVERAGE", "error", THREE.0, THREE.1)?,
            unverified: policy(
                "MPDF_UNVERIFIED_REFS",
                "warn",
                &["error", "warn"],
                "warn or error",
            )?,
            db: place("MPDF_DB", "provenance.db"),
            cas: place("MPDF_CAS", ".cas"),
            manifest: place("MANIFEST", "build/provenance.json"),
            root: place("TYPST_ROOT", ".").to_string_lossy().into_owned(),
            font_dir: project::fonts(),
            claim_marks: false,
            project: false,
            not_isolated: Vec::new(),
            review: false,
            signatures: Ok(None),
            signed: false,
            pdf: place("MPDF_PDF", &format!("build/{stem}.pdf")),
            lock_file: place("MPDF_LOCK_FILE", &format!("{lock}.lock")),
            snapshot: place("MPDF_REFS_SNAP", "manuscript/references.json"),
            kat_report: place("KAT_REPORT", "build/kat.json"),
            document: document.into(),
            findings: None,
            build_log: None,
            environment: Vec::new(),
        })
    }

    /// The checks that are weaker than usual: setting, value, and what it is
    /// called in the paper.
    pub fn relaxed(&self) -> Vec<(&'static str, &str, &'static str)> {
        let all = [
            ("MPDF_LINT", &self.lint, "error", "prose lint"),
            ("MPDF_HYGIENE", &self.hygiene, "error", "output checks"),
            (
                "MPDF_COVERAGE",
                &self.coverage,
                "error",
                "sentence coverage",
            ),
            ("MPDF_KAT", &self.kat, "warn", "known-answer tests"),
            (
                "MPDF_RETRACTED",
                &self.retracted,
                "error",
                "retracted references",
            ),
            (
                "MPDF_LOCK",
                &self.lock,
                if self.project { "require" } else { "error" },
                "results lock",
            ),
        ];
        // From strict to loose. `update` is what `mpdf accept` does.
        let rank = |value: &str| match value {
            "update" | "require" => 0,
            "error" => 1,
            "warn" => 2,
            _ => 3,
        };
        all.into_iter()
            .filter(|(_, value, usual, _)| rank(value) > rank(usual))
            .map(|(setting, value, _, name)| (setting, value.as_str(), name))
            .collect()
    }

    /// The same as the paper shows it.
    pub fn relaxed_text(&self) -> String {
        let relaxed = self.relaxed().into_iter();
        let shown = relaxed.map(|(_, value, name)| format!("{name} ({value})"));
        shown.collect::<Vec<_>>().join(", ")
    }

    /// Look at the paper's signatures, with the results in the manifest.
    pub fn look_at_signatures(&mut self, paper: &Paper) {
        self.signatures = Signatures::look(paper, &self.lock_file, &dag_root(&self.manifest));
    }

    /// What the paper is told about its signatures. Empty without an author list.
    pub fn signed_input(&self) -> String {
        let found = self.signatures.as_ref().ok().and_then(Option::as_ref);
        found.map_or(String::new(), Signatures::input)
    }

    pub fn evaluate(&self) -> Evaluation {
        let environment: Vec<(&str, &Path)> = self
            .environment
            .iter()
            .map(|(k, v)| (*k, v.as_path()))
            .collect();
        let options = project::typst_options(
            self.font_dir.as_deref(),
            self.claim_marks,
            &self.relaxed_text(),
            &self.signed_input(),
        );
        Evaluation::run(&self.root, &self.document, &options, &environment)
    }
}

/// The root of the results in a manifest. Empty if there is none.
pub(crate) fn dag_root(manifest: &Path) -> String {
    let manifest = std::fs::read(manifest).unwrap_or_default();
    let manifest = serde_json::from_slice::<Value>(&manifest).unwrap_or_default();
    text(&manifest, "dag_root").into()
}

/// The decision.
pub struct Verdict {
    pub ok: bool,
    /// The JSON report.
    pub report: Value,
    /// One line that sums up a verified paper.
    pub summary: Option<String>,
    /// What only a person can judge in it. Also there while its results are not
    /// accepted, so that the author can read before accepting.
    pub review: Option<Review>,
}

/// Where the document's facts come from.
pub enum Facts {
    /// Evaluate the document now.
    Evaluate,
    /// Files that an earlier evaluation saved.
    Saved(PathBuf),
    Given(Evaluation),
}

/// Run from the command line. Returns the exit code.
pub fn main(args: &[String]) -> u8 {
    match command(args) {
        Ok(ok) => u8::from(!ok),
        Err(message) => {
            eprintln!("gate: error: {message}");
            1
        }
    }
}

fn command(args: &[String]) -> Result<bool, String> {
    let mut json: Option<String> = None;
    let (mut findings, mut build_log, mut facts) = (None, None, None);
    let mut evaluate_only = false;
    let mut rest = args.iter().map(String::as_str);
    let mut document = rest.next();
    while let Some(word) = document {
        let path = |text: &str| Some(PathBuf::from(text)).filter(|p| !p.as_os_str().is_empty());
        match word.split_once('=') {
            None if word == "--json" => json = Some("-".into()),
            None if word == "--eval-only" => evaluate_only = true,
            Some(("--json", "")) => return Err("--json=FILE needs a file name".into()),
            Some(("--json", file)) => json = Some(file.into()),
            Some(("--findings", dir)) => findings = path(dir),
            Some(("--build-log", file)) => build_log = path(file),
            Some(("--facts", file)) => facts = path(file),
            _ => break,
        }
        document = rest.next();
    }
    let document = document
        .filter(|d| !d.is_empty())
        .unwrap_or("manuscript/paper.typ");
    let mut settings = Settings::from_environment(document)?;
    (settings.findings, settings.build_log) = (findings, build_log);
    settings.environment = project::pinned_path()
        .map(|path| ("PATH", path))
        .into_iter()
        .collect();
    if let Ok(config) = Config::load()
        && config.paper.source == document
    {
        settings.look_at_signatures(&config.paper);
    }
    if evaluate_only {
        let file = facts.ok_or("--eval-only needs --facts=FILE")?;
        let saved = settings.evaluate().save(&file);
        return saved
            .map(|()| true)
            .map_err(|e| format!("could not write {}: {e}", file.display()));
    }
    let facts = facts.map_or(Facts::Evaluate, Facts::Saved);
    let verdict = run(&settings, facts, &mut std::io::stderr());
    if let Some(line) = &verdict.summary {
        if json.as_deref() == Some("-") {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
    }
    match json.as_deref() {
        None => {}
        Some("-") => print!("{}", json::pretty(&verdict.report)),
        Some(file) => crate::manifest::save(file.as_ref(), &json::pretty(&verdict.report))
            .map_err(|e| format!("could not write {file}: {e}"))?,
    }
    Ok(verdict.ok)
}

/// Check the paper. Messages go to `out`.
pub fn run(settings: &Settings, facts: Facts, out: &mut dyn Write) -> Verdict {
    let mut report = Report::new(out);
    let (summary, review) = check(settings, facts, &mut report).unwrap_or_default();
    if report.fails > 0 {
        let line = format!(
            "verify: {} problem(s) found in {}",
            report.fails, settings.document
        );
        report.say(&line);
    }
    let ok = report.fails == 0;
    let readable = report.only_unaccepted();
    let mut json = report.json(&settings.document);
    let relaxed = settings.relaxed();
    if !relaxed.is_empty() {
        let relaxed = relaxed.iter();
        json["relaxed"] = relaxed
            .map(|(setting, value, _)| json!({"setting": setting, "value": value}))
            .collect();
    }
    if !settings.not_isolated.is_empty() {
        json["not_isolated"] = settings.not_isolated.clone().into();
    }
    Verdict {
        ok,
        report: json,
        summary: summary.filter(|_| ok),
        review: review.filter(|_| readable),
    }
}

type Outcome = (Option<String>, Option<Review>);

fn check(settings: &Settings, facts: Facts, report: &mut Report) -> Result<Outcome, Stop> {
    // Findings of the build come first. When the paper's own compile step
    // failed, evaluating the document below gives a finding at the place of
    // the mistake, which is better than the step's raw error output.
    let mut paper_step = None;
    let mut count = 0;
    let left = settings
        .findings
        .as_deref()
        .map(report::left_by_build)
        .unwrap_or_default();
    for (severity, finding) in left {
        if finding.check == "step" && finding.key.starts_with("typst:") {
            paper_step = Some(finding);
        } else {
            count += 1;
            report.add(severity, finding);
        }
    }
    if let Some(log) = &settings.build_log
        && (paper_step.is_none() || report.fails > 0)
    {
        if let Some(finding) = paper_step {
            report.record(Severity::Error, finding);
        }
        if report.fails == 0 {
            let message = format!(
                "the build failed before {} could be checked (see detail)",
                settings.document
            );
            let log = std::fs::read(log).unwrap_or_default();
            let log = String::from_utf8_lossy(&log);
            let lines: Vec<&str> = log.lines().collect();
            let tail = lines[lines.len().saturating_sub(40)..].join("\n");
            report.error(Finding::new("build", "", message).detail(&tail));
        }
        report.summary = json!({"build": {"ok": false, "findings": count}});
        return Err(Stop);
    }

    for (path, what) in [
        (&settings.db, "provenance store"),
        (&settings.manifest, "manifest"),
    ] {
        if !path.is_file() {
            let path = path.display();
            return report.stop(
                "setup",
                format!("no {what} at {path}; run 'mpdf build' first"),
            );
        }
    }
    let store = match Store::open_at(&settings.db, &settings.cas) {
        Ok(store) => store,
        Err(message) => return report.stop("setup", message),
    };

    let (evaluation, name) = match facts {
        Facts::Given(evaluation) => (evaluation, "typst eval".into()),
        Facts::Evaluate => (settings.evaluate(), "typst eval".into()),
        Facts::Saved(file) => {
            let name = file.display().to_string();
            match Evaluation::load(&file) {
                Some(evaluation) => (evaluation, name),
                None => {
                    let message = format!(
                        "no document evaluation at {name} (make it with --eval-only --facts={name})"
                    );
                    return report.stop("setup", message);
                }
            }
        }
    };
    if evaluation.code != 0 {
        for line in evaluation.messages.lines() {
            report.say(&format!("  {line}"));
        }
        let finding = evaluation::compile_finding(
            &evaluation.messages,
            &settings.document,
            &settings.manifest,
        );
        report.error(finding);
        return Err(Stop);
    }
    if let Some(finding) = paper_step {
        // The document evaluates but its compile step failed, e.g. in export.
        report.error(finding);
    }
    let manifest = std::fs::read(&settings.manifest).ok();
    let manifest = manifest.and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    let facts = serde_json::from_slice::<Value>(&evaluation.facts).ok();
    let (Some(facts), Some(manifest)) = (facts, manifest) else {
        let message = format!(
            "could not read the document evaluation ({name}) or the manifest ({})",
            settings.manifest.display()
        );
        return report.stop("setup", message);
    };
    if list(&facts, "refs").is_empty() {
        let message = format!("no <prov-ref> markers found in {}", settings.document);
        return report.stop("setup", message);
    }
    let mut gate = Gate {
        settings,
        pages: first_pages(list(&facts, "refs")),
        citation_pages: first_pages(list(&facts, "citepages")),
        facts: &facts,
        manifest: &manifest,
        store,
        report,
    };
    let line = gate.checks(&evaluation)?;
    let review = settings
        .review
        .then(|| Review::read(&facts, prose::Coverage::read(&facts).as_ref()));
    Ok((Some(line), review))
}

/// Everything the checks share.
struct Gate<'a, 'out> {
    settings: &'a Settings,
    facts: &'a Value,
    manifest: &'a Value,
    store: Store,
    report: &'a mut Report<'out>,
    /// The first page that cites each metric or artifact, and each reference.
    pages: BTreeMap<String, u64>,
    citation_pages: BTreeMap<String, u64>,
}

impl Gate<'_, '_> {
    fn page(&self, key: &str) -> String {
        self.pages.get(key).map_or(String::new(), u64::to_string)
    }

    fn citation_page(&self, key: &str) -> String {
        self.citation_pages
            .get(key)
            .map_or(String::new(), u64::to_string)
    }

    /// Run every check, in the order they are reported. Returns
    /// the line for a verified paper.
    fn checks(&mut self, evaluation: &Evaluation) -> Result<String, Stop> {
        let facts = self.facts;
        let datasets = citations::check(self)?;
        document::claims(self);
        document::lint(self);
        let coverage = prose::Coverage::read(facts);
        if let Some(coverage) = &coverage {
            prose::check(self, coverage);
        }
        let files = document::methods(self)?;
        let references = references::check(self)?;
        let limits = document::metric_limits(self);
        let hygiene = document::hygiene(self, evaluation);

        let refs = list(facts, "refs");
        let mut metrics: Vec<&str> = refs
            .iter()
            .filter(|r| text(r, "kind") == "metric")
            .map(|r| text(r, "key"))
            .collect();
        metrics.sort();
        metrics.dedup();
        for key in &metrics {
            if text(&self.manifest["metrics"][*key], "description").is_empty() {
                let message = format!("cited metric without a description: {key}");
                let finding =
                    Finding::new("metric-description", key, message).page(&self.page(key));
                self.report.add(Severity::Note, finding);
            }
        }
        estimates::check(self, &metrics);
        self.shows_relaxed_checks();
        let signed = signatures::check(self)?;
        let uncovered = results::known_answers(self, &metrics)?;
        let lock = results::lock(self, &metrics, &references.lock, &files, coverage.as_ref());

        let settings = self.settings;
        let count = |field: &str| list(facts, field).len();
        let kinds = |kind: &str| {
            list(facts, "methods")
                .iter()
                .filter(|m| text(m, "kind") == kind)
                .count()
        };
        let (computed, sources) = (kinds("computed-by"), kinds("source"));
        let roots: Vec<&String> = if datasets.allowed.is_empty() {
            datasets.common.iter().collect()
        } else {
            datasets.roots.iter().collect()
        };
        let lint = (settings.lint != "off").then(|| {
            json!({
                "bare_numbers": count("bare"), "number_words": count("words"),
                "unbacked_comparisons": count("unbacked"), "file_paths": count("paths"),
                "literals": count("literals"),
            })
        });
        let covered = coverage.as_ref().filter(|_| settings.coverage != "off");
        let clean = (settings.hygiene != "off").then(|| {
            json!({
                "typst_warnings": hygiene.warnings, "figures": count("figs"),
                "unreferenced_figures": hygiene.unreferenced, "images": number(facts, "images"),
                "images_without_alt": hygiene.without_alt, "pdf_fonts": hygiene.fonts,
                "unembedded_fonts": hygiene.not_embedded,
            })
        });
        let answered = uncovered
            .map(|n| json!({"cited_metrics": metrics.len(), "covered": metrics.len() - n}));
        let quoted = estimates::passages(facts).len();
        let without_passage = references.cited - quoted.min(references.cited);
        self.report.summary = json!({
            "citations": datasets.citations, "figures": number(facts, "figures"),
            "claims": count("claims"),
            "references": {
                "cited": references.cited,
                "doi_verified": references.cited - references.unverified,
                "retracted": references.retracted, "notices": references.notices,
                "unused": references.unused, "without_passage": without_passage,
            },
            "lint": lint, "coverage": covered.map(prose::Coverage::json), "methods": {"computed_by": computed, "sources": sources},
            "metric_limits": limits, "hygiene": clean, "known_answer": answered,
            "dataset_roots": roots, "allowed_datasets": datasets.allowed,
            "hash_algo": self.store.algorithm,
            "lock": {"file": settings.lock_file.to_string_lossy(), "status": lock},
        });
        let sorted = self.store.all_sorted().unwrap_or_default();
        if !sorted.is_empty() {
            let sorted = sorted.into_iter();
            self.report.summary["sorted_datasets"] = sorted
                .map(|(key, from, to)| (key, json!({"original": from, "sorted": to})))
                .collect::<serde_json::Map<_, _>>()
                .into();
        }

        if let Some((signatures, _)) = &signed {
            self.report.summary["signatures"] = signatures.clone();
        }
        let passages = estimates::passage_list(facts);
        if !passages.is_empty() {
            self.report.summary["passages"] = passages.into();
        }

        let mut line = format!(
            "verify: OK: {} citation(s), {} figure(s), {} claim(s), {} Methods statement(s), \
             {limits} metric(s) within declared limits",
            datasets.citations,
            number(facts, "figures"),
            count("claims"),
            computed + sources
        );
        if references.cited > 0 {
            line += &format!(
                ", {} reference(s) ({} DOI-verified, {} retracted{})",
                references.cited,
                references.cited - references.unverified,
                references.retracted,
                match quoted {
                    0 => String::new(),
                    _ => format!(", {without_passage} without a passage"),
                }
            );
        }
        line += &match settings.lint.as_str() {
            "off" => ", lint off".to_string(),
            _ => format!(
                ", {} bare number(s), {} number word(s), {} unbacked comparison(s), {} unchecked path(s), {} literal(s)",
                count("bare"),
                count("words"),
                count("unbacked"),
                count("paths"),
                count("literals")
            ),
        };
        line += &match (&coverage, settings.coverage.as_str()) {
            (_, "off") => ", sentence coverage off".to_string(),
            (Some(coverage), _) => coverage.line(),
            (None, _) => ", sentences not classified (older mpdf.typ)".to_string(),
        };
        if settings.hygiene != "off" {
            let (figures, images) = (count("figs"), number(facts, "images"));
            line += &format!(
                ", 0 Typst warning(s), {figures}/{figures} figure(s) and table(s) referenced, {images}/{images} image(s) with alt text"
            );
            if let Some(fonts) = hygiene.fonts {
                line += &format!(", {fonts}/{fonts} PDF font(s) embedded");
            }
        }
        if let Some(uncovered) = uncovered {
            let all = metrics.len();
            line += &format!(
                ", {}/{all} cited metric(s) known-answer tested",
                all - uncovered
            );
        }
        line += &if datasets.allowed.is_empty() {
            let shorts: Vec<&str> = datasets.common.iter().map(|root| short(root)).collect();
            format!(", single dataset root {}", shorts.join(" "))
        } else {
            let (roots, allowed) = (datasets.roots.len(), datasets.allowed.join(" "));
            format!(", {roots} dataset root(s) within #allow-datasets({allowed})")
        };
        line += &format!(" ({})", self.store.algorithm);
        line += &match lock {
            "match" => format!(", results match {}", settings.lock_file.display()),
            "updated" => ", results lock updated".into(),
            _ => String::new(),
        };
        if let Some((_, signed)) = signed {
            line += &format!(", {signed}");
        }
        if !settings.relaxed().is_empty() {
            line += &format!(", RELAXED: {}", settings.relaxed_text());
        }
        Ok(line)
    }

    /// A paper made with relaxed checks says so, unless its helpers are older.
    fn shows_relaxed_checks(&mut self) {
        let relaxed = self.settings.relaxed_text();
        if !relaxed.is_empty() && number(self.facts, "relaxed") == 0 {
            let message = format!("the paper does not show that checks are relaxed: {relaxed}");
            self.report
                .add(Severity::Warning, Finding::new("relaxed", "", message));
        }
    }
}

fn first_pages(items: &[Value]) -> BTreeMap<String, u64> {
    let mut pages = BTreeMap::new();
    for item in items {
        let page = number(item, "page");
        let first = pages.entry(text(item, "key").to_string()).or_insert(page);
        *first = page.min(*first);
    }
    pages
}

/// A query's rows as text, with NULL as nothing.
fn rows(gate: &mut Gate, query: &str) -> Result<Vec<Vec<String>>, Stop> {
    let read = || -> rusqlite::Result<Vec<Vec<String>>> {
        let mut query = gate.store.connection().prepare(query)?;
        let columns = query.column_count();
        let rows = query.query_map([], |row| {
            let cell = |i| {
                Ok(match row.get_ref(i)? {
                    ValueRef::Null => String::new(),
                    ValueRef::Integer(n) => n.to_string(),
                    ValueRef::Real(n) => n.to_string(),
                    ValueRef::Text(t) | ValueRef::Blob(t) => String::from_utf8_lossy(t).into(),
                })
            };
            (0..columns).map(cell).collect()
        })?;
        rows.collect()
    };
    match read() {
        Ok(rows) => Ok(rows),
        Err(e) => gate
            .report
            .stop("setup", format!("could not read the store: {e}")),
    }
}

fn list<'v>(value: &'v Value, field: &str) -> &'v [Value] {
    value[field].as_array().map_or(&[], Vec::as_slice)
}

fn text<'v>(value: &'v Value, field: &str) -> &'v str {
    value[field].as_str().unwrap_or("")
}

fn number(value: &Value, field: &str) -> u64 {
    value[field].as_u64().unwrap_or(0)
}

/// An object's fields in sorted order, whatever order it keeps them in.
fn entries(value: &Value) -> Vec<(&String, &Value)> {
    let mut entries: Vec<_> = value.as_object().into_iter().flatten().collect();
    entries.sort_by_key(|(key, _)| *key);
    entries
}

fn is_hash(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn short(hash: &str) -> &str {
    hash.get(..12).unwrap_or(hash)
}

/// Text on one line: the lock file and the messages have one line per item.
fn tidy(text: &str) -> String {
    text.replace(['\t', '\n'], " ")
}
