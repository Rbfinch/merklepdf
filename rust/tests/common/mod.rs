//! Copies of the built project for tests to break.

#![allow(dead_code)] // each test program uses its own part

pub mod starter;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use rusqlite::Connection;
use serde_json::Value;

pub const PROGRAM: &str = env!("CARGO_BIN_EXE_mpdf");
pub const PAPER: &str = "manuscript/paper.typ";
pub const MANIFEST: &str = "build/provenance.json";

pub fn project() -> PathBuf {
    let rust = Path::new(env!("CARGO_MANIFEST_DIR"));
    rust.parent().unwrap().to_path_buf()
}

/// Saved answers, in `tests/expected/NAME.json`. The shell scripts that this
/// program replaced gave them, so they are not this program's own opinion.
///
/// RECORD=1 writes the file again. Do that only after an intended change, and
/// read the difference before keeping it.
pub struct Answers {
    file: PathBuf,
    saved: BTreeMap<String, Value>,
    seen: Mutex<BTreeMap<String, Value>>,
}

impl Answers {
    pub fn open(name: &str) -> Self {
        let file = project().join(format!("rust/tests/expected/{name}.json"));
        let saved = std::fs::read(&file).ok();
        let saved = saved.and_then(|text| serde_json::from_slice(&text).ok());
        Self {
            file,
            saved: saved.unwrap_or_default(),
            seen: Mutex::default(),
        }
    }

    pub fn recording() -> bool {
        std::env::var_os("RECORD").is_some()
    }

    /// A saved answer, for a test that starts from it.
    pub fn saved(&self, name: &str) -> &Value {
        let saved = self.saved.get(name).expect("a saved answer");
        let mut seen = self.seen.lock().unwrap();
        seen.insert(name.into(), saved.clone());
        saved
    }

    /// The answer of this name is `got`.
    #[track_caller]
    pub fn same(&self, name: &str, got: Value) {
        if !Self::recording() {
            let saved = self.saved.get(name).unwrap_or(&Value::Null);
            if let Some(difference) = difference(&got, saved, "") {
                panic!("{name}: not the saved answer: {difference}");
            }
        }
        let twice = self.seen.lock().unwrap().insert(name.into(), got);
        assert!(twice.is_none(), "two answers are called {name}");
    }

    /// Like `same`, for a test that numbers its answers.
    #[track_caller]
    pub fn next(&self, got: Value) {
        let n = self.seen.lock().unwrap().len();
        self.same(&format!("{n:03}"), got);
    }
}

