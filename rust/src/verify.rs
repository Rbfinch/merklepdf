//! A subset of the checks in `bin/verify-manuscript`: citations (checks 1 to
//! 5), figure markers (6), claims (7) and Typst warnings (part of 14).
//!
//! Findings use the shell version's check ids, fields and wording, so the two
//! can be compared directly.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::Serialize;
use serde_json::{Value, json};

use crate::compile::{self, CompileError, Paper};
use crate::facts;
use crate::sentences;
use crate::store::Store;
use crate::world::ProjectWorld;

/// The check ids this trial can report.
pub const CHECKS: &[&str] = &[
    "allow-datasets",
    "artifact",
    "claim",
    "compile",
    "dataset-root",
    "execution",
    "figure-marker",
    "integrity",
    "setup",
    "stale",
    "typst-warning",
];

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Finding {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub actual: String,
    pub check: &'static str,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub detail: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub expected: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub hint: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<u64>,
    pub severity: &'static str,
}

impl Finding {
    fn error(check: &'static str, key: &str, page: Option<u64>, message: String) -> Self {
        Self {
            check,
            key: key.into(),
            page,
            message,
            severity: "error",
            hint: hint(check).into(),
            ..Default::default()
        }
    }

    fn values(mut self, expected: &str, actual: &str) -> Self {
        self.expected = expected.into();
        self.actual = actual.into();
        self
    }
}

fn hint(check: &str) -> &'static str {
    match check {
        "figure-marker" => "place every image with #verified-fig(key, caption, alt: \"...\")",
        "artifact" => "cite only keys in build/provenance.json; run make to build them",
        "execution" => "fix the step that failed (see message) and run make",
        "stale" => "run make so the manifest and the citations agree",
        "integrity" => "a stored object was altered: run make distclean all to rebuild the store",
        "dataset-root" => {
            "cite values derived from one dataset, or declare the datasets with \
             #allow-datasets(...)"
        }
        "allow-datasets" => {
            "list only dataset keys registered with cas-put -r -k, or remove #allow-datasets"
        }
        "claim" => {
            "the data contradict this sentence: rewrite it and its test, or fix the analysis"
        }
        "typst-warning" => "fix the cause at key; warnings are errors in a verified paper",
        "compile" => {
            "fix the error at key (file:line:col) in the manuscript; detail holds \
             Typst's full message"
        }
        "setup" => "run make first",
        _ => "",
    }
}

/// The result of one run.
#[derive(Debug, Serialize)]
pub struct Report {
    pub schema: &'static str,
    pub document: String,
    /// No errors among `checks`. This is not the full gate.
    pub ok: bool,
    pub checks: &'static [&'static str],
    pub findings: Vec<Finding>,
}

/// Compile the document and check it. The laid-out paper is returned too, so
/// that a caller can export the PDF without compiling again.
pub fn run(world: &ProjectWorld, root: &Path, document: &str) -> (Report, Option<Paper>) {
    let result = compile::compile(world);
    let (findings, paper) = match result {
        Err(error) => (vec![compile_finding(&error, root, document)], None),
        Ok(paper) => {
            let findings = match facts::collect(world, &paper) {
                Err(error) => vec![compile_finding(&error, root, document)],
                Ok(facts) => check(world, &paper, &facts, root)
                    .unwrap_or_else(|e| vec![Finding::error("setup", "", None, e)]),
            };
            (findings, Some(paper))
        }
    };
    let ok = findings.iter().all(|f| f.severity != "error");
    let report = Report {
        schema: "prov-pdf/verify-trial-v0",
        document: document.into(),
        ok,
        checks: CHECKS,
        findings,
    };
    (report, paper)
}

fn check(
    world: &ProjectWorld,
    paper: &Paper,
    facts: &Value,
    root: &Path,
) -> Result<Vec<Finding>, String> {
    let store = Store::open(root)?;
    let mut found = check_facts(facts, &manifest(root)?, &store)?;
    found.extend(
        facts::warnings(world, paper)
            .into_iter()
            .map(|(at, message)| {
                let text = format!(
                    "Typst warning at {at}: {message} (fix it; warnings are errors in a \
             verified paper)"
                );
                Finding::error("typst-warning", &at, None, text)
            }),
    );
    Ok(found)
}

