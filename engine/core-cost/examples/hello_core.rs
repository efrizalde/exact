//! Hello with its generated links through the first acknowledged frame.
mod product;
use exact_engine_api::{Acknowledgement, Engine, Verdict};
use exact_plan::Plan;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/hello.links.rs"));

fn hello() -> product::Core {
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/hello.plan"));
    let plan = Plan::decode_product::<{ LINKS.admitted_tables_mask() }, { LINKS.paged_code() }>(
        std::hint::black_box(bytes),
    )
    .unwrap();
    product::open(plan)
}

pub fn main() {
    let mut engine = hello();
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    std::hint::black_box(revision);
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
}

/// The same recipe to the acknowledged first frame, returning the engine alive with the
/// plan it owns.
#[allow(dead_code)]
pub fn open() -> impl Sized {
    let mut engine = hello();
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    let ack = Acknowledgement::new(h.session, h.revision, h.generation);
    assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    (engine, revision)
}
