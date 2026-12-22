//! Suggests the name that was probably meant.

/// The closest candidate by edit distance, if it is close enough to suggest.
pub fn nearest<'a>(key: &str, candidates: &'a [String]) -> Option<&'a str> {
    let lower = |s: &str| s.to_ascii_lowercase().chars().collect::<Vec<_>>();
    let wanted = lower(key);
    let (distance, best) = candidates
        .iter()
        .map(|c| (edit_distance(&wanted, &lower(c)), c))
        .min_by_key(|(distance, _)| *distance)?;
    (distance <= (wanted.len() / 3).max(2)).then_some(best.as_str())
}

fn edit_distance(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, y) in b.iter().enumerate() {
            let change = previous[j] + usize::from(x != y);
            current.push(change.min(previous[j + 1] + 1).min(current[j] + 1));
        }
        previous = current;
    }
    previous[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_only_close_keys() {
        let known = ["mean", "slope", "slope_alpha"].map(String::from);
        assert_eq!(nearest("slop", &known), Some("slope"));
        assert_eq!(nearest("Slope_alhpa", &known), Some("slope_alpha"));
        assert_eq!(nearest("temperature", &known), None);
    }
}
