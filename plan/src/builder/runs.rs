//! Row runs shared by content, as the code pool shares bodies.
//!
//! Every reader reaches a run through its `(start, len)` span, and decoding
//! checks only that a span is in bounds, so a shared run is indistinguishable
//! from a copy.

use super::BodyHasher;
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

/// The start of the first run appended with each content hash.
#[derive(Debug, Default)]
pub(super) struct Runs(HashMap<u64, u32, BuildHasherDefault<BodyHasher>>);

impl Runs {
    /// Where an equal run already starts in `rows`, else `run` appended now.
    /// `word` folds one row into the hash; a run whose hash names a
    /// different run is appended, not shared.
    pub(super) fn share<R: PartialEq>(
        &mut self,
        rows: &mut Vec<R>,
        run: Vec<R>,
        word: fn(&R) -> u64,
    ) -> u32 {
        let end = rows.len() as u32;
        if run.is_empty() {
            return end;
        }
        let mut hasher = BodyHasher::default();
        run.iter().for_each(|row| hasher.mix(word(row)));
        hasher.mix(run.len() as u64);
        let start = *self.0.entry(hasher.finish()).or_insert(end) as usize;
        if rows.get(start..start + run.len()) == Some(&run[..]) {
            return start as u32;
        }
        rows.extend(run);
        end
    }
}
