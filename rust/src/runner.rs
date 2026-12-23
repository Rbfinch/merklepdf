//! Builds and verifies a project described by `mpdf.toml`.
//!
//! What runs is decided by content, never by file times: each step's action
//! hash is computed every time, and a stored result is reused. Data contracts
//! and known-answer tests make no result to reuse, so a stamp records what each
//! last succeeded on.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Instant;

use crate::action::Output;
use crate::bibliography;
use crate::config::{BIBLIOGRAPHY, Config, FILE, MANIFEST, Paper, Problem, Step};
use crate::contract;
use crate::crate_;
use crate::findings::{self, Finding};
use crate::gate::evaluation::Evaluation;
use crate::gate::{self, Facts, Settings};
use crate::json;
use crate::known;
use crate::manifest::{self, save};
use crate::project::{CAS, DB, FINDINGS, Surroundings, report, typst_options};
use crate::put::{self, Context, Failure, Isolation, Outcome, Request};
use crate::references::snapshot_of;
use crate::review::{self, REVIEW, Record};
use crate::signatures::Signatures;
use crate::store::Store;

pub(crate) const LOG: &str = "build/build.log";
const STAMPS: &str = "build/.runner";
const FACTS: &str = "build/facts.json";
pub(crate) const KAT: &str = "build/kat.json";
const REPORT: &str = "build/verify.json";
/// Folders of a project, besides those that mpdf.toml names.
const FOLDERS: [&str; 5] = ["bin", "data", "queries", "plots", "analysis"];

pub const USAGE: &str = "\
usage: mpdf init FOLDER                   start a new paper in FOLDER
       mpdf build [OPTION]... [PATH]...   make everything, or only PATH and what it needs
       mpdf verify [OPTION]...            build, run the known-answer tests and the full gate
       mpdf watch [OPTION]...             show a draft of the paper and check it after every
                                          save (see mpdf watch -h)
       mpdf accept [OPTION]...            verify, then record what the paper now shows as its lock
       mpdf review [--all]                verify, then list what only the author can judge:
                                          what is new since the paper was signed, or --all
       mpdf sign --key FILE               review the paper, then sign it with your SSH key
                                          (see mpdf sign -h)
       mpdf list steps|published|metrics  show what mpdf.toml describes
       mpdf reproduce [STEP]...           build, then run every step twice more and compare
                                          the bytes
       mpdf references [--refresh]        ask the DOI registry about new references, or
                                          with --refresh about all (needs network access)
       mpdf crate [OPTION]... [FOLDER]    build, then package the paper with its lineage
                                          as an RO-Crate (default: dist/crate)

Run from the project's root, where mpdf.toml is.

  -j N               run N steps at once (default: the number of CPUs)
  --data [KEY=]FILE  use FILE for the dataset KEY (default: the first one)
  --claim-marks      put a tick after each claim in the paper
  --all              review: list everything, not only what is new
  --signed           verify: fail unless every listed author has signed the paper
  --no-build         crate: package what is there
  --version          show the version
";

#[derive(Debug, Default)]
struct Options {
    jobs: Option<usize>,
    data: Vec<String>,
    claim_marks: bool,
    no_build: bool,
    all: bool,
    signed: bool,
    /// The ID of the author who is about to sign.
    signer: Option<String>,
    words: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = |name: &str| match arg.strip_prefix(name) {
                Some("") => args.next().cloned().ok_or(format!("{name} needs a value")),
                Some(rest) => Ok(rest.trim_start_matches('=').to_string()),
                None => unreachable!("only called for this option"),
            };
            match arg.as_str() {
                "--claim-marks" => options.claim_marks = true,
                "--all" => options.all = true,
                "--signed" => options.signed = true,
                "--no-build" => options.no_build = true,
                a if a == "--data" || a.starts_with("--data=") => {
                    options.data.push(value("--data")?);
                }
                a if a.starts_with("-j") => {
                    let jobs = value("-j")?.parse().ok().filter(|&n| n > 0);
                    options.jobs = Some(jobs.ok_or("-j needs a number from 1")?);
                }
                a if a.starts_with('-') => return Err(format!("unknown option {a}")),
                _ => options.words.push(arg.clone()),
            }
        }
        Ok(options)
    }
}

/// Run `build`, `verify`, `accept`, `review`, `list` or `crate`. Returns the exit code.
pub fn main(command: &str, args: &[String]) -> u8 {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return 0;
    }
    let result = Options::parse(args).and_then(|options| match command {
        "list" => list(&options),
        _ if options.no_build && command != "crate" => Err("--no-build is for crate".into()),
        _ if options.all && command != "review" => Err("--all is for review".into()),
        _ if options.signed && command != "verify" => Err("--signed is for verify".into()),
        "crate" => package(&options),
        "verify" | "accept" | "review" if !options.words.is_empty() => {
            Err(format!("{command} takes no PATH"))
        }
        "verify" => start(Goal::Verify, &options, None),
        "accept" => start(Goal::Accept, &options, None),
        "review" => start(Goal::Review, &options, None),
        _ => start(Goal::Build, &options, None),
    });
    result.unwrap_or_else(|message| {
        eprint!("mpdf: {message}\n{USAGE}");
        2
    })
}

/// Build everything, as `mpdf build` does. Returns the exit code.
pub(crate) fn build_all(jobs: Option<usize>) -> Result<u8, String> {
    let options = Options {
        jobs,
        ..Options::default()
    };
    start(Goal::Build, &options, None)
}

/// Verify the paper and show its author what to judge. Returns whether it is ready
/// to be signed; then `build/review.txt` holds what was shown.
pub(crate) fn review_to_sign(jobs: Option<usize>, signer: &str) -> Result<bool, String> {
    let options = Options {
        jobs,
        signer: Some(signer.into()),
        ..Options::default()
    };
    let code = start(Goal::Review, &options, None)?;
    Ok(code == 0 && Path::new(REVIEW).is_file())
}

