//! Tests of `mpdf watch`: after every save its findings must be those of
//! `mpdf verify`, whatever was edited and however it was saved.
//!
//! They need a built project (`mpdf verify`) and the pipeline's tools, so they
//! are ignored by default:
//!
//!     cargo test --release --test watch -- --include-ignored

mod common;

use std::collections::BTreeMap;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

use common::{Copy, MANIFEST, PAPER, PROGRAM};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const LOCK: &str = "manuscript/paper.lock";
const SNAPSHOT: &str = "manuscript/references.json";
const STATE: &str = "build/preview/draft.json";
const QUERY: &str = "queries/summary_stats.sql";
const DATA: &str = "data/sample_readings.csv";
/// A key made for this test. Nobody has its private half.
const AUTHOR: &str = "ada ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEa1EVB6JvAGEfiKgyJrHyQcCOsyxtM8ekHAyAsn7Zfn Ada Lovelace\n";
/// Every source file that a case below changes.
const SOURCES: [&str; 14] = [
    "manuscript/paper.authors",
    "manuscript/paper.signatures/ada.sig",
    "analysis/slope_interval.awk",
    PAPER,
    LOCK,
    SNAPSHOT,
    QUERY,
    DATA,
    "manuscript/extra.yml",
    "manuscript/style.css",
    "manuscript/references.tsv",
    "data/sample_readings.schema",
    "plots/fig2.gp",
    "mpdf.toml",
];

/// A copy of the project with `mpdf watch` open in it.
struct Session {
    copy: Copy,
    watch: Child,
}

impl Session {
    fn new(name: &str, options: &[&str]) -> Self {
        let copy = Copy::new(name);
        let watch = open(&copy, options);
        let session = Self { copy, watch };
        session.settled();
        session
    }

    fn log(&self) -> String {
        self.copy.read("watch.log")
    }

    /// What a program that reads the state file would wait for: a report on
    /// the files as they are now.
    #[track_caller]
    fn settled(&self) -> Value {
        self.until("a report on the last edit", |state| {
            state["state"] == "checked" && up_to_date(&self.copy, state)
        })
    }

