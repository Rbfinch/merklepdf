//! Provenance PDF in Rust, in progress.
//!
//! - [`action`], [`put`], [`store`], [`findings`]: the provenance store and
//!   `cas-put`. They share stores and cached results with the shell version.
//! - [`config`], [`project`], [`runner`]: build and verify a project described
//!   by `prov.toml`, without Make.
//! - The other modules (feature `paper`) compile and check the paper with
//!   Typst linked as a library. They are still a trial: see `TRIAL.md`.

pub mod action;
pub mod config;
pub mod findings;
pub mod nearest;
pub mod project;
pub mod put;
pub mod runner;
pub mod store;

#[cfg(feature = "paper")]
pub mod compile;
#[cfg(feature = "paper")]
pub mod facts;
#[cfg(feature = "paper")]
pub mod sentences;
#[cfg(feature = "paper")]
pub mod verify;
#[cfg(feature = "paper")]
pub mod world;
