//! `mpdf review`: everything that needs the author's judgement is shown, with what
//! stands behind it, and after a signature only what is new.

mod common;

use common::starter::Paper;

const FILE: &str = "manuscript/paper.typ";
const RESULTS: &str = "@fig:response shows every reading.";
const RECORD: &str = "manuscript/paper.review";

/// Take the author list away, as in a paper from before 0.5.0. With a list, a record
/// counts only once an author has signed it: see the tests in `sign.rs`.
fn without_authors(paper: &Paper) {
    paper.change("mpdf.toml", "authors = ", "# authors = ");
}

/// A paper with every kind of item, whose results are accepted.
fn paper(name: &str) -> Paper {
    let paper = Paper::new(name);
    without_authors(&paper);
    for file in ["references.tsv", "references.json"] {
        let from = common::project().join("manuscript").join(file);
        std::fs::copy(from, paper.0.join("manuscript").join(file)).unwrap();
    }
    let source = "source = \"manuscript/paper.typ\"";
    let with = format!("{source}\nreferences = \"manuscript/references.tsv\"");
    paper.change("mpdf.toml", source, &with);
    paper.change(
        FILE,
        "claim, computed-by,",
        "cited, claim, computed-by, interpretation, literal, verified-bibliography,",
    );
    let text = "#interpretation[We would use it again.] \
        Data should be easy to find @wilkinson2016. \
        Records matter #cited(<sandve2013>, passage: \"For Every Result\", where: \"Rule 1\").";
    paper.change(FILE, RESULTS, &format!("{text}\n\n{RESULTS}"));
    let all = paper.read(FILE);
    let more = "= Discussion\n\nSensors age. A whisker is #literal(reason: \"as usual\")[1.5] times the box. A note.#footnote[It has #literal(reason: \"by design\")[2] parts.]\n\n#verified-bibliography()\n";
    paper.write(FILE, &format!("{all}\n\n{more}"));
    paper.good(&["accept"]);
    paper
}

/// The items of the last record, without the hashes.
fn items(paper: &Paper) -> Vec<String> {
    let record = paper.read("build/review.txt");
    let lines = record.lines().skip(1);
    let lines = lines.filter(|l| !l.starts_with("file\t") && !l.starts_with("results\t"));
    lines.map(String::from).collect()
}

