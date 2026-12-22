//! What the checks need to know about the document.
//!
//! `gate/facts.typ` is the same Typst expression that `bin/verify-manuscript`
//! passes to `typst eval`. Here it runs against the document that was already
//! laid out for the PDF, so no second layout is needed.

use typst::World;
use typst::comemo::Track;
use typst::engine::Sink;
use typst::foundations::{Context, Output, Scope, StyleChain};
use typst::introspection::Introspector;
use typst::routines::SpanMode;
use typst::syntax::{Span, SyntaxMode};

use crate::compile::{self, CompileError, Paper, checked};
use crate::gate::evaluation::{Evaluation, QUERY};
use crate::world::ProjectWorld;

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

/// Lay the document out and collect what the checks need, as the gate reads it
/// from the `typst` program. The paper is returned too, so that a caller can
/// export it without laying it out again.
pub fn evaluate(world: &ProjectWorld) -> (Evaluation, Option<Paper>) {
    let failed = |error: CompileError| Evaluation {
        code: 1,
        facts: Vec::new(),
        messages: error.0,
    };
    let paper = match compile::compile(world) {
        Ok(paper) => paper,
        Err(error) => return (failed(error), None),
    };
    let evaluation = match collect(world, &paper) {
        Ok(facts) => Evaluation {
            code: 0,
            facts: facts.to_string().into_bytes(),
            messages: compile::render(world, &paper.warnings),
        },
        Err(error) => failed(error),
    };
    (evaluation, Some(paper))
}
