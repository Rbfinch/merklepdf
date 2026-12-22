//! Tests of `prov-pdf build` and `prov-pdf verify`, each in its own copy of
//! this project.
//!
//! `same_as_make` is also what keeps `prov.toml` and the `.mk` files equal:
//! it fails when they describe different steps. The tests need the shell
//! version's tools, so they are ignored by default:
//!
//!     cargo test --release --test run -- --include-ignored

use std::collections::BTreeMap;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use rusqlite::Connection;

const PROGRAM: &str = env!("CARGO_BIN_EXE_prov-pdf");
const OUTPUTS: [&str; 3] = [
    "build/paper.pdf",
    "build/paper.html",
    "build/provenance.json",
];

/// A copy of the project without a store or built files, removed at the end.
struct Project(PathBuf);

/// What one command did.
#[derive(Debug)]
struct Done {
    code: i32,
    text: String,
}

impl Done {
    fn good(self) -> Self {
        assert_eq!(self.code, 0, "{}", self.text);
        self
    }

    #[track_caller]
    fn says(&self, wanted: &str) {
        assert!(
            self.text.contains(wanted),
            "no {wanted:?} in:\n{}",
            self.text
        );
    }
}

impl Project {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("prov-run-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for part in [
            "Makefile",
            "prov.toml",
            "toolchain.lock",
            "bin",
            "schema",
            "data",
            "queries",
            "plots",
            "kat",
            "manuscript",
        ] {
            let copied = Command::new("cp")
                .arg("-R")
                .arg(root.join(part))
                .arg(&dir)
                .status();
            assert!(copied.unwrap().success());
        }
        Self(dir.canonicalize().unwrap())
    }

    fn command(&self, program: &str, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command.args(args).current_dir(&self.0);
        for name in [
            "PROV_DB",
            "PROV_CAS",
            "PROV_HASH",
            "PROV_FINDINGS",
            "PROV_LOCK",
            "ENGINE",
            "GATE",
            "TOOLCHAIN",
            "FONT_DIR",
            "MAKEFLAGS",
            "MAKELEVEL",
        ] {
            command.env_remove(name);
        }
        command
    }

    fn call(&self, program: &str, args: &[&str]) -> Done {
        let output = self.command(program, args).output().unwrap();
        let text = [output.stdout, output.stderr].concat();
        Done {
            code: output.status.code().unwrap_or(-1),
            text: String::from_utf8_lossy(&text).into_owned(),
        }
    }

    fn prov(&self, args: &[&str]) -> Done {
        self.call(PROGRAM, args)
    }

    fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.0.join(file)).unwrap()
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn append(&self, file: &str, text: &str) {
        self.write(file, &(self.read(file) + text));
    }

    #[track_caller]
    fn replace(&self, file: &str, from: &str, to: &str) {
        let text = self.read(file);
        assert_eq!(text.matches(from).count(), 1, "{from:?} in {file}");
        self.write(file, &text.replace(from, to));
    }

    fn bytes(&self, files: &[&str]) -> Vec<Vec<u8>> {
        files
            .iter()
            .map(|file| std::fs::read(self.0.join(file)).unwrap())
            .collect()
    }

    fn rows(&self, query: &str) -> Vec<String> {
        let db = Connection::open(self.0.join("provenance.db")).unwrap();
        let mut query = db.prepare(query).unwrap();
        let rows = query.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }

    fn refs(&self) -> Vec<String> {
        self.rows(
            "SELECT name || '|' || coalesce(key, '') || '|' || hex(hash) || '|'
                    || coalesce(hex(action_hash), '') || '|' || media_type || '|' || kind
             FROM refs JOIN artifacts USING (hash) ORDER BY 1",
        )
    }

    fn clear(&self) {
        for part in ["build", ".cas"] {
            std::fs::remove_dir_all(self.0.join(part)).unwrap();
        }
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(self.0.join(format!("provenance.db{suffix}")));
        }
    }

    /// The jobs that the last run did not find up to date, from its log.
    fn ran(&self) -> Vec<String> {
        let log = self.read("build/build.log");
        let steps = log.lines().filter_map(|line| {
            let (step, rest) = line.strip_prefix("cas-put: ")?.split_once(" [")?;
            (rest.contains("] -> ")).then(|| step.to_string())
        });
        let mut steps: Vec<String> = steps.collect();
        if log.contains("emit-manifest: wrote") {
            steps.push("manifest".into());
        }
        if log.contains("check-data: ") {
            steps.push("contract".into());
        }
        if log.contains("known-answer checks passed") {
            steps.push("kat".into());
        }
        steps.sort();
        steps.dedup();
        steps
    }

    /// Findings in the report, as CHECK KEY => MESSAGE.
    fn findings(&self) -> BTreeMap<String, String> {
        let query = "[.findings[] | select(.severity == \"error\") | {(\"\\(.check) \\(.key)\"): .message}] | add // {} | to_entries[] | \"\\(.key)\\t\\(.value | gsub(\"\\n\"; \" \"))\"";
        let text = self
            .call("jq", &["-r", query, "build/verify.json"])
            .good()
            .text;
        let pairs = text.lines().filter_map(|line| line.split_once('\t'));
        pairs
            .map(|(key, message)| (key.trim().into(), message.into()))
            .collect()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        // Always a folder this test created, under the temp directory.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn add_step(name: &str, run: &str, rest: &str) -> String {
    format!("\n[step.\"{name}\"]\nrun = {run}\n{rest}\n")
}

