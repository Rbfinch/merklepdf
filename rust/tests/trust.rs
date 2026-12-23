//! Whether the results that a paper rests on can be trusted: steps see only what
//! they declare, `mpdf reproduce` finds steps that vary, the order of rows does
//! not matter when the project says so, and relaxed checks show.
//!
//! Each test changes a new paper from `mpdf init`.

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::project;
use serde_json::Value;

const PROGRAM: &str = env!("CARGO_BIN_EXE_mpdf");
const SUMMARY: &str = r#"inputs = ["build/data.csv", "analysis/summary.awk"]"#;

struct Paper(PathBuf);

struct Done {
    ok: bool,
    said: String,
}

impl Paper {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("mpdf-trust-{}-{name}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let paper = Self(folder);
        assert!(paper.run(&["init", "."]).ok);
        let tools = project().join(".toolchain");
        if tools.is_dir() {
            let tools = tools.canonicalize().unwrap();
            std::os::unix::fs::symlink(tools, paper.0.join(".toolchain")).unwrap();
        }
        paper
    }

    fn run_with(&self, args: &[&str], settings: &[(&str, &str)]) -> Done {
        let mut command = Command::new(PROGRAM);
        command.args(args).current_dir(&self.0);
        let done = command.envs(settings.iter().copied()).output().unwrap();
        let said = [done.stdout, done.stderr].concat();
        Done {
            ok: done.status.success(),
            said: String::from_utf8_lossy(&said).into_owned(),
        }
    }

    fn run(&self, args: &[&str]) -> Done {
        self.run_with(args, &[])
    }

    fn good(&self, args: &[&str]) -> String {
        let done = self.run(args);
        assert!(done.ok, "{args:?}: {}", done.said);
        done.said
    }

    fn read(&self, file: &str) -> String {
        let text = std::fs::read(self.0.join(file)).unwrap();
        String::from_utf8_lossy(&text).into_owned()
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap();
    }

    fn change(&self, file: &str, from: &str, to: &str) {
        let text = self.read(file);
        assert_eq!(text.matches(from).count(), 1, "{file}: {from}");
        self.write(file, &text.replace(from, to));
    }

    fn json(&self, file: &str) -> Value {
        serde_json::from_str(&self.read(file)).unwrap()
    }

    /// The findings that are errors, as `check key`.
    fn errors(&self) -> Vec<String> {
        let report = self.json("build/verify.json");
        let findings = report["findings"].as_array().unwrap().iter();
        findings
            .filter(|f| f["severity"] == "error")
            .map(|f| format!("{} {}", f["check"], f["key"]).replace('"', ""))
            .collect()
    }

    fn hint(&self, file: &str, check: &str) -> String {
        let report = self.json(file);
        let findings = report["findings"].as_array().unwrap();
        let finding = findings.iter().find(|f| f["check"] == check);
        let finding = finding.unwrap_or_else(|| panic!("no {check}: {findings:?}"));
        finding["hint"].as_str().unwrap().into()
    }
}

