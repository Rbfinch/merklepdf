//! `mpdf reproduce`: whether every step gives the same bytes when it runs again.
//!
//! The build reuses results, so it does not notice a step that varies. Here
//! every step runs twice more on the inputs it has now, and what it makes is
//! compared with the stored result. The second time comes in a later second, so
//! that a date in a result shows. Nothing in the store changes.

use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use crate::config::Config;
use crate::findings;
use crate::gate::report::{self, Finding, Severity};
use crate::json;
use crate::manifest::save;
use crate::project::{CAS, DB, FINDINGS, Surroundings};
use crate::put::{self, Context, Failure, Request};
use crate::runner::{self, Build, Stop};
use crate::store::Store;

const REPORT: &str = "build/reproduce.json";
const USAGE: &str = "\
usage: mpdf reproduce [-j N] [STEP]...

Build the project, then run every step and the paper twice more without the
stored results, and compare the bytes. With STEP, only those steps are repeated;
the paper is typst:pdf and typst:html, the bibliography bib:references.

The report is build/reproduce.json. Nothing in the store changes.
";

/// What one round made: the hashes of a step's outputs, or `None` if it failed.
type Round = Vec<Option<Vec<String>>>;

/// Run from the command line. Returns the exit code.
pub fn main(args: &[String]) -> u8 {
    let mut jobs = None;
    let mut names = Vec::new();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.strip_prefix("-j") {
            Some(rest) => {
                let count = match rest {
                    "" => args.next().map(String::as_str).unwrap_or_default(),
                    rest => rest,
                };
                jobs = count.parse().ok().filter(|&n: &usize| n > 0);
                if jobs.is_none() {
                    eprint!("mpdf: -j needs a number from 1\n{USAGE}");
                    return 2;
                }
            }
            None if arg == "-h" || arg == "--help" => {
                print!("{USAGE}");
                return 0;
            }
            None if arg.starts_with('-') => {
                eprint!("mpdf: unknown option {arg}\n{USAGE}");
                return 2;
            }
            None => names.push(arg.clone()),
        }
    }
    let done = runner::build_all(jobs).and_then(|code| match code {
        0 => repeat(&names, jobs.unwrap_or_else(runner::processors)),
        code => {
            eprintln!("reproduce: the build failed, so there is nothing to compare");
            Ok(code)
        }
    });
    done.unwrap_or_else(|message| {
        eprint!("mpdf: {message}\n{USAGE}");
        2
    })
}

/// Repeat the steps and report. An error is a mistake in the command.
fn repeat(names: &[String], jobs: usize) -> Result<u8, String> {
    let failed = |message: String| {
        eprintln!("reproduce: error: {message}");
        Ok(1)
    };
    // The build found no mistake in either.
    let (Ok(_lock), Ok(config)) = (runner::lock(), Config::load()) else {
        return failed("the project changed after the build; try again".into());
    };
    let Ok(surroundings) = Surroundings::look(&config.tools) else {
        return failed("a tool is gone since the build; try again".into());
    };
    // Nothing is added to the build's log.
    let Ok(log) = fs::File::open(runner::LOG) else {
        return failed("the log of the build is gone; try again".into());
    };
    let ready = Build::new(&config, &surroundings, false, jobs, log);
    let build = match ready {
        Ok(build) => build,
        Err(Stop::Usage(message) | Stop::Failed(message)) => return failed(message),
    };
    let mut requests = match build.requests() {
        Ok(requests) => requests,
        Err(_) => return failed("the project changed after the build; try again".into()),
    };
    for name in names {
        if !requests.iter().any(|request| request.step == *name) {
            let known: Vec<&str> = requests.iter().map(|r| r.step.as_str()).collect();
            return Err(format!("no step \"{name}\"; known: {}", known.join(", ")));
        }
    }
    requests.retain(|request| names.is_empty() || names.contains(&request.step));

    for file in fs::read_dir(FINDINGS).into_iter().flatten().flatten() {
        let _ = fs::remove_file(file.path());
    }
    let environment = build.step_environment();
    let first = round(&requests, &environment, jobs);
    std::thread::sleep(Duration::from_millis(1100));
    let second = round(&requests, &environment, jobs);

    let store = match Store::open_at(Path::new(DB), Path::new(CAS)) {
        Ok(store) => store,
        Err(message) => return failed(message),
    };
    // Steps that failed left their own findings, both times the same.
    let mut findings: Vec<Finding> = Vec::new();
    for (_, finding) in report::left_by_build(Path::new(FINDINGS)) {
        if !findings.iter().any(|f| f.key == finding.key) {
            findings.push(finding);
        }
    }
    let mut steps = Vec::new();
    for (request, (first, second)) in requests.iter().zip(first.iter().zip(&second)) {
        let (Some(first), Some(second)) = (first, second) else {
            steps.push(json!({"step": request.step, "ok": false}));
            continue;
        };
        let (outputs, found) = match compare(&store, request, first, second) {
            Ok(compared) => compared,
            Err(message) => return failed(message),
        };
        steps.push(json!({"step": request.step, "ok": found.is_empty(), "outputs": outputs}));
        findings.extend(found);
    }
    for finding in &findings {
        eprintln!("reproduce: FAIL: {}", finding.message);
        if !finding.hint.is_empty() {
            eprintln!("reproduce:   {}", finding.hint);
        }
    }
    let ok = steps.iter().all(|step| step["ok"] == true);
    let fields = findings.iter().map(|f| report::fields(Severity::Error, f));
    let text = json::pretty(&json!({
        "schema": "merklepdf/reproduce-v1", "ok": ok, "steps": steps,
        "findings": fields.collect::<Vec<Value>>(),
    }));
    if let Err(e) = save(REPORT.as_ref(), &text) {
        return failed(format!("could not write {REPORT}: {e}"));
    }
    let bad = steps.iter().filter(|step| step["ok"] != true).count();
    if ok {
        println!(
            "reproduce: OK: {} step(s) ran twice more and gave the stored bytes",
            steps.len()
        );
    } else {
        eprintln!(
            "reproduce: {bad} of {} step(s) failed; see {REPORT}",
            steps.len()
        );
    }
    Ok(u8::from(!ok))
}

