//! `mpdf put`: everything it leaves behind.
//!
//! Each case must give the saved answers (see `common::Answers`), which
//! `bin/put` gave: the messages, the exit codes and everything in the
//! store except times. Then the same steps must all be found in the store.

mod common;

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::Answers;
use merklepdf::store::{SCHEMA, Store};
use rusqlite::Connection;
use serde_json::{Value, json};

const RUST: &str = env!("CARGO_BIN_EXE_mpdf");

/// A scratch directory, removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("mpdf-put-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // Links are compared as text, so the path must not contain links itself.
        Self(dir.canonicalize().unwrap())
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(RUST);
        command
            .arg("put")
            .args(args)
            .current_dir(&self.0)
            .env("MPDF_FINDINGS", "findings");
        for name in ["MPDF_DB", "MPDF_CAS", "MPDF_HASH", "MPDF_ALGO"] {
            command.env_remove(name);
        }
        command
    }

    fn put(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn db(&self) -> Connection {
        Connection::open(self.0.join("provenance.db")).unwrap()
    }

    /// Everything in the store except timestamps, plus objects, links and findings.
    fn contents(&self) -> BTreeMap<String, Vec<String>> {
        let mut all = BTreeMap::new();
        let db = self.db();
        for (table, columns) in [
            ("meta", "key, value"),
            ("artifacts", "hex(hash), size, media_type, kind"),
            (
                "executions",
                "hex(action_hash), step, tool, command, exit_code, coalesce(hex(output_hash), '')",
            ),
            ("edges", "hex(src), hex(dst), kind, ord, label"),
            ("params", "hex(action_hash), name, value"),
            (
                "refs",
                "name, coalesce(key, 'NULL'), hex(hash), coalesce(hex(action_hash), 'NULL')",
            ),
            ("pragma_table_info('metrics')", "name, type"),
        ] {
            let list = columns.replace(", ''", "@").replace(", 'NULL'", "#");
            let list = list
                .replace(", ", " || '|' || ")
                .replace('@', ", ''")
                .replace('#', ", 'NULL'");
            let mut query = db
                .prepare(&format!("SELECT {list} FROM {table} ORDER BY 1"))
                .unwrap();
            let rows = query.query_map([], |r| r.get(0)).unwrap();
            all.insert(table.to_string(), rows.map(Result::unwrap).collect());
        }
        let mut objects = Vec::new();
        for file in walk(&self.0.join(".cas")) {
            let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
            let name = file.strip_prefix(&self.0).unwrap().display();
            objects.push(format!("{name} {mode:o}"));
        }
        all.insert("objects".into(), objects);
        let links = walk(&self.0)
            .into_iter()
            .filter(|file| file.is_symlink())
            .map(|file| {
                format!(
                    "{} -> {}",
                    file.strip_prefix(&self.0).unwrap().display(),
                    std::fs::read_link(&file).unwrap().display()
                )
            })
            .collect();
        all.insert("links".into(), links);
        let findings = std::fs::read_to_string(self.0.join("findings/put.tsv"));
        all.insert(
            "findings".into(),
            findings
                .unwrap_or_default()
                .lines()
                .map(same_words)
                .collect(),
        );
        all
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        // Always a directory this test created, under the temp directory.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() && !path.is_symlink() {
            files.extend(walk(&path))
        } else {
            files.push(path)
        }
    }
    files.sort();
    files
}

/// Leaves out a line number: another version of `sh` may give none.
fn same_words(line: &str) -> String {
    let mut words: Vec<&str> = line.split(' ').collect();
    words.retain(|w| {
        !w.strip_suffix(':')
            .is_some_and(|n| n.parse::<u32>().is_ok())
    });
    words.join(" ")
}

fn stderr(output: &Output) -> String {
    let text = String::from_utf8_lossy(&output.stderr);
    text.lines().map(same_words).collect::<Vec<_>>().join("\n")
}

