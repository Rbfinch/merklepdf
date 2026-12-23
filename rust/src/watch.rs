//! Show a draft of the paper and check it after every save, in one process
//! that stays open.
//!
//! Typst's document, fonts and results stay in memory, so an edit costs only
//! what it changed. One layout gives the draft and the facts that the gate
//! checks. A change to the pipeline brings the results up to date in another
//! thread, and the draft is checked again when that is done.
//!
//! A draft is never the verified paper: it is marked on every page, it stays in
//! `build/preview/`, and nothing of it enters the store.

mod files;
mod page;

use std::collections::BTreeSet;
use std::fs::{self, File, TryLockError};
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use typst::foundations::Bytes;

use crate::compile::{self, CompileError};
use crate::config::{Config, FILE, MANIFEST};
use crate::facts;
use crate::gate::evaluation::{Evaluation, compile_finding};
use crate::gate::report::{Finding, Severity, fields};
use crate::gate::{self, Facts, Settings};
use crate::json;
use crate::manifest::save;
use crate::project::Surroundings;
use crate::runner::{self, KAT, Kept};
use crate::signatures::{self, Signatures};
use crate::world::{Options as WorldOptions, ProjectWorld};
use files::{Contents, Hashes, Watcher};
use page::{Page, View};

const FOLDER: &str = "build/preview";
const STATE: &str = "build/preview/draft.json";
/// An editor may write a file in several steps. Wait until nothing has
/// happened for this long, but not for ever.
const QUIET: Duration = Duration::from_millis(40);
const PATIENCE: Duration = Duration::from_millis(500);
/// Typst recurses deeply on nested content.
const STACK: usize = 32 << 20;

const USAGE: &str = "\
usage: mpdf watch [OPTION]...

Show a draft of the paper, and check it after every save with the checks of
mpdf verify. When data, a script or mpdf.toml changes, the steps that need
it run again in the background. Ctrl-C stops.

The draft is build/preview/paper.pdf and .html, marked as not verified. The
findings are shown here, in the browser and in build/preview/draft.json. Only
mpdf verify can verify the paper.

  --port N           serve the page on port N of this computer (default: the
                     first free one from 3000)
  --no-serve         do not serve the page
  --no-build         never run a step
  --claim-marks      put a tick after each claim
  -j N, --data [KEY=]FILE   as for mpdf build
";

#[derive(Debug, Default)]
struct Options {
    port: Option<u16>,
    no_serve: bool,
    no_build: bool,
    claim_marks: bool,
    jobs: Option<usize>,
    data: Vec<String>,
}

impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let (name, given) = match arg.split_once('=') {
                Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
                _ if arg.starts_with("-j") && arg.len() > 2 => ("-j", Some(arg[2..].to_string())),
                _ => (arg.as_str(), None),
            };
            let flag = match name {
                "--no-serve" => Some(&mut options.no_serve),
                "--no-build" => Some(&mut options.no_build),
                "--claim-marks" => Some(&mut options.claim_marks),
                _ => None,
            };
            if let Some(flag) = flag.filter(|_| given.is_none()) {
                *flag = true;
                continue;
            }
            let mut value = || {
                let value = given.clone().or_else(|| args.next().cloned());
                value.ok_or(format!("{name} needs a value"))
            };
            match name {
                "--port" => {
                    let port = value()?.parse().ok().filter(|&n: &u16| n > 0);
                    options.port = Some(port.ok_or("--port needs a number from 1 to 65535")?);
                }
                "-j" => {
                    let jobs = value()?.parse().ok().filter(|&n| n > 0);
                    options.jobs = Some(jobs.ok_or("-j needs a number from 1")?);
                }
                "--data" => options.data.push(value()?),
                _ => return Err(format!("unknown option or argument {arg}")),
            }
        }
        Ok(options)
    }
}

/// The version of the Typst library in this program.
pub fn typst_version() -> String {
    let version = typst::utils::version();
    format!(
        "{}.{}.{}",
        version.major(),
        version.minor(),
        version.patch()
    )
}

/// Run from the command line. Returns the exit code.
pub fn main(args: &[String]) -> u8 {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return 0;
    }
    let options = match Options::parse(args) {
        Ok(options) => options,
        Err(message) => {
            eprint!("mpdf: {message}\n{USAGE}");
            return 2;
        }
    };
    match run(options) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("mpdf: error: {message}");
            1
        }
    }
}

enum Message {
    File(notify::Result<notify::Event>),
    /// The build ended. `false` when something in it failed.
    Built(bool),
}

