//! `mpdf sign`: a paper is signed when every listed author has signed it as it is,
//! and any change makes it a draft again.
//!
//! The keys are made here. Nothing is signed with a key of the person who runs this.

mod common;

use std::path::Path;
use std::process::Command;

use common::PROGRAM;
use common::starter::{Done, Paper};
use serde_json::{Value, json};

const FILE: &str = "manuscript/paper.typ";
const LIST: &str = "manuscript/paper.authors";
const RECORD: &str = "manuscript/paper.review";
const ADA: &str = "manuscript/paper.signatures/ada.sig";
const BOB: &str = "manuscript/paper.signatures/bob.sig";
const PASSPHRASE: &str = "a long passphrase";
const NAME: &str = "to sign, or press Enter to stop:";
const ENTER: &str = "Enter passphrase";

/// Make a key in the project's folder. Its public half, as in the author list.
fn key(paper: &Paper, name: &str, passphrase: &str) -> String {
    let args = [
        "-q", "-t", "ed25519", "-C", "", "-N", passphrase, "-f", name,
    ];
    let made = Command::new("ssh-keygen")
        .args(args)
        .current_dir(&paper.0)
        .status();
    assert!(made.expect("ssh-keygen").success());
    let public = paper.read(&format!("{name}.pub"));
    public.trim().into()
}

/// An accepted paper by Ada Lovelace, and by Bob Lee too if there are two.
fn paper(name: &str, authors: usize) -> Paper {
    let paper = Paper::new(name);
    let mut list = format!("ada {} Ada Lovelace\n", key(&paper, "ada", PASSPHRASE));
    if authors == 2 {
        list += &format!("bob {} Bob Lee\n", key(&paper, "bob", PASSPHRASE));
    }
    paper.write(LIST, &list);
    paper.good(&["accept"]);
    paper
}

