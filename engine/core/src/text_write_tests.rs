extern crate std;

use super::*;

fn distinct_writes(count: usize, scan: bool) -> (usize, usize) {
    let mut session = CoreSession::new(1);
    let slots = session
        .turn(|turn| {
            (0..count)
                .map(|_| turn.create_text("a"))
                .collect::<Result<Vec<_>, _>>()
        })
        .unwrap();
    session.seeds.scan_text_writes = scan;
    session.seeds.text_write_probes.set(0);
    let start = std::time::Instant::now();
    session
        .turn(|turn| {
            for &id in &slots {
                turn.set_text(id, "b")?;
                let before = turn.session.scratch.writes.len();
                turn.set_text(id, "b")?;
                assert_eq!(
                    turn.session.scratch.writes.len(),
                    before,
                    "equal draft writes must be quiet"
                );
            }
            Ok(())
        })
        .unwrap();
    assert!(slots
        .iter()
        .all(|id| session.nodes.get(*id).unwrap().0 == "b"));
    let probes = session.seeds.text_write_probes.get();
    std::println!(
        "{count} slots, {probes} text write probes, {} ns",
        start.elapsed().as_nanos()
    );
    (probes, 4 * count)
}

#[test]
fn public_text_writes_lookup_only_the_target_slot() {
    for count in [128, 1024, 8192] {
        let (probes, bound) = distinct_writes(count, false);
        assert!(
            probes <= bound,
            "{probes} text write probes exceeds {bound}"
        );
    }
    let (probes, bound) = distinct_writes(128, true);
    assert!(
        probes > bound,
        "the bound accepted the scan of earlier writes"
    );
}

#[test]
fn text_write_index_clears_after_a_refusal() {
    let mut session = CoreSession::new(1);
    let id = session.turn(|turn| turn.create_text("first")).unwrap();
    let refused = session.turn(|turn| {
        turn.set_text(id, "second")?;
        assert!(turn.session.current_text(id).unwrap() == &"second");
        turn.remove(id)?;
        assert!(turn.session.current_text(id).is_none());
        Err::<(), _>(CoreFault::InvalidPlan)
    });
    assert_eq!(
        refused,
        Err(CoreVerdict::Refused(RefusalCause::Fault(
            CoreFault::InvalidPlan
        )))
    );
    assert!(session.current_text(id).unwrap() == &"first");
    session.turn(|turn| turn.set_text(id, "second")).unwrap();
    assert!(session.current_text(id).unwrap() == &"second");
}
