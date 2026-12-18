//! A product that selects list support without a list.
mod adapter;
mod product;

const BASE: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/hello.links.rs"));
const LINKS: exact_core_plan::Links = exact_core_plan::Links {
    property_mask: BASE.property_mask | exact_core_plan::LISTS | exact_core_plan::WINDOWS,
    ..BASE
};

fn main() {
    adapter::open(include_bytes!(concat!(env!("OUT_DIR"), "/hello.plan")));
}
