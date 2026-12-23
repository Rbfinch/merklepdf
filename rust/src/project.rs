//! What a build takes from its surroundings: tools, their versions, fonts and
//! environment variables. The rules are those of the Makefile, so that both
//! arrive at the same action hashes.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::config::{FILE, Problem, Tool};

pub const DB: &str = "provenance.db";
pub const CAS: &str = ".cas";
pub const FINDINGS: &str = "build/findings";

/// The folder with the figures' font: the pinned toolchain's, else the system's.
/// `root` may be empty for the current directory.
pub fn font_dir(root: &Path) -> Option<PathBuf> {
    font_dir_in(&root.join(".toolchain"))
}

/// The folder of the pinned tools, whether it is there or not.
fn toolchain() -> PathBuf {
    let set = std::env::var_os("TOOLCHAIN").filter(|value| !value.is_empty());
    set.unwrap_or(".toolchain".into()).into()
}

/// `PATH` with the pinned tools first. `None` when there are none.
pub fn pinned_path() -> Option<PathBuf> {
    let bin = std::path::absolute(toolchain().join("bin")).ok()?;
    if !bin.is_dir() {
        return None;
    }
    let mut path = OsString::from(bin);
    path.push(":");
    path.push(std::env::var_os("PATH").unwrap_or_default());
    Some(path.into())
}

/// The fonts for the project in the current directory.
pub fn fonts() -> Option<PathBuf> {
    match std::env::var_os("FONT_DIR").filter(|value| !value.is_empty()) {
        Some(dir) => Some(PathBuf::from(dir)),
        None => font_dir_in(&toolchain()),
    }
}

/// What Typst's program is told besides the root, so that the paper and what
/// the checks read come from the same layout. These words are part of the
/// paper's action hash.
///
/// `relaxed` says which checks are relaxed, and is empty when none is. `signed` is
/// the state of the paper's signatures, and is empty when it has no author list.
pub fn typst_options(
    font_dir: Option<&Path>,
    claim_marks: bool,
    relaxed: &str,
    signed: &str,
) -> Vec<String> {
    let mut options = vec!["--ignore-system-fonts".to_string()];
    if let Some(dir) = font_dir {
        options.extend(["--font-path".into(), dir.to_string_lossy().into_owned()]);
    }
    let marks = if claim_marks { "on" } else { "off" };
    options.extend(["--creation-timestamp", "0", "--input"].map(String::from));
    options.push(format!("claim-marks={marks}"));
    if !relaxed.is_empty() {
        options.extend(["--input".into(), format!("relaxed={relaxed}")]);
    }
    if !signed.is_empty() {
        options.extend(["--input".into(), format!("signed={signed}")]);
    }
    options
}

fn font_dir_in(toolchain: &Path) -> Option<PathBuf> {
    let mut pinned: Vec<PathBuf> = std::fs::read_dir(toolchain.join("fonts"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            let name = path.file_name().unwrap_or_default();
            name.to_string_lossy().starts_with("dejavu")
        })
        .collect();
    pinned.sort();
    let system = [
        "/usr/share/fonts/truetype/dejavu",
        "/usr/share/fonts/dejavu",
        "/usr/share/fonts/TTF",
        "/usr/share/fonts/truetype",
        "/usr/local/share/fonts",
        "/opt/homebrew/share/fonts",
        "/Library/Fonts",
    ];
    pinned
        .into_iter()
        .chain(system.into_iter().map(PathBuf::from))
        .find(|dir| dir.join("DejaVuSans.ttf").is_file())
}

/// Tools and variables for the steps of the project in the current directory.
pub struct Surroundings {
    /// Variables for every command, besides those of this process.
    pub environment: Vec<(&'static str, PathBuf)>,
    pub font_dir: Option<PathBuf>,
    /// `typst=VERSION` and `fonts=CHECKSUM`, recorded with the paper.
    pub paper: Vec<String>,
    /// NAME=VERSION for each tool, in the order given.
    pub tools: Vec<String>,
}

impl Surroundings {
    /// Ask each tool for its version. The tools that cannot answer are problems.
    pub fn look(tools: &[Tool]) -> Result<Self, Vec<Problem>> {
        let mut environment: Vec<(&str, PathBuf)> = vec![
            ("LC_ALL", "C".into()),
            ("TZ", "UTC".into()),
            ("SOURCE_DATE_EPOCH", "0".into()),
            ("MPDF_DB", DB.into()),
            ("MPDF_CAS", CAS.into()),
            ("MPDF_FINDINGS", FINDINGS.into()),
        ];
        environment.extend(pinned_path().map(|path| ("PATH", path)));
        let font_dir = fonts();

        let ask = |command: &[String], stdin: Stdio| -> Option<String> {
            let mut program = Command::new(&command[0]);
            program
                .args(&command[1..])
                .envs(environment.iter().map(|(k, v)| (k, v)));
            let output = program.stdin(stdin).stderr(Stdio::null()).output().ok()?;
            let text = String::from_utf8(output.stdout).ok()?;
            // As $(shell ...) does.
            let text = text.trim_end_matches('\n').replace('\n', " ");
            (!text.is_empty()).then_some(text)
        };
        let words = |all: &[&str]| all.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let (paper, tools) = std::thread::scope(|scope| {
            let answers: Vec<_> = tools
                .iter()
                .map(|tool| scope.spawn(|| ask(&tool.version, Stdio::null())))
                .collect();
            let typst = scope.spawn(|| ask(&words(&["typst", "--version"]), Stdio::null()));
            let font = font_dir.as_ref().and_then(|dir| {
                let file = std::fs::File::open(dir.join("DejaVuSans.ttf")).ok()?;
                ask(&words(&["cksum"]), file.into())
            });

            let mut problems = Vec::new();
            let mut versions = Vec::new();
            for (tool, answer) in tools.iter().zip(answers) {
                let answer = answer.join().unwrap_or_default();
                let answer = answer.and_then(|text| match tool.word {
                    Some(n) => text.split_whitespace().nth(n - 1).map(String::from),
                    None => Some(text),
                });
                match answer {
                    Some(version) => versions.push(format!("{}={version}", tool.name)),
                    None => problems.push(Problem {
                        line: tool.line,
                        message: format!(
                            "tool \"{}\": '{}' did not print a version; is it installed?",
                            tool.name,
                            tool.version.join(" ")
                        ),
                        ..Problem::default()
                    }),
                }
            }
            if !problems.is_empty() {
                return Err(problems);
            }
            let typst = typst.join().unwrap_or_default().unwrap_or_default();
            let paper = vec![
                format!("typst={typst}"),
                format!("fonts={}", font.unwrap_or("none".into())),
            ];
            Ok((paper, versions))
        })?;
        Ok(Self {
            environment,
            font_dir,
            paper,
            tools,
        })
    }
}

/// Show problems with the description, and leave them as findings.
pub fn report(problems: &[Problem]) -> String {
    let mut text = String::new();
    for problem in problems {
        let key = format!("{FILE}:{}", problem.line);
        text += &format!("{key}: {}\n", problem.message);
        let finding = crate::findings::Finding {
            check: "config",
            key: &key,
            message: &format!("{FILE}: {}", problem.message),
            expected: &problem.expected,
            actual: &problem.actual,
            detail: "",
            hint: "fix the line of mpdf.toml named in key",
        };
        crate::findings::report(Some(Path::new(FINDINGS)), "config", &finding);
    }
    text
}
