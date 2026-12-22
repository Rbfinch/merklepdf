//! Compares `prov-pdf gate` with `bin/verify-manuscript`.
//!
//! Each case breaks a copy of the project in one way. Both gates must then
//! write the same report, the same messages and the same lock file, and give
//! the same exit code. Together the cases must trigger every check there is.
//! They need a built project (`make verify`) and the shell version's tools, so
//! they are ignored by default:
//!
//!     cargo test --release --test gate -- --include-ignored
//!
//! GATE_CASE=words runs only the cases whose name contains the words.

mod common;

use std::collections::BTreeSet;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use common::{Answers, Copy, MANIFEST, PAPER, PROGRAM, project};
use prov_pdf::gate::{evaluation, report};
use serde_json::{Value, json};

const SHELL: &str = "bin/verify-manuscript";
const LOCK: &str = "manuscript/paper.lock";
const SNAPSHOT: &str = "manuscript/references.json";

/// One way to break the project: its name, the checks that must report
/// something, the settings, and the change.
struct Case {
    name: &'static str,
    expect: &'static str,
    settings: &'static str,
    change: fn(&Copy),
}

macro_rules! cases {
    ($($name:literal [$expect:literal] $settings:literal $change:expr;)*) => {
        &[$(Case { name: $name, expect: $expect, settings: $settings, change: $change }),*]
    };
}

fn insert(copy: &Copy, text: &str) {
    copy.edit(PAPER, "= Data\n", &format!("{text}\n\n= Data\n"));
}

/// Give the second figure a dataset of its own.
fn second_dataset(copy: &Copy) {
    copy.sql("INSERT INTO artifacts VALUES (zeroblob(32), 1, 'text/csv', 'dataset')");
    copy.sql(
        "UPDATE edges SET src = zeroblob(32) WHERE kind = 'in' AND label = 'build/data.csv'
         AND dst IN (SELECT action_hash FROM executions WHERE step = 'plot:fig2')",
    );
}

/// Add a notice to the registry's record of one cited work.
fn notice(copy: &Copy, kind: &str, date: Value) {
    let references = copy.json("build/references.yml");
    let doi = references["sandve2013"]["serial-number"]["doi"]
        .as_str()
        .unwrap()
        .to_string();
    copy.change(SNAPSHOT, |all| {
        let update = json!({"type": kind, "doi": "10.5555/notice", "date": date});
        all[doi]["updates"] = json!([update]);
    });
}

fn metric(copy: &Copy, key: &str, field: &str, value: &str) {
    copy.change(MANIFEST, |m| m["metrics"][key][field] = value.into());
}

/// Leave a finding of the build: severity, check, key and message.
fn left(copy: &Copy, file: &str, finding: [&str; 4]) {
    let [severity, check, key, message] = finding;
    let line =
        format!("{severity}\t{check}\t{key}\t\t{message}\twanted\tgot\tone\u{1e}two\u{1e}\t\n");
    copy.write(&format!("build/findings/{file}.tsv"), &line);
}

fn same(_: &Copy) {}

/// Do not evaluate the paper again after the change.
const KEEP: fn(&Copy) = |c| c.write("build/keep-facts", "");

