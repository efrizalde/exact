//! A product with bound paint and no router.
mod adapter;
mod product;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/colour.links.rs"));

fn main() {
    adapter::open(include_bytes!(concat!(env!("OUT_DIR"), "/colour.plan")));
}
