//! Checks 1 to 6: every citation names a stored, current and intact result
//! that derives from a registered dataset, and every figure is a citation.

use std::collections::{BTreeMap, BTreeSet};

use super::report::{Finding, Stop};
use super::{Gate, is_hash, list, number, rows, short, text, tidy};
use crate::nearest::nearest;

/// What the citations derive from.
#[derive(Default)]
pub struct Datasets {
    /// Distinct citations.
    pub citations: usize,
    /// Dataset keys that `#allow-datasets` lists.
    pub allowed: Vec<String>,
    /// All datasets the citations derive from.
    pub roots: BTreeSet<String>,
    /// Those that every citation derives from.
    pub common: Vec<String>,
}

pub fn check(gate: &mut Gate) -> Result<Datasets, Stop> {
    figures(gate);
    let (keys, allowed) = allowed(gate)?;
    let mut datasets = Datasets {
        allowed: keys,
        ..Datasets::default()
    };

    // Each distinct citation once, at the first page that cites it.
    type Id<'a> = (&'a str, &'a str, &'a str);
    let facts = gate.facts;
    let mut citations: BTreeMap<Id, (&serde_json::Value, u64)> = BTreeMap::new();
    for cite in list(facts, "refs") {
        let page = number(cite, "page");
        let id = (text(cite, "kind"), text(cite, "key"), text(cite, "hash"));
        let entry = citations.entry(id).or_insert((cite, page));
        entry.1 = entry.1.min(page);
    }
    datasets.citations = citations.len();

    // One query answers the database side for all of them: the artifact's
    // kind, its successful producing executions, failed executions upstream,
    // the current hash of the path its ref names, and its dataset roots.
    let quoted = |text: &str| {
        // An empty field is shown as '-'.
        let text = if text.is_empty() { "-" } else { text };
        format!("'{}'", text.replace('\'', "''"))
    };
    let values: Vec<String> = citations
        .iter()
        .enumerate()
        .map(|(i, ((kind, key, hash), (cite, page)))| {
            let name = text(cite, "ref");
            let path = gate.manifest["artifacts"][name]["path"]
                .as_str()
                .unwrap_or("");
            let fields = [
                kind,
                key,
                name,
                hash,
                text(cite, "dataset_root"),
                &page.to_string(),
                path,
            ];
            let fields = fields.map(quoted).join(", ");
            let blob = if is_hash(hash) {
                format!("X'{hash}'")
            } else {
                "NULL".into()
            };
            format!("({i}, {fields}, {blob})")
        })
        .collect();
    let query = format!(
        "WITH c(ord, kind, key, ref, htext, claimed, page, path, h) AS (VALUES
{})
SELECT c.kind, c.key, c.ref, c.htext, c.claimed, c.page, c.path,
  a.kind,
  CASE WHEN a.kind = 'derived' THEN (SELECT count(*) FROM edges e JOIN executions x ON x.action_hash = e.src
       WHERE e.dst = c.h AND e.kind = 'out' AND x.exit_code = 0) ELSE -1 END,
  (SELECT group_concat(step || ' (exit ' || exit_code || ')', ', ')
            FROM (SELECT step, exit_code FROM v_upstream_exec
                  WHERE hash = c.h AND exit_code <> 0 ORDER BY step, exit_code)),
  (SELECT lower(hex(hash)) FROM refs WHERE name = c.path),
  (SELECT group_concat(rh, ',') FROM (SELECT DISTINCT lower(hex(root)) AS rh
            FROM v_roots WHERE hash = c.h ORDER BY rh))
FROM c LEFT JOIN artifacts a ON a.hash = c.h ORDER BY c.ord",
        values.join(",\n")
    );
    let found = rows(gate, &query)?;

    // (dataset, citation) for every citation that has one.
    let mut origins: Vec<(String, String)> = Vec::new();
    for row in found {
        let [
            kind,
            key,
            name,
            hash,
            claimed,
            page,
            path,
            stored,
            producers,
            failed,
            current,
            roots,
        ] = &row[..]
        else {
            unreachable!("the query has twelve columns")
        };
        let label = format!("{kind} '{key}'");
        let say = |check, message: String| Finding::new(check, key, message).page(page);

        // 1. Known artifact.
        if !is_hash(hash) {
            gate.report
                .error(say("artifact", format!("{label}: malformed hash '{hash}'")));
            continue;
        }
        if stored.is_empty() {
            let db = gate.settings.db.display();
            let message = format!("{label}: hash {} is not in {db}", short(hash));
            gate.report.error(say("artifact", message));
            continue;
        }

        // 2. Verified execution chain.
        if stored == "derived" && producers == "0" {
            let message = format!("{label}: no successful execution produced this artifact");
            gate.report.error(say("execution", message));
        }
        if !failed.is_empty() {
            let message = format!("{label}: lineage contains failed execution(s): {failed}");
            gate.report.error(say("execution", message));
        }

        // 3. Fresh: the working path the manifest names still has this content.
        if path == "-" {
            let manifest = gate.settings.manifest.display();
            let message = format!("{label}: '{name}' is not published in {manifest}");
            gate.report.error(say("stale", message));
        } else if current != hash {
            let current = if current.is_empty() {
                "<missing>"
            } else {
                current
            };
            let message = format!(
                "{label}: stale citation; it cites {} but {path} is now {current} (rebuild the manifest)",
                short(hash)
            );
            gate.report
                .error(say("stale", message).values(current, hash));
        }

        // 4. The stored object still has the bytes its name promises.
        let object = gate.store.object(hash).display().to_string();
        match gate.store.rehash(hash) {
            Ok(Some(actual)) if actual == *hash => {}
            Ok(Some(actual)) => {
                let message = format!("{label}: CAS object corrupted: {object} hashes to {actual}");
                gate.report
                    .error(say("integrity", message).values(hash, &actual));
            }
            Ok(None) => {
                let message = format!("{label}: CAS object missing: {object}");
                gate.report.error(say("integrity", message));
            }
            Err(e) => gate.report.error(say("integrity", format!("{label}: {e}"))),
        }

        // 5. Dataset roots. A bibliography has none.
        if kind == "bibliography" {
            continue;
        }
        if roots.is_empty() {
            let message = format!("{label}: does not trace back to any dataset root");
            gate.report.error(say("dataset-root", message));
        }
        if roots != claimed {
            let message =
                format!("{label}: claims dataset root '{claimed}' but the DAG says '{roots}'");
            gate.report
                .error(say("dataset-root", message).values(roots, claimed));
        }
        // Identical bytes can derive from more than one dataset (the store
        // keeps every run), so any one of them will do.
        let roots: Vec<&str> = roots.split(',').filter(|root| !root.is_empty()).collect();
        if !datasets.allowed.is_empty() && !roots.iter().any(|root| allowed.contains(*root)) {
            let shorts: Vec<&str> = roots.iter().map(|root| short(root)).collect();
            let message = format!(
                "{label}: traces back only to dataset(s) {}, which #allow-datasets does not list",
                shorts.join(" ")
            );
            gate.report.error(say("dataset-root", message));
        }
        origins.extend(
            roots
                .into_iter()
                .map(|root| (root.to_string(), label.clone())),
        );
    }
    origins.sort();
    common(gate, &mut datasets, &origins);
    Ok(datasets)
}

