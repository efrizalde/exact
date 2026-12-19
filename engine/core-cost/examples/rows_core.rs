//! The Rows plan opened through `Engine::open` on the core with its generated links, by
//! `hello_core`'s recipe: a product with a keyed region and no router.
mod frame;
mod product;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/rows.links.rs"));

fn main() {
    frame::run(include_bytes!(concat!(env!("OUT_DIR"), "/rows.plan")));
}
