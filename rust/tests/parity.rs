//! Compares the Rust checks with `bin/verify-manuscript` on the same project.
//!
//! Each case runs in its own copy. The tests need a built project (`make
//! verify`) and the shell version's tools, so they are ignored by default:
//!
//!     cargo test --release -- --ignored

use std::path::{Path, PathBuf};
use std::process::Command;

use prov_pdf::world::{Options, ProjectWorld};
use prov_pdf::{compile, facts, verify};
use rusqlite::Connection;
use serde_json::Value;

const PAPER: &str = "manuscript/paper.typ";

fn project() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

/// A disposable copy of the built project.
struct Copy(PathBuf);

impl Copy {
    fn new(name: &str) -> Self {
        let source = project();
        assert!(
            source.join("build/facts.json").is_file(),
            "run `make verify` first"
        );
        let copy = std::env::temp_dir().join(format!("prov-parity-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&copy).unwrap();
        for item in [
            "bin",
            "manuscript",
            "build",
            "data",
            "queries",
            "plots",
            ".cas",
            "provenance.db",
        ] {
            let status = Command::new("cp")
                .arg("-a")
                .arg(source.join(item))
                .arg(&copy)
                .status();
            assert!(status.unwrap().success(), "could not copy {item}");
        }
        let toolchain = source.join(".toolchain");
        if toolchain.exists() {
            std::os::unix::fs::symlink(toolchain, copy.join(".toolchain")).unwrap();
        }
        Self(copy)
    }

    fn edit(&self, file: &str, from: &str, to: &str) {
        let path = self.0.join(file);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{file} does not contain {from}");
        std::fs::write(path, text.replacen(from, to, 1)).unwrap();
    }

    fn sql(&self, sql: &str) {
        let db = Connection::open(self.0.join("provenance.db")).unwrap();
        assert!(db.execute(sql, []).unwrap() > 0, "no rows changed: {sql}");
    }

    /// The stored object behind a published key.
    fn object(&self, key: &str) -> PathBuf {
        let text = std::fs::read_to_string(self.0.join("build/provenance.json")).unwrap();
        let manifest: Value = serde_json::from_str(&text).unwrap();
        self.0
            .join(manifest["artifacts"][key]["cas_path"].as_str().unwrap())
    }

    fn world(&self) -> ProjectWorld {
        ProjectWorld::new(&Options {
            root: self.0.clone(),
            document: PAPER.into(),
            font_dir: ProjectWorld::default_font_dir(&self.0),
            claim_marks: false,
        })
        .unwrap()
    }

    fn shell(&self) -> Vec<Value> {
        let path = std::env::var("PATH").unwrap();
        let path = format!("{}:{path}", self.0.join(".toolchain/bin").display());
        let output = Command::new("bin/verify-manuscript")
            .args(["--json", PAPER])
            .current_dir(&self.0)
            .envs([("LC_ALL", "C"), ("TZ", "UTC"), ("PROV_DB", "provenance.db")])
            .envs([("PROV_CAS", ".cas"), ("PATH", &path)])
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(&output.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&output.stderr)));
        let in_scope = |f: &&Value| verify::CHECKS.contains(&f["check"].as_str().unwrap());
        report["findings"]
            .as_array()
            .unwrap()
            .iter()
            .filter(in_scope)
            .cloned()
            .collect()
    }

    fn rust(&self) -> Vec<Value> {
        let report = verify::to_json(&verify::run(&self.world(), &self.0, PAPER).0);
        report["findings"].as_array().unwrap().clone()
    }