/// Run some steps and compare all they leave behind with the saved answers.
/// Each step comes with its exit code.
fn same(name: &str, prepare: impl Fn(&Dir), steps: &[(&[&str], i32)]) {
    let dir = Dir::new(name);
    let answers = Answers::open(&format!("put/{name}"));
    let folder = dir.0.display().to_string();
    let mut messages: Vec<Value> = Vec::new();
    prepare(&dir);
    for (args, code) in steps {
        let output = dir.put(args);
        let said = stderr(&output);
        assert_eq!(output.status.code(), Some(*code), "{args:?}: {said}");
        // The usage text is not part of this.
        let said = if *code == 2 { "" } else { said.as_str() };
        let said = said.replace(&folder, "FOLDER");
        messages.push(json!(said.lines().collect::<Vec<_>>()));
    }
    answers.same("messages", messages.into());
    // Refused commands leave nothing.
    if !dir.0.join(".cas").exists() {
        assert!(steps.iter().all(|(_, code)| *code != 0));
        return;
    }
    let before = dir.contents();
    for (part, rows) in &before {
        answers.same(part, json!(rows));
    }
    for (args, code) in steps {
        if *code == 0 && !args.contains(&"-r") {
            let output = dir.put(args);
            let said = stderr(&output);
            assert!(said.contains(" cached -> "), "{args:?}: {said}");
        }
    }
    let after = dir.contents();
    for (part, rows) in before.iter().filter(|(part, _)| *part != "findings") {
        assert_eq!(&after[part], rows, "{part} changed when repeated");
    }
}

fn data(dir: &Dir) {
    dir.write("data.csv", "x,y\n1,2\n");
    dir.write("other.txt", "other\n");
}

#[test]
fn datasets_and_plain_steps() {
    let register: &[&str] = &[
        "-r",
        "-o",
        "build/data.csv",
        "-k",
        "dataset",
        "-m",
        "text/csv",
        "data.csv",
    ];
    same(
        "plain",
        data,
        &[
            (register, 0),
            (&["-r", "-o", "again.csv", "data.csv"], 0),
            (
                &[
                    "-o",
                    "build/a.txt",
                    "-k",
                    "a",
                    "-s",
                    "t:a",
                    "-i",
                    "build/data.csv",
                    "--",
                    "cat",
                    "build/data.csv",
                ],
                0,
            ),
            (
                &[
                    "-o",
                    "deep/er/b.txt",
                    "-m",
                    "text/plain",
                    "-s",
                    "t:b",
                    "-I",
                    "build/a.txt",
                    "cut",
                    "-d,",
                    "-f1",
                ],
                0,
            ),
            // The same content as an input, now also produced by a step.
            (
                &[
                    "-o",
                    "copy.txt",
                    "-m",
                    "text/x",
                    "-s",
                    "t:c",
                    "-i",
                    "other.txt",
                    "--",
                    "cat",
                    "other.txt",
                ],
                0,
            ),
            (
                &["-o", "./dot/d.txt", "-s", "t:d", "--", "cat", "/dev/null"],
                0,
            ),
            // A step may rewrite a working path that another one made.
            (
                &[
                    "-o",
                    "build/a.txt",
                    "-s",
                    "t:a2",
                    "-I",
                    "other.txt",
                    "--",
                    "cat",
                ],
                0,
            ),
        ],
    );
}

#[test]
fn placeholders_and_several_outputs() {
    let two = "test \"${1##*.}\" = svg && printf one > \"$1\"; printf two > \"$2\"; echo to-stderr";
    same(
        "outputs",
        data,
        &[
            (
                &["-o", "p.svg", "-s", "t:p", "--", "cp", "data.csv", "{out}"],
                0,
            ),
            (
                &[
                    "-o", "a.svg", "-k", "a", "-o", "b", "-k", "b", "-m", "x/y", "-s", "t:two",
                    "--", "sh", "-c", two, "sh", "{out1}", "{out2}",
                ],
                0,
            ),
            (
                &[
                    "-o",
                    "e1",
                    "-o",
                    "e2",
                    "-s",
                    "t:equal",
                    "--",
                    "sh",
                    "-c",
                    "echo x | tee \"$1\" > \"$2\"",
                    "sh",
                    "{out}",
                    "{out2}",
                ],
                0,
            ),
            (
                &[
                    "-o",
                    "text",
                    "-s",
                    "t:text",
                    "--",
                    "printf",
                    "%s",
                    "{output} {outer {out",
                ],
                0,
            ),
            (
                &[
                    "-o",
                    "u1",
                    "-o",
                    "u2",
                    "-s",
                    "t:unwritten",
                    "--",
                    "cp",
                    "data.csv",
                    "{out1}",
                ],
                1,
            ),
            (&["-o", "r", "-s", "t:range", "--", "true", "{out2}"], 1),
            (
                &["-o", "r1", "-o", "r2", "-s", "t:none", "--", "echo", "hi"],
                1,
            ),
        ],
    );
}

