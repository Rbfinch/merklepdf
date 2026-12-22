//! Compares `prov-pdf bibliography` with `bin/make-bibliography`: the result,
//! the messages, the findings and the exit code. Needs `jq`:
//!
//!     cargo test --release --test bibliography -- --include-ignored

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::{Answers, PROGRAM, project};
use serde_json::{Value, json};

struct Folder(PathBuf, Answers);

type Outcome = (Option<i32>, String, String, String);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("prov-bib-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir, Answers::open(&format!("bibliography/{name}")))
    }

    fn run(&self, rust: bool) -> Outcome {
        let found = self.0.join("found/make-bibliography.tsv");
        let _ = std::fs::remove_file(&found);
        let mut command = if rust {
            let mut command = Command::new(PROGRAM);
            command.arg("bibliography");
            command
        } else {
            Command::new(project().join("bin/make-bibliography"))
        };
        let output = command
            .args(["r.tsv", "r.json"])
            .current_dir(&self.0)
            .envs([("LC_ALL", "C"), ("PROV_FINDINGS", "found")])
            .output()
            .unwrap();
        let said = String::from_utf8(output.stderr).unwrap();
        let said = said.lines().filter(|line| !line.starts_with("jq: "));
        (
            output.status.code(),
            String::from_utf8(output.stdout).unwrap(),
            said.map(|line| format!("{line}\n")).collect(),
            std::fs::read_to_string(found).unwrap_or_default(),
        )
    }

    #[track_caller]
    fn same(&self, list: &str, known: &str) -> Outcome {
        std::fs::write(self.0.join("r.tsv"), list).unwrap();
        std::fs::write(self.0.join("r.json"), known).unwrap();
        let (shell, rust) = (self.run(false), self.run(true));
        self.1.next(json!(shell));
        assert_eq!(
            rust, shell,
            "Rust (left) and shell (right): {list:?} {known}"
        );
        rust
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn works() -> Value {
    json!({
        "10.1000/one": {"doi": "10.1000/one", "type": "article-journal", "title": "On <i>One</i>: a study",
            "author": [{"family": "O\u{2019}Neil-Smith", "given": "A. B."}, {"literal": "The Group"}, {"family": "Solo"}],
            "issued": [2019, 3, 12], "container": "Journal", "volume": "7", "issue": "2", "page": "1-9", "publisher": "P"},
        "10.1000/two": {"doi": "10.1000/two", "type": "unheard-of", "title": "Zwei \"Dinge\" \u{e9}t caf\u{e9} \u{1}",
            "author": [{"literal": "World Body"}], "issued": [1999], "container": null, "volume": "9"},
        "10.1000/bare": {"doi": "10.1000/bare", "title": "Bare", "author": [], "issued": null},
        "10.1000/null": null,
    })
}

#[test]
#[ignore = "needs jq and the shell version"]
fn the_projects_own_list() {
    let folder = Folder::new("own");
    let read = |file: &str| std::fs::read_to_string(project().join(file)).unwrap();
    let (code, made, ..) = folder.same(
        &read("manuscript/references.tsv"),
        &read("manuscript/references.json"),
    );
    assert_eq!(code, Some(0));
    assert_eq!(made, read("build/references.yml"));
}

#[test]
#[ignore = "needs jq and the shell version"]
fn chosen_cases() {
    let folder = Folder::new("chosen");
    let known = works().to_string();
    let good = "one\t10.1000/ONE\toneil smith\t2019\tone a STUDY\r\n# no\n  \n\ntwo\t10.1000/two\tWorld-Body\t1999\n";
    let (code, made, said, _) = folder.same(good, &known);
    assert_eq!(code, Some(0), "{said}");
    assert!(made.contains("\"O\u{2019}Neil-Smith, A. B.\""), "{made}");
    for (list, message) in [
        ("1x\t10.1000/one\tA\t2019\n", "invalid key '1x'"),
        ("a b\t10.1000/one\tA\t2019\n", "invalid key 'a b'"),
        ("\t10.1000/one\tA\t2019\n", "invalid key ''"),
        ("a\t10.1/one\tA\t2019\n", "is not a DOI"),
        ("a\t10.1000/o e\tA\t2019\n", "is not a DOI"),
        ("a\n", "'' is not a DOI"),
        ("a\t10.1000/one\t\t2019\n", "give the expected first author"),
        ("a\t10.1000/one\tX\t19\n", "give the expected first author"),
        (
            "a\t10.1000/none\tX\t2019\n",
            "is not in the registry snapshot",
        ),
        (
            "a\t10.1000/null\tX\t2019\n",
            "is not in the registry snapshot",
        ),
        ("a\t10.1000/one\tSolo\t2018\tother\n", "as first author of"),
        ("a\t10.1000/one\toneilsmith\t2018\n", "gives 2019 for"),
        (
            "a\t10.1000/one\toneilsmith\t2019\tstud\n",
            "does not contain 'stud'",
        ),
        (
            "b\t10.1000/one\toneilsmith\t2019\na\t10.1000/two\tworldbody\t1999\nb\t10.1000/two\tworldbody\t1999\nb\t10.1/x\n",
            "duplicate key 'b' (also on line 1)",
        ),
        ("# nothing\n", "lists no references"),
        ("", "lists no references"),
    ] {
        let (code, _, said, found) = folder.same(list, &known);
        assert_eq!(code, Some(1), "{list:?}");
        assert!(said.contains(message), "no {message:?} in {said}");
        assert!(found.contains("\treference-list\t"), "{found}");
    }
    let (code, _, said, _) = folder.same(good, "{not JSON");
    assert!(code == Some(1) && said.contains("could not read"), "{said}");
}

/// Works and lists put together from difficult parts.
#[test]
#[ignore = "needs jq and the shell version"]
fn generated_cases() {
    let mut seed = 0x9e37_79b9_u64;
    let mut pick = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let kinds = [
        "article-journal",
        "journal-article",
        "article-magazine",
        "article-newspaper",
        "paper-conference",
        "proceedings-article",
        "posted-content",
        "chapter",
        "book-chapter",
        "book",
        "monograph",
        "edited-book",
        "reference-entry",
        "report",
        "thesis",
        "dissertation",
        "dataset",
        "software",
        "webpage",
        "",
    ];
    let names = [
        "Lee",
        "de la Cruz",
        "\u{c5}ngstr\u{f6}m",
        "O'Hara",
        "Smith-Jones",
        "\u{738b}",
        "St. John",
    ];
    let titles = [
        "A <b>bold</b> claim",
        "x < y & y > z",
        "Na\u{ef}ve \u{3b2}-cells, 2nd ed.",
        "  Spaces\u{a0}here ",
        "\u{65e5}\u{672c} text",
    ];
    let parts = [
        "bold claim",
        "x y",
        "cells 2nd",
        "spaces here",
        "\u{65e5}\u{672c}",
        "absent",
        "",
        "NA\u{ef}VE",
    ];
    let folder = Folder::new("generated");
    let mut good = 0;
    for _ in 0..150 {
        let (mut known, mut list) = (serde_json::Map::new(), String::new());
        for i in 0..1 + pick(4) {
            let doi = format!("10.1000/w{i}");
            let name = names[pick(names.len())];
            let mut work = json!({"doi": doi, "type": kinds[pick(kinds.len())], "title": titles[pick(titles.len())]});
            work["author"] = match pick(4) {
                0 => json!([{"literal": name}]),
                1 => json!([{"family": name}, {"family": "B", "given": "C."}]),
                _ => json!([{"family": name, "given": "Q"}]),
            };
            work["issued"] = json!([2001, 5, 13][..1 + pick(3)]);
            for (field, value) in [
                ("container", "C & D"),
                ("volume", "1"),
                ("issue", "3\u{2013}4"),
                ("page", "e1"),
                ("publisher", "\\ \"P\""),
            ] {
                if pick(2) == 0 {
                    work[field] = value.into();
                }
            }
            known.insert(doi.clone(), work);
            let author = if pick(12) == 0 { "Other" } else { name };
            let year = if pick(12) == 0 { "2002" } else { "2001" };
            let title = if pick(2) == 0 {
                ""
            } else {
                parts[pick(parts.len())]
            };
            list += &format!(
                "k{}\t{doi}\t{author}\t{year}\t{title}\n",
                if pick(15) == 0 { 0 } else { i }
            );
        }
        good += u32::from(folder.same(&list, &Value::Object(known).to_string()).0 == Some(0));
    }
    assert!((30..140).contains(&good), "{good} of 150 were good");
}