const TYPO: fn(&Copy) = |c| c.edit(PAPER, "#metric(\"slope_beta\")", "#metric(\"slope_bata\")");
const FALSE_CLAIM: fn(&Copy) = |c| {
    c.edit(
        PAPER,
        "#claim(\"slope_gamma > slope_alpha",
        "#claim(\"slope_gamma < slope_alpha",
    )
};
const NO_ALT: fn(&Copy) = |c| {
    c.edit(
        PAPER,
        "alt: \"Box plots of all readings for sensors alpha, beta and gamma.\",",
        "",
    )
};
const EXTRA: fn(&Copy) = |c| {
    c.write(
        "manuscript/extra.yml",
        "nodoi:\n  type: Misc\n  title: A report\n  author: Someone\n  date: 2020\n",
    );
    c.edit(
        PAPER,
        "#verified-bibliography()",
        "#verified-bibliography(extra: \"/manuscript/extra.yml\")",
    );
    insert(c, "See @nodoi.");
};
const COVERAGE: fn(&Copy) = |c| {
    c.change("build/kat.json", |k| k["covered"] = json!(["slope", "sd"]));
};
const KAT_FAILED: fn(&Copy) = |c| {
    c.change("build/kat.json", |k| {
        k["failures"] = json!(2);
        k["checks"] = json!([
            {"test": "tiny", "kind": "metric", "key": "mean", "expected": "1.5", "actual": "1.6", "ok": false},
            {"test": "tiny", "kind": "file", "key": "fig1.tsv", "expected": "a", "actual": "b", "ok": false},
            {"test": "tiny", "kind": "metric", "key": "sd", "expected": "1", "actual": "1", "ok": true},
        ]);
    });
};
const LOCK_CHANGED: fn(&Copy) = |c| {
    let text: Vec<String> = c
        .read(LOCK)
        .lines()
        .filter(|l| !l.starts_with("metric\tsd\t"))
        .map(|l| {
            if l.starts_with("metric\tmean\t") {
                "metric\tmean\t1 kg".into()
            } else {
                l.into()
            }
        })
        .collect();
    c.write(
        LOCK,
        &(text.join("\n") + "\nliteral\tgone\t1\nreference\tsandve1999\tunverified\n"),
    );
};
const HYGIENE: fn(&Copy) = |c| {
    NO_ALT(c);
    insert(
        c,
        "#figure([words], caption: [Unused.], kind: table) <tab:unused>\n\n#figure([words], caption: [None.], kind: table)\n\n#text(font: \"No Such Font\")[Words.]",
    );
};
const LINT: fn(&Copy) = |c| {
    insert(
        c,
        "A typed 14.79 and 14.79 again. It took twelve weeks. Beta was higher than alpha. See data/sample_readings.csv for more.",
    )
};