fn manifest(root: &Path) -> Result<Value, String> {
    let path = root.join("build/provenance.json");
    let text = std::fs::read_to_string(&path)
        .map_err(|_| format!("no manifest at {}; run 'make' first", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("could not read the manifest: {e}"))
}

fn list<'a>(facts: &'a Value, key: &str) -> &'a [Value] {
    facts[key].as_array().map_or(&[], Vec::as_slice)
}

fn string<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("")
}

fn short(hash: &str) -> &str {
    hash.get(..12).unwrap_or(hash)
}

/// The checks that need only the facts, the manifest and the store.
pub fn check_facts(facts: &Value, manifest: &Value, store: &Store) -> Result<Vec<Finding>, String> {
    let mut out = Vec::new();
    let refs = list(facts, "refs");
    if refs.is_empty() {
        return Err("no <prov-ref> markers found in the document".into());
    }

    // 6. Every image figure must be a verified figure.
    let figures = facts["figures"].as_u64().unwrap_or(0);
    let verified = refs
        .iter()
        .filter(|r| string(r, "kind") == "figure")
        .count() as u64;
    if figures > verified {
        let message = format!(
            "{} image figure(s) lack a <prov-ref> marker (use #verified-fig)",
            figures - verified
        );
        out.push(Finding::error("figure-marker", "", None, message).values(
            &format!("{figures} verified figure(s)"),
            &format!("{verified} verified figure(s)"),
        ));
    }

    let allowed_keys: Vec<&str> = list(facts, "datasets")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut allowed = BTreeSet::new();
    for key in &allowed_keys {
        let hashes = store.datasets(key)?;
        match hashes.as_slice() {
            [one] => {
                allowed.insert(one.clone());
            }
            [] => out.push(unknown_dataset(key, &store.dataset_keys()?)),
            _ => {
                let message = format!("#allow-datasets: key '{key}' names more than one dataset");
                out.push(Finding::error("allow-datasets", key, None, message));
            }
        }
    }

    // Each distinct citation once, at the first page that cites it.
    let mut citations: BTreeMap<(&str, &str, &str), (&Value, u64)> = BTreeMap::new();
    for cite in refs {
        let id = (
            string(cite, "kind"),
            string(cite, "key"),
            string(cite, "hash"),
        );
        let page = cite["page"].as_u64().unwrap_or(u64::MAX);
        let entry = citations.entry(id).or_insert((cite, page));
        entry.1 = entry.1.min(page);
    }
    // Each root, with the citations that derive from it.
    let mut roots: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut rooted = BTreeSet::new();
    for ((kind, key, hash), (cite, page)) in &citations {
        let label = format!("{kind} '{key}'");
        let origins = check_citation(
            &mut out,
            store,
            manifest,
            Citation {
                kind,
                key,
                hash,
                cite,
                page: *page,
                label: &label,
            },
            (!allowed_keys.is_empty()).then_some(&allowed),
        )?;
        if let Some(origins) = origins {
            rooted.insert(label.clone());
            for origin in origins {
                roots.entry(origin).or_default().insert(label.clone());
            }
        }
    }

    // Without #allow-datasets, every citation must share one dataset.
    let shared = roots.values().any(|labels| labels.len() == rooted.len());
    if allowed_keys.is_empty() && !rooted.is_empty() && !shared {
        let listing: Vec<String> = roots
            .iter()
            .flat_map(|(root, labels)| {
                labels
                    .iter()
                    .map(move |label| format!("    root {} <- {label}", short(root)))
            })
            .collect();
        let message = format!(
            "citations do not share a dataset root; they trace back to {} distinct \
             dataset roots (declare #allow-datasets to permit this):",
            roots.len()
        );
        let mut finding = Finding::error("dataset-root", "", None, message);
        finding.detail = listing.join("\n");
        out.push(finding);
    }

    // 7. Claims.
    for claim in list(facts, "claims") {
        if claim["holds"].as_bool() != Some(true) {
            let (expr, values) = (string(claim, "expr"), string(claim, "values"));
            let page = claim["page"].as_u64();
            let message = format!(
                "claim does not hold: {expr}  ({values}), on page {}",
                page.unwrap_or(0)
            );
            out.push(Finding::error("claim", expr, page, message).values("holds", values));
        }
    }
    Ok(out)
}

struct Citation<'a> {
    kind: &'a str,
    key: &'a str,
    hash: &'a str,
    cite: &'a Value,
    page: u64,
    label: &'a str,
}

