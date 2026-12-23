//! Writes `build/provenance.json`, which the paper reads its values and
//! figures from.
//!
//! It holds the published artifacts and the metrics read from the published
//! tables. Each artifact names the step that made it and that step's inputs.
//! `dag_root` is the hash of the sorted `key<TAB>hash` lines of all artifacts: it
//! says what the results are. `lineage_root` also covers how they were made. It is
//! the hash of these lines, sorted by byte after the first, for the artifacts and
//! every step behind them:
//!
//! ```text
//! merklepdf-lineage-v1
//! artifact=KEY<TAB>HASH
//! out=ACTION HASH<TAB>PATH<TAB>HASH
//! step=ACTION HASH
//! ```
//!
//! An action hash covers the step's name, command, settings and output paths, and
//! the path and content of each input. `bin/audit` works both roots out on its own.
//!
//! A metrics table has one metric a line. Blank lines and those that start with
//! '#' are skipped, and an empty unit or '-' means none:
//!
//! ```text
//! key<TAB>value[<TAB>unit[<TAB>description[<TAB>limits]]]
//! ```
//!
//! It has no timestamps and its keys are sorted, so it is identical
//! whenever the pipeline's steps and results are.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde_json::{Map, Value, json};

use crate::findings::{self, Finding};
use crate::json;
use crate::limits::{self, Problem};
use crate::store::Store;

const USAGE: &str = "usage: manifest [-o OUT] [-M PATH]... [PATH...]";
const FORMS: &str = ">=N, >N, <=N, <N, [A,B], (A,B)";

/// What to publish.
pub struct Request {
    pub out: PathBuf,
    /// Working paths. Every path with a key when there are none.
    pub published: Vec<String>,
    /// Published tables whose rows are metrics.
    pub metrics: Vec<String>,
}

/// A manifest that is ready to be written.
pub struct Manifest {
    pub text: String,
    pub dag_root: String,
    pub lineage_root: String,
    pub artifacts: usize,
    pub metrics: usize,
}

/// There is no manifest, and the reason has been reported.
#[derive(Debug, PartialEq)]
pub struct Reported;

/// Why there is no manifest.
struct Failure {
    message: String,
    /// The metric at fault: key, message, what is wrong, and the fix.
    metric: Option<[String; 4]>,
}

impl<S: Into<String>> From<S> for Failure {
    fn from(message: S) -> Self {
        Self {
            message: message.into(),
            metric: None,
        }
    }
}

type Result<T> = std::result::Result<T, Failure>;

struct Metric {
    key: String,
    value: String,
    unit: String,
    description: String,
    limits: String,
    /// The hash and the key of the table it was read from.
    hash: String,
    source: String,
}

fn sql(error: rusqlite::Error) -> Failure {
    format!("could not read or write the store: {error}").into()
}

/// Run from the command line. Returns the exit code.
pub fn main(args: &[String], db: &Path, cas: &Path) -> u8 {
    let mut request = Request {
        out: "build/provenance.json".into(),
        published: Vec::new(),
        metrics: Vec::new(),
    };
    let mut rest = args.iter();
    let mut good = true;
    while let Some(word) = rest.as_slice().first() {
        let Some(option) = word.strip_prefix('-').filter(|o| !o.is_empty()) else {
            break;
        };
        rest.next();
        if option == "-" {
            break;
        }
        let value = match &option[option.len().min(1)..] {
            "" => rest.next().cloned(),
            value => Some(value.to_string()),
        };
        match (option.chars().next(), value) {
            (Some('o'), Some(value)) => request.out = value.into(),
            (Some('M'), Some(value)) => request.metrics.push(value),
            _ => good = false,
        }
    }
    request.published = rest.cloned().collect();
    let findings = findings::directory();
    let out = &mut std::io::stderr();
    if !good {
        report(&USAGE.into(), findings.as_deref(), out);
        return 1;
    }
    match Store::open_or_create(db, cas) {
        Ok(mut store) => u8::from(publish(&mut store, &request, findings.as_deref(), out).is_err()),
        Err(message) => {
            report(&message.into(), findings.as_deref(), out);
            1
        }
    }
}