/// Verify the paper after it was signed.
pub(crate) fn verify_again(jobs: Option<usize>) -> Result<bool, String> {
    let options = Options {
        jobs,
        ..Options::default()
    };
    start(Goal::Verify, &options, None).map(|code| code == 0)
}

/// The paper's results lock and the root of its present results.
pub(crate) fn lock_and_root(document: &str) -> Result<(PathBuf, String), String> {
    let settings = settings(document, Vec::new())?;
    Ok((settings.lock_file, gate::dag_root(MANIFEST.as_ref())))
}

fn show(problems: &[Problem]) {
    for problem in problems {
        eprintln!("{FILE}:{}: {}", problem.line, problem.message);
    }
}

fn list(options: &Options) -> Result<u8, String> {
    let config = match Config::load() {
        Ok(config) => config,
        Err(problems) => {
            show(&problems);
            return Ok(1);
        }
    };
    let words: Vec<&str> = options.words.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["steps"] => config.steps.iter().for_each(|s| println!("{}", s.name)),
        ["metrics"] => config.metrics().iter().for_each(|path| println!("{path}")),
        ["published"] => {
            config
                .published()
                .iter()
                .for_each(|output| println!("{}", output.path));
            if config.paper.references.is_some() {
                println!("{BIBLIOGRAPHY}");
            }
        }
        _ => return Err("list steps, published or metrics".into()),
    }
    Ok(0)
}

/// Build, then write the RO-Crate.
fn package(options: &Options) -> Result<u8, String> {
    let destination = match options.words.as_slice() {
        [] => "dist/crate",
        [destination] => destination,
        _ => return Err("crate takes one FOLDER".into()),
    };
    let (mut db, mut cas) = (PathBuf::from(DB), PathBuf::from(CAS));
    if options.no_build {
        (db, cas) = (put::place("MPDF_DB", DB), put::place("MPDF_CAS", CAS));
    } else {
        let build = Options {
            jobs: options.jobs,
            data: options.data.clone(),
            claim_marks: options.claim_marks,
            ..Options::default()
        };
        let code = start(Goal::Build, &build, None)?;
        if code != 0 {
            return Ok(code);
        }
    }
    // The folders with the project's sources. The Makefile lists its own.
    let folders: Vec<String> = match std::env::var("CRATE_DIRS") {
        Ok(listed) if !listed.trim().is_empty() => {
            listed.split_whitespace().map(String::from).collect()
        }
        _ => {
            let mut folders: BTreeSet<String> = FOLDERS.map(String::from).into();
            folders.extend(["kat", "manuscript"].map(String::from));
            if let Ok(config) = Config::load() {
                folders.extend(named(&config));
            }
            folders.into_iter().collect()
        }
    };
    Ok(crate_::main(destination, &folders, &db, &cas))
}

