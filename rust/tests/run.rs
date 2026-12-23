//! Tests of `mpdf build` and `mpdf verify`, each in its own copy of
//! this project.
//!
//! They need the tools of the sample pipeline and `jq`, so they are ignored by
//! default:
//!
//!     cargo test --release --test run -- --include-ignored

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::Answers;
use rusqlite::Connection;
use serde_json::{Value, json};

const PROGRAM: &str = env!("CARGO_BIN_EXE_mpdf");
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
        let dir = std::env::temp_dir().join(format!("mpdf-run-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for part in [
            "mpdf.toml",
            "toolchain.lock",
            "bin",
            "data",
            "queries",
            "plots",
            "analysis",
            "kat",
            "manuscript",
        ] {
            let copied = Command::new("cp")
                .arg("-R")
                .arg(common::real(&root.join(part)))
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
            "MPDF_DB",
            "MPDF_CAS",
            "MPDF_HASH",
            "MPDF_FINDINGS",
            "MPDF_LOCK",
            "TOOLCHAIN",
            "FONT_DIR",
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

    fn mpdf(&self, args: &[&str]) -> Done {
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
            let (step, rest) = line.strip_prefix("put: ")?.split_once(" [")?;
            (rest.contains("] -> ")).then(|| step.to_string())
        });
        let mut steps: Vec<String> = steps.collect();
        if log.contains("manifest: wrote") {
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

/// Every step that made a current output, as it was recorded: its command,
/// inputs, outputs and settings. Left out are what depends on the versions of
/// the tools (hashes of inputs, version numbers) and the bibliography, which
/// had another command when the answers were saved.
fn steps(project: &Project) -> Value {
    let query = "SELECT DISTINCT step || '|' || lower(hex(action_hash))
                 FROM refs JOIN executions USING (action_hash) ORDER BY 1";
    let steps = project.rows(query).into_iter().filter_map(|row| {
        let (step, hash) = row.split_once('|').unwrap();
        if step == "bib:references" {
            return None;
        }
        let text = project.read(&format!(".cas/objects/{}/{hash}", &hash[..2]));
        let line = |line: &str| {
            if line.starts_with("in=") {
                return line.split_once('\t').unwrap().0.to_string();
            }
            for tool in ["sqlite3", "gnuplot", "typst", "fonts"] {
                if line.starts_with(&format!("param={tool}=")) {
                    return format!("param={tool}=...");
                }
            }
            line.to_string()
        };
        let mut lines: Vec<String> = text.lines().map(line).collect();
        if let Some(fonts) = lines.iter().position(|l| l == "arg=--font-path") {
            lines[fonts + 1] = "arg=...".into();
        }
        Some((step.to_string(), json!(lines)))
    });
    Value::Object(steps.collect())
}

/// The recorded steps are the saved answers, which `make` and its `.mk` files
/// gave.
#[track_caller]
fn same_steps(name: &str, options: &[&str], prepare: impl Fn(&Project)) {
    let project = Project::new(name);
    prepare(&project);
    let answers = Answers::open(&format!("steps/{name}"));
    project.mpdf(&[&["build"], options].concat()).good();
    answers.same("steps", steps(&project));
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn same_steps_plain() {
    same_steps("plain", &[], |_| {});
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn same_steps_with_claim_marks() {
    same_steps("marks", &["--claim-marks"], |_| {});
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn same_steps_with_other_data() {
    same_steps("data", &["--data", "other.csv"], |project| {
        // The same rows in another order: other bytes, but a paper that still builds.
        let text = project.read("data/sample_readings.csv");
        let mut lines: Vec<&str> = text.lines().collect();
        lines.swap(1, 2);
        project.write("other.csv", &(lines.join("\n") + "\n"));
    });
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn a_pinned_toolchain_is_used() {
    let project = Project::new("toolchain");
    {
        // A gnuplot that only exists here, and reports its own version.
        let script = "#!/bin/sh\n[ \"$1\" != --version ] || { echo 'gnuplot pinned 1'; exit; }\n\
                      PATH=${PATH#*:} exec gnuplot \"$@\"\n";
        project.write(".toolchain/bin/gnuplot", script);
        let path = project.0.join(".toolchain/bin/gnuplot");
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        if let Some(fonts) = merklepdf::project::font_dir(Path::new("/nonexistent")) {
            std::fs::create_dir(project.0.join(".toolchain/fonts")).unwrap();
            symlink(fonts, project.0.join(".toolchain/fonts/dejavu-test")).unwrap();
        }
    }
    project.mpdf(&["build"]).good();
    Answers::open("steps/toolchain").same("steps", steps(&project));
    let query = "SELECT DISTINCT value FROM params WHERE name = 'gnuplot'";
    assert_eq!(project.rows(query), ["gnuplot pinned 1"]);
    // The gate on its own also takes the pinned typst.
    let path = project.0.join(".toolchain/bin/typst");
    project.write(
        ".toolchain/bin/typst",
        "#!/bin/sh\necho pinned >&2\nexit 1\n",
    );
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    let done = project.mpdf(&["gate", "manuscript/paper.typ"]);
    assert_eq!(done.code, 1);
    done.says("pinned");
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn an_unknown_key_is_reported_at_its_line() {
    let project = Project::new("verify");
    project.mpdf(&["verify"]).good().says("verify: OK");
    // An unknown key in the paper stops the paper, and is reported at its line.
    project.append("manuscript/paper.typ", "\n#metric(\"slope_alhpa\")\n");
    {
        assert_eq!(project.mpdf(&["verify"]).code, 1);
        let findings = project.findings();
        assert_eq!(findings.len(), 1, "{findings:?}");
        let (key, message) = findings.first_key_value().unwrap();
        assert!(key.contains("manuscript/paper.typ:"), "{key}");
        assert!(message.contains("did you mean 'slope_alpha'"), "{message}");
    }
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn only_changed_content_runs_again() {
    let project = Project::new("edits");
    project.mpdf(&["build"]).good();
    let nothing: [&str; 0] = [];

    project
        .mpdf(&["build"])
        .good()
        .says("0 run, 11 already up to date");
    let touch =
        "find data queries plots analysis manuscript bin mpdf.toml build -type f -exec touch {} +";
    project.call("sh", &["-c", touch]).good();
    project.append("mpdf.toml", "# a comment\n");
    project.mpdf(&["build"]).good();
    assert_eq!(project.ran(), nothing);

    project.append("queries/sensor_stats.sql", "-- a comment\n");
    project.mpdf(&["build"]).good();
    assert_eq!(
        project.ran(),
        ["manifest", "query:sensor_stats", "typst:html", "typst:pdf"]
    );

    // Only a chosen output and what it needs.
    project.append("plots/fig1.gp", "# a comment\n");
    project.append("plots/fig2.gp", "# a comment\n");
    project
        .mpdf(&["build", "build/fig1.svg"])
        .good()
        .says("1 run, 2 already up to date");
    assert_eq!(project.ran(), ["plot:fig1"]);
    project.mpdf(&["build"]).good();
    assert_eq!(
        project.ran(),
        ["manifest", "plot:fig2", "typst:html", "typst:pdf"]
    );
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn skipped_scripts_notice_every_change() {
    let project = Project::new("stamps");
    project.mpdf(&["verify"]).good();
    project.mpdf(&["verify"]).good();
    assert!(project.ran().is_empty(), "{:?}", project.ran());
    let check = |change: &dyn Fn(), wanted: &[&str]| {
        change();
        project.mpdf(&["verify"]).good();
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
    check(&comment("bin/audit"), &["kat"]);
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
    check(&comment("mpdf.toml"), &["kat"]);
    check(&|| project.append("build/kat.json", " "), &["kat"]);
    // A script. The gate then refuses, because the results lock names it.
    project.append("plots/fig1.gp", "# a comment\n");
    let done = project.mpdf(&["verify"]);
    assert_eq!(done.code, 1);
    done.says("results lock: changed: source plots/fig1.gp");
    assert_eq!(
        project.ran(),
        ["kat", "manifest", "plot:fig1", "typst:html", "typst:pdf"]
    );
    // The data itself: a row that breaks the contract. A field too many counts.
    project.append("data/sample_readings.csv", "alpha,3,14,72\n");
    let done = project.mpdf(&["verify"]);
    done.says("line 128: has 4 fields; the header has 3");
    assert_eq!(project.mpdf(&["verify"]).code, 1);
    assert!(
        project
            .findings()
            .keys()
            .any(|key| key.starts_with("data-contract"))
    );
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn failures_are_all_reported() {
    let project = Project::new("failures");
    project.append("queries/sensor_stats.sql", "SELECT nothing FROM nowhere;\n");
    project.append("plots/fig2.gp", "plot nonsense(\n");
    // The message names the same step also when the other one fails first.
    let text = project.read("mpdf.toml");
    let slow = text.replacen(
        "run = [\"sqlite3\",",
        "run = [\"sh\", \"-c\", \"sleep 0.3; exec sqlite3 \\\"$@\\\"\", \"-\",",
        9,
    );
    assert_ne!(text, slow);
    project.write("mpdf.toml", &slow);
    let done = project.mpdf(&["verify", "-j", "8"]);
    assert_eq!(done.code, 1);
    done.says("mpdf: FAILED query:sensor_stats\n");
    done.says("mpdf: FAILED plot:fig2\n");
    done.says("mpdf: skipped manifest: it needs query:sensor_stats, which failed\n");
    done.says("mpdf: skipped typst:pdf: it needs query:sensor_stats, which failed\n");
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
#[ignore = "needs the pipeline's tools"]
fn failures_before_the_steps_are_reported() {
    let project = Project::new("early");
    let break_and_check = |file: &str, from: &str, to: &str, key: &str, message: &str| {
        let before = project.read(file);
        project.replace(file, from, to);
        assert_eq!(project.mpdf(&["verify"]).code, 1);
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
        "mpdf.toml",
        "stdin = \"build/fig1.tsv\"",
        "stdin = \"build/fig1.csv\"",
        "config mpdf.toml:",
        "no step makes \"build/fig1.csv\"; did you mean \"build/fig1.tsv\"?",
    );
    break_and_check(
        "mpdf.toml",
        "[\"gnuplot\", \"--version\"]",
        "[\"gunplot\"]",
        "config mpdf.toml:",
        "'gunplot' did not print a version; is it installed?",
    );
    project.mpdf(&["verify"]).good();
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn more_steps_and_datasets() {
    let project = Project::new("more");
    project.write(
        "scripts/two.sh",
        "tr a-z A-Z < \"$1\" > \"$2\"; wc -l < \"$1\" | tr -d ' ' > \"$3\"\n",
    );
    project.write("data/second.csv", "x,y\n1,2\n");
    let before = project.read("mpdf.toml");
    project.append(
        "mpdf.toml",
        "\n[dataset.second]\nfile = \"data/second.csv\"\nout = \"build/second.csv\"\n",
    );
    project.append(
        "mpdf.toml",
        &add_step(
            "make:two",
            "[\"sh\", \"scripts/two.sh\", \"build/second.csv\", \"{out1}\", \"{out2}\"]",
            "inputs = [\"scripts/two.sh\", \"build/second.csv\"]\nparams = { seed = \"7\" }\n\
         out = [{ path = \"build/upper.csv\", key = \"upper\" }, { path = \"build/lines\" }]",
        ),
    );
    project.append("mpdf.toml", &add_step(
        "make:metric", "[\"awk\", \"{ print \\\"second_lines\\\\t\\\" $1 }\"]",
        "stdin = \"build/lines\"\nout = { path = \"build/m.tsv\", key = \"m\", metrics = true }",
    ));
    // Known-answer tests build in a copy, which must have scripts/ too.
    let done = project.mpdf(&["verify"]).good();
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
    assert_eq!(ask(&metric), "\"2\"\ntrue\n11\n");
    assert_eq!(
        project.rows("SELECT name || '=' || value FROM params WHERE name = 'seed'"),
        ["seed=7"]
    );

    project.write("mpdf.toml", &before);
    project.mpdf(&["verify"]).good();
    assert_eq!(ask(&metric), "null\nfalse\n8\n");
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn order_and_number_of_workers_change_nothing() {
    let project = Project::new("workers");
    project.mpdf(&["build", "-j", "1"]).good();
    let (refs, files) = (project.refs(), project.bytes(&OUTPUTS));
    project.clear();
    project.mpdf(&["build", "-j8"]).good();
    assert_eq!(project.refs(), refs);
    assert!(project.bytes(&OUTPUTS) == files);
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn two_runs_take_turns_and_a_killed_one_does_no_harm() {
    let project = Project::new("turns");
    project.append(
        "mpdf.toml",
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
#[ignore = "needs the pipeline's tools"]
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
        (&["build", "--no-build"], "--no-build is for crate"),
        (&["crate", "a", "b"], "crate takes one FOLDER"),
        (&["list", "all"], "list steps, published or metrics"),
        (&["bulid"], "usage: mpdf init"),
    ] {
        let done = project.mpdf(args);
        assert_eq!(done.code, 2, "{args:?}: {}", done.text);
        done.says(wanted);
    }
    std::fs::remove_file(project.0.join("mpdf.toml")).unwrap();
    let done = project.mpdf(&["build"]);
    assert_eq!(done.code, 2);
    done.says("run this from the project's root");
}

#[test]
#[ignore = "needs the pipeline's tools"]
fn accept_writes_the_lock() {
    let project = Project::new("accept");
    let lock = "manuscript/paper.lock";
    let original = project.read(lock);
    project.append(
        "manuscript/paper.typ",
        "\nAt most #literal(reason: \"by hand\")[7] units.\n",
    );
    project
        .mpdf(&["verify"])
        .says("results lock: added: literal 7: 1 (by hand)");
    project
        .mpdf(&["accept"])
        .good()
        .says("verify: accepted: added: literal 7: 1 (by hand)");
    let ours = project.read(lock);
    assert_ne!(ours, original);
    assert!(ours.contains("literal\t7\t1 (by hand)\n"), "{ours}");
    project.mpdf(&["verify"]).good();

    // A paper with a problem changes nothing.
    project.append(
        "manuscript/paper.typ",
        "\nA typed 14.79 and #literal(reason: \"by hand\")[8].\n",
    );
    assert_eq!(project.mpdf(&["accept"]).code, 1);
    assert_eq!(project.read(lock), ours);
}

/// The program itself needs none of these tools.
#[test]
#[ignore = "needs the pipeline's tools"]
fn manifest_and_gate_need_no_jq_sqlite_or_hash_tool() {
    let project = Project::new("tools");
    project.mpdf(&["verify"]).good();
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
    assert!(verify().contains("manifest: wrote"));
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
#[ignore = "needs the pipeline's tools"]
fn references_and_crate() {
    let project = Project::new("crate");
    let done = project.mpdf(&["references"]).good();
    done.says("manuscript/references.json unchanged");
    // It builds first.
    project
        .mpdf(&["crate"])
        .good()
        .says("crate: wrote dist/crate");
    let metadata = "dist/crate/ro-crate-metadata.json";
    let made = std::fs::read_to_string(project.0.join(metadata)).unwrap();
    // A failed build leaves the crate as it was.
    project.append("data/sample_readings.csv", "alpha,3,14,72\n");
    assert_eq!(project.mpdf(&["crate"]).code, 1);
    assert_eq!(
        std::fs::read_to_string(project.0.join(metadata)).unwrap(),
        made
    );
}
