//! What the checks need to know about the document.
//!
//! `facts.typ` is the same Typst expression that `bin/verify-manuscript`
//! passes to `typst eval`. Here it runs against the document that was already
//! laid out for the PDF, so no second layout is needed.

use typst::comemo::Track;
use typst::engine::Sink;
use typst::foundations::{Context, Output, Scope, StyleChain};
use typst::introspection::Introspector;
use typst::routines::SpanMode;
use typst::syntax::{Span, SyntaxMode};
use typst::{World, WorldExt};

use crate::compile::{CompileError, Paper, checked};
use crate::world::ProjectWorld;

/// The query, kept identical to the one in the shell version (see the tests).
pub const QUERY: &str = include_str!("facts.typ");

/// The same JSON as `build/facts.json`.
pub fn collect(world: &ProjectWorld, paper: &Paper) -> Result<serde_json::Value, CompileError> {
    let library = world.library();
    let world_ref: &dyn World = world;
    let introspector: &dyn Introspector = Output::introspector(&paper.document);
    let value = checked(
        world,
        typst_eval::eval_string(
            world_ref.track(),
            library,
            Sink::new().track_mut(),
            introspector.track(),
            Context::new(None, Some(StyleChain::new(&library.styles))).track(),
            QUERY.trim_end(),
            SpanMode::Uniform(Span::detached()),
            SyntaxMode::Code,
            Scope::default(),
        ),
    )?;
    serde_json::to_value(value).map_err(|e| CompileError(e.to_string()))
}

/// Typst's warnings as `(file:line:column, message)`.
pub fn warnings(world: &ProjectWorld, paper: &Paper) -> Vec<(String, String)> {
    paper
        .warnings
        .iter()
        .map(|warning| {
            let place = || {
                let source = world.source(warning.span.id()?).ok()?;
                let start = world.range(warning.span)?.start;
                let (line, column) = source.lines().byte_to_line_column(start)?;
                let id = source.id();
                let file = id.vpath().get_without_slash();
                // Typst prints lines from 1 but columns from 0.
                Some(format!("{file}:{}:{column}", line + 1))
            };
            (
                place().unwrap_or_else(|| "-".into()),
                warning.message.to_string(),
            )
        })
        .collect()
}
