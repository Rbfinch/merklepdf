//! A new paper from `mpdf init`, in a folder of its own.

use std::path::PathBuf;
use std::process::Command;

use serde_json::Value;

use super::{PROGRAM, project};

pub struct Paper(pub PathBuf);

pub struct Done {
    pub ok: bool,
    pub said: String,
}

impl Paper {
    pub fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("mpdf-paper-{}-{name}", std::process::id()));
        std::fs::create_dir(&folder).unwrap();
        let paper = Self(folder);
        assert!(paper.run(&["init", "."]).ok);
        let tools = project().join(".toolchain");
        if tools.is_dir() {
            let tools = tools.canonicalize().unwrap();
            std::os::unix::fs::symlink(tools, paper.0.join(".toolchain")).unwrap();
        }
        paper
    }

    pub fn run_with(&self, args: &[&str], settings: &[(&str, &str)]) -> Done {
        let mut command = Command::new(PROGRAM);
        command.args(args).current_dir(&self.0);
        let done = command.envs(settings.iter().copied()).output().unwrap();
        let said = [done.stdout, done.stderr].concat();
        Done {
            ok: done.status.success(),
            said: String::from_utf8_lossy(&said).into_owned(),
        }
    }

    pub fn run(&self, args: &[&str]) -> Done {
        self.run_with(args, &[])
    }

    pub fn good(&self, args: &[&str]) -> String {
        let done = self.run(args);
        assert!(done.ok, "{args:?}: {}", done.said);
        done.said
    }

    pub fn read(&self, file: &str) -> String {
        let text = std::fs::read(self.0.join(file)).unwrap();
        String::from_utf8_lossy(&text).into_owned()
    }

    pub fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap();
    }

    pub fn change(&self, file: &str, from: &str, to: &str) {
        let text = self.read(file);
        assert_eq!(text.matches(from).count(), 1, "{file}: {from}");
        self.write(file, &text.replace(from, to));
    }

    pub fn json(&self, file: &str) -> Value {
        serde_json::from_str(&self.read(file)).unwrap()
    }

    /// The findings that are errors, as `check key`.
    pub fn errors(&self) -> Vec<String> {
        let report = self.json("build/verify.json");
        let findings = report["findings"].as_array().unwrap().iter();
        findings
            .filter(|f| f["severity"] == "error")
            .map(|f| format!("{} {}", f["check"], f["key"]).replace('"', ""))
            .collect()
    }

    pub fn hint(&self, file: &str, check: &str) -> String {
        let report = self.json(file);
        let findings = report["findings"].as_array().unwrap();
        let finding = findings.iter().find(|f| f["check"] == check);
        let finding = finding.unwrap_or_else(|| panic!("no {check}: {findings:?}"));
        finding["hint"].as_str().unwrap().into()
    }
}

impl Drop for Paper {
    fn drop(&mut self) {
        // The path is always one this test created, under the temp directory.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
