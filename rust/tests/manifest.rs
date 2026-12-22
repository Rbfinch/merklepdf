//! Compares `prov-pdf manifest` with `bin/emit-manifest`: the file, the table
//! of metrics in the store, the messages, the findings and the exit code.
//! Needs a built project (`make verify`) and the shell version's tools:
//!
//!     cargo test --release --test manifest -- --include-ignored

mod common;

use common::{Answers, Copy, PROGRAM};
use rusqlite::Connection;
use serde_json::{Value, json};

const SHELL: &str = "bin/emit-manifest";
const TABLE: &str = "build/table.tsv";

/// Everything one program produced.
#[derive(Debug, PartialEq)]
struct Outcome {
    code: Option<i32>,
    messages: String,
    manifest: Option<String>,
    metrics: Vec<String>,
    findings: Option<String>,
}

fn run(copy: &Copy, program: &str, args: &[&str]) -> Outcome {
    for old in ["build/case.json", "found/emit-manifest.tsv"] {
        let _ = std::fs::remove_file(copy.path(old));
    }
    let mut command = copy.command(program);
    if program == PROGRAM {
        command.arg("manifest");
    }
    command
        .args(["-o", "build/case.json"])
        .args(args)
        .env("PROV_FINDINGS", "found");
    let output = command.output().unwrap();
    let db = Connection::open(copy.path("provenance.db")).unwrap();
    let mut query = db
        .prepare("SELECT json_array(key, value, hex(artifact_hash), source, unit, description, limits) FROM metrics ORDER BY key")
        .unwrap();
    let metrics = query
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let text = |file: &str| std::fs::read_to_string(copy.path(file)).ok();
    Outcome {
        code: output.status.code(),
        // The shell itself also names an option it does not know.
        messages: String::from_utf8(output.stderr)
            .unwrap()
            .replace("Illegal option -x\n", ""),
        manifest: text("build/case.json"),
        metrics,
        findings: text("found/emit-manifest.tsv"),
    }
}

/// Both do the same. Returns what that was.
#[track_caller]
fn same(copy: &Copy, answers: &Answers, args: &[&str]) -> Outcome {
    let shell = run(copy, SHELL, args);
    let rust = run(copy, PROGRAM, args);
    assert_eq!(
        rust, shell,
        "Rust (left) and shell (right) differ for {args:?}"
    );
    let mask = copy.masked();
    let manifest = shell.manifest.map(|text| mask(&text));
    answers.next(json!({
        "code": shell.code,
        "messages": mask(&shell.messages),
        "manifest": manifest.map(|text| serde_json::from_str::<Value>(&text).unwrap()),
        "metrics": shell.metrics.iter().map(|row| mask(row)).collect::<Vec<_>>(),
        "findings": shell.findings.map(|text| mask(&text)),
    }));
    rust
}

/// Store a metrics table under a key.
fn table(copy: &Copy, path: &str, key: &str, text: &str) {
    copy.write("input.tsv", text);
    copy.run(
        PROGRAM,
        &[
            "put",
            "-r",
            "-o",
            path,
            "-k",
            key,
            "-m",
            "text/tab-separated-values",
            "input.tsv",
        ],
    );
}

#[test]
#[ignore = "needs a built project"]
fn sample_project() {
    let copy = Copy::new("manifest");
    let answers = Answers::open("manifest/manifest");
    let lists = |what: &str| {
        let output = copy.command(PROGRAM).args(["list", what]).output().unwrap();
        String::from_utf8(output.stdout)
            .unwrap()
            .lines()
            .map(String::from)
            .collect::<Vec<_>>()
    };
    let mut args = Vec::new();
    for metrics in lists("metrics") {
        args.extend(["-M".to_string(), metrics]);
    }
    args.extend(lists("published"));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let made = same(&copy, &answers, &args).manifest.unwrap();
    assert_eq!(made, copy.read(common::MANIFEST));
    // Everything with a key; metrics from a table that is not listed; a path twice.
    same(&copy, &answers, &[]);
    same(&copy, &answers, &["-M", args[1]]);
    same(
        &copy,
        &answers,
        &["-M", args[1], "build/fig1.svg", "build/fig1.svg"],
    );
    same(&copy, &answers, &["build/fig1.svg", "--", "build/fig2.svg"]);
    same(&copy, &answers, &["--", "build/fig2.svg"]);
}

#[test]
#[ignore = "needs a built project"]
fn columns_and_odd_characters() {
    let copy = Copy::new("columns");
    let answers = Answers::open("manifest/columns");
    table(
        &copy,
        TABLE,
        "odd it's",
        concat!(
            "# a comment\n\n",
            "plain\t1\n",
            "unit\t2\tkg\n",
            "no-unit\t3\t-\tdescribed\n",
            "all.of_it\t4\tm/s\tit's \"quoted\" \\ back\\n é € 😀 %s $HOME `x`\tint >=0 [0,5]\n",
            "no_limits\t5\t-\t-\t-\n",
            "control\t6\t\u{7f}\u{8}\tform\u{c}feed\n",
            "words\tit's not a number\t\t\n",
            "last\t -7.50 \tkg",
        ),
    );
    for args in [&["-M", TABLE][..], &["-M", TABLE, "build/fig1.svg"]] {
        let made = same(&copy, &answers, args);
        assert_eq!(
            (made.code, made.metrics.len()),
            (Some(0), 8),
            "{}",
            made.messages
        );
    }
}

#[test]
#[ignore = "needs a built project"]
fn mistakes() {
    let copy = Copy::new("mistakes");
    let answers = Answers::open("manifest/mistakes");
    let fails = |args: &[&str], message: &str| {
        let made = same(&copy, &answers, args);
        assert_eq!(made.code, Some(1), "{message}");
        assert!(
            made.messages.contains(message),
            "no {message:?} in {}",
            made.messages
        );
        assert!(made.manifest.is_none());
    };
    for (text, message) in [
        ("a 1\n", "table.tsv:1: expected key<TAB>value"),
        ("# x\na\t\n", "table.tsv:2: metric 'a' has an empty value"),
        ("a b\t1\n", "invalid metric key 'a b'"),
        ("\t1\n", "invalid metric key ''"),
        ("a\t1\na\t2\n", "metric 'a' is defined in both"),
        (
            "a\t1\t-\t-\t>=x int positive\n",
            "metric 'a' has malformed limits: >=x positive",
        ),
    ] {
        table(&copy, TABLE, "table", text);
        fails(&["-M", TABLE], message);
    }
    table(&copy, TABLE, "table", "a\t1\n");
    table(&copy, "build/second.tsv", "second", "a\t2\n");
    fails(
        &["-M", TABLE, "-M", "build/second.tsv"],
        "metric 'a' is defined in both build/table.tsv and build/second.tsv",
    );
    fails(
        &["build/nothing.svg"],
        "published path 'build/nothing.svg' has no keyed ref",
    );
    fails(
        &["-M", "build/nothing.tsv"],
        "metrics table 'build/nothing.tsv' has no keyed ref",
    );
    fails(&["-x"], "usage: emit-manifest");
    table(&copy, "build/second.tsv", "table", "b\t2\n");
    fails(
        &["-M", TABLE, "build/second.tsv"],
        "published by more than one path: table",
    );
    let object = copy.sql_text("SELECT lower(hex(hash)) FROM refs WHERE name = 'build/table.tsv'");
    copy.remove(&format!(".cas/objects/{}/{object}", &object[..2]));
    fails(&["-M", TABLE], "CAS object missing for 'build/table.tsv'");
}