impl Drop for Paper {
    fn drop(&mut self) {
        // The path is always one this test created, under the temp directory.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn a_file_that_is_not_declared_fails_the_build() {
    let paper = Paper::new("undeclared");
    paper.good(&["accept"]);
    let toml = paper.read("mpdf.toml");
    let with = |more: &str| {
        let step = "\n[step.hidden]\nrun = [\"cat\", \"analysis/notes.txt\"]\n";
        let out = "out = { path = \"build/hidden.txt\" }\n";
        paper.write("mpdf.toml", &format!("{toml}{step}{more}{out}"));
    };
    paper.write("analysis/notes.txt", "one\n");
    with("");
    assert!(!paper.run(&["verify"]).ok);
    let errors = paper.errors();
    assert!(errors.contains(&"step hidden".into()), "{errors:?}");
    let hint = paper.hint("build/verify.json", "step");
    let wanted = r#"[step.hidden] does not declare "analysis/notes.txt""#;
    assert!(hint.starts_with(wanted), "{hint}");
    assert!(hint.contains("add it to inputs"), "{hint}");

    // The opt-out runs it in the project, and the report says so.
    with("isolate = false\n");
    paper.good(&["verify"]);
    let report = paper.json("build/verify.json");
    assert_eq!(report["not_isolated"], serde_json::json!(["hidden"]));

    with("inputs = [\"analysis/notes.txt\"]\n");
    paper.good(&["verify"]);
    assert_eq!(paper.json("build/verify.json")["not_isolated"], Value::Null);
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn a_chapter_that_is_not_declared_fails_the_build() {
    let paper = Paper::new("chapter");
    paper.good(&["accept"]);
    paper.write("manuscript/more.typ", "More text.\n");
    let text = paper.read("manuscript/paper.typ");
    paper.write(
        "manuscript/paper.typ",
        &(text + "\n#include \"more.typ\"\n"),
    );
    assert!(!paper.run(&["verify"]).ok);
    let hint = paper.hint("build/verify.json", "step");
    let wanted = r#"[paper] does not declare "manuscript/more.typ""#;
    assert!(hint.starts_with(wanted), "{hint}");
    paper.change(
        "mpdf.toml",
        r#""manuscript/style.css"]"#,
        r#""manuscript/style.css", "manuscript/more.typ"]"#,
    );
    paper.good(&["verify"]);
    // Now a change to it is not missed.
    let before = std::fs::read(paper.0.join("build/paper.pdf")).unwrap();
    paper.write("manuscript/more.typ", "Other text.\n");
    paper.good(&["verify"]);
    let after = std::fs::read(paper.0.join("build/paper.pdf")).unwrap();
    assert!(before != after);
}

/// A script given by its path runs, a script beside it is named when it is
/// missing, and what a step does to its folder stays there.
#[test]
#[ignore = "needs typst and gnuplot"]
fn a_step_cannot_change_the_project() {
    let paper = Paper::new("folder");
    paper.write(
        "analysis/run.sh",
        "#!/bin/sh\nset -e\n. analysis/part.sh\necho more >> analysis/part.sh\n\
         mkdir -p build/scratch; echo x > left-behind\npwd >&2\necho \"$PWD\" >&2\n\
         awk -f analysis/summary.awk build/data.csv\n",
    );
    let mode = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(paper.0.join("analysis/run.sh"), mode).unwrap();
    paper.write("analysis/part.sh", "part=1\n");
    paper.change(
        "mpdf.toml",
        r#"run = ["awk", "-f", "analysis/summary.awk", "build/data.csv"]"#,
        r#"run = ["./analysis/run.sh"]"#,
    );
    let declare = |from: &str, to: &str| paper.change("mpdf.toml", from, to);
    declare(
        SUMMARY,
        r#"inputs = ["build/data.csv", "analysis/summary.awk", "analysis/run.sh"]"#,
    );
    assert!(!paper.run(&["build"]).ok);
    let log = paper.read("build/build.log");
    assert!(log.contains(r#"declare "analysis/part.sh""#), "{log}");
    declare(
        r#""analysis/run.sh"]"#,
        r#""analysis/run.sh", "analysis/part.sh"]"#,
    );
    paper.good(&["build"]);
    assert_eq!(paper.read("analysis/part.sh"), "part=1\n");
    assert!(!paper.0.join("left-behind").exists());
    assert!(!paper.0.join("build/scratch").exists());
    let left = std::fs::read_dir(paper.0.join(".cas/tmp")).unwrap().count();
    assert_eq!(left, 0);
    paper.good(&["build"]);
    let audit = Command::new(paper.0.join("bin/audit"))
        .current_dir(&paper.0)
        .output();
    assert!(audit.unwrap().status.success());
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn reproduce_names_the_steps_that_vary() {
    let paper = Paper::new("reproduce");
    let said = paper.good(&["reproduce"]);
    assert!(
        said.contains("reproduce: OK: 4 step(s) ran twice more"),
        "{said}"
    );
    let report = paper.json("build/reproduce.json");
    assert_eq!(report["ok"], true);
    assert_eq!(report["steps"][0]["step"], "summary");

    let extra = r#"
[step.dated]
run = ["date", "+%s"]
out = { path = "build/dated.txt" }

[step.hidden]
run = ["cat", "notes.txt"]
isolate = false
out = { path = "build/hidden.txt" }
"#;
    let toml = paper.read("mpdf.toml");
    paper.write("mpdf.toml", &(toml + extra));
    paper.write("notes.txt", "one");
    paper.good(&["build"]);
    let objects = || {
        let list = Command::new("find")
            .arg(paper.0.join(".cas/objects"))
            .output();
        list.unwrap().stdout.len()
    };
    let (stored, dated) = (objects(), paper.read("build/dated.txt"));
    paper.write("notes.txt", "two");
    let done = paper.run(&["reproduce"]);
    assert!(!done.ok);
    for wanted in [
        "step dated varies: build/dated.txt",
        "step hidden does not make its stored result again: build/hidden.txt",
        "2 of 6 step(s) failed",
    ] {
        assert!(done.said.contains(wanted), "{wanted}: {}", done.said);
    }
    let report = paper.json("build/reproduce.json");
    let bad = report["steps"].as_array().unwrap().iter();
    let bad: Vec<&Value> = bad
        .filter(|s| s["ok"] != true)
        .map(|s| &s["step"])
        .collect();
    assert_eq!(bad, ["dated", "hidden"]);
    assert_eq!(report["findings"].as_array().unwrap().len(), 2);
    // Nothing in the store changed.
    assert_eq!((objects(), paper.read("build/dated.txt")), (stored, dated));

    // Only some of the steps, and a wrong name.
    paper.good(&["reproduce", "-j", "2", "response", "typst:pdf"]);
    let done = paper.run(&["reproduce", "respons"]);
    assert!(
        done.said.contains("no step \"respons\"; known: summary,"),
        "{}",
        done.said
    );
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn the_order_of_rows_can_be_left_out() {
    let paper = Paper::new("sorted");
    paper.change(
        "mpdf.toml",
        "schema = \"data/doses.schema\"\n",
        "schema = \"data/doses.schema\"\nsort_rows = true\n",
    );
    paper.good(&["accept"]);
    let audit = |folder: Option<&str>| {
        let mut command = Command::new(paper.0.join("bin/audit"));
        let done = command.args(folder).current_dir(&paper.0).output().unwrap();
        let said = String::from_utf8_lossy(&[done.stdout, done.stderr].concat()).into_owned();
        assert!(done.status.success(), "{said}");
    };
    audit(None);
    let shown = || {
        let manifest = paper.json("build/provenance.json");
        let read = |file: &str| std::fs::read(paper.0.join(file)).unwrap();
        (manifest, read("build/paper.pdf"), read("build/data.csv"))
    };
    let before = shown();
    let original = || {
        let report = paper.json("build/verify.json");
        report["summary"]["sorted_datasets"]["dataset"]["original"].clone()
    };
    let first = original();

    let rows = paper.read("data/doses.csv");
    let (header, body) = rows.split_once('\n').unwrap();
    let mut body: Vec<&str> = body.lines().collect();
    body.reverse();
    let turned = format!("{header}\r\n{}\r\n", body.join("\r\n"));
    assert_ne!(turned, rows);
    paper.write("data/doses.csv", &turned);
    let said = paper.good(&["verify"]);
    assert!(shown() == before, "{said}");
    assert!(original().is_string() && original() != first);
    audit(None);
    paper.good(&["crate", "dist/crate"]);
    audit(Some("dist/crate"));

    // Another value is another dataset.
    let last = body[0].rsplit_once(',').unwrap();
    let other = turned.replacen(body[0], &format!("{},9.99", last.0), 1);
    paper.write("data/doses.csv", &other);
    assert!(!paper.run(&["verify"]).ok);
    assert!(shown().0["artifacts"]["dataset"]["hash"] != before.0["artifacts"]["dataset"]["hash"]);

    // Lines are those of the file as it is, and turning it off is noticed.
    paper.write("data/doses.csv", &turned.replacen(body[0], "9,x", 1));
    assert!(!paper.run(&["verify"]).ok);
    let errors = paper.errors();
    assert!(
        errors.contains(&"data-contract data/doses.csv:2".into()),
        "{errors:?}"
    );
    paper.write("data/doses.csv", &rows);
    paper.change("mpdf.toml", "sort_rows = true\n", "");
    paper.good(&["build"]);
    assert_eq!(paper.read("build/data.csv"), rows);
    paper.run(&["verify"]);
    let report = paper.json("build/verify.json");
    assert_eq!(report["summary"]["sorted_datasets"], Value::Null);
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn a_relaxed_check_shows_in_the_paper_and_the_lock() {
    let paper = Paper::new("relaxed");
    paper.good(&["accept"]);
    let lock = paper.read("manuscript/paper.lock");
    let html = || paper.read("build/paper.html");
    assert!(!html().contains("Relaxed checks"));
    for (setting, value, name) in [
        ("MPDF_LINT", "warn", "prose lint (warn)"),
        ("MPDF_HYGIENE", "off", "output checks (off)"),
        ("MPDF_KAT", "off", "known-answer tests (off)"),
        ("MPDF_RETRACTED", "warn", "retracted references (warn)"),
    ] {
        let relaxed = &[(setting, value)][..];
        assert!(!paper.run_with(&["verify"], relaxed).ok, "{setting}");
        assert_eq!(paper.errors(), [format!("lock check {setting}")]);
        assert!(html().contains(&format!("Relaxed checks: {name}")));
        let done = paper.run_with(&["accept"], relaxed);
        assert!(
            done.ok && done.said.contains(&format!("RELAXED: {name}")),
            "{}",
            done.said
        );
        let wanted = serde_json::json!([{"setting": setting, "value": value}]);
        assert_eq!(paper.json("build/verify.json")["relaxed"], wanted);
        assert!(
            paper
                .read("manuscript/paper.lock")
                .contains(&format!("check\t{setting}\t{value}\n"))
        );
        assert!(paper.run_with(&["verify"], relaxed).ok);
        // Without the setting, it is a difference again.
        assert!(!paper.run(&["verify"]).ok);
        paper.good(&["accept"]);
        assert_eq!(paper.read("manuscript/paper.lock"), lock);
        assert_eq!(paper.json("build/verify.json")["relaxed"], Value::Null);
    }
    // The lock cannot hold its own setting. Stricter is not relaxed.
    let off = &[("MPDF_LOCK", "off")][..];
    assert!(paper.run_with(&["verify"], off).ok);
    assert!(html().contains("Relaxed checks: results lock (off)"));
    let strict = &[("MPDF_KAT", "error"), ("MPDF_UNVERIFIED_REFS", "error")][..];
    assert!(paper.run_with(&["verify"], strict).ok);
    assert!(!html().contains("Relaxed checks"));

    // Helpers from before this cannot show it, and that is said.
    let helpers = paper.read("manuscript/mpdf.typ");
    paper.write(
        "manuscript/mpdf.typ",
        &helpers.replace("<prov-relaxed>", "<something-else>"),
    );
    let done = paper.run_with(&["verify"], off);
    assert!(
        done.ok
            && done
                .said
                .contains("WARN: the paper does not show that checks are relaxed"),
        "{}",
        done.said
    );
}

/// A registry with too many requests says nothing about the reference.
#[test]
fn a_busy_registry_is_not_a_wrong_reference() {
    use std::io::{Read, Write};
    let folder = std::env::temp_dir().join(format!("mpdf-trust-{}-busy", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let busy = Paper(folder);
    busy.write("refs.tsv", "key\t10.1/abc\tName\t2020\n");
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", server.local_addr().unwrap());
    std::thread::spawn(move || {
        for client in server.incoming().flatten() {
            let mut client = client;
            let _ = client.read(&mut [0; 4096]);
            let answer =
                "HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            let _ = client.write_all(answer.as_bytes());
        }
    });
    let done = busy.run_with(
        &["references", "refs.tsv", "refs.json"],
        &[("MPDF_DOI_RESOLVER", &address), ("no_proxy", "*")],
    );
    assert!(!done.ok);
    assert!(
        done.said.contains("(HTTP 429)") && !done.said.contains("mistyped"),
        "{}",
        done.said
    );
}