/// The first part of every path that mpdf.toml names, other than results.
fn named(config: &Config) -> BTreeSet<String> {
    let paper = &config.paper;
    let steps = config.steps.iter().flat_map(Step::reads);
    steps
        .filter(|path| !path.starts_with("build/"))
        .chain([&paper.source])
        .chain(&paper.inputs)
        .chain(&paper.references)
        .chain(&paper.authors)
        .filter_map(|path| path.split('/').next())
        .map(String::from)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Goal {
    Build,
    Verify,
    /// Verify, and make what the paper shows its results lock.
    Accept,
    /// Verify, and list what only the author can judge.
    Review,
    /// Everything but the paper: what a draft shows (see `watch`).
    Draft,
}

impl Goal {
    fn checks(self) -> bool {
        matches!(self, Self::Verify | Self::Accept | Self::Review)
    }
}

/// Bring the results up to date for a draft, without making the paper. What
/// the build found and said is left in `kept`, where later builds do not
/// change it. Returns whether everything succeeded.
pub fn refresh(data: &[String], jobs: Option<usize>, kept: &Kept) -> Result<bool, String> {
    let options = Options {
        jobs,
        data: data.to_vec(),
        ..Options::default()
    };
    start(Goal::Draft, &options, Some(kept)).map(|code| code == 0)
}

/// Where a draft keeps what its last build found and said.
pub struct Kept {
    pub findings: PathBuf,
    pub log: PathBuf,
}

impl Kept {
    /// Copy both. The caller holds the lock on `build/`.
    fn keep(&self) -> std::io::Result<()> {
        fs::create_dir_all(&self.findings)?;
        for file in fs::read_dir(&self.findings)?.flatten() {
            fs::remove_file(file.path())?;
        }
        for file in fs::read_dir(FINDINGS).into_iter().flatten().flatten() {
            fs::copy(file.path(), self.findings.join(file.file_name()))?;
        }
        fs::copy(LOG, &self.log).map(|_| ())
    }
}

/// Build, and unless that is the goal also check. An error is a mistake in the
/// command.
fn start(goal: Goal, options: &Options, kept: Option<&Kept>) -> Result<u8, String> {
    let begin = Instant::now();
    let verify = goal.checks();
    if !Path::new(FILE).is_file() {
        return Err(format!(
            "there is no {FILE} here; run this from the project's root"
        ));
    }
    let failed = |message: String| {
        eprintln!("mpdf: error: {message}");
        Ok(1)
    };
    let _lock = match lock() {
        Ok(lock) => lock,
        Err(e) => return failed(format!("could not lock build/: {e}")),
    };
    // Both belong to the last run.
    for file in fs::read_dir(FINDINGS).into_iter().flatten().flatten() {
        let _ = fs::remove_file(file.path());
    }
    if verify {
        for suffix in ["", ".err", ".rc"] {
            let _ = fs::remove_file(format!("{FACTS}{suffix}"));
        }
    }
    let log = match File::create(LOG) {
        Ok(log) => log,
        Err(e) => return failed(format!("could not write {LOG}: {e}")),
    };

    let mut wrong = None;
    let ready = Config::load().and_then(|mut config| {
        for change in &options.data {
            if let Err(message) = config.replace_data(change) {
                wrong = Some(message);
                return Err(Vec::new());
            }
        }
        let surroundings = Surroundings::look(&config.tools)?;
        Ok((config, surroundings))
    });
    if let Some(message) = wrong {
        return Err(message);
    }
    let (built, paper, not_isolated, surroundings) = match ready {
        Ok((config, surroundings)) => {
            let jobs = options.jobs.unwrap_or_else(processors);
            let build = Build::new(&config, &surroundings, options.claim_marks, jobs, log);
            let built = match build.and_then(|b| b.run(goal, &options.words, begin)) {
                Ok(built) => built,
                Err(Stop::Usage(message)) => return Err(message),
                Err(Stop::Failed(message)) => {
                    let finding = Finding {
                        check: "build",
                        message: &message,
                        ..Default::default()
                    };
                    findings::report(Some(Path::new(FINDINGS)), "runner", &finding);
                    let _ = failed(message);
                    false
                }
            };
            let open = config.steps.iter().filter(|step| !step.isolate);
            let open = open.map(|step| step.name.clone()).collect();
            (built, config.paper, open, Some(surroundings))
        }
        Err(problems) => {
            let text = report(&problems);
            eprint!("{text}");
            let _ = (&log).write_all(text.as_bytes());
            eprintln!(
                "mpdf: {} problem(s) in {FILE}; nothing was run",
                problems.len()
            );
            let paper = Paper {
                source: "manuscript/paper.typ".into(),
                ..Paper::default()
            };
            (false, paper, Vec::new(), None)
        }
    };
    if let Some(kept) = kept
        && let Err(e) = kept.keep()
    {
        return failed(format!("could not keep the build's findings: {e}"));
    }
    if !verify {
        return Ok(u8::from(!built));
    }
    let environment = surroundings.map(|s| s.environment).unwrap_or_default();
    let made = Made {
        paper,
        all: options.all,
        signed: options.signed,
        signer: options.signer.clone(),
        claim_marks: options.claim_marks,
        not_isolated,
    };
    match gate(built, made, environment, goal) {
        Ok(passed) => Ok(u8::from(!(built && passed))),
        Err(message) => failed(message),
    }
}

/// Only one run at a time may change `build/`.
pub(crate) fn lock() -> std::io::Result<File> {
    fs::create_dir_all("build")?;
    let file = File::create("build/.lock")?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            eprintln!("mpdf: waiting for another build in this project to finish");
            file.lock()?;
        }
        Err(TryLockError::Error(e)) => return Err(e),
    }
    Ok(file)
}