#[track_caller]
fn same_as_make(name: &str, make: &[&str], prov: &[&str], prepare: impl Fn(&Project)) {
    let project = Project::new(name);
    prepare(&project);
    let sorted = |text: &str| {
        let mut words: Vec<String> = text.split_whitespace().map(String::from).collect();
        words.sort();
        words
    };
    for list in ["PUBLISHED", "METRICS"] {
        let theirs = project
            .call("make", &["-s", &format!("print-{list}")])
            .good()
            .text;
        let ours = project.prov(&["list", &list.to_lowercase()]).good().text;
        assert_eq!(
            sorted(&ours),
            sorted(&theirs),
            "prov.toml (left) and the .mk files: {list}"
        );
    }
    let mut both = vec!["all"];
    both.extend(make);
    project.call("make", &both).good();
    let (refs, files) = (project.refs(), project.bytes(&OUTPUTS));

    let mut both = vec!["build"];
    both.extend(prov);
    project.prov(&both).good();
    let ran = project.ran();
    let steps: Vec<_> = ran
        .iter()
        .filter(|s| !["manifest", "contract"].contains(&&***s))
        .collect();
    assert!(
        steps.is_empty(),
        "prov.toml and the .mk files differ in: {steps:?}"
    );
    assert_eq!(project.refs(), refs);
    assert!(
        project.bytes(&OUTPUTS) == files,
        "outputs differ after make"
    );

    project.clear();
    project.prov(&both).good();
    assert_eq!(project.refs(), refs);
    assert!(
        project.bytes(&OUTPUTS) == files,
        "outputs differ from scratch"
    );
    let mut both = vec!["-B", "all"];
    both.extend(make);
    let again = project.call("make", &both).good();
    assert!(
        !again.text.contains("] -> "),
        "make ran a step again:\n{}",
        again.text
    );
}

#[test]
#[ignore = "needs the shell version's tools"]
fn same_as_make_plain() {
    same_as_make("plain", &[], &[], |_| {});
}

#[test]
#[ignore = "needs the shell version's tools"]
fn same_as_make_with_claim_marks() {
    same_as_make("marks", &["CLAIM_MARKS=on"], &["--claim-marks"], |_| {});
}

#[test]
#[ignore = "needs the shell version's tools"]
fn same_as_make_with_other_data() {
    same_as_make(
        "data",
        &["DATA=other.csv"],
        &["--data", "other.csv"],
        |project| {
            // The same rows in another order: other bytes, but a paper that still builds.
            let text = project.read("data/sample_readings.csv");
            let mut lines: Vec<&str> = text.lines().collect();
            lines.swap(1, 2);
            project.write("other.csv", &(lines.join("\n") + "\n"));
        },
    );
}

