//! The limits a metrics table can declare for a value.
//!
//! A space-separated list of: `int`, `>=N`, `>N`, `<=N`, `<N`, `[A,B]`,
//! `(A,B)`, `[A,B)`, `(A,B]`. An empty side is unbounded. An empty list or `-`
//! means no limit.

/// What is wrong with one limit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Problem<'a> {
    /// It is not one of the forms above.
    Malformed(&'a str),
    /// The value breaks it.
    Broken(&'a str),
}

/// Check a value against its limits.
pub fn check<'a>(value: &str, limits: &'a str) -> Vec<Problem<'a>> {
    let value = (value, number(value));
    limits
        .split([' ', '\t'])
        .filter(|limit| !matches!(*limit, "" | "-"))
        .filter_map(|limit| match holds(value, limit) {
            None => Some(Problem::Malformed(limit)),
            Some(false) => Some(Problem::Broken(limit)),
            Some(true) => None,
        })
        .collect()
}

/// Whether the value meets one limit. `None` when the limit is malformed.
fn holds((text, value): (&str, Option<f64>), limit: &str) -> Option<bool> {
    if limit == "int" {
        let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
        return Some(!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()));
    }
    let within = |test: &dyn Fn(f64) -> bool| Some(value.is_some_and(test));
    if let Some(bound) = limit.strip_prefix(">=") {
        let bound = number(bound)?;
        return within(&|v| v >= bound);
    }
    if let Some(bound) = limit.strip_prefix("<=") {
        let bound = number(bound)?;
        return within(&|v| v <= bound);
    }
    if let Some(bound) = limit.strip_prefix('>') {
        let bound = number(bound)?;
        return within(&|v| v > bound);
    }
    if let Some(bound) = limit.strip_prefix('<') {
        let bound = number(bound)?;
        return within(&|v| v < bound);
    }
    let inside = limit.strip_prefix(['[', '('])?.strip_suffix([']', ')'])?;
    let (low, high) = inside
        .split_once(',')
        .filter(|(_, high)| !high.contains(','))?;
    // An empty side is unbounded.
    let bound = |side: &str| match side {
        "" => Some(None),
        side => number(side).map(Some),
    };
    let (low, high) = (bound(low)?, bound(high)?);
    within(&|v| {
        low.is_none_or(|low| {
            if limit.starts_with('[') {
                v >= low
            } else {
                v > low
            }
        }) && high.is_none_or(|high| {
            if limit.ends_with(']') {
                v <= high
            } else {
                v < high
            }
        })
    })
}

/// A decimal number, with an optional sign and exponent. Unlike Rust's own
/// parser this refuses words such as `inf`.
fn number(text: &str) -> Option<f64> {
    let digits = text.bytes().any(|b| b.is_ascii_digit());
    let allowed = |b: u8| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.' | b'e' | b'E');
    text.parse()
        .ok()
        .filter(|_| digits && text.bytes().all(allowed))
}

#[cfg(test)]
mod tests {
    use super::*;
    use Problem::*;

    #[test]
    fn every_form() {
        for (value, limits) in [
            ("3", "int >=3 <=3 >2 <4"),
            ("-0.5", "[-1,1] (-1,0) [,0]"),
            ("1e3", ">999.9"),
            ("5", ""),
            ("words", "-"),
            ("+7", "int"),
            (".5", "(0,1) [0.5,) (,0.5]"),
        ] {
            assert_eq!(check(value, limits), [], "{value} {limits}");
        }
        assert_eq!(
            check("1", ">1 [2,3] (1,2) [0,1) <1"),
            [
                Broken(">1"),
                Broken("[2,3]"),
                Broken("(1,2)"),
                Broken("[0,1)"),
                Broken("<1")
            ]
        );
        assert_eq!(check("1.0", "int"), [Broken("int")]);
        assert_eq!(
            check("abc", "int [,] >0"),
            [Broken("int"), Broken("[,]"), Broken(">0")]
        );
        assert_eq!(
            check("1", ">=x positive [1;2] [1,2,3] >inf >="),
            [
                Malformed(">=x"),
                Malformed("positive"),
                Malformed("[1;2]"),
                Malformed("[1,2,3]"),
                Malformed(">inf"),
                Malformed(">=")
            ]
        );
    }
}
