//! What the checks need to know about the document, and what to say when it
//! does not compile.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

use super::report::Finding;
use crate::nearest::nearest;

/// The Typst expression that collects everything in one layout pass. The same
pub const QUERY: &str = include_str!("facts.typ");

/// The document's facts, or Typst's reasons for not giving any.
#[derive(Debug, Clone, Default)]
pub struct Evaluation {
    /// Typst's exit code.
    pub code: i32,
    /// JSON, when the code is 0.
    pub facts: Vec<u8>,
    /// Errors and warnings, as Typst prints them.
    pub messages: String,
}

impl Evaluation {
    /// Evaluate the document with the `typst` program. `options` are those the
    /// paper is compiled with (see [`crate::project::typst_options`]).
    pub fn run(
        root: &str,
        document: &str,
        options: &[String],
        environment: &[(&str, &Path)],
    ) -> Self {
        let output = Command::new("typst")
            .args(["eval", "--root", root])
            .args(options)
            .args(["--in", document, QUERY.trim_end()])
            .envs(environment.iter().copied())
            .stdin(Stdio::null())
            .output();
        match output {
            Ok(output) => Self {
                code: output.status.code().unwrap_or(1),
                facts: output.stdout,
                messages: String::from_utf8_lossy(&output.stderr).into_owned(),
            },
            Err(e) => Self {
                code: 127,
                facts: Vec::new(),
                messages: format!("error: could not run typst: {e}\n"),
            },
        }
    }

    /// Save to FILE, FILE.err and FILE.rc, for a later run of either gate.
    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(dir) = file.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(file, &self.facts)?;
        std::fs::write(beside(file, "err"), &self.messages)?;
        std::fs::write(beside(file, "rc"), format!("{}\n", self.code))
    }

    /// Read what `save` wrote. `None` when a part is missing.
    pub fn load(file: &Path) -> Option<Self> {
        let messages = std::fs::read(beside(file, "err")).ok()?;
        let code = std::fs::read_to_string(beside(file, "rc")).ok()?;
        Some(Self {
            code: code.trim().parse().unwrap_or(1),
            facts: std::fs::read(file).ok()?,
            messages: String::from_utf8_lossy(&messages).into_owned(),
        })
    }

    /// Typst's warnings as (place, message). The place is `-` when unknown.
    pub fn warnings(&self) -> Vec<(String, String)> {
        let mut found: Vec<(String, String)> = Vec::new();
        let mut waiting: Option<&str> = None;
        for line in self.messages.lines() {
            if let Some(message) = line.strip_prefix("warning:") {
                found.extend(waiting.map(|m| ("-".into(), m.into())));
                waiting = Some(message.trim_start_matches(' '));
            } else if let Some((_, place)) = line.rsplit_once("┌─")
                && let Some(message) = waiting.take()
            {
                let place = place.trim_start_matches(' ');
                let place = place.split(' ').next().unwrap_or_default();
                found.push((place.into(), message.into()));
            }
        }
        found.extend(waiting.map(|m| ("-".into(), m.into())));
        found.retain(|(_, message)| !message.is_empty());
        found
    }
}

fn beside(file: &Path, suffix: &str) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(".");
    name.push(suffix);
    name.into()
}

/// The start of a text up to the last `:LINE:COLUMN` in its first word.
fn place(text: &str) -> Option<&str> {
    let word = text.split(' ').next()?;
    let number = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let colons: Vec<usize> = word.match_indices(':').map(|(i, _)| i).collect();
    let pair = colons
        .windows(2)
        .rev()
        .find(|pair| number(&word[pair[0] + 1..]) == pair[1] - pair[0] - 1)?;
    Some(&word[..pair[1] + 1 + number(&word[pair[1] + 1..])])
}

/// The last place in a line that follows `marker`.
fn place_after<'a>(line: &'a str, marker: &str) -> Option<&'a str> {
    line.rmatch_indices(marker)
        .find_map(|(i, _)| place(line[i + marker.len()..].trim_start_matches(' ')))
}

/// The text between two markers, from the last place the first one occurs.
fn between<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    let (_, rest) = text.rsplit_once(start)?;
    rest.split_once(end).map(|(inside, _)| inside)
}

