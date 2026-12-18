//! The generated Hello product.
mod adapter;
mod product;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/hello.links.rs"));

fn main() {
    adapter::open(include_bytes!(concat!(env!("OUT_DIR"), "/hello.plan")));
}
