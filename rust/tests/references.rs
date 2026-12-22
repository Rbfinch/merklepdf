//! Compares `prov-pdf references` with `bin/fetch-references`: the snapshot,
//! the messages, the findings and the exit code. `curl` reads a folder of
//! answers, so nothing uses the network. Needs the shell version's tools:
//!
//!     cargo test --release --test references -- --include-ignored

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::{Answers, PROGRAM, project};
use serde_json::{Value, json};

struct Folder(PathBuf, Answers);

type Outcome = (Option<i32>, String, Option<String>, String);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("prov-refs-{}-{name}", std::process::id()));
        std::fs::create_dir_all(dir.join("doi/10.1")).unwrap();
        Self(dir, Answers::open(&format!("references/{name}")))
    }

    /// What the registry says about 10.1/NAME.
    fn answer(&self, name: &str, text: &str) {
        std::fs::write(self.0.join("doi/10.1").join(name), text).unwrap();
    }

    fn run(&self, rust: bool, args: &[&str], old: Option<&str>) -> Outcome {
        let snapshot = self.0.join("r.json");
        let _ = std::fs::remove_file(&snapshot);
        if let Some(old) = old {
            std::fs::write(&snapshot, old).unwrap();
        }
        let found = self.0.join("found/fetch-references.tsv");
        let _ = std::fs::remove_file(&found);
        let mut command = if rust {
            let mut command = Command::new(PROGRAM);
            command.arg("references");
            command
        } else {
            Command::new(project().join("bin/fetch-references"))
        };
        let output = command
            .args(args)
            .current_dir(&self.0)
            .envs([("LC_ALL", "C"), ("PROV_FINDINGS", "found")])
            .env(
                "PROV_DOI_RESOLVER",
                format!("file://{}/doi", self.0.display()),
            )
            .output()
            .unwrap();
        let messages = String::from_utf8(output.stderr).unwrap();
        (
            output.status.code(),
            messages
                .lines()
                .filter(|line| !line.starts_with("Illegal option") && !line.starts_with("jq: "))
                .map(|line| format!("{line}\n"))
                .collect(),
            std::fs::read_to_string(snapshot).ok(),
            std::fs::read_to_string(found).unwrap_or_default(),
        )
    }

    #[track_caller]
    fn same(&self, list: &str, args: &[&str], old: Option<&str>) -> Outcome {
        std::fs::write(self.0.join("r.tsv"), list).unwrap();
        let args: Vec<&str> = args.iter().copied().chain(["r.tsv", "r.json"]).collect();
        let (shell, rust) = (self.run(false, &args, old), self.run(true, &args, old));
        assert_eq!(
            rust, shell,
            "Rust (left) and shell (right) differ for {list:?}"
        );
        let folder = self.0.display().to_string();
        self.1.next(json!([
            shell.0,
            shell.1.replace(&folder, "FOLDER"),
            shell.2,
            shell.3.replace(&folder, "FOLDER")
        ]));
        rust
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // The path is always one this test created, under the temp directory.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "needs the shell version's tools"]
fn fixtures() {
    let folder = Folder::new("fixtures");
    let fixtures = project().join("tests/fixtures");
    let copied = Command::new("cp")
        .arg("-R")
        .arg(fixtures.join("doi/10.5555"))
        .arg(folder.0.join("doi"))
        .status();
    assert!(copied.unwrap().success());
    let list = std::fs::read_to_string(fixtures.join("references.tsv")).unwrap()
        + " \n\nretro\t10.5555/prov-pdf.test.3\tBabbage\t2018\tx";
    let (code, messages, snapshot, _) = folder.same(&list, &[], None);
    assert_eq!(code, Some(0), "{messages}");
    assert!(
        messages.contains("has an update notice (retraction)"),
        "{messages}"
    );
    assert!(messages.contains("(3 fetched, 0 kept)"), "{messages}");
    let snapshot = snapshot.unwrap();
    assert!(
        folder
            .same(&list, &[], Some(&snapshot))
            .1
            .contains("r.json unchanged (3 kept)")
    );
    assert!(
        folder
            .same(&list, &["-f"], Some(&snapshot))
            .1
            .contains("r.json unchanged (0 kept)")
    );
    // An older entry, one that is no longer listed, and another layout.
    let mut old: Value = serde_json::from_str(&snapshot).unwrap();
    old["10.5555/prov-pdf.test.1"]
        .as_object_mut()
        .unwrap()
        .remove("updates");
    old["10.1/gone"] = json!({"updates": []});
    let messages = folder.same(&list, &[], Some(&old.to_string())).1;
    assert!(messages.contains("(1 fetched, 2 kept)"), "{messages}");
    folder.same(&list, &[], Some("not JSON"));
    folder.same("# nothing\n", &[], Some(&snapshot));

    let fails = |list: &str, args: &[&str], message: &str| {
        let (code, messages, kept, _) = folder.same(list, args, Some(&snapshot));
        assert_eq!((code, kept.as_ref()), (Some(1), Some(&snapshot)));
        assert!(messages.contains(message), "no {message:?} in {messages}");
    };
    fails(
        "a\t10.1/none\n",
        &[],
        "a: DOI 10.1/none did not resolve at file://",
    );
    fails("a\t11.1/x\n", &[], "a: '11.1/x' is not a DOI");
    fails("a\t10.1\n", &[], "a: '10.1' is not a DOI");
    fails("a b\n", &[], "a b: '' is not a DOI");
    fails("\t10.1/x\n", &[], "10.1/x: '' is not a DOI");
    fails("", &["-x"], "error: usage: fetch-references [-f]");
    let missing = [false, true].map(|rust| folder.run(rust, &["none.tsv"], None));
    assert_eq!(missing[0], missing[1]);
    assert!(missing[1].1.contains("no reference list at none.tsv"));
}

#[test]
#[ignore = "needs the shell version's tools"]
fn metadata() {
    let folder = Folder::new("metadata");
    let doi = |name: &str| format!("10.1/{name}");
    let list = |name: &str| format!("key\t{}\tA\t2020\n", doi(name));
    // Good answers, in the shapes that registries use.
    for (i, fields) in [
        json!({}),
        json!({"title": ["A <i>title</i>\n with  <b\n>markup", "second"], "author": [
            {"family": "Å", "given": "B", "sequence": "first", "affiliation": []},
            {"literal": "A group"}, {"family": null}, null]}),
        json!({"title": [], "author": null, "issued": null, "container-title": null}),
        json!({"title": "a < b\u{a0}\u{2003}c", "author": false, "publisher": ""}),
        json!({"issued": {"date-parts": [[2020, 3, 1]]}, "volume": 12, "issue": "3-4", "page": "1-2"}),
        json!({"issued": {"date-parts": [[null]]}, "container-title": ["J. <sub>x</sub>"], "type": "a"}),
        json!({"issued": {}, "publisher": "P & Q", "type": "journal-article", "volume": ""}),
        json!({"issued": {"date-parts": [["2020", "1"]]}, "author": [{"literal": "L"}]}),
        json!({"updated-by": [
            {"type": "Expression of_Concern", "DOI": "10.1/Z", "label": "L", "source": "s",
             "updated": {"date-parts": [[2021, 2]]}},
            {"DOI": "10.1/b"}, {"type": "retraction", "DOI": "10.1/B", "label": "one"},
            {"type": "retraction", "DOI": "10.1/b", "label": "two"},
            {"type": "correction", "updated": {"date-parts": null}}, null]}),
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("good-{i}");
        let mut fields = fields;
        fields["DOI"] = doi(&name).to_uppercase().into();
        folder.answer(&name, &fields.to_string());
        let (code, messages, ..) = folder.same(&list(&name), &[], None);
        assert_eq!(code, Some(0), "{fields}: {messages}");
    }
    // Answers that are not metadata.
    for (i, text) in [
        "<html>",
        "[]",
        "\"x\"",
        "null",
        "{}",
        "{\"DOI\": 5}",
        "{\"DOI\": \"X\", \"title\": 5}",
        "{\"DOI\": \"X\", \"title\": [5]}",
        "{\"DOI\": \"X\", \"author\": [\"A\"]}",
        "{\"DOI\": \"X\", \"author\": 5}",
        "{\"DOI\": \"X\", \"issued\": [1]}",
        "{\"DOI\": \"X\", \"issued\": {\"date-parts\": []}}",
        "{\"DOI\": \"X\", \"issued\": {\"date-parts\": [5]}}",
        "{\"DOI\": \"X\", \"updated-by\": [5]}",
        "{\"DOI\": \"X\", \"updated-by\": [{\"type\": 5}]}",
        "{\"DOI\": \"X\", \"updated-by\": [{\"updated\": 5}]}",
        "{\"DOI\": \"X\", \"title\": false}",
    ]
    .into_iter()
    .enumerate()
    {
        let name = format!("bad-{i}");
        folder.answer(
            &name,
            &text.replace("\"X\"", &format!("\"{}\"", doi(&name))),
        );
        let (code, messages, ..) = folder.same(&list(&name), &[], None);
        assert_eq!(code, Some(1), "{text}");
        assert!(
            messages.contains("returned no CSL-JSON metadata"),
            "{text}: {messages}"
        );
    }
    folder.answer("empty", "\n");
    let messages = folder.same(&list("empty"), &[], None).1;
    assert!(messages.contains("but the registry answered for 'nothing'"));
    folder.answer("other", "{\"DOI\": \"10.1/else\"}");
    let messages = folder.same(&list("other"), &[], None).1;
    assert!(messages.contains("asked for 10.1/other but the registry answered for '10.1/else'"));
    // Characters that a URL cannot hold.
    folder.answer("a(b)<c>;é #?%", "{\"DOI\": \"10.1/A(B)<C>;é #?%\"}");
    assert_eq!(folder.same("k\t10.1/a(b)<c>;é #?%\n", &[], None).0, Some(0));
}