#[test]
fn parameters_and_odd_names() {
    let prepare = |dir: &Dir| {
        for (name, text) in [
            ("a", "1"),
            ("a.b", "22"),
            ("a b", "333"),
            ("it's", "4"),
            ("é", "5"),
            ("d/same", "1"),
            ("back\\slash", "7"),
            ("*", "8"),
        ] {
            dir.write(name, text);
        }
    };
    same(
        "odd",
        prepare,
        &[
            (
                &[
                    "-o", "1", "-s", "t:order", "-i", "a.b", "-i", "a", "-i", "a b", "-i", "a",
                    "-i", "d/same", "--", "cat", "a",
                ],
                0,
            ),
            (
                &[
                    "-o", "o'1.txt", "-k", "k'1", "-s", "t'quote", "-i", "it's", "-i", "é", "--",
                    "cat", "it's",
                ],
                0,
            ),
            (
                &[
                    "-o",
                    "sp ace/x y.txt",
                    "-s",
                    "t:space",
                    "-I",
                    "a b",
                    "--",
                    "cat",
                ],
                0,
            ),
            (
                &[
                    "-o",
                    "2",
                    "-s",
                    "t:glob",
                    "-i",
                    "back\\slash",
                    "-i",
                    "*",
                    "--",
                    "cat",
                    "./*",
                ],
                0,
            ),
            (
                &[
                    "-o",
                    "3",
                    "-s",
                    "t:params",
                    "-p",
                    "z=1",
                    "-p",
                    "b=",
                    "-p",
                    "a=x=y 'q'",
                    "-p",
                    "z=1",
                    "-p",
                    "z=2",
                    "--",
                    "cat",
                    "a",
                ],
                0,
            ),
            (
                &[
                    "-o",
                    "4",
                    "-s",
                    "t:lines",
                    "-p",
                    "v=tool 1\nbuilt 2\n",
                    "--",
                    "printf",
                    "%s",
                    "a\nb",
                    "",
                ],
                0,
            ),
            (&["-rk", "key", "-o", "5", "a"], 1),
            (&["-o5", "-kkey", "-r", "a"], 0),
        ],
    );
}

#[test]
fn failures() {
    let noisy = "i=0; while [ $i -lt 30 ]; do echo \"line $i\ttab\" >&2; i=$((i+1)); done; exit 3";
    same(
        "failures",
        data,
        &[
            (
                &[
                    "-o", "a", "-s", "t:three", "-i", "data.csv", "-p", "v=1", "--", "sh", "-c",
                    noisy,
                ],
                3,
            ),
            (
                &[
                    "-o",
                    "a.x",
                    "-s",
                    "t:three",
                    "--",
                    "sh",
                    "-c",
                    "echo out; exit 4",
                    "{out}",
                ],
                4,
            ),
            (
                &["-o", "a", "-s", "t:unknown", "--", "no-such-command", "x"],
                127,
            ),
            (
                &["-o", "a", "-s", "t:signal", "--", "sh", "-c", "kill -9 $$"],
                137,
            ),
            (
                &["-o", "a", "-s", "t:input", "-i", "missing", "--", "true"],
                1,
            ),
            (&["-r", "-o", "a", "missing"], 1),
            (&["-k", "early", "-o", "a", "-s", "x", "true"], 1),
            (&["-m", "early", "-o", "a", "-s", "x", "true"], 1),
        ],
    );
}

#[test]
fn wrong_usage() {
    same(
        "usage",
        data,
        &[
            (&[], 2),
            (&["-z"], 2),
            (&["-o"], 2),
            (&["-o", "a"], 2),
            (&["-o", "a", "true"], 2),
            (&["-s", "x", "true"], 2),
            (&["-o", "a", "-s", "x", "-p", "novalue", "true"], 2),
            (&["-r", "-o", "a", "-o", "b", "data.csv"], 2),
            (&["-r", "-o", "a", "data.csv", "other.txt"], 2),
        ],
    );
}

