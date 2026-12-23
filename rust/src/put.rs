//! Runs a build step as a content-addressed, recorded action.
//!
//! The command runs from the current directory with `LC_ALL=C` and `TZ=UTC`.
//! The action hash uses the arguments as written, with placeholders and not
//! temporary paths. When the command fails, or leaves an output unwritten,
//! nothing is published: the failed execution is recorded with its exit code.

use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use rusqlite::{Transaction, params};

use crate::action::{self, Input, Output};
use crate::findings::{self, Finding};
use crate::store::Store;

pub const USAGE: &str = "\
put: run a build step as a content-addressed, provenance-logged action.

Usage:
  put -o OUT [-k KEY] [-m TYPE] [-o OUT [-k KEY] [-m TYPE]]... -s STEP
      [-i IN]... [-I STDIN] [-p K=V]... -- CMD [ARG]...
  put -r -o OUT [-k KEY] [-m TYPE] SRC

  -o OUT    working path to create (a relative symlink into .cas/objects);
            repeat for a step with several outputs
  -k KEY    logical key for the preceding -o, published in build/provenance.json
  -m TYPE   media type for the preceding -o (default application/octet-stream)
  -s STEP   step name, e.g. query:fig1_summary
  -i IN     declared input file (repeatable); its content hash enters the action hash
  -I FILE   file fed to CMD on stdin (implicitly also an input)
  -p K=V    parameter, e.g. a tool version (repeatable); enters the action hash
  -r        register SRC as a raw dataset (a lineage root) instead of running a command

By default CMD's stdout is the (single) output. For tools that write to a
named file, put {out} in an argument, or {out1}, {out2}, ... for several
outputs. Each becomes a temporary path with the extension of its -o, and CMD's
stdout goes to stderr. Nothing is published when CMD fails.
";

/// Why nothing was published.
#[derive(Debug, PartialEq)]
pub enum Failure {
    /// The options were wrong. An empty message means help was asked for.
    Usage(String),
    /// Something went wrong around the step.
    Error(String),
    /// The step ran and failed, with this exit code.
    Step(i32),
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::Error(message)
    }
}

type Result<T> = std::result::Result<T, Failure>;

/// What to do, from the command line.
#[derive(Debug, Default)]
pub struct Request {
    pub outputs: Vec<Output>,
    pub step: String,
    pub inputs: Vec<String>,
    pub stdin: Option<String>,
    pub params: Vec<String>,
    /// Register a dataset instead of running a command.
    pub register: bool,
    /// The command, or the dataset to register.
    pub args: Vec<String>,
}

impl Request {
    /// Read the options as `getopts` does: letters may be joined (`-rk key`),
    /// a value may follow directly (`-oOUT`), and `--` or the first other
    /// word ends them.
    pub fn parse(args: &[String]) -> Result<Self> {
        let usage = |message: String| Err(Failure::Usage(message));
        let mut request = Self::default();
        let mut rest = args.iter();
        while let Some(word) = rest.as_slice().first() {
            if word == "--" {
                rest.next();
                break;
            }
            let Some(mut letters) = word.strip_prefix('-').filter(|l| !l.is_empty()) else {
                break;
            };
            rest.next();
            while let Some(letter) = letters.chars().next() {
                letters = &letters[letter.len_utf8()..];
                match letter {
                    'r' => {
                        request.register = true;
                        continue;
                    }
                    'h' => return usage(String::new()),
                    'o' | 's' | 'k' | 'm' | 'i' | 'I' | 'p' => {}
                    _ => return usage(format!("unknown option -{letter}")),
                }
                let value = match std::mem::take(&mut letters) {
                    "" => match rest.next() {
                        Some(value) => value.clone(),
                        None => return usage(format!("-{letter} needs a value")),
                    },
                    value => value.to_string(),
                };
                request.option(letter, value)?;
            }
        }
        request.args = rest.cloned().collect();
        let complete = if request.register {
            request.outputs.len() == 1 && request.args.len() == 1
        } else {
            !request.step.is_empty()
        };
        if request.outputs.is_empty() || request.args.is_empty() || !complete {
            return usage("a required option or argument is missing".into());
        }
        Ok(request)
    }

