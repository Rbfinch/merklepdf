//! `mpdf review`: what only the author can judge, with what is new since the paper
//! was last signed.
//!
//! The record is the text that a signature will cover: the hash of every file the
//! paper is made from, and each item to judge. It leaves out what differs between
//! computers, such as the versions of tools, and what follows from the rest, such as
//! page numbers.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use crate::config::{FILE, Paper};
use crate::gate::review::{Item, KINDS, Review};
use crate::gate::sha256;

/// Where the last review is written.
pub const REVIEW: &str = "build/review.txt";
const VERSION: &str = "mpdf-review-v1";

/// The record of a paper, as lines of kind, key and value.
pub struct Record(BTreeSet<[String; 3]>);

impl Record {
    /// The record of the paper as it is now.
    pub fn make(
        paper: &Paper,
        lock: &Path,
        dag_root: &str,
        review: &Review,
    ) -> Result<Self, String> {
        let Self(mut lines) = Self::files(paper, lock, dag_root)?;
        // Several items can share their text.
        let mut items: BTreeMap<(&str, &str), Vec<String>> = BTreeMap::new();
        for item in &review.items {
            let of = items.entry((item.kind, &item.text)).or_default();
            of.push(item.behind.join("; "));
        }
        for ((kind, text), mut behind) in items {
            behind.sort();
            lines.insert([kind.into(), text.into(), behind.join(" | ")]);
        }
        Ok(Self(lines))
    }

    /// The part that decides whether a paper is what was signed. The items follow
    /// from it, and one that prints an action hash differs between computers.
    pub fn files(paper: &Paper, lock: &Path, dag_root: &str) -> Result<Self, String> {
        let mut lines = BTreeSet::new();
        let lock_exists = lock.is_file();
        let lock = lock.to_string_lossy().into_owned();
        let files = [&FILE.to_string(), &paper.source, &lock].map(String::from);
        // Without a lock there is no result to sign yet, only text to read.
        let files = files.into_iter().filter(|f| *f != lock || lock_exists);
        for file in files
            .chain(paper.inputs.clone())
            .chain(paper.references.clone())
            .chain(paper.authors.clone())
        {
            let hash = sha256(file.as_ref()).ok_or_else(|| format!("could not read {file}"))?;
            lines.insert(["file".into(), file, format!("sha256:{hash}")]);
        }
        lines.insert(["results".into(), "dag_root".into(), dag_root.into()]);
        Ok(Self(lines))
    }

    /// Read a record. `None` if it is of another version or not a record.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        if lines.next()? != VERSION {
            return None;
        }
        let lines = lines.map(|line| {
            let mut fields = line.splitn(3, '\t').map(String::from);
            Some([fields.next()?, fields.next()?, fields.next()?])
        });
        lines.collect::<Option<_>>().map(Self)
    }

    pub fn text(&self) -> String {
        let mut text = format!("{VERSION}\n");
        for line in &self.0 {
            text += &(line.join("\t") + "\n");
        }
        text
    }

    /// The items of `other` that this record does not have like that.
    pub fn items_not_in<'a>(&'a self, other: &'a Self) -> Vec<&'a [String; 3]> {
        let item = |line: &&[String; 3]| line[0] != "file" && line[0] != "results";
        other.0.difference(&self.0).filter(item).collect()
    }

    fn get(&self, kind: &str, key: &str) -> Option<&str> {
        let found = self.0.iter().find(|line| line[0] == kind && line[1] == key);
        found.map(|line| line[2].as_str())
    }

    /// The files and results that differ from `old`, or are new or gone.
    pub fn changed_files<'a>(&'a self, old: &'a Self) -> Vec<&'a str> {
        let part = |record: &Self| -> BTreeSet<[String; 3]> {
            let of = |line: &&[String; 3]| line[0] == "file" || line[0] == "results";
            record.0.iter().filter(of).cloned().collect()
        };
        let (new, was) = (part(self), part(old));
        let names = self.0.iter().chain(&old.0);
        let differ = names.filter(|line| new.contains(*line) != was.contains(*line));
        let names: BTreeSet<&str> = differ.map(|line| line[1].as_str()).collect();
        let shown = names.into_iter().map(|name| match name {
            "dag_root" => "the results",
            name => name,
        });
        shown.collect()
    }
}

/// The review as the author reads it: everything, or what differs from `old`.
pub fn show(
    document: &str,
    review: &Review,
    record: &Record,
    old: Option<&Record>,
    all: bool,
) -> String {
    let mut out = String::new();
    let state = |item: &Item| match old {
        None => "",
        Some(old) => match (
            old.get(item.kind, &item.text),
            record.get(item.kind, &item.text),
        ) {
            (None, _) => "new",
            (was, is) if was != is => "changed",
            _ => "same",
        },
    };
    let shown = |item: &&Item| all || state(item) != "same";
    let count = review.items.iter().filter(shown).count();
    let total = review.items.len();
    let _ = match old {
        None => writeln!(
            out,
            "Review of {document}: {total} item(s). It has not been signed before."
        ),
        Some(_) if all => writeln!(out, "Review of {document}: all {total} item(s)"),
        Some(_) => writeln!(
            out,
            "Review of {document}: {count} of {total} item(s) are new or changed since it was signed (--all shows every one)"
        ),
    };
    for (kind, title, question) in KINDS {
        let items: Vec<&Item> = review
            .items
            .iter()
            .filter(|i| i.kind == kind)
            .filter(shown)
            .collect();
        if items.is_empty() {
            continue;
        }
        let _ = writeln!(out, "\n{title} ({}): {question}", items.len());
        for item in items {
            let state = match state(item) {
                "" | "same" => String::new(),
                state => format!("{state}: "),
            };
            let place = match item.place.as_str() {
                "" => String::new(),
                place => format!("  [{place}]"),
            };
            let _ = writeln!(out, "\n  {state}{}{place}", item.text);
            for behind in &item.behind {
                let _ = writeln!(out, "      {behind}");
            }
            if let Some(was) = old.and_then(|old| old.get(item.kind, &item.text))
                && state.starts_with("changed")
            {
                let _ = writeln!(out, "      before: {was}");
            }
        }
    }
    if let Some(old) = old {
        let kinds = KINDS.map(|(kind, ..)| kind);
        let gone = |line: &&[String; 3]| {
            kinds.contains(&line[0].as_str()) && record.get(&line[0], &line[1]).is_none()
        };
        let gone: Vec<_> = old.0.iter().filter(gone).collect();
        if !gone.is_empty() {
            let _ = writeln!(
                out,
                "\nNo longer there, or of another kind ({})",
                gone.len()
            );
            for [kind, text, _] in gone {
                let _ = writeln!(out, "\n  {kind}: {text}");
            }
        }
        let files = record.changed_files(old);
        if !files.is_empty() {
            let _ = writeln!(out, "\nChanged files: {}", files.join(", "));
        }
    }
    if !review.notes.is_empty() {
        out.push('\n');
        for note in &review.notes {
            let _ = writeln!(out, "Not listed: {note}");
        }
    }
    out
}

/// Where a paper's signed record is kept.
pub fn record_file(source: &str) -> String {
    format!("{}.review", source.strip_suffix(".typ").unwrap_or(source))
}
