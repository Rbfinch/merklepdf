//! Tests `bin/audit`, the independent verifier: it accepts what either version
//! wrote, and names each thing that was changed afterwards. Needs a built
//! project (`mpdf verify`) and sqlite3, awk and the hash tools:
//!
//!     cargo test --release --test audit -- --include-ignored

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{Copy, PROGRAM, project};
use rusqlite::Connection;

/// A project or a crate that can be tampered with.
struct Place {
    files: Copy,
    is_crate: bool,
}

const PDF: &str = "build/paper.pdf";
const HTML: &str = "build/paper.html";
const MANIFEST: &str = "build/provenance.json";
const STATS: &str = "build/summary_stats.tsv";

impl Place {
    /// Another copy of the same place.
    fn again(&self, name: &str) -> Self {
        let to = std::env::temp_dir().join(format!("mpdf-audit-{}-{name}", std::process::id()));
        let mut copy = Command::new("cp");
        copy.arg("-a").arg(&self.files.0).arg(&to);
        assert!(copy.status().unwrap().success());
        Self {
            files: Copy(to),
            is_crate: self.is_crate,
        }
    }

    fn db(&self) -> Connection {
        Connection::open(self.files.path("provenance.db")).unwrap()
    }

    fn sql(&self, sql: &str) {
        assert!(self.db().execute(sql, []).unwrap() > 0, "no change: {sql}");
    }

    /// Where the bytes with a hash are kept.
    fn object(&self, hash: &str) -> PathBuf {
        self.files.path(&if !self.is_crate {
            format!(".cas/objects/{}/{hash}", &hash[..2])
        } else if hash == self.current(PDF) {
            "paper.pdf".into()
        } else if hash == self.current(HTML) {
            "paper.html".into()
        } else {
            format!("cas/{hash}")
        })
    }

    /// The hash the papers used for a path, or that a paper has.
    fn current(&self, path: &str) -> String {
        let query = "SELECT lower(hex(e.src)) FROM edges e JOIN refs r ON r.action_hash = e.dst
                     WHERE r.name = 'build/paper.html' AND e.kind = 'in' AND e.label = ?1
                     UNION SELECT lower(hex(hash)) FROM refs WHERE name = ?1";
        self.db().query_row(query, [path], |r| r.get(0)).unwrap()
    }

    fn action(&self, path: &str) -> String {
        let query = "SELECT lower(hex(action_hash)) FROM refs WHERE name = ?";
        self.db().query_row(query, [path], |r| r.get(0)).unwrap()
    }

    fn write(&self, file: &Path, bytes: &[u8]) {
        let _ = std::fs::remove_file(file);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }

    /// Change a stored file, and correct its hash wherever the database holds
    /// it, as a careful forger would.
    fn forge(&self, path: &str, edit: impl Fn(String) -> String) {
        let old = self.current(path);
        let text = std::fs::read_to_string(self.object(&old)).unwrap();
        let new = edit(text.clone());
        assert_ne!(new, text);
        self.replace(&old, new.as_bytes());
    }

    fn replace(&self, old: &str, bytes: &[u8]) {
        let new = blake3::hash(bytes).to_hex().to_string();
        let was = self.object(old);
        let (pdf, html) = (self.current(PDF), self.current(HTML));
        std::fs::remove_file(&was).unwrap();
        for (table, column) in [
            ("artifacts", "hash"),
            ("edges", "src"),
            ("edges", "dst"),
            ("refs", "hash"),
            ("refs", "action_hash"),
            ("executions", "action_hash"),
            ("executions", "output_hash"),
            ("params", "action_hash"),
            ("metrics", "artifact_hash"),
        ] {
            let sql = format!("UPDATE {table} SET {column} = X'{new}' WHERE {column} = X'{old}'");
            self.db().execute(&sql, []).unwrap();
        }
        self.write(&self.object(&new), bytes);
        for (paper, hash) in [(PDF, pdf), (HTML, html)] {
            if hash == *old && !self.is_crate {
                self.write(&self.files.path(paper), bytes);
            }
        }
    }