#[test]
#[ignore = "needs the shell version's tools"]
fn same_as_make_with_a_pinned_toolchain() {
    same_as_make("toolchain", &[], &[], |project| {
        // A gnuplot that only exists here, and reports its own version.
        let script = "#!/bin/sh\n[ \"$1\" != --version ] || { echo 'gnuplot pinned 1'; exit; }\n\
                      PATH=${PATH#*:} exec gnuplot \"$@\"\n";
        project.write(".toolchain/bin/gnuplot", script);
        let path = project.0.join(".toolchain/bin/gnuplot");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        if let Some(fonts) = prov_pdf::project::font_dir(Path::new("/nonexistent")) {
            std::fs::create_dir(project.0.join(".toolchain/fonts")).unwrap();
            symlink(fonts, project.0.join(".toolchain/fonts/dejavu-test")).unwrap();
        }
    });
}

#[test]
#[ignore = "needs the shell version's tools"]
fn verify_agrees_with_make_verify() {
    let project = Project::new("verify");
    project.prov(&["verify"]).good().says("verify: OK");
    let files = ["build/verify.json", "build/kat.json"];
    let ours = project.bytes(&files);
    project.call("make", &["verify"]).good();
    assert!(project.bytes(&files) == ours);

    // An unknown key in the paper stops the paper, and is reported at its line.
    project.append("manuscript/paper.typ", "\n#metric(\"slope_alhpa\")\n");
    for (program, args) in [("make", &["verify"][..]), (PROGRAM, &["verify"])] {
        assert_ne!(project.call(program, args).code, 0);
        let findings = project.findings();
        assert_eq!(findings.len(), 1, "{findings:?}");
        let (key, message) = findings.first_key_value().unwrap();
        assert!(key.contains("manuscript/paper.typ:"), "{key}");
        assert!(message.contains("did you mean 'slope_alpha'"), "{message}");
    }
}

#[test]
#[ignore = "needs the shell version's tools"]
fn only_changed_content_runs_again() {
    let project = Project::new("edits");
    project.prov(&["build"]).good();
    let nothing: [&str; 0] = [];

    project
        .prov(&["build"])
        .good()
        .says("0 run, 10 already up to date");
    let touch = "find data queries plots manuscript bin prov.toml build -type f -exec touch {} +";
    project.call("sh", &["-c", touch]).good();
    project.append("prov.toml", "# a comment\n");
    project.prov(&["build"]).good();
    assert_eq!(project.ran(), nothing);

    project.append("queries/sensor_stats.sql", "-- a comment\n");
    project.prov(&["build"]).good();
    assert_eq!(
        project.ran(),
        ["manifest", "query:sensor_stats", "typst:html", "typst:pdf"]
    );

    // Only a chosen output and what it needs.
    project.append("plots/fig1.gp", "# a comment\n");
    project.append("plots/fig2.gp", "# a comment\n");
    project
        .prov(&["build", "build/fig1.svg"])
        .good()
        .says("1 run, 2 already up to date");
    assert_eq!(project.ran(), ["plot:fig1"]);
    project.prov(&["build"]).good();
    assert_eq!(
        project.ran(),
        ["manifest", "plot:fig2", "typst:html", "typst:pdf"]
    );
}