    fn option(&mut self, letter: char, value: String) -> Result<()> {
        match letter {
            'o' => self.outputs.push(Output {
                path: value,
                key: None,
                media_type: "application/octet-stream".into(),
            }),
            'k' => match self.outputs.last_mut() {
                Some(output) => output.key = Some(value).filter(|key| !key.is_empty()),
                None => return Err(Failure::Error("-k must follow the -o it names".into())),
            },
            'm' => match self.outputs.last_mut() {
                Some(output) => output.media_type = value,
                None => return Err(Failure::Error("-m must follow the -o it describes".into())),
            },
            's' => self.step = value,
            'i' => self.inputs.push(value),
            'I' => self.stdin = Some(value).filter(|file| !file.is_empty()),
            _ if value.contains('=') => self.params.push(value),
            _ => return Err(Failure::Usage(format!("-p needs K=V, not '{value}'"))),
        }
        Ok(())
    }
}

/// A path from the environment, or its default when unset or empty.
pub fn place(name: &str, default: &str) -> PathBuf {
    let value = std::env::var_os(name).filter(|value| !value.is_empty());
    value.map_or(PathBuf::from(default), PathBuf::from)
}

/// Run from the command line. Returns the exit code.
pub fn main(args: &[String]) -> u8 {
    let result = Request::parse(args).and_then(|request| {
        let (db, cas) = (place("MPDF_DB", "provenance.db"), place("MPDF_CAS", ".cas"));
        let mut store = Store::open_or_create(&db, &cas)?;
        let mut context = Context {
            environment: &[("MPDF_DB", &db), ("MPDF_CAS", &cas)],
            findings: findings::directory(),
            out: &mut std::io::stderr(),
        };
        put(&mut store, &request, &mut context)
    });
    match result {
        Ok(_) => 0,
        Err(Failure::Usage(message)) => {
            if message.is_empty() {
                eprint!("{USAGE}");
                return 0;
            }
            eprint!("put: {message}\n{USAGE}");
            2
        }
        Err(Failure::Error(message)) => {
            eprintln!("put: error: {message}");
            let message = format!("put: {message}");
            let finding = Finding {
                check: "build",
                message: &message,
                ..Default::default()
            };
            findings::report(findings::directory().as_deref(), "put", &finding);
            1
        }
        Err(Failure::Step(code)) => u8::try_from(code).unwrap_or(1),
    }
}

/// Where a request runs.
pub struct Context<'a> {
    /// Variables for the command, besides those this process has.
    pub environment: &'a [(&'a str, &'a Path)],
    /// Where to leave findings, if anywhere.
    pub findings: Option<PathBuf>,
    /// Receives the messages and the command's error output.
    pub out: &'a mut dyn Write,
}

/// How a request was met.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Outcome {
    /// Everything was already in the store.
    Cached,
    Ran,
}

/// Carry out a request.
pub fn put(store: &mut Store, request: &Request, context: &mut Context) -> Result<Outcome> {
    if request.register {
        register(store, &request.outputs[0], &request.args[0], context.out)
    } else {
        run(store, request, context)
    }
}

fn sql(error: rusqlite::Error) -> Failure {
    Failure::Error(format!("could not write to the store: {error}"))
}

/// Turn an I/O error into a message that says what was being done.
fn doing(what: &str) -> impl FnOnce(std::io::Error) -> Failure {
    move |error| Failure::Error(format!("could not {what}: {error}"))
}

fn short(hash: &str) -> &str {
    &hash[..12]
}