    #[track_caller]
    fn until(&self, what: &str, good: impl Fn(&Value) -> bool) -> Value {
        let begin = Instant::now();
        let mut state = Value::Null;
        while begin.elapsed() < Duration::from_secs(30) {
            if let Ok(text) = std::fs::read(self.copy.path(STATE)) {
                // The file is replaced in one step, so it is always complete.
                state = serde_json::from_slice(&text).unwrap();
                assert_eq!(state["verified"], false);
                if good(&state) {
                    return state;
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("no {what}\n{state:#}\n{}", self.log());
    }

    /// The draft's report must be that of `mpdf verify`.
    #[track_caller]
    fn agrees(&self, name: &str) -> Value {
        let state = self.settled();
        let manifest = std::fs::read(self.copy.path(MANIFEST)).ok();
        let report = verify(&self.copy);
        let draft = &state["report"];
        let (ours, theirs) = (format!("{draft:#}"), format!("{report:#}"));
        let differ = ours.lines().zip(theirs.lines()).find(|(a, b)| a != b);
        assert!(
            *draft == report,
            "{name}: reports differ, first at (draft, verify): {differ:#?}\n{}",
            self.log()
        );
        let after = std::fs::read(self.copy.path(MANIFEST)).ok();
        assert!(manifest == after, "{name}: the results were not up to date");
        report
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.watch.kill();
        let _ = self.watch.wait();
    }
}

fn open(copy: &Copy, options: &[&str]) -> Child {
    let log = std::fs::File::create(copy.path("watch.log")).unwrap();
    let mut command = copy.command(PROGRAM);
    command.arg("watch").args(options);
    command.env("TYPST_PACKAGE_PATH", copy.path("packages"));
    command.stdin(Stdio::null()).stdout(Stdio::null());
    command.stderr(log).spawn().unwrap()
}

fn hash(copy: &Copy, file: &str) -> Value {
    let Ok(bytes) = std::fs::read(copy.path(file)) else {
        return Value::Null;
    };
    let hash = Sha256::digest(bytes);
    let hash: String = hash.iter().map(|b| format!("{b:02x}")).collect();
    hash.into()
}

fn up_to_date(copy: &Copy, state: &Value) -> bool {
    let files = state["files"].as_object().unwrap();
    !files.is_empty() && files.iter().all(|(file, h)| *h == hash(copy, file))
}

fn verify(copy: &Copy) -> Value {
    let _ = std::fs::remove_file(copy.path("build/verify.json"));
    let mut command = copy.command(PROGRAM);
    command.env("TYPST_PACKAGE_PATH", copy.path("packages"));
    command.arg("verify").output().unwrap();
    copy.json("build/verify.json")
}

fn insert(copy: &Copy, text: &str) {
    copy.edit(PAPER, "= Data\n", &format!("{text}\n\n= Data\n"));
}

fn notice(copy: &Copy, kind: &str) {
    let references = copy.json("build/references.yml");
    let doi = &references["sandve2013"]["serial-number"]["doi"];
    let doi = doi.as_str().unwrap().to_string();
    copy.change(SNAPSHOT, |all| {
        all[doi]["updates"] =
            json!([{"type": kind, "doi": "10.5555/notice", "date": [2021, 6, 1]}]);
    });
}

fn extra(copy: &Copy) {
    copy.write(
        "manuscript/extra.yml",
        "nodoi:\n  type: Misc\n  title: A report\n  author: Someone\n  date: 2020\n",
    );
    copy.edit(
        PAPER,
        "#verified-bibliography()",
        "#verified-bibliography(extra: \"/manuscript/extra.yml\")",
    );
    insert(copy, "See @nodoi.");
    let own = "inputs = [\"manuscript/mpdf.typ\", ";
    let more = "inputs = [\"manuscript/extra.yml\", \"manuscript/mpdf.typ\", ";
    copy.edit("mpdf.toml", own, more);
}

/// A name, a check that must report something (or nothing), and the change.
type Case = (&'static str, &'static str, fn(&Copy));

#[rustfmt::skip]
const EDITS: &[Case] = &[
    ("words only", "", |c| insert(c, "A few more words.")),
    ("style", "", |c| c.edit("manuscript/style.css", "\n", "\n/* changed */\n")),
    ("unknown metric", "compile", |c| c.edit(PAPER, "#metric(\"slope_beta\")", "#metric(\"slope_bata\")")),
    ("unknown artifact", "compile", |c| c.edit(PAPER, "  \"fig2\",", "  \"fig3\",")),
    ("unknown reference", "compile", |c| c.edit(PAPER, "@wilkinson2016", "@wilkinson2061")),
    ("unknown label", "compile", |c| c.edit(PAPER, "@fig:spread shows", "@fig:spraed shows")),
    ("wrong unit", "compile", |c| c.edit(PAPER, "#metric(\"mean\", unit: \"a.u.\")", "#metric(\"mean\", unit: \"kg\")")),
    ("syntax error", "compile", |c| c.edit(PAPER, "= Results\n", "= Results\n\n#metric(\"mean\"\n")),
    ("claim without a metric", "compile", |c| insert(c, "#claim(\"1 > 0\")[Fine].")),
    ("false claim", "claim", |c| c.edit(PAPER, "#claim(\"slope_gamma > slope_alpha", "#claim(\"slope_gamma < slope_alpha")),
    ("missing file", "compile", |c| insert(c, "#read(\"notes.txt\")")),
    ("a Typst package", "", |c| {
        c.write("packages/local/hello/0.1.0/typst.toml", "[package]\nname = \"hello\"\nversion = \"0.1.0\"\nentrypoint = \"lib.typ\"\n");
        c.write("packages/local/hello/0.1.0/lib.typ", "#let hello = [Hello]\n");
        insert(c, "#import \"@local/hello:0.1.0\": hello\n#hello from a package.");
    }),
    ("unknown allowed dataset", "allow-datasets", |c| insert(c, "#allow-datasets(\"datset\")")),
    ("figure without a marker", "figure-marker", |c| insert(c, "#figure(image(\"/build/fig1.svg\"), caption: [A copy.]) <fig:copy>\n\nSee @fig:copy.")),
    ("all lint", "lint-path", |c| insert(c, "A typed 14.79 and 14.79 again. It took twelve weeks. Beta was higher than alpha. See data/sample_readings.csv for more.")),
    ("sentence without an anchor", "coverage", |c| c.edit(PAPER, "= Results\n", "It is safe. It is #context [safe].\n\n= Results\n")),
    ("literal without a reason", "literal-reason", |c| insert(c, "At #literal[7].")),
    ("cited without its interval", "estimate-alone", |c| c.edit(PAPER, "#estimate(\"slope\", unit: \"a.u./day\")", "#metric(\"slope\", unit: \"a.u./day\")")),
    ("an interval in another unit", "estimate", |c| c.edit("analysis/slope_interval.awk", "slope - half), \"a.u./day\"", "slope - half), \"a.u.\"")),
    ("new passage", "lock", |c| insert(c, "So say #cited(<wilkinson2016>, passage: \"A text\").")),
    ("new mark", "lock", |c| insert(c, "#statement[We say so.]")),
    ("strict section not found", "strict-section", |c| c.edit(PAPER, "  abstract: [", "  strict: (\"Nowhere\",),\n  abstract: [")),
    ("hygiene", "typst-warning", |c| insert(c, "#figure([words], caption: [Unused.], kind: table) <tab:unused>\n\n#text(font: \"No Such Font\")[Words.]")),
    ("no alt text", "figure-alt", |c| c.edit(PAPER, "alt: \"Box plots of all readings for sensors alpha, beta and gamma.\",", "")),
    ("unverified reference", "reference-unverified", extra),
    ("never cited", "reference-unused", |c| c.edit(PAPER, "reproducible computational work #cited(<sandve2013>,\n  passage: \"For Every Result, Keep Track of How It Was Produced\", where: \"Rule 1\"), aims", "reproducible computational work, aims")),
    ("source not upstream", "method", |c| insert(c, "See #source(\"toolchain.lock\").")),
    ("source not found", "compile", |c| insert(c, "See #source(\"nowhere.txt\").")),
    ("no lock", "lock", |c| c.remove(LOCK)),
    ("lock changed", "lock", |c| c.edit(LOCK, "metric\tmean\t", "metric\tmean\t9")),
    ("many pages", "", |c| insert(c, &"#v(20cm)\nMore words.\n".repeat(9))),
    ("page break", "", |c| insert(c, "#pagebreak()\nMore words.")),
    ("retracted", "reference-retracted", |c| notice(c, "retraction")),
    ("expression of concern", "reference-concern", |c| notice(c, "expression-of-concern")),
    ("an author who has not signed", "unsigned", |c| c.write("manuscript/paper.authors", AUTHOR)),
    ("a signature that is none", "signature", |c| {
        c.write("manuscript/paper.authors", AUTHOR);
        c.write("manuscript/paper.signatures/ada.sig", "Ada was here\n");
    }),
    ("query changed", "build", |c| c.edit(QUERY, "mx - (sdx / sdd) * md", "1 + mx - (sdx / sdd) * md")),
    ("comment in a query", "lock", |c| { let t = c.read(QUERY); c.write(QUERY, &(t + "\n-- a remark\n")) }),
    ("query broken", "step", |c| c.write(QUERY, "SELEKT 1;\n")),
    ("query and text broken", "step", |c| { c.write(QUERY, "SELEKT 1;\n"); insert(c, "A typed 14.79.") }),
    ("plot changed", "lock", |c| c.edit("plots/fig2.gp", "\n", "\n# changed\n")),
    ("contract broken", "data-contract", |c| { let t = c.read(DATA); c.write(DATA, &(t + "nonsense\n")) }),
    ("reference list broken", "reference-list", |c| { let f = "manuscript/references.tsv"; let t = c.read(f); c.write(f, &(t + "a b c\n")) }),
    ("mistake in mpdf.toml", "config", |c| c.edit("mpdf.toml", "stdin = \"queries/fig1_summary.sql\"", "stdin = \"queries/fig1_sumary.sql\"")),
    ("mpdf.toml not TOML", "config", |c| c.edit("mpdf.toml", "[paper]", "[paper")),
    ("a new step that copies its input", "", |c| { let t = c.read("mpdf.toml"); c.write("mpdf.toml", &(t + "\n[step.\"copy\"]\nrun = [\"cat\"]\nstdin = \"build/fig1.tsv\"\nout = { path = \"build/copy.tsv\", key = \"copy\", type = \"text/plain\" }\n")) }),
];

/// Save each change while the draft is open, compare, and undo it.
#[test]
#[ignore = "needs a built project"]
fn every_edit_gets_the_findings_of_verify() {
    let wanted = std::env::var("WATCH_CASE").unwrap_or_default();
    let cases: Vec<&Case> = EDITS.iter().filter(|c| c.0.contains(&wanted)).collect();
    let sessions = std::thread::available_parallelism().map_or(2, |n| n.get());
    std::thread::scope(|scope| {
        for part in cases.chunks(cases.len().div_ceil(sessions)) {
            scope.spawn(move || {
                let session = Session::new(&format!("edits {}", part[0].0), &["--no-serve", "-j1"]);
                let clean = session.agrees("before any edit");
                assert_eq!(clean["ok"], true, "{clean:#}");
                for (name, check, change) in part {
                    let read =
                        |file: &&'static str| (*file, std::fs::read(session.copy.path(file)).ok());
                    let before: BTreeMap<_, _> = SOURCES.iter().map(read).collect();
                    change(&session.copy);
                    let report = session.agrees(name);
                    let findings = report["findings"].as_array().unwrap();
                    let found = findings.iter().any(|f| f["check"] == *check);
                    assert!(found || check.is_empty(), "{name}: {report:#}");
                    assert_eq!(
                        report["ok"] == true,
                        check.is_empty() || !findings.iter().any(|f| f["severity"] == "error"),
                        "{name}: {report:#}"
                    );
                    for (file, text) in before {
                        let path = session.copy.path(file);
                        match text {
                            Some(text) if std::fs::read(&path).ok().as_ref() != Some(&text) => {
                                std::fs::write(path, text).unwrap();
                            }
                            Some(_) => {}
                            None => _ = std::fs::remove_file(path),
                        }
                    }
                    let after = session.settled();
                    assert_eq!(after["report"], clean, "after undoing: {name}");
                    assert_eq!(after["current"], true);
                }
            });
        }
    });
}

/// The build cannot see a file that the paper does not declare. The draft can,
/// so it says so, in its own words.
#[test]
#[ignore = "needs a built project"]
fn an_undeclared_file_is_reported_in_the_draft() {
    let session = Session::new("undeclared", &["--no-serve", "-j1"]);
    let copy = &session.copy;
    session.agrees("before any edit");
    copy.write("manuscript/more.typ", "More words.\n");
    insert(copy, "#include \"more.typ\"");
    let draft = session.settled()["report"].clone();
    let verified = verify(copy);
    // Of the PDF and the HTML, verify reports the one that failed first.
    let is_paper = |f: &Value| f["key"].as_str().unwrap().starts_with("typst:");
    for report in [&draft, &verified] {
        assert!(!report.to_string().contains(".cas/tmp"), "{report:#}");
        assert_eq!(report["ok"], false);
        let findings = report["findings"].as_array().unwrap();
        let hint = findings
            .iter()
            .filter(|f| f["check"] == "step" && is_paper(f))
            .map(|f| f["hint"].as_str().unwrap())
            .next();
        let hint = hint.unwrap_or_else(|| panic!("{report:#}"));
        assert!(hint.contains("\"manuscript/more.typ\""), "{hint}");
        assert!(hint.contains("inputs under [paper] in mpdf.toml"), "{hint}");
    }
}

/// Editors save in different ways, and files come and go.
#[test]
#[ignore = "needs a built project"]
fn every_way_of_saving_is_noticed() {
    let session = Session::new("saving", &["--no-serve", "-j1"]);
    let copy = &session.copy;
    let html = |words: &str| {
        session.settled();
        assert!(
            copy.read("build/preview/paper.html").contains(words),
            "{words}: {}",
            session.log()
        );
    };
    let text = copy.read(PAPER);
    let with = |words: &str| text.replacen("= Data\n", &format!("{words}\n\n= Data\n"), 1);
    let paper = copy.path(PAPER);
    let beside = copy.path("manuscript/.paper.typ.swp");
    for round in ["once", "twice"] {
        std::fs::write(&paper, with(&format!("In place, {round}."))).unwrap();
        html(&format!("In place, {round}."));
        std::fs::write(&beside, with(&format!("By replacing, {round}."))).unwrap();
        std::fs::rename(&beside, &paper).unwrap();
        html(&format!("By replacing, {round}."));
        std::fs::rename(&paper, copy.path("manuscript/paper.typ~")).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        std::fs::write(&paper, with(&format!("After a backup, {round}."))).unwrap();
        html(&format!("After a backup, {round}."));
        copy.remove(PAPER);
        let state = session.settled();
        assert_eq!(state["report"]["ok"], false);
        assert_eq!(state["current"], false);
        std::fs::write(&paper, with(&format!("After deleting, {round}."))).unwrap();
        html(&format!("After deleting, {round}."));
    }
    // The whole folder is replaced, as switching between branches may do.
    std::fs::rename(copy.path("manuscript"), copy.path("old")).unwrap();
    std::fs::create_dir(copy.path("manuscript")).unwrap();
    for file in std::fs::read_dir(copy.path("old")).unwrap().flatten() {
        std::fs::copy(file.path(), copy.path("manuscript").join(file.file_name())).unwrap();
    }
    session.settled();
    std::fs::write(&paper, with("In the new folder.")).unwrap();
    html("In the new folder.");
    // A file that is missing at first, in a folder that is missing too.
    std::fs::write(&paper, with("#read(\"notes/one.txt\")")).unwrap();
    assert_eq!(session.settled()["report"]["ok"], false);
    copy.write("manuscript/notes/one.txt", "From a new file.");
    html("From a new file.");
    // A file that is a link to one in a folder nobody named.
    copy.write("elsewhere/two.txt", "Behind a link.");
    std::os::unix::fs::symlink("../elsewhere/two.txt", copy.path("manuscript/two.txt")).unwrap();
    std::fs::write(&paper, with("#read(\"two.txt\")")).unwrap();
    html("Behind a link.");
    copy.write("elsewhere/two.txt", "Behind a link, changed.");
    html("Behind a link, changed.");
    // Saving the same text again is not an edit.
    let written = || {
        std::fs::metadata(copy.path(STATE))
            .unwrap()
            .modified()
            .unwrap()
    };
    let before = written();
    std::fs::write(&paper, with("#read(\"two.txt\")")).unwrap();
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(written(), before, "{}", session.log());
}

const SLOW: &str = "\n[step.slow]\nrun = [\"sh\", \"-c\", \"sleep 2; tr a-z A-Z\"]\nstdin = \"queries/slow.txt\"\nout = { path = \"build/slow.txt\", key = \"slow\", type = \"text/plain\" }\n";

/// Writing goes on during a build, and changes made meanwhile are not lost.
#[test]
#[ignore = "needs a built project"]
fn a_build_does_not_get_in_the_way() {
    let session = Session::new("slow", &["--no-serve"]);
    let copy = &session.copy;
    copy.write("queries/slow.txt", "one");
    copy.write("mpdf.toml", &(copy.read("mpdf.toml") + SLOW));
    session.until("build", |state| state["state"] == "building");
    let begin = Instant::now();
    insert(copy, "Written during the build, with a typed 14.79.");
    let state = session.until("check during the build", |state| {
        state["files"][PAPER] == hash(copy, PAPER) && state["state"] != "checking"
    });
    assert!(begin.elapsed() < Duration::from_millis(1500), "it waited");
    assert_eq!(state["state"], "building");
    assert!(state["report"]["findings"].to_string().contains("14.79"));
    // Two more changes while the first build still runs: one more build.
    copy.write("queries/slow.txt", "two");
    std::thread::sleep(Duration::from_millis(200));
    copy.write("queries/slow.txt", "three");
    session.agrees("after the builds");
    assert_eq!(copy.read("build/slow.txt"), "THREE");
    // The results are gone: they are put back.
    copy.remove("build/slow.txt");
    copy.remove("build/fig1.svg");
    session.until("the lost results", |_| {
        copy.path("build/fig1.svg").is_file()
    });
    session.agrees("after losing results");
}

/// Ctrl-C at the worst time leaves a project that builds.
#[test]
#[ignore = "needs a built project"]
fn stopping_during_a_step_does_no_harm() {
    let mut session = Session::new("stopping", &["--no-serve"]);
    session.copy.write("queries/slow.txt", "one");
    let description = session.copy.read("mpdf.toml") + SLOW;
    session.copy.write("mpdf.toml", &description);
    session.until("build", |state| state["state"] == "building");
    std::thread::sleep(Duration::from_millis(500));
    let pid = session.watch.id().to_string();
    // Like Ctrl-C, this ends the program at once. A program started in the
    // background by a shell ignores the signal of Ctrl-C itself.
    session.copy.run("kill", &["-TERM", &pid]);
    session.watch.wait().unwrap();
    let report = verify(&session.copy);
    assert_eq!(report["ok"], true, "{report:#}");
    session.watch = open(&session.copy, &["--no-serve"]);
    session.agrees("opened again");
}

#[test]
#[ignore = "needs a built project"]
fn a_draft_leaves_no_trace_in_the_verified_paper() {
    let copy = Copy::new("no trace");
    let report = verify(&copy);
    assert_eq!(report["ok"], true, "{report:#}");
    let outputs = [
        "build/paper.pdf",
        "build/paper.html",
        "build/verify.json",
        LOCK,
    ];
    let state = |copy: &Copy| outputs.map(|file| std::fs::read(copy.path(file)).unwrap());
    let before = state(&copy);
    let executions = "SELECT CAST(COUNT(*) AS TEXT) FROM executions";
    let count = copy.sql_text(executions);
    let watch = open(&copy, &["--no-serve", "--claim-marks"]);
    let session = Session { copy, watch };
    session.settled();
    for i in 0..5 {
        insert(
            &session.copy,
            &format!("#literal(reason: \"a test\")[Words {i}]."),
        );
        session.settled();
    }
    let copy = &session.copy;
    assert!(state(copy) == before, "the draft changed a verified file");
    assert_eq!(copy.sql_text(executions), count);
    let named = "SELECT CAST(COUNT(*) AS TEXT) FROM refs WHERE name LIKE 'build/preview/%'";
    assert_eq!(copy.sql_text(named), "0");
    assert!(
        copy.read("build/preview/paper.html")
            .contains("Preview: not verified")
    );
    // A second one is refused, and the first goes on.
    let second = copy
        .command(PROGRAM)
        .args(["watch", "--no-serve"])
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(1));
    let said = String::from_utf8(second.stderr).unwrap();
    assert!(said.contains("already open"), "{said}");
    insert(copy, "Still here.");
    session.settled();
}

/// `verify` does not look at the text when the build failed. A draft does,
/// because the author may be working on both.
#[test]
#[ignore = "needs a built project"]
fn a_failed_build_does_not_hide_an_error_in_the_text() {
    let session = Session::new("both broken", &["--no-serve"]);
    let copy = &session.copy;
    let query = copy.read(QUERY);
    copy.write(QUERY, "SELEKT 1;\n");
    session.agrees("the query");
    copy.edit(PAPER, "#metric(\"mean\"", "#metric(\"meen\"");
    let state = session.settled();
    let findings = state["report"]["findings"].as_array().unwrap().iter();
    let checks: Vec<&Value> = findings.map(|f| &f["check"]).collect();
    // The known-answer tests fail too, with a finding of the build.
    assert_eq!(checks, ["step", "build", "compile"]);
    copy.write(QUERY, &query);
    session.agrees("only the text");
}

#[test]
#[ignore = "needs a built project"]
fn without_builds_no_step_runs() {
    let session = Session::new("no build", &["--no-serve", "--no-build"]);
    let copy = &session.copy;
    let before = copy.read(MANIFEST);
    copy.edit("plots/fig2.gp", "\n", "\n# changed\n");
    let state = session.settled();
    assert!(
        state["report"]["findings"]
            .to_string()
            .contains("method-stale")
    );
    assert_eq!(copy.read(MANIFEST), before);
}

/// A project that was never built: the first draft appears after the build.
#[test]
#[ignore = "needs a built project"]
fn a_new_project_is_built_first() {
    let copy = Copy::new("new");
    for folder in ["build", ".cas"] {
        std::fs::remove_dir_all(copy.path(folder)).unwrap();
    }
    copy.remove("provenance.db");
    let watch = open(&copy, &["--no-serve"]);
    let session = Session { copy, watch };
    let state = session.settled();
    assert_eq!(state["report"]["ok"], true, "{state:#}\n{}", session.log());
    assert!(!session.log().contains("setup"), "{}", session.log());
    session.agrees("the first build");
    // `make clean` while it is open.
    std::fs::remove_dir_all(session.copy.path("build")).unwrap();
    session.until("results", |_| session.copy.path(MANIFEST).is_file());
    session.agrees("after cleaning");
}

#[test]
fn mistakes_in_the_command() {
    for (args, says) in [
        (&["--port", "x"][..], "--port needs a number"),
        (&["--port"], "--port needs a value"),
        (&["-j0"], "-j needs a number"),
        (&["paper.typ"], "unknown option or argument"),
        (&["--no-serve=1"], "unknown option or argument"),
    ] {
        let mut command = std::process::Command::new(PROGRAM);
        let output = command.arg("watch").args(args).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        let said = String::from_utf8(output.stderr).unwrap();
        assert!(said.contains(says), "{args:?}: {said}");
    }
}
