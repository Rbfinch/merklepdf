//! What only a person can judge, for `mpdf review`: each sentence with what stands
//! behind it, and the words of titles, captions and descriptions.
//!
//! The checks show that a value, a test or a reference exists. Whether the sentence
//! says the same is left to the author.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::estimates;
use super::prose::{Class, Coverage, Sentence};
use super::{list, number, text, tidy};

/// Something to read and agree with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// One of [`KINDS`].
    pub kind: &'static str,
    pub text: String,
    /// What stands behind it: tests, references with passages, literals.
    pub behind: Vec<String>,
    /// Page and section. Not in the record, as they follow from the rest.
    pub place: String,
}

/// The kinds, in the order they are shown, each with the question to answer.
pub const KINDS: [(&str, &str, &str); 9] = [
    (
        "interpretation",
        "Your judgement",
        "do you stand behind it?",
    ),
    ("statement", "Stated, not computed", "is it true?"),
    ("unbacked", "Nothing behind it", "is it true?"),
    (
        "claim",
        "Claims",
        "does each test say what its sentence says?",
    ),
    (
        "citation",
        "Citations",
        "does the work say this? Compare each passage with it",
    ),
    (
        "literal",
        "Typed numbers",
        "is each number right, and its reason true?",
    ),
    (
        "words",
        "Titles, captions and descriptions",
        "do they say what is there?",
    ),
    (
        "reference",
        "References used outside the sentences above",
        "do they fit where they are cited?",
    ),
    (
        "backed",
        "Sentences with values, figures or files",
        "do the words go further than these show?",
    ),
];

/// Everything to review.
#[derive(Debug, Clone, Default)]
pub struct Review {
    pub items: Vec<Item>,
    /// What could not be listed.
    pub notes: Vec<String>,
}

impl Review {
    pub fn read(facts: &Value, coverage: Option<&Coverage>) -> Self {
        let mut review = Self::default();
        let passages: BTreeMap<String, String> = estimates::passages(facts).into_iter().collect();
        let cited = list(facts, "cited").iter().filter_map(Value::as_str);
        let cited: BTreeSet<&str> = cited.collect();
        let reference = |key: &str| match passages.get(key) {
            Some(passage) => format!("cites {key}: {passage}"),
            None => format!("cites {key}, without a passage"),
        };
        let mut tests: BTreeMap<&str, (String, u64)> = BTreeMap::new();
        for claim in list(facts, "claims") {
            let (test, values) = (text(claim, "expr"), text(claim, "values"));
            let shown = format!("test {} [{}]", tidy(test), tidy(values));
            tests.entry(test).or_insert((shown, number(claim, "page")));
        }
        let mut reasons: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        for literal in list(facts, "reasons") {
            let of = reasons.entry(text(literal, "text")).or_default();
            of.insert(tidy(text(literal, "reason")).trim().into());
        }
        let literal = |words: &str| {
            let why: Vec<&str> = reasons
                .get(words)
                .into_iter()
                .flatten()
                .map(String::as_str)
                .collect();
            match why.is_empty() {
                true => format!("typed {}, without a reason", tidy(words)),
                false => format!("typed {}: {}", tidy(words), why.join("; ")),
            }
        };

        // What the sentences show. The rest stands in a figure, a table or a heading.
        let (mut tested, mut referred) = (BTreeSet::new(), BTreeSet::new());
        let mut typed: BTreeMap<&str, usize> = BTreeMap::new();
        for sentence in coverage.map_or(&[][..], |c| &c.sentences) {
            let cites = sentence.cites.iter().map(String::as_str);
            let cites: Vec<&str> = cites.filter(|key| cited.contains(key)).collect();
            let mut behind = Vec::new();
            for test in &sentence.tests {
                let shown = tests.get(test.as_str()).map(|(shown, _)| shown.clone());
                behind.push(shown.unwrap_or_else(|| format!("test {}", tidy(test))));
                tested.insert(test.as_str());
            }
            behind.extend(cites.iter().map(|key| reference(key)));
            referred.extend(&cites);
            for words in &sentence.literals {
                behind.push(literal(words));
                *typed.entry(words).or_default() += 1;
            }
            review.items.push(Item {
                kind: kind(sentence, !cites.is_empty()),
                text: sentence.text.clone(),
                behind,
                place: place(sentence.page, &sentence.section),
            });
        }
        let elsewhere = "(in a figure, table or heading)";
        let mut add = |kind, text: &str, behind: String, page| {
            let behind = Some(behind).filter(|b| !b.is_empty());
            review.items.push(Item {
                kind,
                text: tidy(text).trim().into(),
                behind: behind.into_iter().collect(),
                place: place(page, ""),
            });
        };
        for (test, (shown, page)) in &tests {
            if !tested.contains(test) {
                add("claim", elsewhere, shown.clone(), *page);
            }
        }
        let mut pages: BTreeMap<&str, u64> = BTreeMap::new();
        for cite in list(facts, "citepages") {
            pages
                .entry(text(cite, "key"))
                .or_insert(number(cite, "page"));
        }
        for key in cited.difference(&referred) {
            let page = pages.get(key).copied().unwrap_or(0);
            add("reference", elsewhere, reference(key), page);
        }
        for words in list(facts, "literals").iter().filter_map(Value::as_str) {
            match typed.get_mut(words).filter(|left| **left > 0) {
                Some(left) => *left -= 1,
                None => {
                    let of = list(facts, "reasons").iter();
                    let page = of
                        .filter(|r| text(r, "text") == words)
                        .map(|r| number(r, "page"));
                    add(
                        "literal",
                        elsewhere,
                        literal(words),
                        page.min().unwrap_or(0),
                    );
                }
            }
        }
        let words = list(facts, "wording");
        for one in words {
            let what = text(one, "what");
            let what = match text(one, "key") {
                "" => what.to_string(),
                key => format!("{what} of {key}"),
            };
            add("words", text(one, "text"), what, number(one, "page"));
        }

        if coverage.is_none() {
            review.notes.push(
                "this paper's mpdf.typ is older and does not record its sentences: read them in the paper"
                    .into(),
            );
        } else {
            let captions = words.iter().filter(|w| text(w, "what") == "caption");
            let hidden = list(facts, "figs").len().saturating_sub(captions.count());
            if hidden > 0 {
                review.notes.push(format!(
                    "{hidden} figure(s) or table(s) not made with #verified-fig(): read them in the paper"
                ));
            }
            let unseen = coverage.map_or(0, |c| c.sentences.iter().filter(|s| s.unseen).count());
            if unseen > 0 {
                review.notes.push(format!(
                    "{unseen} sentence(s) hold text, shown as [?], that only the layout knows: read them in the paper"
                ));
            }
        }
        review
    }
}

fn kind(sentence: &Sentence, cites: bool) -> &'static str {
    match sentence.class {
        Class::Interpretation => "interpretation",
        Class::Statement => "statement",
        _ if !sentence.tests.is_empty() => "claim",
        _ if cites => "citation",
        _ if !sentence.literals.is_empty() => "literal",
        Class::Unclassified => "unbacked",
        Class::Anchored => "backed",
    }
}

fn place(page: u64, section: &str) -> String {
    match (page, section) {
        (0, _) => String::new(),
        (_, "") => format!("page {page}"),
        _ => format!("page {page}, {section}"),
    }
}
