//! Experiment for the roadmap's sentence coverage: split the paper into
//! sentences with Typst's own syntax tree and say what each is anchored to.
//!
//! It reads the source, not the laid-out document, so it knows helpers only
//! by name. An anchor shows that a sentence contains something checked. It
//! does not show that the rest of the sentence follows from it.

use std::collections::BTreeMap;

use serde::Serialize;
use typst::syntax::{LinkedNode, Source, SyntaxKind, SyntaxNode, parse};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    /// Contains a metric, claim, reference or other checked element.
    Anchored,
    /// Contains only a number the author exempted with `#literal`.
    Literal,
    /// Contains nothing that is checked.
    Unanchored,
}

#[derive(Debug, Serialize)]
pub struct Sentence {
    pub section: String,
    pub line: usize,
    pub class: Class,
    pub anchors: Vec<String>,
    pub text: String,
}

/// Every sentence of the document, in order.
pub fn classify(source: &Source) -> Vec<Sentence> {
    let mut labels = BTreeMap::new();
    collect_labels(&LinkedNode::new(source.root()), &mut labels);
    let mut walker = Walker {
        source,
        labels,
        section: String::new(),
        units: Vec::new(),
        active: Vec::new(),
        out: Vec::new(),
    };
    walker.markup(&LinkedNode::new(source.root()));
    walker.flush();
    walker.out
}

/// The names of the labels in a document's source.
pub fn labels(text: &str) -> Vec<String> {
    let mut labels = BTreeMap::new();
    collect_labels(&LinkedNode::new(&parse(text)), &mut labels);
    labels.into_keys().collect()
}

/// Every label, and whether it names a generated figure or table. A label on
/// an equation or heading is only a place in the text, not evidence.
fn collect_labels(node: &LinkedNode, labels: &mut BTreeMap<String, bool>) {
    if node.kind() == SyntaxKind::Label {
        let generated = node.parent_kind() != Some(SyntaxKind::Markup)
            || node.prev_sibling_kind() == Some(SyntaxKind::FuncCall);
        let name = node.full_text().trim_matches(['<', '>']).to_string();
        labels.insert(name, generated);
    }
    for child in node.children() {
        collect_labels(&child, labels);
    }
}

/// One character of running text, or one element that is never split.
struct Unit {
    text: String,
    splittable: bool,
    offset: usize,
    anchors: Vec<String>,
}

struct Walker<'a> {
    source: &'a Source,
    labels: BTreeMap<String, bool>,
    section: String,
    units: Vec<Unit>,
    /// Anchors that cover the text being read, such as an enclosing claim.
    active: Vec<String>,
    out: Vec<Sentence>,
}

