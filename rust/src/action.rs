//! What identifies a step: the action hash, and output placeholders.
//!
//! The action hash decides whether a cached result can be reused, so its text
//! must never change: every result in every existing store would be made again.
//! `bin/audit` works it out on its own, from the same text.

/// One output of a step.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    pub path: String,
    pub key: Option<String>,
    pub media_type: String,
}

/// An input file as it was when the step was set up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub path: String,
    pub hash: String,
    pub size: u64,
}

/// Sort inputs and drop repeats, as `sort -u` does on `path TAB hash TAB size`
/// lines. The order also numbers the inputs in the store.
pub fn sort_inputs(inputs: &mut Vec<Input>) {
    inputs.sort_by_cached_key(|i| format!("{}\t{}\t{}", i.path, i.hash, i.size).into_bytes());
    inputs.dedup();
}

/// Parameter lines, sorted and without repeats. A value with newlines counts
/// as several lines.
pub fn param_lines(params: &[String]) -> Vec<&str> {
    let mut lines: Vec<&str> = params.iter().flat_map(|p| p.split('\n')).collect();
    lines.sort_unstable();
    lines.dedup();
    lines
}

/// The text whose hash identifies the action. `inputs` must be sorted.
pub fn text(
    step: &str,
    args: &[String],
    outputs: &[Output],
    inputs: &[Input],
    params: &[String],
) -> String {
    let mut text = format!("prov-action-v2\nstep={step}\n");
    for arg in args {
        text += &format!("arg={arg}\n");
    }
    for (i, output) in outputs.iter().enumerate() {
        text += &format!("out{}={}\n", i + 1, output.path);
    }
    for input in inputs {
        text += &format!("in={}\t{}\n", input.path, input.hash);
    }
    for line in param_lines(params) {
        text += &format!("param={line}\n");
    }
    text
}

/// Whether the arguments name outputs with `{out}` or `{outN}`. Other text in
/// braces, such as `{output}`, is left alone.
pub fn uses_placeholders(args: &[String], outputs: usize) -> Result<bool, String> {
    let mut found = false;
    for arg in args {
        let mut rest = arg.as_str();
        while let Some((_, after)) = rest.split_once("{out") {
            let Some((name, tail)) = after.split_once('}') else {
                break;
            };
            rest = tail;
            if name.is_empty() {
                found = true;
            } else if name.bytes().all(|b| b.is_ascii_digit()) {
                if !name
                    .parse()
                    .is_ok_and(|n: usize| (1..=outputs).contains(&n))
                {
                    return Err(format!(
                        "placeholder {{out{name}}} has no matching -o ({outputs} declared)"
                    ));
                }
                found = true;
            }
        }
    }
    if !found && outputs > 1 {
        return Err(format!(
            "a step with {outputs} outputs must write them through \
             {{out1}}..{{out{outputs}}} placeholders"
        ));
    }
    Ok(found)
}

/// Replace the placeholders in one argument by the temporary paths.
pub fn fill(arg: &str, paths: &[String]) -> String {
    let mut arg = arg.to_string();
    for (i, path) in paths.iter().enumerate() {
        arg = arg.replace(&format!("{{out{}}}", i + 1), path);
    }
    arg.replace("{out}", &paths[0])
}

/// The extension a temporary output keeps, with its dot, so that tools can
/// tell the format from the name. A name such as `.profile` has none.
pub fn extension(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name.rfind('.') {
        Some(0) | None => "",
        Some(dot) => &name[dot..],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    fn input(path: &str) -> Input {
        Input {
            path: path.into(),
            hash: "0".repeat(64),
            size: 1,
        }
    }

    #[test]
    fn inputs_sort_with_their_separator() {
        // A tab sorts before '.', and a space after the tab.
        let mut inputs = vec![input("a.b"), input("a b"), input("a"), input("a")];
        sort_inputs(&mut inputs);
        let paths: Vec<&str> = inputs.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(paths, ["a", "a b", "a.b"]);
    }

    #[test]
    fn placeholders() {
        assert_eq!(uses_placeholders(&strings(&["x", "{out}"]), 1), Ok(true));
        assert_eq!(uses_placeholders(&strings(&["a{out2}b"]), 2), Ok(true));
        assert_eq!(
            uses_placeholders(&strings(&["{output} {out"]), 1),
            Ok(false)
        );
        assert!(uses_placeholders(&strings(&["{out3}"]), 2).is_err());
        assert!(uses_placeholders(&strings(&["{out0}"]), 2).is_err());
        assert!(uses_placeholders(&strings(&["echo"]), 2).is_err());
        let paths = strings(&["t/1.svg", "t/2.pdf"]);
        assert_eq!(
            fill("{out}:{out1}:{out2}:{outer}", &paths),
            "t/1.svg:t/1.svg:t/2.pdf:{outer}"
        );
    }

    #[test]
    fn extensions() {
        let cases = [
            ("build/fig.svg", ".svg"),
            ("a.b/c", ""),
            (".profile", ""),
            ("x.tar.gz", ".gz"),
        ];
        for (path, expected) in cases {
            assert_eq!(extension(path), expected, "{path}");
        }
    }
}