#[rustfmt::skip]
const CASES: &[Case] = cases! {
    "clean" [""] "" same;
    "paper with another name" ["lock"] "" |c| std::fs::rename(c.path(PAPER), c.path("manuscript/other.typ")).unwrap();

    // Compile errors
    "unknown metric" ["compile"] "" TYPO;
    "unknown metric, nothing close" ["compile"] "" |c| c.edit(PAPER, "#metric(\"slope_beta\")", "#metric(\"temperature_of_the_room\")");
    "unknown artifact" ["compile"] "" |c| c.edit(PAPER, "  \"fig2\",", "  \"fig3\",");
    "unknown reference" ["compile"] "" |c| c.edit(PAPER, "@wilkinson2016", "@wilkinson2061");
    "unknown label" ["compile"] "" |c| c.edit(PAPER, "@fig:spread shows", "@fig:spraed shows");
    "unknown label with an extra file" ["compile"] "" |c| { EXTRA(c); insert(c, "See @nodio.") };
    "wrong unit" ["compile"] "" |c| c.edit(PAPER, "#metric(\"mean\", unit: \"a.u.\")", "#metric(\"mean\", unit: \"kg\")");
    "syntax error" ["compile"] "" |c| c.edit(PAPER, "= Results\n", "= Results\n\n#metric(\"mean\"\n");
    "claim without a metric" ["compile"] "" |c| insert(c, "#claim(\"1 > 0\")[Fine].");
    "paper not found" ["compile"] "" |c| c.remove(PAPER);
    "warning and error" ["compile"] "" |c| { HYGIENE(c); TYPO(c) };

    // 1 to 6: citations
    "malformed hash" ["artifact lock"] "" |c| c.edit("build/facts.json", c.json(MANIFEST)["artifacts"]["fig2"]["hash"].as_str().unwrap(), "not-a-hash");
    "artifact not in the store" ["artifact"] "" |c| c.sql("DELETE FROM artifacts WHERE hash = (SELECT hash FROM refs WHERE name = 'build/fig2.svg')");
    "failed step" ["execution method"] "" |c| c.sql("UPDATE executions SET exit_code = 3 WHERE step = 'query:fig1_summary'");
    "two failed steps" ["execution method"] "" |c| c.sql("UPDATE executions SET exit_code = 2 WHERE step IN ('query:fig1_summary', 'plot:fig1')");
    "stale citation" ["stale"] "" |c| c.sql("UPDATE refs SET hash = (SELECT hash FROM refs WHERE name = 'build/fig2.svg') WHERE name = 'build/summary_stats.tsv'");
    "path without a ref" ["stale"] "" |c| c.sql("DELETE FROM refs WHERE name = 'build/fig2.svg'");
    "not published" ["stale"] "" |c| { c.change(MANIFEST, |m| { m["artifacts"].as_object_mut().unwrap().remove("fig2"); }); KEEP(c) };
    "altered object" ["integrity"] "" |c| { let o = c.object("summary_stats"); let t = c.read(&o); c.remove(&o); c.write(&o, &t.replacen('1', "2", 1)); };
    "missing object" ["integrity"] "" |c| c.remove(&c.object("sensor_stats"));
    "wrong dataset claimed" ["dataset-root"] "" |c| { let root = c.json(MANIFEST)["artifacts"]["fig1"]["dataset_root"].as_str().unwrap().to_string(); c.edit("build/facts.json", &format!("\"dataset_root\":\"{root}\""), "\"dataset_root\":\"other\""); };
    "no dataset" ["dataset-root"] "" |c| c.sql("UPDATE artifacts SET kind = 'derived' WHERE kind = 'dataset'");
    "mixed datasets" ["dataset-root"] "" second_dataset;
    "dataset not in the allowed list" ["dataset-root"] "" |c| { second_dataset(c); insert(c, "#allow-datasets(\"dataset\")") };
    "allowed dataset" [""] "" |c| insert(c, "#allow-datasets(\"dataset\")");
    "unknown allowed dataset" ["allow-datasets dataset-root"] "" |c| insert(c, "#allow-datasets(\"datset\")");
    "unknown allowed dataset, nothing close" ["allow-datasets dataset-root"] "" |c| insert(c, "#allow-datasets(\"zzzzzzzzzz\")");
    "ambiguous dataset key" ["allow-datasets dataset-root"] "" |c| {
        insert(c, "#allow-datasets(\"dataset\")");
        c.sql("INSERT INTO artifacts VALUES (zeroblob(32), 1, 'text/csv', 'dataset')");
        c.sql("INSERT INTO refs(name, hash, key) VALUES ('build/other.csv', zeroblob(32), 'dataset')");
    };
    "figure without a marker" ["figure-marker figure-alt"] "" |c| insert(c, "#figure(image(\"/build/fig1.svg\"), caption: [A copy.]) <fig:copy>\n\nSee @fig:copy.");

    // 7 and 8: claims and lint
    "false claim" ["claim lock"] "" FALSE_CLAIM;
    "all lint" ["lint-number lint-number-word lint-comparison lint-path"] "" LINT;
    "all lint, warn" ["lint-number lint-number-word lint-comparison lint-path"] "PROV_LINT=warn" LINT;
    "all lint, off" [""] "PROV_LINT=off" LINT;
    "lint not active" ["lint-inactive"] "" |c| c.change("build/facts.json", |f| f["lint"] = json!(0));
    "lint not active, warn" ["lint-inactive"] "PROV_LINT=warn" |c| c.change("build/facts.json", |f| f["lint"] = json!(0));
    "lint not active, off" [""] "PROV_LINT=off" |c| c.change("build/facts.json", |f| f["lint"] = json!(0));

    // 9: references
    "plain bibliography" ["bibliography"] "" |c| c.change("build/facts.json", |f| f["bibs"] = json!(3));
    "unverified reference" ["reference-unverified lock"] "" EXTRA;
    "unverified reference, error" ["reference-unverified lock"] "PROV_UNVERIFIED_REFS=error" EXTRA;
    "retracted" ["reference-retracted lock"] "" |c| notice(c, "retraction", json!([2020, 6, 1]));
    "retracted, warn" ["reference-retracted lock"] "PROV_RETRACTED=warn" |c| notice(c, "retraction", json!([2020, 6, 1]));
    "withdrawn, no date" ["reference-retracted lock"] "" |c| notice(c, "withdrawal", json!([]));
    "partly retracted" ["reference-retracted lock"] "" |c| notice(c, "partial-retraction", json!(["2020"]));
    "expression of concern" ["reference-concern"] "" |c| notice(c, "expression-of-concern", json!([2021]));
    "correction" ["reference-updated"] "" |c| notice(c, "correction", json!([2021, 2]));
    "no snapshot" [""] "PROV_REFS_SNAP=nowhere.json" same;
    "never cited" ["reference-unused lock"] "" |c| c.edit(PAPER, "reproducible computational work @sandve2013,", "reproducible computational work,");
    "never cited, full list" ["lock"] "" |c| {
        c.edit(PAPER, "reproducible computational work @sandve2013,", "reproducible computational work,");
        c.edit(PAPER, "#verified-bibliography()", "#verified-bibliography(full: true)");
    };
    "nothing cited" ["lock"] "" |c| c.change("build/facts.json", |f| { f["cited"] = json!([]); f["citepages"] = json!([]); });

    // 10: known answers
    "known answers failed" ["kat"] "" KAT_FAILED;
    "known answers failed, off" [""] "PROV_KAT=off" KAT_FAILED;
    "known answers failed, no list" ["kat"] "" |c| c.change("build/kat.json", |k| { k["failures"] = json!(1); k["checks"] = json!([]); });
    "no known-answer report" ["kat-report"] "" |c| c.remove("build/kat.json");
    "no known-answer report, error" ["kat-report"] "PROV_KAT=error" |c| c.remove("build/kat.json");
    "known-answer report elsewhere" [""] "KAT_REPORT=elsewhere.json" |c| std::fs::rename(c.path("build/kat.json"), c.path("elsewhere.json")).unwrap();
    "not covered" ["kat-coverage"] "" COVERAGE;
    "not covered, error" ["kat-coverage"] "PROV_KAT=error" COVERAGE;

    // 11: the lock
    "no lock" ["lock"] "" |c| c.remove(LOCK);
    "no lock, required" ["lock"] "PROV_LOCK=require" |c| c.remove(LOCK);
    "no lock, warn" ["lock"] "PROV_LOCK=warn" |c| c.remove(LOCK);
    "no lock, off" [""] "PROV_LOCK=off" |c| c.remove(LOCK);
    "no lock, update" [""] "PROV_LOCK=update" |c| c.remove(LOCK);
    "lock required and present" [""] "PROV_LOCK=require" same;
    "lock elsewhere" ["lock"] "PROV_LOCK_FILE=elsewhere.lock" same;
    "lock elsewhere, update" [""] "PROV_LOCK=update PROV_LOCK_FILE=elsewhere.lock" same;
    "lock changed, added and removed" ["lock"] "" LOCK_CHANGED;
    "lock changed, warn" ["lock"] "PROV_LOCK=warn" LOCK_CHANGED;
    "lock changed, update" [""] "PROV_LOCK=update" LOCK_CHANGED;
    "lock up to date, update" [""] "PROV_LOCK=update" same;
    "update with a problem" ["claim"] "PROV_LOCK=update" |c| { FALSE_CLAIM(c); LOCK_CHANGED(c) };

    // 12: Methods
    "file not found" ["method lock"] "" |c| std::fs::remove_file(c.path("plots/fig2.gp")).unwrap();
    "script the step did not use" ["method lock"] "" |c| c.change("build/facts.json", |f| for m in f["methods"].as_array_mut().unwrap() { if m["key"] == "fig2" { m["path"] = json!("plots/fig1.gp"); } });
    "script changed" ["method-stale lock"] "" |c| c.edit("plots/fig2.gp", "\n", "\n# changed\n");
    "source changed" ["method lock"] "" |c| { let f = "data/sample_readings.csv"; let t = c.read(f); c.write(f, &(t + "\n")) };
    "source not upstream" ["method lock"] "" |c| insert(c, "See #source(\"toolchain.lock\").");
    "statement about a dataset" ["compile"] "" |c| insert(c, "See #computed-by(\"dataset\", \"Makefile\").");
    "no producing step" ["method"] "" |c| c.change("build/facts.json", |f| for m in f["methods"].as_array_mut().unwrap() { if m["key"] == "fig2" { m["action_hash"] = Value::Null; m["step"] = Value::Null; } });
    "step never succeeded" ["method execution"] "" |c| c.sql("UPDATE executions SET exit_code = 1 WHERE step = 'plot:fig2'");
    "step without inputs" ["method dataset-root"] "" |c| c.sql("DELETE FROM edges WHERE kind = 'in' AND dst IN (SELECT action_hash FROM executions WHERE step = 'plot:fig2')");

    // 13: limits, and descriptions
    "limits broken and malformed" ["metric-limit"] "" |c| { metric(c, "mean", "limits", "int <0 [0,1] (,5)"); metric(c, "sd", "limits", "nonsense >=0"); };
    "no description" ["metric-description"] "" |c| metric(c, "mean", "description", "");

    // 14: hygiene
    "no alt text" ["figure-alt"] "" NO_ALT;
    "all hygiene" ["figure-alt figure-unreferenced typst-warning"] "" HYGIENE;
    "all hygiene, warn" ["figure-alt figure-unreferenced typst-warning"] "PROV_HYGIENE=warn" HYGIENE;
    "all hygiene, off" [""] "PROV_HYGIENE=off" HYGIENE;
    "font not embedded" ["font-embedding"] "PROV_PDF=unembedded.pdf" |c| { std::fs::copy(project().join("tests/fixtures/unembedded.pdf"), c.path("unembedded.pdf")).unwrap(); };
    "font not embedded, warn" ["font-embedding"] "PROV_PDF=unembedded.pdf PROV_HYGIENE=warn" |c| { std::fs::copy(project().join("tests/fixtures/unembedded.pdf"), c.path("unembedded.pdf")).unwrap(); };
    "no PDF" [""] "PROV_PDF=nowhere.pdf" same;
    "damaged PDF" [""] "PROV_PDF=Makefile" same;

    // Set-up and the build's findings
    "no store" ["setup"] "" |c| c.remove("provenance.db");
    "no manifest" ["setup"] "" |c| c.remove(MANIFEST);
    "manifest elsewhere" [""] "MANIFEST=elsewhere.json" |c| { std::fs::copy(c.path(MANIFEST), c.path("elsewhere.json")).unwrap(); };
    "store elsewhere" [""] "PROV_DB=other.db" |c| std::fs::rename(c.path("provenance.db"), c.path("other.db")).unwrap();
    "no citations" ["setup"] "" |c| c.change("build/facts.json", |f| f["refs"] = json!([]));
    "build findings" ["data-contract reference-list manifest"] "" |c| {
        left(c, "a", ["error", "data-contract", "data.csv:3", "bad value"]);
        left(c, "b", ["warning", "reference-list", "references.tsv:2", "odd title"]);
        left(c, "c", ["note", "manifest", "", "a remark"]);
    };
    "failed build with findings" ["step"] "BUILD_LOG" |c| left(c, "cas-put", ["error", "step", "query:x", "step 'query:x' failed"]);
    "failed build without findings" ["build"] "BUILD_LOG" |c| {
        let lines: Vec<String> = (1..=60).map(|n| format!("line {n} of the build")).collect();
        c.write("build/build.log", &(lines.join("\n") + "\n"));
    };
    "failed paper step, compile error" ["compile"] "BUILD_LOG" |c| { TYPO(c); left(c, "cas-put", ["error", "step", "typst:paper", "failed"]) };
    "failed paper step and another" ["step data-contract"] "BUILD_LOG" |c| {
        left(c, "cas-put", ["error", "step", "typst:paper", "paper failed"]);
        left(c, "check-data", ["error", "data-contract", "data.csv:3", "bad value"]);
    };
    "failed paper step, paper evaluates" ["step"] "BUILD_LOG" |c| left(c, "cas-put", ["error", "step", "typst:html", "export failed"]);
    "many problems" ["claim lint-number lint-number-word lint-comparison lint-path lock kat kat-coverage figure-alt figure-unreferenced typst-warning execution method metric-limit reference-retracted"] "" |c| {
        FALSE_CLAIM(c); LINT(c); HYGIENE(c); KAT_FAILED(c); COVERAGE(c); LOCK_CHANGED(c);
        notice(c, "retraction", json!([2020]));
        metric(c, "mean", "limits", "<0");
        c.sql("UPDATE executions SET exit_code = 3 WHERE step = 'query:fig1_summary'");
    };

    "odd characters" ["stale lint-number lint-path lock claim metric-limit"] "" |c| {
insert(c, "#literal[5 é 100% (x)] and #literal[  3  ] and é14.79–15 and it's 12% and “a/b's file.csv”.");
        insert(c, "#claim(\"mean > 0 and   mean  < 1\")[Odd]");
        metric(c, "mean", "limits", "  int   >=0  ");
        metric(c, "mean", "source", "it's é $(x) %s");
    };
    "known answer without an actual value" ["kat"] "" |c| c.change("build/kat.json", |k| {
        k["failures"] = json!(2);
        k["checks"] = json!([
            {"test": "tiny", "kind": "metric", "key": "mean", "expected": "1.5", "actual": "", "ok": false},
            {"test": "tiny", "kind": "metric", "key": "it's é", "expected": "%s \"x\"", "actual": "- ", "ok": false}]);
    });
    "text over several lines" ["lint-number claim lock"] "" |c| c.change("build/facts.json", |f| {
        f["bare"] = json!([{"page": 2, "text": "one\ntwo 3"}, {"page": 1, "text": "tab\t4"}, {"page": 2, "text": "one\ntwo 3"}]);
        f["literals"] = json!(["a\nb", "c\td", "a\nb"]);
        f["claims"][0]["expr"] = json!("mean >\n  20");
        f["claims"][0]["values"] = json!("mean =\n\t14.79");
        f["claims"][0]["holds"] = json!(false);
    });
    "backslash in a limit" ["metric-limit"] "" |c| metric(c, "mean", "limits", "a\\b");

    // Settings that are refused
    "bad lint setting" ["-"] "PROV_LINT=maybe" same;
    "bad known-answer setting" ["-"] "PROV_KAT=maybe" same;
    "bad lock setting" ["-"] "PROV_LOCK=maybe" same;
    "bad retraction setting" ["-"] "PROV_RETRACTED=off" same;
    "bad hygiene setting" ["-"] "PROV_HYGIENE=maybe" same;
    "bad reference setting" ["-"] "PROV_UNVERIFIED_REFS=off" same;

    "SHA-256 store" [""] "" |c| {
        std::fs::remove_dir_all(c.path(".cas")).unwrap();
        c.remove("provenance.db");
        let output = c.command("make").args(["-B", "all"]).env("PROV_HASH", "sha256").output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        c.remove("build/facts.json");
    };
};

