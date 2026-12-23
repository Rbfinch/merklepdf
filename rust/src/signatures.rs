//! Who has signed a paper, and whether the paper is still what they signed.
//!
//! Each author signs one record (see [`crate::review`]) with an SSH key. The author
//! list is in OpenSSH's "allowed signers" format, and `ssh-keygen` checks the
//! signatures, so anyone can check them without this program.

use std::collections::BTreeSet;
use std::io::{ErrorKind, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::Paper;
use crate::review::{Record, record_file};

/// What the signatures are for, so that one made for something else does not count.
pub const NAMESPACE: &str = "mpdf";
pub const VERSION: &str = "mpdf-signature-v1";
const BEGIN: &str = "-----BEGIN SSH SIGNATURE-----";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Author {
    /// A word that names the author in the list and in the signature's file name.
    pub id: String,
    /// Type and content of the public key.
    pub key: (String, String),
    /// The name to print.
    pub name: String,
}

impl Author {
    /// The key's fingerprint, as `ssh-keygen -l` prints it.
    pub fn fingerprint(&self) -> String {
        let hash = Sha256::digest(decode(&self.key.1).unwrap_or_default());
        format!("SHA256:{}", encode(&hash))
    }
}

/// Read the author list.
pub fn authors(text: &str) -> Result<Vec<Author>, String> {
    let mut all: Vec<Author> = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let wrong = |what: &str| Err(format!("line {}: {what}", i + 1));
        let mut words = line.split_whitespace();
        let (id, kind, key) = (words.next(), words.next(), words.next());
        let (id, kind, key) = match (id, kind, key) {
            (Some(id), Some(kind), Some(key)) => (id, kind, key),
            _ => return wrong("an author needs an ID, the key's type and the key, then the name"),
        };
        // OpenSSH gives a meaning to *, ?, ! and commas, and the ID is a file name.
        let plain = |c: char| c.is_ascii_alphanumeric() || "._@+-".contains(c);
        if !id.chars().all(plain) || id.starts_with(['.', '-']) {
            return wrong(&format!(
                "the ID {id} may hold only letters, digits and . _ @ + -"
            ));
        }
        let known = ["ssh-", "ecdsa-", "sk-"]
            .iter()
            .any(|start| kind.starts_with(start));
        if !known || decode(key).is_none_or(|key| key.is_empty()) {
            return wrong(
                "after the ID comes the public key: its type, then its content, as in a .pub file",
            );
        }
        let name = words.collect::<Vec<_>>().join(" ");
        let author = Author {
            id: id.into(),
            key: (kind.into(), key.into()),
            name: if name.is_empty() { id.into() } else { name },
        };
        if all
            .iter()
            .any(|a| a.id.eq_ignore_ascii_case(id) || a.key == author.key)
        {
            return wrong("this ID or key is in the list twice");
        }
        all.push(author);
    }
    Ok(all)
}

/// How far a paper is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Draft,
    /// Some of its authors have signed it as it is.
    Partly,
    /// It is not what was signed.
    Changed,
    Signed,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Partly => "partly",
            Self::Changed => "changed",
            Self::Signed => "signed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Signature {
    pub author: Author,
    pub date: String,
}

