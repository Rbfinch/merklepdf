//! Checks 7, 8 and 12 to 14: claims, the prose lint, Methods statements, the
//! limits of metrics and output hygiene.

use std::collections::BTreeMap;
use std::process::{Command, Stdio};

use serde_json::Value;

use super::evaluation::Evaluation;
use super::report::{Finding, Severity, Stop};
use super::{Gate, is_hash, list, number, rows, short, text, tidy};
use crate::limits::{self, Problem};

/// Check 7: Every claim holds.
pub fn claims(gate: &mut Gate) {
    for claim in list(gate.facts, "claims") {
        if claim["holds"].as_bool() != Some(true) {
            let (expr, values) = (tidy(text(claim, "expr")), tidy(text(claim, "values")));
            let page = number(claim, "page").to_string();
            let message = format!("claim does not hold: {expr}  ({values}), on page {page}");
            gate.report.error(
                Finding::new("claim", &expr, message)
                    .page(&page)
                    .values("holds", &values),
            );
        }
    }
}

/// Check 8: No number, number word, comparison or file path bypasses the helpers.
pub fn lint(gate: &mut Gate) {
    let severity = match gate.settings.lint.as_str() {
        "off" => return,
        "error" => Severity::Error,
        _ => Severity::Warning,
    };
    if number(gate.facts, "lint") == 0 {
        let message = format!(
            "number lint is not active in {} (use the paper template or #show: lint-numbers; MPDF_LINT=off skips it)",
            gate.settings.document
        );
        gate.report
            .error(Finding::new("lint-inactive", "", message));
        return;
    }
    let kinds = [
        (
            "bare",
            "lint-number",
            "bare number",
            "cite it with #metric(), back it with #claim(), or mark a deliberate constant with #literal[]",
        ),
        (
            "words",
            "lint-number-word",
            "number word",
            "write it with #metric(key, words: true), or mark deliberate text with #literal[]",
        ),
        (
            "unbacked",
            "lint-comparison",
            "comparison not backed by a claim",
            "put the sentence in #claim(\"test\")[...] so the data backs it, or mark deliberate text with #literal[]",
        ),
        (
            "paths",
            "lint-path",
            "file path not checked",
            "name it with #source(\"path\") or #computed-by(key, \"path\") so the provenance graph backs it, or mark deliberate text with #literal[]",
        ),
    ];
    for (field, check, what, hint) in kinds {
        // One finding for each text on each page.
        let mut found: BTreeMap<(u64, &str), usize> = BTreeMap::new();
        for item in list(gate.facts, field) {
            *found
                .entry((number(item, "page"), text(item, "text")))
                .or_default() += 1;
        }
        for ((page, words), count) in &found {
            let (page, words) = (page.to_string(), tidy(words));
            let times = if *count > 1 {
                format!(" (x{count})")
            } else {
                String::new()
            };
            let message = format!("{what} on page {page}: {words}{times}");
            gate.report.add(
                severity,
                Finding::new(check, &words, message).page(&page).hint(hint),
            );
        }
        if !found.is_empty() {
            gate.report.say(&format!("verify:   {hint}"));
        }
    }
    // Older helpers do not ask for a reason, and record none.
    for literal in list(gate.facts, "reasons") {
        if text(literal, "reason").trim().is_empty() {
            let (page, words) = (
                number(literal, "page").to_string(),
                tidy(text(literal, "text")),
            );
            let message = format!("literal without a reason on page {page}: {words}");
            let finding = Finding::new("literal-reason", &words, message);
            gate.report.add(severity, finding.page(&page));
        }
    }
}