fn register(
    store: &mut Store,
    output: &Output,
    source: &str,
    out: &mut dyn Write,
) -> Result<Outcome> {
    if !Path::new(source).is_file() {
        return Err(Failure::Error(format!("dataset not found: {source}")));
    }
    let what = format!("store {source}");
    let (hash, size) = store.ingest_copy(Path::new(source)).map_err(doing(&what))?;
    let before = store.current(&output.path)?;
    let tx = store.begin()?;
    artifact(&tx, &hash, size, &output.media_type, "dataset").map_err(sql)?;
    // A step may have read this file, as a plain source, before now.
    promote(&tx, &hash, &output.media_type, "dataset").map_err(sql)?;
    set_ref(&tx, output, &hash, None).map_err(sql)?;
    tx.commit().map_err(sql)?;
    link(store, output, &hash)?;
    let _ = writeln!(out, "put: dataset {} -> {}", output.path, short(&hash));
    Ok(if before == Some(hash) {
        Outcome::Cached
    } else {
        Outcome::Ran
    })
}

fn run(store: &mut Store, request: &Request, context: &mut Context) -> Result<Outcome> {
    let Request {
        outputs,
        step,
        args,
        ..
    } = request;
    let uses_placeholders = action::uses_placeholders(args, outputs.len())?;
    let before = states(request);
    let inputs = read_inputs(store, request)?;
    let text = action::text(step, args, outputs, &inputs, &request.params);
    let action = store.keep_text(&text).map_err(doing("store the step"))?;
    let label = format!("{step} [{}]", short(&action));
    let paths: Vec<&str> = outputs.iter().map(|o| o.path.as_str()).collect();
    let paths = paths.join(" ");

    // The same action already succeeded and its outputs are still stored.
    let cached = store.outputs_of(&action)?;
    if cached.len() == outputs.len() && cached.iter().all(|h| store.object(h).is_file()) {
        let tx = store.begin()?;
        for (output, hash) in outputs.iter().zip(&cached) {
            set_ref(&tx, output, hash, Some(&action)).map_err(sql)?;
        }
        tx.commit().map_err(sql)?;
        for (output, hash) in outputs.iter().zip(&cached) {
            link(store, output, hash)?;
        }
        let _ = writeln!(context.out, "put: {label} cached -> {paths}");
        return Ok(Outcome::Cached);
    }

    let dir = RunDir(
        store
            .run_dir()
            .map_err(doing("create a temporary directory"))?,
    );
    let temporary: Vec<String> = outputs
        .iter()
        .enumerate()
        .map(|(i, o)| {
            let name = format!("out{}{}", i + 1, action::extension(&o.path));
            dir.0.join(name).to_string_lossy().into_owned()
        })
        .collect();

    let mut environment = context.environment.to_vec();
    let algorithm = PathBuf::from(&store.algorithm);
    environment.push(("MPDF_ALGO", &algorithm));
    let filled: Vec<String> = args.iter().map(|a| action::fill(a, &temporary)).collect();
    let started = store.now()?;
    let (mut code, errors) = if uses_placeholders {
        execute(
            &filled,
            request.stdin.as_deref(),
            None,
            &environment,
            context.out,
        )?
    } else {
        execute(
            args,
            request.stdin.as_deref(),
            Some(&temporary[0]),
            &environment,
            context.out,
        )?
    };
    let ended = store.now()?;

    let mut why = format!("exit code {code}");
    if code == 0
        && let Some(i) = temporary.iter().position(|t| !Path::new(t).is_file())
    {
        code = 1;
        let path = &outputs[i].path;
        why = format!(
            "command succeeded but did not write {{out{}}} ({path})",
            i + 1
        );
    }
    let mut hint = "";
    if code == 0
        && let Some(name) = changed_input(store, &before, &inputs)
    {
        // Nobody can say which content the result comes from.
        code = 1;
        why = format!("its input {name} changed while it ran");
        hint = "run mpdf build again; if this keeps happening, the step writes to its own input";
    }

    // Store the outputs first: the record must never name a missing object.
    let mut stored = Vec::new();
    if code == 0 {
        for (output, file) in outputs.iter().zip(&temporary) {
            let what = format!("store {}", output.path);
            stored.push(store.ingest_move(Path::new(file)).map_err(doing(&what))?);
        }
    }

    let execution = Execution {
        action: &action,
        step,
        tool: args[0].rsplit('/').next().unwrap_or(&args[0]),
        command: &args.join(" "),
        code,
        started: &started,
        ended: &ended,
    };
    let tx = store.begin()?;
    record(&tx, &execution, &inputs, &request.params, outputs, &stored).map_err(sql)?;
    tx.commit().map_err(sql)?;

    if code != 0 {
        let failed = format!("failed ({why}); nothing published for {paths}");
        let _ = writeln!(
            context.out,
            "put: {label} FAILED ({why}); nothing published for {paths}"
        );
        let finding = Finding {
            check: "step",
            key: step,
            message: &format!("step {step} {failed}"),
            expected: "exit code 0",
            actual: &why,
            detail: &last_lines(&errors, 20),
            hint,
        };
        findings::report(context.findings.as_deref(), "put", &finding);
        return Err(Failure::Step(code));
    }
    for (output, (hash, _)) in outputs.iter().zip(&stored) {
        link(store, output, hash)?;
    }
    for (output, (hash, _)) in outputs.iter().zip(&stored) {
        let _ = writeln!(
            context.out,
            "put: {label} -> {} ({})",
            output.path,
            short(hash)
        );
    }
    Ok(Outcome::Ran)
}

