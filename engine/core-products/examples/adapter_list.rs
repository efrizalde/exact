//! A generated product with a keyed row window and an end handler.
mod adapter;
mod product;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/list.links.rs"));

fn main() {
    adapter::open(include_bytes!(concat!(env!("OUT_DIR"), "/list.plan")));
}