/// Everything one gate produced.
#[derive(Debug, PartialEq)]
struct Outcome {
    code: Option<i32>,
    out: String,
    messages: String,
    report: String,
    lock: Option<String>,
}

fn gate(copy: &Copy, case: &Case, program: &str) -> Outcome {
    let mut command = copy.command(program);
    if program == PROGRAM {
        command.arg("gate");
    }
    let mut lock = LOCK.to_string();
    command.args([
        "--json=build/case.json",
        "--findings=build/findings",
        "--facts=build/facts.json",
    ]);
    for setting in case.settings.split_whitespace() {
        match setting.split_once('=') {
            Some((name, value)) => {
                command.env(name, value);
                if name == "PROV_LOCK_FILE" {
                    lock = value.into();
                }
            }
            None => {
                command.arg("--build-log=build/build.log");
            }
        }
    }
    let other = "manuscript/other.typ";
    command.arg(if copy.path(other).exists() {
        other
    } else {
        PAPER
    });
    let before = std::fs::read(copy.path(&lock)).ok();
    let _ = std::fs::remove_file(copy.path("build/case.json"));
    let output = command.output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    let outcome = Outcome {
        code: output.status.code(),
        out: text(output.stdout),
        messages: text(output.stderr),
        report: std::fs::read_to_string(copy.path("build/case.json")).unwrap_or_default(),
        lock: std::fs::read_to_string(copy.path(&lock)).ok(),
    };
    // Put the lock back for the other gate.
    match before {
        Some(text) => std::fs::write(copy.path(&lock), text).unwrap(),
        None => _ = std::fs::remove_file(copy.path(&lock)),
    }
    outcome
}