fn run(options: Options) -> Result<(), String> {
    if !Path::new(FILE).is_file() {
        return Err(format!(
            "there is no {FILE} here; run this from the project's root"
        ));
    }
    let _lock = only_one()?;
    let (sender, messages) = channel();
    let mut draft = Draft::new(options, sender)?;
    draft.start()?;
    loop {
        let (files, built) = draft.wait(&messages)?;
        if let Some(good) = built {
            draft.built(good)?;
        } else if files {
            draft.look()?;
        }
    }
}

/// Two of these would write the same files.
fn only_one() -> Result<File, String> {
    let wrong = |e: std::io::Error| format!("could not lock {FOLDER}: {e}");
    fs::create_dir_all(FOLDER).map_err(wrong)?;
    let file = File::create(format!("{FOLDER}/.lock")).map_err(wrong)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => {
            Err("another mpdf watch is already open in this project".into())
        }
        Err(TryLockError::Error(e)) => Err(wrong(e)),
    }
}

struct Draft {
    options: Options,
    /// The last description of the project without mistakes.
    config: Config,
    surroundings: Surroundings,
    world: ProjectWorld,
    /// The document that `world` was made for.
    document: String,
    /// What the paper is told about its signatures, and what is known of them.
    signed: String,
    signatures: Result<Option<Signatures>, String>,
    watcher: Watcher,
    contents: Contents,
    /// Files that the last layout and the checks read, besides the pipeline's.
    read: BTreeSet<String>,
    /// The files at the last check.
    checked: Hashes,
    /// The pipeline's files when the last build started.
    built_from: Hashes,
    building: bool,
    build_failed: bool,
    /// Results changed that this process did not change.
    results_changed: bool,
    report: Option<Value>,
    html: Option<String>,
    pdf: Option<Bytes>,
    /// Whether these have the last edits.
    current: bool,
    page: Option<Page>,
    sender: Sender<Message>,
}

fn kept() -> Kept {
    Kept {
        findings: format!("{FOLDER}/findings").into(),
        log: format!("{FOLDER}/build.log").into(),
    }
}

impl Draft {
    fn new(options: Options, sender: Sender<Message>) -> Result<Self, String> {
        let messages = sender.clone();
        let handler = move |event| _ = messages.send(Message::File(event));
        // The build below reports the mistakes that it may have.
        let mut config = Config::load().unwrap_or_default();
        if config.paper.source.is_empty() {
            config.paper.source = "manuscript/paper.typ".into();
        } else {
            for change in &options.data {
                config.replace_data(change)?;
            }
        }
        let surroundings = Surroundings::look(&[]).map_err(|_| "could not look for tools")?;
        let ours = typst_version();
        let installed = surroundings.paper[0].split_whitespace().nth(1);
        if let Some(installed) = installed.filter(|version| *version != ours) {
            eprintln!(
                "watch: warning: drafts are made with Typst {ours}, but the verified paper with \
                 the installed Typst {installed}; they may differ"
            );
        }
        let document = config.paper.source.clone();
        let world = world(&document, &surroundings, options.claim_marks, "")?;
        Settings::from_environment(&document)?;
        let page = match options.no_serve {
            true => None,
            false => Some(Page::new(&document, options.port)?),
        };
        let _ = fs::remove_dir_all(kept().findings);
        Ok(Self {
            read: BTreeSet::from([document.clone()]),
            options,
            config,
            surroundings,
            world,
            document,
            signed: String::new(),
            signatures: Ok(None),
            watcher: Watcher::new(handler)?,
            contents: Contents::default(),
            checked: Hashes::new(),
            built_from: Hashes::new(),
            building: false,
            build_failed: false,
            results_changed: false,
            report: None,
            html: None,
            pdf: None,
            current: false,
            page,
            sender,
        })
    }

    fn start(&mut self) -> Result<(), String> {
        let page = self.page.as_ref().map(Page::address);
        eprintln!(
            "watch: a draft of {}: {}{FOLDER}/{}.pdf (Ctrl-C stops)",
            self.document,
            page.map_or(String::new(), |address| format!("{address} and ")),
            self.stem()
        );
        self.watch()?;
        self.build_if_needed();
        // Without earlier results there is nothing to lay out until the build
        // has made them.
        if !self.building || Path::new(MANIFEST).is_file() {
            self.check()?;
        }
        Ok(())
    }

