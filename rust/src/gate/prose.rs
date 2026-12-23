//! Check 15: every sentence of a strict section is backed by something checked,
//! or marked as the author's own.
//!
//! The paper's template records each paragraph as a list of tokens (see "The text
//! as the gate reads it" in `mpdf.typ`). Here they become sentences, and each
//! sentence gets a class. The rules for where a sentence ends are for English.
//! In doubt they end it, so that a sentence is rather reported once too often
//! than hidden behind its neighbour.

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use serde_json::{Value, json};

use super::report::{Finding, Severity};
use super::{Gate, list, number, tidy};

/// What stands behind a sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    /// A value, claim, figure, checked file or reference.
    Anchored,
    /// The author's judgement, marked as that.
    Interpretation,
    /// A definition or another plain fact that the author vouches for.
    Statement,
    Unclassified,
}

#[derive(Debug)]
pub struct Sentence {
    pub text: String,
    pub class: Class,
    pub page: u64,
    /// The nearest heading, and the main one it stands under.
    pub section: String,
    chapter: String,
    pub strict: bool,
    /// It holds text that only the layout knows.
    pub unseen: bool,
    /// What stands behind it, in the order of the text: the tests of its claims, what
    /// it refers to (works, figures and other labels), and its literals.
    pub tests: Vec<String>,
    pub cites: Vec<String>,
    pub literals: Vec<String>,
    /// A mark covers a part of it.
    partly_marked: bool,
}

/// The sentences of a paper whose helpers record them.
#[derive(Debug, Default)]
pub struct Coverage {
    pub sentences: Vec<Sentence>,
    /// The names of the strict sections, and those that no heading has.
    strict: Vec<String>,
    unmatched: Vec<String>,
}

const USUAL: [&str; 3] = ["Abstract", "Methods", "Results"];

/// A piece of a paragraph.
#[derive(Debug, Clone)]
enum Piece {
    /// A character, and whether the author typed it.
    Char(char, bool),
    Anchor,
    Reference(String),
    Equation(String),
    Unseen,
}

#[derive(Debug, Clone)]
struct Cell {
    piece: Piece,
    mark: Option<Class>,
    /// The tests of the claims around it.
    claims: Rc<Vec<String>>,
    /// The number of the literal it is a part of.
    literal: Option<usize>,
}

#[derive(Debug, Clone, Default)]
struct Paragraph {
    cells: Vec<Cell>,
    page: u64,
    headings: Vec<String>,
    item: bool,
}

impl Coverage {
    /// Read the paper's facts. `None` if its helpers do not record the text.
    pub fn read(facts: &Value) -> Option<Self> {
        let strict = list(facts, "strict").first()?;
        let strict: Vec<String> = strict
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .map(|name| name.trim().to_string())
            .collect();
        let (paragraphs, headings, figures) = paragraphs(list(facts, "blocks"));
        // `@key` can be a figure or a reference. An equation or a section is no anchor.
        let cited = list(facts, "cited").iter().filter_map(Value::as_str);
        let mut anchors: BTreeSet<&str> = cited.collect();
        anchors.extend(figures.iter().map(String::as_str));

        let mut sentences = Vec::new();
        for paragraph in &paragraphs {
            let named = |heading: &String| strict.iter().any(|name| names(name, heading));
            let is_strict = paragraph.headings.iter().any(named);
            for cells in split(&paragraph.cells) {
                if let Some(mut sentence) = classify(cells, &anchors) {
                    let shown = paragraph.headings.iter().filter(|h| !h.is_empty());
                    let shown: Vec<&String> = shown.collect();
                    sentence.page = paragraph.page;
                    sentence.section = shown.last().map_or(String::new(), |h| h.to_string());
                    sentence.chapter = shown.first().map_or(String::new(), |h| h.to_string());
                    sentence.strict = is_strict;
                    sentences.push(sentence);
                }
            }
        }
        let missing = |name: &&String| !headings.iter().any(|heading| names(name, heading));
        let unmatched = if strict == USUAL {
            Vec::new()
        } else {
            strict.iter().filter(missing).cloned().collect()
        };
        Some(Self {
            sentences,
            strict,
            unmatched,
        })
    }

