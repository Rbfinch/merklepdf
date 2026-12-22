//! Compares `prov-pdf kat` with `bin/kat`: the report, the messages, the
//! findings and the exit code, with either program building the copies. Needs
//! a built project (`make verify`) and the shell version's tools:
//!
//!     cargo test --release --test known -- --include-ignored

mod common;

use common::{Answers, Copy, PROGRAM};
use serde_json::json;

/// Exit code, messages, report and findings.
type Outcome = (Option<i32>, String, String, String);

fn run(copy: &Copy, rust: bool, runner: bool, args: &[&str]) -> Outcome {
    let findings = "found/kat.tsv";
    for old in ["build/case.json", findings] {
        let _ = std::fs::remove_file(copy.path(old));
    }
    let mut command = copy.command(if rust { PROGRAM } else { "bin/kat" });
    if rust {
        command.arg("kat");
    }
    if runner {
        command.envs([
            ("KAT_RUNNER", PROGRAM),
            ("KAT_JOBS", "3"),
            ("KAT_COPY", "manuscript\nno-such"),
        ]);
    }
    let output = command
        .args(["-o", "build/case.json"])
        .args(args)
        .env("PROV_FINDINGS", "found")
        .output()
        .unwrap();
    let text = |file: &str| std::fs::read_to_string(copy.path(file)).unwrap_or_default();
    let messages = String::from_utf8(output.stderr).unwrap();
    // The shell itself names an unknown option. Logs hold times and file names.
    let messages = messages
        .lines()
        .filter(|line| !line.starts_with("  | ") && !line.starts_with("Illegal option"))
        .map(|line| format!("{line}\n"))
        .collect();
    (
        output.status.code(),
        messages,
        text("build/case.json"),
        text(findings),
    )
}

/// Both do the same, whatever builds the copies. Returns what that was.
#[track_caller]
fn same(copy: &Copy, answers: &Answers, args: &[&str]) -> Outcome {
    let runs = std::thread::scope(|scope| {
        // Each version writes its own report, so they take turns; the two
        // builders are compared through one of them.
        let work = scope.spawn(|| {
            [(false, false), (true, false), (true, true)]
                .map(|(rust, runner)| run(copy, rust, runner, args))
        });
        work.join().unwrap()
    });
    let [shell, rust, runner] = runs;
    assert_eq!(rust, shell, "Rust (left) and shell (right): {args:?}");
    assert_eq!(
        runner, shell,
        "built by prov-pdf (left), shell (right): {args:?}"
    );
    let folder = copy.0.display().to_string();
    let report: serde_json::Value = serde_json::from_str(&shell.2).unwrap_or_default();
    answers.next(json!([
        shell.0,
        shell.1.replace(&folder, "FOLDER"),
        report,
        shell.3.replace(&folder, "FOLDER")
    ]));
    rust
}

#[test]
#[ignore = "needs a built project"]
fn sample_project() {
    let copy = Copy::new("known-sample");
    let answers = Answers::open("known/sample");
    let (code, messages, report, _) = same(&copy, &answers, &[]);
    assert_eq!(code, Some(0), "{messages}");
    assert_eq!(report, copy.read("build/kat.json"));
    assert_eq!(
        same(&copy, &answers, &["--", "kat/line/", "kat/sample-data"]).2,
        report
    );
}