/// A signature, author list or record that is wrong.
#[derive(Debug, Clone)]
pub struct Wrong {
    pub file: String,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct Signatures {
    pub state: State,
    pub authors: Vec<Author>,
    /// The good ones, of the present record.
    pub good: Vec<Signature>,
    /// Files of signatures for an earlier record.
    pub old: Vec<String>,
    pub wrong: Vec<Wrong>,
    /// What differs from the record.
    pub changed: Vec<String>,
}

impl Signatures {
    /// Look at a paper's signatures. `None` if it has no author list. An error means
    /// that they cannot be checked.
    pub fn look(paper: &Paper, lock: &Path, dag_root: &str) -> Result<Option<Self>, String> {
        let Some(list) = &paper.authors else {
            return Ok(None);
        };
        let mut found = Self {
            state: State::Draft,
            authors: Vec::new(),
            good: Vec::new(),
            old: Vec::new(),
            wrong: Vec::new(),
            changed: Vec::new(),
        };
        let mut wrong = |file: &str, message: String| {
            let file = file.into();
            found.wrong.push(Wrong { file, message });
        };
        let text = std::fs::read_to_string(list);
        match text
            .map_err(|e| format!("could not read it: {e}"))
            .and_then(|t| authors(&t))
        {
            Ok(authors) => found.authors = authors,
            Err(message) => wrong(list, format!("the author list {list}: {message}")),
        }
        let record_file = record_file(&paper.source);
        let record = std::fs::read(&record_file).unwrap_or_default();
        let digest = hex(&Sha256::digest(&record));
        for file in files(&folder(&paper.source)) {
            let text = std::fs::read_to_string(&file).unwrap_or_default();
            let Some((statement, id, date, of)) = parts(&text) else {
                wrong(
                    &file,
                    format!("{file} is not a signature made by mpdf sign"),
                );
                continue;
            };
            let stem = Path::new(&file).file_stem().unwrap_or_default();
            let author = found.authors.iter().find(|a| a.id == id && stem == id);
            let Some(author) = author else {
                wrong(
                    &file,
                    format!("{file} is by {id}, who is not in {list} under this name"),
                );
                continue;
            };
            if of != digest {
                found.old.push(file);
                continue;
            }
            match verify(list, id, statement, &text[statement.len()..])? {
                Ok(()) => found.good.push(Signature {
                    author: author.clone(),
                    date: date.into(),
                }),
                Err(said) => wrong(
                    &file,
                    format!(
                        "{file} was not made by the key of {id} in {list}, or was changed: {said}"
                    ),
                ),
            }
        }
        if !found.good.is_empty() || !found.old.is_empty() {
            match Record::parse(&String::from_utf8_lossy(&record)) {
                Some(record) => {
                    let now = Record::files(paper, lock, dag_root)?;
                    let changed = now.changed_files(&record);
                    found.changed = changed.into_iter().map(String::from).collect();
                }
                None => found.changed = vec![record_file],
            }
        }
        let current = found.changed.is_empty();
        found.state = match found.good.len() {
            0 if found.old.is_empty() => State::Draft,
            0 => State::Changed,
            _ if !current => State::Changed,
            n if n == found.authors.len() => State::Signed,
            _ => State::Partly,
        };
        Ok(Some(found))
    }

    /// The authors whose signature is missing.
    pub fn missing(&self) -> Vec<&str> {
        let signed: BTreeSet<&str> = self.good.iter().map(|s| s.author.id.as_str()).collect();
        let missing = self
            .authors
            .iter()
            .filter(|a| !signed.contains(a.id.as_str()));
        missing.map(|a| a.name.as_str()).collect()
    }

    pub fn json(&self) -> Value {
        let by = self
            .good
            .iter()
            .map(|s| json!({"name": s.author.name, "date": s.date, "key": s.author.fingerprint()}));
        json!({
            "state": self.state.name(), "authors": self.authors.len(),
            "by": by.collect::<Vec<_>>(),
        })
    }

