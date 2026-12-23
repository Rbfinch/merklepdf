//! Every sentence of a strict section has something checked behind it, or a mark
//! that says the author vouches for it.
//!
//! Each test changes a new paper from `mpdf init`. The rules for where a sentence
//! ends are tested in `src/gate/prose.rs`.

mod common;

use common::starter::Paper;
use serde_json::Value;

const FILE: &str = "manuscript/paper.typ";
/// A sentence of the starter paper's Results; the cases put text before it.
const RESULTS: &str = "@fig:response shows every reading.";
const ABSTRACT: &str = "We took";

/// A built paper with an accepted lock.
fn paper(name: &str) -> Paper {
    let paper = Paper::new(name);
    paper.change(
        FILE,
        "claim, computed-by,",
        "claim, computed-by, interpretation, literal,",
    );
    paper.good(&["accept"]);
    paper
}

/// The text of each sentence that the gate reports, and the other errors.
fn found(paper: &Paper) -> Vec<String> {
    paper.run_with(&["verify"], &[("MPDF_LOCK", "off")]);
    let errors = paper.errors().into_iter();
    let errors = errors.map(|e| e.strip_prefix("coverage ").map(String::from).unwrap_or(e));
    errors.collect()
}

fn strict(paper: &Paper, class: &str) -> u64 {
    let report = paper.json("build/verify.json");
    report["summary"]["coverage"]["strict"][class]
        .as_u64()
        .unwrap()
}

