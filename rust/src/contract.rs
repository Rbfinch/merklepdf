//! Checks a CSV dataset against its contract, before it enters the pipeline.
//! Data that breaks its contract never reaches a step, so no figure or value
//! can come from it.
//!
//! A contract has these lines, with fields separated by spaces or tabs. Blank
//! lines and those that start with '#' are skipped:
//!
//! ```text
//! rows N | rows MIN..MAX          number of data rows (without the header)
//! unique COL [COL...]             no two rows share these values
//! COL TYPE [RANGE | VALUE...]     one line per column, in the header's order
//! ```
//!
//! TYPE is `integer`, `real`, `text` or `date` (YYYY-MM-DD). RANGE is `LO..HI`,
//! with both ends included, and either may be left out. For text, the values
//! listed are the only ones allowed. The header must have exactly these
//! columns, every row as many fields as the header, and no value may be empty.
//!
//! The dataset is loaded into SQLite, in memory. [`Csv`] follows the reader behind the
//! `sqlite3` program's `.import --csv`, so the steps see the same values.

use std::io::Write;
use std::path::Path;

use rusqlite::types::ValueRef;
use rusqlite::{Connection, params_from_iter};

use crate::findings::{self, Finding, read_fields};

const NAME: &str = "check-data";
const CHECK: &str = "data-contract";
/// How many problems are shown, and how many become findings.
const SHOWN: usize = 20;
const KEPT: usize = 100;

/// The dataset must not be used, and the reason has been reported.
#[derive(Debug, PartialEq)]
pub struct Reported;

/// Run from the command line. Returns the exit code.
pub fn main(args: &[String]) -> u8 {
    let dir = findings::directory();
    let out = &mut std::io::stderr();
    let [schema, csv] = args else {
        findings::fail(
            NAME,
            CHECK,
            "usage: check-data SCHEMA CSV",
            dir.as_deref(),
            out,
        );
        return 1;
    };
    u8::from(check(schema, csv, dir.as_deref(), out).is_err())
}

/// Check a dataset. What was found goes to `out`, and problems also to the
/// findings.
pub fn check(
    schema: &str,
    csv: &str,
    dir: Option<&Path>,
    out: &mut dyn Write,
) -> Result<(), Reported> {
    match examine(schema, csv) {
        Ok(Examined::Good { rows, columns }) => {
            let _ = writeln!(
                out,
                "{NAME}: {csv} meets {schema} ({rows} rows, {columns} columns)"
            );
            Ok(())
        }
        Ok(Examined::Header { want, got }) => {
            let message = format!("{csv}: the header is {got}; {schema} expects {want}");
            let _ = writeln!(out, "{NAME}: {message}");
            let finding = Finding {
                check: CHECK,
                key: &format!("{csv}:1"),
                message: &message,
                expected: &want,
                actual: &got,
                ..Default::default()
            };
            findings::report(dir, NAME, &finding);
            Err(Reported)
        }
        Ok(Examined::Problems(problems)) => {
            tell(schema, csv, &problems, dir, out);
            Err(Reported)
        }
        Err(message) => {
            findings::fail(NAME, CHECK, &message, dir, out);
            Err(Reported)
        }
    }
}

enum Examined {
    Good {
        rows: i64,
        columns: usize,
    },
    Header {
        want: String,
        got: String,
    },
    /// Rows of tab-separated text: lines, message, expected, actual.
    Problems(String),
}

fn examine(schema: &str, csv: &str) -> Result<Examined, String> {
    if !Path::new(schema).is_file() {
        return Err(format!("no schema at {schema}"));
    }
    if !Path::new(csv).is_file() {
        return Err(format!("no dataset at {csv}"));
    }
    // A limit of the first version, kept so that a project works in every version.
    if csv.contains('"') {
        return Err(format!(
            "the dataset path may not contain a double quote: {csv}"
        ));
    }
    let text = std::fs::read(schema).map_err(|e| format!("could not read {schema}: {e}"))?;
    let contract = Contract::parse(schema, &String::from_utf8_lossy(&text))?;
    let data = std::fs::read(csv).map_err(|e| format!("could not read {csv}: {e}"))?;
    let unread = |e: String| format!("sqlite3 could not read {csv}: {e}");
    let mut reader = Csv::new(&data);
    let header = reader.header().ok_or(unread("empty file".into()))?;

    let listed = |names: &[String]| {
        let names = names.join("\n");
        names.trim_end_matches('\n').replace('\n', ",")
    };
    let (want, got) = (listed(&contract.columns), listed(&header));
    if want != got {
        return Ok(Examined::Header { want, got });
    }

    let mut db = Connection::open_in_memory().map_err(|e| unread(e.to_string()))?;
    let mut problems = load(&mut db, &header, &mut reader).map_err(|e| unread(e.to_string()))?;
    let broken = |e| format!("sqlite3 failed while checking {csv} against {schema}: {e}");
    for query in &contract.queries {
        ask(&db, query, &mut problems).map_err(broken)?;
    }
    if problems.split('\n').any(|line| !line.is_empty()) {
        return Ok(Examined::Problems(problems));
    }
    let rows = db
        .query_row("SELECT count(*) FROM t", [], |r| r.get(0))
        .map_err(broken)?;
    Ok(Examined::Good {
        rows,
        columns: contract.columns.len(),
    })
}

