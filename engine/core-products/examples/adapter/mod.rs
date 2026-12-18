//! Each executable selects the engine from its generated links at compile time.
use super::{product, LINKS};

pub(super) fn open(bytes: &[u8]) {
    product::open::<
        { LINKS.data.is_some() },
        { exact_core_engine::edits(&LINKS) },
        { exact_core_engine::routes(&LINKS) },
        { LINKS.selection() },
    >(bytes, LINKS);
}