    /// Wait for something to happen: files that may have changed, or a build
    /// that ended.
    fn wait(&mut self, messages: &Receiver<Message>) -> Result<(bool, Option<bool>), String> {
        let (mut files, mut built) = (false, None);
        let mut deadline = None;
        loop {
            let message = match deadline {
                None => messages.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(end) => {
                    let end: Instant = end;
                    messages.recv_timeout(QUIET.min(end.saturating_duration_since(Instant::now())))
                }
            };
            match message {
                Ok(Message::Built(good)) => built = Some(good),
                Ok(Message::File(Ok(event))) if self.watcher.matters(&event) => files = true,
                Ok(Message::File(Ok(_))) => continue,
                Ok(Message::File(Err(e))) => return Err(format!("could not watch files: {e}")),
                Err(RecvTimeoutError::Timeout) => return Ok((files, built)),
                Err(RecvTimeoutError::Disconnected) => return Err("the watcher stopped".into()),
            }
            deadline.get_or_insert_with(|| Instant::now() + PATIENCE);
        }
    }

    /// The build ended: check with what it made.
    fn built(&mut self, good: bool) -> Result<(), String> {
        self.building = false;
        self.build_failed = !good;
        self.results_changed = false;
        self.check()
    }

    /// Files may have changed. Do what their contents ask for.
    fn look(&mut self) -> Result<(), String> {
        self.read_config();
        let files = self.watch()?;
        let now = self.contents.look(&files);
        let pipeline = self.pipeline();
        let builds = !self.options.no_build;
        let mut check = false;
        for (path, hash) in &now {
            if self.checked.get(path) == Some(hash) {
                continue;
            }
            if path.starts_with("build/") && builds {
                // Our own build does this all the time. Otherwise someone else
                // changed the results, and a build puts right what is wrong.
                self.results_changed |= !self.building;
            } else if !pipeline.contains(path) || !builds {
                check = true;
            }
        }
        self.build_if_needed();
        // The first build has yet to make the results.
        let nothing = self.building && !Path::new(MANIFEST).is_file();
        if check && !nothing {
            self.check()
        } else {
            Ok(())
        }
    }

    /// Read mpdf.toml again. With mistakes in it the last good one stays in
    /// use, and the build reports them.
    fn read_config(&mut self) {
        if let Ok(mut config) = Config::load()
            && self
                .options
                .data
                .iter()
                .all(|change| config.replace_data(change).is_ok())
        {
            self.config = config;
        }
    }

    /// The files whose change asks for a build.
    fn pipeline(&self) -> BTreeSet<String> {
        let mut files = runner::sources(&self.config);
        files.retain(|file| !files::temporary(Path::new(file)));
        if let Some(list) = &self.config.paper.references {
            files.extend(runner::bibliography_reads(list));
        }
        files
    }

    /// Watch every file that matters now. Returns them.
    fn watch(&mut self) -> Result<BTreeSet<String>, String> {
        let mut last = BTreeSet::new();
        loop {
            let mut files = self.pipeline();
            files.extend(self.read.iter().cloned());
            // Results that someone removes or changes are put right.
            let made = self.config.steps.iter().flat_map(|step| &step.outputs);
            let made = made.chain(self.config.datasets.iter().map(|data| &data.out));
            files.extend(made.map(|output| output.path.clone()));
            files.extend([self.document.clone(), MANIFEST.into(), KAT.into()]);
            if let Ok(settings) = Settings::from_environment(&self.document) {
                let more = [settings.lock_file, settings.snapshot, settings.kat_report];
                files.extend(more.map(|path| path.to_string_lossy().into_owned()));
            }
            files.extend(signatures::files_of(&self.config.paper));
            // A file added before its folder was watched gave no notice.
            if files == last {
                return Ok(files);
            }
            self.watcher.update(&files, runner::source_folders())?;
            last = files;
        }
    }