#[test]
#[ignore = "needs the shell version's tools"]
fn skipped_scripts_notice_every_change() {
    let project = Project::new("stamps");
    project.prov(&["verify"]).good();
    project.prov(&["verify"]).good();
    assert!(project.ran().is_empty(), "{:?}", project.ran());
    let check = |change: &dyn Fn(), wanted: &[&str]| {
        change();
        project.prov(&["verify"]).good();
        let ran = project.ran();
        assert!(
            wanted.iter().all(|w| ran.iter().any(|r| r == w)),
            "{wanted:?} in {ran:?}"
        );
    };
    let comment = |file: &'static str| {
        let project = &project;
        move || project.append(file, "# a comment\n")
    };
    // The data contract. (The known-answer tests build with these files too.)
    check(
        &comment("data/sample_readings.schema"),
        &["contract", "kat"],
    );
    check(&comment("bin/prov-lib.sh"), &["kat"]);
    // The manifest.
    let manifest = project.bytes(&["build/provenance.json"]);
    check(
        &|| project.append("build/provenance.json", " "),
        &["manifest"],
    );
    check(
        &|| std::fs::remove_file(project.0.join("build/provenance.json")).unwrap(),
        &["manifest"],
    );
    assert!(project.bytes(&["build/provenance.json"]) == manifest);
    // The known-answer tests.
    check(&comment("kat/line/metrics.tsv"), &["kat"]);
    check(&comment("kat/oracle.awk"), &["kat"]);
    check(&comment("prov.toml"), &["kat"]);
    check(&|| project.append("build/kat.json", " "), &["kat"]);
    // A script. The gate then refuses, because the results lock names it.
    project.append("plots/fig1.gp", "# a comment\n");
    let done = project.prov(&["verify"]);
    assert_eq!(done.code, 1);
    done.says("results lock: changed: source plots/fig1.gp");
    assert_eq!(
        project.ran(),
        ["kat", "manifest", "plot:fig1", "typst:html", "typst:pdf"]
    );
    // The data itself: a row that breaks the contract. A field too many counts.
    project.append("data/sample_readings.csv", "alpha,3,14,72\n");
    let done = project.prov(&["verify"]);
    done.says("line 128: has 4 fields; the header has 3");
    assert_eq!(project.prov(&["verify"]).code, 1);
    assert!(
        project
            .findings()
            .keys()
            .any(|key| key.starts_with("data-contract"))
    );
}

#[test]
#[ignore = "needs the shell version's tools"]
fn failures_are_all_reported() {
    let project = Project::new("failures");
    project.append("queries/sensor_stats.sql", "SELECT nothing FROM nowhere;\n");
    project.append("plots/fig2.gp", "plot nonsense(\n");
    let done = project.prov(&["verify"]);
    assert_eq!(done.code, 1);
    done.says("prov-pdf: FAILED query:sensor_stats\n");
    done.says("prov-pdf: FAILED plot:fig2\n");
    done.says("prov-pdf: skipped manifest: it needs query:sensor_stats, which failed\n");
    done.says("prov-pdf: skipped typst:pdf: it needs query:sensor_stats, which failed\n");
    assert!(
        project.ran().contains(&"plot:fig1".to_string()),
        "independent steps finish"
    );
    let findings = project.findings();
    assert!(
        findings.contains_key("step query:sensor_stats"),
        "{findings:?}"
    );
    assert!(findings.contains_key("step plot:fig2"), "{findings:?}");
    assert!(!project.0.join("build/paper.pdf").exists());
}

#[test]
#[ignore = "needs the shell version's tools"]
fn failures_before_the_steps_are_reported() {
    let project = Project::new("early");
    let break_and_check = |file: &str, from: &str, to: &str, key: &str, message: &str| {
        let before = project.read(file);
        project.replace(file, from, to);
        assert_eq!(project.prov(&["verify"]).code, 1);
        let findings = project.findings();
        let found = findings.iter().find(|(k, _)| k.starts_with(key));
        assert!(
            found.is_some_and(|(_, m)| m.contains(message)),
            "{key} {message} in {findings:?}"
        );
        project.write(file, &before);
    };
    let second = project
        .read("data/sample_readings.csv")
        .lines()
        .nth(1)
        .unwrap()
        .to_string();
    let empty = second.rsplit_once(',').unwrap().0.to_string() + ",";
    break_and_check(
        "data/sample_readings.csv",
        &(second + "\n"),
        &(empty + "\n"),
        "data-contract",
        "",
    );
    let reference = project.read("manuscript/references.tsv");
    let line = reference
        .lines()
        .find(|l| !l.starts_with('#') && l.contains("10."))
        .unwrap();
    let author = line.split('\t').nth(2).unwrap();
    break_and_check(
        "manuscript/references.tsv",
        line,
        &line.replace(author, "Nobody"),
        "reference-list",
        "Nobody",
    );
    break_and_check(
        "prov.toml",
        "stdin = \"build/fig1.tsv\"",
        "stdin = \"build/fig1.csv\"",
        "config prov.toml:",
        "no step makes \"build/fig1.csv\"; did you mean \"build/fig1.tsv\"?",
    );
    break_and_check(
        "prov.toml",
        "[\"gnuplot\", \"--version\"]",
        "[\"gunplot\"]",
        "config prov.toml:",
        "'gunplot' did not print a version; is it installed?",
    );
    project.prov(&["verify"]).good();
}