    /// The problems found, and the exit code.
    fn audit(&self) -> (i32, Vec<String>, String) {
        let output = Command::new(project().join("bin/audit"))
            .arg(&self.files.0)
            .output()
            .unwrap();
        let mut said = String::from_utf8(output.stdout).unwrap();
        said += &String::from_utf8(output.stderr).unwrap();
        let problems = said
            .lines()
            .filter_map(|line| line.strip_prefix("audit: PROBLEM: "))
            .map(String::from)
            .collect();
        (output.status.code().unwrap(), problems, said)
    }

    #[track_caller]
    fn agrees(&self) {
        let (code, _, said) = self.audit();
        assert!(code == 0 && said.contains("audit: OK: "), "{code}: {said}");
    }
}

fn places(name: &str) -> [Place; 2] {
    let copy = Copy::new(&format!("audit-{name}"));
    copy.run(PROGRAM, &["crate", "--no-build", "dist/crate"]);
    let to = std::env::temp_dir().join(format!("mpdf-audit-{}-{name}-crate", std::process::id()));
    std::fs::rename(copy.path("dist/crate"), &to).unwrap();
    [
        Place {
            files: copy,
            is_crate: false,
        },
        Place {
            files: Copy(to),
            is_crate: true,
        },
    ]
}

type Change = fn(&Place);