    /// Start a build when the pipeline is not what the last one started from.
    /// While one runs this waits: its end leads here again.
    fn build_if_needed(&mut self) {
        if self.building || self.options.no_build {
            return;
        }
        let now = self.contents.look(&self.pipeline());
        if now == self.built_from && !self.results_changed {
            return;
        }
        self.built_from = now;
        self.results_changed = false;
        self.building = true;
        let (data, jobs) = (self.options.data.clone(), self.options.jobs);
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let built = std::panic::catch_unwind(|| runner::refresh(&data, jobs, &kept()));
            let good = match built {
                Ok(Ok(good)) => good,
                Ok(Err(message)) => {
                    eprintln!("mpdf: error: {message}");
                    false
                }
                Err(_) => false,
            };
            let _ = sender.send(Message::Built(good));
        });
        self.publish("building");
    }

    /// Lay out the paper, check it and show the result.
    fn check(&mut self) -> Result<(), String> {
        let begin = Instant::now();
        self.write_state("checking");
        self.read_config();
        if self.config.paper.source != self.document {
            self.document = self.config.paper.source.clone();
            self.read.clear();
            self.new_world()?;
        }
        // Each file is watched and hashed before it is read, so a change in
        // the meantime is never missed. A file that was read for the first
        // time was not, so do it again; Typst remembers what it did.
        let layout = loop {
            let files = self.watch()?;
            self.checked = self.contents.look(&files);
            self.look_at_signatures()?;
            self.world.reset();
            let layout = Layout::new(&self.world);
            let mut read = self.world.files_read();
            read.extend(layout.named_files());
            let all_known = read.iter().all(|file| files.contains(file));
            if layout.evaluation.code != 0 {
                // It stopped early. The rest matters again once this is fixed.
                read.extend(std::mem::take(&mut self.read));
            }
            self.read = read;
            if all_known {
                break layout;
            }
        };
        let stem = format!("{FOLDER}/{}", self.stem());
        if let Some(Ok(pdf)) = &layout.pdf {
            save_bytes(&format!("{stem}.pdf"), pdf)?;
        }
        let report = self.report(&layout, &stem)?;
        self.current = false;
        if let (Some(Ok(pdf)), Ok(html)) = (layout.pdf, layout.html) {
            save_bytes(&format!("{stem}.html"), html.as_bytes())?;
            (self.pdf, self.html) = (Some(Bytes::new(pdf)), Some(html));
            self.current = true;
        }
        self.build_if_needed();
        let news = self.report.as_ref() != Some(&report);
        self.report = Some(report);
        self.publish(if self.building { "building" } else { "checked" });
        self.say(news, begin.elapsed());
        compile::forget_unused();
        Ok(())
    }

    fn new_world(&mut self) -> Result<(), String> {
        let marks = self.options.claim_marks;
        self.world = world(&self.document, &self.surroundings, marks, &self.signed)?;
        Ok(())
    }

    /// Fonts are read again when the state changes, which is rare.
    fn look_at_signatures(&mut self) -> Result<(), String> {
        let mut settings = runner::settings(&self.document, Vec::new())?;
        settings.look_at_signatures(&self.config.paper);
        let signed = settings.signed_input();
        self.signatures = settings.signatures;
        if signed != self.signed {
            self.signed = signed;
            self.new_world()?;
        }
        Ok(())
    }

    /// The gate's report on this layout.
    fn report(&self, layout: &Layout, stem: &str) -> Result<Value, String> {
        let mut settings = runner::settings(&self.document, self.surroundings.environment.clone())?;
        settings.pdf = format!("{stem}.pdf").into();
        settings.findings = Some(kept().findings);
        settings.signatures = self.signatures.clone();
        let open = self.config.steps.iter().filter(|step| !step.isolate);
        settings.not_isolated = open.map(|step| step.name.clone()).collect();
        settings.build_log = self.build_failed.then(|| kept().log);
        // Only `accept` may change the lock.
        if settings.lock == "update" {
            settings.lock = "require".into();
        }
        let facts = Facts::Given(layout.evaluation.clone());
        let mut report = gate::run(&settings, facts, &mut std::io::sink()).report;
        // What the gate leaves for later: it does not look at the paper when
        // the build failed, and it does not make the draft.
        let compile =
            |messages: &str| compile_finding(messages, &settings.document, &settings.manifest);
        let mut more = |finding: Finding| {
            if let Some(findings) = report["findings"].as_array_mut() {
                findings.push(fields(Severity::Error, &finding));
            }
            report["ok"] = false.into();
        };
        if layout.evaluation.code != 0 {
            if self.build_failed && settings.manifest.is_file() {
                more(compile(&layout.evaluation.messages));
            }
        } else if let Some(Err(CompileError(messages))) = &layout.pdf {
            more(compile(messages));
        } else if let Err(CompileError(messages)) = &layout.html {
            let mut finding = compile(messages);
            finding.message = finding.message.replacen("evaluate", "make the HTML of", 1);
            more(finding);
        }
        // The build compiles the paper in a folder without these.
        if layout.evaluation.code == 0 {
            for file in runner::undeclared(&self.config, &self.read) {
                let message = format!(
                    "{} reads {file}, which mpdf.toml does not declare, so the build cannot make the paper",
                    settings.document
                );
                let hint = format!("add {file:?} to inputs under [paper] in mpdf.toml");
                more(Finding::new("step", "typst:pdf", message).hint(&hint));
            }
        }
        Ok(report)
    }

    fn stem(&self) -> String {
        let stem = Path::new(&self.document).file_stem().unwrap_or_default();
        stem.to_string_lossy().into_owned()
    }

    /// The state as JSON, for programs.
    fn state(&self, state: &str) -> String {
        json::pretty(&json!({
            "schema": "merklepdf/draft-v1",
            "state": state,
            // Whatever the report says: only `mpdf verify` verifies.
            "verified": false,
            "current": self.current,
            "files": self.checked,
            "report": self.report,
        }))
    }

    fn write_state(&self, state: &str) -> String {
        let text = self.state(state);
        if let Err(e) = save(STATE.as_ref(), &text) {
            eprintln!("watch: warning: could not write {STATE}: {e}");
        }
        text
    }

    /// Tell programs and browsers.
    fn publish(&mut self, state: &str) {
        let text = self.write_state(state);
        if let Some(page) = &mut self.page {
            let view = View {
                paper: self.html.as_deref(),
                current: self.current,
                building: self.building,
                report: self.report.as_ref(),
                document: &self.document,
            };
            page.show(&view, self.pdf.clone(), text);
        }
    }

    fn say(&self, news: bool, time: Duration) {
        let Some(report) = &self.report else { return };
        if news {
            for finding in report["findings"].as_array().into_iter().flatten() {
                let text = |field: &str| finding[field].as_str().unwrap_or_default();
                let page = finding["page"].as_u64();
                let page = page.map_or(String::new(), |page| format!(" (page {page})"));
                eprintln!(
                    "  {} {}{page}: {}",
                    text("severity"),
                    text("check"),
                    text("message")
                );
            }
        }
        let same = if news { "" } else { ", as before" };
        let building = if self.building {
            "; building, so results may be old"
        } else {
            ""
        };
        eprintln!(
            "watch: {}{same}{building} ({} ms)",
            page::status(report),
            time.as_millis()
        );
    }
}