    /// Both versions report exactly the same findings, every field included.
    fn agree(&self, expected: &[&str]) {
        let order = |mut list: Vec<Value>| {
            list.sort_by_key(Value::to_string);
            list
        };
        let (shell, rust) = (order(self.shell()), order(self.rust()));
        assert_eq!(rust, shell, "Rust (left) and shell (right) differ");
        let mut checks: Vec<&str> = rust.iter().map(|f| f["check"].as_str().unwrap()).collect();
        checks.dedup();
        checks.sort();
        checks.dedup();
        assert_eq!(checks, expected);
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        // The path is always one this test created, under the temp directory.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn query_is_the_shell_versions_query() {
    let script = std::fs::read_to_string(project().join("bin/verify-manuscript")).unwrap();
    assert!(script.contains(&format!("q='{}'", facts::QUERY.trim_end())));
}

#[test]
#[ignore = "needs a built project"]
fn output_is_byte_identical() {
    let copy = Copy::new("bytes");
    let world = copy.world();
    let paper = compile::compile(&world).unwrap_or_else(|e| panic!("{}", e.0));
    let read = |name: &str| std::fs::read(copy.0.join("build").join(name)).unwrap();
    assert!(
        compile::pdf(&world, &paper).unwrap() == read("paper.pdf"),
        "the PDF differs"
    );
    assert!(
        compile::html(&world).unwrap().as_bytes() == read("paper.html"),
        "the HTML differs"
    );
    let expected: Value = serde_json::from_slice(&read("facts.json")).unwrap();
    assert_eq!(facts::collect(&world, &paper).unwrap(), expected);
}

#[test]
#[ignore = "needs a built project"]
fn clean_paper() {
    Copy::new("clean").agree(&[]);
}

#[test]
#[ignore = "needs a built project"]
fn unknown_metric() {
    let copy = Copy::new("metric");
    copy.edit(PAPER, "#metric(\"slope_beta\")", "#metric(\"slope_bata\")");
    copy.agree(&["compile"]);
}

#[test]
#[ignore = "needs a built project"]
fn unknown_metric_with_nothing_close() {
    let copy = Copy::new("far");
    copy.edit(
        PAPER,
        "#metric(\"slope_beta\")",
        "#metric(\"temperature_of_the_room\")",
    );
    copy.agree(&["compile"]);
}

#[test]
#[ignore = "needs a built project"]
fn unknown_reference() {
    let copy = Copy::new("reference");
    copy.edit(PAPER, "@wilkinson2016", "@wilkinson2061");
    copy.agree(&["compile"]);
}

#[test]
#[ignore = "needs a built project"]
fn syntax_error() {
    let copy = Copy::new("syntax");
    copy.edit(PAPER, "= Results\n", "= Results\n\n#metric(\"mean\"\n");
    copy.agree(&["compile"]);
}

#[test]
#[ignore = "needs a built project"]
fn false_claim() {
    let copy = Copy::new("claim");
    copy.edit(
        PAPER,
        "#claim(\"slope_gamma > slope_alpha",
        "#claim(\"slope_gamma < slope_alpha",
    );
    copy.agree(&["claim"]);
}

#[test]
#[ignore = "needs a built project"]
fn stale_citation() {
    let copy = Copy::new("stale");
    copy.sql(
        "UPDATE refs SET hash = (SELECT hash FROM refs WHERE name = 'build/fig2.svg')
         WHERE name = 'build/summary_stats.tsv'",
    );
    copy.agree(&["stale"]);
}

#[test]
#[ignore = "needs a built project"]
fn missing_path() {
    let copy = Copy::new("missing-path");
    copy.sql("DELETE FROM refs WHERE name = 'build/fig2.svg'");
    copy.agree(&["stale"]);
}

#[test]
#[ignore = "needs a built project"]
fn corrupted_object() {
    let copy = Copy::new("corrupt");
    let object = copy.object("summary_stats");
    let mut bytes = std::fs::read(&object).unwrap();
    bytes[0] ^= 1;
    std::fs::remove_file(&object).unwrap();
    std::fs::write(&object, bytes).unwrap();
    copy.agree(&["integrity"]);
}

#[test]
#[ignore = "needs a built project"]
fn missing_object() {
    let copy = Copy::new("missing-object");
    std::fs::remove_file(copy.object("sensor_stats")).unwrap();
    copy.agree(&["integrity"]);
}

#[test]
#[ignore = "needs a built project"]
fn failed_step() {
    let copy = Copy::new("failed");
    copy.sql("UPDATE executions SET exit_code = 3 WHERE step = 'query:fig1_summary'");
    copy.agree(&["execution"]);
}

#[test]
#[ignore = "needs a built project"]
fn unknown_artifact() {
    let copy = Copy::new("artifact");
    copy.sql(
        "DELETE FROM artifacts WHERE hash =
         (SELECT hash FROM refs WHERE name = 'build/fig2.svg')",
    );
    copy.agree(&["artifact"]);
}

/// Give the second figure a dataset of its own.
fn second_dataset(copy: &Copy) {
    copy.sql("INSERT INTO artifacts VALUES (zeroblob(32), 1, 'text/csv', 'dataset')");
    copy.sql(
        "UPDATE edges SET src = zeroblob(32) WHERE kind = 'in' AND label = 'build/data.csv'
         AND dst IN (SELECT action_hash FROM executions WHERE step = 'plot:fig2')",
    );
}

#[test]
#[ignore = "needs a built project"]
fn mixed_datasets() {
    let copy = Copy::new("mixed");
    second_dataset(&copy);
    copy.agree(&["dataset-root"]);
}

#[test]
#[ignore = "needs a built project"]
fn dataset_outside_the_allowed_list() {
    let copy = Copy::new("allowed");
    second_dataset(&copy);
    copy.edit(
        PAPER,
        "= Introduction\n",
        "#allow-datasets(\"dataset\")\n\n= Introduction\n",
    );
    copy.agree(&["dataset-root"]);
}

#[test]
#[ignore = "needs a built project"]
fn unknown_allowed_dataset() {
    let copy = Copy::new("allow-unknown");
    copy.edit(
        PAPER,
        "= Introduction\n",
        "#allow-datasets(\"datset\")\n\n= Introduction\n",
    );
    copy.agree(&["allow-datasets", "dataset-root"]);
}

#[test]
#[ignore = "needs a built project"]
fn unverified_figure() {
    let copy = Copy::new("figure");
    let figure = "#figure(image(\"/build/fig1.svg\", alt: \"A copy.\"), caption: [A copy.]) <fig:copy>\n\nSee @fig:copy.\n\n= Data\n";
    copy.edit(PAPER, "= Data\n", figure);
    copy.agree(&["figure-marker"]);
}

#[test]
#[ignore = "needs a built project"]
fn typst_warning() {
    let copy = Copy::new("warning");
    copy.edit(
        PAPER,
        "= Data\n",
        "#text(font: \"No Such Font\")[Plain words.]\n\n= Data\n",
    );
    copy.agree(&["typst-warning"]);
}

#[test]
#[ignore = "needs a built project"]
fn missing_manifest_and_store() {
    let copy = Copy::new("setup");
    std::fs::remove_file(copy.0.join("provenance.db")).unwrap();
    let findings = copy.rust();
    assert_eq!(findings[0]["check"], "setup");
}
