//! Takes a snapshot of what the DOI registry says about the paper's
//! references: the metadata of each DOI, and the notices linked to the work,
//! such as retractions and corrections. A DOI that does not resolve is an
//! error, since it may be mistyped or invented. Known DOIs are asked about
//! again only with `-f`; notices can appear long after publication.
//! `MPDF_DOI_RESOLVER` replaces `https://doi.org`.
//!
//! This is the only part that needs the network, and `curl` does the
//! asking, so its settings for proxies and certificates apply.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{Map, Value, json};

use crate::config::Config;
use crate::findings::{self, read_fields};
use crate::json;
use crate::manifest::save;

const NAME: &str = "references";
const USAGE: &str = "usage: references [-f] [REFERENCES.tsv] [SNAPSHOT.json]";
const RESOLVER: &str = "https://doi.org";
const FORMAT: &str = "Accept: application/vnd.citationstyles.csl+json";

/// Run from the command line. Returns the exit code.
pub fn main(args: &[String]) -> u8 {
    let dir = findings::directory();
    let out = &mut std::io::stderr();
    let result = options(args).and_then(|(force, list, snapshot)| {
        let resolver = std::env::var("MPDF_DOI_RESOLVER").unwrap_or_default();
        let resolver = match resolver.as_str() {
            "" => RESOLVER,
            other => other,
        };
        fetch(&list, &snapshot, force, resolver, out)
    });
    match result {
        Ok(()) => 0,
        Err(message) => {
            findings::fail(NAME, "build", &message, dir.as_deref(), out);
            1
        }
    }
}

/// Whether to ask again for what is known, the list and the snapshot. Files
/// that are not given are those of `mpdf.toml`.
fn options(args: &[String]) -> Result<(bool, String, String), String> {
    let (mut force, mut files, mut ended) = (false, Vec::new(), false);
    for arg in args {
        match arg.as_str() {
            _ if ended => files.push(arg.clone()),
            "-f" | "--refresh" => force = true,
            "--" => ended = true,
            arg if arg.starts_with('-') && arg != "-" => return Err(USAGE.into()),
            _ => {
                ended = true;
                files.push(arg.clone());
            }
        }
    }
    let mut files = files.into_iter();
    let (list, snapshot) = (files.next(), files.next());
    let described = || Config::load().ok()?.paper.references;
    let list = list
        .or_else(described)
        .unwrap_or("manuscript/references.tsv".into());
    let snapshot = snapshot.unwrap_or_else(|| snapshot_of(&list));
    Ok((force, list, snapshot))
}

/// The snapshot of a list is next to it.
pub fn snapshot_of(list: &str) -> String {
    let snapshot = Path::new(list).with_extension("json");
    snapshot.to_string_lossy().into_owned()
}

/// Ask for every reference that the snapshot lacks, or with `force` for all,
/// and write the snapshot. Nothing is written when one of them fails.
pub fn fetch(
    list: &str,
    snapshot: &str,
    force: bool,
    resolver: &str,
    out: &mut dyn Write,
) -> Result<(), String> {
    if !Path::new(list).is_file() {
        return Err(format!("no reference list at {list}"));
    }
    let rows = std::fs::read(list).map_err(|e| format!("could not read {list}: {e}"))?;
    let rows = String::from_utf8_lossy(&rows).into_owned();
    let old = std::fs::read_to_string(snapshot).ok();
    let known: Value = old
        .as_ref()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default();
    let mut new = Map::new();
    let (mut fetched, mut kept) = (0, 0);
    for row in rows.split_terminator('\n') {
        let start = row.trim_start_matches([' ', '\t', '\r', '\u{b}', '\u{c}']);
        if start.is_empty() || start.starts_with('#') {
            continue;
        }
        // The first two columns.
        let end = row.match_indices('\t').nth(1).map_or(row.len(), |(i, _)| i);
        let [key, doi] = read_fields(&row[..end]);
        let doi = doi.to_ascii_lowercase();
        if !doi.strip_prefix("10.").is_some_and(|d| d.contains('/')) {
            return Err(format!("{key}: '{doi}' is not a DOI"));
        }
        // Entries without `updates` are from before notices were recorded.
        let entry = known.get(&doi).filter(|e| e.get("updates").is_some());
        if let Some(entry) = entry.filter(|_| !force) {
            new.insert(doi, entry.clone());
            kept += 1;
            continue;
        }
        let entry = ask(key, &doi, resolver, out)?;
        announce(key, &doi, &entry, out);
        new.insert(doi, entry);
        fetched += 1;
    }
    let text = json::pretty(&Value::Object(new));
    if old.as_ref() == Some(&text) {
        let _ = writeln!(out, "{NAME}: {snapshot} unchanged ({kept} kept)");
        return Ok(());
    }
    save(snapshot.as_ref(), &text).map_err(|e| format!("could not write {snapshot}: {e}"))?;
    let _ = writeln!(
        out,
        "{NAME}: wrote {snapshot} ({fetched} fetched, {kept} kept)"
    );
    Ok(())
}