    fn count(&self, strict: bool, class: Class) -> usize {
        let counted = |s: &&Sentence| s.class == class && (s.strict || !strict);
        self.sentences.iter().filter(counted).count()
    }

    /// The end of the line for a verified paper.
    pub fn line(&self) -> String {
        let all = self.sentences.iter().filter(|s| s.strict).count();
        format!(
            ", {all} sentence(s) in strict sections ({} anchored, {} interpretation(s), {} statement(s))",
            self.count(true, Class::Anchored),
            self.count(true, Class::Interpretation),
            self.count(true, Class::Statement),
        )
    }

    /// The counts for the report.
    pub fn json(&self) -> Value {
        let counts = |sentences: &[&Sentence]| {
            let count = |class| sentences.iter().filter(|s| s.class == class).count();
            json!({
                "sentences": sentences.len(), "anchored": count(Class::Anchored),
                "interpretation": count(Class::Interpretation),
                "statement": count(Class::Statement), "unclassified": count(Class::Unclassified),
            })
        };
        // The main sections, in the order of the paper.
        let mut sections: Vec<(&str, Vec<&Sentence>)> = Vec::new();
        for sentence in &self.sentences {
            match sections
                .iter_mut()
                .find(|(name, _)| *name == sentence.chapter)
            {
                Some((_, found)) => found.push(sentence),
                None => sections.push((&sentence.chapter, vec![sentence])),
            }
        }
        let sections = sections.into_iter().map(|(name, sentences)| {
            let mut one = counts(&sentences);
            one["section"] = name.into();
            one["strict"] = sentences.iter().any(|s| s.strict).into();
            one
        });
        let all: Vec<&Sentence> = self.sentences.iter().collect();
        let strict: Vec<&Sentence> = self.sentences.iter().filter(|s| s.strict).collect();
        json!({
            "all": counts(&all), "strict": counts(&strict),
            "sections": sections.collect::<Vec<_>>(),
        })
    }

    /// What goes in the results lock: the strict sections, and each sentence that
    /// the author vouches for.
    pub fn lock(&self) -> Vec<[String; 3]> {
        let strict = match self.strict.is_empty() {
            true => "none".into(),
            false => self.strict.join(", "),
        };
        let mut marked: BTreeMap<(&str, &str), usize> = BTreeMap::new();
        for sentence in &self.sentences {
            let kind = match sentence.class {
                Class::Interpretation => "interpretation",
                Class::Statement => "statement",
                _ => continue,
            };
            *marked.entry((kind, &sentence.text)).or_default() += 1;
        }
        let marked = marked
            .into_iter()
            .map(|((kind, text), count)| [kind.into(), text.into(), count.to_string()]);
        std::iter::once(["strict".into(), "sections".into(), strict])
            .chain(marked)
            .collect()
    }
}

/// Check 15: No sentence of a strict section is without an anchor or a mark.
pub fn check(gate: &mut Gate, coverage: &Coverage) {
    let severity = match gate.settings.coverage.as_str() {
        "off" => return,
        "error" => Severity::Error,
        _ => Severity::Warning,
    };
    for name in &coverage.unmatched {
        let message = format!("strict section \"{name}\": no heading has this name");
        gate.report
            .add(severity, Finding::new("strict-section", name, message));
    }
    let mut found = false;
    for sentence in coverage.sentences.iter().filter(|s| s.strict) {
        if !sentence.unseen && sentence.class != Class::Unclassified {
            continue;
        }
        let (page, text) = (sentence.page.to_string(), &sentence.text);
        let place = format!("on page {page}, in {}", sentence.section);
        let finding = if sentence.unseen {
            let message = format!("text that cannot be checked {place}: {text}");
            Finding::new("coverage", text, message).hint(
                "the paper's own code makes this text during the layout: write it as plain text, \
                 or put it in #statement[] or #interpretation[] for the author to approve",
            )
        } else {
            let part = match sentence.partly_marked {
                true => " (its mark covers only a part)",
                false => "",
            };
            Finding::new(
                "coverage",
                text,
                format!("sentence without an anchor{part} {place}: {text}"),
            )
        };
        gate.report.add(severity, finding.page(&page));
        found = true;
    }
    if found {
        gate.report.say(
            "verify:   back it with #metric(), #claim(), a figure, a checked file or a reference; \
             or mark it #statement[] or #interpretation[] for the author to approve",
        );
    }
}