/// Checks 1 to 5 for one citation. Returns its dataset roots, unless the
/// citation is unknown or is a bibliography.
fn check_citation(
    out: &mut Vec<Finding>,
    store: &Store,
    manifest: &Value,
    citation: Citation,
    allowed: Option<&BTreeSet<String>>,
) -> Result<Option<Vec<String>>, String> {
    let Citation {
        kind,
        key,
        hash,
        cite,
        page,
        label,
    } = citation;
    let error = |check, message: String| Finding::error(check, key, Some(page), message);

    // 1. Known artifact.
    let hex = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
    if hash.len() != 64 || !hash.bytes().all(hex) {
        out.push(error(
            "artifact",
            format!("{label}: malformed hash '{hash}'"),
        ));
        return Ok(None);
    }
    let Some(lineage) = store.lineage(hash)? else {
        let message = format!("{label}: hash {} is not in provenance.db", short(hash));
        out.push(error("artifact", message));
        return Ok(None);
    };

    // 2. Verified execution chain.
    if lineage.kind == "derived" && lineage.producers == 0 {
        let message = format!("{label}: no successful execution produced this artifact");
        out.push(error("execution", message));
    }
    if !lineage.failed.is_empty() {
        let failed = lineage.failed.join(", ");
        let message = format!("{label}: lineage contains failed execution(s): {failed}");
        out.push(error("execution", message));
    }

    // 3. Fresh: the working path the manifest names still has this content.
    let name = string(cite, "ref");
    match manifest["artifacts"][name]["path"].as_str() {
        None => {
            let message = format!("{label}: '{name}' is not published in build/provenance.json");
            out.push(error("stale", message));
        }
        Some(path) => {
            let current = store.current(path)?.unwrap_or_else(|| "<missing>".into());
            if current != hash {
                let message = format!(
                    "{label}: stale citation; it cites {} but {path} is now {current} \
                     (rebuild the manifest)",
                    short(hash)
                );
                out.push(error("stale", message).values(&current, hash));
            }
        }
    }

    // 4. The stored object still has the bytes its name promises.
    let object = format!(".cas/objects/{}/{hash}", &hash[..2]);
    match store.rehash(hash)? {
        None => out.push(error(
            "integrity",
            format!("{label}: CAS object missing: {object}"),
        )),
        Some(actual) if actual != hash => {
            let message = format!("{label}: CAS object corrupted: {object} hashes to {actual}");
            out.push(error("integrity", message).values(hash, &actual));
        }
        Some(_) => {}
    }

    // 5. Dataset roots. A bibliography has none.
    if kind == "bibliography" {
        return Ok(None);
    }
    if lineage.roots.is_empty() {
        let message = format!("{label}: does not trace back to any dataset root");
        out.push(error("dataset-root", message));
    }
    let (roots, claimed) = (lineage.roots.join(","), string(cite, "dataset_root"));
    if roots != claimed {
        let message =
            format!("{label}: claims dataset root '{claimed}' but the DAG says '{roots}'");
        out.push(error("dataset-root", message).values(&roots, claimed));
    }
    if allowed.is_some_and(|allowed| !lineage.roots.iter().any(|r| allowed.contains(r))) {
        let shorts: Vec<&str> = lineage.roots.iter().map(|r| short(r)).collect();
        let message = format!(
            "{label}: traces back only to dataset(s) {}, which #allow-datasets does not \
             list",
            shorts.join(" ")
        );
        out.push(error("dataset-root", message));
    }
    Ok((!lineage.roots.is_empty()).then_some(lineage.roots))
}

fn unknown_dataset(key: &str, known: &[String]) -> Finding {
    let near = nearest(key, known);
    let names = if known.is_empty() {
        "(none)".into()
    } else {
        known.join(", ")
    };
    let guess = near.map_or(String::new(), |n| format!("; did you mean '{n}'?"));
    let message =
        format!("#allow-datasets: '{key}' is not a registered dataset{guess}; known: {names}");
    let mut finding = Finding::error("allow-datasets", key, None, message)
        .values(&format!("one of: {names}"), key);
    finding.hint = match near {
        Some(near) => format!("replace '{key}' with '{near}'"),
        None => "use a dataset key registered with cas-put -r -k".into(),
    };
    finding
}

/// The text between two markers.
fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let rest = &text[text.find(start)? + start.len()..];
    Some(&rest[..rest.find(end)?])
}

