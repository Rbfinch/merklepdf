//! Who has signed the paper, and whether the paper says so.

use serde_json::Value;

use super::report::{Finding, Severity, Stop};
use super::{Gate, list};
use crate::signatures::{Signatures, State};

/// Check 17: every signature is right, the paper shows how far it is, and with
/// `mpdf verify --signed` every listed author has signed it as it is.
pub fn check(gate: &mut Gate) -> Result<Option<(Value, String)>, Stop> {
    let found = match &gate.settings.signatures {
        Ok(None) => return Ok(None),
        Ok(Some(found)) => found,
        Err(message) => return gate.report.stop("setup", message.clone()),
    };
    for wrong in &found.wrong {
        let finding = Finding::new("signature", &wrong.file, &wrong.message);
        gate.report.error(finding);
    }
    let line = describe(found);
    if found.state != State::Signed {
        let strict = gate.settings.signed;
        let message = format!("the paper is a draft: {line}");
        let finding = Finding::new("unsigned", found.state.name(), message);
        // A paper that names no author yet has nobody to wait for.
        if strict {
            gate.report.error(finding);
        } else if !found.authors.is_empty() {
            gate.report.add(Severity::Note, finding);
        }
    }
    let shown = list(gate.facts, "signed");
    if shown.len() != 1 || shown[0] != found.input().as_str() {
        let message = match shown {
            [] => "the paper does not show whether it is signed".to_string(),
            _ => format!("the paper does not show the state it has: {line}"),
        };
        gate.report.error(Finding::new("sign-state", "", message));
    }
    let short = match found.state {
        State::Signed => format!("signed by {}", names(found)),
        _ => format!("draft ({line})"),
    };
    Ok(Some((found.json(), short)))
}

fn names(found: &Signatures) -> String {
    let names: Vec<&str> = found.good.iter().map(|s| s.author.name.as_str()).collect();
    names.join(", ")
}

/// Who and what is missing.
fn describe(found: &Signatures) -> String {
    let missing = found.missing().join(", ");
    match found.state {
        State::Signed => format!("signed by {}", names(found)),
        State::Partly => format!("signed by {}, but not yet by {missing}", names(found)),
        State::Changed if found.changed.is_empty() => {
            "its signatures are for another record of it".into()
        }
        State::Changed => format!("changed since it was signed: {}", found.changed.join(", ")),
        State::Draft if found.authors.is_empty() => "no author is listed yet".into(),
        State::Draft => format!("not signed by {missing}"),
    }
}