fn world(
    document: &str,
    surroundings: &Surroundings,
    claim_marks: bool,
    signed: &str,
) -> Result<ProjectWorld, String> {
    ProjectWorld::new(&WorldOptions {
        // Typst's messages show it, and its own program makes it absolute.
        root: fs::canonicalize(".").map_err(|e| e.to_string())?,
        document: document.into(),
        font_dir: surroundings.font_dir.clone(),
        claim_marks,
        relaxed: runner::settings(document, Vec::new())?.relaxed_text(),
        signed: signed.into(),
        preview: true,
    })
}

/// The draft and what the checks need to know about it.
struct Layout {
    evaluation: Evaluation,
    /// Missing when the paper could not be laid out.
    pdf: Option<Result<Vec<u8>, CompileError>>,
    html: Result<String, CompileError>,
}

impl Layout {
    fn new(world: &ProjectWorld) -> Self {
        // Typst lays HTML out separately, so do both at once.
        std::thread::scope(|scope| {
            let thread = |name: &str| {
                let thread = std::thread::Builder::new().name(name.into());
                thread.stack_size(STACK)
            };
            let html = thread("html").spawn_scoped(scope, || compile::html(world));
            let paged = thread("pdf").spawn_scoped(scope, || {
                let (evaluation, paper) = facts::evaluate(world);
                let pdf = paper.map(|paper| compile::pdf(world, &paper));
                (evaluation, pdf)
            });
            let wrong = || CompileError("error: Typst stopped unexpectedly".into());
            let html = html.map(|thread| thread.join().unwrap_or_else(|_| Err(wrong())));
            let paged = paged.map(|thread| {
                thread.join().unwrap_or_else(|_| {
                    let evaluation = Evaluation {
                        code: 1,
                        messages: wrong().0,
                        ..Evaluation::default()
                    };
                    (evaluation, None)
                })
            });
            let (evaluation, pdf) = paged.expect("a new thread");
            Self {
                evaluation,
                pdf,
                html: html.expect("a new thread"),
            }
        })
    }

    /// The files that the paper's Methods statements name.
    fn named_files(&self) -> Vec<String> {
        let facts = serde_json::from_slice::<Value>(&self.evaluation.facts).unwrap_or_default();
        let methods = facts["methods"].as_array().into_iter().flatten();
        methods
            .filter_map(|m| m["path"].as_str())
            .filter(|path| !path.is_empty())
            .map(String::from)
            .collect()
    }
}

/// Replace a file in one step, unless it already has these contents.
fn save_bytes(path: &str, bytes: &[u8]) -> Result<(), String> {
    if fs::read(path).is_ok_and(|old| old == bytes) {
        return Ok(());
    }
    let temporary = format!("{path}.tmp");
    fs::create_dir_all(FOLDER)
        .and_then(|()| fs::write(&temporary, bytes))
        .and_then(|()| fs::rename(&temporary, path))
        .map_err(|e| format!("could not write {path}: {e}"))
}