/// An outcome for the saved answers. What is the same in the report and the
/// lock of the unchanged project (`usual`, also saved) is left out.
fn brief(mask: impl Fn(&str) -> String, outcome: &Outcome, usual: &OnceLock<Value>) -> Value {
    let lines = |text: &str| -> Vec<String> { mask(text).lines().map(String::from).collect() };
    let report: Value = serde_json::from_str(&mask(&outcome.report)).unwrap_or_default();
    let whole = json!({
        "code": outcome.code,
        "out": lines(&outcome.out),
        "messages": lines(&outcome.messages),
        "report": report,
        "lock": outcome.lock.as_ref().map(|text| lines(text)),
    });
    let Some(usual) = usual.get() else {
        return whole;
    };
    let mut brief = whole;
    if let Some(report) = brief["report"].as_object_mut() {
        report.retain(|key, value| usual["report"][key] != *value);
        if let Some(summary) = report.get_mut("summary").and_then(Value::as_object_mut) {
            summary.retain(|key, value| usual["report"]["summary"][key] != *value);
        }
        let findings = report.get_mut("findings").and_then(Value::as_array_mut);
        for finding in findings.into_iter().flatten() {
            let old = usual["report"]["findings"].as_array().unwrap();
            if old.contains(finding) {
                *finding = "as usual".into();
            }
        }
    }
    if brief["lock"] == usual["lock"] {
        brief["lock"] = "as usual".into();
    } else if let (Some(new), Some(old)) = (brief["lock"].as_array(), usual["lock"].as_array()) {
        let not_in = |a: &[Value], b: &[Value]| -> Vec<Value> {
            a.iter().filter(|line| !b.contains(line)).cloned().collect()
        };
        brief["lock"] = json!({"more": not_in(new, old), "less": not_in(old, new)});
    }
    brief
}