#[test]
#[ignore = "needs a built project"]
fn wrong_answers() {
    let copy = Copy::new("known-wrong");
    let answers = Answers::open("known/wrong");
    copy.write(
        "kat/line/metrics.tsv",
        "# x\n\n n\t1\nn_days\t3\nn_days\t4\nn_days\t4\t1\nn_days\t9/3\tnote\nn_days\tthree\n\
         mean\t100/3\t\tx\nslope\t\t0.5\nnothing\t1\nslope_alpha\t1\t1e-9\nmean\t1e9\t1e7\n\
         odd\nit's \"x\"\t$HOME\nn_sensors\t3",
    );
    let line = copy.read("kat/line/files/fig1.tsv");
    let lines: Vec<&str> = line.lines().collect();
    let mut wrong = lines.iter().map(|l| l.to_string()).collect::<Vec<_>>();
    wrong[0] = wrong[0].replacen('\t', "\twrong\t", 1);
    wrong[1] = wrong[1].split('\t').next().unwrap().to_string();
    wrong[2] = wrong[2].replace('\t', "9\t");
    copy.write("kat/line/files/fig1.tsv", &wrong.join("\n"));
    copy.write("kat/line/files/summary_stats.tsv", "one\nline");
    let (code, messages, ..) = same(&copy, &answers, &["kat/line"]);
    assert_eq!(code, Some(1));
    for message in [
        "kat: FAIL line: known n_days: expected 4 (±0.5), got 3",
        "kat: FAIL line: known nothing: expected 1, got (missing)",
        "kat: FAIL line: known n_days: expected three, got 3",
        "kat: FAIL line: file summary_stats.tsv: expected 2 lines, got",
        "kat: FAIL line: file fig1.tsv@3:1:",
        "known-answer check(s) failed (report: build/case.json)",
    ] {
        assert!(messages.contains(message), "no {message:?} in {messages}");
    }
    // Answers that are not finite.
    copy.write(
        "kat/line/metrics.tsv",
        "n_days\t1/0\nn_days\t0/0\t9\nn_days\t1e999\n",
    );
    let messages = same(&copy, &answers, &["kat/line"]).1;
    for answer in ["1/0", "0/0", "1e999"] {
        let message = format!("FAIL line: known n_days: expected {answer}, got 3");
        assert!(messages.contains(&message), "no {message:?} in {messages}");
    }
    // An oracle that stops at once, one that stops half-way, and a silent one.
    let oracle = copy.read("kat/oracle.awk");
    for (text, message) in [
        (
            "BEGIN { exit 3 }",
            "oracle -: expected succeeds, got failed",
        ),
        (
            "BEGIN { print \"n_days\\t14\"; exit 1 }",
            "oracle -: expected succeeds, got failed",
        ),
        ("BEGIN { exit }", "oracle -: expected answers, got none"),
    ] {
        copy.write("kat/oracle.awk", text);
        let (code, messages, ..) = same(&copy, &answers, &["kat/sample-data"]);
        assert_eq!(code, Some(1));
        assert!(messages.contains(message), "no {message:?} in {messages}");
    }
    copy.write("kat/oracle.awk", &oracle);
    // An oracle that disagrees, and none at all.
    copy.edit("kat/oracle.awk", "n_days\\t%d", "n_days\\t1%d");
    let messages = same(&copy, &answers, &["kat/sample-data"]).1;
    assert!(
        messages.contains("FAIL sample-data: oracle n_days: expected 114"),
        "{messages}"
    );
    copy.remove("kat/oracle.awk");
    same(&copy, &answers, &["kat/sample-data"]);
}

#[test]
#[ignore = "needs a built project"]
fn failures() {
    let copy = Copy::new("known-failures");
    let answers = Answers::open("known/failures");
    // The fixture breaks a contract, so its pipeline fails. The other test runs.
    copy.write("kat/line/data.schema", "sensor text\n");
    let (code, messages, report, _) = same(&copy, &answers, &[]);
    assert_eq!(code, Some(1));
    assert!(messages.contains("FAIL line: pipeline -: expected succeeds, got failed"));
    assert!(report.contains("\"kind\": \"known\""));
    copy.remove("kat/line/data.schema");
    copy.write("kat/line/files/nothing.tsv", "x\n");
    assert_eq!(same(&copy, &answers, &["kat/line"]).0, Some(1));

    let fails = |args: &[&str], message: &str| {
        let (code, messages, ..) = same(&copy, &answers, args);
        assert_eq!(code, Some(1));
        assert!(messages.contains(message), "no {message:?} in {messages}");
    };
    fails(&["kat/none"], "error: no such known-answer test: kat/none");
    fails(&["-x"], "error: usage: kat [-o REPORT] [KATDIR...]");
    copy.remove("kat/oracle.awk");
    std::fs::create_dir(copy.path("kat/empty")).unwrap();
    fails(
        &["kat/empty"],
        "kat/empty has nothing to check (metrics.tsv, files/ or kat/oracle.awk)",
    );
    std::fs::rename(
        copy.path("data/sample_readings.csv"),
        copy.path("data/moved.csv"),
    )
    .unwrap();
    let output = |rust| {
        let (code, messages, ..) = run(&copy, rust, false, &["kat/sample-data"]);
        assert_eq!(code, Some(1));
        messages
    };
    let messages = output(true);
    assert!(
        messages.contains("sample-data: dataset not found: /"),
        "{messages}"
    );
    assert_eq!(messages, output(false));
    std::fs::rename(copy.path("kat"), copy.path("moved")).unwrap();
    fails(&[], "no such known-answer test: kat/*");
}