/// Turn Typst's message into one finding, at the innermost place in the
/// document. For an unknown key it names the known ones and the closest.
pub fn compile_finding(messages: &str, document: &str, manifest: &Path) -> Finding {
    let message = messages
        .lines()
        .find_map(|line| line.strip_prefix("error:"));
    let mut message = message.unwrap_or("").trim_start_matches(' ').to_string();
    let calls = messages
        .lines()
        .filter_map(|line| line.split_once("while calling "));
    let at = calls
        .filter_map(|(_, rest)| place_after(rest, " at "))
        .next_back()
        .or_else(|| messages.lines().find_map(|line| place_after(line, "┌─")))
        .unwrap_or(document);

    let (mut expected, mut actual, mut near) = (String::new(), String::new(), None);
    let missing = message.split_once("label `<").map(|(_, rest)| rest);
    let missing = missing.is_some_and(|rest| rest.contains("does not exist in the document"));
    let uncited = between(
        &message,
        "citation key `",
        "` is not present in the bibliography",
    );
    let in_text: String;
    let mut at = at;
    if missing || uncited.is_some() {
        actual = uncited
            .or_else(|| between(&message, "label `<", ">`"))
            .unwrap_or_default()
            .to_string();
        let mut known = known_labels(document, manifest);
        if uncited.is_some() {
            // `<key>` in the call of #cited() looks like a label. It is also what to
            // fix, not the line of the helper that Typst names.
            known.retain(|key| *key != actual);
            let text = std::fs::read_to_string(document).unwrap_or_default();
            let mut lines = text.lines().enumerate();
            let place = [format!("<{actual}>"), format!("\"{actual}\"")];
            let place = lines.find_map(|(i, line)| {
                let byte = place.iter().find_map(|key| line.find(key))?;
                Some((i + 1, line[..byte].chars().count()))
            });
            if let Some((line, column)) = place {
                in_text = format!("{document}:{line}:{column}");
                at = &in_text;
            }
        }
        near = nearest(&actual, &known).map(String::from);
        let guess = near
            .as_ref()
            .map_or(String::new(), |n| format!("; did you mean '{n}'?"));
        let names = known.join(", ");
        message =
            format!("unknown reference or label '{actual}' (@{actual}){guess}; known: {names}");
        expected = format!("one of: {names}");
    } else if let Some((before, names)) = message.rsplit_once("; known: ") {
        if let Some((_, unknown)) = before.rsplit_once("mpdf: unknown ") {
            expected = format!("one of: {names}");
            let mut quoted = unknown.split('\'').skip(1);
            actual = quoted.next().unwrap_or_default().into();
            near = between(before, "; did you mean '", "'?").map(String::from);
        } else if before.ends_with("names no numeric metric") {
            expected = format!("one of: {names}");
        }
    }
    let hint = match (&near, actual.is_empty()) {
        _ if expected.is_empty() => String::new(),
        (_, true) => format!("name at least one of the metrics in expected in the test at {at}"),
        (Some(near), _) => format!(
            "replace '{actual}' with '{near}' (the closest known key) at {at}, or use another key from expected"
        ),
        (None, _) => {
            format!("use one of the keys in expected at {at} (no known key is close to '{actual}')")
        }
    };
    let message = if message.is_empty() {
        "see above".into()
    } else {
        message
    };
    Finding::new(
        "compile",
        at,
        format!("typst could not evaluate {document}: {message}"),
    )
    .values(&expected, &actual)
    .detail(messages.trim_end_matches('\n'))
    .hint(hint)
}

/// Reference keys, from the generated bibliography and the document's `extra`
/// file, and labels in the document.
fn known_labels(document: &str, manifest: &Path) -> Vec<String> {
    let read = |path: &str| std::fs::read_to_string(path).ok();
    let json = |text: String| serde_json::from_str::<Value>(&text).ok();
    let mut known = BTreeSet::new();
    let manifest = std::fs::read_to_string(manifest).ok().and_then(json);
    let bibliography = manifest
        .and_then(|m| Some(m["artifacts"]["references"]["path"].as_str()?.to_string()))
        .and_then(|path| read(&path))
        .and_then(json);
    if let Some(Value::Object(entries)) = bibliography {
        known.extend(entries.into_iter().map(|(key, _)| key));
    }
    let text = read(document).unwrap_or_default();
    let name = |c: char| c.is_ascii_alphanumeric() || "_:.-".contains(c);
    let extra = text.lines().find_map(|line| {
        let (_, rest) = line.rsplit_once("extra:")?;
        let path = rest
            .trim_start_matches(' ')
            .strip_prefix('"')?
            .split_once('"')?
            .0;
        Some(path.strip_prefix('/').unwrap_or(path))
    });
    for line in extra.and_then(read).unwrap_or_default().lines() {
        let word = &line[..line.find(|c| !name(c)).unwrap_or(line.len())];
        if let Some((key, _)) = word.split_once(':').filter(|(key, _)| !key.is_empty()) {
            known.insert(key.into());
        }
    }
    for (i, _) in text.match_indices('<') {
        let rest = &text[i + 1..];
        let label = &rest[..rest.find(|c| !name(c)).unwrap_or(rest.len())];
        let closed = rest[label.len()..].starts_with('>');
        if closed
            && label.starts_with(|c: char| c.is_ascii_alphabetic())
            && !label.starts_with("prov-")
        {
            known.insert(label.into());
        }
    }
    known.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places() {
        assert_eq!(place("a/b.typ:12:3 more"), Some("a/b.typ:12:3"));
        assert_eq!(place("a.typ:1:2)"), Some("a.typ:1:2"));
        assert_eq!(place("a.typ"), None);
        assert_eq!(
            place_after("while calling `f` at x at p.typ:4:5", " at "),
            Some("p.typ:4:5")
        );
    }

    #[test]
    fn warnings_with_and_without_a_place() {
        let messages = "warning: one\nwarning: two\n  ┌─ p.typ:1:2\n  │\nerror: x\n  ┌─ p.typ:3:4\nwarning: three\n";
        let evaluation = Evaluation {
            messages: messages.into(),
            ..Evaluation::default()
        };
        let pairs = [("-", "one"), ("p.typ:1:2", "two"), ("-", "three")];
        assert_eq!(
            evaluation.warnings(),
            pairs.map(|(a, b)| (a.to_string(), b.to_string()))
        );
    }
}