/// A store that the scripts made still works: nothing runs again, and nothing
/// that is recorded changes. Also when it is from an earlier version.
#[test]
fn a_store_made_by_the_scripts() {
    let register: &[&str] = &["-r", "-o", "d.csv", "-k", "d", "-m", "text/csv", "data.csv"];
    let copy: &[&str] = &[
        "-o", "build/a", "-k", "a", "-s", "t:a", "-I", "d.csv", "-p", "v=1", "--", "cat",
    ];
    let two = "printf one > \"$1\"; printf two > \"$2\"";
    let two: &[&str] = &[
        "-o", "b.txt", "-o", "c.txt", "-s", "t:two", "-i", "build/a", "--", "sh", "-c", two, "sh",
        "{out1}", "{out2}",
    ];
    for hash in ["blake3", "sha256"] {
        let answers = Answers::open(&format!("store/{hash}"));
        for version in ["5", "4", "3", "2"] {
            let dir = Dir::new(&format!("old-{hash}-{version}"));
            data(&dir);
            for (name, text) in answers.saved("files").as_object().unwrap() {
                dir.write(name, text.as_str().unwrap());
            }
            let dump = answers.saved("database");
            let lines = dump.as_array().unwrap().iter();
            let dump: Vec<_> = lines.map(|line| line.as_str().unwrap()).collect();
            dir.db().execute_batch(&dump.join("\n")).unwrap();
            if version != "5" {
                make_older(&dir, version);
            }
            let before = dir.contents();
            let parts = ["artifacts", "executions", "edges", "params", "refs", "meta"];
            for args in [register, copy, two] {
                let output = dir.put(args);
                let said = stderr(&output);
                let as_expected =
                    output.status.success() && (args[0] == "-r" || said.contains(" cached -> "));
                assert!(as_expected, "{hash} {version}: {said}");
            }
            let after = dir.contents();
            for part in parts {
                let same = after[part] == before[part];
                assert!(same || (part == "meta" && version != "5"), "{part}");
            }
            assert_eq!(std::fs::read_to_string(dir.0.join("c.txt")).unwrap(), "two");
        }
    }
}

#[test]
fn sha256_store() {
    let prepare = |dir: &Dir| {
        data(dir);
        let db = dir.db();
        db.execute_batch(SCHEMA).unwrap();
        db.execute("INSERT INTO meta VALUES ('hash_algo', 'sha256')", [])
            .unwrap();
    };
    same(
        "sha256",
        prepare,
        &[
            (&["-r", "-o", "d.csv", "-k", "d", "data.csv"], 0),
            (
                &[
                    "-o", "a", "-s", "t:a", "-I", "d.csv", "-p", "v=1", "--", "cat",
                ],
                0,
            ),
        ],
    );
}

/// The view in stores before v5, which follows a loop for ever.
const OLD_LINEAGE: &str = "DROP VIEW v_lineage;
CREATE VIEW v_lineage AS
WITH RECURSIVE up (node, ancestor, depth) AS (
  SELECT hash, hash, 0 FROM artifacts
  UNION
  SELECT up.node, e.src, up.depth + 1
  FROM up JOIN edges e ON e.dst = up.ancestor
)
SELECT node, ancestor, min(depth) AS depth FROM up GROUP BY node, ancestor;";

fn older_store(dir: &Dir, version: &str) {
    data(dir);
    dir.db().execute_batch(SCHEMA).unwrap();
    make_older(dir, version);
}

/// Turn a store of today into one of an earlier version.
fn make_older(dir: &Dir, version: &str) {
    let db = dir.db();
    db.execute_batch(OLD_LINEAGE).unwrap();
    if version != "4" {
        db.execute_batch("ALTER TABLE metrics DROP COLUMN limits")
            .unwrap();
    }
    if version == "2" {
        db.execute_batch(
            "ALTER TABLE metrics DROP COLUMN unit; ALTER TABLE metrics DROP COLUMN description",
        )
        .unwrap();
    }
    db.execute(
        "UPDATE meta SET value = ?1 WHERE key = 'schema_version'",
        [version],
    )
    .unwrap();
}

#[test]
fn older_stores_are_updated() {
    for version in ["2", "3", "4"] {
        same(
            &format!("v{version}"),
            |dir| older_store(dir, version),
            &[(&["-o", "a", "-s", "t:a", "-I", "data.csv", "--", "cat"], 0)],
        );
    }
    let newer = |dir: &Dir| {
        data(dir);
        dir.db()
            .execute_batch(&SCHEMA.replace("'schema_version', '5'", "'schema_version', '9'"))
            .unwrap();
    };
    same("v9", newer, &[(&["-o", "a", "-s", "t:a", "--", "true"], 1)]);
}