/// Whether a strict section's name stands in a heading, as whole words.
fn names(name: &str, heading: &str) -> bool {
    let words = |text: &str| -> Vec<String> {
        let words = text.split(|c: char| !c.is_alphanumeric());
        let words = words.filter(|word| !word.is_empty());
        words.map(str::to_lowercase).collect()
    };
    let (name, heading) = (words(name), words(heading));
    !name.is_empty() && heading.windows(name.len()).any(|part| part == name)
}

/// The paragraphs, every heading, and the labels of figures with checked content.
fn paragraphs(blocks: &[Value]) -> (Vec<Paragraph>, Vec<String>, Vec<String>) {
    let mut found: Vec<Paragraph> = Vec::new();
    let (mut all, mut headings, mut figures) = (Vec::new(), Vec::new(), Vec::new());
    // A mark or a claim can hold several paragraphs.
    let mut marks: Vec<Class> = Vec::new();
    let mut claims: Rc<Vec<String>> = Rc::default();
    let (mut literals, mut literal) = (0, None);
    for block in blocks {
        let mut now = Paragraph {
            page: number(block, "page"),
            headings: headings.clone(),
            ..Paragraph::default()
        };
        // A footnote is a paragraph of its own.
        let mut notes: Vec<Paragraph> = Vec::new();
        let mut outer: Vec<Paragraph> = Vec::new();
        for token in list(block, "tokens") {
            let (kind, value) = (token[0].as_str(), token[1].as_str());
            let value = value.unwrap_or_default();
            let mark = marks.last().copied();
            let mut add = |piece| {
                now.cells.push(Cell {
                    piece,
                    mark,
                    claims: claims.clone(),
                    literal,
                });
            };
            match kind.unwrap_or_default() {
                kind @ ("t" | "s" | "x") => {
                    for c in value.chars() {
                        add(Piece::Char(c, kind == "t"));
                    }
                }
                "a" => add(Piece::Anchor),
                "r" => add(Piece::Reference(value.into())),
                "e" => add(Piece::Equation(value.into())),
                "?" => add(Piece::Unseen),
                "f" => figures.push(value.to_string()),
                "h" => {
                    let (depth, words) = value.split_once(' ').unwrap_or(("1", value));
                    let depth = depth.parse::<usize>().unwrap_or(1).max(1);
                    headings.resize(depth - 1, String::new());
                    headings.push(tidy(words));
                    all.push(tidy(words));
                }
                "item" => now.item = true,
                "claim" => Rc::make_mut(&mut claims).push(value.into()),
                "lit" => {
                    literals += 1;
                    literal = Some(literals);
                }
                "mark" if value == "interpretation" => marks.push(Class::Interpretation),
                "mark" => marks.push(Class::Statement),
                "note" => {
                    let note = Paragraph {
                        page: now.page,
                        headings: now.headings.clone(),
                        item: true,
                        ..Paragraph::default()
                    };
                    outer.push(std::mem::replace(&mut now, note));
                }
                "end" => match value {
                    "claim" => _ = Rc::make_mut(&mut claims).pop(),
                    "lit" => literal = None,
                    "mark" => _ = marks.pop(),
                    "note" => {
                        if let Some(text) = outer.pop() {
                            notes.push(std::mem::replace(&mut now, text));
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        for paragraph in std::iter::once(now).chain(notes) {
            if paragraph.cells.is_empty() {
                continue;
            }
            match found.last_mut().filter(|last| last.goes_on(&paragraph)) {
                Some(last) => {
                    last.cells.push(Cell {
                        piece: Piece::Char(' ', false),
                        mark: paragraph.cells[0].mark,
                        claims: Rc::default(),
                        literal: None,
                    });
                    last.cells.extend(paragraph.cells);
                }
                None => found.push(paragraph),
            }
        }
    }
    (found, all, figures)
}

impl Paragraph {
    /// Whether `next` goes on with this paragraph's last sentence, as after an
    /// equation on a line of its own.
    fn goes_on(&self, next: &Self) -> bool {
        if self.item || next.item || self.headings != next.headings {
            return false;
        }
        let ended = self.cells.iter().rev().find_map(|cell| match cell.piece {
            Piece::Char(c, _) if c.is_whitespace() || CLOSING.contains(&c) => None,
            Piece::Char(c, _) => Some(ENDS.contains(&c)),
            _ => Some(false),
        });
        let begins = next.cells.iter().find_map(|cell| match cell.piece {
            Piece::Char(c, _) if c.is_whitespace() => None,
            Piece::Char(c, _) => Some(c.is_lowercase()),
            Piece::Equation(_) => Some(true),
            Piece::Anchor => None,
            _ => Some(false),
        });
        ended == Some(false) && begins == Some(true)
    }
}

const ENDS: [char; 4] = ['.', '!', '?', '…'];
const CLOSING: [char; 7] = [')', ']', '"', '\'', '”', '’', '»'];
/// Words whose full stop does not end a sentence.
const ABBREVIATIONS: [&str; 19] = [
    "e.g", "i.e", "al", "fig", "figs", "eq", "eqs", "tab", "ref", "refs", "vs", "cf", "approx",
    "ca", "dr", "prof", "mr", "mrs", "resp",
];
/// These only before a number, as in "No. 4".
const BEFORE_NUMBERS: [&str; 7] = ["no", "nos", "p", "pp", "vol", "sec", "ch"];

/// Split a paragraph after each full stop that ends a sentence.
fn split(cells: &[Cell]) -> Vec<&[Cell]> {
    let mut sentences = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < cells.len() {
        let at = i;
        i += 1;
        let Piece::Char(c, true) = cells[at].piece else {
            continue;
        };
        if !ENDS.contains(&c) {
            continue;
        }
        let closes = |cell: &Cell| matches!(cell.piece, Piece::Char(c, _) if ENDS.contains(&c) || CLOSING.contains(&c));
        while i < cells.len() && closes(&cells[i]) {
            i += 1;
        }
        let space = |cell: &Cell| matches!(cell.piece, Piece::Char(c, _) if c.is_whitespace());
        if i < cells.len() && !space(&cells[i]) {
            continue;
        }
        let next = cells[i..].iter().find_map(|cell| match cell.piece {
            Piece::Char(c, _) if c.is_whitespace() => None,
            Piece::Char(c, _) => Some(c),
            Piece::Anchor => None,
            _ => Some('A'),
        });
        if next.is_some_and(char::is_lowercase)
            || (c == '.' && abbreviated(&cells[start..at], next))
        {
            continue;
        }
        sentences.push(&cells[start..i]);
        start = i;
    }
    sentences.push(&cells[start..]);
    sentences
}

/// Whether the text before a full stop is an abbreviation.
fn abbreviated(before: &[Cell], next: Option<char>) -> bool {
    let word = before.iter().rev().map_while(|cell| match cell.piece {
        Piece::Char(c, true) if c.is_alphabetic() || c == '.' => Some(c),
        _ => None,
    });
    let word: Vec<char> = word.collect();
    let word: String = word.iter().rev().collect::<String>().to_lowercase();
    ABBREVIATIONS.contains(&word.as_str())
        || (BEFORE_NUMBERS.contains(&word.as_str()) && next.is_some_and(|c| c.is_ascii_digit()))
}

/// The class of one sentence. `None` if there are no words in it.
fn classify(cells: &[Cell], anchors: &BTreeSet<&str>) -> Option<Sentence> {
    let mut text = String::new();
    let (mut anchored, mut unseen) = (false, false);
    // Letters, and text nobody can see, under each mark.
    let (mut marked, mut open) = (BTreeSet::new(), false);
    let (mut tests, mut cites): (Vec<String>, Vec<String>) = Default::default();
    let mut literals: Vec<(usize, String)> = Vec::new();
    for cell in cells {
        let Cell { piece, mark, .. } = cell;
        if let (Some(number), Piece::Char(c, _)) = (cell.literal, piece) {
            match literals.last_mut().filter(|(last, _)| *last == number) {
                Some((_, words)) => words.push(*c),
                None => literals.push((number, c.to_string())),
            }
        }
        let counts = match piece {
            Piece::Char(c, _) => {
                text.push(*c);
                c.is_alphabetic()
            }
            Piece::Anchor => {
                anchored = true;
                false
            }
            Piece::Reference(key) => {
                anchored |= anchors.contains(key.as_str());
                if !cites.contains(key) {
                    cites.push(key.clone());
                }
                text += &format!("@{key}");
                false
            }
            Piece::Equation(formula) => {
                text += &format!("${formula}$");
                false
            }
            Piece::Unseen => {
                unseen |= mark.is_none();
                text += "[?]";
                true
            }
        };
        if counts {
            for test in cell.claims.iter() {
                anchored = true;
                if !tests.contains(test) {
                    tests.push(test.clone());
                }
            }
            match mark {
                Some(mark) => _ = marked.insert(*mark),
                None => open = true,
            }
        }
    }
    if marked.is_empty() && !open {
        return None;
    }
    let class = match marked.first() {
        Some(mark) if !open => *mark,
        _ if anchored => Class::Anchored,
        _ => Class::Unclassified,
    };
    Some(Sentence {
        text: tidy(&text).trim().into(),
        class,
        unseen,
        partly_marked: open && !marked.is_empty(),
        tests,
        cites,
        literals: literals.into_iter().map(|(_, words)| words).collect(),
        page: 0,
        section: String::new(),
        chapter: String::new(),
        strict: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(blocks: Value) -> Coverage {
        let facts = json!({"strict": [["Results"]], "cited": ["doe2020"], "blocks": blocks});
        Coverage::read(&facts).unwrap()
    }

    /// The sentences of one paragraph, each with the first letter of its class.
    fn classes(tokens: Value) -> Vec<String> {
        let coverage = read(json!([{"page": 1, "tokens": tokens}]));
        let shown = coverage.sentences.iter().map(|s| {
            let class = format!("{:?}", s.class);
            format!("{} {}", &class[..1], s.text)
        });
        shown.collect()
    }

    #[test]
    fn where_sentences_end() {
        let ends = |text: &str, wanted: &[&str]| {
            let found = classes(json!([["t", text]]));
            let found: Vec<&str> = found.iter().map(|s| &s[2..]).collect();
            assert_eq!(found, wanted, "{text}");
        };
        ends(
            "One here. Two there! Three? Yes",
            &["One here.", "Two there!", "Three?", "Yes"],
        );
        ends(
            "Sensors, e.g. Alpha, drift. So.",
            &["Sensors, e.g. Alpha, drift.", "So."],
        );
        ends(
            "Doe et al. Showed it (see Fig. 3). Next.",
            &["Doe et al. Showed it (see Fig. 3).", "Next."],
        );
        ends("E. coli grew. It died.", &["E. coli grew.", "It died."]);
        ends(
            "Sample No. 4 broke. The answer is no. We stop.",
            &["Sample No. 4 broke.", "The answer is no.", "We stop."],
        );
        ends(
            "(It is so.) \"Is it?\" We ask.",
            &["(It is so.)", "\"Is it?\"", "We ask."],
        );
        ends(
            "At 3.5 m and v1.2 it ran... Then not.",
            &["At 3.5 m and v1.2 it ran...", "Then not."],
        );
        ends("In group A. The rest.", &["In group A.", "The rest."]);
        ends(" ... ", &[]);
    }

    #[test]
    fn what_backs_a_sentence() {
        let is = |tokens: Value, wanted: &[&str]| assert_eq!(classes(tokens), wanted);
        // A value's own full stop ends nothing, and it backs its own sentence only.
        is(
            json!([
                ["t", "It is safe. The mean is "],
                ["a", "metric"],
                ["s", "14.79 St. A"],
                ["t", ". It is good."]
            ]),
            &[
                "U It is safe.",
                "A The mean is 14.79 St. A.",
                "U It is good.",
            ],
        );
        is(
            json!([
                ["t", "So says "],
                ["r", "doe2020"],
                ["t", ". See "],
                ["r", "eq:ols"],
                ["t", "."]
            ]),
            &["A So says @doe2020.", "U See @eq:ols."],
        );
        // A claim backs each sentence it reaches.
        is(
            json!([
                ["claim", "a > b"],
                ["t", "It rose. It fell"],
                ["end", "claim"],
                ["t", ". It stopped."]
            ]),
            &["A It rose.", "A It fell.", "U It stopped."],
        );
        is(
            json!([
                ["mark", "statement"],
                ["t", "We use "],
                ["a", "metric"],
                ["s", "3"],
                ["t", " units."],
                ["end", "mark"],
                ["t", " They hum."]
            ]),
            &["S We use 3 units.", "U They hum."],
        );
        is(
            json!([
                ["mark", "interpretation"],
                ["t", "This may matter"],
                ["end", "mark"],
                ["t", "."]
            ]),
            &["I This may matter."],
        );
        // A mark around a part does not count.
        is(
            json!([
                ["t", "It is safe, "],
                ["mark", "interpretation"],
                ["t", "we think"],
                ["end", "mark"],
                ["t", "."]
            ]),
            &["U It is safe, we think."],
        );
        is(json!([["?", ""]]), &["U [?]"]);
        is(json!([["e", ""], ["a", "metric"]]), &[]);
    }

    #[test]
    fn paragraphs_and_sections() {
        let words = |text: &str| json!({"page": 2, "tokens": [["t", text]]});
        let heading = |text: &str| json!({"page": 1, "tokens": [["h", text]]});
        let equation = json!({"page": 2, "tokens": [["e", "y = 1"], ["a", "metric"]]});
        let coverage = read(json!([
            words("Before."),
            heading("1 Results and discussion"),
            words("The model is"),
            equation,
            words("where the drift counts."),
            heading("2 Details"),
            words("A list:"),
            {"page": 3, "tokens": [["item", ""], ["t", "first"]]},
            {"page": 3, "tokens": [["item", ""], ["t", "second"], ["note", ""], ["t", "A note."], ["end", "note"]]},
            {"page": 3, "tokens": [["f", "fig:a"]]},
            words("As @a shows."),
            {"page": 3, "tokens": [["t", "As "], ["r", "fig:a"], ["t", " shows."]]},
            heading("1 Resulting matters"),
            words("After."),
        ]));
        let found = coverage.sentences.iter();
        let found = found.map(|s| (s.text.as_str(), s.section.as_str(), s.strict, s.class));
        let found: Vec<_> = found.collect();
        use Class::{Anchored, Unclassified};
        assert_eq!(
            found,
            [
                ("Before.", "", false, Unclassified),
                (
                    "The model is $y = 1$ where the drift counts.",
                    "Results and discussion",
                    true,
                    Anchored
                ),
                ("A list:", "Details", true, Unclassified),
                ("first", "Details", true, Unclassified),
                ("second", "Details", true, Unclassified),
                ("A note.", "Details", true, Unclassified),
                ("As @a shows.", "Details", true, Unclassified),
                ("As @fig:a shows.", "Details", true, Anchored),
                ("After.", "Resulting matters", false, Unclassified),
            ]
        );
        let sections = coverage.json()["sections"].clone();
        assert_eq!(sections.as_array().unwrap().len(), 3);
        assert_eq!(sections[1]["section"], "Results and discussion");
        assert_eq!(sections[1]["anchored"], 2);
        assert!(coverage.unmatched.is_empty());
    }

    #[test]
    fn names_that_match_no_heading() {
        let facts = json!({"strict": [["Results", "Findings"]], "blocks": [{"page": 1, "tokens": [["h", "1 Results"]]}]});
        assert_eq!(Coverage::read(&facts).unwrap().unmatched, ["Findings"]);
        // The usual names need not all be there, and older helpers record nothing.
        let facts = json!({"strict": [USUAL], "blocks": []});
        assert!(Coverage::read(&facts).unwrap().unmatched.is_empty());
        assert!(Coverage::read(&json!({"strict": []})).is_none());
    }
}
