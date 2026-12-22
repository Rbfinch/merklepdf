//! Makes the paper's bibliography from what the DOI registry said about each
//! reference (see `references`), without the network.
//!
//! The list holds one reference a line; blank lines and those that start with
//! '#' are skipped:
//!
//! ```text
//! key<TAB>doi<TAB>first author's family name<TAB>year[<TAB>title fragment]
//! ```
//!
//! Every entry is made from the registry's metadata, never typed by hand. The
//! author, the year and the words of the title are what the writer expects. If
//! the registry says otherwise, the DOI is probably that of another work, and
//! nothing is made. The title is matched ignoring case, punctuation and markup.
//!
//! The result is a Hayagriva bibliography for Typst, written as JSON, which is
//! valid YAML. It holds no time, and its keys are sorted.

use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::findings::{self, Finding};
use crate::json;
use crate::references::snapshot_of;

const NAME: &str = "bibliography";
const CHECK: &str = "reference-list";
/// Recorded with the step. Change it when the output's format changes, so that
/// bibliographies are made again.
pub const FORMAT: &str = "bibliography=1";

/// Run from the command line. Returns the exit code.
pub fn main(args: &[String]) -> u8 {
    let list = args.first().map_or("manuscript/references.tsv", |a| a);
    let snapshot = args.get(1).cloned().unwrap_or_else(|| snapshot_of(list));
    let dir = findings::directory();
    let out = &mut std::io::stderr();
    let message = match make(list, &snapshot) {
        Ok(text) => match std::io::stdout().write_all(text.as_bytes()) {
            Ok(()) => return 0,
            Err(e) => format!("could not write the bibliography: {e}"),
        },
        Err(Refusal::Unreadable(message)) => message,
        Err(Refusal::Wrong(problems)) => {
            for problem in &problems {
                for line in problem.message.split('\n') {
                    let _ = writeln!(out, "{NAME}: {list}: {line}");
                }
                let finding = Finding {
                    check: CHECK,
                    key: &format!("{list}:{}", problem.line),
                    message: &format!("{list}: {}", problem.message),
                    expected: &problem.expected,
                    actual: &problem.actual,
                    ..Default::default()
                };
                findings::report(dir.as_deref(), NAME, &finding);
            }
            return 1;
        }
    };
    findings::fail(NAME, CHECK, &message, dir.as_deref(), out);
    1
}

/// Why there is no bibliography.
#[derive(Debug)]
pub enum Refusal {
    Unreadable(String),
    Wrong(Vec<Problem>),
}

/// A line of the list that does not agree with the registry, or is not valid.
#[derive(Debug)]
pub struct Problem {
    pub line: usize,
    pub message: String,
    pub expected: String,
    pub actual: String,
}

struct Row<'a> {
    line: usize,
    key: &'a str,
    doi: String,
    author: &'a str,
    year: &'a str,
    title: &'a str,
}

impl Row<'_> {
    fn problem(&self, message: String, expected: &str, actual: &str) -> Problem {
        Problem {
            line: self.line,
            message: format!("line {}: {}: {message}", self.line, self.key),
            expected: expected.into(),
            actual: actual.into(),
        }
    }
}

/// The bibliography of a list, as text.
pub fn make(list: &str, snapshot: &str) -> Result<String, Refusal> {
    let stop = |message: String| Err(Refusal::Unreadable(message));
    if !Path::new(list).is_file() {
        return stop(format!("no reference list at {list}"));
    }
    if !Path::new(snapshot).is_file() {
        return stop(format!(
            "no registry snapshot at {snapshot}; run 'prov-pdf references' (needs access to doi.org)"
        ));
    }
    let known = std::fs::read(snapshot).ok();
    let known: Option<Value> = known.and_then(|text| serde_json::from_slice(&text).ok());
    let (Ok(text), Some(known)) = (std::fs::read(list), known) else {
        return stop(format!("could not read {list} / {snapshot}"));
    };
    let text = String::from_utf8_lossy(&text);
    let rows = rows(&text);
    let mut problems: Vec<Problem> = rows.iter().flat_map(|row| check(row, &known)).collect();
    problems.extend(repeated(&rows));
    if !problems.is_empty() {
        return Err(Refusal::Wrong(problems));
    }
    if rows.is_empty() {
        return stop(format!("{list} lists no references"));
    }
    let entries: Map<String, Value> = rows
        .iter()
        .map(|row| (row.key.to_string(), entry(&known[&row.doi])))
        .collect();
    Ok(json::pretty(&Value::Object(entries)))
}