/// Run one case. Returns the checks that reported something.
fn run(case: &Case, answers: &Answers, usual: &OnceLock<Value>) -> BTreeSet<String> {
    let copy = Copy::new(case.name);
    let sources = [
        PAPER,
        MANIFEST,
        "manuscript/extra.yml",
        "data/sample_readings.csv",
    ];
    let state = |copy: &Copy| sources.map(|file| std::fs::read(copy.path(file)).ok());
    let before = state(&copy);
    let old = copy.masked();
    (case.change)(&copy);
    let missing = !copy.path("build/facts.json").exists();
    let keep = copy.path("build/keep-facts").exists() || !copy.path(MANIFEST).exists();
    if (missing || state(&copy) != before) && !keep {
        let other = "manuscript/other.typ";
        let paper = if copy.path(other).exists() {
            other
        } else {
            PAPER
        };
        copy.run(
            PROGRAM,
            &["gate", "--eval-only", "--facts=build/facts.json", paper],
        );
    }
    let shell = gate(&copy, case, SHELL);
    let mut rust = gate(&copy, case, PROGRAM);
    // The shell names itself in messages about its own use.
    rust.messages = rust
        .messages
        .replace("gate: error:", "verify-manuscript: error:");
    for (what, rust, shell) in [
        ("report", &rust.report, &shell.report),
        ("messages", &rust.messages, &shell.messages),
        ("output", &rust.out, &shell.out),
    ] {
        let differ = rust
            .lines()
            .zip(shell.lines())
            .find(|(rust, shell)| rust != shell);
        assert!(
            rust == shell,
            "{what} differ, first at (Rust, shell): {differ:#?}\nRust:\n{rust}\nshell:\n{shell}"
        );
    }
    assert_eq!(rust, shell);
    answers.same(
        case.name,
        brief(|text| old(&copy.masked()(text)), &shell, usual),
    );
    if case.expect == "-" {
        assert_eq!((rust.code, rust.report.as_str()), (Some(1), ""));
        return BTreeSet::new();
    }
    let report: Value = serde_json::from_str(&rust.report).unwrap();
    let findings = report["findings"].as_array().unwrap();
    // The sample paper cites a work with an addendum, which is always noted.
    let standing = |f: &&Value| f["check"] == "reference-updated" && f["key"] == "wilkinson2016";
    let checks = findings.iter().filter(|f| !standing(f));
    let checks = checks
        .map(|f| f["check"].as_str().unwrap().to_string())
        .collect();
    let expected: BTreeSet<String> = case.expect.split_whitespace().map(String::from).collect();
    assert_eq!(
        checks, expected,
        "checks (left: found, right: expected)\n{}",
        rust.messages
    );
    let errors = findings.iter().filter(|f| f["severity"] == "error").count();
    assert_eq!(rust.code, Some(i32::from(errors > 0)));
    checks
}

