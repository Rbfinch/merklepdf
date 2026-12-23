//! merklepdf: papers whose every number and figure can be traced.
//!
//! - [`action`], [`put`], [`store`], [`findings`]: the provenance store and
//!   the steps recorded in it.
//! - [`manifest`], [`gate`]: the file the paper reads its values from, and the
//!   checks that decide whether the paper is verified.
//! - [`review`]: shows what only a person can judge, and what is new in it.
//! - [`signatures`], [`sign`]: who has signed a paper, and signing it.
//! - [`reproduce`]: runs every step again and compares the results.
//! - [`init`]: starts a new paper.
//! - [`config`], [`project`], [`runner`]: build and verify a project described
//!   by `mpdf.toml`.
//! - [`watch`], [`compile`], [`facts`], [`world`] (feature `paper`): show a
//!   draft of the paper and check it after every save, with Typst linked as a
//!   library.

pub mod action;
pub mod bibliography;
pub mod config;
pub mod contract;
pub mod crate_;
pub mod findings;
pub mod gate;
pub mod init;
pub mod json;
pub mod known;
pub mod limits;
pub mod manifest;
pub mod nearest;
pub mod project;
pub mod put;
pub mod references;
pub mod reproduce;
pub mod review;
pub mod runner;
pub mod sign;
pub mod signatures;
pub mod store;

#[cfg(feature = "paper")]
pub mod compile;
#[cfg(feature = "paper")]
pub mod facts;
#[cfg(feature = "paper")]
pub mod watch;
#[cfg(feature = "paper")]
pub mod world;