/// Run all requests once, several at a time.
fn round(requests: &[Request], environment: &[(&str, &Path)], jobs: usize) -> Round {
    let results = Mutex::new(vec![None; requests.len()]);
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..jobs.min(requests.len()) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(request) = requests.get(i) else {
                        break;
                    };
                    let mut said = Vec::new();
                    let made = Store::open_at(Path::new(DB), Path::new(CAS))
                        .map_err(Failure::Error)
                        .and_then(|store| {
                            let mut context = Context {
                                environment,
                                findings: Some(FINDINGS.into()),
                                out: &mut said,
                            };
                            put::trial(&store, request, &mut context)
                        });
                    if let Err(Failure::Error(message) | Failure::Usage(message)) = &made {
                        let message = format!("step {}: {message}", request.step);
                        let finding = findings::Finding {
                            check: "build",
                            key: &request.step,
                            message: &message,
                            ..Default::default()
                        };
                        findings::report(Some(FINDINGS.as_ref()), "put", &finding);
                    }
                    let mut results = results.lock().unwrap_or_else(|e| e.into_inner());
                    results[i] = made.ok();
                }
            });
        }
    });
    results.into_inner().unwrap_or_else(|e| e.into_inner())
}

/// Compare what a step made with the stored result.
fn compare(
    store: &Store,
    request: &Request,
    first: &[String],
    second: &[String],
) -> Result<(Vec<Value>, Vec<Finding>), String> {
    let (mut outputs, mut findings) = (Vec::new(), Vec::new());
    for (output, (first, second)) in request.outputs.iter().zip(first.iter().zip(second)) {
        let path = &output.path;
        let stored = store.current(path)?.unwrap_or_default();
        outputs.push(json!({
            "path": path, "stored": stored, "first": first, "second": second,
        }));
        let step = &request.step;
        let short = |hash: &str| hash.get(..12).unwrap_or(hash).to_string();
        if first != second {
            let message = format!("step {step} varies: {path} is different every time it runs");
            let finding = Finding::new("reproduce", step, message);
            let hint = "make the step give the same bytes every time: no dates, a fixed seed, \
                        sorted output";
            findings.push(finding.values(&short(first), &short(second)).hint(hint));
        } else if *first != stored {
            let message = format!("step {step} does not make its stored result again: {path}");
            let finding = Finding::new("reproduce", step, message);
            let hint = "it may vary from time to time, or have read a file that it does not \
                        declare. Correct the step: that also makes the build run it again";
            findings.push(finding.values(&short(&stored), &short(first)).hint(hint));
        }
    }
    Ok((outputs, findings))
}