/// The gate's settings for a project that this program built.
pub(crate) fn settings(
    document: &str,
    environment: Vec<(&'static str, PathBuf)>,
) -> Result<Settings, String> {
    let mut settings = Settings::from_environment(document)?;
    // What the build used, whatever the environment says.
    (settings.db, settings.cas) = (DB.into(), CAS.into());
    settings.manifest = MANIFEST.into();
    settings.environment = environment;
    settings.project = true;
    if std::env::var_os("MPDF_LOCK").is_none_or(|v| v.is_empty()) {
        settings.lock = "require".into();
    }
    Ok(settings)
}

/// What the gate needs to know about how a paper was made.
struct Made {
    paper: Paper,
    /// Review everything, not only what is new.
    all: bool,
    signed: bool,
    signer: Option<String>,
    claim_marks: bool,
    not_isolated: Vec<String>,
}

/// The full gate. It writes `build/verify.json`, also when the build failed.
fn gate(
    built: bool,
    made: Made,
    environment: Vec<(&'static str, PathBuf)>,
    goal: Goal,
) -> Result<bool, String> {
    let mut settings = settings(&made.paper.source, environment)?;
    settings.findings = Some(FINDINGS.into());
    settings.claim_marks = made.claim_marks;
    settings.not_isolated = made.not_isolated;
    settings.review = goal == Goal::Review;
    settings.signed = made.signed;
    if built {
        settings.look_at_signatures(&made.paper);
    }
    if goal == Goal::Accept {
        settings.lock = "update".into();
    }
    if !built {
        eprintln!("verify: the build failed; writing its findings to {REPORT}");
        settings.build_log = Some(LOG.into());
    }
    let saved = Path::new(&format!("{FACTS}.rc")).is_file();
    let facts = if saved {
        Facts::Saved(FACTS.into())
    } else {
        Facts::Evaluate
    };
    let verdict = gate::run(&settings, facts, &mut std::io::stderr());
    if let Some(line) = verdict.summary.as_ref().filter(|_| verdict.ok) {
        println!("{line}");
    }
    save(REPORT.as_ref(), &json::pretty(&verdict.report))
        .map_err(|e| format!("could not write {REPORT}: {e}"))?;
    if goal == Goal::Review {
        let Some(found) = &verdict.review else {
            eprintln!("review: fix the problems above first; there is nothing to review yet");
            return Ok(false);
        };
        let root = gate::dag_root(MANIFEST.as_ref());
        let record = Record::make(&made.paper, &settings.lock_file, &root, found)?;
        let signed = review::record_file(&made.paper.source);
        let signed = fs::read_to_string(signed).ok();
        // Anyone can write a record. Only a signature shows that an author read it.
        let signatures = settings.signatures.as_ref().ok().and_then(Option::as_ref);
        let signed = signed.filter(|_| signatures.is_none_or(|s| !s.good.is_empty()));
        let signed = signed.and_then(|text| Record::parse(&text));
        // What a co-author has read is new to an author who signs for the first time.
        let has_signed = |id: &String| {
            signatures.is_some_and(|s| s.good.iter().any(|good| good.author.id == *id))
        };
        let all = made.all || made.signer.as_ref().is_some_and(|id| !has_signed(id));
        let document = &made.paper.source;
        print!(
            "\n{}",
            review::show(document, found, &record, signed.as_ref(), all)
        );
        if !verdict.ok {
            let _ = fs::remove_file(REVIEW);
            println!(
                "\nThe results are not accepted yet: see the changes above. When you agree \
                 with both, run mpdf accept."
            );
            return Ok(true);
        }
        save(REVIEW.as_ref(), &record.text())
            .map_err(|e| format!("could not write {REVIEW}: {e}"))?;
    }
    Ok(verdict.ok)
}

pub(crate) enum Stop {
    /// The command was wrong.
    Usage(String),
    /// The build could not go on.
    Failed(String),
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

/// One piece of work.
enum Work<'a> {
    /// Check a dataset's contract, then register it.
    Dataset(usize),
    Step(&'a Step),
    Bibliography(&'a str),
    Manifest,
    /// Compile the paper to `pdf` or `html`.
    Paper(&'static str),
    KnownAnswers,
    /// Evaluate the document for the gate.
    Facts,
}

struct Job<'a> {
    name: String,
    work: Work<'a>,
    makes: Vec<String>,
    /// Indexes of the jobs whose outputs it reads.
    needs: Vec<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Waiting,
    Running,
    Done(Outcome),
    Failed,
    /// Something it needs failed.
    Skipped,
}

pub(crate) struct Build<'a> {
    config: &'a Config,
    surroundings: &'a Surroundings,
    claim_marks: bool,
    /// The checks that are relaxed, as the paper shows them.
    relaxed: String,
    /// The state of the signatures, once the results are there.
    signed: OnceLock<Result<String, String>>,
    workers: usize,
    log: Mutex<File>,
    stamps: Mutex<BTreeMap<String, String>>,
}

type Done = Result<Outcome, Failure>;

impl<'a> Build<'a> {
    pub(crate) fn new(
        config: &'a Config,
        surroundings: &'a Surroundings,
        claim_marks: bool,
        workers: usize,
        log: File,
    ) -> Result<Self, Stop> {
        // Create or update the store before the workers share it.
        Store::open_or_create(Path::new(DB), Path::new(CAS))?;
        let stamps = fs::read_to_string(STAMPS).unwrap_or_default();
        let stamps = stamps.lines().filter_map(|line| line.split_once('\t'));
        let stamps = stamps
            .map(|(name, stamp)| (name.into(), stamp.into()))
            .collect();
        Ok(Self {
            config,
            surroundings,
            claim_marks,
            // The gate says what is wrong with a setting that is not one.
            relaxed: settings(&config.paper.source, Vec::new())
                .map_or(String::new(), |settings| settings.relaxed_text()),
            signed: OnceLock::new(),
            workers,
            log: Mutex::new(log),
            stamps: Mutex::new(stamps),
        })
    }

    fn jobs(&self, goal: Goal) -> Vec<Job<'a>> {
        let config = self.config;
        let mut jobs = Vec::new();
        let mut add = |name: &str, work, makes: Vec<String>, reads: Vec<String>| {
            jobs.push((
                Job {
                    name: name.into(),
                    work,
                    makes,
                    needs: Vec::new(),
                },
                reads,
            ));
        };
        // The longest one that needs nothing else goes first.
        if goal != Goal::Build && !known_answers().is_empty() {
            add(
                "known-answer tests",
                Work::KnownAnswers,
                vec![KAT.into()],
                vec![],
            );
        }
        for (i, dataset) in config.datasets.iter().enumerate() {
            let name = format!("dataset:{}", dataset.out.key.as_deref().unwrap_or_default());
            add(
                &name,
                Work::Dataset(i),
                vec![dataset.out.path.clone()],
                vec![],
            );
        }
        for step in &config.steps {
            let makes = step.outputs.iter().map(|o| o.path.clone()).collect();
            add(
                &step.name,
                Work::Step(step),
                makes,
                step.reads().cloned().collect(),
            );
        }
        if let Some(list) = &config.paper.references {
            add(
                "bib:references",
                Work::Bibliography(list),
                vec![BIBLIOGRAPHY.into()],
                vec![],
            );
        }
        // Lineage comes from every step, published or not.
        let all = jobs_outputs(config);
        add("manifest", Work::Manifest, vec![MANIFEST.into()], all);
        let formats: &[&'static str] = match goal {
            Goal::Draft => &[],
            _ => &["pdf", "html"],
        };
        for &format in formats {
            let makes = vec![config.paper.output(format)];
            add(
                &format!("typst:{format}"),
                Work::Paper(format),
                makes,
                vec![MANIFEST.into()],
            );
        }
        if goal.checks() {
            add(
                "document facts",
                Work::Facts,
                vec![FACTS.into()],
                vec![MANIFEST.into()],
            );
        }

        let makers: BTreeMap<String, usize> = jobs
            .iter()
            .enumerate()
            .flat_map(|(i, (job, _))| job.makes.iter().map(move |path| (path.clone(), i)))
            .collect();
        jobs.into_iter()
            .map(|(mut job, reads)| {
                let needs: BTreeSet<usize> = reads
                    .iter()
                    .filter_map(|path| makers.get(path).copied())
                    .collect();
                job.needs = needs.into_iter().collect();
                job
            })
            .collect()
    }

    /// Do the work. Returns whether all of it succeeded.
    fn run(&self, goal: Goal, targets: &[String], begin: Instant) -> Result<bool, Stop> {
        let jobs = self.jobs(goal);
        let wanted = wanted(&jobs, targets)?;
        let states: Vec<State> = vec![State::Waiting; jobs.len()];
        let states = Mutex::new(states);
        let changed = Condvar::new();
        std::thread::scope(|scope| {
            for _ in 0..self.workers.min(wanted.len()) {
                scope.spawn(|| {
                    let mut store = None;
                    while let Some(i) = next(&jobs, &wanted, &states, &changed) {
                        let state = self.attempt(&jobs[i], &mut store);
                        lock_states(&states)[i] = state;
                        changed.notify_all();
                    }
                });
            }
        });
        let states = lock_states(&states);
        Ok(self.summary(&jobs, &wanted, &states, begin))
    }

    /// Do one job and show what it said, in one piece.
    fn attempt(&self, job: &Job, store: &mut Option<Store>) -> State {
        let mut said = Vec::new();
        // A bug in one job must not leave the others waiting for it.
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if store.is_none() {
                *store = Some(Store::open_or_create(Path::new(DB), Path::new(CAS))?);
            }
            let store = store.as_mut().expect("opened above");
            self.perform(&job.work, store, &mut said)
        }));
        let result = result.unwrap_or_else(|_| Err(Failure::Error("internal error".into())));
        if let Err(Failure::Error(message) | Failure::Usage(message)) = &result {
            let _ = writeln!(said, "mpdf: error: {}: {message}", job.name);
            let message = format!("{}: {message}", job.name);
            let finding = Finding {
                check: "build",
                message: &message,
                ..Default::default()
            };
            findings::report(Some(Path::new(FINDINGS)), "runner", &finding);
        }
        let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        let _ = log.write_all(&said);
        if result != Ok(Outcome::Cached) {
            let _ = std::io::stderr().write_all(&said);
        }
        match result {
            Ok(outcome) => State::Done(outcome),
            Err(_) => State::Failed,
        }
    }

    fn perform(&self, work: &Work, store: &mut Store, out: &mut Vec<u8>) -> Done {
        match work {
            Work::Dataset(i) => self.dataset(*i, store, out),
            Work::Step(step) => self.put(&self.step(step), store, out),
            Work::Bibliography(list) => self.put(&self.bibliography(list)?, store, out),
            Work::Manifest => self.manifest(store, out),
            Work::Paper(format) => self.put(&self.paper(format)?, store, out),
            Work::KnownAnswers => self.known_answers(store, out),
            Work::Facts => {
                let source = &self.config.paper.source;
                let facts =
                    Evaluation::run(".", source, &self.typst_options()?, &self.environment());
                let saved = facts.save(FACTS.as_ref());
                saved.map_err(|e| Failure::Error(format!("could not write {FACTS}: {e}")))?;
                Ok(Outcome::Ran)
            }
        }
    }

    fn put(&self, request: &Request, store: &mut Store, out: &mut Vec<u8>) -> Done {
        let environment = self.environment();
        let findings = Some(PathBuf::from(FINDINGS));
        put::put(
            store,
            request,
            &mut Context {
                environment: &environment,
                findings,
                out,
            },
        )
    }

    fn environment(&self) -> Vec<(&str, &Path)> {
        self.surroundings
            .environment
            .iter()
            .map(|(k, v)| (*k, v.as_path()))
            .collect()
    }

    /// Only for jobs that come after the manifest: the signatures cover the results.
    fn typst_options(&self) -> Result<Vec<String>, Failure> {
        let signed = self.signed.get_or_init(|| {
            let paper = &self.config.paper;
            let (lock, root) = lock_and_root(&paper.source)?;
            let found = Signatures::look(paper, &lock, &root)?;
            Ok(found.map_or(String::new(), |found| found.input()))
        });
        let signed = signed.as_ref().map_err(|e| Failure::Error(e.clone()))?;
        Ok(typst_options(
            self.surroundings.font_dir.as_deref(),
            self.claim_marks,
            &self.relaxed,
            signed,
        ))
    }

    fn dataset(&self, i: usize, store: &mut Store, out: &mut Vec<u8>) -> Done {
        let dataset = &self.config.datasets[i];
        let mut checked = Outcome::Cached;
        if let Some(schema) = &dataset.schema {
            let mut stamp = Stamp::new(store).files([schema.as_str(), &dataset.file])?;
            stamp.words(&[this_program()?]);
            let stamp = stamp.finish();
            let name = format!("contract {}", dataset.out.path);
            if !self.stamped(&name, &stamp) {
                let findings = Some(Path::new(FINDINGS));
                // It has said what is wrong, and left findings.
                contract::check(schema, &dataset.file, findings, out)
                    .map_err(|contract::Reported| Failure::Step(1))?;
                self.stamp(&name, stamp);
                checked = Outcome::Ran;
            }
        }
        let registered = if dataset.sort_rows {
            put::register_sorted(store, &dataset.out, &dataset.file, out)?
        } else {
            let request = Request {
                outputs: vec![copy(&dataset.out)],
                register: true,
                args: vec![dataset.file.clone()],
                ..Request::default()
            };
            self.put(&request, store, out)?
        };
        Ok(if registered == Outcome::Ran {
            registered
        } else {
            checked
        })
    }

    /// Every step, the bibliography and the paper, as the build runs them.
    pub(crate) fn requests(&self) -> Result<Vec<Request>, Failure> {
        let steps = self.config.steps.iter().map(|step| self.step(step));
        let mut all: Vec<Request> = steps.collect();
        if let Some(list) = &self.config.paper.references {
            all.push(self.bibliography(list)?);
        }
        for format in ["pdf", "html"] {
            all.push(self.paper(format)?);
        }
        Ok(all)
    }

    /// The variables for the steps.
    pub(crate) fn step_environment(&self) -> Vec<(&str, &Path)> {
        self.environment()
    }

    fn step(&self, step: &Step) -> Request {
        let version = |tool: &String| {
            let all = self.config.tools.iter().zip(&self.surroundings.tools);
            all.filter(|(t, _)| t.name == *tool)
                .map(|(_, version)| version.clone())
                .next()
        };
        Request {
            outputs: step.outputs.iter().map(copy).collect(),
            step: step.name.clone(),
            inputs: step.inputs.clone(),
            stdin: step.stdin.clone(),
            params: step
                .tools
                .iter()
                .filter_map(version)
                .chain(step.params.clone())
                .collect(),
            register: false,
            args: step.run.clone(),
            isolation: step.isolate.then(|| Isolation {
                owner: match step.name.contains([':', '.', ' ']) {
                    true => format!("[step.\"{}\"]", step.name),
                    false => format!("[step.{}]", step.name),
                },
                ..Isolation::default()
            }),
        }
    }

    fn bibliography(&self, list: &str) -> Result<Request, Failure> {
        let snapshot = snapshot_of(list);
        if !Path::new(&snapshot).is_file() {
            return Err(Failure::Error(format!(
                "{snapshot} is missing; run 'mpdf references' (needs access to doi.org)"
            )));
        }
        Ok(Request {
            outputs: vec![Output {
                path: BIBLIOGRAPHY.into(),
                key: Some("references".into()),
                media_type: "application/yaml".into(),
            }],
            step: "bib:references".into(),
            inputs: bibliography_reads(list).into(),
            params: vec![bibliography::FORMAT.into()],
            args: ["mpdf", "bibliography", list, &snapshot]
                .map(String::from)
                .into(),
            isolation: Some(Isolation::default()),
            ..Request::default()
        })
    }

    /// The working paths in the manifest.
    fn published(&self) -> Vec<&str> {
        let paths = self.config.published().into_iter().map(|o| o.path.as_str());
        paths
            .chain(self.config.paper.references.iter().map(|_| BIBLIOGRAPHY))
            .collect()
    }

    fn manifest(&self, store: &mut Store, out: &mut Vec<u8>) -> Done {
        let owned = |path: &str| path.to_string();
        let request = manifest::Request {
            out: MANIFEST.into(),
            published: self.published().into_iter().map(owned).collect(),
            metrics: self
                .config
                .metrics()
                .iter()
                .map(|path| owned(path))
                .collect(),
        };
        let mut said = Vec::new();
        let made = manifest::publish(store, &request, Some(FINDINGS.as_ref()), &mut said);
        if made != Ok(false) {
            out.extend(said);
        }
        match made {
            Ok(true) => Ok(Outcome::Ran),
            Ok(false) => Ok(Outcome::Cached),
            // It has said why, and left a finding.
            Err(manifest::Reported) => Err(Failure::Step(1)),
        }
    }

    fn paper(&self, format: &str) -> Result<Request, Failure> {
        let paper = &self.config.paper;
        let options = self.typst_options()?;
        let mut args = vec!["typst", "compile", "--root", "."];
        args.extend(options.iter().map(String::as_str));
        let media_type = if format == "html" {
            args.extend(["--features", "html"]);
            "text/html"
        } else {
            "application/pdf"
        };
        args.extend(["--format", format, &paper.source, "-"]);
        let inputs = [paper.source.as_str(), MANIFEST].into_iter();
        let inputs = inputs
            .chain(paper.inputs.iter().map(String::as_str))
            .chain(self.published());
        let font_dir = self.surroundings.font_dir.iter();
        Ok(Request {
            outputs: vec![Output {
                path: paper.output(format),
                key: None,
                media_type: media_type.into(),
            }],
            step: format!("typst:{format}"),
            inputs: inputs.map(String::from).collect(),
            params: self.surroundings.paper.clone(),
            args: args.into_iter().map(String::from).collect(),
            isolation: Some(Isolation {
                owner: "[paper]".into(),
                placeholders: named_in_paper(self.config),
                objects: true,
                outside: font_dir
                    .map(|dir| dir.to_string_lossy().into_owned())
                    .collect(),
            }),
            ..Request::default()
        })
    }

    fn known_answers(&self, store: &mut Store, out: &mut Vec<u8>) -> Done {
        let config = self.config;
        let reads = sources(config);
        let stamp = |store: &Store| -> Result<String, Failure> {
            let mut stamp = Stamp::new(store).files(reads.iter().map(String::as_str))?;
            stamp.words(&self.surroundings.tools);
            stamp.words(&[this_program()?]);
            if Path::new(KAT).is_file() {
                stamp = stamp.files([KAT])?;
            }
            Ok(stamp.finish())
        };
        if self.stamped("known-answer tests", &stamp(store)?) {
            return Ok(Outcome::Cached);
        }
        let settings = known_settings(
            config,
            self.surroundings,
            self.workers,
            KAT.into(),
            known_answers(),
        )
        .map_err(Failure::Error)?;
        known::run(&settings, Some(Path::new(FINDINGS)), out)
            .map_err(|known::Reported| Failure::Step(1))?;
        self.stamp("known-answer tests", stamp(store)?);
        Ok(Outcome::Ran)
    }

    fn stamped(&self, name: &str, stamp: &str) -> bool {
        let stamps = self.stamps.lock().unwrap_or_else(|e| e.into_inner());
        stamps.get(name).is_some_and(|s| s == stamp)
    }

    /// Remember what a check succeeded on. Failing to save it only means the
    /// check runs again next time.
    fn stamp(&self, name: &str, stamp: String) {
        let mut stamps = self.stamps.lock().unwrap_or_else(|e| e.into_inner());
        stamps.insert(name.into(), stamp);
        let text: String = stamps
            .iter()
            .map(|(name, s)| format!("{name}\t{s}\n"))
            .collect();
        let temporary = format!("{STAMPS}.tmp");
        if fs::write(&temporary, text).is_ok() {
            let _ = fs::rename(temporary, STAMPS);
        }
    }

    /// Say what happened. Returns whether everything succeeded.
    fn summary(&self, jobs: &[Job], wanted: &[usize], states: &[State], begin: Instant) -> bool {
        let count = |wanted_state: &dyn Fn(State) -> bool| {
            wanted.iter().filter(|&&i| wanted_state(states[i])).count()
        };
        let cached = count(&|s| s == State::Done(Outcome::Cached));
        let ran = count(&|s| s == State::Done(Outcome::Ran));
        let mut text = String::new();
        // The job whose failure stopped each one: the first of its needs, not the
        // first in time, so that the message is always the same.
        let mut causes: Vec<Option<usize>> = vec![None; jobs.len()];
        for &i in wanted {
            match states[i] {
                State::Failed => {
                    causes[i] = Some(i);
                    text += &format!("mpdf: FAILED {}\n", jobs[i].name);
                }
                State::Skipped => {
                    causes[i] = jobs[i].needs.iter().find_map(|&need| causes[need]);
                    let (name, cause) = (&jobs[i].name, &jobs[causes[i].unwrap_or(i)].name);
                    text += &format!("mpdf: skipped {name}: it needs {cause}, which failed\n");
                }
                _ => {}
            }
        }
        let good = cached + ran == wanted.len();
        text += &format!("mpdf: {ran} run, {cached} already up to date");
        if !good {
            let failed = count(&|s| s == State::Failed);
            text += &format!(
                ", {failed} failed, {} skipped",
                wanted.len() - cached - ran - failed
            );
        }
        text += &format!(" ({:.2} s)\n", begin.elapsed().as_secs_f64());
        eprint!("{text}");
        let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        let _ = log.write_all(text.as_bytes());
        good
    }
}

