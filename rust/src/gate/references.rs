//! Check 9: the bibliography is the one generated from DOI registry metadata,
//! and no cited work has been retracted.

use std::path::Path;

use serde_json::Value;

use super::report::{Finding, Severity, Stop};
use super::{Gate, entries, is_hash, list, number, text};

#[derive(Default)]
pub struct References {
    pub cited: usize,
    pub unverified: usize,
    pub retracted: usize,
    pub notices: usize,
    pub unused: usize,
    /// Lines for the results lock: reference, key and DOI.
    pub lock: Vec<[String; 3]>,
}

pub fn check(gate: &mut Gate) -> Result<References, Stop> {
    let facts = gate.facts;
    let (all, verified) = (number(facts, "bibs"), number(facts, "vbibs"));
    if all != verified {
        let message = format!(
            "{} bibliography(ies) not placed with #verified-bibliography(); entries must come from DOI registry metadata",
            all as i64 - verified as i64
        );
        gate.report.error(Finding::new("bibliography", "", message));
    }
    let cited: Vec<&str> = list(facts, "cited")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut found = References {
        cited: cited.len(),
        ..References::default()
    };
    let hash = list(facts, "refs")
        .iter()
        .find(|r| text(r, "kind") == "bibliography");
    let hash = hash.map(|r| text(r, "hash")).filter(|hash| is_hash(hash));
    let object = hash
        .map(|hash| gate.store.object(hash))
        .filter(|object| object.is_file());
    let Some(object) = object.filter(|_| !cited.is_empty()) else {
        return Ok(found);
    };
    let snapshot = &gate.settings.snapshot;
    let snapshot = if snapshot.is_file() {
        read(snapshot)
    } else {
        Some(Value::Null)
    };
    let (Some(bibliography), Some(snapshot)) = (read(&object), snapshot) else {
        let message = format!("could not read the bibliography {}", object.display());
        return gate.report.stop("setup", message);
    };
    let doi = |key: &str| bibliography[key]["serial-number"]["doi"].as_str();
    let updates = |doi: &str| list(&snapshot[doi], "updates");

    let unverified: Vec<&str> = cited
        .iter()
        .copied()
        .filter(|key| bibliography[*key].is_null())
        .collect();
    found.unverified = unverified.len();
    if !unverified.is_empty() {
        let error = gate.settings.unverified == "error";
        let severity = if error {
            Severity::Error
        } else {
            Severity::Note
        };
        let names = unverified.join(" ");
        let count = unverified.len();
        gate.report.say(&format!(
            "verify: {count} cited reference(s) not verified by DOI: {names}"
        ));
        for key in unverified {
            let message = format!("cited reference not verified by DOI: {key}");
            let finding = Finding::new("reference-unverified", key, message)
                .page(&gate.citation_page(key))
                .values("a DOI-verified reference", "an entry from the extra file");
            gate.report.add(severity, finding);
        }
    }

    for key in &cited {
        let Some(doi) = doi(key) else { continue };
        for update in updates(doi) {
            let (kind, notice) = (text(update, "type"), text(update, "doi"));
            let date: Vec<String> = list(update, "date").iter().map(plain).collect();
            let at = if date.is_empty() {
                String::new()
            } else {
                format!(" ({})", date.join("-"))
            };
            let (severity, check, message) = match kind {
                "retraction" | "partial-retraction" | "withdrawal" | "removal" => {
                    found.retracted += 1;
                    let error = gate.settings.retracted == "error";
                    (
                        if error {
                            Severity::Error
                        } else {
                            Severity::Warning
                        },
                        "reference-retracted",
                        format!(
                            "reference {key} ({doi}) has been retracted: {kind} notice {notice}{at}"
                        ),
                    )
                }
                "expression-of-concern" => {
                    found.notices += 1;
                    (
                        Severity::Warning,
                        "reference-concern",
                        format!(
                            "reference {key} ({doi}) has an expression of concern: {notice}{at}"
                        ),
                    )
                }
                _ => {
                    found.notices += 1;
                    (
                        Severity::Note,
                        "reference-updated",
                        format!(
                            "reference {key} ({doi}) has an update notice ({kind}): {notice}{at}; check it does not change what you cite it for"
                        ),
                    )
                }
            };
            let page = gate.citation_page(key);
            gate.report.add(
                severity,
                Finding::new(check, key, message)
                    .page(&page)
                    .values("", notice),
            );
        }
    }

    if number(facts, "bibfull") == 0 {
        for (key, _) in entries(&bibliography) {
            if cited.contains(&key.as_str()) {
                continue;
            }
            found.unused += 1;
            let message = format!(
                "reference {key} is listed but never cited (cite it or remove it from the reference list)"
            );
            let finding =
                Finding::new("reference-unused", key, message).values("cited", "not cited");
            gate.report.add(Severity::Warning, finding);
        }
    }

    for key in cited {
        let retracted = |update: &Value| {
            let kind = text(update, "type");
            ["retraction", "withdrawal", "removal"]
                .iter()
                .any(|word| kind.contains(word))
        };
        let value = match doi(key) {
            Some(doi) if updates(doi).iter().any(retracted) => format!("doi:{doi} (retracted)"),
            Some(doi) => format!("doi:{doi}"),
            None => "unverified".into(),
        };
        found.lock.push(["reference".into(), key.into(), value]);
    }
    Ok(found)
}

fn read(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// A part of a date without quotes.
fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), String::from)
}