/// Check 12: The files that Methods statements name were used as they say, and have
/// not changed since. Returns the names of the files, for the results lock.
pub fn methods(gate: &mut Gate) -> Result<Vec<String>, Stop> {
    struct Statement<'a> {
        source: bool,
        key: &'a str,
        path: &'a str,
        step: &'a str,
        action: &'a str,
        page: u64,
        /// The file's hash now, if there is a file.
        hash: Option<String>,
    }
    let facts = gate.facts;
    let sorted = gate.store.all_sorted().unwrap_or_default();
    let mut statements: BTreeMap<(&str, &str, &str), Statement> = BTreeMap::new();
    for item in list(facts, "methods") {
        let id = (text(item, "kind"), text(item, "key"), text(item, "path"));
        let page = number(item, "page");
        let statement = statements.entry(id).or_insert_with(|| Statement {
            source: id.0 != "computed-by",
            key: id.1,
            path: id.2,
            step: Some(text(item, "step"))
                .filter(|step| !step.is_empty())
                .unwrap_or("-"),
            action: text(item, "action_hash"),
            page,
            hash: gate.store.hash_file(id.2.as_ref()).ok().map(|hash| {
                // The steps read the sorted form of a sorted dataset.
                let made = sorted.iter().find(|(_, from, _)| *from == hash);
                made.map_or(hash.clone(), |(_, _, to)| to.clone())
            }),
        });
        statement.page = statement.page.min(page);
    }
    let statements: Vec<Statement> = statements.into_values().collect();

    // The actions that made the cited artifacts. The query walks only the
    // current build: from each action through its inputs to the action that
    // the ref for that input path records. (The store keeps every run, and
    // identical bytes may also have been made from other files.)
    let mut cited: Vec<String> = list(facts, "refs")
        .iter()
        .map(|cite| text(cite, "action_hash"))
        .filter(|hash| is_hash(hash))
        .map(|hash| format!("X'{hash}'"))
        .collect();
    cited.sort();
    cited.dedup();
    let cited = if cited.is_empty() {
        "NULL".into()
    } else {
        cited.join(",")
    };
    let values: Vec<String> = statements
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let hash = s.hash.as_ref()?;
            let action = if is_hash(s.action) {
                format!("X'{}'", s.action)
            } else {
                "NULL".into()
            };
            Some(format!(
                "({i}, {action}, '{}', X'{hash}')",
                s.path.replace('\'', "''")
            ))
        })
        .collect();
    let mut answers: BTreeMap<usize, Vec<String>> = BTreeMap::new();
    if !values.is_empty() {
        let query = format!(
            "WITH RECURSIVE cur(act) AS (
    SELECT action_hash FROM executions WHERE action_hash IN ({cited})
    UNION
    SELECT r.action_hash FROM cur JOIN edges e ON e.dst = cur.act AND e.kind = 'in'
    JOIN refs r ON r.name = e.label AND r.hash = e.src WHERE r.action_hash IS NOT NULL),
  m(ord, act, path, hp) AS (VALUES
{})
SELECT m.ord,
  (SELECT count(*) FROM executions WHERE action_hash = m.act AND exit_code = 0),
  (SELECT lower(hex(src)) FROM edges WHERE dst = m.act AND kind = 'in' AND label = m.path LIMIT 1),
  (SELECT group_concat(label, ', ') FROM (SELECT label FROM edges
            WHERE dst = m.act AND kind = 'in' AND label <> '' ORDER BY label)),
  (SELECT count(*) FROM cur JOIN edges e ON e.dst = cur.act AND e.kind = 'in' WHERE e.src = m.hp),
  (SELECT lower(hex(src)) FROM edges WHERE kind = 'in' AND label = m.path LIMIT 1)
FROM m ORDER BY m.ord",
            values.join(",\n")
        );
        for row in rows(gate, &query)? {
            answers.insert(row[0].parse().unwrap_or(usize::MAX), row);
        }
    }

    for (i, statement) in statements.iter().enumerate() {
        let Statement {
            key,
            path,
            step,
            page,
            ..
        } = statement;
        let page = page.to_string();
        let kind = if statement.source {
            "source"
        } else {
            "computed-by"
        };
        let (Some(now), Some(answer)) = (&statement.hash, answers.get(&i)) else {
            let message = format!("{kind} {path}: file not found");
            gate.report
                .error(Finding::new("method", path, message).page(&page));
            continue;
        };
        // How often the step succeeded, the file it recorded under this path,
        // all it recorded, how often the file is upstream of a citation, and
        // the hash any step recorded for the path.
        let [_, ran, recorded, used, upstream, before] = &answer[..] else {
            unreachable!("the query has six columns")
        };
        let finding = if statement.source {
            let label = format!("source {path}");
            if upstream != "0" {
                continue;
            }
            if !before.is_empty() && before != now {
                let message = format!(
                    "{label}: {path} has changed since the pipeline used it (#{} now); rebuild with 'mpdf build'",
                    short(now)
                );
                Finding::new("method-stale", path, message).values(now, before)
            } else {
                let message = format!(
                    "{label}: {path} (#{}) is not upstream of anything this document cites",
                    short(now)
                );
                Finding::new("method", path, message)
            }
        } else {
            let label = format!("computed-by '{key}' {path}");
            let id = format!("{key} {path}");
            if !statement.action.bytes().all(|b| b.is_ascii_hexdigit())
                || statement.action.is_empty()
            {
                Finding::new(
                    "method",
                    &id,
                    format!("{label}: '{key}' has no producing step"),
                )
            } else if ran == "0" {
                let db = gate.settings.db.display();
                let message = format!("{label}: step {step} has no successful execution in {db}");
                Finding::new("method", &id, message)
            } else if recorded.is_empty() {
                let shown = if used.is_empty() {
                    "nothing recorded"
                } else {
                    used
                };
                let message =
                    format!("{label}: {path} is not an input of step {step} (it used {shown})");
                Finding::new("method", &id, message).values(path, used)
            } else if recorded != now {
                let message = format!(
                    "{label}: {path} has changed since step {step} ran with it (#{} then, #{} now); rebuild with 'mpdf build'",
                    short(recorded),
                    short(now)
                );
                Finding::new("method-stale", &id, message).values(now, recorded)
            } else {
                continue;
            }
        };
        gate.report.error(finding.page(&page));
    }
    let mut files: Vec<String> = statements.iter().map(|s| s.path.to_string()).collect();
    files.sort();
    files.dedup();
    Ok(files)
}