#[test]
#[ignore = "needs a built project"]
fn both_gates_agree_on_every_case() {
    let wanted = std::env::var("GATE_CASE").unwrap_or_default();
    let cases: Vec<&Case> = CASES
        .iter()
        .filter(|case| case.name.contains(&wanted))
        .collect();
    let next = AtomicUsize::new(0);
    let seen = Mutex::new(BTreeSet::new());
    let failed = Mutex::new(Vec::new());
    let answers = Answers::open("gate/cases");
    let usual = OnceLock::new();
    {
        let copy = Copy::new("usual");
        let case = Case {
            name: "",
            expect: "",
            settings: "",
            change: same,
        };
        let outcome = gate(&copy, &case, SHELL);
        let whole = brief(copy.masked(), &outcome, &usual);
        answers.same("(the unchanged project)", whole.clone());
        usual.set(whole).unwrap();
    }
    std::panic::set_hook(Box::new(|_| {}));
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get()) {
            scope.spawn(|| {
                while let Some(case) = cases.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match std::panic::catch_unwind(AssertUnwindSafe(|| run(case, &answers, &usual)))
                    {
                        Ok(checks) => seen.lock().unwrap().extend(checks),
                        Err(problem) => {
                            let text = problem.downcast_ref::<String>().cloned();
                            let text = text.unwrap_or_else(|| "panicked".into());
                            failed
                                .lock()
                                .unwrap()
                                .push(format!("== {}\n{text}", case.name));
                        }
                    }
                }
            });
        }
    });
    let _ = std::panic::take_hook();
    let failed = failed.into_inner().unwrap();
    assert!(
        failed.is_empty(),
        "{} of {} cases failed\n{}",
        failed.len(),
        cases.len(),
        failed.join("\n")
    );
    if wanted.is_empty() {
        let seen = seen.into_inner().unwrap();
        let never: Vec<&str> = report::HINTS
            .iter()
            .map(|(check, _)| *check)
            .filter(|check| *check != "gate" && !seen.contains(*check))
            .collect();
        assert!(never.is_empty(), "checks that no case triggers: {never:?}");
    }
}

