//! Hello on the core linking `driver_all_without_inline` (block + flex + grid + ButtonFrame).
mod frame;
mod product;

const BASE: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/hello.links.rs"));
const LINKS: exact_core_plan::Links = exact_core_plan::Links {
    layout: Some(exact_core_layout::driver_all_without_inline),
    ..BASE
};

fn main() {
    frame::run(include_bytes!(concat!(env!("OUT_DIR"), "/hello.plan")));
}
