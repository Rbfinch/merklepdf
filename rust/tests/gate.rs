//! `mpdf gate` on papers with something wrong.
//!
//! Each case breaks a copy of the project in one way. The report, the
//! messages, the lock file and the exit code must then be the saved answers
//! (see `common::Answers`), which `bin/gate` gave. Together the
//! cases must trigger every check there is. They need a built project
//! (`mpdf verify`), so they are ignored by default:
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
use merklepdf::gate::report;
use serde_json::{Value, json};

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

/// A key made for this test. Nobody has its private half.
const AUTHOR: &str = "ada ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEa1EVB6JvAGEfiKgyJrHyQcCOsyxtM8ekHAyAsn7Zfn Ada Lovelace\n";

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

const UNANCHORED: fn(&Copy) = |c| {
    c.edit(
        PAPER,
        "= Results\n",
        "It is safe. It is safe, #statement[we think]. It is #context [safe].\n\n= Results\n",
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
    "all lint, warn" ["lint-number lint-number-word lint-comparison lint-path relaxed lock"] "MPDF_LINT=warn" LINT;
    "all lint, off" ["relaxed lock"] "MPDF_LINT=off" LINT;
    "lint not active" ["lint-inactive"] "" |c| c.change("build/facts.json", |f| f["lint"] = json!(0));
    "lint not active, warn" ["lint-inactive relaxed lock"] "MPDF_LINT=warn" |c| c.change("build/facts.json", |f| f["lint"] = json!(0));
    "lint not active, off" ["relaxed lock"] "MPDF_LINT=off" |c| c.change("build/facts.json", |f| f["lint"] = json!(0));

    "literal without a reason" ["literal-reason lock"] "" |c| insert(c, "At #literal[7] and #literal(reason: \" \")[7] and #literal(reason: \"by hand\")[7].");
    "literal without a reason, warn" ["literal-reason relaxed lock"] "MPDF_LINT=warn" |c| insert(c, "At #literal[7].");

    // 9: references
    "plain bibliography" ["bibliography"] "" |c| c.change("build/facts.json", |f| f["bibs"] = json!(3));
    "unverified reference" ["reference-unverified lock"] "" EXTRA;
    "unverified reference, error" ["reference-unverified lock"] "MPDF_UNVERIFIED_REFS=error" EXTRA;
    "retracted" ["reference-retracted lock"] "" |c| notice(c, "retraction", json!([2020, 6, 1]));
    "retracted, warn" ["reference-retracted lock relaxed"] "MPDF_RETRACTED=warn" |c| notice(c, "retraction", json!([2020, 6, 1]));
    "withdrawn, no date" ["reference-retracted lock"] "" |c| notice(c, "withdrawal", json!([]));
    "partly retracted" ["reference-retracted lock"] "" |c| notice(c, "partial-retraction", json!(["2020"]));
    "expression of concern" ["reference-concern"] "" |c| notice(c, "expression-of-concern", json!([2021]));
    "correction" ["reference-updated"] "" |c| notice(c, "correction", json!([2021, 2]));
    "no snapshot" [""] "MPDF_REFS_SNAP=nowhere.json" same;
    "never cited" ["reference-unused lock"] "" |c| c.edit(PAPER, "reproducible computational work #cited(<sandve2013>,\n  passage: \"For Every Result, Keep Track of How It Was Produced\", where: \"Rule 1\"), aims", "reproducible computational work, aims");
    "never cited, full list" ["lock"] "" |c| {
        c.edit(PAPER, "reproducible computational work #cited(<sandve2013>,\n  passage: \"For Every Result, Keep Track of How It Was Produced\", where: \"Rule 1\"), aims", "reproducible computational work, aims");
        c.edit(PAPER, "#verified-bibliography()", "#verified-bibliography(full: true)");
    };
    "nothing cited" ["lock"] "" |c| c.change("build/facts.json", |f| { f["cited"] = json!([]); f["citepages"] = json!([]); });

    // 10: known answers
    "known answers failed" ["kat"] "" KAT_FAILED;
    "known answers failed, off" ["relaxed lock"] "MPDF_KAT=off" KAT_FAILED;
    "known answers failed, no list" ["kat"] "" |c| c.change("build/kat.json", |k| { k["failures"] = json!(1); k["checks"] = json!([]); });
    "no known-answer report" ["kat-report"] "" |c| c.remove("build/kat.json");
    "no known-answer report, error" ["kat-report"] "MPDF_KAT=error" |c| c.remove("build/kat.json");
    "known-answer report elsewhere" [""] "KAT_REPORT=elsewhere.json" |c| std::fs::rename(c.path("build/kat.json"), c.path("elsewhere.json")).unwrap();
    "not covered" ["kat-coverage"] "" COVERAGE;
    "not covered, error" ["kat-coverage"] "MPDF_KAT=error" COVERAGE;

    // 11: the lock
    "no lock" ["lock"] "" |c| c.remove(LOCK);
    "no lock, required" ["lock"] "MPDF_LOCK=require" |c| c.remove(LOCK);
    "no lock, warn" ["lock relaxed"] "MPDF_LOCK=warn" |c| c.remove(LOCK);
    "no lock, off" ["relaxed"] "MPDF_LOCK=off" |c| c.remove(LOCK);
    "no lock, update" [""] "MPDF_LOCK=update" |c| c.remove(LOCK);
    "lock required and present" [""] "MPDF_LOCK=require" same;
    "lock elsewhere" ["lock"] "MPDF_LOCK_FILE=elsewhere.lock" same;
    "lock elsewhere, update" [""] "MPDF_LOCK=update MPDF_LOCK_FILE=elsewhere.lock" same;
    "lock changed, added and removed" ["lock"] "" LOCK_CHANGED;
    "lock changed, warn" ["lock relaxed"] "MPDF_LOCK=warn" LOCK_CHANGED;
    "lock changed, update" [""] "MPDF_LOCK=update" LOCK_CHANGED;
    "lock up to date, update" [""] "MPDF_LOCK=update" same;
    "update with a problem" ["claim"] "MPDF_LOCK=update" |c| { FALSE_CLAIM(c); LOCK_CHANGED(c) };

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
    "all hygiene, warn" ["figure-alt figure-unreferenced typst-warning relaxed lock"] "MPDF_HYGIENE=warn" HYGIENE;
    "all hygiene, off" ["relaxed lock"] "MPDF_HYGIENE=off" HYGIENE;
    "font not embedded" ["font-embedding"] "MPDF_PDF=unembedded.pdf" |c| { std::fs::copy(project().join("tests/fixtures/unembedded.pdf"), c.path("unembedded.pdf")).unwrap(); };
    "font not embedded, warn" ["font-embedding relaxed lock"] "MPDF_PDF=unembedded.pdf MPDF_HYGIENE=warn" |c| { std::fs::copy(project().join("tests/fixtures/unembedded.pdf"), c.path("unembedded.pdf")).unwrap(); };
    "no PDF" [""] "MPDF_PDF=nowhere.pdf" same;
    "damaged PDF" [""] "MPDF_PDF=Makefile" same;

    // Phrases and passages: what they say is in the lock.
    "other phrases" ["lock"] "" |c| insert(c, "#import \"mpdf.typ\": comparison, change\nA #comparison(\"slope_beta\", \"slope_alpha\") B. It #change(\"slope_beta\", \"slope_alpha\"), or #change(\"slope_beta\", \"slope_alpha\", percent: false). It #direction(\"slope\", words: (\"went up\", \"went down\", \"stayed\")).");
    "other passages" ["lock"] "" |c| insert(c, "So say #cited(<sandve2013>, passage: \"Another \\\"é\\\" one.\") and #cited(<wilkinson2016>, passage: \"A  text\", where: \"p. 3\").");
    "a passage of an unknown reference" ["compile"] "" |c| insert(c, "So says #cited(<sandve2031>, passage: \"x\").");

    // 16: values and their intervals
    "outside its interval" ["estimate lock"] "" |c| metric(c, "slope.high", "value", "0.3");
    "an interval that is no number" ["estimate lock"] "" |c| { metric(c, "slope.low", "value", "none"); KEEP(c) };
    "an interval in another unit" ["estimate lock"] "" |c| metric(c, "slope.low", "unit", "a.u.");
    "cited without its interval" ["estimate-alone lock"] "" |c| c.edit(PAPER, "#estimate(\"slope\", unit: \"a.u./day\")", "#metric(\"slope\", unit: \"a.u./day\")");

    // 15: every sentence of a strict section
    "sentences without an anchor" ["coverage"] "" UNANCHORED;
    "sentences without an anchor, warn" ["coverage relaxed lock"] "MPDF_COVERAGE=warn" UNANCHORED;
    "sentences without an anchor, off" ["relaxed lock"] "MPDF_COVERAGE=off" UNANCHORED;
    "new marks" ["lock"] "" |c| insert(c, "#import \"mpdf.typ\": interpretation\n#statement[We use é and $x^2$.] #statement[We use é and $x^2$.] #interpretation[It may matter, with #metric(\"n_days\") days.]");
    "strict section not found" ["strict-section coverage lock"] "" |c| {
        c.edit(PAPER, "  abstract: [", "  strict: (\"Introduction\", \"Nowhere\"),\n  abstract: [");
    };
    "older helpers" ["lock"] "" |c| c.change("build/facts.json", |f| { f["strict"] = json!([]); f["blocks"] = json!([]); f["reasons"] = json!([]); });

    // 17: signatures. Those with a real key are in sign.rs.
    "an author who has not signed" ["unsigned"] "" |c| c.write("manuscript/paper.authors", AUTHOR);
    "a signature that is none" ["signature unsigned"] "" |c| {
        c.write("manuscript/paper.authors", AUTHOR);
        c.write("manuscript/paper.signatures/ada.sig", "Ada was here\n");
    };
    "a broken author list" ["signature"] "" |c| c.write("manuscript/paper.authors", "ada\n");
    "state not shown" ["sign-state"] "" |c| c.change("build/facts.json", |f| f["signed"] = json!([]));
    "another state shown" ["sign-state"] "" |c| c.change("build/facts.json", |f| f["signed"] = json!(["{\"state\":\"signed\"}"]));

    // Set-up and the build's findings
    "no store" ["setup"] "" |c| c.remove("provenance.db");
    "no manifest" ["setup"] "" |c| c.remove(MANIFEST);
    "manifest elsewhere" [""] "MANIFEST=elsewhere.json" |c| { std::fs::copy(c.path(MANIFEST), c.path("elsewhere.json")).unwrap(); };
    "store elsewhere" [""] "MPDF_DB=other.db" |c| std::fs::rename(c.path("provenance.db"), c.path("other.db")).unwrap();
    "no citations" ["setup"] "" |c| c.change("build/facts.json", |f| f["refs"] = json!([]));
    "build findings" ["data-contract reference-list manifest"] "" |c| {
        left(c, "a", ["error", "data-contract", "data.csv:3", "bad value"]);
        left(c, "b", ["warning", "reference-list", "references.tsv:2", "odd title"]);
        left(c, "c", ["note", "manifest", "", "a remark"]);
    };
    "failed build with findings" ["step"] "BUILD_LOG" |c| left(c, "put", ["error", "step", "query:x", "step 'query:x' failed"]);
    "failed build without findings" ["build"] "BUILD_LOG" |c| {
        let lines: Vec<String> = (1..=60).map(|n| format!("line {n} of the build")).collect();
        c.write("build/build.log", &(lines.join("\n") + "\n"));
    };
    "failed paper step, compile error" ["compile"] "BUILD_LOG" |c| { TYPO(c); left(c, "put", ["error", "step", "typst:paper", "failed"]) };
    "failed paper step and another" ["step data-contract"] "BUILD_LOG" |c| {
        left(c, "put", ["error", "step", "typst:paper", "paper failed"]);
        left(c, "check-data", ["error", "data-contract", "data.csv:3", "bad value"]);
    };
    "failed paper step, paper evaluates" ["step"] "BUILD_LOG" |c| left(c, "put", ["error", "step", "typst:html", "export failed"]);
    "many problems" ["claim lint-number lint-number-word lint-comparison lint-path lock kat kat-coverage figure-alt figure-unreferenced typst-warning execution method metric-limit reference-retracted"] "" |c| {
        FALSE_CLAIM(c); LINT(c); HYGIENE(c); KAT_FAILED(c); COVERAGE(c); LOCK_CHANGED(c);
        notice(c, "retraction", json!([2020]));
        metric(c, "mean", "limits", "<0");
        c.sql("UPDATE executions SET exit_code = 3 WHERE step = 'query:fig1_summary'");
    };

    "odd characters" ["stale lint-number lint-path lock claim metric-limit"] "" |c| {
insert(c, "#literal(reason: \"it's é, 100% \\\"x\\\"\")[5 é 100% (x)] and #literal(reason: \"  two   words\")[  3  ] and é14.79–15 and it's 12% and “a/b's file.csv”.");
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
    "bad lint setting" ["-"] "MPDF_LINT=maybe" same;
    "bad known-answer setting" ["-"] "MPDF_KAT=maybe" same;
    "bad lock setting" ["-"] "MPDF_LOCK=maybe" same;
    "bad retraction setting" ["-"] "MPDF_RETRACTED=off" same;
    "bad hygiene setting" ["-"] "MPDF_HYGIENE=maybe" same;
    "bad coverage setting" ["-"] "MPDF_COVERAGE=maybe" same;
    "bad reference setting" ["-"] "MPDF_UNVERIFIED_REFS=off" same;

    "SHA-256 store" [""] "" |c| {
        std::fs::remove_dir_all(c.path(".cas")).unwrap();
        c.remove("provenance.db");
        let output = c.command(PROGRAM).arg("build").env("MPDF_HASH", "sha256").output().unwrap();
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

fn gate(copy: &Copy, case: &Case) -> Outcome {
    let mut command = copy.command(PROGRAM);
    command.arg("gate");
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
                if name == "MPDF_LOCK_FILE" {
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
    let _ = std::fs::remove_file(copy.path("build/case.json"));
    let output = command.output().unwrap();
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    Outcome {
        code: output.status.code(),
        out: text(output.stdout),
        messages: text(output.stderr),
        report: std::fs::read_to_string(copy.path("build/case.json")).unwrap_or_default(),
        lock: std::fs::read_to_string(copy.path(&lock)).ok(),
    }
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
        "manuscript/paper.authors",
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
    let made = gate(&copy, case);
    answers.same(
        case.name,
        brief(|text| old(&copy.masked()(text)), &made, usual),
    );
    if case.expect == "-" {
        assert_eq!((made.code, made.report.as_str()), (Some(1), ""));
        return BTreeSet::new();
    }
    let report: Value = serde_json::from_str(&made.report).unwrap();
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
        made.messages
    );
    let errors = findings.iter().filter(|f| f["severity"] == "error").count();
    assert_eq!(made.code, Some(i32::from(errors > 0)));
    checks
}

#[test]
#[ignore = "needs a built project"]
fn every_case_gives_the_saved_answer() {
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
        let outcome = gate(&copy, &case);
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
            .filter(|check| !seen.contains(*check))
            .collect();
        assert!(never.is_empty(), "checks that no case triggers: {never:?}");
    }
}

/// Without --facts the gate evaluates the document itself, and says the same.
/// --eval-only saves that; and --json alone writes to stdout.
#[test]
#[ignore = "needs a built project"]
fn evaluation_and_output_options() {
    let copy = Copy::new("options");
    HYGIENE(&copy);
    let gate = |args: &[&str]| {
        let mut command = copy.command(PROGRAM);
        let output = command.arg("gate").args(args).output().unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        (
            output.status.code(),
            text(output.stdout),
            text(output.stderr),
        )
    };
    let (code, out, _) = gate(&["--eval-only", "--facts=new/f.json", PAPER]);
    assert_eq!((code, out.as_str()), (Some(0), ""));
    assert_eq!(copy.read("new/f.json.rc").trim(), "0");
    let evaluated = gate(&["--json"]);
    assert_eq!(evaluated.0, Some(1));
    let report: Value = serde_json::from_str(&evaluated.1).unwrap();
    assert_eq!(report["ok"], false);
    assert_eq!(gate(&["--json", "--facts=new/f.json"]), evaluated);
    let (code, _, said) = gate(&["--facts=nowhere.json"]);
    assert_eq!(code, Some(1));
    assert!(
        said.contains("no document evaluation at nowhere.json"),
        "{said}"
    );
}

/// The gate must lay the paper out as the build does, or a font that only this
/// computer has would hide a warning or move a page.
#[test]
#[ignore = "needs a built project"]
fn the_gate_uses_the_paper_s_fonts_and_options() {
    let copy = Copy::new("fonts");
    let db = rusqlite::Connection::open(copy.0.join("provenance.db")).unwrap();
    let compiled: String = db
        .query_row(
            "SELECT command FROM executions WHERE step = 'typst:pdf'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let options = compiled.split_once("--root . ").unwrap().1;
    let options = options.split_once(" --format").unwrap().0;
    assert!(options.contains("--ignore-system-fonts"), "{options}");

    let fake = copy.0.join("fake");
    std::fs::create_dir(&fake).unwrap();
    std::fs::write(fake.join("typst"), "#!/bin/sh\necho \"$@\" > asked\n").unwrap();
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(fake.join("typst"), mode).unwrap();
    let fonts = options.split_once("--font-path ").unwrap().1;
    let status = copy
        .command(PROGRAM)
        .args(["gate", "--eval-only", "--facts=f.json", PAPER])
        .env("PATH", format!("{}:/usr/bin:/bin", fake.display()))
        .env("TOOLCHAIN", "nowhere")
        .env("FONT_DIR", fonts.split_once(' ').unwrap().0)
        .status()
        .unwrap();
    assert!(status.success());
    let asked = copy.read("asked");
    let start = format!("eval --root . {options} --in {PAPER} ");
    assert!(asked.starts_with(&start), "{asked}");
}

/// Typst writes long formatted text over several lines. It is still one item
/// of the lock.
#[test]
#[ignore = "needs a built project"]
fn a_long_literal_is_one_item_in_the_lock() {
    let copy = Copy::new("long literal");
    insert(
        &copy,
        "At most #literal(reason: \"quoted\")[the maker's stated limit of 5 units, _not_ measured here].",
    );
    for policy in ["update", "require"] {
        let mut command = copy.command(PROGRAM);
        let output = command.arg("gate").env("MPDF_LOCK", policy).output();
        let output = output.unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{policy}: {said}");
    }
    let lock = copy.read(LOCK);
    let literals = lock
        .lines()
        .filter(|line| line.starts_with("literal\tsequence("));
    assert_eq!(literals.count(), 1);
}
