//! Copies of the built project for tests to break.

#![allow(dead_code)] // each test program uses its own part

use std::path::{Path, PathBuf};
use std::process::Command;

use rusqlite::Connection;
use serde_json::Value;

pub const PROGRAM: &str = env!("CARGO_BIN_EXE_prov-pdf");
pub const PAPER: &str = "manuscript/paper.typ";
pub const MANIFEST: &str = "build/provenance.json";

pub fn project() -> PathBuf {
    let rust = Path::new(env!("CARGO_MANIFEST_DIR"));
    rust.parent().unwrap().to_path_buf()
}

/// A disposable copy of the built project.
pub struct Copy(pub PathBuf);

impl Copy {
    pub fn new(name: &str) -> Self {
        let source = project();
        let built = source.join("build/facts.json").is_file();
        assert!(built, "run `make verify` first");
        let name = name.replace([' ', '/'], "-");
        let copy = std::env::temp_dir().join(format!("prov-copy-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&copy).unwrap();
        let items = "bin manuscript build data queries plots schema kat Makefile toolchain.lock \
                     prov.toml .cas provenance.db";
        let mut command = Command::new("cp");
        command
            .arg("-a")
            .args(items.split_whitespace().map(|item| source.join(item)));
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
            "PROV_DB",
            "PROV_CAS",
            "PROV_FINDINGS",
            "PROV_HASH",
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
