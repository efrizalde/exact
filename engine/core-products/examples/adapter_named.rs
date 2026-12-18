//! A product whose text names a text style, with no router.
mod adapter;
mod product;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/named.with.rs"));

fn main() {
    adapter::open(include_bytes!(concat!(env!("OUT_DIR"), "/named.plan")));
}