/// Check 6: Every image figure must be a verified figure.
fn figures(gate: &mut Gate) {
    let figures = number(gate.facts, "figures");
    let verified = list(gate.facts, "refs")
        .iter()
        .filter(|r| text(r, "kind") == "figure")
        .count();
    let verified = verified as u64;
    if figures > verified {
        let message = format!(
            "{} image figure(s) lack a <prov-ref> marker (use #verified-fig)",
            figures - verified
        );
        let finding = Finding::new("figure-marker", "", message).values(
            &format!("{figures} verified figure(s)"),
            &format!("{verified} verified figure(s)"),
        );
        gate.report.error(finding);
    }
}

/// The keys `#allow-datasets` lists, and the hashes they stand for.
fn allowed(gate: &mut Gate) -> Result<(Vec<String>, BTreeSet<String>), Stop> {
    let keys = list(gate.facts, "datasets")
        .iter()
        .filter_map(|key| key.as_str());
    let keys: Vec<String> = keys
        .flat_map(str::split_whitespace)
        .map(String::from)
        .collect();
    let mut allowed = BTreeSet::new();
    for key in &keys {
        let found = gate
            .store
            .datasets(key)
            .and_then(|h| Ok((h, gate.store.dataset_keys()?)));
        let (hashes, known) = match found {
            Ok(found) => found,
            Err(e) => {
                return gate
                    .report
                    .stop("setup", format!("could not read the store: {e}"));
            }
        };
        match hashes.as_slice() {
            [one] => {
                allowed.insert(one.clone());
            }
            [] => gate.report.error(unknown(key, &known)),
            _ => {
                let message = format!("#allow-datasets: key '{key}' names more than one dataset");
                gate.report
                    .error(Finding::new("allow-datasets", key, message));
            }
        }
    }
    Ok((keys, allowed))
}

fn unknown(key: &str, known: &[String]) -> Finding {
    let near = nearest(key, known);
    let names = if known.is_empty() {
        "(none)".into()
    } else {
        known.join(", ")
    };
    let guess = near.map_or(String::new(), |n| format!("; did you mean '{n}'?"));
    let hint = match near {
        Some(near) => format!("replace '{key}' with '{near}'"),
        None => "use a dataset key registered in mpdf.toml".into(),
    };
    let message =
        format!("#allow-datasets: '{key}' is not a registered dataset{guess}; known: {names}");
    Finding::new("allow-datasets", key, message)
        .values(&format!("one of: {names}"), key)
        .hint(hint)
}

/// Without `#allow-datasets`, every citation must derive from one dataset.
fn common(gate: &mut Gate, datasets: &mut Datasets, origins: &[(String, String)]) {
    let mut cited: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (root, label) in origins {
        cited.entry(root).or_default().insert(label);
    }
    let labels: BTreeSet<&str> = origins.iter().map(|(_, label)| label.as_str()).collect();
    let shared = cited.iter().filter(|(_, by)| by.len() == labels.len());
    datasets.common = shared.map(|(root, _)| root.to_string()).collect();
    datasets.roots = cited.keys().map(|root| root.to_string()).collect();
    if datasets.allowed.is_empty() && !labels.is_empty() && datasets.common.is_empty() {
        let listing: Vec<String> = origins
            .iter()
            .map(|(root, label)| format!("    root {} <- {}", short(root), tidy(label)))
            .collect();
        let listing = listing.join("\n");
        let message = format!(
            "citations do not share a dataset root; they trace back to {} distinct dataset roots \
             (declare #allow-datasets to permit this):",
            cited.len()
        );
        gate.report
            .error(Finding::new("dataset-root", "", message).detail(&listing));
        gate.report.say(&listing);
    }
}
