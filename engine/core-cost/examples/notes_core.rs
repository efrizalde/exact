//! Notes on the core with its generated links, as a product runs it: decode, construct,
//! open, answer the list request with three notes, then take and acknowledge every
//! revision. With `EXACT_NOTES_ROWS` it answers with that many notes and holds the
//! engine alive, for a peak-memory reading.
mod product;
use exact_engine_api::{Acknowledgement, Engine, Reply};
use exact_plan::Plan;

const LINKS: exact_core_plan::Links = include!(concat!(env!("OUT_DIR"), "/notes.links.rs"));

fn list(n: usize) -> Vec<u8> {
    let rows: Vec<String> = (1..=n)
        .map(|id| format!(r#"{{"id":{id},"title":"Note {id}"}}"#))
        .collect();
    format!("[{}]", rows.join(",")).into_bytes()
}

pub fn main() {
    let n = std::env::var("EXACT_NOTES_ROWS").map_or(3, |v| v.parse().unwrap());
    let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/notes.plan"));
    let plan = Plan::decode(std::hint::black_box(bytes)).unwrap();
    let mut engine = product::open(plan);
    let work = engine.take_work().pop().unwrap();
    let body = std::hint::black_box(list(n));
    let reply = Reply::Response {
        status: 200,
        headers: vec![],
        body,
    };
    engine.deliver(&work.capability, reply);
    while let Some(r) = engine.take_revision().unwrap() {
        let h = r.header;
        std::hint::black_box(&r);
        engine.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation));
    }
    std::hint::black_box(&engine);
}