/// The part of the review with this title.
fn part<'a>(said: &'a str, title: &str) -> &'a str {
    let start = said
        .find(&format!("\n{title} ("))
        .unwrap_or_else(|| panic!("no {title}: {said}"));
    let rest = &said[start + 1..];
    let next = rest
        .match_indices("\n\n")
        .find(|(i, _)| !rest[i + 2..].starts_with(' '));
    &rest[..next.map_or(rest.len(), |(i, _)| i)]
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn everything_to_judge_is_shown_with_what_is_behind_it() {
    let paper = paper("review-all");
    let said = paper.good(&["review"]);
    assert!(said.contains("It has not been signed before."), "{said}");
    let wanted = [
        (
            "Your judgement",
            "We would use it again.  [page 1, Results]",
            "",
        ),
        (
            "Stated, not computed",
            "They are invented.  [page 1, Methods]",
            "",
        ),
        ("Nothing behind it", "Sensors age.  [page", ""),
        (
            "Claims",
            "The mean response was higher at the highest dose (5.00 mm) than at the lowest (2.00 mm).",
            "test mean_highest > mean_lowest [mean_highest=5.00 mm, mean_lowest=2.00 mm]",
        ),
        (
            "Citations",
            "Data should be easy to find @wilkinson2016.",
            "cites wilkinson2016, without a passage",
        ),
        (
            "Citations",
            "Records matter @sandve2013.",
            "cites sandve2013: \"For Every Result\" (Rule 1)",
        ),
        (
            "Typed numbers",
            "A whisker is 1.5 times the box.",
            "typed 1.5: as usual",
        ),
        ("Typed numbers", "It has 2 parts.", "typed 2: by design"),
        (
            "Titles, captions and descriptions",
            "Response to dose: an example to replace",
            "title",
        ),
        (
            "Titles, captions and descriptions",
            "Response at each dose. Each point is one reading.",
            "caption of response",
        ),
        (
            "Titles, captions and descriptions",
            "Scatter plot of response against dose. The points rise steadily.",
            "description of response",
        ),
        (
            "Sentences with values, figures or files",
            "The mean response rose by 3.00 mm.  [page 1, Abstract]",
            "",
        ),
        (
            "Sentences with values, figures or files",
            "The readings are in data/doses.csv.",
            "",
        ),
    ];
    for (title, text, behind) in wanted {
        let part = part(&said, title).replace('\u{202f}', " ");
        let at = part
            .find(text)
            .unwrap_or_else(|| panic!("{title}: no {text} in {part}"));
        let next = part[at..].lines().nth(1).unwrap_or_default().trim();
        if !behind.is_empty() {
            assert_eq!(next, behind, "{text}");
        } else {
            assert_eq!(next, "", "{text}");
        }
    }
    // The same paper gives the same record, also when all is made again.
    let first = paper.read("build/review.txt");
    for folder in ["build", ".cas"] {
        std::fs::remove_dir_all(paper.0.join(folder)).unwrap();
    }
    std::fs::remove_file(paper.0.join("provenance.db")).unwrap();
    paper.good(&["review"]);
    assert_eq!(paper.read("build/review.txt"), first);
    for file in [
        FILE,
        "manuscript/mpdf.typ",
        "manuscript/style.css",
        "manuscript/references.tsv",
        "manuscript/paper.lock",
        "mpdf.toml",
    ] {
        assert!(
            first.contains(&format!("\nfile\t{file}\tsha256:")),
            "{file}: {first}"
        );
    }
    // It leaves the paper's own files alone.
    assert!(!paper.0.join(RECORD).exists());
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn after_a_signature_only_what_is_new_is_shown() {
    let paper = paper("review-new");
    paper.good(&["review"]);
    let before = items(&paper);
    paper.write(RECORD, &paper.read("build/review.txt"));
    let total = before.len();
    let said = paper.good(&["review"]);
    assert!(
        said.contains(&format!(": 0 of {total} item(s) are new or changed")),
        "{said}"
    );
    assert!(
        !said.contains("Sensors age.") && !said.contains("Changed files"),
        "{said}"
    );
    let said = paper.good(&["review", "--all"]);
    assert!(
        said.contains(&format!("all {total} item(s)")) && said.contains("\n  Sensors age."),
        "{said}"
    );

    // One new, one changed, one gone.
    paper.change(FILE, "Sensors age. ", "Sensors last. ");
    paper.change(
        FILE,
        "passage: \"For Every Result\"",
        "passage: \"For Some Results\"",
    );
    paper.good(&["accept"]);
    let said = paper.good(&["review"]);
    assert!(
        said.contains(&format!(": 2 of {total} item(s) are new or changed")),
        "{said}"
    );
    assert!(
        part(&said, "Nothing behind it").contains("\n  new: Sensors last."),
        "{said}"
    );
    let citation = part(&said, "Citations");
    assert!(
        citation.contains("  changed: Records matter @sandve2013."),
        "{citation}"
    );
    assert!(
        citation.contains("before: cites sandve2013: \"For Every Result\" (Rule 1)"),
        "{citation}"
    );
    assert!(
        said.contains("of another kind (1)\n\n  unbacked: Sensors age.\n"),
        "{said}"
    );
    assert!(
        said.contains("Changed files: manuscript/paper.lock, manuscript/paper.typ\n"),
        "{said}"
    );

    // A record of another version is no record.
    paper.write(RECORD, "mpdf-review-v0\n");
    assert!(
        paper
            .good(&["review"])
            .contains("It has not been signed before.")
    );
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn results_can_be_unaccepted_but_not_wrong() {
    let paper = Paper::new("review-errors");
    // Only the author's approval is missing: this is the time to read.
    let said = paper.good(&["review"]);
    assert!(
        part(&said, "Claims").contains("test mean_highest > mean_lowest"),
        "{said}"
    );
    assert!(said.contains("The results are not accepted yet"), "{said}");
    assert!(!paper.0.join("build/review.txt").exists());

    paper.change(FILE, RESULTS, &format!("It is safe. {RESULTS}"));
    let done = paper.run(&["review"]);
    assert!(
        !done.ok && done.said.contains("fix the problems above first"),
        "{}",
        done.said
    );
    assert!(!paper.0.join("build/review.txt").exists());
    for args in [
        &["verify", "--all"][..],
        &["review", "manuscript"],
        &["review", "--no-build"],
    ] {
        assert!(!paper.run(args).ok, "{args:?}");
    }
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn older_helpers_have_no_sentences() {
    let paper = Paper::new("review-older");
    without_authors(&paper);
    paper.write(
        "manuscript/mpdf.typ",
        include_str!("fixtures/mpdf-0.3.0.typ"),
    );
    let text = paper.read(FILE);
    let text = text
        .replace("direction, ", "")
        .replace("source, statement,", "source,")
        .replace("#direction(\"rise\")", "rose")
        .replace("#statement[They are invented.]", "");
    paper.write(FILE, &text);
    paper.good(&["accept"]);
    let said = paper.good(&["review"]);
    assert!(
        part(&said, "Claims").contains("test mean_highest > mean_lowest"),
        "{said}"
    );
    assert!(
        said.contains("Not listed: this paper's mpdf.typ is older"),
        "{said}"
    );
}
