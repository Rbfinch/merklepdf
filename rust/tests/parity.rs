//! The PDF, the HTML and the facts made with Typst linked as a library are
//! those of the shell version. Needs a built project (`make verify`):
//!
//!     cargo test --release --test parity -- --include-ignored

mod common;

use common::{Copy, PAPER, PROGRAM};
use prov_pdf::world::{Options, ProjectWorld};
use prov_pdf::{compile, facts};
use serde_json::Value;

#[test]
#[ignore = "needs a built project"]
fn output_is_byte_identical() {
    let copy = Copy::new("bytes");
    let options = Options {
        root: copy.0.clone(),
        document: PAPER.into(),
        font_dir: prov_pdf::project::font_dir(&copy.0),
        claim_marks: false,
        preview: false,
    };
    let world = ProjectWorld::new(&options).unwrap();
    let paper = compile::compile(&world).unwrap_or_else(|e| panic!("{}", e.0));
    let read = |name: &str| std::fs::read(copy.0.join("build").join(name)).unwrap();
    let pdf = compile::pdf(&world, &paper).unwrap();
    assert!(pdf == read("paper.pdf"), "the PDF differs");
    let html = compile::html(&world).unwrap();
    assert!(html.as_bytes() == read("paper.html"), "the HTML differs");
    let expected: Value = serde_json::from_slice(&read("facts.json")).unwrap();
    assert_eq!(facts::collect(&world, &paper).unwrap(), expected);
}

/// The gate gives the same report for facts from the linked Typst as for
/// facts from the `typst` program, for warnings and for compile errors.
#[test]
#[ignore = "needs a built project"]
fn the_gate_agrees_with_the_linked_typst() {
    let copy = Copy::new("linked");
    let same = || {
        let run = |args: &[&str]| {
            let output = copy.command(PROGRAM).args(args).output().unwrap();
            (
                output.status.code(),
                String::from_utf8(output.stdout).unwrap(),
            )
        };
        let (linked, program) = (run(&["trial", "verify"]), run(&["gate", "--json"]));
        assert_eq!(linked, program);
        linked.0
    };
    assert_eq!(same(), Some(0));
    let paper = copy.read(PAPER);
    copy.edit(
        PAPER,
        "= Data\n",
        "#text(font: \"No Such Font\")[Plain words.]\n\n= Data\n",
    );
    assert_eq!(same(), Some(1));
    copy.write(PAPER, &paper);
    copy.edit(PAPER, "#metric(\"slope_beta\")", "#metric(\"slope_bata\")");
    assert_eq!(same(), Some(1));
}