/// Where two values first differ.
fn difference(got: &Value, saved: &Value, place: &str) -> Option<String> {
    match (got, saved) {
        (Value::Object(a), Value::Object(b))
            if a.len() == b.len() && a.keys().all(|key| b.contains_key(key)) =>
        {
            a.iter()
                .find_map(|(key, a)| difference(a, &b[key], &format!("{place}/{key}")))
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => (a.iter().zip(b).enumerate())
            .find_map(|(i, (a, b))| difference(a, b, &format!("{place}/{i}"))),
        (Value::String(a), Value::String(b)) if a != b && a.contains('\n') => {
            let lines = a.lines().zip(b.lines()).find(|(a, b)| a != b);
            Some(format!(
                "at {place}/, first (got, saved): {lines:#?}\ngot:\n{a}\nsaved:\n{b}"
            ))
        }
        (Value::Object(a), Value::Object(b)) => {
            let more: Vec<_> = a.keys().filter(|key| !b.contains_key(*key)).collect();
            let less: Vec<_> = b.keys().filter(|key| !a.contains_key(*key)).collect();
            Some(format!("at {place}/, more: {more:?}, less: {less:?}"))
        }
        (Value::Array(a), Value::Array(b)) if a.len() > 4 => {
            let more: Vec<_> = a.iter().filter(|item| !b.contains(item)).collect();
            let less: Vec<_> = b.iter().filter(|item| !a.contains(item)).collect();
            Some(format!("at {place}/, more: {more:#?}, less: {less:#?}"))
        }
        _ => (got != saved).then(|| format!("at {place}/\n  got: {got}\nsaved: {saved}")),
    }
}

impl Drop for Answers {
    fn drop(&mut self) {
        // Not after a failure, nor when only some of the cases ran.
        if std::thread::panicking() || std::env::var_os("GATE_CASE").is_some() {
            return;
        }
        let seen = self.seen.get_mut().unwrap();
        if Self::recording() {
            std::fs::create_dir_all(self.file.parent().unwrap()).unwrap();
            let seen = std::mem::take(seen).into_iter().collect();
            let text = merklepdf::json::pretty(&Value::Object(seen));
            std::fs::write(&self.file, text).unwrap();
        } else {
            let unused: Vec<_> = self
                .saved
                .keys()
                .filter(|k| !seen.contains_key(*k))
                .collect();
            assert!(
                unused.is_empty(),
                "saved answers that no test gave: {unused:?}"
            );
        }
    }
}

/// The file or folder itself, where the project has a link. A copy of the link
/// would let a test change the project.
pub fn real(path: &Path) -> PathBuf {
    let real = path.canonicalize();
    real.unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A disposable copy of the built project.
pub struct Copy(pub PathBuf);

impl Copy {
    pub fn new(name: &str) -> Self {
        let source = project();
        let built = source.join("build/facts.json").is_file();
        assert!(built, "run `mpdf verify` first");
        let name = name.replace([' ', '/'], "-");
        let copy = std::env::temp_dir().join(format!("mpdf-copy-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&copy).unwrap();
        let items = "bin manuscript build data queries plots analysis kat Makefile toolchain.lock \
                     mpdf.toml .cas provenance.db";
        let mut command = Command::new("cp");
        command.arg("-a").args(
            items
                .split_whitespace()
                .map(|item| real(&source.join(item))),
        );
        assert!(
            command.arg(&copy).status().unwrap().success(),
            "could not copy the project"
        );
        let toolchain = source.join(".toolchain");
        if toolchain.exists() {
            std::os::unix::fs::symlink(toolchain, copy.join(".toolchain")).unwrap();
        }
        Self(copy)
    }

    pub fn path(&self, file: &str) -> PathBuf {
        self.0.join(file)
    }

    pub fn read(&self, file: &str) -> String {
        std::fs::read_to_string(self.path(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
    }

    pub fn write(&self, file: &str, text: &str) {
        let path = self.path(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub fn remove(&self, file: &str) {
        std::fs::remove_file(self.path(file)).unwrap();
    }

    pub fn edit(&self, file: &str, from: &str, to: &str) {
        let text = self.read(file);
        assert!(text.contains(from), "{file} does not contain {from}");
        self.write(file, &text.replacen(from, to, 1));
    }

    pub fn json(&self, file: &str) -> Value {
        serde_json::from_str(&self.read(file)).unwrap()
    }

    /// Change a JSON file.
    pub fn change(&self, file: &str, change: impl FnOnce(&mut Value)) {
        let mut value = self.json(file);
        change(&mut value);
        self.write(file, &value.to_string());
    }

    pub fn sql(&self, sql: &str) {
        let db = Connection::open(self.path("provenance.db")).unwrap();
        assert!(db.execute(sql, []).unwrap() > 0, "no rows changed: {sql}");
    }

    pub fn sql_text(&self, query: &str) -> String {
        let db = Connection::open(self.path("provenance.db")).unwrap();
        db.query_row(query, [], |r| r.get(0)).unwrap()
    }

    /// Text with a name in place of each hash that depends on the versions of
    /// the tools, or on the paper, and of this folder.
    pub fn masked(&self) -> impl Fn(&str) -> String + use<> {
        let names = || -> rusqlite::Result<Vec<(String, String)>> {
            let db = Connection::open(self.path("provenance.db"))?;
            let mut query = db.prepare(
                "SELECT lower(hex(hash)), name FROM refs WHERE action_hash IS NOT NULL
                 UNION ALL SELECT lower(hex(r.action_hash)), 'action of ' || name FROM refs r
                 WHERE action_hash IS NOT NULL
                 UNION ALL SELECT DISTINCT lower(hex(src)), label FROM edges
                 WHERE kind = 'in' AND label = 'build/provenance.json'",
            )?;
            query
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
        };
        // Some tests have no store, or one that is broken.
        let mut names = names().unwrap_or_default();
        if let Ok(text) = std::fs::read_to_string(self.path(MANIFEST))
            && let Ok(manifest) = serde_json::from_str::<Value>(&text)
        {
            for (field, name) in [("dag_root", "root"), ("lineage_root", "lineage")] {
                if let Some(root) = manifest[field].as_str() {
                    names.push((root.into(), name.into()));
                }
            }
        }
        let folder = self.0.display().to_string();
        move |text| {
            let mut text = text.replace(&folder, "FOLDER");
            for (hash, name) in &names {
                text = text.replace(hash, &format!("<{name}>"));
                text = text.replace(&hash.to_uppercase(), &format!("<{name}>"));
                // Messages, and the marks on a page, show the start of one.
                text = text.replace(&hash[..12], &format!("<{name}>"));
            }
            text
        }
    }

    /// The stored object behind a published key.
    pub fn object(&self, key: &str) -> String {
        let path = self.json(MANIFEST)["artifacts"][key]["cas_path"].clone();
        path.as_str().unwrap().to_string()
    }

    /// Run a program in the copy, as the Makefile would.
    pub fn command(&self, program: &str) -> Command {
        let path = std::env::var("PATH").unwrap();
        let mut command = Command::new(program);
        command
            .current_dir(&self.0)
            .envs([("LC_ALL", "C"), ("TZ", "UTC")])
            .env(
                "PATH",
                format!("{}:{path}", self.path(".toolchain/bin").display()),
            );
        for name in [
            "MPDF_DB",
            "MPDF_CAS",
            "MPDF_FINDINGS",
            "MPDF_HASH",
            "MANIFEST",
        ] {
            command.env_remove(name);
        }
        command
    }

    #[track_caller]
    pub fn run(&self, program: &str, args: &[&str]) {
        let output = self.command(program).args(args).output().unwrap();
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{program} {args:?}: {text}");
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        // The path is always one this test created, under the temp directory.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