fn lock_states(states: &Mutex<Vec<State>>) -> MutexGuard<'_, Vec<State>> {
    states.lock().unwrap_or_else(|e| e.into_inner())
}

/// Wait for a job that can start, and mark it as running. `None` when there
/// will be no more.
fn next(
    jobs: &[Job],
    wanted: &[usize],
    states: &Mutex<Vec<State>>,
    changed: &Condvar,
) -> Option<usize> {
    let mut states = lock_states(states);
    loop {
        // Jobs come after what they need, so one pass passes failures on.
        for &i in wanted {
            if states[i] != State::Waiting {
                continue;
            }
            if jobs[i]
                .needs
                .iter()
                .any(|&n| matches!(states[n], State::Failed | State::Skipped))
            {
                states[i] = State::Skipped;
            } else if jobs[i]
                .needs
                .iter()
                .all(|&n| matches!(states[n], State::Done(_)))
            {
                states[i] = State::Running;
                return Some(i);
            }
        }
        if !wanted.iter().any(|&i| states[i] == State::Waiting) {
            // Others may still be waiting for a job that was just skipped.
            changed.notify_all();
            return None;
        }
        states = changed.wait(states).unwrap_or_else(|e| e.into_inner());
    }
}

/// The jobs that make the targets and all they need, each after its needs.
fn wanted(jobs: &[Job], targets: &[String]) -> Result<Vec<usize>, Stop> {
    let mut start = Vec::new();
    for target in targets {
        let target = target.strip_prefix("./").unwrap_or(target);
        match jobs
            .iter()
            .position(|job| job.makes.iter().any(|path| path == target))
        {
            Some(i) => start.push(i),
            None => return Err(Stop::Usage(format!("nothing makes {target}"))),
        }
    }
    if targets.is_empty() {
        start.extend(0..jobs.len());
    }
    fn visit(jobs: &[Job], i: usize, order: &mut Vec<usize>, seen: &mut BTreeSet<usize>) {
        if seen.insert(i) {
            jobs[i]
                .needs
                .iter()
                .for_each(|&need| visit(jobs, need, order, seen));
            order.push(i);
        }
    }
    let (mut order, mut seen) = (Vec::new(), BTreeSet::new());
    start
        .into_iter()
        .for_each(|i| visit(jobs, i, &mut order, &mut seen));
    Ok(order)
}