/// Each change, and the only problems it may cause. The first must appear.
const CASES: &[(&str, Change, &[&str])] = &[
    (
        "damaged-object",
        |p| p.write(&p.object(&p.current(STATS)), b"mean\t99\n"),
        &[
            "the stored copy of build/summary_stats.tsv is damaged",
            "build/summary_stats.tsv has changed",
        ],
    ),
    (
        "missing-object",
        |p| std::fs::remove_file(p.object(&p.current("build/fig1.svg"))).unwrap(),
        &["the stored copy of build/fig1.svg is missing"],
    ),
    (
        "damaged-paper",
        |p| p.write(&p.object(&p.current(PDF)), b"%PDF"),
        &[
            "the stored copy of build/paper.pdf is damaged",
            "build/paper.pdf has changed",
        ],
    ),
    (
        "damaged-text",
        |p| p.write(&p.object(&p.action("build/fig2.svg")), b"prov-action-v2\n"),
        &["the text of step plot:fig2 is damaged"],
    ),
    (
        "missing-text",
        |p| std::fs::remove_file(p.object(&p.action("build/fig2.svg"))).unwrap(),
        &["the text of step plot:fig2 is missing"],
    ),
    (
        "command",
        |p| p.sql("UPDATE executions SET command = 'gnuplot other.gp' WHERE step = 'plot:fig1'"),
        &["the database and the text of step plot:fig1 differ in their command"],
    ),
    (
        "tool",
        |p| p.sql("UPDATE executions SET tool = 'python' WHERE step = 'plot:fig1'"),
        &["the database and the text of step plot:fig1 differ in their tool"],
    ),
    (
        "step-name",
        |p| p.sql("UPDATE executions SET step = 'plot:other' WHERE step = 'plot:fig1'"),
        &[
            "the database and the text of step plot:other differ in their step name",
            "the manifest and the database differ in artifact fig1",
        ],
    ),
    (
        "setting",
        |p| p.sql("UPDATE params SET value = '9.9' WHERE name = 'gnuplot'"),
        &[
            "the database and the text of step plot:fig1 differ in their settings",
            "the database and the text of step plot:fig2 differ in their settings",
        ],
    ),
    (
        "lost-setting",
        |p| p.sql("DELETE FROM params WHERE name = 'gnuplot'"),
        &[
            "the database and the text of step plot:fig1 differ in their settings",
            "the database and the text of step plot:fig2 differ in their settings",
        ],
    ),
    (
        "exit-code",
        |p| p.sql("UPDATE executions SET exit_code = 1 WHERE step = 'query:summary_stats'"),
        &["step query:summary_stats failed (exit code 1)"],
    ),
    (
        "no-execution",
        |p| p.sql("DELETE FROM executions WHERE step = 'plot:fig1'"),
        &[
            "has no record",
            "the manifest and the database differ in artifact fig1",
        ],
    ),
    (
        "input-name",
        |p| p.sql("UPDATE edges SET label = 'plots/x.gp' WHERE label = 'plots/fig1.gp'"),
        &[
            "the database and the text of step plot:fig1 differ in their inputs",
            "the manifest and the database differ in artifact fig1",
        ],
    ),
    (
        "lost-input",
        |p| p.sql("DELETE FROM edges WHERE label = 'plots/fig1.gp'"),
        &[
            "the database and the text of step plot:fig1 differ in their inputs",
            "the manifest and the database differ in artifact fig1",
        ],
    ),
    (
        "output-name",
        |p| {
            p.sql("UPDATE edges SET label = 'build/x.svg' WHERE label = 'build/fig1.svg' AND kind = 'out'")
        },
        &[
            "build/fig1.svg is not recorded as a result of step plot:fig1",
            "the database and the text of step plot:fig1 differ in their outputs",
            "the manifest's lineage_root does not match the recorded steps",
        ],
    ),
    (
        "lost-output",
        |p| p.sql("DELETE FROM edges WHERE label = 'build/fig1.svg' AND kind = 'out'"),
        &[
            "build/fig1.svg is not recorded as a result of step plot:fig1",
            "the database and the text of step plot:fig1 differ in their outputs",
            "the manifest and the database differ in artifact fig1",
            "origin of figure fig1",
            "the manifest's lineage_root does not match the recorded steps",
        ],
    ),
    (
        "lost-ref",
        |p| p.sql("DELETE FROM refs WHERE name = 'build/fig1.svg'"),
        &[
            "no current step made build/fig1.svg",
            "the manifest and the database differ in artifact fig1",
            "the manifest's lineage_root does not match the recorded steps",
        ],
    ),
    (
        "lost-paper-ref",
        |p| p.sql("DELETE FROM refs WHERE name = 'build/paper.pdf'"),
        &["build/paper.pdf is not recorded as the result of a step"],
    ),
    (
        "no-dataset",
        |p| p.sql("UPDATE artifacts SET kind = 'source' WHERE kind = 'dataset'"),
        &[
            "build/data.csv is neither the result of a step nor a registered dataset",
            "the manifest and the database differ in artifact",
        ],
    ),
    (
        "metric-in-database",
        |p| p.sql("UPDATE metrics SET value = '99' WHERE key = 'mean'"),
        &["the database gives metric mean another value"],
    ),
    (
        "source-edited",
        |p| p.write(&p.files.path("plots/fig1.gp"), b"plot 1\n"),
        &["plots/fig1.gp has changed since the papers were built"],
    ),
    (
        "manifest-file",
        |p| {
            let file = if p.is_crate {
                "provenance.json"
            } else {
                MANIFEST
            };
            p.files.edit(file, "14.79", "14.97");
        },
        &["build/provenance.json has changed since the papers were built"],
    ),
    // From here on the forger also corrects the hashes that would give it away.
    (
        "forged-manifest",
        |p| p.forge(MANIFEST, |t| t.replace("14.79", "14.97")),
        &[
            "metric mean is 14.97 in the manifest, but 14.79 in its table",
            "the database gives metric mean another value",
            "but the HTML shows 14.79",
            "build/provenance.json has changed",
            "differ in their inputs",
        ],
    ),
    (
        "forged-root",
        |p| {
            p.forge(MANIFEST, |t| {
                t.replacen("\"dag_root\": \"", "\"dag_root\": \"0", 1)
            })
        },
        &[
            "the manifest's dag_root does not match its artifacts",
            "the HTML names another dag_root",
            "build/provenance.json has changed",
            "differ in their inputs",
        ],
    ),
    (
        "forged-lineage",
        |p| {
            p.forge(MANIFEST, |t| {
                t.replacen("\"lineage_root\": \"", "\"lineage_root\": \"0", 1)
            })
        },
        &[
            "the manifest's lineage_root does not match the recorded steps",
            "the HTML names another lineage_root",
            "build/provenance.json has changed",
            "differ in their inputs",
        ],
    ),
    (
        "forged-lineage-mark",
        |p| {
            p.forge(HTML, |t| {
                t.replacen("data-lineage-root=\"", "data-lineage-root=\"0", 1)
            })
        },
        &["the HTML names another lineage_root than the manifest"],
    ),
    (
        "forged-json",
        |p| p.forge(MANIFEST, |t| t + "}"),
        &[
            "the manifest is not valid JSON",
            "build/provenance.json has changed",
            "differ in their inputs",
        ],
    ),
    (
        "forged-value",
        |p| p.forge(HTML, |t| t.replacen(">14.79", ">14.97", 1)),
        &["metric mean is 14.79 in the manifest, but the HTML shows 14.97"],
    ),
    (
        "forged-unit",
        |p| {
            p.forge(HTML, |t| {
                t.replacen("14.79\u{202f}a.u.<", "14.79\u{202f}kg<", 1)
            })
        },
        &["metric mean is 14.79 in the manifest, but the HTML shows 14.79"],
    ),
    (
        "forged-key",
        |p| {
            p.forge(HTML, |t| {
                t.replacen("data-key=\"mean\"", "data-key=\"median\"", 1)
            })
        },
        &["the HTML and the manifest differ in the origin of metric median"],
    ),
    (
        "forged-figure",
        |p| {
            let (one, two) = (p.current("build/fig1.svg"), p.current("build/fig2.svg"));
            p.forge(HTML, |t| t.replace(&one, &two));
        },
        &["the HTML and the manifest differ in the origin of figure fig1"],
    ),
    (
        "no-marks",
        |p| p.forge(HTML, |t| t.replace("class=\"prov-", "class=\"x-")),
        &["the HTML marks no values or figures"],
    ),
    (
        "forged-table",
        |p| {
            let old = p.current(STATS);
            p.forge(STATS, |t| t.replace("14.79", "14.97"));
            let new = p.current(STATS);
            p.forge(MANIFEST, |t| t.replace(&old, &new));
        },
        &[
            "metric mean is 14.79 in the manifest, but 14.97 in its table",
            "the manifest's dag_root does not match its artifacts",
            "differ in the origin of metric",
            "differ in their inputs",
            "build/summary_stats.tsv has changed",
            "build/provenance.json has changed",
            "the manifest's lineage_root does not match the recorded steps",
        ],
    ),
];

