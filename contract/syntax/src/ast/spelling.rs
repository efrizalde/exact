//! The spelling a refusal suggests for a name it does not know.

/// The one candidate a misspelled `name` most plausibly meant: the same
/// letters in another case, else one spelling edit away. `None` when no
/// candidate fits or two different ones do — a refusal never guesses.
pub fn suggestion<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str> + Clone,
) -> Option<&'a str> {
    let unique = |fits: &dyn Fn(&str) -> bool| {
        let mut found = None;
        for candidate in candidates.clone() {
            if candidate != name && fits(candidate) {
                if found.is_some_and(|f| f != candidate) {
                    return Err(());
                }
                found = Some(candidate);
            }
        }
        Ok(found)
    };
    match unique(&|c| c.eq_ignore_ascii_case(name)) {
        Ok(Some(found)) => Some(found),
        Err(()) => None,
        Ok(None) => unique(&|c| one_spelling_edit(name.as_bytes(), c.as_bytes()))
            .ok()
            .flatten(),
    }
}

/// One ASCII insertion, deletion, substitution, or adjacent transposition.
pub fn one_spelling_edit(a: &[u8], b: &[u8]) -> bool {
    if !a.is_ascii()
        || !b.is_ascii()
        || a.len() > 64
        || b.len() > 64
        || a.len().abs_diff(b.len()) > 1
        || a == b
    {
        return false;
    }
    let i = a.iter().zip(b).take_while(|(a, b)| a == b).count();
    match a.len().cmp(&b.len()) {
        std::cmp::Ordering::Less => a[i..] == b[i + 1..],
        std::cmp::Ordering::Greater => a[i + 1..] == b[i..],
        std::cmp::Ordering::Equal => {
            a[i + 1..] == b[i + 1..]
                || (i + 1 < a.len()
                    && a[i] == b[i + 1]
                    && a[i + 1] == b[i]
                    && a[i + 2..] == b[i + 2..])
        }
    }
}

/// Levenshtein distance in Unicode scalar values, for a refusal's nearest
/// candidates.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let next = (diagonal + usize::from(ca != *cb))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diagonal = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}