#[test]
#[ignore = "needs the shell version's tools"]
fn more_steps_and_datasets() {
    let project = Project::new("more");
    project.write(
        "scripts/two.sh",
        "tr a-z A-Z < \"$1\" > \"$2\"; wc -l < \"$1\" | tr -d ' ' > \"$3\"\n",
    );
    project.write("data/second.csv", "x,y\n1,2\n");
    let before = project.read("prov.toml");
    project.append(
        "prov.toml",
        "\n[dataset.second]\nfile = \"data/second.csv\"\nout = \"build/second.csv\"\n",
    );
    project.append(
        "prov.toml",
        &add_step(
            "make:two",
            "[\"sh\", \"scripts/two.sh\", \"build/second.csv\", \"{out1}\", \"{out2}\"]",
            "inputs = [\"scripts/two.sh\", \"build/second.csv\"]\nparams = { seed = \"7\" }\n\
         out = [{ path = \"build/upper.csv\", key = \"upper\" }, { path = \"build/lines\" }]",
        ),
    );
    project.append("prov.toml", &add_step(
        "make:metric", "[\"awk\", \"{ print \\\"second_lines\\\\t\\\" $1 }\"]",
        "stdin = \"build/lines\"\nout = { path = \"build/m.tsv\", key = \"m\", metrics = true }",
    ));
    // Known-answer tests build in a copy, which must have scripts/ too.
    let done = project.prov(&["verify"]).good();
    done.says("known-answer checks passed");
    assert_eq!(project.read("build/upper.csv"), "X,Y\n1,2\n");
    let metric =
        [".metrics.second_lines.value, (.artifacts | has(\"upper\")), (.artifacts | length)"];
    let ask = |query: &[&str]| {
        project
            .call("jq", &["-c", query[0], "build/provenance.json"])
            .good()
            .text
    };
    assert_eq!(ask(&metric), "\"2\"\ntrue\n10\n");
    assert_eq!(
        project.rows("SELECT name || '=' || value FROM params WHERE name = 'seed'"),
        ["seed=7"]
    );

    project.write("prov.toml", &before);
    project.prov(&["verify"]).good();
    assert_eq!(ask(&metric), "null\nfalse\n7\n");
}

#[test]
#[ignore = "needs the shell version's tools"]
fn order_and_number_of_workers_change_nothing() {
    let project = Project::new("workers");
    project.prov(&["build", "-j", "1"]).good();
    let (refs, files) = (project.refs(), project.bytes(&OUTPUTS));
    project.clear();
    project.prov(&["build", "-j8"]).good();
    assert_eq!(project.refs(), refs);
    assert!(project.bytes(&OUTPUTS) == files);
}

#[test]
#[ignore = "needs the shell version's tools"]
fn two_runs_take_turns_and_a_killed_one_does_no_harm() {
    let project = Project::new("turns");
    project.append(
        "prov.toml",
        &add_step(
            "slow",
            "[\"sh\", \"-c\", \"sleep 1; echo done\"]",
            "out = { path = \"build/slow\" }",
        ),
    );
    let start = || {
        let mut command = project.command(PROGRAM, &["build"]);
        command
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut killed = start();
    let wait = Instant::now();
    while !project.0.join("build/fig1.svg").exists() {
        assert!(wait.elapsed() < Duration::from_secs(30));
        std::thread::sleep(Duration::from_millis(5));
    }
    killed.kill().unwrap();
    killed.wait().unwrap();

    let (first, second) = (start(), start());
    let texts = [first, second].map(|child| {
        let output = child.wait_with_output().unwrap();
        let text = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success(), "{text}");
        text
    });
    let waited = texts
        .iter()
        .filter(|t| t.contains("waiting for another build"))
        .count();
    assert_eq!(waited, 1, "{texts:?}");
    assert_eq!(
        texts.iter().filter(|t| t.contains(" 0 run, ")).count(),
        1,
        "{texts:?}"
    );
    assert_eq!(project.read("build/slow"), "done\n");
    assert_eq!(project.rows("PRAGMA integrity_check"), ["ok"]);
}

