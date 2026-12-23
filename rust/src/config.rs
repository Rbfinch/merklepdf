//! Reads `mpdf.toml`, which describes a project's datasets, steps and paper.
//!
//! Everything that can be wrong with the description is found before any step
//! runs, and reported together, each with its line and the nearest valid name.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::Path;

use toml_edit::{ImDocument, Item, TableLike, Value};

use crate::action::{self, Output};
use crate::nearest::nearest;

pub const FILE: &str = "mpdf.toml";
/// What the build itself makes.
pub const MANIFEST: &str = "build/provenance.json";
pub const BIBLIOGRAPHY: &str = "build/references.yml";
const DEFAULT_TYPE: &str = "application/octet-stream";

/// A mistake in the description.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Problem {
    /// Line in `mpdf.toml`, from 1.
    pub line: usize,
    pub message: String,
    pub expected: String,
    pub actual: String,
}

#[derive(Debug, Default)]
pub struct Config {
    pub paper: Paper,
    /// In the order of the file. The first is the one known-answer tests replace.
    pub datasets: Vec<Dataset>,
    pub tools: Vec<Tool>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Default)]
pub struct Paper {
    pub source: String,
    pub inputs: Vec<String>,
    pub references: Option<String>,
    /// Who must sign the paper.
    pub authors: Option<String>,
}

#[derive(Debug)]
pub struct Dataset {
    pub file: String,
    pub schema: Option<String>,
    /// Put its rows in a standard order before anything reads them.
    pub sort_rows: bool,
    /// Its key is the dataset's name.
    pub out: Output,
}

#[derive(Debug)]
pub struct Tool {
    pub name: String,
    pub line: usize,
    /// The command that prints the version.
    pub version: Vec<String>,
    /// Keep only this word of what it prints, from 1.
    pub word: Option<usize>,
}

#[derive(Debug)]
pub struct Step {
    pub name: String,
    pub line: usize,
    pub run: Vec<String>,
    pub stdin: Option<String>,
    pub inputs: Vec<String>,
    /// Names of the tools whose versions are recorded.
    pub tools: Vec<String>,
    /// Other recorded values, as `name=value`.
    pub params: Vec<String>,
    pub outputs: Vec<Output>,
    /// The outputs whose rows are metrics.
    pub metrics: Vec<String>,
    /// Run it in a folder that holds only its inputs.
    pub isolate: bool,
}

impl Step {
    /// Every file the step reads.
    pub fn reads(&self) -> impl Iterator<Item = &String> {
        self.inputs.iter().chain(&self.stdin)
    }
}

impl Paper {
    /// Where the paper is written, for an extension such as `pdf`.
    pub fn output(&self, extension: &str) -> String {
        let stem = Path::new(&self.source).file_stem().unwrap_or_default();
        format!("build/{}.{extension}", stem.to_string_lossy())
    }
}

impl Config {
    /// Read and check the description of the project in the current directory.
    pub fn load() -> Result<Self, Vec<Problem>> {
        let text = std::fs::read_to_string(FILE).map_err(|e| {
            vec![Problem {
                line: 1,
                message: format!("could not read it: {e}"),
                ..Problem::default()
            }]
        })?;
        Self::parse(&text, &|path| Path::new(path).is_file())
    }

    /// `exists` tells whether a source file is there.
    pub fn parse(text: &str, exists: &dyn Fn(&str) -> bool) -> Result<Self, Vec<Problem>> {
        let document = ImDocument::parse(text).map_err(|e| {
            let line = line_of(text, e.span());
            vec![Problem {
                line,
                message: e.message().trim().into(),
                ..Problem::default()
            }]
        })?;
        let mut reader = Reader {
            text,
            problems: Vec::new(),
        };
        let config = reader.config(document.as_table());
        if reader.problems.is_empty() {
            reader.check(&config, document.as_table(), exists);
        }
        if reader.problems.is_empty() {
            return Ok(config);
        }
        reader.problems.sort_by_key(|p| p.line);
        Err(reader.problems)
    }

    /// The outputs that the manifest lists, in the order of the file.
    pub fn published(&self) -> Vec<&Output> {
        let datasets = self.datasets.iter().map(|d| &d.out);
        let steps = self.steps.iter().flat_map(|s| &s.outputs);
        datasets.chain(steps).filter(|o| o.key.is_some()).collect()
    }