/// Make the manifest and write it. Returns whether the file changed. Problems
/// go to `out` and to the findings.
pub fn publish(
    store: &mut Store,
    request: &Request,
    findings: Option<&Path>,
    out: &mut dyn Write,
) -> std::result::Result<bool, Reported> {
    let made = make(store, request).and_then(|made| {
        let old = std::fs::read(&request.out).unwrap_or_default();
        let name = request.out.display();
        save(&request.out, &made.text).map_err(|e| format!("could not write {name}: {e}"))?;
        Ok((old != made.text.as_bytes(), made))
    });
    match made {
        Ok((changed, made)) => {
            let _ = writeln!(
                out,
                "manifest: wrote {} (dag_root {}, lineage_root {}, {} artifacts, {} metrics)",
                request.out.display(),
                &made.dag_root[..12],
                &made.lineage_root[..12],
                made.artifacts,
                made.metrics
            );
            Ok(changed)
        }
        Err(failure) => {
            report(&failure, findings, out);
            Err(Reported)
        }
    }
}

fn report(failure: &Failure, dir: Option<&Path>, out: &mut dyn Write) {
    let _ = writeln!(out, "manifest: error: {}", failure.message);
    let message = format!("manifest: {}", failure.message);
    let expected = format!("int, {FORMS}");
    let finding = match &failure.metric {
        Some([key, message, actual, hint]) => Finding {
            check: "metric-limit",
            key,
            message,
            expected: &expected,
            actual,
            detail: "",
            hint,
        },
        None => Finding {
            check: "manifest",
            message: &message,
            ..Default::default()
        },
    };
    findings::report(dir, "manifest", &finding);
}

/// Replace a file in one step.
pub fn save(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".tmp.{}", std::process::id()));
    std::fs::write(&temporary, text)?;
    std::fs::rename(temporary, path)
}

fn make(store: &mut Store, request: &Request) -> Result<Manifest> {
    // Metric tables are always published.
    let mut published = request.published.clone();
    if !published.is_empty() {
        let missing = request
            .metrics
            .iter()
            .filter(|path| !request.published.contains(path));
        published.extend(missing.cloned());
    }
    for path in &published {
        let count: i64 = store
            .connection()
            .query_row(
                "SELECT count(*) FROM refs WHERE name = ?1 AND key IS NOT NULL",
                [path],
                |r| r.get(0),
            )
            .map_err(sql)?;
        if count != 1 {
            return Err(format!(
                "published path '{path}' has no keyed ref; build it first (and give it -k)"
            )
            .into());
        }
    }
    let mut metrics = BTreeMap::new();
    for path in &request.metrics {
        read_metrics(store, path, &mut metrics)?;
    }
    let metrics: Vec<Metric> = metrics.into_values().map(|(metric, _)| metric).collect();
    save_metrics(store, &metrics)?;

    let artifacts = artifacts(store, &published)?;
    let of = |source: &str, field: &str| {
        artifacts
            .get(source)
            .map_or("".into(), |a| a[field].clone())
    };
    let values: Map<String, Value> = metrics
        .iter()
        .map(|m| {
            let value = json!({
                "value": m.value, "unit": m.unit, "description": m.description,
                "limits": m.limits, "source": m.source, "hash": m.hash,
                "action_hash": of(&m.source, "action_hash"),
                "dataset_root": of(&m.source, "dataset_root"),
            });
            (m.key.clone(), value)
        })
        .collect();
    let lines: String = artifacts
        .iter()
        .map(|(key, a)| format!("{key}\t{}\n", a["hash"].as_str().unwrap_or_default()))
        .collect();
    let dag_root = store.hash_text(&lines);
    let lineage_root = lineage_root(store, &artifacts)?;
    let counts = (artifacts.len(), values.len());
    let manifest = json!({
        "schema": "merklepdf/manifest-v1",
        "hash_algo": store.algorithm,
        "artifacts": artifacts.into_iter().collect::<Map<_, _>>(),
        "metrics": values,
        "dag_root": dag_root,
        "lineage_root": lineage_root,
    });
    Ok(Manifest {
        text: json::pretty(&manifest),
        dag_root,
        lineage_root,
        artifacts: counts.0,
        metrics: counts.1,
    })
}