/// Turn Typst's message into one finding, with the known keys when a key or
/// label is unknown.
fn compile_finding(error: &CompileError, root: &Path, document: &str) -> Finding {
    let detail = error.0.trim_end();
    let mut message = detail
        .lines()
        .find_map(|line| line.strip_prefix("error:"))
        .unwrap_or("see above")
        .trim_start()
        .to_string();
    let place = |line: &str, marker: &str| {
        let rest = line[line.find(marker)? + marker.len()..].trim_start();
        rest.split_whitespace().next().map(str::to_string)
    };
    let at = detail
        .lines()
        .rev()
        .filter(|line| line.contains("while calling "))
        .find_map(|line| place(line, " at "))
        .or_else(|| detail.lines().find_map(|line| place(line, "┌─")))
        .unwrap_or_else(|| document.into());

    let (mut expected, mut actual, mut near) = (String::new(), String::new(), None);
    if message.contains("does not exist in the document") && message.contains("label `<") {
        actual = between(&message, "label `<", ">`")
            .unwrap_or("")
            .to_string();
        let known = known_labels(root, document);
        near = nearest(&actual, &known).map(String::from);
        let guess = near
            .as_ref()
            .map_or(String::new(), |n| format!("; did you mean '{n}'?"));
        let names = known.join(", ");
        message =
            format!("unknown reference or label '{actual}' (@{actual}){guess}; known: {names}");
        expected = format!("one of: {names}");
    } else if let Some((_, names)) = message.split_once("; known: ") {
        let unknown = between(&message, "prov: unknown ", "; known: ");
        if unknown.is_some() || message.contains("names no numeric metric") {
            expected = format!("one of: {names}");
            actual = unknown
                .and_then(|u| between(u, "'", "'"))
                .unwrap_or("")
                .to_string();
            near = between(&message, "; did you mean '", "'?").map(String::from);
        }
    }
    let mut finding = Finding::error(
        "compile",
        &at,
        None,
        format!("typst could not evaluate {document}: {message}"),
    )
    .values(&expected, &actual);
    finding.detail = detail.into();
    if !expected.is_empty() {
        finding.hint = match (&near, actual.is_empty()) {
            (_, true) => {
                format!("name at least one of the metrics in expected in the test at {at}")
            }
            (Some(near), _) => format!(
                "replace '{actual}' with '{near}' (the closest known key) at {at}, or use \
                 another key from expected"
            ),
            (None, _) => format!(
                "use one of the keys in expected at {at} (no known key is close to \
                 '{actual}')"
            ),
        };
    }
    finding
}

/// Reference keys in the generated bibliography and labels in the document.
/// (The shell version also reads the optional `extra` bibliography file.)
fn known_labels(root: &Path, document: &str) -> Vec<String> {
    let mut known = BTreeSet::new();
    let path = manifest(root).ok().and_then(|m| {
        m["artifacts"]["references"]["path"]
            .as_str()
            .map(String::from)
    });
    if let Some(text) = path.and_then(|p| std::fs::read_to_string(root.join(p)).ok())
        && let Ok(Value::Object(entries)) = serde_json::from_str(&text)
    {
        known.extend(entries.keys().cloned());
    }
    if let Ok(text) = std::fs::read_to_string(root.join(document)) {
        known.extend(sentences::labels(&text));
    }
    known.into_iter().collect()
}

/// The closest candidate by edit distance, if it is close enough to suggest.
fn nearest<'a>(key: &str, candidates: &'a [String]) -> Option<&'a str> {
    let lower = |s: &str| s.to_ascii_lowercase().chars().collect::<Vec<_>>();
    let wanted = lower(key);
    let (distance, best) = candidates
        .iter()
        .map(|c| (edit_distance(&wanted, &lower(c)), c))
        .min_by_key(|(distance, _)| *distance)?;
    (distance <= (wanted.len() / 3).max(2)).then_some(best.as_str())
}

fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            let change = previous[j] + usize::from(x != y);
            current.push(change.min(previous[j + 1] + 1).min(current[j] + 1));
        }
        previous = current;
    }
    previous[b.len()]
}

/// The report as JSON.
pub fn to_json(report: &Report) -> Value {
    json!(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_only_close_keys() {
        let known = ["mean", "slope", "slope_alpha"].map(String::from);
        assert_eq!(nearest("slop", &known), Some("slope"));
        assert_eq!(nearest("Slope_alhpa", &known), Some("slope_alpha"));
        assert_eq!(nearest("temperature", &known), None);
    }
}