    /// The published tables whose rows are metrics.
    pub fn metrics(&self) -> Vec<&String> {
        self.steps.iter().flat_map(|s| &s.metrics).collect()
    }

    /// Use another file for the first dataset, or for the one named `KEY` in
    /// `KEY=FILE`. Its contract is then the `.schema` file next to it, if any.
    pub fn replace_data(&mut self, change: &str) -> Result<(), String> {
        let named = change.split_once('=').and_then(|(key, file)| {
            let at = self
                .datasets
                .iter()
                .position(|d| d.out.key.as_deref() == Some(key));
            at.map(|at| (at, file))
        });
        let (at, file) = named.unwrap_or((0, change));
        let dataset = self
            .datasets
            .get_mut(at)
            .ok_or("--data: mpdf.toml has no dataset")?;
        if !Path::new(file).is_file() {
            return Err(format!("--data: no such file: {file}"));
        }
        let schema = Path::new(file).with_extension("schema");
        dataset.file = file.into();
        dataset.schema = schema
            .is_file()
            .then(|| schema.to_string_lossy().into_owned());
        Ok(())
    }
}

fn line_of(text: &str, span: Option<Range<usize>>) -> usize {
    let start = span.map_or(0, |s| s.start).min(text.len());
    1 + text.as_bytes()[..start]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
}

struct Reader<'a> {
    text: &'a str,
    problems: Vec<Problem>,
}

/// A table and what to call it in messages.
#[derive(Clone, Copy)]
struct Named<'t> {
    table: &'t dyn TableLike,
    name: &'t str,
    line: usize,
}

