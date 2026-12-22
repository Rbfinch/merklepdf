//! Writes JSON exactly as `jq -S .` does: two spaces, sorted keys, and jq's
//! choice of escapes. The manifest and the reports are compared byte for byte,
//! so this must not depend on how `serde_json` was built (another crate can
//! change the order it keeps keys in).

use serde_json::Value;

/// The value as text, with a final newline.
pub fn pretty(value: &Value) -> String {
    let mut text = String::new();
    write(value, 0, &mut text);
    text.push('\n');
    text
}

fn write(value: &Value, depth: usize, out: &mut String) {
    let line = |out: &mut String, depth: usize| {
        out.push('\n');
        out.extend(std::iter::repeat_n("  ", depth));
    };
    match value {
        Value::String(text) => string(text, out),
        Value::Array(items) if !items.is_empty() => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                line(out, depth + 1);
                write(item, depth + 1, out);
            }
            line(out, depth);
            out.push(']');
        }
        Value::Object(fields) if !fields.is_empty() => {
            let mut fields: Vec<_> = fields.iter().collect();
            fields.sort_by_key(|(key, _)| *key);
            out.push('{');
            for (i, (key, item)) in fields.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                line(out, depth + 1);
                string(key, out);
                out.push_str(": ");
                write(item, depth + 1, out);
            }
            line(out, depth);
            out.push('}');
        }
        // Numbers, true, false, null, [] and {}.
        other => out.push_str(&other.to_string()),
    }
}

fn string(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if c < ' ' || c == '\u{7f}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_jq() {
        let value = serde_json::json!({
            "b": [], "a": {"z": 1, "é": null, "y": [true, {}]}, "B": "\u{7f}\u{1}\u{2028}😀\u{8}\u{c}/\"\\",
        });
        let wanted = "{\n  \"B\": \"\\u007f\\u0001\u{2028}😀\\b\\f/\\\"\\\\\",\n  \"a\": {\n    \"y\": [\n      true,\n      {}\n    ],\n    \"z\": 1,\n    \"é\": null\n  },\n  \"b\": []\n}\n";
        assert_eq!(pretty(&value), wanted);
    }
}