/// Check 13: Every metric, cited or not, meets the limits its table declares.
/// Returns how many have limits.
pub fn metric_limits(gate: &mut Gate) -> usize {
    let mut count = 0;
    for (key, metric) in super::entries(&gate.manifest["metrics"]) {
        let (value, limits) = (text(metric, "value"), text(metric, "limits"));
        let source = text(metric, "source");
        if limits.is_empty() {
            continue;
        }
        count += 1;
        for problem in limits::check(value, limits) {
            let finding = match problem {
                Problem::Malformed(limit) => {
                    let message =
                        format!("metric '{key}' ({source}) has a malformed limit '{limit}'");
                    Finding::new("metric-limit", key, message)
                        .values("int, >=N, <=N, [A,B] ...", limit)
                }
                Problem::Broken(limit) => {
                    let message = format!(
                        "metric '{key}' = {value} breaks its limit {limit} (limits: {limits}, from {source})"
                    );
                    Finding::new("metric-limit", key, message).values(limits, value)
                }
            };
            let page = gate.page(key);
            gate.report.error(finding.page(&page));
        }
    }
    count
}

#[derive(Default)]
pub struct Hygiene {
    pub warnings: usize,
    pub unreferenced: usize,
    pub without_alt: usize,
    /// Fonts in the PDF, when they could be listed.
    pub fonts: Option<usize>,
    pub not_embedded: usize,
}