/// The query and the list of checks with their advice are the shell's.
#[test]
fn query_and_hints_are_the_shell_versions() {
    let script = std::fs::read_to_string(project().join(SHELL)).unwrap();
    assert!(script.contains(&format!("q='{}'", evaluation::QUERY.trim_end())));
    let start = script.find("hints='{").unwrap() + "hints='".len();
    let end = start + script[start..].find("}'\n").unwrap() + 1;
    let hints = script[start..end].replace("'\"'\"'", "'");
    let mut hints: Value = serde_json::from_str(&hints).unwrap();
    hints["gate"] = report::HINTS
        .iter()
        .find(|(check, _)| *check == "gate")
        .unwrap()
        .1
        .into();
    let ours: serde_json::Map<_, _> = report::HINTS
        .iter()
        .map(|(check, hint)| (check.to_string(), Value::from(*hint)))
        .collect();
    assert_eq!(Value::from(ours), hints);
}

/// Without --facts, each gate evaluates the document itself; the files that
/// --eval-only saves are the same; and --json alone writes to stdout.
#[test]
#[ignore = "needs a built project"]
fn evaluation_and_output_options() {
    let copy = Copy::new("options");
    HYGIENE(&copy);
    let both = |args: &[&str]| {
        let rust: Vec<&str> = [&["gate"], args].concat();
        [(PROGRAM, rust.as_slice()), (SHELL, args)].map(|(program, args)| {
            let output = copy.command(program).args(args).output().unwrap();
            let saved = ["", ".err", ".rc"]
                .map(|end| std::fs::read(copy.path(&format!("new/f.json{end}"))).ok());
            (output.status.code(), output.stdout, output.stderr, saved)
        })
    };
    let [rust, shell] = both(&["--eval-only", "--facts=new/f.json", PAPER]);
    assert!(rust == shell && rust.0 == Some(0) && rust.3.iter().all(Option::is_some));
    let [rust, shell] = both(&["--json"]);
    assert_eq!(
        String::from_utf8(rust.1).unwrap(),
        String::from_utf8(shell.1).unwrap()
    );
    assert_eq!(
        String::from_utf8(rust.2).unwrap(),
        String::from_utf8(shell.2).unwrap()
    );
    let [rust, shell] = both(&["--facts=nowhere.json"]);
    assert_eq!((rust.0, &rust.2), (Some(1), &shell.2));
}

/// Typst writes long formatted text over several lines. It is still one item,
/// and the lock that either gate writes is good for both.
#[test]
#[ignore = "needs a built project"]
fn a_long_literal_is_one_item_in_the_lock() {
    let copy = Copy::new("long literal");
    let original = copy.read(LOCK);
    insert(
        &copy,
        "At most #literal[the maker's stated limit of 5 units, _not_ measured here].",
    );
    let gate = |program: &str, policy: &str| {
        let mut command = copy.command(program);
        if program == PROGRAM {
            command.arg("gate");
        }
        let output = command.env("PROV_LOCK", policy).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let locks = [SHELL, PROGRAM].map(|program| {
        copy.write(LOCK, &original);
        gate(program, "update");
        gate(SHELL, "require");
        gate(PROGRAM, "require");
        copy.read(LOCK)
    });
    assert_eq!(locks[0], locks[1]);
    let literals = locks[0]
        .lines()
        .filter(|line| line.starts_with("literal\tsequence("));
    assert_eq!(literals.count(), 1);
}
