//! A router with no styled fields or carried columns.
mod adapter;
mod product;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/route.links.rs"));

fn main() {
    adapter::open(include_bytes!(concat!(env!("OUT_DIR"), "/route.plan")));
}
