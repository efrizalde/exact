use super::*;

struct FourLines;

impl exact_scene::text::StyledPlatform for FourLines {
    fn measure(&self, request: &exact_scene::text::Measurement<'_>) -> Metrics {
        let lines = match request.paragraph.line_clamp {
            0 => 4,
            limit => limit.min(4),
        };
        Metrics::new(40., 16. * lines as f32, 12.)
    }
}

fn host() -> HostInputs {
    HostInputs {
        viewport: VIEWPORT,
        platform: Box::new(FourLines),
        column: StyleColumn::Ios,
    }
}

fn plan() -> Plan {
    Plan::decode(include_bytes!(concat!(env!("OUT_DIR"), "/line-clamp.plan"))).unwrap()
}

fn check(mut engine: impl Engine) {
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    drain_scene(&mut engine, &mut scene);
    let existing = find(&mut engine, "existing");
    assert_eq!(scene.item(existing).unwrap().node.height, 32.);
    for (action, height, half) in [
        ("mount", 32., 16.),
        ("toggle", 64., 64.),
        ("toggle", 32., 16.),
    ] {
        let node = find(&mut engine, action);
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted, "{action}");
        drain_scene(&mut engine, &mut scene);
        let literal = find(&mut engine, "literal-0");
        assert_eq!(scene.item(literal).unwrap().node.height, 32.);
        // One line is outside the baked choices of zero and two. The row
        // must read that count from the expression when it mounts.
        let short = find(&mut engine, "half-0");
        assert_eq!(scene.item(short).unwrap().node.height, half);
        for id in ["existing", "choice-0", "bound-0"] {
            let node = find(&mut engine, id);
            assert_eq!(scene.item(node).unwrap().node.height, height, "{id}");
        }
    }
    let node = find(&mut engine, "invalid");
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::CommitRefused);
    assert!(engine.take_revision().unwrap().is_none());
}

#[test]
fn computed_limits_mount_and_change_in_the_full_engine() {
    check(CoreEngine::new(&plan(), 7, host()).unwrap());
}

#[test]
fn computed_limits_mount_and_change_with_generated_ios_links() {
    const LINKS: Links = include!(concat!(env!("OUT_DIR"), "/line-clamp.links.rs"));
    check(
        CoreEngine::<
            { LINKS.data.is_some() },
            { edits(&LINKS) },
            { routes(&LINKS) },
            { LINKS.selection() },
        >::product(&plan(), 7, host(), LINKS)
        .unwrap(),
    );
    assert_eq!(
        LINKS.selection() & (BOUND_STYLE | MOUNTED_STYLE),
        BOUND_STYLE
    );
}