/// Every output of the datasets, the steps and the bibliography.
fn jobs_outputs(config: &Config) -> Vec<String> {
    let datasets = config.datasets.iter().map(|d| &d.out);
    let steps = config.steps.iter().flat_map(|s| &s.outputs);
    let mut paths: Vec<String> = datasets.chain(steps).map(|o| o.path.clone()).collect();
    paths.push(BIBLIOGRAPHY.into());
    paths
}

/// The known-answer tests: folders in `kat/` with something to check.
fn known_answers() -> Vec<String> {
    let mut tests: Vec<String> = fs::read_dir("kat")
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|dir| dir.join("metrics.tsv").is_file() || dir.join("files").is_dir())
        .map(|dir| dir.to_string_lossy().into_owned())
        .collect();
    tests.sort();
    tests
}

/// What `mpdf kat` needs: the settings for these tests, or for all when
/// none are named, whether or not anything changed.
pub(crate) fn known_answers_alone(
    report: PathBuf,
    tests: Vec<String>,
) -> Result<known::Settings, String> {
    let ready = Config::load().and_then(|config| {
        let surroundings = Surroundings::look(&config.tools)?;
        Ok((config, surroundings))
    });
    let (config, surroundings) = ready.map_err(|problems| {
        let lines = problems.iter();
        let lines = lines.map(|p| format!("{FILE}:{}: {}", p.line, p.message));
        lines.collect::<Vec<_>>().join("\n")
    })?;
    known_settings(&config, &surroundings, processors(), report, tests)
}