/// Check 14: No Typst warnings; alt text on every image; every figure and table
/// referenced; every font embedded.
pub fn hygiene(gate: &mut Gate, evaluation: &Evaluation) -> Hygiene {
    let mut counts = Hygiene::default();
    let severity = match gate.settings.hygiene.as_str() {
        "off" => return counts,
        "error" => Severity::Error,
        _ => Severity::Warning,
    };
    for (at, message) in evaluation.warnings() {
        counts.warnings += 1;
        let message = format!(
            "Typst warning at {at}: {message} (fix it; warnings are errors in a verified paper)"
        );
        gate.report
            .add(severity, Finding::new("typst-warning", &at, message));
    }

    let referenced: Vec<&str> = list(gate.facts, "refd")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for figure in list(gate.facts, "figs") {
        let (kind, label) = (text(figure, "kind"), text(figure, "label"));
        let (n, page) = (number(figure, "num"), number(figure, "page").to_string());
        let finding = if label.is_empty() {
            let message = format!(
                "{kind} figure {n} on page {page} has no label and is never referenced (label it, e.g. <fig:name>, and refer to it with @fig:name)"
            );
            Finding::new("figure-unreferenced", &format!("{kind} {n}"), message)
        } else if !referenced.contains(&label) {
            let message = format!(
                "{kind} figure {n} <{label}> on page {page} is never referenced in the text (refer to it with @{label})"
            );
            Finding::new("figure-unreferenced", label, message)
        } else {
            continue;
        };
        counts.unreferenced += 1;
        gate.report.add(severity, finding.page(&page));
    }

    for image in list(gate.facts, "noalt") {
        let (source, page) = (text(image, "src"), number(image, "page").to_string());
        let stored = source.strip_prefix('/').unwrap_or(source);
        let key = super::entries(&gate.manifest["artifacts"])
            .into_iter()
            .find(|(_, artifact)| text(artifact, "cas_path") == stored)
            .map(|(key, _)| key.as_str());
        let name = key.map_or(String::new(), |key| format!("'{key}' "));
        let message = format!(
            "image {name}on page {page} has no alt text (pass alt: \"...\" to #verified-fig, describing what the figure shows)"
        );
        counts.without_alt += 1;
        let finding = Finding::new("figure-alt", key.unwrap_or(source), message).page(&page);
        gate.report.add(severity, finding);
    }
    fonts(gate, severity, &mut counts);
    counts
}

fn fonts(gate: &mut Gate, severity: Severity, counts: &mut Hygiene) {
    let pdf = gate.settings.pdf.clone();
    if !pdf.is_file() {
        return;
    }
    let pdf_name = pdf.display();
    let output = Command::new("pdffonts")
        .arg(&pdf)
        .envs(gate.settings.environment.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let Ok(output) = output else {
        let message = format!(
            "pdffonts not found (install poppler-utils); font embedding in {pdf_name} not checked"
        );
        gate.report
            .add(Severity::Note, Finding::new("font-embedding", "", message));
        return;
    };
    let table = if output.status.success() {
        output.stdout
    } else {
        Vec::new()
    };
    let table = String::from_utf8_lossy(&table);
    // Two header lines, then: name (one or more words), type, encoding,
    // embedded, subset, unicode, object and generation.
    let fonts: Vec<Vec<&str>> = table
        .lines()
        .skip(2)
        .map(|line| line.split_whitespace().collect::<Vec<_>>())
        .filter(|words| words.len() >= 6)
        .collect();
    counts.fonts = Some(fonts.len());
    let missing = fonts.iter().filter(|words| words[words.len() - 5] != "yes");
    let mut missing: Vec<&str> = missing.map(|words| words[0]).collect();
    missing.sort();
    missing.dedup();
    counts.not_embedded = missing.len();
    if !missing.is_empty() {
        let names = missing.join(" ");
        let message = format!(
            "{pdf_name}: {} font(s) not embedded: {names} (the PDF will render differently elsewhere)",
            missing.len()
        );
        gate.report
            .add(severity, Finding::new("font-embedding", &names, message));
    }
}
