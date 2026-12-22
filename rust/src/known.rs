//! Known-answer tests for the analysis. The same work as `bin/kat`, whose
//! header describes the tests.
//!
//! Each test runs the project's own steps in a throwaway copy, on a small
//! dataset, and compares what they make with answers that were worked out
//! independently. `kat/oracle.awk` runs in `awk`, so that it shares nothing
//! with the pipeline or with this program.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::json;

use crate::contract::decimal;
use crate::findings::{self, read_fields};
use crate::json;
use crate::manifest::save;

const NAME: &str = "kat";
const ORACLE: &str = "kat/oracle.awk";
/// What every copy holds, when the project has it.
const COPIED: [&str; 9] = [
    "Makefile",
    "prov.toml",
    "toolchain.lock",
    "bin",
    "schema",
    "data",
    "queries",
    "plots",
    "analysis",
];
/// How much of a failed build is shown.
const LAST: usize = 15;

/// What builds the copies.
pub enum Builder {
    /// `make`, or what `MAKE` names, with its own options.
    Make(Vec<String>),
    /// This program, with this many steps at once in all.
    Runner { program: PathBuf, jobs: usize },
}

pub struct Settings {
    pub report: PathBuf,
    /// Folders. Those in `kat/` when there are none.
    pub tests: Vec<String>,
    pub builder: Builder,
    /// The dataset of a test without its own.
    pub data: String,
    /// More to copy, besides [`COPIED`].
    pub copy: Vec<String>,
    /// Variables for every command, besides those of this process.
    pub environment: Vec<(String, OsString)>,
}

/// An answer is wrong or a test could not run, and that has been reported.
#[derive(Debug, PartialEq)]
pub struct Reported;

/// Run from the command line, with the script's options and variables.
/// Returns the exit code.
pub fn main(args: &[String]) -> u8 {
    let dir = findings::directory();
    let out = &mut std::io::stderr();
    let set = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    let mut report = "build/kat.json".to_string();
    let mut rest = args.iter();
    let mut good = true;
    while let Some(word) = rest.as_slice().first() {
        let Some(option) = word.strip_prefix('-').filter(|o| !o.is_empty()) else {
            break;
        };
        rest.next();
        match option.strip_prefix('o') {
            _ if option == "-" => break,
            Some("") => match rest.next() {
                Some(value) => report = value.clone(),
                None => good = false,
            },
            Some(value) => report = value.to_string(),
            None => good = false,
        }
    }
    if !good {
        let usage = "usage: kat [-o REPORT] [KATDIR...]";
        findings::fail(NAME, "build", usage, dir.as_deref(), out);
        return 1;
    }
    let words = |text: String| text.split_whitespace().map(String::from).collect();
    let builder = match set("KAT_RUNNER") {
        Some(program) => Builder::Runner {
            program: program.into(),
            jobs: set("KAT_JOBS").and_then(|n| n.parse().ok()).unwrap_or(2),
        },
        None => Builder::Make(words(set("MAKE").unwrap_or("make".into()))),
    };
    let settings = Settings {
        report: report.into(),
        tests: rest.cloned().collect(),
        builder,
        data: set("KAT_DATA").unwrap_or("data/sample_readings.csv".into()),
        copy: set("KAT_COPY")
            .map(|names| names.lines().map(String::from).collect())
            .unwrap_or_default(),
        environment: Vec::new(),
    };
    u8::from(run(&settings, dir.as_deref(), out).is_err())
}

/// One comparison.
struct Check {
    test: String,
    kind: &'static str,
    key: String,
    expected: String,
    actual: String,
    ok: bool,
}

/// What one test did: its checks, and what to show of a failed build.
type Tested = Result<(Vec<Check>, String), String>;