/// Data that a step read before it was registered still counts as data.
#[test]
fn a_source_registered_later_is_a_dataset() {
    let register: &[&str] = &["-r", "-o", "d.csv", "-k", "d", "-m", "text/csv", "data.csv"];
    let step: &[&str] = &[
        "-o", "a", "-s", "t:a", "-i", "data.csv", "--", "cut", "-d,", "-f1", "data.csv",
    ];
    same("late", data, &[(step, 0), (register, 0), (step, 0)]);
    let dir = Dir::new("late-kinds");
    data(&dir);
    // A result stays a result, also when it is registered.
    let result = ["-r", "-o", "again", "a"];
    for args in [step, register, &result] {
        assert!(dir.put(args).status.success());
    }
    let db = dir.db();
    let one = |sql: &str| db.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap();
    let of = |name: &str| {
        let from = "FROM artifacts a JOIN refs r ON r.hash = a.hash";
        one(&format!(
            "SELECT kind || ' ' || media_type {from} WHERE name = '{name}'"
        ))
    };
    assert_eq!(of("d.csv"), "dataset text/csv");
    assert_eq!(of("a"), "derived application/octet-stream");
    let roots = "SELECT count(*) || '' FROM v_roots v JOIN refs r ON r.hash = v.hash
                 WHERE r.name = 'a'";
    assert_eq!(one(roots), "1");
}

/// A step whose output is its input makes a loop in the lineage. Following it
/// must end, also in a store from before that was so.
#[test]
fn a_loop_in_the_lineage_ends() {
    let view = |dir: &Dir| -> String {
        let query = "SELECT sql FROM sqlite_master WHERE name = 'v_lineage'";
        dir.db().query_row(query, [], |r| r.get(0)).unwrap()
    };
    for old in [false, true] {
        let dir = Dir::new(&format!("loop-{old}"));
        data(&dir);
        if old {
            older_store(&dir, "4");
        }
        let register = ["-r", "-o", "d.csv", "-k", "d", "data.csv"];
        assert!(dir.put(&register).status.success());
        let copy = ["-o", "same", "-s", "t:same", "-I", "d.csv", "--", "cat"];
        assert!(dir.put(&copy).status.success());
        let new = Connection::open_in_memory().unwrap();
        new.execute_batch(SCHEMA).unwrap();
        let query = "SELECT sql FROM sqlite_master WHERE name = 'v_lineage'";
        let expected: String = new.query_row(query, [], |r| r.get(0)).unwrap();
        assert_eq!(view(&dir), expected);
        // Without the fix this would not return.
        let query = "SELECT count(*) FROM v_roots v JOIN refs r ON r.hash = v.hash
                     WHERE r.name = 'same' AND v.root = v.hash";
        let roots: i64 = dir.db().query_row(query, [], |r| r.get(0)).unwrap();
        assert_eq!(roots, 1);
        let query = "SELECT count(*) FROM v_upstream_exec";
        let steps: i64 = dir.db().query_row(query, [], |r| r.get(0)).unwrap();
        assert_eq!(steps, 1);
    }
}

#[test]
fn a_lost_object_is_made_again() {
    let dir = Dir::new("lost");
    data(&dir);
    let step = [
        "-o", "a", "-s", "t:a", "-I", "data.csv", "--", "tr", "x", "z",
    ];
    assert!(dir.put(&step).status.success());
    std::fs::remove_file(dir.0.join("a").canonicalize().unwrap()).unwrap();
    assert!(dir.put(&step).status.success());
    assert_eq!(
        std::fs::read_to_string(dir.0.join("a")).unwrap(),
        "z,y\n1,2\n"
    );
}