/// The declared inputs as they are written.
fn input_names(request: &Request) -> impl Iterator<Item = &String> {
    let names = request.inputs.iter().chain(&request.stdin);
    names.filter(|name| !name.is_empty())
}

/// What changes when a file is written or replaced. `None` when it is missing.
type State = Option<[i64; 7]>;

fn state(path: &str) -> State {
    let file = std::fs::metadata(path).ok()?;
    Some([
        file.dev() as i64,
        file.ino() as i64,
        file.size() as i64,
        file.mtime(),
        file.mtime_nsec(),
        file.ctime(),
        file.ctime_nsec(),
    ])
}

fn states(request: &Request) -> Vec<(String, State)> {
    input_names(request)
        .map(|name| (name.clone(), state(name)))
        .collect()
}

/// The first input whose content is no longer what was recorded. Only files
/// that seem to have changed are read again.
fn changed_input<'a>(
    store: &Store,
    before: &'a [(String, State)],
    inputs: &[Input],
) -> Option<&'a str> {
    let mut suspects = before.iter().filter(|(name, was)| state(name) != *was);
    suspects.find_map(|(name, _)| {
        let now = store.hash_file(Path::new(name)).ok();
        let same = |input: &Input| input.path == *name && Some(&input.hash) == now.as_ref();
        (!inputs.iter().any(same)).then_some(name.as_str())
    })
}

/// Hash and store the declared inputs, in the order they are recorded.
fn read_inputs(store: &Store, request: &Request) -> Result<Vec<Input>> {
    let names = || input_names(request);
    for name in names() {
        // These characters separate fields in the text that is hashed.
        if name.contains(['\t', '\n']) {
            return Err(Failure::Error(format!(
                "input path contains a tab or a newline: {name:?}"
            )));
        }
        if !Path::new(name).is_file() {
            return Err(Failure::Error(format!("input not found: {name}")));
        }
    }
    let mut inputs = Vec::new();
    for name in names() {
        let what = format!("store {name}");
        let (hash, size) = store.ingest_copy(Path::new(name)).map_err(doing(&what))?;
        inputs.push(Input {
            path: name.clone(),
            hash,
            size,
        });
    }
    action::sort_inputs(&mut inputs);
    Ok(inputs)
}