fn rows(text: &str) -> Vec<Row<'_>> {
    let lines = text.split('\n').enumerate();
    lines
        .map(|(i, line)| (i + 1, line.strip_suffix('\r').unwrap_or(line)))
        .filter(|(_, line)| {
            let start = line.trim_start();
            !start.is_empty() && !start.starts_with('#')
        })
        .map(|(line, text)| {
            let mut fields = text.split('\t');
            let mut field = || fields.next().unwrap_or_default();
            Row {
                line,
                key: field(),
                doi: field().to_ascii_lowercase(),
                author: field(),
                year: field(),
                title: field(),
            }
        })
        .collect()
}

/// What is wrong with a line: its form, or else what the registry says.
fn check(row: &Row, known: &Value) -> Vec<Problem> {
    let Row {
        key,
        doi,
        author,
        year,
        title,
        ..
    } = row;
    if !is_key(key) {
        let message = format!("invalid key '{key}'");
        return vec![row.problem(message, "a key of letters, digits and _:.-", key)];
    }
    if !is_doi(doi) {
        return vec![row.problem(format!("'{doi}' is not a DOI"), "10.NNNN/...", doi)];
    }
    let is_year = year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit());
    if author.is_empty() || !is_year {
        let message = "give the expected first author and year (key<TAB>doi<TAB>author<TAB>year)";
        let actual = format!("{author} {year}");
        return vec![row.problem(message.into(), "author and year", &actual)];
    }
    let Some(entry) = known.get(doi).filter(|entry| !entry.is_null()) else {
        let message =
            format!("DOI {doi} is not in the registry snapshot; run 'prov-pdf references'");
        return vec![row.problem(message, "in the snapshot", "missing")];
    };
    let mut problems = Vec::new();
    let first = &entry["author"][0];
    let first = given(&first["family"]).or(given(&first["literal"]));
    let first = first.map(plain).unwrap_or_default();
    if squeezed(&first) != squeezed(author) {
        let message =
            format!("the registry lists '{first}' as first author of {doi}, not '{author}'");
        problems.push(row.problem(message, &first, author));
    }
    let issued = given(&entry["issued"][0]).map(plain);
    if issued.as_deref() != Some(year) {
        let issued = issued.unwrap_or("no year".into());
        let message = format!("the registry gives {issued} for {doi}, not {year}");
        problems.push(row.problem(message, &issued, year));
    }
    let full = given(&entry["title"]).map(plain).unwrap_or_default();
    let has = format!(" {} ", words(&full)).contains(&format!(" {} ", words(title)));
    if !title.is_empty() && !has {
        let message =
            format!("the registry title of {doi} is '{full}', which does not contain '{title}'");
        problems.push(row.problem(message, &full, title));
    }
    problems
}

/// Keys that are on more than one line, in order.
fn repeated(rows: &[Row]) -> Vec<Problem> {
    let mut sorted: Vec<&Row> = rows.iter().collect();
    sorted.sort_by_key(|row| row.key);
    let groups = sorted.chunk_by(|a, b| a.key == b.key);
    let groups = groups.filter(|group| group.len() > 1);
    groups
        .map(|group| {
            let (first, second) = (group[0], group[1]);
            let message = format!(
                "duplicate key '{}' (also on line {})",
                first.key, first.line
            );
            second.problem(message, "a unique key", first.key)
        })
        .collect()
}