impl Reader<'_> {
    fn say(&mut self, line: usize, message: String) {
        self.problems.push(Problem {
            line,
            message,
            ..Problem::default()
        });
    }

    /// An unknown name, with the known ones and the nearest.
    fn unknown(&mut self, line: usize, what: &str, actual: &str, known: &[&str]) {
        let known: Vec<String> = known.iter().map(|k| k.to_string()).collect();
        let near = nearest(actual, &known);
        let near = near
            .map(|n| format!("; did you mean \"{n}\"?"))
            .unwrap_or_default();
        let known = if known.is_empty() {
            "none".into()
        } else {
            known.join(", ")
        };
        self.problems.push(Problem {
            line,
            message: format!("{what} \"{actual}\"{near}; known: {known}"),
            expected: format!("one of: {known}"),
            actual: actual.into(),
        });
    }

    /// The line of a field, or of the table that lacks it.
    fn line(&self, at: Named, field: &str) -> usize {
        let span = at.table.key(field).and_then(|key| key.span());
        let span = span.or_else(|| at.table.get(field).and_then(Item::span));
        span.map_or(at.line, |span| line_of(self.text, Some(span)))
    }

    fn fields(&mut self, at: Named, allowed: &[&str]) {
        for (field, _) in at.table.iter() {
            if !allowed.contains(&field) {
                let what = format!("{}: unknown field", at.name);
                self.unknown(self.line(at, field), &what, field, allowed);
            }
        }
    }

    fn wrong(&mut self, at: Named, field: &str, wanted: &str) {
        self.say(
            self.line(at, field),
            format!("{}: {field} must be {wanted}", at.name),
        );
    }

    fn text(&mut self, at: Named, field: &str) -> Option<String> {
        let item = at.table.get(field)?;
        match item.as_str() {
            Some(text) if !text.is_empty() => return Some(text.into()),
            Some(_) => self.wrong(at, field, "text that is not empty"),
            None => self.wrong(at, field, "text in quotes"),
        }
        None
    }

    fn required(&mut self, at: Named, field: &str) -> String {
        if at.table.get(field).is_none() {
            self.say(at.line, format!("{}: {field} is missing", at.name));
        }
        self.text(at, field).unwrap_or_default()
    }

    fn flag(&mut self, at: Named, field: &str, usual: bool) -> bool {
        match at.table.get(field).map(Item::as_bool) {
            None => usual,
            Some(Some(value)) => value,
            Some(None) => {
                self.wrong(at, field, "true or false");
                usual
            }
        }
    }

    fn list(&mut self, at: Named, field: &str) -> Vec<String> {
        let Some(item) = at.table.get(field) else {
            return Vec::new();
        };
        let list: Option<Vec<String>> = item
            .as_array()
            .and_then(|a| a.iter().map(|v| v.as_str().map(String::from)).collect());
        if list.is_none() {
            self.wrong(at, field, "a list of texts, such as [\"a\", \"b\"]");
        }
        list.unwrap_or_default()
    }

    /// The tables under a heading, such as every `[step.NAME]`.
    fn tables<'t>(&mut self, root: &'t dyn TableLike, heading: &str) -> Vec<(&'t str, Named<'t>)> {
        let Some(item) = root.get(heading) else {
            return Vec::new();
        };
        let Some(all) = item.as_table_like() else {
            self.say(
                line_of(self.text, item.span()),
                format!("write [{heading}.NAME]"),
            );
            return Vec::new();
        };
        let mut tables = Vec::new();
        for (name, item) in all.iter() {
            let span = item.span().or_else(|| all.key(name).and_then(|k| k.span()));
            let line = line_of(self.text, span);
            match item.as_table_like() {
                Some(table) => tables.push((
                    name,
                    Named {
                        table,
                        name: "",
                        line,
                    },
                )),
                None => self.say(line, format!("\"{name}\": write [{heading}.NAME] first")),
            }
        }
        tables
    }

    fn config(&mut self, root: &dyn TableLike) -> Config {
        let top = Named {
            table: root,
            name: FILE,
            line: 1,
        };
        self.fields(top, &["paper", "dataset", "tool", "step"]);
        let mut config = Config::default();

        match root
            .get("paper")
            .and_then(|item| Some((item, item.as_table_like()?)))
        {
            None => self.say(1, "a [paper] table with a source is missing".into()),
            Some((item, table)) => {
                let at = Named {
                    table,
                    name: "paper",
                    line: line_of(self.text, item.span()),
                };
                self.fields(at, &["source", "inputs", "references", "authors"]);
                config.paper = Paper {
                    source: self.required(at, "source"),
                    inputs: self.list(at, "inputs"),
                    references: self.text(at, "references"),
                    authors: self.text(at, "authors"),
                };
            }
        }
        for (key, at) in self.tables(root, "dataset") {
            let name = format!("dataset \"{key}\"");
            let at = Named { name: &name, ..at };
            self.fields(at, &["file", "schema", "sort_rows", "out", "type"]);
            config.datasets.push(Dataset {
                file: self.required(at, "file"),
                schema: self.text(at, "schema"),
                sort_rows: self.flag(at, "sort_rows", false),
                out: Output {
                    path: self.required(at, "out"),
                    key: Some(key.into()),
                    media_type: self.text(at, "type").unwrap_or("text/csv".into()),
                },
            });
        }
        for (tool, at) in self.tables(root, "tool") {
            let name = format!("tool \"{tool}\"");
            let at = Named { name: &name, ..at };
            self.fields(at, &["version", "word"]);
            let version = self.list(at, "version");
            if version.is_empty() {
                self.wrong(
                    at,
                    "version",
                    "a command, such as [\"gnuplot\", \"--version\"]",
                );
            }
            let word = at.table.get("word").map(|item| {
                let word = item.as_integer().and_then(|n| usize::try_from(n).ok());
                word.filter(|&n| n > 0).unwrap_or_else(|| {
                    self.wrong(at, "word", "a number from 1");
                    1
                })
            });
            config.tools.push(Tool {
                name: tool.into(),
                line: at.line,
                version,
                word,
            });
        }
        for (step, at) in self.tables(root, "step") {
            let name = format!("step \"{step}\"");
            let step = self.step(step, Named { name: &name, ..at });
            config.steps.push(step);
        }
        config
    }

    fn step(&mut self, step: &str, at: Named) -> Step {
        self.fields(
            at,
            &[
                "run", "stdin", "inputs", "tools", "params", "out", "isolate",
            ],
        );
        let run = self.list(at, "run");
        if run.first().is_none_or(String::is_empty) {
            self.wrong(
                at,
                "run",
                "a command, such as [\"python3\", \"plots/fig.py\"]",
            );
        }
        let mut params = Vec::new();
        if let Some(item) = at.table.get("params") {
            match item.as_table_like() {
                None => self.wrong(at, "params", "a table, such as { seed = \"1\" }"),
                Some(table) => {
                    for (name, value) in table.iter() {
                        match value.as_str() {
                            Some(value) => params.push(format!("{name}={value}")),
                            None => self.wrong(at, "params", "text in quotes, also for numbers"),
                        }
                    }
                }
            }
        }
        let mut outputs = Vec::new();
        let mut metrics = Vec::new();
        for table in self.output_tables(at) {
            let name = format!("{}: out", at.name);
            let line = self.line(at, "out");
            let out = Named {
                table,
                name: &name,
                line,
            };
            self.fields(out, &["path", "key", "type", "metrics"]);
            let path = self.required(out, "path");
            let key = self.text(out, "key");
            match table.get("metrics").map(Item::as_bool) {
                Some(None) => self.wrong(out, "metrics", "true or false"),
                Some(Some(true)) if key.is_none() => {
                    self.wrong(out, "metrics", "false, or the output needs a key");
                }
                Some(Some(true)) => metrics.push(path.clone()),
                _ => {}
            }
            let media_type = self.text(out, "type").unwrap_or(DEFAULT_TYPE.into());
            outputs.push(Output {
                path,
                key,
                media_type,
            });
        }
        Step {
            name: step.into(),
            line: at.line,
            run,
            stdin: self.text(at, "stdin"),
            inputs: self.list(at, "inputs"),
            tools: self.list(at, "tools"),
            params,
            outputs,
            metrics,
            isolate: self.flag(at, "isolate", true),
        }
    }

    /// `out` is one table or a list of them.
    fn output_tables<'t>(&mut self, at: Named<'t>) -> Vec<&'t dyn TableLike> {
        let tables: Option<Vec<&dyn TableLike>> = match at.table.get("out") {
            Some(Item::ArrayOfTables(all)) => Some(all.iter().map(|t| t as _).collect()),
            Some(Item::Value(Value::Array(all))) => all
                .iter()
                .map(|v| v.as_inline_table().map(|t| t as _))
                .collect(),
            Some(item) => item.as_table_like().map(|t| vec![t]),
            None => None,
        };
        let tables = tables.unwrap_or_default();
        if tables.is_empty() {
            self.wrong(
                at,
                "out",
                "a table, such as { path = \"build/fig.svg\", key = \"fig\" }",
            );
        }
        tables
    }

    /// Checks that need the whole description.
    fn check(&mut self, config: &Config, root: &dyn TableLike, exists: &dyn Fn(&str) -> bool) {
        let paper_line = root
            .get("paper")
            .map_or(1, |item| line_of(self.text, item.span()));
        let dataset_lines: Vec<usize> = self
            .tables(root, "dataset")
            .iter()
            .map(|(_, at)| at.line)
            .collect();

        // Each output has one maker and each key one output.
        let mut makers: BTreeMap<String, String> = BTreeMap::new();
        let mut keys: BTreeMap<String, String> = BTreeMap::new();
        let mut own = vec![
            MANIFEST.into(),
            config.paper.output("pdf"),
            config.paper.output("html"),
        ];
        if config.paper.references.is_some() {
            own.push(BIBLIOGRAPHY.to_string());
            keys.insert("references".into(), "the bibliography".into());
        }
        for path in own {
            makers.insert(path, "the build itself".into());
        }
        let named = |kind: &str, name: &str| format!("{kind} \"{name}\"");
        let datasets = config
            .datasets
            .iter()
            .zip(&dataset_lines)
            .map(|(d, &line)| {
                (
                    named("dataset", d.out.key.as_deref().unwrap_or("")),
                    line,
                    std::slice::from_ref(&d.out),
                )
            });
        let steps = config
            .steps
            .iter()
            .map(|s| (named("step", &s.name), s.line, &s.outputs[..]));
        for (name, line, outputs) in datasets.chain(steps) {
            for output in outputs {
                let path = &output.path;
                if !path.starts_with("build/") || !plain(path) || reserved(path) {
                    self.say(
                        line,
                        format!("{name}: the output {path:?} must be a plain path under build/"),
                    );
                } else if let Some(other) = makers.insert(path.clone(), name.clone()) {
                    self.say(line, format!("{name}: {path} is already made by {other}"));
                }
                let Some(key) = &output.key else { continue };
                if key.contains(['\t', '\n']) {
                    self.say(
                        line,
                        format!("{name}: a key cannot hold a tab or a new line"),
                    );
                } else if let Some(other) = keys.insert(key.clone(), name.clone()) {
                    self.say(
                        line,
                        format!("{name}: the key \"{key}\" already belongs to {other}"),
                    );
                }
            }
        }

        let source = |reader: &mut Self, line, name: &str, path: &str| {
            if path.starts_with("build/") {
                reader.say(
                    line,
                    format!("{name}: {path} is a build output, not a source file"),
                );
            } else if !exists(path) {
                reader.say(line, format!("{name}: no such file: {path}"));
            }
        };
        let paper = &config.paper;
        for path in [&paper.source]
            .into_iter()
            .chain(&paper.inputs)
            .chain(&paper.references)
            .chain(&paper.authors)
        {
            source(self, paper_line, "paper", path);
        }
        for (dataset, &line) in config.datasets.iter().zip(&dataset_lines) {
            let name = named("dataset", dataset.out.key.as_deref().unwrap_or(""));
            for path in [&dataset.file].into_iter().chain(&dataset.schema) {
                source(self, line, &name, path);
            }
        }

        let tools: Vec<&str> = config.tools.iter().map(|t| t.name.as_str()).collect();
        // What a step may read. The paper's own files come after every step.
        let mut readable: Vec<&str> = config
            .datasets
            .iter()
            .map(|d| &d.out)
            .chain(config.steps.iter().flat_map(|s| &s.outputs))
            .map(|o| o.path.as_str())
            .collect();
        if paper.references.is_some() {
            readable.push(BIBLIOGRAPHY);
        }
        for step in &config.steps {
            let name = named("step", &step.name);
            if step.name.starts_with("typst:") || step.name == "bib:references" {
                self.say(
                    step.line,
                    format!("{name}: this name belongs to the build itself"),
                );
            }
            if step.name.contains(['\t', '\n']) || step.name.is_empty() {
                self.say(
                    step.line,
                    format!("{name}: a name cannot be empty or hold a tab or new line"),
                );
            }
            for tool in step.tools.iter().filter(|t| !tools.contains(&t.as_str())) {
                self.unknown(step.line, &format!("{name}: unknown tool"), tool, &tools);
            }
            if let Err(message) = action::uses_placeholders(&step.run, step.outputs.len()) {
                let message = message.replace("matching -o", "matching out");
                self.say(step.line, format!("{name}: {message}"));
            }
            for path in step.reads() {
                if !path.starts_with("build/") {
                    if !plain(path) {
                        let rule = "must be a path inside the project, without . or .. parts";
                        self.say(step.line, format!("{name}: the input {path:?} {rule}"));
                    } else if !exists(path) {
                        self.say(step.line, format!("{name}: no such file: {path}"));
                    }
                } else if !readable.contains(&path.as_str()) {
                    self.unknown(
                        step.line,
                        &format!("{name}: no step makes"),
                        path,
                        &readable,
                    );
                }
            }
        }
        if self.problems.is_empty() {
            self.cycles(config);
        }
    }

    /// Remove the steps whose inputs can all be made until none is left. What
    /// remains waits for itself.
    fn cycles(&mut self, config: &Config) {
        let mut waiting: Vec<&Step> = config.steps.iter().collect();
        loop {
            let unmade: BTreeSet<&String> = waiting
                .iter()
                .flat_map(|s| &s.outputs)
                .map(|o| &o.path)
                .collect();
            let before = waiting.len();
            let blocked = |s: &&Step| s.reads().any(|path| unmade.contains(path));
            waiting = waiting.iter().copied().filter(blocked).collect();
            if waiting.is_empty() {
                return;
            }
            if waiting.len() == before {
                break;
            }
        }
        let names: Vec<String> = waiting.iter().map(|s| format!("\"{}\"", s.name)).collect();
        self.say(
            waiting[0].line,
            format!(
                "these steps wait for each other's outputs: {}",
                names.join(", ")
            ),
        );
    }
}