fn known_settings(
    config: &Config,
    surroundings: &Surroundings,
    jobs: usize,
    report: PathBuf,
    tests: Vec<String>,
) -> Result<known::Settings, String> {
    let program =
        std::env::current_exe().map_err(|e| format!("could not find this program: {e}"))?;
    // The tests build in a copy of the project, which holds these folders and
    // whatever else mpdf.toml names.
    let mut copy = named(config);
    copy.retain(|top| !FOLDERS.contains(&top.as_str()));
    let environment = surroundings.environment.iter();
    let first = config.datasets.first();
    Ok(known::Settings {
        report,
        tests,
        program,
        jobs,
        data: first.map_or(String::new(), |d| d.file.clone()),
        copy: copy.into_iter().collect(),
        environment: environment
            .map(|(name, value)| (name.to_string(), value.as_os_str().to_owned()))
            .collect(),
    })
}

pub(crate) fn processors() -> usize {
    std::thread::available_parallelism().map_or(2, |n| n.get())
}

/// Every source file that the steps and the known-answer tests read, and
/// mpdf.toml.
pub(crate) fn sources(config: &Config) -> BTreeSet<String> {
    let mut reads: BTreeSet<String> = config
        .steps
        .iter()
        .flat_map(Step::reads)
        .filter(|path| !path.starts_with("build/"))
        .cloned()
        .collect();
    for dataset in &config.datasets {
        reads.extend([dataset.file.clone()]);
        reads.extend(dataset.schema.clone());
    }
    for folder in source_folders() {
        files_under(Path::new(folder), &mut reads);
    }
    reads.insert(FILE.into());
    reads
}

