//! Provenance PDF in Rust: a trial.
//!
//! It answers whether the engine can be ported with Typst linked as a
//! library. It reads an existing project and never writes to its store. See
//! `TRIAL.md` for the results. The shell version remains the real gate.

pub mod compile;
pub mod facts;
pub mod sentences;
pub mod store;
pub mod verify;
pub mod world;
