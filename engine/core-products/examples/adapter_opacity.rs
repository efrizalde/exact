//! A generated native product with one opacity declaration.
mod adapter;
mod product;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/opacity-only.links.rs"));

fn main() {
    adapter::open(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/opacity-only.plan"
    )));
}