/// The scripts, data and other files that the paper names, for `#source` and
/// `#computed-by`. The compile only needs them to exist: the gate checks what
/// they are.
fn named_in_paper(config: &Config) -> Vec<String> {
    let paper = &config.paper;
    let mut own: Vec<&String> = paper.inputs.iter().collect();
    own.push(&paper.source);
    let texts = own.iter().filter_map(|file| fs::read(file).ok());
    let texts: Vec<String> = texts
        .map(|text| String::from_utf8_lossy(&text).into_owned())
        .collect();
    let mut named = sources(config);
    named.retain(|file| texts.iter().any(|text| text.contains(file.as_str())));
    let in_quotes = texts.iter().flat_map(|text| text.split(['"', '\n']));
    let files = in_quotes.filter(|word| {
        let plain = Path::new(word)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_)));
        plain && Path::new(word).is_file()
    });
    named.extend(files.map(String::from));
    named.retain(|file| !own.contains(&file));
    named.into_iter().collect()
}

/// Which of the files that a draft read the build would not let it read.
#[cfg(feature = "paper")]
pub(crate) fn undeclared(config: &Config, read: &BTreeSet<String>) -> Vec<String> {
    let mut known: BTreeSet<String> = named_in_paper(config).into_iter().collect();
    known.extend(config.paper.inputs.iter().cloned());
    known.extend([config.paper.source.clone(), MANIFEST.into()]);
    known.extend(config.published().into_iter().map(|o| o.path.clone()));
    if config.paper.references.is_some() {
        known.insert(BIBLIOGRAPHY.into());
    }
    let read = read.iter().filter(|file| !known.contains(*file));
    let read = read.filter(|file| !file.starts_with(CAS) && Path::new(file).is_file());
    read.cloned().collect()
}

/// The folders whose every file may matter to a known-answer test.
pub(crate) fn source_folders() -> impl Iterator<Item = &'static str> {
    FOLDERS.into_iter().chain(["kat"])
}

/// What the bibliography is made from: the list and its snapshot.
pub(crate) fn bibliography_reads(list: &str) -> [String; 2] {
    [list.into(), snapshot_of(list)]
}

fn files_under(folder: &Path, files: &mut BTreeSet<String>) {
    for path in fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
    {
        if path.is_dir() {
            files_under(&path, files);
        } else if path.is_file() {
            files.insert(path.to_string_lossy().into_owned());
        }
    }
}

fn copy(output: &Output) -> Output {
    Output {
        path: output.path.clone(),
        key: output.key.clone(),
        media_type: output.media_type.clone(),
    }
}

/// What tells this program from another build of it: a check that passed with
/// one is repeated with the next.
fn this_program() -> Result<String, Failure> {
    let program = std::env::current_exe().and_then(fs::metadata);
    let (size, time) = program
        .and_then(|file| Ok((file.len(), file.modified()?)))
        .map_err(|e| Failure::Error(format!("could not find this program: {e}")))?;
    Ok(format!("{size} {time:?}"))
}

/// A hash over everything a check depends on.
struct Stamp<'s> {
    store: &'s Store,
    text: String,
}

impl<'s> Stamp<'s> {
    fn new(store: &'s Store) -> Self {
        Self {
            store,
            text: String::new(),
        }
    }

    fn files<'p>(mut self, paths: impl IntoIterator<Item = &'p str>) -> Result<Self, Failure> {
        for path in paths {
            let hash = self
                .store
                .hash_file(Path::new(path))
                .map_err(|e| Failure::Error(format!("could not read {path}: {e}")))?;
            self.text += &format!("file {path:?} {hash}\n");
        }
        Ok(self)
    }

    fn words(&mut self, words: &[impl AsRef<str>]) {
        for word in words {
            self.text += &format!("word {:?}\n", word.as_ref());
        }
    }

    fn finish(&self) -> String {
        self.store.hash_text(&self.text)
    }
}