/// The temporary outputs, removed when the step is over.
struct RunDir(PathBuf);

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Run a command. Its error output goes to `out` and is also returned. With no
/// `stdout` file, its output joins the error output. A command that cannot
/// be started gives the exit code a shell would.
pub(crate) fn execute(
    args: &[String],
    stdin: Option<&str>,
    stdout: Option<&str>,
    environment: &[(&str, &Path)],
    out: &mut dyn Write,
) -> Result<(i32, Vec<u8>)> {
    let input = stdin.unwrap_or("/dev/null");
    // A step that names this program gets the one that is running, not another
    // version that happens to be on the path.
    let own;
    let program = match args[0].as_str() {
        "mpdf" => {
            own = std::env::current_exe().map_err(doing("find this program"))?;
            own.to_string_lossy()
        }
        other => other.into(),
    };
    let what = format!("run {}", args[0]);
    let mut run = |program: &str, before: &[&str]| -> std::io::Result<(ExitStatus, Vec<u8>)> {
        let (mut reader, writer) = std::io::pipe()?;
        let mut command = Command::new(program);
        command
            .args(before)
            .args(&args[1..])
            .stdin(File::open(input)?)
            .stdout(match stdout {
                Some(file) => Stdio::from(File::create(file)?),
                None => Stdio::from(writer.try_clone()?),
            })
            .stderr(writer)
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .envs(environment.iter().copied());
        let mut child = command.spawn()?;
        // Drop our ends of the pipe, or reading it would never finish.
        drop(command);
        let mut kept = Vec::new();
        let mut buffer = [0; 1 << 13];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    let _ = out.write_all(&buffer[..n]);
                    keep(&mut kept, &buffer[..n]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok((child.wait()?, kept))
    };

    const NOT_A_PROGRAM: i32 = 8; // ENOEXEC: a script without a #! line
    let mut result = run(&program, &[]);
    if let Err(e) = &result
        && e.raw_os_error() == Some(NOT_A_PROGRAM)
        && args[0].contains('/')
    {
        result = run("/bin/sh", &[&args[0]]);
    }
    let (code, reason) = match result {
        Ok((status, errors)) => {
            let code = status
                .code()
                .or(status.signal().map(|s| 128 + s))
                .unwrap_or(1);
            return Ok((code, errors));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (127, "not found".to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            (126, "Permission denied".to_string())
        }
        Err(e) if e.raw_os_error() == Some(NOT_A_PROGRAM) => (126, e.to_string()),
        Err(e) => return Err(doing(&what)(e)),
    };
    let message = format!("put: {}: {reason}\n", args[0]);
    let _ = out.write_all(message.as_bytes());
    Ok((code, message.into_bytes()))
}

/// Keep the end of the error output, enough for a finding.
fn keep(kept: &mut Vec<u8>, more: &[u8]) {
    const ENOUGH: usize = 1 << 20;
    kept.extend_from_slice(more);
    if kept.len() > 2 * ENOUGH {
        kept.drain(..kept.len() - ENOUGH);
    }
}

fn last_lines(errors: &[u8], count: usize) -> String {
    let text = String::from_utf8_lossy(errors);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(count)..]
        .join("\n")
        .trim_end_matches('\n')
        .into()
}

struct Execution<'a> {
    action: &'a str,
    step: &'a str,
    tool: &'a str,
    command: &'a str,
    code: i32,
    started: &'a str,
    ended: &'a str,
}