    /// What the paper is told, in one line.
    pub fn input(&self) -> String {
        self.json().to_string()
    }
}

/// The folder with a paper's signatures.
pub fn folder(source: &str) -> PathBuf {
    let stem = source.strip_suffix(".typ").unwrap_or(source);
    format!("{stem}.signatures").into()
}

/// Every file that decides whether the paper is signed, also those not there yet.
pub fn files_of(paper: &Paper) -> BTreeSet<String> {
    let Some(list) = &paper.authors else {
        return BTreeSet::new();
    };
    let folder = folder(&paper.source);
    let mut all: BTreeSet<String> = files(&folder).into_iter().collect();
    let text = std::fs::read_to_string(list).unwrap_or_default();
    let ids = authors(&text).unwrap_or_default().into_iter().map(|a| a.id);
    all.extend(ids.map(|id| {
        folder
            .join(format!("{id}.sig"))
            .to_string_lossy()
            .into_owned()
    }));
    all.extend([list.clone(), record_file(&paper.source)]);
    all
}

fn files(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let names = entries.map(|entry| entry.path());
    let names = names.filter(|path| path.extension().is_some_and(|e| e == "sig"));
    let mut names: Vec<String> = names.map(|p| p.to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// What an author signs.
pub fn statement(id: &str, date: &str, record: &[u8]) -> String {
    let digest = hex(&Sha256::digest(record));
    format!("{VERSION}\nauthor {id}\ndate {date}\nrecord sha256:{digest}\n")
}

/// The statement in a signature's file, with its author, date and record.
fn parts(text: &str) -> Option<(&str, &str, &str, &str)> {
    let statement = &text[..text.find(BEGIN)?];
    let mut lines = statement.lines();
    if lines.next()? != VERSION {
        return None;
    }
    let id = lines.next()?.strip_prefix("author ")?;
    let date = lines.next()?.strip_prefix("date ")?;
    let record = lines.next()?.strip_prefix("record sha256:")?;
    let digits = |part: &str, n: usize| part.len() == n && part.bytes().all(|b| b.is_ascii_digit());
    let mut parts = date.split('-');
    let dated = [4, 2, 2]
        .iter()
        .all(|n| parts.next().is_some_and(|part| digits(part, *n)));
    (lines.next().is_none() && dated && parts.next().is_none())
        .then_some((statement, id, date, record))
}

/// `ssh-keygen` with these arguments. It never asks a running agent, which could
/// sign without the author knowing.
pub fn ssh_keygen(args: &[&str]) -> Command {
    let mut command = Command::new("ssh-keygen");
    command.args(args).env_remove("SSH_AUTH_SOCK");
    command
}

pub fn not_run(e: &std::io::Error) -> String {
    match e.kind() {
        ErrorKind::NotFound => {
            "signatures need the program ssh-keygen: install OpenSSH 8.2 or newer \
             (the package openssh-client on Debian and Ubuntu, openssh-keygen on Alpine)"
                .into()
        }
        _ => format!("could not run ssh-keygen: {e}"),
    }
}

/// Whether the signature is right. The inner error is what `ssh-keygen` said.
fn verify(
    list: &str,
    id: &str,
    statement: &str,
    signature: &str,
) -> Result<Result<(), String>, String> {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let file = format!("build/.signature-{}-{count}", std::process::id());
    let written = std::fs::create_dir_all("build").and_then(|()| std::fs::write(&file, signature));
    written.map_err(|e| format!("could not write {file}: {e}"))?;
    let args = [
        "-Y", "verify", "-f", list, "-I", id, "-n", NAMESPACE, "-s", &file,
    ];
    let run = || -> std::io::Result<std::process::Output> {
        let mut child = ssh_keygen(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            // It may stop before it has read everything; its exit code says so.
            let _ = stdin.write_all(statement.as_bytes());
        }
        child.wait_with_output()
    };
    let done = run();
    let _ = std::fs::remove_file(&file);
    let done = done.map_err(|e| not_run(&e))?;
    if done.status.success() {
        return Ok(Ok(()));
    }
    let said = [done.stderr, done.stdout].concat();
    let said = String::from_utf8_lossy(&said).trim().replace('\n', "; ");
    Ok(Err(said))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn decode(text: &str) -> Option<Vec<u8>> {
    let (mut bits, mut count, mut bytes) = (0u32, 0, Vec::new());
    for c in text.trim_end_matches('=').bytes() {
        let digit = DIGITS.iter().position(|d| *d == c)?;
        bits = (bits << 6 | digit as u32) & 0xffff;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
        }
    }
    Some(bytes)
}

/// Base64 without padding.
fn encode(bytes: &[u8]) -> String {
    let mut text = String::new();
    for part in bytes.chunks(3) {
        let part = [
            part[0],
            *part.get(1).unwrap_or(&0),
            *part.get(2).unwrap_or(&0),
        ];
        let bits = u32::from_be_bytes([0, part[0], part[1], part[2]]);
        text.extend((0..4).map(|i| DIGITS[(bits >> (18 - 6 * i)) as usize & 63] as char));
    }
    text.truncate((bytes.len() * 4).div_ceil(3));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIEa1";

    #[test]
    fn the_author_list() {
        let list = authors(&format!("# me\n\nann@x.org {KEY} Ann B. Lee\n b {KEY}2\n")).unwrap();
        assert_eq!(
            (list[0].name.as_str(), list[1].name.as_str()),
            ("Ann B. Lee", "b")
        );
        assert_eq!(authors("# nobody yet\n"), Ok(Vec::new()));
        for (line, wanted) in [
            ("ann", "needs an ID"),
            (&format!("* {KEY}"), "may hold only"),
            (&format!("a,b {KEY}"), "may hold only"),
            (&format!("../a {KEY}"), "may hold only"),
            (&format!("ann cert-authority {KEY}"), "comes the public key"),
            ("ann ssh-ed25519 !!", "comes the public key"),
            (&format!("a {KEY}\nA {KEY}2"), "line 2: this ID or key"),
            (&format!("a {KEY}\nb {KEY}"), "line 2: this ID or key"),
        ] {
            let said = authors(line).unwrap_err();
            assert!(said.contains(wanted), "{line}: {said}");
        }
    }

    #[test]
    fn base64() {
        for text in ["", "a", "ab", "abc", "abcd", "\u{ff}\u{0}x"] {
            assert_eq!(decode(&encode(text.as_bytes())).unwrap(), text.as_bytes());
        }
        assert_eq!(encode(b"Man is"), "TWFuIGlz");
        assert_eq!(decode("TWE="), Some(b"Ma".to_vec()));
    }

    #[test]
    fn what_is_signed() {
        let text = statement("ann", "2027-01-02", b"abc");
        let file = format!("{text}{BEGIN}\nx\n");
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(
            parts(&file),
            Some((text.as_str(), "ann", "2027-01-02", digest))
        );
        for (from, to) in [
            ("v1", "v2"),
            ("2027-01-02", "today"),
            ("author ", ""),
            ("\nrecord", "\nx\nrecord"),
        ] {
            assert_eq!(parts(&file.replacen(from, to, 1)), None, "{to}");
        }
    }
}
