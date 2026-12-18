//! A block panel selected by matching an optional root slot.
mod adapter;
mod product;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/block-option.with.rs"));

fn main() {
    adapter::open(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/block-option.plan"
    )));
}
