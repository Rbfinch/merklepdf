//! `mpdf init`: a new paper must pass every check as it is, and nothing that is
//! already there may change.

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::project;

const PROGRAM: &str = env!("CARGO_BIN_EXE_mpdf");

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("mpdf-init-{}-{name}", std::process::id()));
        std::fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn run(&self, folder: &str, program: &Path, args: &[&str]) -> Output {
        Command::new(program)
            .args(args)
            .current_dir(self.0.join(folder))
            .output()
            .unwrap()
    }

    fn init(&self, folder: &str) -> (Option<i32>, String) {
        let done = self.run("", Path::new(PROGRAM), &["init", folder]);
        let said = [done.stdout, done.stderr].concat();
        (done.status.code(), String::from_utf8(said).unwrap())
    }

    /// Every path below, folders too.
    fn paths(&self) -> Vec<String> {
        fn walk(folder: &Path, root: &Path, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                found.push(path.strip_prefix(root).unwrap().display().to_string());
                if path.is_dir() {
                    walk(&path, root, found);
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.0, &self.0, &mut found);
        found.sort();
        found
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // The path is always one this test created, under the temp directory.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn a_new_paper_passes_every_check() {
    let folder = Folder::new("new");
    let name = "papers/it's my paper";
    let (code, said) = folder.init(name);
    assert_eq!(code, Some(0), "{said}");
    assert!(said.contains(r"cd 'papers/it'\''s my paper'"), "{said}");
    let tools = project().join(".toolchain");
    if tools.is_dir() {
        let link = folder.0.join(name).join(".toolchain");
        std::os::unix::fs::symlink(tools.canonicalize().unwrap(), link).unwrap();
    }
    // Without a lock a paper is not verified: nobody has accepted its results.
    let program = Path::new(PROGRAM);
    let first = folder.run(name, program, &["verify"]);
    let said = String::from_utf8_lossy(&first.stderr).into_owned();
    assert_eq!(first.status.code(), Some(1), "{said}");
    assert!(said.contains("no results lock"), "{said}");
    assert!(said.contains("verify: 1 problem(s)"), "{said}");
    for command in ["accept", "verify"] {
        let done = folder.run(name, program, &[command]);
        let said = String::from_utf8_lossy(&done.stderr);
        assert!(done.status.success(), "{command}: {said}");
        assert!(!said.contains("WARN"), "{said}");
        assert!(!said.contains("verify: note"), "{said}");
    }
    let audit = folder.0.join(name).join("bin/audit");
    let done = folder.run(name, &audit, &[]);
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(done.status.success(), "{said}");
    assert!(said.starts_with("audit: OK"), "{said}");
    let mode = audit.metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o100, 0o100);
}

const GUIDE: &str = include_str!("../template/AGENTS.md");

/// An agent believes its guide, so every name in it must be real.
#[test]
fn the_guide_names_only_what_exists() {
    let folder = Folder::new("guide");
    assert_eq!(folder.init("paper").0, Some(0));
    let paper = folder.0.join("paper");
    let read = |path: &str| std::fs::read_to_string(paper.join(path)).unwrap();
    assert_eq!(read("AGENTS.md"), GUIDE);

    let usage = folder.run("", Path::new(PROGRAM), &["--help"]);
    let usage = String::from_utf8([usage.stdout, usage.stderr].concat()).unwrap();
    let helpers = read("manuscript/mpdf.typ");
    let name = |text: &str| -> String {
        let letter = |c: &char| c.is_ascii_alphanumeric() || *c == '-';
        text.chars().take_while(letter).collect()
    };
    let (mut commands, mut calls) = (0, 0);
    for code in GUIDE.split('`').skip(1).step_by(2) {
        if let Some(command) = code.strip_prefix("mpdf ") {
            commands += 1;
            let command = format!("mpdf {} ", name(command));
            assert!(usage.contains(&command), "{command}: {usage}");
        }
        for call in code.split('#').skip(1).filter(|c| !c.starts_with(' ')) {
            let call = name(call);
            if call.is_empty() || call == "import" {
                continue;
            }
            calls += 1;
            let defined = format!("#let {call}(");
            assert!(helpers.contains(&defined), "{call}");
        }
    }
    assert!(commands >= 6 && calls >= 10, "{commands} {calls}");
    // The example of a step is the one in the new paper.
    let toml = GUIDE.split("```toml\n").nth(1).unwrap();
    let toml = toml.split("```").next().unwrap();
    assert!(read("mpdf.toml").contains(toml), "{toml}");
    // The files it speaks of. Some are only there later.
    let later = [
        "manuscript/paper.lock",
        "manuscript/paper.review",
        "manuscript/paper.signatures/",
        "manuscript/references.json",
        "manuscript/references.tsv",
    ];
    for file in GUIDE.split(['`', '"', '(']).filter(|t| {
        let first = t.split('/').next().unwrap_or_default();
        ["analysis", "data", "manuscript"].contains(&first) && !t.contains([' ', '\n'])
    }) {
        assert!(
            later.contains(&file) || paper.join(file).exists(),
            "{file} is not in a new paper"
        );
    }
}