/// The hash of the whole history behind the artifacts. Only the current steps and
/// results count: older ones stay in the store, and must not change it. UNION
/// ends a loop.
fn lineage_root(store: &Store, artifacts: &BTreeMap<String, Value>) -> Result<String> {
    let query = "
      WITH RECURSIVE cur(a) AS (
        SELECT unhex(value ->> 'action_hash') FROM json_each(?1) WHERE value ->> 'action_hash' <> ''
        UNION
        SELECT r.action_hash FROM cur
        JOIN edges e ON e.dst = cur.a AND e.kind = 'in'
        JOIN refs r ON r.name = e.label AND r.hash = e.src
        WHERE r.action_hash IS NOT NULL)
      SELECT 'artifact=' || key || char(9) || (value ->> 'hash') AS line FROM json_each(?1)
      UNION
      SELECT 'step=' || lower(hex(a)) FROM cur
      UNION
      SELECT 'out=' || lower(hex(a)) || char(9) || e.label || char(9) || lower(hex(e.dst))
      FROM cur JOIN edges e ON e.src = cur.a AND e.kind = 'out'
      JOIN refs r ON r.action_hash = cur.a AND r.name = e.label AND r.hash = e.dst
      ORDER BY line";
    let artifacts = json!(artifacts).to_string();
    let mut text = String::from("merklepdf-lineage-v1\n");
    for line in rows(store.connection(), query, [artifacts], |r| {
        r.get::<_, String>(0)
    })? {
        text.push_str(&line);
        text.push('\n');
    }
    Ok(store.hash_text(&text))
}

/// Read a table's stored copy, so that the values are exactly the bytes whose
/// hash is published. Each metric is kept with the path of its table.
fn read_metrics(
    store: &Store,
    path: &str,
    metrics: &mut BTreeMap<String, (Metric, String)>,
) -> Result<()> {
    let found: Option<(String, String)> = {
        let query = "SELECT lower(hex(hash)), key FROM refs WHERE name = ?1 AND key IS NOT NULL";
        rows(store.connection(), query, [path], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?
        .pop()
    };
    let (hash, source) = found.ok_or(format!(
        "metrics table '{path}' has no keyed ref; build it first (and give it -k)"
    ))?;
    let object = store.object(&hash);
    if !object.is_file() {
        return Err(format!("CAS object missing for '{path}': {}", object.display()).into());
    }
    let text = std::fs::read(&object).map_err(|e| format!("could not read '{path}': {e}"))?;
    let text = String::from_utf8(text).map_err(|_| format!("'{path}' is not UTF-8 text"))?;
    for (i, line) in text.split('\n').enumerate() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let at = format!("{path}:{}", i + 1);
        let mut fields = line.splitn(5, '\t');
        let key = fields.next().unwrap_or_default();
        let value = fields.next().ok_or(format!(
            "{at}: expected key<TAB>value[<TAB>unit[<TAB>description[<TAB>limits]]], got '{line}'"
        ))?;
        let unit = fields
            .next()
            .filter(|unit| *unit != "-")
            .unwrap_or_default();
        let description = fields.next().unwrap_or_default();
        let limits = fields
            .next()
            .filter(|limits| *limits != "-")
            .unwrap_or_default();

        let malformed: Vec<&str> = limits::check("0", limits)
            .into_iter()
            .filter_map(|problem| match problem {
                Problem::Malformed(limit) => Some(limit),
                Problem::Broken(_) => None,
            })
            .collect();
        if !malformed.is_empty() {
            let malformed = malformed.join(" ");
            let message = format!("{at}: metric '{key}' has malformed limits: {malformed} ");
            return Err(Failure {
                message: format!("{message}(use int, {FORMS})"),
                metric: Some([
                    key.into(),
                    message,
                    malformed,
                    format!(
                        "fix the limits column of the metrics table (or the query) that writes {path}"
                    ),
                ]),
            });
        }
        if value.is_empty() {
            return Err(format!("{at}: metric '{key}' has an empty value").into());
        }
        let allowed = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-');
        if key.is_empty() || !key.bytes().all(allowed) {
            return Err(format!("{at}: invalid metric key '{key}' (use A-Z a-z 0-9 _ . -)").into());
        }
        if let Some((_, other)) = metrics.get(key) {
            return Err(format!("metric '{key}' is defined in both {other} and {path}").into());
        }
        let metric = Metric {
            key: key.into(),
            value: value.into(),
            unit: unit.into(),
            description: description.into(),
            limits: limits.into(),
            hash: hash.clone(),
            source: source.clone(),
        };
        metrics.insert(key.into(), (metric, path.into()));
    }
    Ok(())
}

