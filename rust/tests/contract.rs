//! Compares `prov-pdf check-data` with `bin/check-data`: the messages, the
//! findings and the exit code. Needs the shell version's tools:
//!
//!     cargo test --release --test contract -- --include-ignored

mod common;

use std::path::PathBuf;
use std::process::Command;

use common::{Answers, PROGRAM, project};
use serde_json::json;

/// A folder for one test, which is removed with it.
struct Folder(PathBuf, Answers);

impl Folder {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("prov-contract-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir, Answers::open(&format!("contract/{name}")))
    }

    /// Run one version. Returns the exit code, the messages and the findings.
    fn run(&self, rust: bool, args: &[&str]) -> (Option<i32>, String, String) {
        let mut command = if rust {
            let mut command = Command::new(PROGRAM);
            command.arg("check-data");
            command
        } else {
            Command::new(project().join("bin/check-data"))
        };
        let found = self.0.join("found/check-data.tsv");
        let _ = std::fs::remove_file(&found);
        let output = command
            .args(args)
            .current_dir(&self.0)
            .envs([("LC_ALL", "C"), ("PROV_FINDINGS", "found")])
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
            String::from_utf8_lossy(&std::fs::read(found).unwrap_or_default()).into_owned(),
        )
    }

    /// Both versions do the same with a dataset. Returns the exit code and
    /// the messages.
    #[track_caller]
    fn same(&self, schema: &str, csv: &[u8]) -> (i32, String) {
        std::fs::write(self.0.join("d.schema"), schema).unwrap();
        std::fs::write(self.0.join("d.csv"), csv).unwrap();
        self.same_args(&["d.schema", "d.csv"])
    }

    #[track_caller]
    fn same_args(&self, args: &[&str]) -> (i32, String) {
        let (mut shell, mut rust) = (self.run(false, args), self.run(true, args));
        let said = rust.1.clone();
        // What SQLite itself says is worded differently.
        let own = |text: &str| -> String {
            let lines = text.lines().filter(|l| l.starts_with("check-data:"));
            lines
                .map(|l| match l.split_once(" sqlite3 ") {
                    Some((start, _)) => format!("{start} sqlite3\n"),
                    None => format!("{l}\n"),
                })
                .collect()
        };
        let cut = |text: &str| match text.split_once(" sqlite3 ") {
            Some((start, _)) => start.to_string(),
            None => text.to_string(),
        };
        (shell.1, rust.1) = (own(&shell.1), own(&rust.1));
        (shell.2, rust.2) = (cut(&shell.2), cut(&rust.2));
        let shown = |file: &str| {
            String::from_utf8_lossy(&std::fs::read(self.0.join(file)).unwrap_or_default())
                .into_owned()
        };
        assert_eq!(
            rust,
            shell,
            "Rust (left) and shell (right) differ for {:?}\n{:?}",
            shown("d.schema"),
            shown("d.csv")
        );
        // The many generated files leave the findings to the other tests.
        let brief = self.0.to_string_lossy().contains("generated");
        self.1.next(if brief {
            json!([shell.0, shell.1])
        } else {
            json!(shell)
        });
        (rust.0.unwrap(), said)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // The path is always one this test created, under the temp directory.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const GOOD: &str = "s,n,r,d\na,1,1.5,2024-01-31\nb,-2,-.5e1,2023-12-01\n";
const COLUMNS: &str = "s text\nn integer\nr real\nd date\n";

#[test]
#[ignore = "needs the shell version's tools"]
fn rules() {
    let folder = Folder::new("rules");
    for rule in [
        "rows 2",
        "rows 1..",
        "rows ..2",
        "rows 0..5 # note",
        "unique s",
        "unique s n r d",
    ] {
        let (code, said) = folder.same(&format!("# x\n\n{COLUMNS}{rule}\n"), GOOD.as_bytes());
        assert_eq!(code, 0, "{rule}: {said}");
        assert!(said.contains("meets d.schema (2 rows, 4 columns)"));
    }
    let good = "s text a b\n\tn\tinteger  -2..1\r\nr real -5..1.5\nd date 2023-12-01..2024-01-31";
    assert_eq!(folder.same(good, GOOD.as_bytes()).0, 0);
    for (from, to, message) in [
        ("s text", "s text a c", "line 3: s = 'b' is not one of a, c"),
        (
            "s text",
            "s text it's",
            "line 2: s = 'a' is not one of it's",
        ),
        (
            "n integer",
            "n integer 0..",
            "line 3: n = -2 is outside 0..",
        ),
        ("n integer", "n integer ..0", "line 2: n = 1 is outside ..0"),
        (
            "n integer",
            "n date",
            "line 2: n = '1' is not a date (YYYY-MM-DD)",
        ),
        (
            "n integer",
            "n date 2023-01-01..",
            "line 2: n = '1' is not a date (YYYY-MM-DD)",
        ),
        ("r real", "r integer", "line 2: r = '1.5' is not an integer"),
        (
            "r real",
            "r real -1..1",
            "line 3: r = -.5e1 is outside -1..1",
        ),
        ("s text", "s real", "line 2: s = 'a' is not a number"),
        (
            "d date",
            "d date 2024-01-01..",
            "line 3: d = 2023-12-01 is outside 2024-01-01..",
        ),
        (
            "d date",
            "d date\nrows 3",
            "the dataset has 2 rows; the schema expects 3",
        ),
        (
            "d date",
            "d date\nrows 3..9",
            "the dataset has 2 rows; the schema expects 3..9",
        ),
        (
            "d date",
            "d date\nrows ..1",
            "the dataset has 2 rows; the schema expects ..1",
        ),
        (
            "s text",
            "z text",
            "the header is s,n,r,d; d.schema expects z,n,r,d",
        ),
        (
            "s text\nn integer",
            "n integer\ns text",
            "d.schema expects n,s,r,d",
        ),
        (
            "d date",
            "",
            "the header is s,n,r,d; d.schema expects s,n,r",
        ),
        // Mistakes in the contract.
        (
            "d date",
            "d date\nrows",
            "d.schema:5: expected 'rows N' or 'rows MIN..MAX'",
        ),
        (
            "d date",
            "d date\nrows 1 2",
            "expected 'rows N' or 'rows MIN..MAX'",
        ),
        ("d date", "d date\nrows x", "malformed row count 'x'"),
        ("d date", "d date\nrows -1", "malformed row count '-1'"),
        ("d date", "d date\nrows 1..x", "malformed row range '1..x'"),
        ("d date", "d date\nrows ..", "sqlite3 failed while checking"),
        ("d date", "d date\nunique", "expected 'unique COL [COL...]'"),
        (
            "d date",
            "d date\nunique nope",
            "lines 2, 3: duplicate (nope)",
        ),
        ("d date", "d", "expected 'COL TYPE [RANGE | VALUE...]'"),
        (
            "d date",
            "d day",
            "unknown type 'day' (use integer, real, text or date)",
        ),
        ("d date", "s text", "column 's' is listed twice"),
        (
            "n integer",
            "n integer 1 2",
            "expected one range LO..HI for integer column 'n'",
        ),
        (
            "n integer",
            "n integer 5",
            "malformed range '5' for integer column 'n'",
        ),
        (
            "n integer",
            "n integer a..5",
            "malformed range 'a..5' for integer column 'n'",
        ),
        ("n integer", "n integer ..", "sqlite3 failed while checking"),
        (
            "d date",
            "d date 2024..2025",
            "malformed range '2024..2025' for date column 'd'",
        ),
    ] {
        let schema = COLUMNS.replacen(from, to, 1);
        let (code, said) = folder.same(&schema, GOOD.as_bytes());
        assert_eq!(code, 1, "{to}");
        assert!(said.contains(message), "{to}: no {message:?} in {said}");
    }
    let (code, said) = folder.same(
        "a text\nb text\nunique a b\nunique b",
        b"a,b\n1,x\n1,x\n2,x\n",
    );
    assert_eq!(code, 1);
    assert!(
        said.contains("lines 2, 3: duplicate (a, b) = ('1', 'x')"),
        "{said}"
    );
    assert!(
        said.contains("lines 2, 3, 4: duplicate (b) = ('x')"),
        "{said}"
    );
}

#[test]
#[ignore = "needs the shell version's tools"]
fn many_problems_and_missing_files() {
    let folder = Folder::new("many");
    for bad in [19, 20, 21, 99, 100, 101, 130] {
        let csv = "n\n".to_string() + &"x\n".repeat(bad);
        let (code, said) = folder.same("n integer\n", csv.as_bytes());
        assert_eq!(code, 1);
        assert!(said.contains(&format!("({bad} problem(s))")), "{said}");
    }
    assert!(
        folder
            .same("# nothing\n", b"n\n1\n")
            .1
            .contains("lists no columns")
    );
    assert!(
        folder
            .same("n integer\n", b"")
            .1
            .contains("sqlite3 could not read d.csv")
    );
    for (args, message) in [
        (&["d.schema"][..], "usage: check-data SCHEMA CSV"),
        (&["none", "d.csv"], "no schema at none"),
        (&["d.schema", "none"], "no dataset at none"),
    ] {
        assert!(folder.same_args(args).1.contains(message));
    }
    std::fs::write(folder.0.join("a\"b.csv"), "n\n1\n").unwrap();
    let said = folder.same_args(&["d.schema", "a\"b.csv"]).1;
    assert!(said.contains("may not contain a double quote"));
}

#[test]
#[ignore = "needs the shell version's tools"]
fn odd_files() {
    let folder = Folder::new("odd");
    let two = "a integer\nb text x y\n";
    for (csv, good) in [
        (&b"a,b\r\n1,x\r\n2,y\r\n"[..], true),
        (b"a,b\n1,x\n2,y", true),
        (b"\xef\xbb\xbfa,b\n1,x\n", true),
        (b"\xef\xbb\xbf\"a\",b\n\"1\",\"x\"\n", true),
        (b"a,b\n", true),
        (b"a,b", true),
        (b"a,b\n1,\"x\ny\"\n2,q\n", false),
        (b"a,b\n1,\"it's \"\"x\"\"\ty\"\n", false),
        (b"a,b\n1,x,\n", false),
        (b"a,b\n1,x,\"\n\"\n2\n3,x", false),
        (b"a,b\n\n1,x\n", false),
        (b"a,b\n1,", false),
        (b"a,b\n1, \n", false),
        (b"a,b\n1,\"x\n2,y\n", false),
        (b"a,b\n1,\"x\"z\n2,y\n", false),
        (b"a,b\n1,x\0y\n", true),
        (b"a,b\n1,\xff\n", false),
        (b"a,b\n1,x\r\r\n", false),
        (b"a,A\n1,x\n", false),
        (b"a,\n1,x\n", false),
    ] {
        let (code, said) = folder.same(two, csv);
        assert_eq!(
            code == 0,
            good,
            "{:?}: {said}",
            String::from_utf8_lossy(csv)
        );
    }
    // Bad quotes, which take the rows after them into one value.
    let loose = "a integer\nb text\n";
    for (csv, message) in [
        (
            &b"a,b\n1,x\n2,\"y\n3,z\n"[..],
            "line 3: has a quote that is never closed",
        ),
        (
            b"a,b\n1,\"x\"y\n2,z\"\n",
            "line 2: has a quote inside a quoted value that is not doubled",
        ),
        (b"a,\"b\"\n1,\"", "line 2: has a quote that is never closed"),
    ] {
        let (code, said) = folder.same(loose, csv);
        assert_eq!(code, 1);
        assert!(said.contains(message), "no {message:?} in {said}");
    }
    assert_eq!(folder.same(loose, b"a,b\n1,\"it's \"\"x\"\", y\"\n").0, 0);
    // Names that SQLite makes up.
    assert_eq!(
        folder
            .same(
                "a_1 text\nA_2 text\n?_3 text\n?_4 text\n",
                b"a,A,,\n1,2,3,4\n"
            )
            .0,
        0
    );
    assert_eq!(
        folder
            .same("a_01 text\na_02 text\na_1 text\n", b"a,a,a_1\n1,2,3\n")
            .0,
        0
    );
    assert_eq!(folder.same("? text\n", b"\n1\n").0, 0);
}

/// Small files made of the characters that matter to a CSV reader.
#[test]
#[ignore = "needs the shell version's tools"]
fn generated_files() {
    const PARTS: [&str; 14] = [
        ",", ",", ",", "\n", "\n", "\r\n", "\"", "\"", "\"\"", "1", "-2.5", " ", "x", "\r",
    ];
    let schema = "a integer 0..5\nb text x\nunique a b\n";
    let (folders, each) = (4, 150);
    let bad: usize = std::thread::scope(|scope| {
        let work = (0..folders).map(|n| {
            scope.spawn(move || {
                let folder = Folder::new(&format!("generated-{n}"));
                let mut seed: u64 = 0x9e37_79b9_7f4a_7c15 ^ (n + 1);
                let mut pick = |below: usize| {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    (seed >> 20) as usize % below
                };
                let mut bad = 0;
                for i in 0..each {
                    let mut csv = "a,b\n".to_string();
                    if i % 2 == 0 {
                        for _ in 0..pick(16) + 1 {
                            csv += PARTS[pick(PARTS.len())];
                        }
                    } else {
                        // Good rows, with up to two changes.
                        csv += "1,x\n2,\"x\"\n3,x\n";
                        for _ in 0..pick(3) {
                            csv.insert_str(pick(csv.len() - 4) + 4, PARTS[pick(PARTS.len())]);
                        }
                    }
                    bad += usize::from(folder.same(schema, csv.as_bytes()).0 != 0);
                }
                bad
            })
        });
        let work: Vec<_> = work.collect();
        work.into_iter().map(|w| w.join().unwrap()).sum()
    });
    assert!(
        bad > 100 && bad < folders as usize * each,
        "{bad} failed their contract"
    );
}