impl Walker<'_> {
    fn markup(&mut self, node: &LinkedNode) {
        for child in node.children() {
            self.element(&child);
        }
    }

    fn element(&mut self, node: &LinkedNode) {
        match node.kind() {
            SyntaxKind::Text
            | SyntaxKind::SmartQuote
            | SyntaxKind::Escape
            | SyntaxKind::Shorthand => {
                for (at, ch) in node.leaf_text().char_indices() {
                    self.push(ch.into(), true, node.offset() + at, None);
                }
            }
            SyntaxKind::Space | SyntaxKind::Linebreak => {
                self.push(" ".into(), true, node.offset(), None)
            }
            SyntaxKind::Parbreak if self.continues(node) => {
                self.push(" ".into(), true, node.offset(), None)
            }
            SyntaxKind::Parbreak => self.flush(),
            SyntaxKind::Heading => {
                self.flush();
                self.section = node
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::Markup)
                    .map(|c| c.full_text().to_string())
                    .collect();
            }
            SyntaxKind::Strong | SyntaxKind::Emph => {
                let body = node.children().find(|c| c.kind() == SyntaxKind::Markup);
                if let Some(body) = body {
                    self.markup(&body);
                }
            }
            SyntaxKind::ListItem | SyntaxKind::EnumItem | SyntaxKind::TermItem => {
                self.flush();
                for child in node.children() {
                    if child.kind() == SyntaxKind::Markup {
                        self.markup(&child);
                    }
                }
                self.flush();
            }
            SyntaxKind::Ref => {
                let text = node.full_text();
                let target = text.trim_start_matches('@');
                let target = target.split('[').next().unwrap_or(target);
                let anchor = match self.labels.get(target) {
                    None => Some(format!("reference:{target}")),
                    Some(true) => Some(format!("figure:{target}")),
                    Some(false) => None,
                };
                self.push(format!("@{target}"), false, node.offset(), anchor);
            }
            SyntaxKind::Equation => {
                let mut anchors = Vec::new();
                calls_in(node, &mut anchors);
                let at = self.units.len();
                self.push(node.full_text().into(), false, node.offset(), None);
                self.units[at].anchors.extend(anchors);
            }
            SyntaxKind::Raw => self.push(node.full_text().into(), false, node.offset(), None),
            SyntaxKind::FuncCall => self.call(node),
            SyntaxKind::ShowRule => self.template(node),
            _ => {}
        }
    }

    /// Whether a blank line falls inside a sentence that contains a displayed
    /// equation: "the model is", equation, "which explains ...".
    fn continues(&self, blank: &LinkedNode) -> bool {
        let Some(last) = self.units.iter().rev().find(|u| !u.text.trim().is_empty()) else {
            return false;
        };
        let Some(next) = blank.next_sibling() else {
            return false;
        };
        match next.kind() {
            SyntaxKind::Equation => !matches!(last.text.as_str(), "." | "!" | "?"),
            SyntaxKind::Text => {
                last.text.starts_with("$ ")
                    && next.leaf_text().starts_with(|c: char| c.is_lowercase())
            }
            _ => false,
        }
    }

    /// A helper call: its name decides the anchor, its content is read as text.
    fn call(&mut self, node: &LinkedNode) {
        let name = callee(node);
        let anchor = anchor_of(node, &name);
        if name == "verified-fig" {
            // The caption is text of its own, outside the paragraph around it.
            self.flush();
            let section = std::mem::replace(&mut self.section, "Figure caption".into());
            self.contents(node);
            self.flush();
            self.section = section;
            return;
        }
        let has_content = self.has_content(node);
        if has_content {
            let depth = self.active.len();
            self.active.extend(anchor);
            self.contents(node);
            self.active.truncate(depth);
        } else if let Some(anchor) = anchor {
            self.push(format!("[{anchor}]"), false, node.offset(), Some(anchor));
        } else if name == "raw" {
            self.push("[raw]".into(), false, node.offset(), None);
        }
    }

    fn has_content(&self, call: &LinkedNode) -> bool {
        call.children()
            .filter(|c| c.kind() == SyntaxKind::Args)
            .flat_map(|args| args.children().collect::<Vec<_>>())
            .any(|arg| arg.kind() == SyntaxKind::ContentBlock)
    }

    fn contents(&mut self, call: &LinkedNode) {
        for args in call.children().filter(|c| c.kind() == SyntaxKind::Args) {
            for arg in args
                .children()
                .filter(|c| c.kind() == SyntaxKind::ContentBlock)
            {
                self.block(&arg);
            }
        }
    }

    fn block(&mut self, content: &LinkedNode) {
        for body in content
            .children()
            .filter(|c| c.kind() == SyntaxKind::Markup)
        {
            self.markup(&body);
        }
    }

    /// `#show: paper.with(title: [...], abstract: [...])`.
    fn template(&mut self, node: &LinkedNode) {
        if node.kind() == SyntaxKind::Named {
            let name = node.children().next().map(|c| c.full_text().to_string());
            let section = match name.as_deref() {
                Some("title") => "Title",
                Some("abstract") => "Abstract",
                _ => return,
            };
            self.flush();
            let before = std::mem::replace(&mut self.section, section.into());
            for block in node
                .children()
                .filter(|c| c.kind() == SyntaxKind::ContentBlock)
            {
                self.block(&block);
            }
            self.flush();
            self.section = before;
            return;
        }
        for child in node.children() {
            self.template(&child);
        }
    }

    fn push(&mut self, text: String, splittable: bool, offset: usize, anchor: Option<String>) {
        let mut anchors = self.active.clone();
        anchors.extend(anchor);
        self.units.push(Unit {
            text,
            splittable,
            offset,
            anchors,
        });
    }

    /// End of a paragraph: split what was read into sentences.
    fn flush(&mut self) {
        let units = std::mem::take(&mut self.units);
        let mut start = 0;
        for i in 0..units.len() {
            if ends_sentence(&units, start, i) {
                self.emit(&units[start..=i]);
                start = i + 1;
            }
        }
        self.emit(&units[start..]);
    }

    fn emit(&mut self, units: &[Unit]) {
        let text: String = units.iter().map(|u| u.text.as_str()).collect();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.chars().any(char::is_alphanumeric) {
            return;
        }
        let first = units.iter().find(|u| !u.text.trim().is_empty());
        let offset = first.map_or(0, |u| u.offset);
        let mut anchors: Vec<String> = Vec::new();
        for anchor in units.iter().flat_map(|u| &u.anchors) {
            if !anchors.contains(anchor) {
                anchors.push(anchor.clone());
            }
        }
        let class = if anchors.iter().any(|a| a != "literal") {
            Class::Anchored
        } else if anchors.is_empty() {
            Class::Unanchored
        } else {
            Class::Literal
        };
        let line = self
            .source
            .lines()
            .byte_to_line(offset)
            .map_or(0, |l| l + 1);
        self.out.push(Sentence {
            section: self.section.clone(),
            line,
            class,
            anchors,
            text,
        });
    }
}