/// Follows "Adding a value" in the guide, up to where the author takes over.
#[test]
#[ignore = "needs typst and gnuplot"]
fn the_guide_leads_to_a_paper_the_author_can_accept() {
    let folder = Folder::new("follow");
    assert_eq!(folder.init("paper").0, Some(0));
    let paper = folder.0.join("paper");
    let tools = project().join(".toolchain");
    if tools.is_dir() {
        let tools = tools.canonicalize().unwrap();
        std::os::unix::fs::symlink(tools, paper.join(".toolchain")).unwrap();
    }
    let change = |file: &str, from: &str, to: &str| {
        let text = std::fs::read_to_string(paper.join(file)).unwrap();
        assert_eq!(text.matches(from).count(), 1, "{file}: {from}");
        std::fs::write(paper.join(file), text.replace(from, to)).unwrap();
    };
    let run = |command: &str| {
        let status = folder.run("paper", Path::new(PROGRAM), &[command]).status;
        let report = std::fs::read(paper.join("build/verify.json")).unwrap();
        let report: serde_json::Value = serde_json::from_slice(&report).unwrap();
        let findings = report["findings"].as_array().unwrap().iter();
        let errors = findings.filter(|f| f["severity"] == "error");
        let errors: Vec<String> = errors
            .map(|f| format!("{} {}", f["check"], f["key"]).replace('"', ""))
            .collect();
        (status.success(), errors)
    };
    assert_eq!(run("accept"), (true, vec![]));

    change(
        "analysis/summary.awk",
        "  sum[$1] += $2\n",
        "  sum[$1] += $2\n  if ($2 > largest) largest = $2\n",
    );
    change(
        "analysis/summary.awk",
        "END {\n",
        "END {\n  print \"largest\", largest, \"mm\", \"Largest reading\", \">=0\"\n",
    );
    change(
        "manuscript/paper.typ",
        "= Results\n",
        "= Results\n\nThe readings went up to 9.\n",
    );
    // A typed number is found, and so is a metric without a known answer.
    let (ok, errors) = run("verify");
    assert!(
        !ok && errors.contains(&"lint-number 9".into()),
        "{errors:?}"
    );
    change(
        "manuscript/paper.typ",
        "up to 9.",
        "up to #metric(\"largest\", unit: \"mm\").",
    );
    change(
        "kat/small/metrics.tsv",
        "rise\t6\n",
        "rise\t6\n# The largest of the readings above.\nlargest\t9\n",
    );
    let (ok, errors) = run("verify");
    assert!(!ok && !errors.is_empty(), "{errors:?}");
    assert!(errors.iter().all(|e| e.starts_with("lock ")), "{errors:?}");
    assert!(errors.contains(&"lock metric largest".into()), "{errors:?}");
    // The author's part.
    assert_eq!(run("accept"), (true, vec![]));
    assert_eq!(run("verify"), (true, vec![]));
}

#[test]
fn nothing_is_overwritten() {
    let folder = Folder::new("there");
    std::fs::create_dir_all(folder.0.join("mine/data")).unwrap();
    std::fs::write(folder.0.join("mine/README.md"), "my notes").unwrap();
    std::os::unix::fs::symlink("nowhere", folder.0.join("mine/mpdf.toml")).unwrap();
    let before = folder.paths();
    let (code, said) = folder.init("mine");
    assert_eq!(code, Some(1));
    assert!(
        said.contains("mine already has mpdf.toml, README.md; nothing was written"),
        "{said}"
    );
    assert_eq!(folder.paths(), before);
    // A failure halfway: a file is where a folder should be.
    std::fs::create_dir(folder.0.join("half")).unwrap();
    std::fs::write(folder.0.join("half/kat"), "a file").unwrap();
    let before = folder.paths();
    let (code, said) = folder.init("half");
    assert_eq!(code, Some(1));
    assert!(
        said.contains("could not write half/kat/small/data.csv"),
        "{said}"
    );
    assert_eq!(folder.paths(), before);
    // Other files in the folder are no problem.
    std::fs::create_dir(folder.0.join("other")).unwrap();
    std::fs::write(folder.0.join("other/notes.txt"), "mine").unwrap();
    assert_eq!(folder.init("other").0, Some(0));
    let notes = std::fs::read_to_string(folder.0.join("other/notes.txt"));
    assert_eq!(notes.unwrap(), "mine");
}

#[test]
fn mistakes_in_the_command() {
    let folder = Folder::new("mistakes");
    for args in [
        &["init"][..],
        &["init", ""],
        &["init", "-x"],
        &["init", "a", "b"],
    ] {
        let done = folder.run("", Path::new(PROGRAM), args);
        assert_eq!(done.status.code(), Some(2), "{args:?}");
        assert!(String::from_utf8(done.stderr).unwrap().contains("usage"));
    }
    assert!(folder.paths().is_empty());
    let done = folder.run("", Path::new(PROGRAM), &["--version"]);
    let said = String::from_utf8(done.stdout).unwrap();
    assert!(
        said.starts_with(concat!("mpdf ", env!("CARGO_PKG_VERSION"), " (with")),
        "{said}"
    );
}
