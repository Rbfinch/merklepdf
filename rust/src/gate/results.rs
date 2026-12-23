//! Checks 10 and 11: known-answer tests, and the lock on what the paper shows.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

use serde_json::Value;
use sha2::Digest;

use super::estimates;
use super::prose::Coverage;
use super::report::{Finding, Severity, Stop};
use super::{Gate, is_hash, list, text, tidy};
use crate::manifest::save;

/// Check 10: The known-answer tests passed and cover the cited metrics. Returns how
/// many metrics they do not cover, when there is a report.
pub fn known_answers(gate: &mut Gate, metrics: &[&str]) -> Result<Option<usize>, Stop> {
    let severity = match gate.settings.kat.as_str() {
        "off" => return Ok(None),
        "error" => Severity::Error,
        _ => Severity::Note,
    };
    let file = gate.settings.kat_report.clone();
    let name = file.display();
    if !file.is_file() {
        let message = format!("no known-answer test report at {name} (run 'mpdf kat')");
        gate.report
            .add(severity, Finding::new("kat-report", "", message));
        return Ok(None);
    }
    let report = std::fs::read(&file)
        .ok()
        .and_then(|t| serde_json::from_slice::<Value>(&t).ok());
    let Some((report, failures)) = report
        .and_then(|r| Some((r["failures"].as_u64()?, r)))
        .map(|(failures, report)| (report, failures))
    else {
        return gate
            .report
            .stop("setup", format!("could not read the report {name}"));
    };
    if failures > 0 {
        let summary =
            format!("{failures} known-answer check(s) failed (see {name}; run 'mpdf kat')");
        gate.report.say(&format!("verify: {summary}"));
        let mut shown = 0;
        for check in list(&report, "checks") {
            if check["ok"].as_bool() == Some(true) {
                continue;
            }
            shown += 1;
            let [test, kind, key, expected, actual] =
                ["test", "kind", "key", "expected", "actual"].map(|field| text(check, field));
            let message = format!(
                "known-answer check failed: {test}: {kind} {key}: expected {expected}, got {actual}"
            );
            let finding = Finding::new("kat", &format!("{test}: {key}"), message)
                .page(&gate.page(key))
                .values(expected, actual);
            gate.report.error(finding);
        }
        if shown == 0 {
            let finding = Finding::new("kat", "", summary)
                .values("0 failures", &format!("{failures} failures"));
            gate.report.error(finding);
        }
    }
    let covered: BTreeSet<&str> = list(&report, "covered")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let missing: Vec<&str> = metrics
        .iter()
        .copied()
        .filter(|m| !covered.contains(m))
        .collect();
    if !missing.is_empty() {
        gate.report.say(&format!(
            "verify: {} cited metric(s) not checked by a known-answer test: {}",
            missing.len(),
            missing.join(" ")
        ));
    }
    for key in &missing {
        let message = format!("cited metric not checked by a known-answer test: {key}");
        let finding = Finding::new("kat-coverage", key, message)
            .page(&gate.page(key))
            .values("covered", "not covered");
        gate.report.add(severity, finding);
    }
    Ok(Some(missing.len()))
}

/// Everything a reader sees, as (kind, key) and value.
type Shown = BTreeMap<(String, String), String>;