/// Whether the sentence that began at `start` ends at unit `i`.
fn ends_sentence(units: &[Unit], start: usize, i: usize) -> bool {
    const ABBREVIATIONS: &[&str] = &[
        "e.g", "i.e", "al", "fig", "figs", "eq", "vs", "cf", "ca", "dr", "no", "approx",
    ];
    let unit = &units[i];
    if !unit.splittable || !matches!(unit.text.as_str(), "." | "!" | "?") {
        return false;
    }
    let mut rest = units[i + 1..].iter();
    match rest.next() {
        None => return true,
        Some(next) if next.splittable && next.text.trim().is_empty() => {}
        Some(_) => return false,
    }
    if let Some(next) = rest.find(|u| !u.text.trim().is_empty())
        && next.splittable
        && next.text.chars().any(char::is_lowercase)
    {
        return false;
    }
    let word: String = units[start..i]
        .iter()
        .rev()
        .take_while(|u| u.splittable && !u.text.trim().is_empty())
        .map(|u| u.text.as_str())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let word = word.trim_start_matches('(').to_lowercase();
    !ABBREVIATIONS.contains(&word.as_str())
}

fn callee(call: &LinkedNode) -> String {
    call.children()
        .next()
        .map_or(String::new(), |c| c.full_text().into())
}

/// What a helper call anchors its sentence to, by the helper's name.
fn anchor_of(call: &SyntaxNode, name: &str) -> Option<String> {
    let args = call.children().find(|c| c.kind() == SyntaxKind::Args)?;
    let first = || {
        args.children()
            .find(|c| matches!(c.kind(), SyntaxKind::Str | SyntaxKind::Array))
            .map_or(String::new(), |c| {
                c.full_text().to_string().replace('"', "")
            })
    };
    match name {
        "metric" | "claim" | "source" | "computed-by" => Some(format!("{name}:{}", first())),
        "literal" => Some("literal".into()),
        "raw" if args.full_text().contains("manifest.") => Some("manifest".into()),
        _ => None,
    }
}

/// Anchors of the helper calls inside an equation.
fn calls_in(node: &SyntaxNode, anchors: &mut Vec<String>) {
    if node.kind() == SyntaxKind::FuncCall
        && let Some(name) = node.children().next()
    {
        anchors.extend(anchor_of(node, &name.full_text()));
    }
    for child in node.children() {
        calls_in(child, anchors);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(Class, String)> {
        classify(&Source::detached(text))
            .into_iter()
            .map(|s| (s.class, s.text))
            .collect()
    }

    #[test]
    fn splits_and_classifies() {
        let found = read(
            "= Results\n\nIt rose by #metric(\"slope\"). Sensors are safe, e.g. here.\n\
             A third, by Smith et al. Agrees @smith.\n\n#claim(\"a > b\")[A wins. B loses.]",
        );
        let classes: Vec<Class> = found.iter().map(|(class, _)| *class).collect();
        use Class::{Anchored, Unanchored};
        assert_eq!(
            classes,
            [Anchored, Unanchored, Anchored, Anchored, Anchored]
        );
        assert_eq!(found[1].1, "Sensors are safe, e.g. here.");
    }

    #[test]
    fn displayed_equation_stays_in_its_sentence() {
        let found = read("The model is\n\n$ y = #metric(\"b\") $\n\nwhich fits. It ends.");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, Class::Anchored);
    }

    #[test]
    fn pointing_at_an_equation_is_not_evidence() {
        assert_eq!(
            read("$ y = x $ <eq:a>\n\nSee @eq:a now.")[1].0,
            Class::Unanchored
        );
    }

    #[test]
    fn literal_alone_is_not_an_anchor() {
        assert_eq!(read("It is #literal[5] metres.")[0].0, Class::Literal);
    }

    #[test]
    fn decimal_points_do_not_split() {
        assert_eq!(read("The value 1.5 is typed.").len(), 1);
    }
}
