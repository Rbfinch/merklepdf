//! `prov-pdf crate`: every file is a copy of the project's, and the metadata,
//! the messages and the list of files are the saved answers (see
//! `common::Answers`). Needs a built project (`prov-pdf verify`):
//!
//!     cargo test --release --test crate -- --include-ignored

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Output;

use common::{Answers, Copy, PROGRAM};
use rusqlite::Connection;
use serde_json::{Value, json};

const FOLDERS: &str = "bin data kat manuscript none plots queries";

fn run(copy: &Copy, to: &str, set: &[(&str, &str)]) -> Output {
    copy.command(PROGRAM)
        .args(["crate", "--no-build"])
        .arg(to)
        .env("CRATE_DIRS", FOLDERS)
        .envs(set.iter().copied())
        .output()
        .unwrap()
}

/// Every file of a crate, with its access. The database is compared by content.
fn files(folder: &Path, start: &str, found: &mut BTreeMap<String, (u32, Vec<u8>)>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let entry = entry.unwrap();
        let name = format!("{start}{}", entry.file_name().display());
        let path = entry.path();
        if path.is_dir() {
            files(&path, &format!("{name}/"), found);
            continue;
        }
        let mode = path.metadata().unwrap().permissions().mode();
        let content = if name == "provenance.db" {
            dump(&path).into_bytes()
        } else {
            std::fs::read(&path).unwrap()
        };
        found.insert(name, (mode, content));
    }
}

/// Everything in a database, as text.
fn dump(path: &Path) -> String {
    let db = Connection::open(path).unwrap();
    let texts = |query: &str| -> Vec<String> {
        let mut query = db.prepare(query).unwrap();
        let rows = query.query_map([], |r| r.get(0)).unwrap();
        rows.map(Result::unwrap).collect()
    };
    let mut text = texts("PRAGMA integrity_check").join("\n");
    text += &texts("SELECT sql FROM sqlite_schema ORDER BY name").join("\n");
    for table in texts("SELECT name FROM sqlite_schema WHERE type = 'table' ORDER BY name") {
        let columns = texts(&format!("SELECT name FROM pragma_table_info('{table}')"));
        let columns: Vec<_> = columns.iter().map(|c| format!("quote({c})")).collect();
        let query = format!(
            "SELECT {} FROM {table} ORDER BY 1",
            columns.join(" || ',' || ")
        );
        text += &texts(&query).join("\n");
    }
    text
}

/// Compare a crate with the saved answer. Returns its metadata.
#[track_caller]
fn same(copy: &Copy, answers: &Answers, set: &[(&str, &str)]) -> String {
    let to = "made/crate";
    let output = run(copy, to, set);
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{said}");
    let mut found = BTreeMap::new();
    files(&copy.path(to), "", &mut found);
    assert!(found.len() > 40, "only {} files", found.len());
    let database = dump(&copy.path("provenance.db"));
    assert!(found["provenance.db"].1 == database.into_bytes());
    // Every file is a copy of the project's, apart from these two.
    let mask = copy.masked();
    let text = copy.read("made/crate/ro-crate-metadata.json");
    let mut metadata: Value = serde_json::from_str(&mask(&text)).unwrap();
    for entity in metadata["@graph"].as_array_mut().unwrap() {
        if entity["@id"] == "provenance.db" {
            entity["contentSize"].take();
        }
    }
    let list = found.iter().map(|(name, (mode, content))| {
        let from = match name.split_once("cas/") {
            Some(("", hash)) => format!(".cas/objects/{}/{hash}", &hash[..2]),
            _ if name.starts_with("paper.") || name == "provenance.json" => format!("build/{name}"),
            _ => name.clone(),
        };
        let source = std::fs::read(copy.path(&from)).ok();
        let what = match name.as_str() {
            "provenance.db" => "the database".to_string(),
            "ro-crate-metadata.json" => "the metadata".to_string(),
            _ if source.as_ref() == Some(content) => "a copy".to_string(),
            _ => String::from_utf8_lossy(content).into_owned(),
        };
        json!(format!("{mode:o} {} {what}", mask(name)))
    });
    answers.next(
        json!({"messages": said.replace(to, "TO"), "files": list.collect::<Vec<_>>(), "metadata": metadata}),
    );
    text
}

#[test]
#[ignore = "needs a built project"]
fn same_crate() {
    let copy = Copy::new("crate");
    let answers = Answers::open("crate/same");
    let text = same(&copy, &answers, &[]);
    assert!(text.contains("\"datePublished\": \"1970-01-01T00:00:00Z\""));
    // Again, over the first one, with another date and fewer sources.
    copy.remove("toolchain.lock");
    copy.remove("prov.toml");
    let text = same(&copy, &answers, &[("SOURCE_DATE_EPOCH", "1700000000")]);
    assert!(text.contains("\"datePublished\": \"2023-11-14T22:13:20Z\""));
    // The usual folders, when none are given.
    copy.run(PROGRAM, &["crate", "--no-build", "made/default"]);
    let same_text = copy.read("made/default/ro-crate-metadata.json");
    assert_eq!(
        same_text.replace("1970-01-01T00:00:00Z", "2023-11-14T22:13:20Z"),
        text
    );
}

#[test]
#[ignore = "needs a built project"]
fn sha256_store() {
    let copy = Copy::new("crate-sha256");
    let answers = Answers::open("crate/sha256");
    for old in ["build", ".cas"] {
        std::fs::remove_dir_all(copy.path(old)).unwrap();
    }
    copy.remove("provenance.db");
    let output = copy
        .command(PROGRAM)
        .args(["build"])
        .env("PROV_HASH", "sha256")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(same(&copy, &answers, &[]).contains("\"identifier\": \"sha256:"));
}

#[test]
#[ignore = "needs a built project"]
fn refusals() {
    let copy = Copy::new("crate-refusals");
    let fails = |to: &str, message: &str| {
        let output = run(&copy, to, &[]);
        let said = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(1), "{said}");
        assert!(said.contains(message), "no {message:?} in {said}");
    };
    // Someone's own folder is not deleted, and nothing is left beside it.
    copy.write("mine/notes.txt", "keep");
    fails("mine", "mine holds other files");
    fails("mine/notes.txt", "could not use mine/notes.txt");
    fails("", "must be a folder of its own");
    assert_eq!(copy.read("mine/notes.txt"), "keep");
    // An empty folder is used, and a failure leaves the earlier crate alone.
    std::fs::create_dir(copy.path("empty")).unwrap();
    copy.run(PROGRAM, &["crate", "--no-build", "empty/"]);
    let before = copy.read("empty/ro-crate-metadata.json");
    copy.remove(&copy.object("fig1"));
    fails("empty", "could not copy object");
    assert_eq!(copy.read("empty/ro-crate-metadata.json"), before);
    let beside = std::fs::read_dir(&copy.0).unwrap();
    assert!(
        !beside
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".tmp."))
    );
    std::fs::remove_file(copy.path("build/paper.html")).unwrap();
    fails(
        "out",
        "crate: error: missing build/paper.html; run 'prov-pdf build' first",
    );
    copy.remove("provenance.db");
    fails(
        "out",
        "crate: error: no provenance store; run 'prov-pdf build' first",
    );
}
