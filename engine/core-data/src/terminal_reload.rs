//! Terminal-only data-layer hooks for atomic Contract `Plan` live reload (LLP 1211.003 D3).
//!
//! Linked only when a terminal host invokes `CoreEngine::reload_terminal_plan`; `trait Book`
//! carries zero reload methods so mobile and web builds pay zero bytes (P9).

use super::{terminal_surface, Book, Data};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use core::any::Any;
use exact_plan::Value;

/// One settled, non-family, non-sampled resource snapshot extracted from `Data`.
#[derive(Clone, Debug)]
pub struct SettledResourceArgs {
    pub index: usize,
    pub source: String,
    pub args: Vec<Value>,
}

struct Snapshot<'a> {
    resources: &'a [super::Resource],
    live: &'a super::FastMap<u64, (super::Capability, super::Target)>,
    queued: usize,
}

fn as_terminal_data(book: &dyn Book) -> Option<Snapshot<'_>> {
    fn snapshot<const F: usize>(book: &dyn Book) -> Option<Snapshot<'_>> {
        let data = (book as &dyn Any).downcast_ref::<Data<true, true, true, true, F>>()?;
        Some(Snapshot {
            resources: &data.resources,
            live: &data.live,
            queued: data.issued.len() + data.http.len(),
        })
    }
    snapshot::<0>(book).or_else(|| snapshot::<1>(book))
}

/// Extract settled non-family, non-sampled resource indices and their canonical asked arguments.
/// Callers pair each entry with `state.graph.slots[cell(plan, index, Value)]` after verifying
/// `Pending == false` and `Failed == false`.
pub fn extract_settled_resources(book: &dyn Book) -> Vec<SettledResourceArgs> {
    let Some(data) = as_terminal_data(book) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (index, res) in data.resources.iter().enumerate() {
        if res.family.is_some()
            || res.held.closed
            || res.held.active.is_some()
            || res.source == "exactViewport"
            || res.source == "exactSurface"
        {
            continue;
        }
        if let Some(args) = &res.held.asked {
            out.push(SettledResourceArgs {
                index,
                source: res.source.clone(),
                args: args.to_vec(),
            });
        }
    }
    out
}

/// Return every currently live ticket ID in `Data.live` so a terminal host can retire them
/// cleanly via `CallHandler::on_cancelled` when swapping engines (P14).
pub fn drain_live_tickets(book: &dyn Book) -> Vec<u64> {
    let Some(data) = as_terminal_data(book) else {
        return Vec::new();
    };
    data.live.keys().copied().collect()
}

/// Return the number of currently queued (un-taken) app calls + HTTP requests in `Data`.
pub fn queued_work_count(book: &dyn Book) -> usize {
    as_terminal_data(book).map_or(0, |data| data.queued)
}

/// Seed the initial `exactSurface("terminal")` sample inside `Data` *before* `derives` and
/// `boot_question` execute during a terminal boot or reload (LLP 1211.003 D3).
pub fn set_initial_terminal_surface(book: &mut dyn Book, sample: terminal_surface::Sample) {
    book.replace_terminal_surface(sample);
}