/// A step whose result varies, here because it reads a file it does not declare,
/// is still reused once it ran again.
#[test]
fn another_result_replaces_the_first() {
    let dir = Dir::new("again");
    data(&dir);
    let step = [
        "-o", "a", "-s", "t:a", "-i", "data.csv", "--", "cat", "hidden",
    ];
    dir.write("hidden", "one");
    assert!(dir.put(&step).status.success());
    std::fs::remove_file(dir.0.join("a").canonicalize().unwrap()).unwrap();
    dir.write("hidden", "two");
    assert!(dir.put(&step).status.success());
    let again = dir.put(&step);
    assert!(stderr(&again).contains("cached"), "{}", stderr(&again));
    assert_eq!(std::fs::read_to_string(dir.0.join("a")).unwrap(), "two");
    let made: i64 = dir
        .db()
        .query_row("SELECT count(*) FROM edges WHERE kind = 'out'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(made, 1);
}

#[test]
fn an_input_that_changes_during_the_step_is_noticed() {
    let dir = Dir::new("changes");
    data(&dir);
    let step = |script| {
        dir.put(&[
            "-o", "a", "-s", "t:a", "-i", "data.csv", "--", "sh", "-c", script,
        ])
    };
    for script in [
        "cat data.csv; echo 3,4 >> data.csv",
        "cat data.csv; rm data.csv",
    ] {
        data(&dir);
        let done = step(script);
        assert_eq!(done.status.code(), Some(1));
        let said = stderr(&done);
        assert!(
            said.contains("its input data.csv changed while it ran"),
            "{said}"
        );
        assert!(dir.0.join("a").symlink_metadata().is_err());
        let findings = std::fs::read_to_string(dir.0.join("findings/put.tsv")).unwrap();
        assert!(findings.contains("writes to its own input"), "{findings}");
    }
    // Written again with the same content.
    data(&dir);
    let done = step("cat data.csv > copy; cat copy > data.csv; cat data.csv");
    assert!(done.status.success(), "{}", stderr(&done));
}

#[test]
fn many_writers() {
    const PROCESSES: usize = 16;
    let dir = Dir::new("load");
    data(&dir);
    // The store does not exist yet: creating it is part of the race.
    let workers: Vec<_> = (0..PROCESSES)
        .map(|worker| {
            let commands: Vec<Command> = (0..6)
                .map(|step| {
                    // Three steps of its own, three that every worker runs.
                    let id = if step % 2 == 0 {
                        format!("own-{worker}-{step}")
                    } else {
                        format!("all-{step}")
                    };
                    let out = format!("build/{id}");
                    let name = format!("t:{id}");
                    dir.command(&[
                        "-o", &out, "-s", &name, "-i", "data.csv", "--", "printf", &id,
                    ])
                })
                .collect();
            std::thread::spawn(move || {
                for mut command in commands {
                    let output = command.output().unwrap();
                    assert!(output.status.success(), "{}", stderr(&output));
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    let db = dir.db();
    let one = |sql: &str| db.query_row(sql, [], |r| r.get::<_, String>(0)).unwrap();
    assert_eq!(one("PRAGMA integrity_check"), "ok");
    assert_eq!(
        one("SELECT count(*) || '' FROM executions WHERE exit_code = 0"),
        (PROCESSES * 3 + 3).to_string()
    );
    assert_eq!(
        one("SELECT count(*) || '' FROM refs"),
        (PROCESSES * 3 + 3).to_string()
    );
    let store = Store::open(&dir.0).unwrap();
    let mut objects = 0;
    for file in walk(&dir.0.join(".cas")) {
        let name = file.file_name().unwrap().to_str().unwrap().to_string();
        assert_eq!(store.rehash(&name).unwrap().as_ref(), Some(&name));
        objects += 1;
    }
    // One output and one action text for each step, and the input.
    assert_eq!(objects, 2 * (PROCESSES * 3 + 3) + 1);
}

/// Another program sees no store or a whole one, never one with a version and
/// without the tables that come after it.
#[test]
fn a_new_store_appears_whole() {
    let dir = Dir::new("whole");
    let all: i64 = {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))
            .unwrap()
    };
    for round in 0..100 {
        let place = dir.0.join(round.to_string());
        std::fs::create_dir(&place).unwrap();
        let file = place.join("provenance.db");
        let done = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|scope| {
            let look = scope.spawn(|| {
                let db = Connection::open(&file).unwrap();
                // One statement, so that both answers are of the same moment.
                let query = "SELECT (SELECT count(*) FROM sqlite_schema) FROM meta
                             WHERE key = 'schema_version'";
                loop {
                    let last = done.load(std::sync::atomic::Ordering::Relaxed);
                    if let Ok(found) = db.query_row(query, [], |r| r.get::<_, i64>(0)) {
                        return found;
                    }
                    assert!(!last, "no store was made");
                }
            });
            let made = Store::open_or_create(&file, &place.join(".cas"));
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            made.map(drop).unwrap();
            assert_eq!(look.join().unwrap(), all, "round {round}");
        });
    }
}

// Weak spots of the script that this program fixes, and how it starts programs.

#[test]
fn a_changing_input_is_recorded_as_stored() {
    let dir = Dir::new("race");
    let store = Store::open_or_create(&dir.0.join("provenance.db"), &dir.0.join(".cas")).unwrap();
    let path = dir.0.join("input");
    std::fs::write(&path, "start").unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut n = 0u32;
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                n += 1;
                std::fs::write(&path, format!("{n} ").repeat(20_000)).unwrap();
            }
        });
        for _ in 0..200 {
            let (hash, size) = store.ingest_copy(&path).unwrap();
            assert_eq!(store.rehash(&hash).unwrap(), Some(hash.clone()));
            assert_eq!(std::fs::metadata(store.object(&hash)).unwrap().len(), size);
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
    });
}