/// What the registry says about one DOI, reduced to what the paper needs.
fn ask(key: &str, doi: &str, resolver: &str, out: &mut dyn Write) -> Result<Value, String> {
    let output = Command::new("curl")
        .args(["-fsSL", "--retry", "2", "-H", FORMAT])
        .arg(format!("{resolver}/{}", encoded(doi)))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => "curl not found in PATH".to_string(),
            _ => format!("could not run curl: {e}"),
        })?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        for line in said.lines() {
            let _ = writeln!(out, "  {line}");
        }
        // Too many requests, or trouble at the registry: that says nothing
        // about the DOI, so nobody should take it for a wrong one.
        let status = said.rsplit_once("returned error: ").map(|(_, rest)| rest);
        let status = status.map(|rest| rest.trim_end().split(' ').next().unwrap_or_default());
        if let Some(status) = status.filter(|s| *s == "429" || s.starts_with('5')) {
            return Err(format!(
                "{key}: {resolver} is busy or has a problem (HTTP {status}), so DOI {doi} could \
                 not be checked. Nothing is wrong with the reference; try again later"
            ));
        }
        return Err(format!(
            "{key}: DOI {doi} did not resolve at {resolver} \
             (mistyped, not registered, or no network access)"
        ));
    }
    let nothing = output.stdout.iter().all(u8::is_ascii_whitespace);
    let entry = if nothing {
        Value::Null
    } else {
        serde_json::from_slice(&output.stdout)
            .ok()
            .and_then(|metadata| reduce(&metadata))
            .ok_or_else(|| format!("{key}: {resolver} returned no CSL-JSON metadata for {doi}"))?
    };
    match entry["doi"].as_str().unwrap_or("") {
        got if got == doi => Ok(entry),
        got => {
            let got = if got.is_empty() { "nothing" } else { got };
            Err(format!(
                "{key}: asked for {doi} but the registry answered for '{got}'"
            ))
        }
    }
}

/// Say what was found, and any notice about the work.
fn announce(key: &str, doi: &str, entry: &Value, out: &mut dyn Write) {
    let or_unknown = |value: Option<&Value>| value.map_or("?".into(), shown);
    let author = &entry["author"][0];
    let author = given(&author["family"]).or(given(&author["literal"]));
    let year = given(&entry["issued"][0]);
    let title = given(&entry["title"]).map_or(String::new(), shown);
    let _ = writeln!(
        out,
        "{NAME}: {key}: {doi}: {} · {} · {title}",
        or_unknown(author),
        or_unknown(year)
    );
    for update in entry["updates"].as_array().into_iter().flatten() {
        let date = update["date"].as_array().map(|parts| {
            let parts: Vec<_> = parts.iter().map(shown).collect();
            format!(" ({})", parts.join("-"))
        });
        let _ = writeln!(
            out,
            "{NAME}: {key}: {doi} has an update notice ({}): {}{}",
            shown(&update["type"]),
            shown(&update["doi"]),
            date.unwrap_or_default()
        );
    }
}

/// A value that says something: `null` and `false` do not.
fn given(value: &Value) -> Option<&Value> {
    (!matches!(value, Value::Null | Value::Bool(false))).then_some(value)
}