/// Run the tests and write the report. Problems go to `out`, and the reason
/// for failing also to the findings.
pub fn run(settings: &Settings, dir: Option<&Path>, out: &mut dyn Write) -> Result<(), Reported> {
    let fail = |message: String, out: &mut dyn Write| {
        findings::fail(NAME, "build", &message, dir, out);
        Err(Reported)
    };
    let mut checks = Vec::new();
    for tested in test_all(settings) {
        match tested {
            Ok((made, log)) => {
                let _ = out.write_all(log.as_bytes());
                checks.extend(made);
            }
            Err(message) => return fail(message, out),
        }
    }

    let failures = checks.iter().filter(|check| !check.ok).count();
    let covered: BTreeSet<&str> = checks
        .iter()
        .filter(|check| check.ok && matches!(check.kind, "known" | "oracle"))
        .map(|check| check.key.as_str())
        .collect();
    let rows: Vec<_> = checks
        .iter()
        .map(|c| {
            json!({"test": c.test, "kind": c.kind, "key": c.key, "expected": c.expected,
                   "actual": c.actual, "ok": c.ok})
        })
        .collect();
    let report = json!({"schema": "prov-pdf/kat-v1", "checks": rows, "failures": failures,
                        "covered": covered});
    let name = settings.report.display();
    if let Err(e) = save(&settings.report, &json::pretty(&report)) {
        return fail(format!("could not write {name}: {e}"), out);
    }

    let mut lines = Vec::new();
    let mut counts: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for check in &checks {
        let count = counts.entry(&check.test).or_default();
        count.0 += 1;
        if !check.ok {
            count.1 += 1;
            lines.push(format!(
                "{NAME}: FAIL {}: {} {}: expected {}, got {}\n",
                check.test, check.kind, check.key, check.expected, check.actual
            ));
        }
    }
    for (test, (all, failed)) in counts {
        lines.push(format!("{NAME}: {test}: {all} check(s), {failed} failed\n"));
    }
    lines.sort();
    let _ = out.write_all(lines.concat().as_bytes());
    if failures > 0 {
        let message = format!("{failures} known-answer check(s) failed (report: {name})");
        return fail(message, out);
    }
    let count = checks.len();
    let _ = writeln!(
        out,
        "{NAME}: all {count} known-answer checks passed (report: {name})"
    );
    Ok(())
}

/// Run every test. With this program as the builder several run at once, and
/// share its number of parallel steps. `make` shares its own among its steps.
fn test_all(settings: &Settings) -> Vec<Tested> {
    let mut tests = settings.tests.clone();
    if tests.is_empty() {
        let folders = fs::read_dir("kat").into_iter().flatten().flatten();
        tests = folders
            .filter(|entry| entry.path().is_dir())
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| !name.starts_with('.'))
            .map(|name| format!("kat/{name}"))
            .collect();
        tests.sort();
    }
    if tests.is_empty() {
        // What the shell makes of a pattern that matches nothing.
        tests.push("kat/*".into());
    }
    let (workers, jobs) = match &settings.builder {
        Builder::Make(_) => (1, 1),
        Builder::Runner { jobs, .. } => {
            let workers = tests.len().min((*jobs).max(1));
            (workers, (jobs / workers).max(1))
        }
    };
    let made: Vec<OnceLock<Tested>> = tests.iter().map(|_| OnceLock::new()).collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(test) = tests.get(i) else { break };
                    let _ = made[i].set(test_one(test, jobs, settings));
                }
            });
        }
    });
    made.into_iter()
        .map(|tested| {
            tested
                .into_inner()
                .unwrap_or(Err("a test did not run".into()))
        })
        .collect()
}

/// A folder that is removed with its value.
struct Folder(PathBuf);

