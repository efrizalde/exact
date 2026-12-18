//! A bound horizontal scroll view with no lists.
mod adapter;
mod product;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/bound-overflow.with.rs"));

fn main() {
    adapter::open(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/bound-overflow.plan"
    )));
}