/// Record the metrics in the store, unless they are there already.
fn save_metrics(store: &mut Store, metrics: &[Metric]) -> Result<()> {
    let wanted: Vec<[&str; 7]> = metrics
        .iter()
        .map(|m| {
            [
                &m.key,
                &m.value,
                &m.hash,
                &m.source,
                &m.unit,
                &m.description,
                &m.limits,
            ]
            .map(String::as_str)
        })
        .collect();
    let query = "SELECT key, value, lower(hex(artifact_hash)), source, coalesce(unit, ''),
                        coalesce(description, ''), coalesce(limits, '') FROM metrics ORDER BY key";
    let present: Vec<Vec<String>> = rows(store.connection(), query, [], |r| {
        (0..7).map(|i| r.get(i)).collect()
    })?;
    if present == wanted {
        return Ok(());
    }
    let tx = store.begin()?;
    tx.execute("DELETE FROM metrics", []).map_err(sql)?;
    for row in wanted {
        tx.prepare_cached(
            "INSERT INTO metrics(key, value, artifact_hash, source, unit, description, limits)
             VALUES (?1, ?2, unhex(?3), ?4, nullif(?5, ''), nullif(?6, ''), nullif(?7, ''))",
        )
        .and_then(|mut insert| insert.execute(row))
        .map_err(sql)?;
    }
    tx.commit().map_err(sql)
}

/// The published artifacts by key, with the step, inputs and datasets of each.
fn artifacts(store: &Store, published: &[String]) -> Result<BTreeMap<String, Value>> {
    let query = "
      SELECT r.key, r.name, lower(hex(r.hash)), coalesce(lower(hex(r.action_hash)), ''),
             a.media_type, a.kind,
             coalesce((SELECT x.step FROM executions x WHERE x.action_hash = r.action_hash), ''),
             coalesce((SELECT group_concat(l, char(10)) FROM (
                         SELECT DISTINCT e.label AS l FROM edges e
                         WHERE e.dst = r.action_hash AND e.kind = 'in' AND e.label <> '' ORDER BY l)), ''),
             coalesce((SELECT group_concat(h, ',') FROM (
                         SELECT DISTINCT lower(hex(v.root)) AS h
                         FROM v_roots v WHERE v.hash = r.hash ORDER BY h)), '')
      FROM refs r JOIN artifacts a ON a.hash = r.hash
      WHERE r.key IS NOT NULL AND (?1 OR r.name = ?2)
      ORDER BY r.key, r.name";
    let mut found: Vec<Vec<String>> = Vec::new();
    let mut find = |all: bool, name: &str| -> Result<()> {
        let query = rows(store.connection(), query, (all, name), |r| {
            (0..9).map(|i| r.get(i)).collect()
        })?;
        found.extend(query);
        Ok(())
    };
    if published.is_empty() {
        find(true, "")?;
    }
    let mut names: Vec<&String> = published.iter().collect();
    names.sort();
    names.dedup();
    for name in names {
        find(false, name)?;
    }

    let mut artifacts = BTreeMap::new();
    let mut twice = std::collections::BTreeSet::new();
    for row in found {
        let [
            key,
            path,
            hash,
            action_hash,
            media_type,
            kind,
            step,
            inputs,
            roots,
        ] = <[String; 9]>::try_from(row).map_err(|_| "unexpected row in the store")?;
        let inputs: Vec<&str> = inputs
            .split('\n')
            .filter(|input| !input.is_empty())
            .collect();
        let value = json!({
            "path": path, "action_hash": action_hash, "media_type": media_type, "kind": kind,
            "dataset_root": roots, "step": step, "inputs": inputs,
            "cas_path": store.object(&hash).to_string_lossy(), "hash": hash,
        });
        if artifacts.insert(key.clone(), value).is_some() {
            twice.insert(key);
        }
    }
    if !twice.is_empty() {
        let keys: Vec<String> = twice.into_iter().collect();
        return Err(format!(
            "logical key(s) published by more than one path: {}",
            keys.join(" ")
        )
        .into());
    }
    Ok(artifacts)
}

fn rows<T>(
    db: &Connection,
    query: &str,
    args: impl rusqlite::Params,
    read: impl FnMut(&rusqlite::Row) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    let mut query = db.prepare_cached(query).map_err(sql)?;
    let rows = query.query_map(args, read).map_err(sql)?;
    rows.collect::<rusqlite::Result<_>>().map_err(sql)
}