/// Fill the table `t`. Bad quotes and rows of the wrong length are the first
/// problems.
fn load(db: &mut Connection, header: &[String], reader: &mut Csv) -> rusqlite::Result<String> {
    let columns: Vec<_> = header
        .iter()
        .map(|c| format!("{} TEXT", identifier(c)))
        .collect();
    let filling = db.transaction()?;
    filling.execute(&format!("CREATE TABLE t ({})", columns.join(", ")), [])?;
    let width = header.len();
    let mut problems: String = reader.warnings.drain(..).collect();
    {
        // The values are bytes, which need not be valid UTF-8.
        let places = vec!["CAST(? AS TEXT)"; width].join(", ");
        let mut insert = filling.prepare(&format!("INSERT INTO t VALUES ({places})"))?;
        while let Some(row) = reader.row(width) {
            insert.execute(params_from_iter(row.values))?;
            problems.extend(reader.warnings.drain(..));
            if row.found != width {
                problems += &format!(
                    "{}\thas {} fields; the header has {width}\t{width} fields\t{} fields\n",
                    row.line, row.found, row.found
                );
            }
        }
    }
    filling.commit()?;
    Ok(problems)
}

/// Add the rows of a query as lines of tab-separated text.
fn ask(db: &Connection, query: &str, found: &mut String) -> rusqlite::Result<()> {
    let mut query = db.prepare(query)?;
    let width = query.column_count();
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        for i in 0..width {
            if i > 0 {
                found.push('\t');
            }
            match row.get_ref(i)? {
                ValueRef::Null => {}
                ValueRef::Integer(n) => *found += &n.to_string(),
                ValueRef::Real(x) => *found += &x.to_string(),
                ValueRef::Text(text) | ValueRef::Blob(text) => {
                    *found += &String::from_utf8_lossy(text);
                }
            }
        }
        found.push('\n');
    }
    Ok(())
}

fn tell(schema: &str, csv: &str, problems: &str, dir: Option<&Path>, out: &mut dyn Write) {
    let count = problems.split('\n').filter(|line| !line.is_empty()).count();
    for (i, line) in problems.split_terminator('\n').enumerate() {
        let [place, message, expected, actual] = read_fields(line);
        let (text, key) = match place {
            "-" | "" => (message.to_string(), csv.to_string()),
            _ => match place.split_once(',') {
                Some((first, _)) => (
                    format!("lines {place}: {message}"),
                    format!("{csv}:{first}"),
                ),
                None => (format!("line {place}: {message}"), format!("{csv}:{place}")),
            },
        };
        if i < SHOWN {
            let _ = writeln!(out, "{NAME}: {csv}: {text}");
        }
        if i < KEPT {
            let finding = Finding {
                check: CHECK,
                key: &key,
                message: &format!("{csv}: {text}"),
                expected,
                actual: if actual == "-" { "" } else { actual },
                ..Default::default()
            };
            findings::report(dir, NAME, &finding);
        }
    }
    if count > SHOWN {
        let _ = writeln!(out, "{NAME}: ... and {} more", count - SHOWN);
    }
    let _ = writeln!(
        out,
        "{NAME}: {csv} breaks its contract {schema} ({count} problem(s)); nothing was registered"
    );
}

/// The columns a contract lists, and a query for the rows that break each rule.
struct Contract {
    columns: Vec<String>,
    queries: Vec<String>,
}