/// Pin a gnuplot that calls itself version 9.9, beside the tools pinned already.
fn another_gnuplot(paper: &Paper) {
    let script = "set -e
        pinned=$(readlink .toolchain || true)
        real=$(PATH=\"$pinned/bin:$PATH\" command -v gnuplot)
        rm -f .toolchain
        mkdir -p .toolchain/bin
        for tool in \"$pinned\"/bin/*; do
            [ ! -e \"$tool\" ] || ln -s \"$tool\" .toolchain/bin/
        done
        [ ! -d \"$pinned/fonts\" ] || ln -s \"$pinned/fonts\" .toolchain/fonts
        rm -f .toolchain/bin/gnuplot
        cat > .toolchain/bin/gnuplot <<END
#!/bin/sh
[ \"\\$1\" != --version ] || { echo gnuplot 9.9; exit; }
exec $real \"\\$@\"
END
        chmod +x .toolchain/bin/gnuplot";
    let done = Command::new("sh")
        .args(["-c", script])
        .current_dir(&paper.0)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");
}

fn in_terminal(paper: &Paper, args: &[&str], answers: &[(&str, &str)]) -> Done {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/terminal.py");
    let done = Command::new("python3")
        .arg(script)
        .arg(json!(answers).to_string())
        .arg(PROGRAM)
        .args(args)
        .current_dir(&paper.0)
        .output()
        .unwrap();
    let said = [done.stdout, done.stderr].concat();
    Done {
        ok: done.status.success(),
        said: String::from_utf8_lossy(&said).into_owned(),
    }
}

fn sign(paper: &Paper, key: &str, name: &str) -> String {
    let answers = [(NAME, name), (ENTER, PASSPHRASE)];
    let done = in_terminal(paper, &["sign", "--key", key], &answers);
    assert!(done.ok, "{}", done.said);
    done.said
}

fn state(paper: &Paper) -> Value {
    paper.good(&["verify"]);
    paper.json("build/verify.json")["summary"]["signatures"].clone()
}

/// The findings of this kind, as severity and message.
fn found(paper: &Paper, check: &str) -> Vec<String> {
    let report = paper.json("build/verify.json");
    let findings = report["findings"].as_array().unwrap().iter();
    let findings = findings.filter(|f| f["check"] == check);
    let line = |f: &Value| format!("{}: {}", f["severity"], f["message"]).replace('"', "");
    findings.map(line).collect()
}

#[test]
#[ignore = "needs typst, gnuplot, ssh-keygen and python3"]
fn a_paper_is_signed_until_anything_changes() {
    let paper = paper("sign-one", 1);
    assert_eq!(state(&paper)["state"], "draft");
    assert_eq!(
        found(&paper, "unsigned"),
        ["note: the paper is a draft: not signed by Ada Lovelace"]
    );
    assert!(
        paper
            .read("build/paper.html")
            .contains("Draft: not signed by its author")
    );
    assert!(!paper.run(&["verify", "--signed"]).ok);
    assert_eq!(paper.errors(), ["unsigned draft"]);

    let said = sign(&paper, "ada", "Ada Lovelace");
    assert!(said.contains("Claims (1)"), "{said}");
    assert!(
        said.contains("signed as Ada Lovelace with SHA256:"),
        "{said}"
    );
    let signed = state(&paper);
    assert_eq!(
        (&signed["state"], &signed["authors"]),
        (&json!("signed"), &json!(1))
    );
    let by = &signed["by"][0];
    assert_eq!(by["name"], "Ada Lovelace");
    let listed = Command::new("ssh-keygen")
        .args(["-l", "-f", "ada.pub"])
        .current_dir(&paper.0)
        .output()
        .unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert_eq!(listed.split(' ').nth(1), by["key"].as_str());
    paper.good(&["verify", "--signed"]);
    let html = paper.read("build/paper.html");
    assert!(
        html.contains("Signed by Ada Lovelace, ") && html.contains(by["key"].as_str().unwrap())
    );
    assert!(!html.contains("Draft"));

    // The same check without this program, as the README says.
    let by_hand = "sed '/^-----BEGIN/,$d' manuscript/paper.signatures/ada.sig > statement &&
        sed -n '/^-----BEGIN/,$p' manuscript/paper.signatures/ada.sig > signature &&
        ssh-keygen -Y verify -f manuscript/paper.authors -I ada -n mpdf -s signature < statement";
    let done = Command::new("sh")
        .args(["-c", by_hand])
        .current_dir(&paper.0)
        .output()
        .unwrap();
    assert!(done.status.success(), "{done:?}");

    // Everything the record covers, one at a time and back again.
    for (file, from, to) in [
        (FILE, "They are invented.", "They are all invented."),
        (
            "manuscript/mpdf.typ",
            "// A paper without",
            "// Any paper without",
        ),
        ("manuscript/style.css", ".prov-signed {", ".prov-signed  {"),
        ("mpdf.toml", "[paper]", "# Mine\n[paper]"),
        (LIST, "Ada Lovelace", "Ada King"),
    ] {
        let before = paper.read(file);
        paper.change(file, from, to);
        // The lock holds the marked sentences.
        let accepted = paper.read("manuscript/paper.lock");
        paper.run(&["verify"]);
        if !found(&paper, "lock").is_empty() {
            paper.good(&["accept"]);
        }
        let now = state(&paper);
        assert_eq!(now["state"], "changed", "{file}");
        let message = &found(&paper, "unsigned")[0];
        assert!(message.contains(file), "{message}");
        assert!(
            paper
                .read("build/paper.html")
                .contains("Draft: changed since it was signed")
        );
        assert!(!paper.run(&["verify", "--signed"]).ok, "{file}");
        paper.write(file, &before);
        paper.write("manuscript/paper.lock", &accepted);
        assert_eq!(state(&paper)["state"], "signed", "{file}");
    }

    // A result.
    let data = paper.read("data/doses.csv");
    let lock = paper.read("manuscript/paper.lock");
    let last = data.trim_end().lines().last().unwrap();
    paper.write("data/doses.csv", &data.replace(last, &format!("{last}1")));
    paper.good(&["accept"]);
    let message = &found(&paper, "unsigned")[0];
    assert!(message.contains("the results"), "{message}");
    paper.write("data/doses.csv", &data);
    paper.write("manuscript/paper.lock", &lock);
    assert_eq!(state(&paper)["state"], "signed");

    // Another version of a tool gives the same results by other actions.
    let lineage = paper.json("build/provenance.json")["lineage_root"].clone();
    another_gnuplot(&paper);
    paper.good(&["verify", "--signed"]);
    assert_ne!(paper.json("build/provenance.json")["lineage_root"], lineage);
}

#[test]
#[ignore = "needs typst, gnuplot, ssh-keygen and python3"]
fn every_author_signs_the_same_record() {
    let paper = paper("sign-two", 2);
    let said = sign(&paper, "ada", "Ada Lovelace");
    assert!(said.contains("still to sign: Bob Lee"), "{said}");
    let record = paper.read(RECORD);
    assert_eq!(state(&paper)["state"], "partly");
    assert_eq!(
        found(&paper, "unsigned"),
        ["note: the paper is a draft: signed by Ada Lovelace, but not yet by Bob Lee"]
    );
    assert!(
        paper
            .read("build/paper.html")
            .contains("Draft: signed by 1 of 2 authors")
    );

    // What Ada has read, Bob has not.
    let said = sign(&paper, "bob", "Bob Lee");
    assert!(
        said.contains(": all ") && said.contains("Claims (1)"),
        "{said}"
    );
    assert_eq!(paper.read(RECORD), record);
    assert_eq!(state(&paper)["state"], "signed");
    assert!(paper.read("build/paper.html").contains("; Bob Lee, "));

    // Ada changes a sentence and signs again: she sees only that, and Bob's
    // signature no longer counts.
    paper.change(
        FILE,
        "@fig:response shows every reading.",
        "@fig:response shows all readings.",
    );
    paper.good(&["verify"]);
    let said = sign(&paper, "ada", "Ada Lovelace");
    assert!(
        said.contains(": 1 of ") && said.contains("shows all readings."),
        "{said}"
    );
    assert!(!said.contains("\nClaims ("), "{said}");
    assert!(
        said.contains("paper.signatures/bob.sig was for an earlier version"),
        "{said}"
    );
    assert!(!paper.0.join(BOB).exists());
    assert_eq!(state(&paper)["state"], "partly");
}

#[test]
#[ignore = "needs typst, gnuplot, ssh-keygen and python3"]
fn a_wrong_signature_is_an_error() {
    let paper = paper("sign-wrong", 2);
    sign(&paper, "ada", "Ada Lovelace");
    let (list, record, signature) = (paper.read(LIST), paper.read(RECORD), paper.read(ADA));

    // Bob cannot sign for Ada, by hand either.
    let statement = &signature[..signature.find("-----BEGIN").unwrap()];
    paper.write("statement", statement);
    std::fs::remove_file(paper.0.join("bob")).unwrap();
    std::fs::remove_file(paper.0.join("bob.pub")).unwrap();
    key(&paper, "bob", "");
    let args = ["-Y", "sign", "-n", "mpdf", "-f", "bob", "statement"];
    assert!(
        Command::new("ssh-keygen")
            .args(args)
            .current_dir(&paper.0)
            .status()
            .unwrap()
            .success()
    );
    let forged = format!("{statement}{}", paper.read("statement.sig"));
    let id = |text: &str| text.replacen("author ada", "author eve", 1);
    let day = signature.lines().nth(2).unwrap();
    let cases = [
        ("another key", ADA, forged, "was not made by the key of ada"),
        (
            "another date",
            ADA,
            signature.replacen(day, "date 1999-01-01", 1),
            "was not made by the key of ada",
        ),
        (
            "no signature",
            ADA,
            statement.to_string(),
            "is not a signature made by mpdf sign",
        ),
        (
            "under another name",
            BOB,
            signature.clone(),
            "is by ada, who is not in",
        ),
        (
            "not listed",
            "manuscript/paper.signatures/eve.sig",
            id(&signature),
            "is by eve, who is not in",
        ),
    ];
    for (what, file, text, wanted) in cases {
        paper.write(file, &text);
        assert!(!paper.run(&["verify"]).ok, "{what}");
        assert_eq!(paper.errors(), [format!("signature {file}")], "{what}");
        let said = &found(&paper, "signature")[0];
        assert!(said.contains(wanted), "{what}: {said}");
        assert!(
            !paper.read("build/paper.html").contains("Signed by"),
            "{what}"
        );
        if file == ADA {
            paper.write(ADA, &signature);
        } else {
            std::fs::remove_file(paper.0.join(file)).unwrap();
        }
        assert_eq!(state(&paper)["state"], "partly", "{what}");
    }

    // An edited record is not the one she signed, and hides nothing from the review.
    paper.write(RECORD, &format!("{record}claim\tIt is safe.\ttest 1 > 0\n"));
    assert_eq!(state(&paper)["state"], "changed");
    assert!(
        paper
            .good(&["review"])
            .contains("It has not been signed before.")
    );
    paper.write(RECORD, &record);

    // Nobody can be taken off the list, or added to it, without a new signature.
    paper.write(LIST, list.lines().next().unwrap());
    assert_eq!(state(&paper)["state"], "changed");
    paper.write(LIST, "ada\n");
    assert!(!paper.run(&["verify"]).ok);
    assert!(found(&paper, "signature")[0].contains("line 1: an author needs an ID"));
}

#[test]
#[ignore = "needs typst, gnuplot, ssh-keygen and python3"]
fn what_sign_refuses() {
    let paper = paper("sign-no", 1);
    let refused = |done: Done, wanted: &str| {
        assert!(
            !done.ok && done.said.contains(wanted),
            "{wanted}: {}",
            done.said
        );
        assert!(
            !paper.0.join(ADA).exists() && !paper.0.join(RECORD).exists(),
            "{wanted}"
        );
    };
    refused(
        paper.run(&["sign", "--key", "ada"]),
        "only a person can sign",
    );
    refused(paper.run(&["sign"]), "sign needs --key FILE");
    let args = ["sign", "--key", "ada"];
    let run = |args: &[&str], answers: &[(&str, &str)]| in_terminal(&paper, args, answers);
    refused(run(&args, &[(NAME, "")]), "Nothing was signed.");
    refused(run(&args, &[(NAME, "yes")]), "Nothing was signed.");
    let wrong = [(NAME, "Ada Lovelace"), (ENTER, "a wrong passphrase")];
    refused(run(&args, &wrong), "nothing was signed");
    refused(run(&["sign", "--key", "ada.pub"], &[]), "is the public key");
    refused(
        run(&["sign", "--key", "none"], &[]),
        "there is no key at none",
    );
    let other = key(&paper, "eve", "");
    refused(
        run(&["sign", "--key", "eve"], &[]),
        "is not in manuscript/paper.authors",
    );

    // Not while a check fails, or the results are not accepted.
    let text = paper.read(FILE);
    paper.change(
        FILE,
        "@fig:response shows",
        "It is safe. @fig:response shows",
    );
    refused(run(&args, &[]), "fix the problems above first");
    paper.write(FILE, &text);
    let lock = paper.read("manuscript/paper.lock");
    std::fs::remove_file(paper.0.join("manuscript/paper.lock")).unwrap();
    refused(run(&args, &[]), "The results are not accepted yet");
    paper.write("manuscript/paper.lock", &lock);

    // A key that anything could use.
    let list = paper.read(LIST);
    paper.write(LIST, &format!("eve {other} Eve\n"));
    refused(run(&["sign", "--key", "eve"], &[]), "has no passphrase");
    let forced = run(
        &["sign", "--key", "eve", "--unprotected-key"],
        &[(NAME, "Eve")],
    );
    assert!(forced.ok, "{}", forced.said);
    assert_eq!(state(&paper)["state"], "signed");
    std::fs::remove_dir_all(paper.0.join("manuscript/paper.signatures")).unwrap();
    std::fs::remove_file(paper.0.join(RECORD)).unwrap();

    // A paper without a list is as before.
    paper.write(LIST, &list);
    paper.change("mpdf.toml", "authors = ", "# authors = ");
    refused(run(&args, &[]), "this paper has no author list");
    assert_eq!(state(&paper), Value::Null);
    let html = paper.read("build/paper.html");
    assert!(!html.contains("Draft") && !html.contains("class=\"prov-signed\""));
    assert!(!paper.run(&["build", "--signed"]).ok);
}

#[test]
#[ignore = "needs typst, gnuplot, ssh-keygen and python3"]
fn older_helpers_do_not_show_it() {
    let paper = paper("sign-older", 1);
    let helpers = paper.read("manuscript/mpdf.typ");
    paper.write(
        "manuscript/mpdf.typ",
        &helpers.replace("sys.inputs.at(\"signed\"", "sys.inputs.at(\"other\""),
    );
    assert!(!paper.run(&["verify"]).ok);
    assert_eq!(paper.errors(), ["sign-state null"]);
}
