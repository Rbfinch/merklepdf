//! `mpdf manifest`: the file, the table of metrics in the store, the
//! messages, the findings and the exit code are the saved answers (see
//! `common::Answers`), which `bin/manifest` gave. Needs a built project
//! (`mpdf verify`):
//!
//!     cargo test --release --test manifest -- --include-ignored

mod common;

use common::{Answers, Copy, PROGRAM};
use rusqlite::Connection;
use serde_json::{Value, json};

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

fn run(copy: &Copy, args: &[&str]) -> Outcome {
    for old in ["build/case.json", "found/manifest.tsv"] {
        let _ = std::fs::remove_file(copy.path(old));
    }
    let mut command = copy.command(PROGRAM);
    command
        .args(["manifest", "-o", "build/case.json"])
        .args(args)
        .env("MPDF_FINDINGS", "found");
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
        messages: String::from_utf8(output.stderr).unwrap(),
        manifest: text("build/case.json"),
        metrics,
        findings: text("found/manifest.tsv"),
    }
}

/// Compare with the saved answer. Returns what happened.
#[track_caller]
fn same(copy: &Copy, answers: &Answers, args: &[&str]) -> Outcome {
    let made = run(copy, args);
    let names = copy.masked();
    // It depends on the versions of the tools, also when little is published.
    let lineage = made.manifest.as_ref().map(|text| roots(text).1);
    let mask = |text: &str| match &lineage {
        Some(hash) => names(text)
            .replace(hash, "<lineage>")
            .replace(&hash[..12], "<lineage>"),
        None => names(text),
    };
    let manifest = made.manifest.as_ref().map(|text| mask(text));
    answers.next(json!({
        "code": made.code,
        "messages": mask(&made.messages),
        "manifest": manifest.map(|text| serde_json::from_str::<Value>(&text).unwrap()),
        "metrics": made.metrics.iter().map(|row| mask(row)).collect::<Vec<_>>(),
        "findings": made.findings.as_ref().map(|text| mask(text)),
    }));
    made
}

/// The `dag_root` and `lineage_root` of a manifest.
fn roots(manifest: &str) -> (String, String) {
    let manifest: Value = serde_json::from_str(manifest).unwrap();
    let root = |name: &str| manifest[name].as_str().unwrap().to_string();
    (root("dag_root"), root("lineage_root"))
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
    fails(&["-x"], "usage: manifest");
    table(&copy, "build/second.tsv", "table", "b\t2\n");
    fails(
        &["-M", TABLE, "build/second.tsv"],
        "published by more than one path: table",
    );
    let object = copy.sql_text("SELECT lower(hex(hash)) FROM refs WHERE name = 'build/table.tsv'");
    copy.remove(&format!(".cas/objects/{}/{object}", &object[..2]));
    fails(&["-M", TABLE], "CAS object missing for 'build/table.tsv'");
}

/// `lineage_root` covers how the results were made, `dag_root` only what they are.
#[test]
#[ignore = "needs a built project"]
fn lineage() {
    let copy = Copy::new("lineage");
    let put = |args: &[&str]| copy.run(PROGRAM, &[&["put"], args].concat());
    let first = |setting: &str, command: &[&str]| {
        let args = [
            "-o",
            "build/mid",
            "-s",
            "mid",
            "-i",
            "in.txt",
            "-p",
            setting,
        ];
        put(&[&args[..], &["--"], command, &["in.txt"]].concat());
    };
    let published = || {
        put(&[
            "-o",
            "build/end",
            "-k",
            "end",
            "-s",
            "end",
            "-i",
            "build/mid",
            "--",
            "cat",
            "build/mid",
        ]);
        roots(&run(&copy, &["build/end"]).manifest.unwrap())
    };
    copy.write("in.txt", "one\n");
    first("n=1", &["cat"]);
    let start = published();

    // As documented, worked out here from the hashes alone.
    let refs = |column: &str, name: &str| {
        copy.sql_text(&format!(
            "SELECT lower(hex({column})) FROM refs WHERE name = '{name}'"
        ))
    };
    let (mid, end) = (
        refs("action_hash", "build/mid"),
        refs("action_hash", "build/end"),
    );
    let one = blake3::hash(b"one\n").to_hex();
    let mut lines = [
        format!("artifact=end\t{one}\n"),
        format!("step={mid}\n"),
        format!("step={end}\n"),
        format!("out={mid}\tbuild/mid\t{one}\n"),
        format!("out={end}\tbuild/end\t{one}\n"),
    ];
    lines.sort();
    let text = format!("merklepdf-lineage-v1\n{}", lines.concat());
    assert_eq!(start.1, blake3::hash(text.as_bytes()).to_hex().as_str());

    // Another command, or setting, that gives the same result, in a step whose
    // own output is not published.
    for (setting, command) in [("n=1", &["cat", "-u"][..]), ("n=2", &["cat"])] {
        first(setting, command);
        let other = published();
        assert_eq!(other.0, start.0);
        assert_ne!(other.1, start.1);
    }
    // Other data changes both.
    copy.write("in.txt", "two\n");
    first("n=1", &["cat"]);
    let other = published();
    assert!(other.0 != start.0 && other.1 != start.1);
    // Back to the start: what ran in between does not count.
    copy.write("in.txt", "one\n");
    first("n=1", &["cat"]);
    assert_eq!(published(), start);
    // Nor does it matter whether the store is new.
    std::fs::remove_dir_all(copy.path(".cas")).unwrap();
    copy.remove("provenance.db");
    first("n=1", &["cat"]);
    assert_eq!(published(), start);

    // Two steps that make each other's input.
    copy.write("build/a", "one\n");
    put(&[
        "-o", "build/b", "-s", "b", "-i", "build/a", "--", "cat", "build/a",
    ]);
    put(&[
        "-o", "build/a", "-k", "a", "-s", "a", "-i", "build/b", "--", "cat", "build/b",
    ]);
    let made = run(&copy, &["build/a"]);
    assert_eq!(made.code, Some(0), "{}", made.messages);
}

/// `#lineage-root()` prints all of it, and says what to do when there is none.
#[test]
#[ignore = "needs a built project"]
fn lineage_helper() {
    let copy = Copy::new("lineage-helper");
    copy.write(
        "manuscript/small.typ",
        "#import \"mpdf.typ\": lineage-root\n#lineage-root()\n",
    );
    let compile = || {
        let mut typst = copy.command("typst");
        typst.args(["compile", "--root", ".", "--features", "html", "-f", "html"]);
        typst.args(["manuscript/small.typ", "small.html"]);
        let output = typst.output().unwrap();
        (
            output.status.success(),
            String::from_utf8(output.stderr).unwrap(),
        )
    };
    let (worked, said) = compile();
    assert!(worked, "{said}");
    let (_, lineage) = roots(&copy.read(common::MANIFEST));
    assert!(copy.read("small.html").contains(&lineage));
    copy.change(common::MANIFEST, |manifest| {
        manifest.as_object_mut().unwrap().remove("lineage_root");
    });
    let (worked, said) = compile();
    assert!(!worked && said.contains("has no lineage_root"), "{said}");
}