/// A value as text, without quotes.
fn shown(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// A DOI in a URL.
fn encoded(doi: &str) -> String {
    let mut text = String::new();
    for byte in doi.bytes() {
        match byte {
            b'/' | b'-' | b'_' | b'.' | b'~' => text.push(byte.into()),
            _ if byte.is_ascii_alphanumeric() => text.push(byte.into()),
            _ => text += &format!("%{byte:02X}"),
        }
    }
    text
}

/// Text without markup, on one line. `None` when it is something else.
fn clean(value: &Value) -> Option<Value> {
    let text = match value {
        Value::Null => return Some(Value::Null),
        Value::String(text) => text,
        _ => return None,
    };
    let mut plain = String::new();
    let mut rest = text.as_str();
    while let Some((before, after)) = rest.split_once('<') {
        plain += before;
        rest = match after.split_once('>') {
            Some((_, after)) => after,
            None => {
                plain.push('<');
                after
            }
        };
    }
    plain += rest;
    let words: Vec<_> = plain.split_whitespace().collect();
    Some(words.join(" ").into())
}

/// The fields a bibliography uses, in a stable shape. `None` when the metadata
/// is not CSL-JSON.
fn reduce(metadata: &Value) -> Option<Value> {
    let field = |name: &str| match metadata {
        Value::Object(fields) => Some(fields.get(name).unwrap_or(&Value::Null)),
        _ => None,
    };
    let one = |name: &str| match field(name)? {
        Value::Array(items) => clean(items.first().unwrap_or(&Value::Null)),
        other => clean(other),
    };
    let text = |name: &str| {
        Some(match field(name)? {
            Value::Null => Value::Null,
            other => shown(other).into(),
        })
    };
    // The items of an array, which may be missing.
    let list = |value: &Value| match value {
        Value::Null | Value::Bool(false) => Some(Vec::new()),
        Value::Array(items) => Some(items.clone()),
        Value::Object(fields) => Some(fields.values().cloned().collect()),
        _ => None,
    };
    // The first of the dates, without empty parts.
    let date = |value: &Value| -> Option<Value> {
        let parts = match value {
            Value::Null => return Some(json!([])),
            Value::Object(fields) => fields.get("date-parts").and_then(given),
            _ => return None,
        };
        let Some(parts) = parts else {
            return Some(json!([]));
        };
        let parts = parts.as_array()?.first()?.as_array()?;
        Some(
            parts
                .iter()
                .filter(|part| !part.is_null())
                .cloned()
                .collect(),
        )
    };

    let mut authors = Vec::new();
    for author in list(field("author")?)? {
        if !author.is_object() && !author.is_null() {
            return None;
        }
        let names = ["family", "given", "literal"].into_iter();
        let names = names.filter_map(|name| Some((name.to_string(), author.get(name)?.clone())));
        authors.push(Value::Object(names.filter(|(_, v)| !v.is_null()).collect()));
    }
    let mut updates = Vec::new();
    for update in list(field("updated-by")?)? {
        if !update.is_object() && !update.is_null() {
            return None;
        }
        let lower = |name: &str, default: &'static str| match given(&update[name]) {
            Some(value) => value.as_str().map(str::to_ascii_lowercase),
            None => Some(default.into()),
        };
        updates.push(without_blanks(json!({
            "type": lower("type", "update")?.replace([' ', '_'], "-"),
            "doi": lower("DOI", "")?,
            "label": update["label"],
            "source": update["source"],
            "date": date(&update["updated"])?,
        })));
    }
    // One notice of each type for each DOI, in order.
    let order = |update: &Value| {
        let text = |name: &str| update.get(name).and_then(Value::as_str).map(String::from);
        (text("doi"), text("type"))
    };
    updates.sort_by_key(order);
    updates.dedup_by_key(|update| order(update));

    let mut entry = without_blanks(json!({
        "doi": field("DOI")?.as_str()?.to_ascii_lowercase(),
        "type": field("type")?,
        "title": one("title")?,
        "author": authors,
        "issued": date(field("issued")?)?,
        "container": one("container-title")?,
        "volume": text("volume")?,
        "issue": text("issue")?,
        "page": text("page")?,
        "publisher": field("publisher")?,
    }));
    entry["updates"] = updates.into();
    Some(entry)
}

/// An object without the fields that are null or empty.
fn without_blanks(value: Value) -> Value {
    let blank = |value: &Value| *value == Value::Null || *value == json!("") || *value == json!([]);
    match value {
        Value::Object(fields) => {
            Value::Object(fields.into_iter().filter(|(_, v)| !blank(v)).collect())
        }
        other => other,
    }
}