fn is_key(key: &str) -> bool {
    key.starts_with(|c: char| c.is_ascii_alphabetic())
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_:.-".contains(&b))
}

fn is_doi(doi: &str) -> bool {
    doi.strip_prefix("10.")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(prefix, rest)| {
            (4..=9).contains(&prefix.len())
                && prefix.bytes().all(|b| b.is_ascii_digit())
                && !rest.is_empty()
                && !rest.contains(char::is_whitespace)
        })
}

/// A value that is there: not absent, null or false.
fn given(value: &Value) -> Option<&Value> {
    (!matches!(value, Value::Null | Value::Bool(false))).then_some(value)
}

fn plain(value: &Value) -> String {
    value.as_str().map_or(value.to_string(), String::from)
}

/// A name without the marks that people leave out or write differently.
fn squeezed(name: &str) -> String {
    let marks = ['-', '\u{2010}', '\u{2011}', '\u{2019}', '\'', '.', ','];
    let name = name.to_ascii_lowercase();
    name.replace(|c: char| c.is_whitespace() || marks.contains(&c), "")
}

/// The words of a title, without markup and punctuation.
fn words(title: &str) -> String {
    let (mut text, mut rest) = (String::new(), title);
    while let Some((before, tag)) = rest.split_once('<') {
        text += before;
        rest = match tag.split_once('>') {
            Some((_, after)) => after,
            None => {
                text += "<";
                tag
            }
        };
    }
    text += rest;
    let text = text.to_ascii_lowercase();
    let words = text.split(|c: char| !c.is_alphanumeric());
    words
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// One entry, from the registry's metadata.
fn entry(work: &Value) -> Value {
    let kind = work["type"].as_str().unwrap_or_default();
    // CSL types, and the Crossref types that doi.org passes on.
    let own = match kind {
        "article-journal"
        | "journal-article"
        | "article-magazine"
        | "article-newspaper"
        | "paper-conference"
        | "proceedings-article"
        | "posted-content" => "article",
        "chapter" | "book-chapter" => "chapter",
        "book" | "monograph" => "book",
        "edited-book" => "anthology",
        "reference-entry" => "entry",
        "report" => "report",
        "thesis" | "dissertation" => "thesis",
        "dataset" | "software" => "repository",
        "webpage" => "web",
        _ => "misc",
    };
    let parent = match kind {
        "paper-conference" | "proceedings-article" => "proceedings",
        "chapter" | "book-chapter" => "book",
        "reference-entry" => "reference",
        "posted-content" | "dataset" => "repository",
        _ => "periodical",
    };
    let mut entry = Map::new();
    entry.insert("type".into(), own.into());
    entry.insert("title".into(), work["title"].clone());
    if let Some(people) = work["author"]
        .as_array()
        .filter(|people| !people.is_empty())
    {
        let name = |person: &Value| match (given(&person["family"]), given(&person["given"])) {
            (Some(family), Some(given)) => format!("{}, {}", plain(family), plain(given)).into(),
            (Some(family), None) => family.clone(),
            (None, _) => person["literal"].clone(),
        };
        entry.insert("author".into(), people.iter().map(name).collect());
    }
    if let Some(date) = work["issued"].as_array() {
        let date: Vec<String> = date
            .iter()
            .map(|part| format!("{:0>2}", plain(part)))
            .collect();
        entry.insert("date".into(), date.join("-").into());
    }
    if let Some(container) = given(&work["container"]) {
        let mut within = Map::new();
        within.insert("type".into(), parent.into());
        within.insert("title".into(), container.clone());
        for part in ["volume", "issue"] {
            if let Some(value) = given(&work[part]) {
                within.insert(part.into(), value.clone());
            }
        }
        entry.insert("parent".into(), Value::Object(within));
    }
    for (from, to) in [("page", "page-range"), ("publisher", "publisher")] {
        if let Some(value) = given(&work[from]) {
            entry.insert(to.into(), value.clone());
        }
    }
    entry.insert("serial-number".into(), json!({"doi": work["doi"]}));
    Value::Object(entry)
}