/// The goal of the phase: a sentence with nothing behind it does not pass.
#[test]
#[ignore = "needs typst and gnuplot"]
fn a_sentence_with_nothing_behind_it_fails() {
    let paper = paper("unanchored");
    let said = paper.good(&["verify"]);
    assert!(
        said.contains(
            "7 sentence(s) in strict sections (6 anchored, 0 interpretation(s), 1 statement(s))"
        ),
        "{said}"
    );

    let text = "The treatment is safe for clinical use.";
    paper.change(FILE, RESULTS, &format!("{text} {RESULTS}"));
    let done = paper.run(&["verify"]);
    assert!(!done.ok);
    let wanted = format!("sentence without an anchor on page 1, in Results: {text}");
    assert!(done.said.contains(&wanted), "{}", done.said);
    assert_eq!(paper.errors(), [format!("coverage {text}")]);
    let hint = paper.hint("build/verify.json", "coverage");
    for way in [
        "#metric",
        "#claim",
        "#computed-by",
        "#source",
        "@reference",
        "#statement",
        "#interpretation",
    ] {
        assert!(hint.contains(way), "{way}: {hint}");
    }
    assert_eq!(strict(&paper, "unclassified"), 1);

    // Relaxing the check does not hide it: the paper and its lock say so.
    let relaxed = paper.run_with(&["verify"], &[("MPDF_COVERAGE", "warn")]);
    assert!(
        relaxed.said.contains("WARN: sentence without an anchor"),
        "{}",
        relaxed.said
    );
    assert_eq!(paper.errors(), ["lock check MPDF_COVERAGE"]);
    paper.run_with(&["verify"], &[("MPDF_COVERAGE", "off")]);
    assert_eq!(paper.errors(), ["lock check MPDF_COVERAGE"]);
    assert_eq!(
        paper.json("build/verify.json")["summary"]["coverage"],
        Value::Null
    );
    let bad = paper.run_with(&["verify"], &[("MPDF_COVERAGE", "no")]);
    assert!(
        !bad.ok && bad.said.contains("MPDF_COVERAGE must be"),
        "{}",
        bad.said
    );

    // A mark passes only after the author has accepted its words.
    paper.change(FILE, text, &format!("#interpretation[{text}]"));
    assert!(!paper.run(&["verify"]).ok);
    assert_eq!(paper.errors(), [format!("lock interpretation {text}")]);
    let accepted = paper.good(&["accept"]);
    assert!(
        accepted.contains(&format!("accepted: added: interpretation {text}: 1")),
        "{accepted}"
    );
    paper.good(&["verify"]);
    paper.change(FILE, "is safe for", "is approved for");
    assert!(
        !paper.run(&["verify"]).ok,
        "changed words need a new approval"
    );
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn what_counts_and_what_does_not() {
    let paper = paper("cases");
    let original = paper.read(FILE);
    let same: &[&str] = &[];
    let cases: &[(&str, &str, &[&str])] = &[
        // What is an anchor.
        (
            "a value",
            "It rose by #metric(\"rise\", unit: \"mm\").",
            same,
        ),
        (
            "a value in an equation",
            "It rose by $x = #metric(\"rise\", math: true)$.",
            same,
        ),
        (
            "a claim over sentences",
            "#claim(\"rise > 0\")[It rose. It rose a lot.]",
            same,
        ),
        ("a figure", "The trend is clear (@fig:response).", same),
        (
            "a checked file",
            "A script made it (#computed-by(\"rise\", \"analysis/summary.awk\")).",
            same,
        ),
        (
            "a literal",
            "It has #literal(reason: \"a joke\")[42] legs.",
            &["It has 42 legs."],
        ),
        ("an equation", "It is $x$ here.", &["It is $x$ here."]),
        ("code", "It is `x` here.", &["It is x here."]),
        (
            "a reference to a section",
            "#set heading(numbering: \"A\")\n== Sub <sub>\nSee @sub.",
            &["See @sub."],
        ),
        // Where text can be.
        (
            "lists",
            "- first\n- second _part_\n+ third\n/ term: fourth",
            &["first", "second part", "third", "term: fourth"],
        ),
        ("a nested list", "- outer\n  - inner", &["outer", "inner"]),
        ("a subsection", "== Details\nIt is so.", &["It is so."]),
        (
            "a footnote",
            "#set footnote(numbering: \"*\")\nIt rose by #metric(\"rise\", unit: \"mm\")#footnote[It is safe.].",
            &["It is safe."],
        ),
        (
            "formatting",
            "It *is* #emph[quite] #text(red)[safe].",
            &["It is quite safe."],
        ),
        (
            "settings in the text",
            "#set text(red)\nIt is so. #set text(blue)\nIt is safe.\n\n#show \"x\": \"y\"\nAnd fine.",
            &["It is so.", "It is safe.", "And fine."],
        ),
        (
            "a block",
            "#block[It is so.\n\nIt is safe.]",
            &["It is so.", "It is safe."],
        ),
        (
            "after an equation",
            "The model is\n$ y = #metric(\"rise\", math: true) x $\nwhere x counts.",
            same,
        ),
        (
            "abbreviations",
            "It is safe, e.g. here, as Doe et al. say (Fig. A).",
            &["It is safe, e.g. here, as Doe et al. say (Fig. A)."],
        ),
        (
            "not sentences",
            "```\nIt is so.\n```\n#table[It is so.]\n#figure([x], caption: [It is so.])<x>\n$ x $",
            &["figure-marker null", "figure-unreferenced x"],
        ),
        // Text that only the layout knows is not passed silently.
        (
            "the paper's own code",
            "It is #context [safe].",
            &["It is [?]."],
        ),
        (
            "the same, marked",
            "#statement[It is #context [safe].]",
            same,
        ),
        // Marks.
        (
            "marks",
            "#statement[It is so. It stays so.] #interpretation[That is good].",
            same,
        ),
        (
            "a mark over paragraphs",
            "#interpretation[It is so.\n\nIt is safe.\n- And good.]",
            same,
        ),
        (
            "a mark around a part",
            "It is safe, #interpretation[we think].",
            &["It is safe, we think."],
        ),
        (
            "a mark hides no number",
            "#statement[It rose by 12 mm.]",
            &["lint-number 12"],
        ),
        (
            "a mark hides no comparison",
            "#interpretation[It is higher.]",
            &["lint-comparison higher"],
        ),
    ];
    for (name, text, wanted) in cases {
        paper.write(
            FILE,
            &original.replace(RESULTS, &format!("{text}\n\n{RESULTS}")),
        );
        assert_eq!(found(&paper), *wanted, "{name}");
    }
    // The abstract is strict too, and the text before the first heading is not.
    let text = original.replace(ABSTRACT, "It is so. We took");
    paper.write(
        FILE,
        &text.replace(
            "= Methods",
            "It is free.\n\n= Introduction\n\nThis too.\n\n= Methods",
        ),
    );
    assert_eq!(found(&paper), ["It is so."]);

    // A chapter in a file of its own.
    paper.write(
        "manuscript/chapter.typ",
        "= Results of others\n\nIt is safe.\n",
    );
    paper.write(FILE, &(original.clone() + "\n#include \"chapter.typ\"\n"));
    let more = "\"manuscript/style.css\", \"manuscript/chapter.typ\"]";
    paper.change("mpdf.toml", "\"manuscript/style.css\"]", more);
    assert_eq!(found(&paper), ["It is safe."]);
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn the_author_chooses_the_strict_sections() {
    let paper = paper("strict");
    let original = paper.read(FILE);
    let with = |list: &str, add: &str| {
        let text = original.replace("  authors:", &format!("  strict: {list},\n  authors:"));
        paper.write(FILE, &text.replace(RESULTS, &format!("{add}\n\n{RESULTS}")));
        found(&paper)
    };
    assert_eq!(with("(\"Methods\",)", "It is so."), [""; 0]);
    assert_eq!(with("()", "It is so."), [""; 0]);
    assert_eq!(
        with("(\"results\", \"Discussion\")", "It is so."),
        ["strict-section Discussion", "It is so."]
    );
    // The list is in the lock, so nobody shortens it unseen.
    assert!(!paper.run(&["verify"]).ok);
    let errors = paper.errors();
    assert!(
        errors.contains(&"lock strict sections".into()),
        "{errors:?}"
    );
    with("\"Results\"", "");
    let report = paper.read("build/verify.json");
    let wanted = "expects a list of section names";
    assert!(report.contains(wanted), "{report}");
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn literals_have_a_reason() {
    let paper = paper("reasons");
    paper.change(
        FILE,
        RESULTS,
        &format!("{RESULTS} #statement[It has #literal[42] legs.]"),
    );
    assert_eq!(found(&paper), ["literal-reason 42"]);
    paper.change(FILE, "#literal[", "#literal(reason: \" \")[");
    assert_eq!(found(&paper), ["literal-reason 42"]);
    paper.change(FILE, "\" \"", "\"we counted\"");
    paper.good(&["accept"]);
    let lock = paper.read("manuscript/paper.lock");
    assert!(lock.contains("literal\t42\t1 (we counted)\n"), "{lock}");
    paper.change(FILE, "we counted", "we guessed");
    assert!(!paper.run(&["verify"]).ok);
    assert_eq!(paper.errors(), ["lock literal 42"]);
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn titles_and_descriptions_are_linted() {
    let paper = paper("title");
    let original = paper.read(FILE);
    let title = |to: &str| {
        paper.write(
            FILE,
            &original.replace("Response to dose: an example to replace", to),
        );
        found(&paper)
    };
    assert_eq!(
        title("Twelve doses and 14.5 mm"),
        ["lint-number 14.5", "lint-number-word Twelve"]
    );
    assert_eq!(title("A rise of #metric(\"rise\", unit: \"mm\")"), [""; 0]);
    // The browser's tab and the PDF's properties show the same words.
    let html = paper.read("build/paper.html");
    let rise = paper.json("build/provenance.json")["metrics"]["rise"]["value"].clone();
    let wanted = format!(
        "<title>A rise of {}\u{202f}mm</title>",
        rise.as_str().unwrap()
    );
    assert!(html.contains(&wanted), "{wanted}: {}", &html[..600]);

    let alt = |to: &str| {
        let from = "\"Scatter plot of response against dose. The points rise steadily.\"";
        assert!(original.contains(from));
        paper.write(FILE, &original.replace(from, to));
        found(&paper)
    };
    assert_eq!(
        alt("\"Points at 7 doses, higher at the end.\""),
        ["lint-number 7", "lint-comparison higher"]
    );
    assert_eq!(alt("[Points at #metric(\"n_doses\") doses.]"), [""; 0]);
    let doses = paper.json("build/provenance.json")["metrics"]["n_doses"]["value"].clone();
    let wanted = format!("alt=\"Points at {} doses.\"", doses.as_str().unwrap());
    assert!(paper.read("build/paper.html").contains(&wanted), "{wanted}");
}

/// Typst makes these numbers, so nobody typed them. What stands beside them is
/// still checked, also in a footnote.
#[test]
#[ignore = "needs typst and gnuplot"]
fn generated_numbers_pass_and_typed_ones_do_not() {
    let paper = paper("numbers");
    let original = paper.read(FILE);
    let own = "#set heading(numbering: \"1.1\")\n";
    let same: &[&str] = &[];
    #[rustfmt::skip]
    let cases: &[(&str, String, &[&str])] = &[
        ("headings", format!("{own}== Sub <sub>\n=== Deep\nSee @sub."), same),
        ("a number in a heading", format!("{own}== Sub 42\n== Sub 3.2"), &["lint-number 3.2", "lint-number 42"]),
        ("with the usual numbering", "== Sub 42".into(), &["lint-number 42"]),
        ("without numbering", "#set heading(numbering: none)\n== Sub 42".into(), &["lint-number 42"]),
        ("footnotes", "A.#footnote[B.] <f> C.#footnote[D.] See @f and#footnote(<f>).".into(), same),
        ("numbers by footnotes", "A 77.#footnote[B 42.]".into(), &["lint-number 42", "lint-number 77"]),
        ("a footnote in one", "A.#footnote[B.#footnote[C 42.]]".into(), &["lint-number 42"]),
        ("other lint in footnotes", "A.#footnote[Twelve is higher than `data/x.csv`.]".into(),
            &["lint-number-word Twelve", "lint-comparison higher", "lint-path data/x.csv"]),
        ("helpers in footnotes", "A.#footnote[It is #metric(\"rise\", unit: \"mm\"), #literal(reason: \"x\")[7], and #claim(\"rise > 0\")[higher].]".into(), same),
        ("lists", "#set enum(numbering: \"1.1)\", full: true)\n5. a\n  + b\n+ c".into(), same),
        ("a number in a list", "#set enum(numbering: \"1)\")\n+ a 42".into(), &["lint-number 42"]),
        ("captions", "#set figure(numbering: \"1.1\")\n#figure(table[a], caption: [B 42.]) <t>\n@t".into(), &["lint-number 42"]),
        ("outline", "#outline()".into(), same),
    ];
    for (name, text, wanted) in cases {
        paper.write(FILE, &format!("{original}\n= More\n{text}\n"));
        assert_eq!(found(&paper), *wanted, "{name}");
    }
}

/// A paper whose table also has the given rows: key, value and unit.
fn paper_with(name: &str, rows: &[[&str; 3]]) -> Paper {
    let paper = Paper::new(name);
    let mut script = paper.read("analysis/summary.awk");
    let end = script.rfind('}').unwrap();
    let print = rows.iter().map(|[key, value, unit]| {
        format!("  print \"{key}\", \"{value}\", \"{unit}\", \"A test\", \"-\"\n")
    });
    script.insert_str(end, &print.collect::<String>());
    paper.write("analysis/summary.awk", &script);
    let text = paper.read(FILE);
    let import = text.lines().find(|line| line.starts_with("#import"));
    paper.change(FILE, import.unwrap(), "#import \"mpdf.typ\": *");
    paper
}

/// What the paper says in Results, without tags, or why it does not compile.
fn said(paper: &Paper, original: &str, text: &str) -> String {
    let text = format!("START {text} END");
    paper.write(
        FILE,
        &original.replace(RESULTS, &format!("{text}\n\n{RESULTS}")),
    );
    paper.run_with(&["verify"], &[("MPDF_LOCK", "off")]);
    let report = paper.json("build/verify.json");
    let findings = report["findings"].as_array().unwrap();
    if let Some(finding) = findings.iter().find(|f| f["severity"] == "error") {
        return finding["message"].as_str().unwrap().into();
    }
    let html = paper.read("build/paper.html");
    let html = html
        .split_once("START")
        .unwrap()
        .1
        .split_once("END")
        .unwrap()
        .0;
    let mut inside = false;
    let shown = html.chars().filter(|c| {
        let tag = inside || *c == '<';
        inside = if *c == '<' { true } else { inside && *c != '>' };
        !tag
    });
    shown
        .collect::<String>()
        .replace(['\u{202f}', '\n'], " ")
        .trim()
        .into()
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn phrases_follow_from_the_values() {
    let rows = [
        ["up", "2.0", "mm"],
        ["down", "-1.5", "mm"],
        ["zero", "0.00", "mm"],
        ["near", "2.003", "mm"],
        ["kilo", "2.0", "kg"],
        ["word", "none", "mm"],
        ["sure", "0.4", "mm"],
        ["sure.low", "0.1", "mm"],
        ["sure.high", "0.9", "mm"],
        ["vague", "0.4", "mm"],
        ["vague.low", "-0.1", "mm"],
        ["vague.high", "0.9", "mm"],
        ["edge", "-0.4", "mm"],
        ["edge.low", "-0.9", "mm"],
        ["edge.high", "0", "mm"],
        ["share", "12", "%"],
        ["more", "15.5", "%"],
    ];
    let paper = paper_with("phrases", &rows);
    let original = paper.read(FILE);
    let cases = [
        ("#direction(\"up\")", "rose"),
        ("#direction(\"down\")", "fell"),
        ("#direction(\"zero\")", "did not change"),
        ("#direction(\"sure\")", "rose"),
        ("#direction(\"vague\")", "did not clearly change"),
        ("#direction(\"edge\")", "did not clearly change"),
        (
            "#direction(\"down\", words: (\"grew\", \"shrank\", \"stayed\"))",
            "shrank",
        ),
        (
            "#direction(\"vague\", words: (\"grew\", \"shrank\", \"stayed\"))",
            "stayed",
        ),
        ("#comparison(\"up\", \"down\")", "higher than"),
        ("#comparison(\"down\", \"up\")", "lower than"),
        ("#comparison(\"up\", \"up\")", "the same as"),
        ("#change(\"up\", \"mean_highest\")", "rose by 150%"),
        (
            "#change(\"mean_highest\", \"up\", digits: 1)",
            "fell by 60.0%",
        ),
        ("#change(\"up\", \"zero\")", "fell by 100%"),
        ("#change(\"up\", \"up\")", "did not change"),
        ("#change(\"up\", \"near\")", "rose by less than 1%"),
        ("#change(\"up\", \"near\", digits: 2)", "rose by 0.15%"),
        (
            "#change(\"up\", \"near\", percent: false)",
            "rose by 0.003 mm",
        ),
        (
            "#change(\"up\", \"down\", percent: false)",
            "fell by 3.5 mm",
        ),
        (
            "#change(\"share\", \"more\", percent: false)",
            "rose by 3.5 percentage points",
        ),
    ];
    // All at once, since each is a sentence of its own.
    let all: Vec<&str> = cases.iter().map(|c| c.0).collect();
    let wanted: Vec<&str> = cases.iter().map(|c| c.1).collect();
    assert_eq!(
        said(&paper, &original, &all.join(" / ")),
        wanted.join(" / ")
    );
    let wrong = [
        (
            "#direction(\"word\")",
            "metric 'word' = 'none' is not a number",
        ),
        ("#direction(\"upp\")", "did you mean 'up'?"),
        (
            "#direction(\"up\", words: (\"a\", \"b\"))",
            "expects 3 or 4 texts",
        ),
        (
            "#comparison(\"up\", \"kilo\")",
            "metric 'up' is in 'mm' and 'kilo' in 'kg'",
        ),
        (
            "#change(\"up\", \"kilo\")",
            "metric 'up' is in 'mm' and 'kilo' in 'kg'",
        ),
        (
            "#change(\"zero\", \"up\")",
            "a percentage needs a first value above zero",
        ),
        (
            "#change(\"up\", \"down\")",
            "a percentage needs a first value above zero",
        ),
    ];
    for (text, message) in wrong {
        let said = said(&paper, &original, text);
        assert!(said.contains(message), "{text}: {said}");
    }
    // The phrase is an anchor, and its words are locked.
    paper.write(
        FILE,
        &original.replace(RESULTS, &format!("It #direction(\"up\"). {RESULTS}")),
    );
    paper.good(&["accept"]);
    let lock = paper.read("manuscript/paper.lock");
    assert!(lock.contains("phrase\tdirection up\trose\n"), "{lock}");
    paper.change(
        "analysis/summary.awk",
        "\"up\", \"2.0\"",
        "\"up\", \"-2.0\"",
    );
    assert!(!paper.run(&["verify"]).ok);
    assert_eq!(
        paper.errors(),
        [
            "lock metric up",
            "lock phrase direction up",
            "lock source analysis/summary.awk"
        ]
    );
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn estimates_show_all_that_belongs_to_a_value() {
    let rows = [
        ["full", "3.0", "mm"],
        ["full.low", "-2.1", "mm"],
        ["full.high", "3.9", "mm"],
        ["full.level", "95", "%"],
        ["full.n", "12", "-"],
        ["full.p", "0.03", "-"],
        ["full.test", "Welch t test", "-"],
        ["small", "1", "mm"],
        ["small.n", "4", "-"],
        ["small.p", "<0.001", "-"],
        ["half", "1", "mm"],
        ["half.low", "0", "mm"],
    ];
    let paper = paper_with("estimates", &rows);
    let original = paper.read(FILE);
    let cases = [
        (
            "#estimate(\"full\", unit: auto)",
            "3.0 mm (95% CI -2.1 to 3.9, n = 12, Welch t test, p = 0.03)",
        ),
        (
            "#estimate(\"full\", interval: \"credible interval\")",
            "3.0 (95% credible interval -2.1 to 3.9, n = 12, Welch t test, p = 0.03)",
        ),
        ("#estimate(\"small\")", "1 (n = 4, p &lt;0.001)"),
    ];
    for (text, wanted) in cases {
        assert_eq!(said(&paper, &original, text), wanted, "{text}");
    }
    let wrong = [
        (
            "#estimate(\"half\")",
            "needs both 'half.low' and 'half.high'",
        ),
        ("#estimate(\"rise\")", "nothing belongs to metric 'rise'"),
        ("#estimate(\"full\", unit: \"kg\")", "is in 'mm', not 'kg'"),
    ];
    for (text, message) in wrong {
        let said = said(&paper, &original, text);
        assert!(said.contains(message), "{text}: {said}");
    }
}

#[test]
#[ignore = "needs typst and gnuplot"]
fn passages_need_a_text() {
    let paper = paper_with("passages", &[]);
    let original = paper.read(FILE);
    for text in ["#cited(<doe2020>)", "#cited(<doe2020>, passage: \" \")"] {
        let said = said(&paper, &original, text);
        assert!(said.contains("'doe2020' needs passage:"), "{text}: {said}");
    }
}

/// Papers whose `mpdf.typ` comes from an earlier release stay as they are.
#[test]
#[ignore = "needs typst and gnuplot"]
fn older_helpers_give_no_new_findings() {
    let paper = Paper::new("older");
    // A paper from before 0.5.0 has no author list either.
    paper.change("mpdf.toml", "authors = ", "# authors = ");
    let helpers = include_str!("fixtures/mpdf-0.3.0.typ");
    std::fs::remove_file(paper.0.join("manuscript/mpdf.typ")).unwrap();
    paper.write("manuscript/mpdf.typ", helpers);
    let text = paper
        .read(FILE)
        .replace("source, statement,", "literal, source,");
    let text = text
        .replace("direction, ", "")
        .replace("#direction(\"rise\")", "rose");
    paper.write(
        FILE,
        &text.replace("#statement[They are invented.]", "They are #literal[7]."),
    );
    paper.good(&["accept"]);
    let said = paper.good(&["verify"]);
    assert!(
        said.contains("sentences not classified (older mpdf.typ)"),
        "{said}"
    );
    let lock = paper.read("manuscript/paper.lock");
    assert!(
        lock.contains("literal\t7\t1\n") && !lock.contains("strict"),
        "{lock}"
    );
}
