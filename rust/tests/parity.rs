//! The PDF, the HTML and the facts made with Typst linked as a library are
//! those of the `typst` program. (The tests of `watch` compare the gate's
//! reports.) Needs a built project (`mpdf verify`):
//!
//!     cargo test --release --test parity -- --include-ignored

mod common;

use common::{Copy, PAPER};
use merklepdf::world::{Options, ProjectWorld};
use merklepdf::{compile, facts};
use serde_json::Value;

#[test]
#[ignore = "needs a built project"]
fn output_is_byte_identical() {
    let copy = Copy::new("bytes");
    let read = |name: &str| std::fs::read(copy.0.join("build").join(name)).unwrap();
    let expected: Value = serde_json::from_slice(&read("facts.json")).unwrap();
    let options = Options {
        root: copy.0.clone(),
        document: PAPER.into(),
        font_dir: merklepdf::project::font_dir(&copy.0),
        claim_marks: false,
        relaxed: String::new(),
        signed: expected["signed"][0].as_str().unwrap().into(),
        preview: false,
    };
    let world = ProjectWorld::new(&options).unwrap();
    let paper = compile::compile(&world).unwrap_or_else(|e| panic!("{}", e.0));
    let pdf = compile::pdf(&world, &paper).unwrap();
    assert!(pdf == read("paper.pdf"), "the PDF differs");
    let html = compile::html(&world).unwrap();
    assert!(html.as_bytes() == read("paper.html"), "the HTML differs");
    assert_eq!(facts::collect(&world, &paper).unwrap(), expected);
}