#[test]
#[ignore = "needs the shell version's tools"]
fn wrong_commands() {
    let project = Project::new("usage");
    for (args, wanted) in [
        (&["build", "-j", "0"][..], "-j needs a number from 1"),
        (&["build", "-j"], "-j needs a value"),
        (&["build", "--jobs"], "unknown option --jobs"),
        (&["build", "build/none"], "nothing makes build/none"),
        (&["build", "--data", "none.csv"], "no such file: none.csv"),
        (&["verify", "build/fig1.svg"], "verify takes no PATH"),
        (&["accept", "build/fig1.svg"], "accept takes no PATH"),
        (&["build", "--both"], "--both is for verify"),
        (&["build", "--no-build"], "--no-build is for crate"),
        (&["crate", "a", "b"], "crate takes one FOLDER"),
        (&["list", "all"], "list steps, published or metrics"),
        (&["bulid"], "usage: prov-pdf build"),
    ] {
        let done = project.prov(args);
        assert_eq!(done.code, 2, "{args:?}: {}", done.text);
        done.says(wanted);
    }
    std::fs::remove_file(project.0.join("prov.toml")).unwrap();
    let done = project.prov(&["build"]);
    assert_eq!(done.code, 2);
    done.says("run this from the project's root");
}

#[test]
#[ignore = "needs the shell version's tools"]
fn both_gates_and_a_disagreement() {
    let project = Project::new("both");
    project
        .prov(&["verify", "--both"])
        .good()
        .says("verify: the shell gate agrees");
    let report = project.bytes(&["build/verify.json"]);
    assert!(project.bytes(&["build/verify.shell.json"]) == report);

    // They also agree on a bad paper and on a failed build.
    let paper = project.read("manuscript/paper.typ");
    project.append("manuscript/paper.typ", "\nA typed 14.79.\n");
    let done = project.prov(&["verify", "--both"]);
    assert_eq!(done.code, 1);
    done.says("verify: the shell gate agrees");
    project.write(
        "manuscript/paper.typ",
        &(paper.clone() + "\n#metric(\"slope_alhpa\")\n"),
    );
    let done = project.prov(&["verify", "--both"]);
    assert_eq!(done.code, 1);
    done.says("verify: the shell gate agrees");
    project.write("manuscript/paper.typ", &paper);

    // A shell gate that finds nothing wrong, or something else, is noticed.
    project.append("manuscript/paper.typ", "\nA typed 14.79.\n");
    let gate = project.read("bin/verify-manuscript");
    project.replace(
        "bin/verify-manuscript",
        "lint=${PROV_LINT:-error}",
        "lint=off",
    );
    let done = project.prov(&["verify", "--both"]);
    assert_eq!(done.code, 1);
    done.says("the two gates disagree: the paper fails in Rust and passes in the shell version");
    assert!(
        project.findings().contains_key("gate null"),
        "{:?}",
        project.findings()
    );
    project.write("manuscript/paper.typ", &paper);
    project.write(
        "bin/verify-manuscript",
        &gate.replacen("fails=0", "fails=1", 1),
    );
    let done = project.prov(&["verify", "--both"]);
    assert_eq!(done.code, 1);
    done.says("the paper passes in Rust and fails in the shell version");
    assert!(!done.text.contains("verify: OK"), "{}", done.text);
    // Without --both the shell gate has no say, and its old report goes.
    project.prov(&["verify"]).good();
    assert!(!project.0.join("build/verify.shell.json").exists());
}