/// What the paper shows now: values with units, figures, claims, references,
/// literals and the files its Methods name. Files are recorded by SHA-256, so
/// that a lock reads the same in BLAKE3 and SHA-256 stores.
fn shown(
    gate: &Gate,
    metrics: &[&str],
    references: &[[String; 3]],
    files: &[String],
    coverage: Option<&Coverage>,
) -> BTreeSet<[String; 3]> {
    let mut lines = BTreeSet::new();
    let mut add = |kind: &str, key: &str, value: String| {
        lines.insert([kind.into(), tidy(key), tidy(&value)]);
    };
    for key in metrics {
        let metric = &gate.manifest["metrics"][*key];
        let (value, unit) = (text(metric, "value"), text(metric, "unit"));
        let unit = if unit.is_empty() {
            String::new()
        } else {
            format!(" {unit}")
        };
        add("metric", key, format!("{value}{unit}"));
    }
    let mut figures: BTreeMap<&str, &str> = BTreeMap::new();
    for cite in list(gate.facts, "refs")
        .iter()
        .filter(|r| text(r, "kind") == "figure")
    {
        figures
            .entry(text(cite, "key"))
            .or_insert(text(cite, "hash"));
    }
    for (key, hash) in figures.into_iter().filter(|(_, hash)| is_hash(hash)) {
        if let Some(sum) = sha256(&gate.store.object(hash)) {
            add("figure", key, format!("sha256:{sum}"));
        }
    }
    // Of a dataset whose rows are sorted, the order in its file does not count.
    let sorted = gate.store.all_sorted().unwrap_or_default();
    for file in files {
        let hash = match sorted.is_empty() {
            true => None,
            false => gate.store.hash_file(file.as_ref()).ok(),
        };
        let made = sorted
            .iter()
            .find(|(_, from, _)| Some(from) == hash.as_ref());
        let content = made.map_or(file.into(), |(_, _, to)| gate.store.object(to));
        if let Some(sum) = sha256(&content) {
            add("source", file, format!("sha256:{sum}"));
        }
    }
    for claim in list(gate.facts, "claims") {
        let holds = claim["holds"].as_bool() == Some(true);
        add(
            "claim",
            text(claim, "expr"),
            if holds { "holds" } else { "fails" }.into(),
        );
    }
    // The setting for the lock itself decides whether this is looked at at all.
    for (setting, value, _) in gate.settings.relaxed() {
        if setting != "MPDF_LOCK" {
            add("check", setting, value.into());
        }
    }
    for [kind, key, value] in references {
        add(kind, key, value.clone());
    }
    let mut literals: BTreeMap<&str, usize> = BTreeMap::new();
    for literal in list(gate.facts, "literals")
        .iter()
        .filter_map(Value::as_str)
    {
        *literals.entry(literal).or_default() += 1;
    }
    let mut reasons: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    for literal in list(gate.facts, "reasons") {
        let reason = tidy(text(literal, "reason"));
        if !reason.is_empty() {
            let of = reasons.entry(text(literal, "text")).or_default();
            of.insert(reason);
        }
    }
    for (literal, count) in literals {
        let why = reasons.get(literal).map_or(String::new(), |why| {
            let why: Vec<&str> = why.iter().map(String::as_str).collect();
            format!(" ({})", why.join("; "))
        });
        add("literal", literal, format!("{count}{why}"));
    }
    for (key, words) in estimates::phrases(gate.facts) {
        add("phrase", &key, words);
    }
    for (key, passage) in estimates::passages(gate.facts) {
        add("passage", &key, passage);
    }
    for [kind, key, value] in coverage.map(Coverage::lock).unwrap_or_default() {
        add(&kind, &key, value);
    }
    lines
}