#[test]
#[ignore = "needs a built project"]
fn every_change_is_found() {
    let places = places("cases");
    let only = std::env::var("AUDIT_CASE").unwrap_or_default();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some((name, change, expected)) =
                    CASES.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    if !name.contains(&only) {
                        continue;
                    }
                    for place in &places {
                        let name = format!("{name}-{}", place.is_crate);
                        let place = place.again(&name);
                        change(&place);
                        let (code, problems, said) = place.audit();
                        let known = |p: &String| expected.iter().any(|e| p.contains(e));
                        if code != 1
                            || !problems.iter().any(|p| p.contains(expected[0]))
                            || !problems.iter().all(known)
                        {
                            wrong
                                .lock()
                                .unwrap()
                                .push(format!("{name}: {code}\n{said}"));
                        }
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
#[ignore = "needs a built project"]
fn it_only_reads() {
    for place in places("reads") {
        let look = || {
            let mut list = Command::new("find");
            list.arg(&place.files.0).args([
                "!",
                "-name",
                "*.db-*",
                "-printf",
                "%P %s %T@ %C@ %m\n",
            ]);
            let mut lines: Vec<String> = String::from_utf8(list.output().unwrap().stdout)
                .unwrap()
                .lines()
                .map(String::from)
                .collect();
            // SQLite adds and removes its own side files in the top folder.
            lines.retain(|line| !line.starts_with(' '));
            lines.sort();
            lines
        };
        let before = look();
        place.agrees();
        assert_eq!(look(), before);
    }
}

/// Both kinds of hash, for a project and its crate.
#[test]
#[ignore = "needs a built project"]
fn both_hashes() {
    std::thread::scope(|scope| {
        for hash in ["blake3", "sha256"] {
            scope.spawn(move || {
                let copy = Copy::new(&format!("audit-{hash}"));
                for old in ["build", ".cas"] {
                    std::fs::remove_dir_all(copy.path(old)).unwrap();
                }
                copy.remove("provenance.db");
                let mut command = copy.command(PROGRAM);
                let output = command.args(["crate"]).env("MPDF_HASH", hash).output();
                let output = output.unwrap();
                let said = String::from_utf8_lossy(&output.stderr);
                assert!(output.status.success(), "{hash}: {said}");
                for folder in [&copy.0, &copy.path("dist/crate")] {
                    let output = Command::new(project().join("bin/audit"))
                        .arg(folder)
                        .output()
                        .unwrap();
                    let said = String::from_utf8_lossy(&output.stdout);
                    assert!(output.status.success(), "{hash}: {said}");
                    let lineage = copy.json(MANIFEST)["lineage_root"].clone();
                    let line = format!("audit: lineage_root {}\n", lineage.as_str().unwrap());
                    assert!(said.contains(&line), "{hash}: {said}");
                }
            });
        }
    });
}

/// Steps with unusual names, arguments and shapes.
#[test]
#[ignore = "needs a built project"]
fn unusual_steps() {
    let copy = Copy::new("audit-unusual");
    let put = |args: &[&str]| {
        let mut command = copy.command(PROGRAM);
        command.arg("put");
        let output = command.args(args).output().unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{args:?}: {said}");
    };
    copy.write("odd/it's a \"file\".txt", "one\n");
    copy.write("odd/tail", "no newline");
    // A copy of its input, spaces, quotes, newlines, several outputs, an
    // argument that looks like another field, and a setting without '='.
    put(&[
        "-o",
        "build/same",
        "-s",
        "odd:same",
        "-i",
        "odd/it's a \"file\".txt",
        "--",
        "cat",
        "odd/it's a \"file\".txt",
    ]);
    put(&[
        "-o",
        "build/a b",
        "-o",
        "build/c'd",
        "-s",
        "odd:two",
        "-i",
        "build/same",
        "-i",
        "odd/tail",
        "-p",
        "z=1",
        "-p",
        "a=x = y",
        "-p",
        "lines=1\n2",
        "--",
        "/bin/sh",
        "-c",
        "echo \"$1\" > {out1}\necho '\nin=x' > {out2}",
        "in=no\narg=no",
        "",
        "param=a  b ",
    ]);
    // Give the papers these inputs, as a project with such steps would have.
    let sql = "SELECT group_concat(name, '|') FROM (SELECT name FROM refs WHERE name IN ('build/a b', 'build/c''d') ORDER BY 1)";
    assert_eq!(copy.sql_text(sql), "build/a b|build/c'd");
    let paper = ["pdf", "html"];
    for kind in paper {
        let out = format!("build/paper.{kind}");
        let old = copy.sql_text(&format!(
            "SELECT lower(hex(hash)) FROM refs WHERE name = '{out}'"
        ));
        let object = format!(".cas/objects/{}/{old}", &old[..2]);
        let query = format!(
            "SELECT group_concat(label, '|') FROM (SELECT e.label FROM edges e JOIN refs r ON r.action_hash = e.dst
             WHERE r.name = '{out}' AND e.kind = 'in' ORDER BY e.ord)");
        let inputs = copy.sql_text(&query);
        let step = format!("odd:{kind}");
        let mut args = vec![
            "-o",
            &out,
            "-s",
            &step,
            "-i",
            "build/a b",
            "-i",
            "build/c'd",
        ];
        for input in inputs.split('|') {
            args.extend(["-i", input]);
        }
        args.extend(["--", "cat", &object]);
        put(&args);
    }
    let place = Place {
        files: copy,
        is_crate: false,
    };
    place.agrees();
    let (_, _, said) = place.audit();
    assert!(said.contains(" 11 steps"), "{said}");
}

/// A record from before `lineage_root` still passes, and the audit says so.
#[test]
#[ignore = "needs a built project"]
fn a_record_without_lineage() {
    let copy = Copy::new("audit-older");
    copy.change(MANIFEST, |manifest| {
        manifest.as_object_mut().unwrap().remove("lineage_root");
    });
    let html = copy.read(HTML);
    let mark = html.find("<p class=\"prov-lineage\"").unwrap();
    let end = mark + html[mark..].find("</p>").unwrap() + 4;
    copy.write("older.html", &(html[..mark].to_string() + &html[end..]));
    std::fs::copy(copy.path(PDF), copy.path("older.pdf")).unwrap();
    for (out, file) in [(PDF, "older.pdf"), (HTML, "older.html")] {
        let inputs = copy.sql_text(&format!(
            "SELECT group_concat(e.label, '|') FROM edges e JOIN refs r ON r.action_hash = e.dst
             WHERE r.name = '{out}' AND e.kind = 'in'"
        ));
        let mut args = vec!["put", "-o", out, "-s", "older"];
        args.extend(inputs.split('|').flat_map(|input| ["-i", input]));
        args.extend(["--", "cat", file]);
        copy.run(PROGRAM, &args);
    }
    let place = Place {
        files: copy,
        is_crate: false,
    };
    place.agrees();
    let (_, _, said) = place.audit();
    assert!(said.contains("audit: lineage_root is missing"), "{said}");
}

/// A published result that the papers do not use counts too, with the steps
/// behind it: a crate has them, and a change in one is found.
#[test]
#[ignore = "needs a built project"]
fn a_result_the_papers_do_not_use() {
    let copy = Copy::new("audit-spare");
    let step = |name: &str, from: &str, key: &str| {
        format!(
            "\n[step.{name}]\nrun = [\"cat\", \"{from}\"]\ninputs = [\"{from}\"]\n\
             out = {{ path = \"build/{name}.txt\"{key} }}\n"
        )
    };
    let steps = copy.read("mpdf.toml")
        + &step("behind", "data/sample_readings.schema", "")
        + &step("spare", "build/behind.txt", ", key = \"spare\"");
    copy.write("mpdf.toml", &steps);
    copy.run(PROGRAM, &["crate", "dist/crate"]);
    let to = std::env::temp_dir().join(format!("mpdf-audit-{}-spare", std::process::id()));
    std::fs::rename(copy.path("dist/crate"), &to).unwrap();
    let project = Place {
        files: copy,
        is_crate: false,
    };
    let packed = Place {
        files: Copy(to),
        is_crate: true,
    };
    for place in [project, packed] {
        place.agrees();
        place.sql("UPDATE executions SET command = 'cat other' WHERE step = 'behind'");
        let (code, problems, said) = place.audit();
        let found = "the database and the text of step behind differ in their command";
        assert!(code == 1 && problems == [found], "{said}");
        // A forger who also makes the action hash again changes the root.
        let old = place.action("build/behind.txt");
        let text = std::fs::read_to_string(place.object(&old)).unwrap();
        let text = text.replace("arg=data/sample_readings.schema", "arg=other");
        place.replace(&old, text.as_bytes());
        let (code, problems, said) = place.audit();
        let found = "the manifest's lineage_root does not match the recorded steps";
        assert!(code == 1 && problems == [found], "{said}");
    }
}

/// A forger who also makes every hash again is not found: that takes a
/// signature. This test records the limit.
#[test]
#[ignore = "needs a built project"]
fn a_complete_forgery_passes() {
    let [project, _] = places("forgery");
    let data = project.files.read("data/sample_readings.csv");
    let mut lines: Vec<&str> = data.lines().collect();
    lines.swap(1, 2);
    project
        .files
        .write("data/sample_readings.csv", &(lines.join("\n") + "\n"));
    project.files.run(PROGRAM, &["build"]);
    project.agrees();
}

/// A crate made to do harm: nothing outside it is read, nothing is run, and
/// nothing reaches the terminal unchanged.
#[test]
#[ignore = "needs a built project"]
fn hostile_crates() {
    let [_, original] = places("hostile");
    let secret = std::env::temp_dir().join(format!("mpdf-audit-secret-{}", std::process::id()));
    std::fs::write(&secret, "secret").unwrap();
    let ran = std::env::temp_dir().join(format!("mpdf-audit-ran-{}", std::process::id()));

    // Paths that leave the folder are not opened: their files do not match,
    // so opening one would be reported.
    let place = original.again("paths");
    for (path, label) in [
        (secret.display().to_string(), "plots/fig1.gp"),
        ("../".repeat(9) + "etc/passwd", "plots/fig2.gp"),
    ] {
        place.sql(&format!(
            "UPDATE edges SET label = '{path}' WHERE label = '{label}'"
        ));
    }
    let (code, problems, said) = place.audit();
    assert!(
        code == 1 && !problems.iter().any(|p| p.contains("has changed")),
        "{said}"
    );

    // A link in place of a file.
    let place = original.again("link");
    let object = place.object(&place.current(STATS));
    let elsewhere = place.files.path("elsewhere");
    std::fs::rename(&object, &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &object).unwrap();
    let (code, _, said) = place.audit();
    assert!(
        code == 1 && said.contains("the stored copy of build/summary_stats.tsv is missing"),
        "{said}"
    );

    // Text for the shell, for SQL and for the terminal.
    for (i, text) in [
        format!("$(touch {0})`touch {0}`", ran.display()),
        format!("x'); .shell touch {}", ran.display()),
        format!("x\n.shell touch {0}\n!touch {0}\n", ran.display()),
        "\u{1b}]0;title\u{7}\u{1b}[2J\u{9b}31m\r".to_string(),
        "%s%n * ? [a-z]".to_string(),
    ]
    .iter()
    .enumerate()
    {
        let place = original.again(&format!("text-{i}"));
        let quoted = text.replace('\'', "''");
        for sql in [
            format!("UPDATE executions SET step = step || '{quoted}', command = '{quoted}'"),
            format!("UPDATE edges SET label = label || '{quoted}' WHERE label LIKE '%.gp'"),
            format!("UPDATE params SET value = '{quoted}'"),
            format!("UPDATE metrics SET value = '{quoted}'"),
        ] {
            place.sql(&sql);
        }
        place.forge(HTML, |t| t.replace(">14.79", &format!(">{text}7")));
        place.forge(MANIFEST, |t| {
            t.replace(
                "Mean of all",
                &text
                    .escape_default()
                    .to_string()
                    .replace("\\'", "'")
                    .replace("\\u{", "")
                    .replace('}', "")
                    .replace("\\n", " ")
                    .replace("\\r", " "),
            )
        });
        let (code, _, said) = place.audit();
        assert_eq!(code, 1, "{said}");
        assert!(
            !said.contains(|c: char| c.is_control() && c != '\n'),
            "{said:?}"
        );
        assert!(!ran.exists(), "{text}");
    }

    // A view in place of a table, and a file that is not a database.
    let place = original.again("view");
    place
        .db()
        .execute_batch("ALTER TABLE refs RENAME TO real; CREATE VIEW refs AS SELECT * FROM real")
        .unwrap();
    let (code, _, said) = place.audit();
    assert!(
        code == 2 && said.contains("not a provenance store"),
        "{said}"
    );
    let place = original.again("not-a-database");
    place.files.write("provenance.db", "hello");
    assert_eq!(place.audit().0, 2);

    // Hashes of the wrong length.
    let place = original.again("hash");
    place.sql("UPDATE edges SET src = X'2E2E' WHERE label = 'plots/fig1.gp'");
    let (code, _, said) = place.audit();
    assert!(
        code == 1 && said.contains("the hash recorded for plots/fig1.gp is malformed"),
        "{said}"
    );
    std::fs::remove_file(&secret).unwrap();
}

/// With only the programs it names, on a disk it cannot write to.
#[test]
#[ignore = "needs a built project"]
fn few_tools_and_a_read_only_crate() {
    let [_, place] = places("tools");
    let tools = place
        .files
        .path("../")
        .join(format!("mpdf-audit-tools-{}", std::process::id()));
    std::fs::create_dir_all(&tools).unwrap();
    for tool in ["sh", "awk", "sed", "grep", "sqlite3", "b3sum"] {
        let found = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|dir| dir.join(tool))
            .find(|file| file.is_file())
            .unwrap();
        std::os::unix::fs::symlink(found, tools.join(tool)).unwrap();
    }
    for file in ["", "cas", "provenance.db"] {
        let path = place.files.path(file);
        let mode = if path.is_dir() { 0o555 } else { 0o444 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    let output = Command::new(tools.join("sh"))
        .arg(project().join("bin/audit"))
        .arg(&place.files.0)
        .env_clear()
        .env("PATH", &tools)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout).into_owned()
        + &String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{said}");
    std::fs::remove_file(tools.join("b3sum")).unwrap();
    let output = Command::new(tools.join("sh"))
        .arg(project().join("bin/audit"))
        .arg(&place.files.0)
        .env_clear()
        .env("PATH", &tools)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("needs b3sum"));
    std::fs::set_permissions(&place.files.0, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(
        place.files.path("cas"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    std::fs::remove_dir_all(&tools).unwrap();
}

/// The verifier must stay independent, and short enough to read.
#[test]
fn it_is_independent() {
    let text = std::fs::read_to_string(project().join("bin/audit")).unwrap();
    for word in ["v_lineage", "v_roots", "v_upstream", "mpdf", "jq "] {
        assert!(!text.contains(word), "bin/audit uses {word}");
    }
    assert!(text.lines().count() <= 320);
}