#[test]
#[ignore = "needs the shell version's tools"]
fn accept_writes_the_lock_that_make_accept_writes() {
    let project = Project::new("accept");
    let lock = "manuscript/paper.lock";
    let original = project.read(lock);
    project.append("manuscript/paper.typ", "\nAt most #literal[7] units.\n");
    project
        .prov(&["verify"])
        .says("results lock: added: literal 7: 1");
    project
        .prov(&["accept"])
        .good()
        .says("verify: accepted: added: literal 7: 1");
    let ours = project.read(lock);
    assert_ne!(ours, original);
    project.prov(&["verify"]).good();
    project.write(lock, &original);
    project.call("make", &["accept"]).good();
    assert_eq!(project.read(lock), ours);

    // A paper with a problem changes nothing.
    project.append("manuscript/paper.typ", "\nA typed 14.79 and #literal[8].\n");
    assert_eq!(project.prov(&["accept"]).code, 1);
    assert_eq!(project.read(lock), ours);
}

/// Once the scripts' own results are stored, a verify works without the tools
/// that the shell versions of the manifest and the gate need.
#[test]
#[ignore = "needs the shell version's tools"]
fn manifest_and_gate_need_no_jq_sqlite_or_hash_tool() {
    let project = Project::new("tools");
    project.prov(&["verify"]).good();
    for tool in [
        "jq",
        "sqlite3",
        "b3sum",
        "sha256sum",
        "shasum",
        "openssl",
        "awk",
    ] {
        // The runner still asks the pipeline's own tools for their versions.
        let real = project
            .call("sh", &["-c", &format!("command -v {tool}")])
            .text;
        let version = format!("[ \"$1\" != --version ] || exec {} \"$@\"", real.trim());
        let trap = format!("#!/bin/sh\n{version}\necho \"$0 was used\" >&2\nexit 99\n");
        project.write(&format!("traps/{tool}"), &trap);
    }
    project.call("chmod", &["-R", "+x", "traps"]).good();
    std::fs::remove_file(project.0.join("build/provenance.json")).unwrap();
    let path = std::env::var("PATH").unwrap();
    let path = format!("{}:{path}", project.0.join("traps").display());
    let verify = || {
        // The runner puts .toolchain first when there is one; copies have none.
        let output = project
            .command(PROGRAM, &["verify"])
            .env("PATH", &path)
            .output()
            .unwrap();
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{text}");
        assert!(!text.contains("was used"), "{text}");
        text
    };
    assert!(verify().contains("emit-manifest: wrote"));
    // The contract and the known-answer tests too. The sample's own steps use
    // sqlite3, and its oracle is an awk program.
    for used in ["sqlite3", "awk"] {
        std::fs::remove_file(project.0.join("traps").join(used)).unwrap();
    }
    std::fs::remove_file(project.0.join("build/.runner")).unwrap();
    let text = verify();
    assert!(
        text.contains("check-data: ") && text.contains("known-answer checks passed"),
        "{text}"
    );
}

#[test]
#[ignore = "needs the shell version's tools"]
fn references_and_crate() {
    let project = Project::new("crate");
    let done = project.prov(&["references"]).good();
    done.says("manuscript/references.json unchanged");
    // It builds first, and describes the same crate as `make crate`.
    project
        .prov(&["crate"])
        .good()
        .says("build-crate: wrote dist/crate");
    let metadata = "dist/crate/ro-crate-metadata.json";
    let made = std::fs::read_to_string(project.0.join(metadata)).unwrap();
    project.call("make", &["crate"]).good();
    let shell = std::fs::read_to_string(project.0.join(metadata)).unwrap();
    // The database holds the times of the builds, and make adds to it.
    let same = |text: &str| -> Vec<String> {
        let mut text: serde_json::Value = serde_json::from_str(text).unwrap();
        for entity in text["@graph"].as_array_mut().unwrap() {
            if entity["@id"] == "provenance.db" {
                entity["contentSize"].take();
            }
        }
        serde_json::to_string_pretty(&text)
            .unwrap()
            .lines()
            .map(String::from)
            .collect()
    };
    assert_eq!(same(&made), same(&shell));
    // A failed build leaves the crate as it was.
    project.append("data/sample_readings.csv", "alpha,3,14,72\n");
    assert_eq!(project.prov(&["crate"]).code, 1);
    assert_eq!(
        std::fs::read_to_string(project.0.join(metadata)).unwrap(),
        shell
    );
}
