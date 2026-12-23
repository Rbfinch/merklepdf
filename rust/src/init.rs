//! Starts a new paper: writes a small project that works as it is.
//!
//! Its own files are in `rust/template/`. The helpers for the paper and the two
//! scripts are links to the ones of this repository, so there is one original of
//! each, and the package for crates.io still contains them.
//! Nothing is ever overwritten.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

const USAGE: &str = "\
usage: mpdf init FOLDER

Start a new paper in FOLDER: a small example that builds and passes every check,
to be replaced by your own. A file that is already there is never overwritten.
";

/// Path, content, and whether it is a program.
const FILES: [(&str, &str, bool); 17] = [
    ("mpdf.toml", include_str!("../template/mpdf.toml"), false),
    ("README.md", include_str!("../template/README.md"), false),
    ("AGENTS.md", include_str!("../template/AGENTS.md"), false),
    (".gitignore", include_str!("../template/gitignore"), false),
    (
        "data/doses.csv",
        include_str!("../template/data/doses.csv"),
        false,
    ),
    (
        "data/doses.schema",
        include_str!("../template/data/doses.schema"),
        false,
    ),
    (
        "analysis/summary.awk",
        include_str!("../template/analysis/summary.awk"),
        false,
    ),
    (
        "analysis/response.gp",
        include_str!("../template/analysis/response.gp"),
        false,
    ),
    (
        "manuscript/paper.typ",
        include_str!("../template/manuscript/paper.typ"),
        false,
    ),
    (
        "manuscript/paper.authors",
        include_str!("../template/manuscript/paper.authors"),
        false,
    ),
    (
        "manuscript/mpdf.typ",
        include_str!("../template/manuscript/mpdf.typ"),
        false,
    ),
    (
        "manuscript/style.css",
        include_str!("../template/manuscript/style.css"),
        false,
    ),
    (
        "kat/small/data.csv",
        include_str!("../template/kat/small/data.csv"),
        false,
    ),
    (
        "kat/small/metrics.tsv",
        include_str!("../template/kat/small/metrics.tsv"),
        false,
    ),
    ("bin/audit", include_str!("../template/bin/audit"), true),
    (
        "bin/toolchain",
        include_str!("../template/bin/toolchain"),
        true,
    ),
    (
        "toolchain.lock",
        include_str!("../template/toolchain.lock"),
        false,
    ),
];

/// Run `init`. Returns the exit code.
pub fn main(args: &[String]) -> u8 {
    let folder = match args {
        [arg] if arg == "-h" || arg == "--help" => {
            print!("{USAGE}");
            return 0;
        }
        [folder] if !folder.is_empty() && !folder.starts_with('-') => Path::new(folder),
        _ => {
            eprint!("{USAGE}");
            return 2;
        }
    };
    match write(folder) {
        Ok(()) => {
            let shown = folder.display();
            println!(
                "A new paper is in {shown}. Next:

  cd {}
  mpdf accept    # build it, check it, and record its results as accepted
  mpdf watch     # write: a draft at http://127.0.0.1:3000, checked after every save
  mpdf verify    # build the paper and check it

It needs typst, gnuplot and the DejaVu fonts. bin/toolchain install-commands shows
how to install the versions that make the same bytes on every computer.",
                quoted(&shown.to_string())
            );
            0
        }
        Err(message) => {
            eprintln!("mpdf: error: {message}");
            1
        }
    }
}

/// Write every file, or none.
fn write(folder: &Path) -> Result<(), String> {
    let there: Vec<&str> = FILES
        .iter()
        .map(|(path, ..)| *path)
        .filter(|path| folder.join(path).symlink_metadata().is_ok())
        .collect();
    if !there.is_empty() {
        return Err(format!(
            "{} already has {}; nothing was written",
            folder.display(),
            there.join(", ")
        ));
    }
    let mut made = Made::default();
    for (path, text, program) in FILES {
        let path = folder.join(path);
        let failed = |e| format!("could not write {}: {e}; nothing was kept", path.display());
        made.folders(path.parent().unwrap_or(folder))
            .map_err(failed)?;
        let mode = if program { 0o777 } else { 0o666 };
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&path)
            .map_err(failed)?;
        made.0.push(path.clone());
        file.write_all(text.as_bytes()).map_err(failed)?;
    }
    made.0.clear();
    Ok(())
}

/// What was made so far. It is removed again unless all of it was.
#[derive(Default)]
struct Made(Vec<PathBuf>);

impl Made {
    fn folders(&mut self, folder: &Path) -> std::io::Result<()> {
        if folder.as_os_str().is_empty() || folder.is_dir() {
            return Ok(());
        }
        if let Some(parent) = folder.parent() {
            self.folders(parent)?;
        }
        fs::create_dir(folder)?;
        self.0.push(folder.into());
        Ok(())
    }
}

impl Drop for Made {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            // A folder goes only when it is empty.
            let _ = fs::remove_file(path).or_else(|_| fs::remove_dir(path));
        }
    }
}

/// The path as a shell reads it back.
fn quoted(path: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "/._-+".contains(c);
    if path.chars().all(plain) {
        path.into()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}