/// A relative path with nothing to resolve in it, so that it has one spelling.
fn plain(path: &str) -> bool {
    !path.contains(['\t', '\n']) && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

/// Files the build and the checks keep for themselves.
fn reserved(path: &str) -> bool {
    let name = path.trim_start_matches("build/");
    name.starts_with('.')
        || ["findings/", "preview/"]
            .iter()
            .any(|dir| name.starts_with(dir))
        || [
            "facts.json",
            "facts.json.err",
            "facts.json.rc",
            "kat.json",
            "verify.json",
            "build.log",
        ]
        .contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "[paper]\nsource = \"p.typ\"\n[dataset.d]\nfile = \"d.csv\"\nout = \"build/d.csv\"\n\
                         [tool.awk]\nversion = [\"awk\", \"--version\"]\n";

    /// The problems with some steps added to a good start (7 lines), as LINE: MESSAGE.
    fn problems(steps: &str) -> Vec<String> {
        let exists = |path: &str| ["p.typ", "d.csv", "s.awk"].contains(&path);
        match Config::parse(&format!("{START}{steps}"), &exists) {
            Ok(_) => Vec::new(),
            Err(all) => all
                .iter()
                .map(|p| format!("{}: {}", p.line, p.message))
                .collect(),
        }
    }

    fn step(name: &str, reads: &str, path: &str) -> String {
        format!(
            "[step.{name}]\nrun = [\"cat\"]\nstdin = \"{reads}\"\nout = {{ path = \"{path}\", key = \"{name}\" }}\n"
        )
    }

    #[test]
    fn a_good_description() {
        assert!(problems(&step("a", "build/d.csv", "build/a")).is_empty());
        let many = "[step.b]\nrun = [\"x\", \"{out1}\", \"{out2}\"]\ninputs = [\"s.awk\"]\ntools = [\"awk\"]\nparams = { n = \"1\" }\n\
                    [[step.b.out]]\npath = \"build/1\"\n[[step.b.out]]\npath = \"build/2\"\nkey = \"m\"\nmetrics = true\n";
        assert!(problems(many).is_empty(), "{:?}", problems(many));
    }

    #[test]
    fn every_mistake_has_a_line_and_all_are_reported() {
        let is = |steps: &str, wanted: &[&str]| assert_eq!(problems(steps), wanted);
        is(
            "[step.a]\nrun = [\"cat\"]\ninput = [\"s.awk\"]\nout = { path = \"build/a\" }\n[step.b]\nrun = \"cat\"\n",
            &[
                "10: step \"a\": unknown field \"input\"; did you mean \"inputs\"?; known: run, stdin, inputs, tools, params, out, isolate",
                "12: step \"b\": out must be a table, such as { path = \"build/fig.svg\", key = \"fig\" }",
                "13: step \"b\": run must be a list of texts, such as [\"a\", \"b\"]",
                "13: step \"b\": run must be a command, such as [\"python3\", \"plots/fig.py\"]",
            ],
        );
        is(
            &(step("a", "build/e.csv", "build/a") + &step("b", "gone.txt", "build/b")),
            &[
                "8: step \"a\": no step makes \"build/e.csv\"; did you mean \"build/d.csv\"?; known: build/d.csv, build/a, build/b",
                "12: step \"b\": no such file: gone.txt",
            ],
        );
        is(
            &(step("a", "s.awk", "build/a") + &step("b", "s.awk", "build/a")),
            &["12: step \"b\": build/a is already made by step \"a\""],
        );
        is(
            &step("d", "s.awk", "build/x"),
            &["8: step \"d\": the key \"d\" already belongs to dataset \"d\""],
        );
        is(
            &step("a", "s.awk", "out/a"),
            &["8: step \"a\": the output \"out/a\" must be a plain path under build/"],
        );
        is(
            &step("a", "s.awk", "build/../a"),
            &["8: step \"a\": the output \"build/../a\" must be a plain path under build/"],
        );
        is(
            &step("a", "s.awk", "build/paper.pdf").replace("paper", "p"),
            &["8: step \"a\": build/p.pdf is already made by the build itself"],
        );
        is(
            &(step("a", "build/b", "build/a")
                + &step("b", "build/a", "build/b")
                + &step("c", "build/a", "build/c")),
            &["8: these steps wait for each other's outputs: \"a\", \"b\", \"c\""],
        );
        is(
            &(step("a", "s.awk", "build/a").replace("\"cat\"", "\"cat\", \"{out2}\"")
                + "tools = [\"akw\"]\n"),
            &[
                "8: step \"a\": unknown tool \"akw\"; did you mean \"awk\"?; known: awk",
                "8: step \"a\": placeholder {out2} has no matching out (1 declared)",
            ],
        );
        is("[step.a\n", &["8: invalid table header\nexpected `.`, `]`"]);
        is(
            "[step.a]\nrun = [\"x\"]\nparams = { n = 1 }\nout = { path = \"build/a\", metrics = true }\n",
            &[
                "10: step \"a\": params must be text in quotes, also for numbers",
                "11: step \"a\": out: metrics must be false, or the output needs a key",
            ],
        );
    }
}