#[test]
fn a_run_and_its_refs_are_recorded_together() {
    let dir = Dir::new("atomic");
    data(&dir);
    assert!(dir.put(&["-r", "-o", "d", "data.csv"]).status.success());
    dir.db()
        .execute_batch(
            "CREATE TRIGGER t BEFORE INSERT ON refs BEGIN SELECT RAISE(ABORT, 'no'); END",
        )
        .unwrap();
    assert_eq!(
        dir.put(&["-o", "a", "-s", "t:a", "true"]).status.code(),
        Some(1)
    );
    let runs: i64 = dir
        .db()
        .query_row("SELECT count(*) FROM executions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(runs, 0);
}

#[test]
fn links_work_for_absolute_paths() {
    let dir = Dir::new("absolute");
    data(&dir);
    let out = dir.0.join("abs/out.csv");
    assert!(
        dir.put(&["-r", "-o", out.to_str().unwrap(), "data.csv"])
            .status
            .success()
    );
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "x,y\n1,2\n");
    let mut command = dir.command(&["-r", "-o", "sub/out.csv", "data.csv"]);
    assert!(
        command
            .env("MPDF_CAS", dir.0.join("elsewhere"))
            .status()
            .unwrap()
            .success()
    );
    let link = std::fs::read_link(dir.0.join("sub/out.csv")).unwrap();
    assert!(link.starts_with(dir.0.join("elsewhere")) && link.is_file());
    assert!(
        dir.put(&["-r", "-o", "sub/../up.csv", "data.csv"])
            .status
            .success()
    );
    assert_eq!(
        std::fs::read_to_string(dir.0.join("up.csv")).unwrap(),
        "x,y\n1,2\n"
    );
}

#[test]
fn an_older_store_is_updated_once() {
    let dir = Dir::new("migrate");
    older_store(&dir, "2");
    let children: Vec<_> = (0..12)
        .map(|n| {
            let out = format!("o{n}");
            let mut command = dir.command(&["-r", "-o", &out, "data.csv"]);
            command
                .stderr(std::process::Stdio::piped())
                .spawn()
                .unwrap()
        })
        .collect();
    for child in children {
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
    }
}

#[test]
fn a_dot_in_the_path_or_a_leading_dash_does_no_harm() {
    let dir = Dir::new("dots");
    dir.write("-dash", "6");
    let step = [
        "-o",
        "./dot/./a",
        "-s",
        "t:a",
        "-i",
        "-dash",
        "--",
        "cat",
        "./-dash",
    ];
    assert!(dir.put(&step).status.success());
    assert_eq!(std::fs::read_to_string(dir.0.join("dot/a")).unwrap(), "6");
}

#[test]
fn ambiguous_input_names_are_refused() {
    let dir = Dir::new("names");
    dir.write("a\tb", "1");
    let output = dir.put(&["-o", "a", "-s", "t:a", "-i", "a\tb", "true"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(stderr(&output).contains("a tab or a newline"));
}

#[test]
fn a_script_without_a_first_line_runs_as_in_a_shell() {
    let dir = Dir::new("script");
    dir.write("script", "echo \"ran $1\"\n");
    let path = dir.0.join("script");
    let not_executable = dir.put(&["-o", "a", "-s", "t:a", "./script", "x"]);
    assert_eq!(not_executable.status.code(), Some(126));
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        dir.put(&["-o", "a", "-s", "t:a", "./script", "x"])
            .status
            .success()
    );
    assert_eq!(std::fs::read_to_string(dir.0.join("a")).unwrap(), "ran x\n");
}