pub(crate) fn sha256(path: &std::path::Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok().filter(|_| path.is_file())?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0; 1 << 17];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buffer[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    Some(
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

/// One difference: how, kind, key, old and new value.
struct Change {
    how: &'static str,
    kind: String,
    key: String,
    old: String,
    new: String,
}

impl Change {
    fn line(&self) -> String {
        let Self {
            kind,
            key,
            old,
            new,
            ..
        } = self;
        match self.how {
            "changed" => format!("changed: {kind} {key}: {old} -> {new}"),
            "added" => format!("added: {kind} {key}: {new}"),
            _ => format!("removed: {kind} {key} (was {old})"),
        }
    }
}

fn changes(old: &Shown, new: &Shown) -> Vec<Change> {
    let change = |how, (kind, key): &(String, String), old: &str, new: &str| Change {
        how,
        kind: kind.clone(),
        key: key.clone(),
        old: old.into(),
        new: new.into(),
    };
    let added = new.iter().filter(|(id, _)| !old.contains_key(id));
    let added = added.map(|(id, value)| change("added", id, "", value));
    let changed = old.iter().filter_map(|(id, value)| {
        let now = new.get(id).filter(|now| *now != value)?;
        Some(change("changed", id, value, now))
    });
    let removed = old.iter().filter(|(id, _)| !new.contains_key(id));
    let removed = removed.map(|(id, value)| change("removed", id, value, ""));
    added.chain(changed).chain(removed).collect()
}

/// Check 11: What the paper shows matches the lock file, or, for `update`, becomes
/// the lock file. Returns the lock's state.
pub fn lock(
    gate: &mut Gate,
    metrics: &[&str],
    references: &[[String; 3]],
    files: &[String],
    coverage: Option<&Coverage>,
) -> &'static str {
    let policy = gate.settings.lock.clone();
    if policy == "off" {
        return "off";
    }
    let lines = shown(gate, metrics, references, files, coverage);
    let now: Shown = lines
        .iter()
        .map(|[kind, key, value]| ((kind.clone(), key.clone()), value.clone()))
        .collect();
    let file = gate.settings.lock_file.clone();
    let name = file.display();
    let old: Option<Shown> = std::fs::read(&file)
        .ok()
        .filter(|_| file.is_file())
        .map(|text| {
            let text = String::from_utf8_lossy(&text);
            let lines = text.lines().filter(|line| !line.starts_with('#'));
            let fields = lines.filter_map(|line| {
                let mut fields = line.split('\t').map(String::from);
                Some(((fields.next()?, fields.next()?), fields.next()?))
            });
            fields.collect()
        });

    if policy == "update" {
        if gate.report.fails > 0 {
            gate.report.say(&format!(
                "verify: {name} not updated: fix the problems above first"
            ));
            return "not-updated";
        }
        let accepted: Vec<String> = match &old {
            Some(old) => changes(old, &now).iter().map(Change::line).collect(),
            None => vec!["(new lock)".into()],
        };
        if accepted.is_empty() {
            gate.report
                .say(&format!("verify: {name} is already up to date"));
            return "updated";
        }
        let mut text = format!(
            "# Results lock for {}: what the paper shows. Written by \"mpdf accept\";\n\
             # \"mpdf verify\" fails when the paper no longer matches it.\n# kind\tkey\tvalue\n",
            gate.settings.document
        );
        for line in &lines {
            text += &(line.join("\t") + "\n");
        }
        if let Err(e) = save(&file, &text) {
            gate.report.error(Finding::new(
                "lock",
                "",
                format!("could not write {name}: {e}"),
            ));
            return "not-updated";
        }
        for line in accepted {
            gate.report.say(&format!("verify: accepted: {line}"));
        }
        gate.report.say(&format!("verify: wrote {name}"));
        return "updated";
    }

    let Some(old) = old else {
        if policy == "require" {
            let message =
                format!("no results lock at {name}; review the results, then run 'mpdf accept'");
            gate.report.error(Finding::new("lock", "", message));
        } else {
            let message = format!("no results lock at {name} (mpdf accept writes one)");
            gate.report
                .add(Severity::Note, Finding::new("lock", "", message));
        }
        return "missing";
    };
    let changes = changes(&old, &now);
    if changes.is_empty() {
        return "match";
    }
    let severity = if policy == "warn" {
        Severity::Warning
    } else {
        Severity::Error
    };
    for change in &changes {
        let page = match change.kind.as_str() {
            "metric" | "figure" => gate.page(&change.key),
            "reference" | "passage" => gate.citation_page(&change.key),
            _ => String::new(),
        };
        let message = format!("results lock: {}", change.line());
        let finding = Finding::new("lock", &format!("{} {}", change.kind, change.key), message)
            .page(&page)
            .values(&change.old, &change.new);
        let finding = match change.kind.as_str() {
            "check" => finding.hint(
                "a check is relaxed, or no longer is: unset the variable in key, or let the author \
                 run mpdf accept with the same setting",
            ),
            _ => finding,
        };
        gate.report.add(severity, finding);
    }
    gate.report.say(&format!(
        "verify:   review the changes; if they are intended, run 'mpdf accept' to update {name}"
    ));
    "changed"
}