/// An SQL string.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// An SQL name.
fn identifier(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn whole(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// A decimal number, with an optional sign and exponent.
pub(crate) fn decimal(text: &str) -> bool {
    let unsigned = |text: &str| text.strip_prefix(['-', '+']).unwrap_or(text).to_string();
    let text = unsigned(text);
    let (number, exponent) = match text.split_once(['e', 'E']) {
        Some((number, exponent)) => (number, Some(unsigned(exponent))),
        None => (text.as_str(), None),
    };
    let (before, after) = number.split_once('.').unwrap_or((number, ""));
    let digits = |text: &str| text.is_empty() || whole(text);
    digits(before)
        && digits(after)
        && !(before.is_empty() && after.is_empty())
        && exponent.is_none_or(|e| whole(&e))
}

/// A day's form, YYYY-MM-DD. Whether the day exists is not checked.
fn day(text: &str) -> bool {
    let form = |(i, b): (usize, u8)| match i {
        4 | 7 => b == b'-',
        _ => b.is_ascii_digit(),
    };
    text.len() == 10 && text.bytes().enumerate().all(form)
}

/// The two sides of LO..HI, either of which can be empty.
fn range(text: &str, form: fn(&str) -> bool) -> Option<(&str, &str)> {
    let (low, high) = text.split_once("..")?;
    [low, high]
        .iter()
        .all(|side| side.is_empty() || form(side))
        .then_some((low, high))
}

/// What is outside a range, in SQL.
fn outside(value: &str, low: &str, high: &str) -> String {
    let mut tests = Vec::new();
    if !low.is_empty() {
        tests.push(format!("{value} < {low}"));
    }
    if !high.is_empty() {
        tests.push(format!("{value} > {high}"));
    }
    tests.join(" OR ")
}

impl Contract {
    fn parse(schema: &str, text: &str) -> Result<Self, String> {
        let mut columns: Vec<String> = Vec::new();
        let mut rows = None;
        let (mut queries, mut unique) = (Vec::new(), Vec::new());
        for (i, line) in text.split('\n').enumerate() {
            let line = line.split('#').next().unwrap_or("");
            let line = line.trim_end_matches([' ', '\t', '\r', '\u{b}', '\u{c}']);
            let words: Vec<&str> = line
                .split([' ', '\t'])
                .filter(|word| !word.is_empty())
                .collect();
            let wrong = |message: String| Err(format!("{schema}:{}: {message}", i + 1));
            match words.as_slice() {
                [] => {}
                ["rows", count] => {
                    rows = Some(match count.split_once("..") {
                        Some(_) => match range(count, whole) {
                            Some((low, high)) => (low.to_string(), high.to_string()),
                            None => return wrong(format!("malformed row range '{count}'")),
                        },
                        None if whole(count) => (count.to_string(), count.to_string()),
                        None => return wrong(format!("malformed row count '{count}'")),
                    });
                }
                ["rows", ..] => return wrong("expected 'rows N' or 'rows MIN..MAX'".into()),
                ["unique"] => return wrong("expected 'unique COL [COL...]'".into()),
                ["unique", names @ ..] => unique.push(duplicates(names)),
                [_] => return wrong("expected 'COL TYPE [RANGE | VALUE...]'".into()),
                [name, kind, rest @ ..] => {
                    if columns.iter().any(|column| column == name) {
                        return wrong(format!("column '{name}' is listed twice"));
                    }
                    columns.push(name.to_string());
                    match column(name, kind, rest) {
                        Ok(checks) => queries.extend(checks),
                        Err(message) => return wrong(message),
                    }
                }
            }
        }
        if columns.is_empty() {
            return Err(format!("{schema} lists no columns"));
        }
        if let Some((low, high)) = rows {
            let want = if low == high {
                low.clone()
            } else {
                format!("{low}..{high}")
            };
            let count = format!(
                "SELECT '-', 'the dataset has ' || n || ' rows; the schema expects {want}', \
                 '{want} rows', n || ' rows' FROM (SELECT count(*) AS n FROM t) WHERE {}",
                outside("n", &low, &high)
            );
            queries.insert(0, count);
        }
        queries.extend(unique);
        Ok(Self { columns, queries })
    }
}

/// Rows that share the values of some columns.
fn duplicates(names: &[&str]) -> String {
    let columns: Vec<_> = names.iter().map(|name| identifier(name)).collect();
    let values: Vec<_> = columns.iter().map(|c| format!("quote({c})")).collect();
    let listed = names.join(", ").replace('\'', "''");
    format!(
        "SELECT group_concat(rowid + 1, ', '), 'duplicate ({listed}) = (' || {} || ')', \
         'unique ({listed})', count(*) || ' rows' FROM t GROUP BY {} HAVING count(*) > 1",
        values.join(" || ', ' || "),
        columns.join(", ")
    )
}

/// The checks of one column. Each gives the line, the message, what was
/// expected and what is there.
fn column(name: &str, kind: &str, rest: &[&str]) -> Result<Vec<String>, String> {
    let c = identifier(name);
    let start = format!("SELECT (rowid + 1), {}", quoted(name));
    let filled = format!("{c} IS NOT NULL AND trim({c}) <> ''");
    let sign = format!("length({c}) - length(ltrim({c}, '+-')) <= 1");
    let (valid, what) = match kind {
        "integer" => (
            format!("(ltrim({c}, '+-') <> '' AND ltrim({c}, '+-') NOT GLOB '*[^0-9]*' AND {sign})"),
            "an integer",
        ),
        "real" => (
            format!(
                "(ltrim({c}, '+-') GLOB '*[0-9]*' AND ltrim({c}, '+-') NOT GLOB '*[^0-9.eE+-]*' \
                 AND {sign} AND length({c}) - length(replace({c}, '.', '')) <= 1)"
            ),
            "a number",
        ),
        "date" => (format!("(date({c}) IS {c})"), "a date (YYYY-MM-DD)"),
        "text" => ("1".into(), ""),
        _ => {
            return Err(format!(
                "unknown type '{kind}' (use integer, real, text or date)"
            ));
        }
    };
    let mut checks = vec![format!(
        "{start} || ' is empty', 'a value', '-' FROM t WHERE {c} IS NULL OR trim({c}) = ''"
    )];
    if kind != "text" {
        checks.push(format!(
            "{start} || ' = ' || quote({c}) || ' is not {what}', '{what}', {c} \
             FROM t WHERE {filled} AND NOT {valid}"
        ));
    }
    if rest.is_empty() {
        return Ok(checks);
    }
    if kind == "text" {
        let values: Vec<_> = rest.iter().map(|value| quoted(value)).collect();
        let shown = rest.join(", ").replace('\'', "''");
        checks.push(format!(
            "{start} || ' = ' || quote({c}) || ' is not one of {shown}', 'one of {shown}', {c} \
             FROM t WHERE {filled} AND {c} NOT IN ({})",
            values.join(", ")
        ));
        return Ok(checks);
    }
    let [limits] = rest else {
        return Err(format!(
            "expected one range LO..HI for {kind} column '{name}'"
        ));
    };
    let date = kind == "date";
    let Some((low, high)) = range(limits, if date { day } else { decimal }) else {
        return Err(format!(
            "malformed range '{limits}' for {kind} column '{name}'"
        ));
    };
    let side = |side: &str| match side {
        "" => String::new(),
        side if date => quoted(side),
        side => side.to_string(),
    };
    let value = if date {
        c.clone()
    } else {
        format!("CAST({c} AS REAL)")
    };
    checks.push(format!(
        "{start} || ' = ' || {c} || ' is outside {limits}', '{limits}', {c} \
         FROM t WHERE {filled} AND {valid} AND ({})",
        outside(&value, &side(low), &side(high))
    ));
    Ok(checks)
}

/// What ended a field.
#[derive(Clone, Copy, PartialEq)]
enum End {
    Comma,
    Line,
    File,
}

struct Row {
    /// The line it starts on.
    line: usize,
    /// As many as the header has. Missing ones are `None`, extra ones are gone.
    values: Vec<Option<Vec<u8>>>,
    found: usize,
}

/// Reads CSV as the `sqlite3` program's `.import --csv` does.
struct Csv<'d> {
    data: &'d [u8],
    at: usize,
    line: usize,
    end: End,
    /// Quotes that are not well formed, as rows of problems. They can take the
    /// rows after them into one value.
    warnings: Vec<String>,
}

impl<'d> Csv<'d> {
    fn new(data: &'d [u8]) -> Self {
        // A byte-order mark is not part of the first field.
        let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        Self {
            data,
            at: 0,
            line: 1,
            end: End::Line,
            warnings: Vec::new(),
        }
    }

    /// The next field, and what ended it. `None` at the end of the file.
    fn field(&mut self) -> Option<Vec<u8>> {
        let Some(&first) = self.data.get(self.at) else {
            self.end = End::File;
            return None;
        };
        let mut field = if first == b'"' {
            self.at += 1;
            self.quoted()
        } else {
            let rest = &self.data[self.at..];
            let length = rest.iter().position(|b| matches!(b, b',' | b'\n'));
            let mut field = &rest[..length.unwrap_or(rest.len())];
            self.at += field.len() + 1;
            self.end = match length.map(|n| rest[n]) {
                Some(b',') => End::Comma,
                Some(_) => End::Line,
                None => End::File,
            };
            if self.end == End::Line {
                self.line += 1;
                field = field.strip_suffix(b"\r").unwrap_or(field);
            }
            field.to_vec()
        };
        // The values are C strings there.
        if let Some(zero) = field.iter().position(|&b| b == 0) {
            field.truncate(zero);
        }
        Some(field)
    }

    /// The rest of a field that began with a quote.
    fn quoted(&mut self) -> Vec<u8> {
        let start = self.line;
        let mut field = Vec::new();
        // The two bytes before this one.
        let (mut before, mut last) = (None, None);
        const QUOTE: Option<u8> = Some(b'"');
        loop {
            let byte = self.data.get(self.at).copied();
            self.at += 1;
            if byte == Some(b'\n') {
                self.line += 1;
            }
            if byte == QUOTE && last == QUOTE {
                // Two quotes stand for one, which is already there.
                last = None;
                continue;
            }
            let end = match byte {
                Some(b',') if last == QUOTE => Some(End::Comma),
                Some(b'\n') if last == QUOTE || (last == Some(b'\r') && before == QUOTE) => {
                    Some(End::Line)
                }
                None if last == QUOTE => Some(End::File),
                _ => None,
            };
            if let Some(end) = end {
                let close = field.iter().rposition(|&b| b == b'"');
                field.truncate(close.unwrap_or(0));
                self.end = end;
                return field;
            }
            if last == QUOTE && byte != Some(b'\r') {
                self.warnings
                    .push(format!("{}\thas a quote inside a quoted value that is not doubled\ttwo quotes\tone quote\n", self.line));
            }
            let Some(byte) = byte else {
                self.warnings.push(format!(
                    "{start}\thas a quote that is never closed\ta closing quote\t-\n"
                ));
                self.end = End::File;
                return field;
            };
            field.push(byte);
            (before, last) = (last, Some(byte));
        }
    }

    /// The names of the columns, renamed as SQLite does when they are missing
    /// or repeated. `None` for an empty file.
    fn header(&mut self) -> Option<Vec<String>> {
        let mut names = Vec::new();
        while let Some(name) = self.field() {
            names.push(match String::from_utf8_lossy(&name) {
                name if name.is_empty() => "?".to_string(),
                name => name.into_owned(),
            });
            if self.end != End::Comma {
                break;
            }
        }
        (!names.is_empty()).then(|| distinct(names))
    }

    /// The next row, for a header of `width` columns.
    fn row(&mut self, width: usize) -> Option<Row> {
        if self.end == End::File {
            return None;
        }
        let line = self.line;
        let mut values = Vec::with_capacity(width);
        let mut found = width;
        for i in 0..width {
            let mut value = self.field();
            if value.is_none() && i == 0 {
                return None;
            }
            // The last field may end with the file.
            if value.is_none() && i + 1 == width {
                value = Some(Vec::new());
            }
            values.push(value);
            if i + 1 < width && self.end != End::Comma {
                found = i + 1;
                values.resize(width, None);
                break;
            }
        }
        while self.end == End::Comma {
            self.field();
            found += 1;
        }
        Some(Row {
            line,
            values,
            found,
        })
    }
}

/// The same table with its rows in one standard order and form: the header
/// first, the rows sorted by the bytes of their values from left to right,
/// quotes only where they are needed and `\n` after every line. Values and
/// repeated rows stay as they are. The result is part of a dataset's identity,
/// so it must never change.
pub fn sort_rows(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.contains(&0) {
        return Err("the file holds a zero byte, so it is not a CSV file".into());
    }
    let mut reader = Csv::new(data);
    let mut header = Vec::new();
    while let Some(name) = reader.field() {
        header.push(name);
        if reader.end != End::Comma {
            break;
        }
    }
    let width = header.len();
    if width == 0 {
        return Err("the file is empty".into());
    }
    let mut rows: Vec<Vec<Vec<u8>>> = Vec::new();
    while let Some(row) = reader.row(width) {
        if row.found != width {
            return Err(format!(
                "line {} has {} fields; the header has {width}",
                row.line, row.found
            ));
        }
        rows.push(
            row.values
                .into_iter()
                .map(Option::unwrap_or_default)
                .collect(),
        );
    }
    if let Some(warning) = reader.warnings.first() {
        let [line, what] = read_fields(warning.trim_end());
        let what = what.split('\t').next().unwrap_or_default();
        return Err(format!("line {line} {what}"));
    }
    rows.sort_unstable();
    let mut text = Vec::with_capacity(data.len());
    for row in std::iter::once(&header).chain(&rows) {
        for (i, value) in row.iter().enumerate() {
            if i > 0 {
                text.push(b',');
            }
            if value
                .iter()
                .any(|b| matches!(b, b',' | b'"' | b'\n' | b'\r'))
            {
                text.push(b'"');
                for &byte in value {
                    if byte == b'"' {
                        text.push(b'"');
                    }
                    text.push(byte);
                }
                text.push(b'"');
            } else {
                text.extend(value);
            }
        }
        text.push(b'\n');
    }
    Ok(text)
}

/// Give repeated names their position as a suffix, with as many zeros before
/// it as it takes to make every name different. Case does not matter.
fn distinct(names: Vec<String>) -> Vec<String> {
    let repeated = |names: &[String], i: usize| {
        let same = |name: &&String| name.eq_ignore_ascii_case(&names[i]);
        names.iter().filter(same).count() > 1
    };
    let all: Vec<usize> = (0..names.len()).filter(|&i| repeated(&names, i)).collect();
    if all.is_empty() {
        return names;
    }
    for zeros in 0.. {
        let mut renamed = names.clone();
        for &i in &all {
            renamed[i] = format!("{}_{}{}", names[i], "0".repeat(zeros), i + 1);
        }
        if (0..renamed.len()).all(|i| !repeated(&renamed, i)) {
            return renamed;
        }
    }
    unreachable!("enough zeros always make the names differ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        for good in ["1", "-1.5", "+.5", "5.", "1e3", "1.5E-10"] {
            assert!(decimal(good), "{good}");
        }
        for bad in ["", ".", "-", "1e", "e3", "1.2.3", "--1", "0x1", "inf", " 1"] {
            assert!(!decimal(bad), "{bad}");
        }
    }

    #[test]
    fn sorted_rows() {
        let sort = |text: &str| sort_rows(text.as_bytes());
        let sorted = "b,a\n1,\"x, y\"\n1,z\n10,\n10,\n2,\"say \"\"hi\"\"\"\n";
        for same in [
            "b,a\n2,\"say \"\"hi\"\"\"\n10,\n1,z\n1,\"x, y\"\n10,\n",
            "\u{feff}b,a\r\n10,\r\n1,\"x, y\"\r\n10,\r\n2,\"say \"\"hi\"\"\"\r\n1,\"z\"",
            sorted,
        ] {
            assert_eq!(sort(same).unwrap(), sorted.as_bytes(), "{same}");
        }
        // One value more or less is another dataset.
        assert_ne!(
            sort("b,a\n1,z\n").unwrap(),
            sort("b,a\n1,z\n1,z\n").unwrap()
        );
        assert_eq!(sort("").unwrap_err(), "the file is empty");
        assert_eq!(
            sort("a,b\n1,2\n3\n").unwrap_err(),
            "line 3 has 1 fields; the header has 2"
        );
        let open = sort("a,b\n1,\"2\n").unwrap_err();
        assert_eq!(open, "line 2 has a quote that is never closed");
    }

    #[test]
    fn rows_of_the_wrong_length() {
        let mut csv = Csv::new(b"\xef\xbb\xbfa,b,a\n1,2,3,4\n\"x\ny\",2\n\n1,2,");
        assert_eq!(csv.header().unwrap(), ["a_1", "b", "a_3"]);
        let mut seen = Vec::new();
        while let Some(row) = csv.row(3) {
            seen.push((row.line, row.found, row.values[1].is_some()));
        }
        assert_eq!(
            seen,
            [(2, 4, true), (3, 2, true), (5, 1, false), (6, 3, true)]
        );
    }
}
