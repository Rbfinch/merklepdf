//! Values with an interval, phrases made from values, and the passages that
//! citations rely on.
//!
//! What belongs to a metric has its key, a dot and a name: `slope.low` and
//! `slope.high` are the ends of the interval of `slope`.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::report::{Finding, Severity};
use super::{Gate, entries, list, number, text, tidy};

/// Check 16: Every value lies in its own interval, in the same unit, and a cited
/// value that has an interval is cited with it somewhere.
pub fn check(gate: &mut Gate, cited: &[&str]) {
    let metrics = &gate.manifest["metrics"];
    // #direction() cites the ends of an interval too, but does not print them.
    let printed = |key: &str| {
        let refs = list(gate.facts, "refs").iter();
        let all = refs.filter(|r| text(r, "kind") == "metric" && text(r, "key") == key);
        let phrases = list(gate.facts, "phrases").iter();
        let unseen = phrases.flat_map(|p| list(p, "keys")).filter(|k| *k == key);
        all.count() > unseen.count()
    };
    for (key, metric) in entries(metrics) {
        let (low, high) = (format!("{key}.low"), format!("{key}.high"));
        let (Some(from), Some(to)) = (metrics.get(&low), metrics.get(&high)) else {
            continue;
        };
        let page = gate.page(key);
        let shown = [from, metric, to].map(|m| text(m, "value"));
        let interval = format!("{} to {}", shown[0], shown[2]);
        let numbers = shown.map(|value| value.parse::<f64>().ok().filter(|n| n.is_finite()));
        let units = [from, metric, to].map(|m| text(m, "unit"));
        let problem = match numbers {
            [Some(a), Some(value), Some(b)] if a <= value && value <= b => None,
            [Some(_), Some(_), Some(_)] => Some(format!(
                "metric '{key}' = {} lies outside its interval, {interval}",
                shown[1]
            )),
            _ => Some(format!(
                "metric '{key}' = {} and its interval, {interval}, are not all numbers",
                shown[1]
            )),
        };
        if let Some(message) = problem {
            let finding = Finding::new("estimate", key, message).values(&interval, shown[1]);
            gate.report.error(finding.page(&page));
        }
        if units[0] != units[1] || units[2] != units[1] {
            let message = format!(
                "metric '{key}' is in '{}', but its interval is in '{}' and '{}'",
                units[1], units[0], units[2]
            );
            let finding = Finding::new("estimate", key, message)
                .values(units[1], &format!("{} and {}", units[0], units[2]));
            gate.report.error(finding.page(&page));
        }
        if cited.contains(&key.as_str()) && !(printed(&low) && printed(&high)) {
            let message = format!("metric '{key}' is cited without its interval, {interval}");
            let finding = Finding::new("estimate-alone", key, message).page(&page);
            gate.report.add(Severity::Note, finding);
        }
    }
}

/// The words of each phrase that `mpdf.typ` made from values, for the lock: what
/// it says about which metrics.
pub fn phrases(facts: &Value) -> Vec<(String, String)> {
    joined(list(facts, "phrases").iter().map(|phrase| {
        let keys = list(phrase, "keys").iter().filter_map(Value::as_str);
        // The ends of an interval go with the value.
        let keys = keys.take(if text(phrase, "kind") == "direction" {
            1
        } else {
            2
        });
        let keys: Vec<&str> = keys.collect();
        let key = format!("{} {}", text(phrase, "kind"), keys.join(" "));
        (key, tidy(text(phrase, "shown")))
    }))
}

/// The passages of each reference, for the lock.
pub fn passages(facts: &Value) -> Vec<(String, String)> {
    joined(list(facts, "passages").iter().map(|passage| {
        let place = tidy(text(passage, "where"));
        let mut quote = format!("\"{}\"", tidy(text(passage, "passage")).trim());
        if !place.is_empty() {
            quote += &format!(" ({place})");
        }
        (text(passage, "key").to_string(), quote)
    }))
}

/// A line of the lock for each key, whatever the number of values.
fn joined(items: impl Iterator<Item = (String, String)>) -> Vec<(String, String)> {
    let mut all: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (key, value) in items {
        all.entry(key).or_default().insert(value);
    }
    let join = |values: BTreeSet<String>| values.into_iter().collect::<Vec<_>>().join(" | ");
    all.into_iter().map(|(key, v)| (key, join(v))).collect()
}

/// The passages for the report, in the order of the paper.
pub fn passage_list(facts: &Value) -> Vec<Value> {
    let passages = list(facts, "passages").iter();
    let shown = passages.map(|passage| {
        json!({
            "key": passage["key"], "passage": passage["passage"], "where": passage["where"],
            "page": number(passage, "page"),
        })
    });
    shown.collect()
}