/// Record a run: inputs, parameters, outputs, the execution and, when it
/// succeeded, what the working paths now hold.
fn record(
    tx: &Transaction,
    run: &Execution,
    inputs: &[Input],
    parameters: &[String],
    outputs: &[Output],
    stored: &[(String, u64)],
) -> rusqlite::Result<()> {
    for (i, input) in inputs.iter().enumerate() {
        artifact(
            tx,
            &input.hash,
            input.size,
            "application/octet-stream",
            "source",
        )?;
        edge(tx, &input.hash, run.action, "in", i, &input.path)?;
    }
    for line in action::param_lines(parameters)
        .into_iter()
        .filter(|line| !line.is_empty())
    {
        let (name, value) = line.split_once('=').unwrap_or((line, line));
        tx.prepare_cached(
            "INSERT OR REPLACE INTO params(action_hash, name, value) VALUES (unhex(?1), ?2, ?3)",
        )?
        .execute([run.action, name, value])?;
    }
    if !stored.is_empty() {
        // A step that ran again may have made something else. What it made
        // before is no longer its result.
        tx.prepare_cached("DELETE FROM edges WHERE src = unhex(?1) AND kind = 'out'")?
            .execute([run.action])?;
    }
    for (i, (output, (hash, size))) in outputs.iter().zip(stored).enumerate() {
        artifact(tx, hash, *size, &output.media_type, "derived")?;
        promote(tx, hash, &output.media_type, "derived")?;
        edge(tx, run.action, hash, "out", i, &output.path)?;
    }
    tx.execute(
        "INSERT OR REPLACE INTO executions
           (action_hash, step, tool, command, exit_code, output_hash, started_at, ended_at)
         VALUES (unhex(?1), ?2, ?3, ?4, ?5, unhex(?6), ?7, ?8)",
        params![
            run.action,
            run.step,
            run.tool,
            run.command,
            run.code,
            stored.first().map(|(hash, _)| hash),
            run.started,
            run.ended
        ],
    )?;
    for (output, (hash, _)) in outputs.iter().zip(stored) {
        set_ref(tx, output, hash, Some(run.action))?;
    }
    Ok(())
}

fn artifact(
    tx: &Transaction,
    hash: &str,
    size: u64,
    media_type: &str,
    kind: &str,
) -> rusqlite::Result<usize> {
    tx.prepare_cached(
        "INSERT OR IGNORE INTO artifacts(hash, size, media_type, kind)
         VALUES (unhex(?1), ?2, ?3, ?4)",
    )?
    .execute(params![hash, size as i64, media_type, kind])
}

/// Content that was only a source until now turns out to be more than that.
fn promote(tx: &Transaction, hash: &str, media_type: &str, kind: &str) -> rusqlite::Result<usize> {
    tx.prepare_cached(
        "UPDATE artifacts SET kind = ?3, media_type = ?2
         WHERE hash = unhex(?1) AND kind = 'source'",
    )?
    .execute([hash, media_type, kind])
}

fn edge(
    tx: &Transaction,
    from: &str,
    to: &str,
    kind: &str,
    order: usize,
    label: &str,
) -> rusqlite::Result<usize> {
    tx.prepare_cached(
        "INSERT OR IGNORE INTO edges(src, dst, kind, ord, label)
         VALUES (unhex(?1), unhex(?2), ?3, ?4, ?5)",
    )?
    .execute(params![from, to, kind, order as i64, label])
}

fn set_ref(
    tx: &Transaction,
    output: &Output,
    hash: &str,
    action: Option<&str>,
) -> rusqlite::Result<usize> {
    tx.prepare_cached(
        "INSERT OR REPLACE INTO refs(name, key, hash, action_hash)
         VALUES (?1, ?2, unhex(?3), unhex(?4))",
    )?
    .execute(params![output.path, output.key, hash, action])
}

fn link(store: &Store, output: &Output, hash: &str) -> Result<()> {
    let what = format!("link {}", output.path);
    store.link(&output.path, hash).map_err(doing(&what))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &[&str]) -> Result<Request> {
        Request::parse(&line.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn options_follow_getopts() {
        let r = parse(&["-rkdata", "-o", "x", "file"]);
        assert_eq!(
            r.unwrap_err(),
            Failure::Error("-k must follow the -o it names".into())
        );
        let r = parse(&["-ox", "-rkdata", "file"]).unwrap();
        assert!(r.register && r.outputs[0].path == "x");
        assert_eq!(r.outputs[0].key.as_deref(), Some("data"));
        let r = parse(&["-o", "x", "-ss", "--", "-cmd", "-o"]).unwrap();
        assert_eq!((r.step.as_str(), r.args.len()), ("s", 2));
        for wrong in [
            &["-o"][..],
            &["-z"],
            &["-o", "x", "cmd"],
            &["-ox", "-ss"],
            &["-pnot"],
        ] {
            assert!(matches!(parse(wrong), Err(Failure::Usage(m)) if !m.is_empty()));
        }
    }
}
