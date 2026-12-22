//! Command line for the trial.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use prov_pdf::world::{Options, ProjectWorld};
use prov_pdf::{compile, facts, sentences, verify};

const USAGE: &str = "usage: prov-pdf [--root DIR] [--doc FILE] [--claim-marks] COMMAND
  compile OUTDIR   write the PDF and HTML to OUTDIR
  facts            print what the checks need from the document (JSON)
  verify           check the document (a subset of the gate) and print JSON
  sentences        list each sentence and what it is anchored to (JSON)
  bench RUNS       time repeated edits in one process";

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(message) => {
            eprintln!("prov-pdf: {message}");
            ExitCode::from(2)
        }
    }
}

fn run() -> Result<bool, String> {
    let mut root = PathBuf::from(".");
    let mut document = "manuscript/paper.typ".to_string();
    let mut claim_marks = false;
    let mut words = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value\n{USAGE}"));
        match arg.as_str() {
            "--root" => root = value()?.into(),
            "--doc" => document = value()?,
            "--claim-marks" => claim_marks = true,
            _ => words.push(arg),
        }
    }
    let options = Options {
        font_dir: ProjectWorld::default_font_dir(&root),
        root: root.clone(),
        document: document.clone(),
        claim_marks,
    };
    let world = ProjectWorld::new(&options)?;
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    let show = |json: serde_json::Result<String>| -> Result<(), String> {
        println!("{}", json.map_err(|e| e.to_string())?);
        Ok(())
    };
    match words.as_slice() {
        ["compile", out] => {
            let out = PathBuf::from(out);
            let stem = PathBuf::from(&document).with_extension("");
            let stem = out.join(stem.file_name().ok_or("the document has no name")?);
            let paper = compile::compile(&world).map_err(|e| e.0)?;
            let pdf = compile::pdf(&world, &paper).map_err(|e| e.0)?;
            let html = compile::html(&world).map_err(|e| e.0)?;
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            std::fs::write(stem.with_extension("pdf"), pdf).map_err(|e| e.to_string())?;
            std::fs::write(stem.with_extension("html"), html).map_err(|e| e.to_string())?;
            Ok(true)
        }
        ["facts"] => {
            let paper = compile::compile(&world).map_err(|e| e.0)?;
            show(serde_json::to_string(
                &facts::collect(&world, &paper).map_err(|e| e.0)?,
            ))?;
            Ok(true)
        }
        ["verify"] => {
            let (report, _) = verify::run(&world, &root, &document);
            show(serde_json::to_string_pretty(&report))?;
            Ok(report.ok)
        }
        ["sentences"] => {
            let source = world.document()?;
            show(serde_json::to_string_pretty(&sentences::classify(&source)))?;
            Ok(true)
        }
        ["bench", runs] => {
            bench(world, &root, &document, runs.parse().map_err(|_| USAGE)?)?;
            Ok(true)
        }
        _ => Err(USAGE.into()),
    }
}

/// Edit the first paragraph in memory, differently each time, and time the
/// response. The files on disk are not touched.
fn bench(
    mut world: ProjectWorld,
    root: &std::path::Path,
    document: &str,
    runs: usize,
) -> Result<(), String> {
    let source = world.document()?;
    let text = source.text().to_string();
    let heading = text.find("\n= ").ok_or("the document has no heading")?;
    let at = heading
        + text[heading..]
            .find("\n\n")
            .ok_or("the document has no text")?
        + 2;

    let mut times: [Vec<Duration>; 4] = Default::default();
    for run in 0..=runs {
        let word: String = run
            .to_string()
            .bytes()
            .map(|d| char::from(b'a' + d - b'0'))
            .collect();
        world.set_draft(format!("{}Edit{word} {}", &text[..at], &text[at..]));
        let start = Instant::now();
        let (report, paper) = verify::run(&world, root, document);
        let checked = start.elapsed();
        if !report.ok {
            return Err("the document has errors; run verify".into());
        }
        let paper = paper.ok_or("the document did not compile")?;
        let start = Instant::now();
        compile::pdf(&world, &paper).map_err(|e| e.0)?;
        let pdf = start.elapsed();
        let start = Instant::now();
        compile::html(&world).map_err(|e| e.0)?;
        let html = start.elapsed();
        compile::forget_unused();
        if run == 0 {
            println!("first run: check {checked:.1?}, PDF {pdf:.1?}, HTML {html:.1?}");
        } else {
            let all = checked + pdf + html;
            for (list, time) in times.iter_mut().zip([checked, pdf, html, all]) {
                list.push(time);
            }
        }
    }
    println!("after an edit, {runs} runs:");
    for (name, list) in ["check (with layout)", "PDF", "HTML", "all"]
        .iter()
        .zip(&mut times)
    {
        list.sort();
        if let (Some(low), Some(high)) = (list.first(), list.last()) {
            let median = list[list.len() / 2];
            println!("  {name:<20} median {median:.1?} ({low:.1?} to {high:.1?})");
        }
    }
    Ok(())
}