impl Folder {
    fn new() -> std::io::Result<Self> {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("prov-kat.{}.{count}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        // It must be ours: this fails when something is there already.
        fs::create_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Copy a file or a folder. Links stay links.
pub(crate) fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    let kind = fs::symlink_metadata(from)?.file_type();
    if kind.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)
    } else if kind.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_all(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

fn text_of(path: &Path) -> Result<String, String> {
    let bytes = fs::read(path).map_err(|e| format!("could not read {}: {e}", path.display()))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The lines of a table that are not blank or comments.
fn rows(text: &str) -> impl Iterator<Item = &str> {
    text.split_terminator('\n').filter(|line| {
        let start = line.trim_start_matches([' ', '\t', '\r', '\u{b}', '\u{c}']);
        !start.is_empty() && !start.starts_with('#')
    })
}

fn test_one(folder: &str, jobs: usize, settings: &Settings) -> Tested {
    let folder = folder.strip_suffix('/').unwrap_or(folder);
    let name = folder.rsplit('/').next().unwrap_or(folder);
    let test = Path::new(folder);
    if !test.is_dir() {
        return Err(format!("no such known-answer test: {folder}"));
    }
    let (known, files) = (test.join("metrics.tsv"), test.join("files"));
    let oracle = Path::new(ORACLE).is_file();
    if !known.is_file() && !files.is_dir() && !oracle {
        return Err(format!(
            "{folder} has nothing to check (metrics.tsv, files/ or {ORACLE})"
        ));
    }

    // A throwaway copy of the project, with its own store and build/.
    let failed = |what: &str| {
        let what = what.to_string();
        move |e: std::io::Error| format!("{name}: could not {what}: {e}")
    };
    let top = std::env::current_dir().map_err(failed("find the project"))?;
    let copy = Folder::new().map_err(failed("make a folder for the copy"))?;
    let copy = &copy.0;
    let more = settings.copy.iter().map(String::as_str);
    for item in COPIED.into_iter().chain(more) {
        if !item.is_empty() && Path::new(item).exists() {
            copy_all(item.as_ref(), &copy.join(item)).map_err(failed(&format!("copy {item}")))?;
        }
    }
    if Path::new(".toolchain").is_dir() {
        std::os::unix::fs::symlink(top.join(".toolchain"), copy.join(".toolchain"))
            .map_err(failed("link .toolchain"))?;
    }
    let own = test.join("data.csv");
    let data = top.join(if own.is_file() {
        &own
    } else {
        Path::new(&settings.data)
    });
    if !data.is_file() {
        return Err(format!("{name}: dataset not found: {}", data.display()));
    }

    // Build the metric tables and the files with known content.
    let listed = run_builder(settings, copy, &data, None)
        .output()
        .map_err(failed("list the metric tables"))?;
    if !listed.status.success() {
        let said = String::from_utf8_lossy(&listed.stderr).into_owned();
        return Err(format!("{name}: could not list the metric tables: {said}"));
    }
    let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
    let metrics: Vec<&str> = listed.split_whitespace().collect();
    let mut wanted = BTreeSet::new();
    files_in(&files, "", &mut wanted);
    let made = wanted.iter().map(|file| format!("build/{file}"));
    let targets: Vec<String> = metrics.iter().map(|m| m.to_string()).chain(made).collect();
    let log = copy.join(".kat.log");
    let to = File::create(&log).map_err(failed("write its log"))?;
    let and = to.try_clone().map_err(failed("write its log"))?;
    let status = run_builder(settings, copy, &data, Some((jobs, &targets)))
        .stdout(to)
        .stderr(and)
        .status()
        .map_err(failed("run its build"))?;
    if !status.success() {
        let log = text_of(&log)?;
        let lines: Vec<&str> = log.split_terminator('\n').collect();
        let last = &lines[lines.len().saturating_sub(LAST)..];
        let shown = last.iter().map(|line| format!("  | {line}\n")).collect();
        let check = Check {
            test: name.into(),
            kind: "pipeline",
            key: "-".into(),
            expected: "succeeds".into(),
            actual: "failed".into(),
            ok: false,
        };
        return Ok((vec![check], shown));
    }

    // Everything the metric tables hold.
    let mut actual: BTreeMap<String, String> = BTreeMap::new();
    for table in metrics {
        for row in rows(&text_of(&copy.join(table))?) {
            let mut fields = row.split('\t');
            let key = fields.next().unwrap_or("").to_string();
            let value = fields.next().unwrap_or("").to_string();
            actual.entry(key).or_insert(value);
        }
    }
    let lookup = |key: &str| actual.get(key).map_or("(missing)", String::as_str);

    let mut checks = Vec::new();
    let mut add = |kind, key: &str, expected: &str, actual: &str, tolerance: &str| {
        let (ok, expected) = compare(expected, actual, tolerance);
        checks.push(Check {
            test: name.into(),
            kind,
            key: key.into(),
            expected,
            actual: actual.into(),
            ok,
        });
    };
    if known.is_file() {
        for row in rows(&text_of(&known)?) {
            let [key, expected, tolerance] = read_fields(row);
            add("known", key, expected, lookup(key), tolerance);
        }
    }
    let mut said = String::new();
    if oracle {
        let output = Command::new("awk")
            .args(["-F,", "-f"])
            .arg(top.join(ORACLE))
            .arg(&data)
            .envs(environment(settings))
            .stdin(Stdio::null())
            .output()
            .map_err(failed("run awk"))?;
        said += &String::from_utf8_lossy(&output.stderr);
        // An oracle that stops, or prints nothing, checks nothing.
        let mut answers = String::from_utf8_lossy(&output.stdout).into_owned();
        let failed = if !output.status.success() {
            answers.clear();
            Some(("succeeds", "failed"))
        } else if answers.is_empty() {
            Some(("answers", "none"))
        } else {
            None
        };
        if let Some((expected, actual)) = failed {
            add("oracle", "-", expected, actual, "");
        }
        let mut answers: Vec<&str> = answers.split_terminator('\n').collect();
        answers.sort();
        for row in answers {
            let [key, expected] = read_fields(row);
            add("oracle", key, expected, lookup(key), "");
        }
    }
    for file in &wanted {
        let expected = text_of(&files.join(file))?;
        let actual = text_of(&copy.join("build").join(file))?;
        let lines = |text: &str| text.split_terminator('\n').count();
        let (want, got) = (lines(&expected), lines(&actual));
        if want != got {
            checks.push(Check {
                test: name.into(),
                kind: "file",
                key: file.clone(),
                expected: format!("{want} lines"),
                actual: format!("{got} lines"),
                ok: false,
            });
            continue;
        }
        let pairs = expected
            .split_terminator('\n')
            .zip(actual.split_terminator('\n'));
        for (i, (expected, actual)) in pairs.enumerate() {
            // Side by side, as `paste` puts them: a row with more or fewer
            // fields than expected does not match.
            let both: Vec<&str> = expected.split('\t').chain(actual.split('\t')).collect();
            let half = both.len() as f64 / 2.0;
            for column in 1..=both.len() / 2 {
                let other = (column as f64 + half) as usize;
                let pair = format!("{}\t{}", both[column - 1], both[other - 1]);
                let [expected, actual] = read_fields(&pair);
                let key = format!("{file}@{}:{column}", i + 1);
                checks.push({
                    let (ok, shown) = compare(expected, actual, "");
                    Check {
                        test: name.into(),
                        kind: "file",
                        key,
                        expected: shown,
                        actual: actual.into(),
                        ok,
                    }
                });
            }
        }
    }
    Ok((checks, said))
}

fn environment(settings: &Settings) -> impl Iterator<Item = (&String, &OsString)> {
    settings
        .environment
        .iter()
        .map(|(name, value)| (name, value))
}

/// The command that builds some targets in a copy, or without any targets the
/// one that lists the metric tables.
fn run_builder(
    settings: &Settings,
    copy: &Path,
    data: &Path,
    build: Option<(usize, &[String])>,
) -> Command {
    let option = |name: &str| {
        let mut option = OsString::from(name);
        option.push(data);
        option
    };
    let mut command;
    match &settings.builder {
        Builder::Make(words) => {
            command = Command::new(words.first().map_or("make", String::as_str));
            command.args(words.iter().skip(1));
            match build {
                Some((_, targets)) => command.args(targets),
                None => command.args(["-s", "print-METRICS"]),
            };
            command.arg(option("DATA="));
        }
        Builder::Runner { program, .. } => {
            command = Command::new(program);
            match build {
                Some((jobs, targets)) => command
                    .args(["build", "-j", &jobs.to_string()])
                    .arg(option("--data="))
                    .args(targets),
                None => command.args(["list", "metrics"]),
            };
        }
    }
    command
        .current_dir(copy)
        .envs(environment(settings))
        .stdin(Stdio::null());
    if matches!(settings.builder, Builder::Make(_)) {
        // Whatever the project's own store is called.
        command.envs([("PROV_DB", "provenance.db"), ("PROV_CAS", ".cas")]);
    }
    command
}

/// The files under a folder, as paths from it.
fn files_in(folder: &Path, start: &str, files: &mut BTreeSet<String>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = format!("{start}{}", entry.file_name().to_string_lossy());
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => files_in(&entry.path(), &format!("{name}/"), files),
            Ok(kind) if kind.is_file() => {
                files.insert(name);
            }
            _ => {}
        }
    }
}

/// `a/b`, with an optional sign.
fn fraction(text: &str) -> Option<f64> {
    let (above, below) = text.split_once('/')?;
    let digits =
        |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    (digits(above.strip_prefix(['-', '+']).unwrap_or(above)) && digits(below))
        .then(|| leading(above) / leading(below))
}

/// The number a text begins with, or 0, as awk reads it.
fn leading(text: &str) -> f64 {
    let text = text.trim_start_matches([' ', '\t']);
    let ends = (1..=text.len()).rev().filter(|&n| text.is_char_boundary(n));
    let mut numbers = ends.map(|n| &text[..n]).filter(|start| decimal(start));
    numbers.next().and_then(|n| n.parse().ok()).unwrap_or(0.0)
}

/// Whether a value is as expected, and what was expected as shown to people.
/// Numbers agree to the precision the actual value is printed with, or within
/// a tolerance. Anything else must be the same text.
fn compare(expected: &str, actual: &str, tolerance: &str) -> (bool, String) {
    let number = |text: &str| decimal(text).then(|| leading(text));
    // An infinite answer would match anything.
    let wanted = number(expected)
        .or_else(|| fraction(expected))
        .filter(|wanted| wanted.is_finite());
    let (Some(wanted), Some(value)) = (wanted, number(actual)) else {
        let spaces = [' ', '\t'];
        let numbers = (
            number(expected.trim_matches(spaces)),
            number(actual.trim_matches(spaces)),
        );
        let same = expected == actual || matches!(numbers, (Some(a), Some(b)) if a == b);
        return (same, expected.to_string());
    };
    let tolerance = if tolerance.is_empty() {
        // Half a unit in the last digit that is printed.
        let decimals = match actual.split_once('.') {
            Some((_, after)) if !after.contains(['e', 'E']) => after.len(),
            _ => 0,
        };
        (0..decimals).fold(0.5, |tolerance, _| tolerance / 10.0)
    } else {
        leading(tolerance)
    };
    let ok = (value - wanted).abs() <= tolerance + 1e-9 * wanted.abs().max(1.0);
    (ok, format!("{expected} (±{})", short(tolerance)))
}

/// A number with six significant digits, as C prints it with `%g`.
fn short(number: f64) -> String {
    if number == 0.0 || !number.is_finite() {
        return number.to_string();
    }
    let trimmed = |text: &str| match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_string(),
        false => text.to_string(),
    };
    let scientific = format!("{number:.5e}");
    let (digits, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    if (-4..6).contains(&exponent) {
        let decimals = usize::try_from(5 - exponent).unwrap_or(0);
        trimmed(&format!("{number:.decimals$}"))
    } else {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trimmed(digits), exponent.abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparisons() {
        for (expected, actual, tolerance, ok, shown) in [
            ("1.234", "1.23", "", true, "1.234 (±0.005)"),
            ("1.236", "1.23", "", false, "1.236 (±0.005)"),
            ("1", "1", "", true, "1 (±0.5)"),
            ("2/3", "0.667", "", true, "2/3 (±0.0005)"),
            ("-1/4", "-0.25", "", true, "-1/4 (±0.005)"),
            ("10", "10.4", "0.5", true, "10 (±0.5)"),
            ("10", "10.6", "0.5\tnote", false, "10 (±0.5)"),
            ("0.00001", "0.00001", "", true, "0.00001 (±5e-06)"),
            ("1e3", "1.0e3", "", true, "1e3 (±0.5)"),
            ("yes", "yes", "", true, "yes"),
            ("yes", "Yes", "", false, "yes"),
            ("1", "(missing)", "", false, "1"),
            ("1/2", "1/2", "", true, "1/2"),
            ("5", " 5.0", "", true, "5"),
            ("1/0", "3", "", false, "1/0"),
        ] {
            let (is, text) = compare(expected, actual, tolerance);
            assert_eq!((is, text.as_str()), (ok, shown), "{expected} {actual}");
        }
    }

    #[test]
    fn like_c() {
        for (number, text) in [
            (0.0, "0"),
            (0.5, "0.5"),
            (0.0001, "0.0001"),
            (0.00005, "5e-05"),
            (123456.0, "123456"),
            (1234567.0, "1.23457e+06"),
            (0.1 + 0.2, "0.3"),
            (999999.9, "1e+06"),
        ] {
            assert_eq!(short(number), text);
        }
    }
}
