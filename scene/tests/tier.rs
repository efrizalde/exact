//! A Paint row raises its node's tier (LLP 1172.023.000 R15): on UIKit a node with a Paint row
//! has a view, on a painted host at least a layer. A Paint-only change names the node whose
//! tier it changes, so a consumer mounts or removes that node's object.
use exact_scene::*;

/// A tier's rank, so the expectation is stated here rather than read from the generated rule.
fn at_least(tier: Tier, floor: Tier) -> Tier {
    if (tier as u32) < (floor as u32) {
        floor
    } else {
        tier
    }
}

/// One root node of `kind` with `flags`, painted or not.
fn tables(kind: Kind, flags: u32, painted: bool) -> Tables {
    let node = Node {
        node: 1,
        generation: 1,
        kind: kind as u32,
        flags,
        width: 10.,
        height: 10.,
        ..Default::default()
    };
    let mut sides = Sides::default();
    if painted {
        let paint = Paint {
            node: 1,
            background_light: 0xff0000ff,
            background_dark: 0xff0000ff,
            ..Default::default()
        };
        sides.paints.insert(1, (paint, String::new()));
    }
    Tables { roots: vec![1], items: vec![Item { node, children: vec![] }], sides }
}

/// Every kind the table declares, with its own flags, with none, and focusable.
fn every_node() -> Vec<(Kind, u32)> {
    let kinds = (0..).map_while(Kind::of);
    kinds.flat_map(|k| [(k, k.flags()), (k, 0), (k, k.flags() | flag::FOCUSABLE)]).collect()
}

/// How a consumer reads a node's tier and the nodes a change can retier without their records.
/// A seed replaces one, and the checks must refuse it.
struct Reader {
    tier: fn(&Snapshot, u32, Host) -> Option<Tier>,
    scope: fn(&Revision) -> Vec<u32>,
}

fn tier(s: &Snapshot, node: u32, host: Host) -> Option<Tier> {
    s.tier(node, host)
}

fn scope(r: &Revision) -> Vec<u32> {
    r.raising()
}

const CONTRACT: Reader = Reader { tier, scope };

/// Every generated node, with and without a Paint row, on every host.
fn raised(reader: &Reader) -> Vec<String> {
    let mut failures = vec![];
    for (kind, flags) in every_node() {
        for painted in [false, true] {
            let mut s = Snapshot::default();
            let mut producer = Producer::new(1, 1).unwrap();
            s.apply(&producer.next(tables(kind, flags, painted)).unwrap().unwrap()).unwrap();
            for (host, floor) in [(Host::Uikit, Tier::View), (Host::Painted, Tier::Layer)] {
                let own = kind.tier(host, flags);
                let wanted = if painted { at_least(own, floor) } else { own };
                let got = (reader.tier)(&s, 1, host);
                if got != Some(wanted) {
                    failures.push(format!("{kind:?} flags {flags:#x} painted {painted} on {host:?}: {got:?}, wanted {wanted:?}"));
                }
            }
        }
    }
    failures
}

/// A Paint row appears on a Box, then goes, and nothing else changes: each change is Paint-only,
/// retiers the node on UIKit, and names it in its scope, where a consumer mounts or removes it.
fn transition(reader: &Reader) -> Vec<String> {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut s = Snapshot::default();
    let mut failures = vec![];
    for painted in [false, true, false] {
        let r = producer.next(tables(Kind::Box, 0, painted)).unwrap().unwrap();
        let before = (reader.tier)(&s, 1, Host::Uikit);
        s.apply(&r).unwrap();
        producer.acknowledge(&Acknowledgement::new(1, r.header.revision, 1)).unwrap();
        if r.header.whole != 0 {
            continue;
        }
        if r.header.tables != 1 << Table::Paint as u32 || !r.nodes.is_empty() {
            failures.push(format!("the change is not Paint-only: tables {:#x}", r.header.tables));
        }
        let (was, wanted) =
            if painted { (Tier::Nothing, Tier::View) } else { (Tier::View, Tier::Nothing) };
        let after = (reader.tier)(&s, 1, Host::Uikit);
        if (before, after) != (Some(was), Some(wanted)) {
            failures.push(format!("painted {painted}: UIKit tier {before:?} -> {after:?}, wanted {was:?} -> {wanted:?}"));
        }
        let named = (reader.scope)(&r);
        if named != [1] {
            failures.push(format!(
                "painted {painted}: the change names {named:?} as retiered, wanted [1]"
            ));
        }
    }
    failures
}

#[test]
fn a_paint_row_raises_every_generated_node_to_the_uikit_view_tier() {
    let failures = raised(&CONTRACT);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_paint_only_change_changes_the_uikit_tier_of_its_node() {
    let failures = transition(&CONTRACT);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn seeded_a_tier_that_ignores_the_paint_row_is_refused() {
    fn own(s: &Snapshot, node: u32, host: Host) -> Option<Tier> {
        let n = s.item(node)?.node;
        Some(Kind::of(n.kind)?.tier(host, n.flags))
    }
    let seed = Reader { tier: own, scope };
    assert!(raised(&seed).iter().any(|f| f.contains("Box flags 0x0 painted true on Uikit")));
    assert!(transition(&seed).iter().any(|f| f.contains("UIKit tier")));
}

#[test]
fn seeded_a_scope_without_the_paint_removal_is_refused() {
    fn upserts(r: &Revision) -> Vec<u32> {
        r.paints.iter().map(|p| p.node).collect()
    }
    let seed = Reader { tier, scope: upserts };
    let failures = transition(&seed);
    assert!(
        failures.iter().any(|f| f.contains("painted false: the change names []")),
        "{failures:?}"
    );
}

#[test]
fn a_transparent_clip_owner_keeps_its_apple_view_until_the_clip_is_removed() {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut snap = Snapshot::default();
    for clipped in [false, true, false] {
        let mut scene = tables(Kind::Box, 0, false);
        if clipped {
            scene.sides.clips.insert(1, (ClipRect::new(1, 0., 0., 10., 10.), String::new()));
        }
        let rev = producer.next(scene).unwrap().unwrap();
        snap.apply(&rev).unwrap();
        producer.acknowledge(&Acknowledgement::new(1, rev.header.revision, 1)).unwrap();
        let tier = if clipped { Tier::View } else { Tier::Nothing };
        for host in [Host::Uikit, Host::Appkit] {
            assert_eq!(snap.tier(1, host), Some(tier));
        }
        assert_eq!(snap.tier(1, Host::Painted), Some(Tier::Nothing));
        if rev.header.whole == 0 {
            assert!(rev.nodes.is_empty());
            assert_eq!(rev.raising(), [1]);
        }
    }
}

#[test]
fn a_paint_order_row_raises_transparent_box_to_uikit_view_and_tracks_removal() {
    let make = |row: Option<PaintOrder>| {
        let node = Node {
            node: 1,
            generation: 1,
            kind: Kind::Box as u32,
            flags: 0,
            width: 300.,
            height: 200.,
            ..Default::default()
        };
        let mut sides = Sides::default();
        if let Some(p) = row {
            sides.stacking.insert(1, (p, String::new()));
        }
        Tables { roots: vec![1], items: vec![Item { node, children: vec![] }], sides }
    };
    let mut producer = Producer::new(1, 1).unwrap();
    let mut snap = Snapshot::default();
    let cases = [
        (None, Tier::Nothing, None),
        // Non-isolating level-0 positioned wrapper (rank == 1, isolated == 0) stays viewless.
        (
            Some(PaintOrder { node: 1, rank: 1, isolated: 0, policy: 0 }),
            Tier::Nothing,
            Some(vec![1]),
        ),
        // Explicit z-index (rank == 4) raises to View on UIKit, stays Nothing on Painted.
        (Some(PaintOrder { node: 1, rank: 4, isolated: 0, policy: 0 }), Tier::View, Some(vec![1])),
        // Isolating container at level-0 (rank == 1, isolated == 1) stays View on UIKit.
        (Some(PaintOrder { node: 1, rank: 1, isolated: 1, policy: 0 }), Tier::View, Some(vec![1])),
        // Removing PaintOrder drops back to Nothing and names node 1 in raising().
        (None, Tier::Nothing, Some(vec![1])),
    ];
    for (row, expected_uikit, expected_raising) in cases {
        let rev = producer.next(make(row)).unwrap().unwrap();
        snap.apply(&rev).unwrap();
        producer.acknowledge(&Acknowledgement::new(1, rev.header.revision, 1)).unwrap();
        assert_eq!(snap.tier(1, Host::Uikit), Some(expected_uikit));
        assert_eq!(snap.tier(1, Host::Painted), Some(Tier::Nothing));
        if let Some(expected_scope) = expected_raising {
            assert_eq!(rev.raising(), expected_scope);
        }
    }
    let mask = SWIFT
        .split_once("var raising: [UInt32] { nodeIDs(tableMask & 0x")
        .and_then(|(_, tail)| tail.split_once(','))
        .and_then(|(hex, _)| u64::from_str_radix(hex, 16).ok())
        .expect("generated Swift raising mask");
    assert_ne!(mask & Header::table_bit(Table::PaintOrder as u32), 0);
    assert!(
        SWIFT.contains("collect(.stacking, MemoryLayout<ExactScenePaintOrder>.stride)")
            && SWIFT.contains("SceneTable.paintorder.rawValue"),
        "SceneRevision.raising must include stacking upserts and removals"
    );
    assert!(
        SWIFT.contains("if t.rawValue < SceneTier.view.rawValue && has(.paintorder)"),
        "generated Swift tier must raise PaintOrder nodes to View"
    );
}

#[test]
fn seeded_a_tier_that_ignores_paint_order_leaves_z_index_box_viewless() {
    let node = Node {
        node: 1,
        generation: 1,
        kind: Kind::Box as u32,
        flags: 0,
        width: 300.,
        height: 200.,
        ..Default::default()
    };
    let mut sides = Sides::default();
    sides
        .stacking
        .insert(1, (PaintOrder { node: 1, rank: 4, isolated: 0, policy: 0 }, String::new()));
    let mut producer = Producer::new(1, 1).unwrap();
    let mut snap = Snapshot::default();
    snap.apply(
        &producer
            .next(Tables { roots: vec![1], items: vec![Item { node, children: vec![] }], sides })
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(snap.tier(1, Host::Uikit), Some(Tier::View));
    // Seed: reading only Kind::tier ignores PaintOrder and returns Tier::Nothing.
    assert_eq!(Kind::Box.tier(Host::Uikit, 0), Tier::Nothing);
}

#[test]
fn swift_codegen_emits_table_mask_tier_fast_paths_and_switch_control() {
    for swift in [SWIFT, TYPOGRAPHY_SWIFT] {
        assert!(swift.contains("var tableMask: UInt64 { get }"));
        assert!(swift.contains("func sceneTableMask(_ tables: UInt64) -> UInt64"));
        assert!(swift.contains("func sceneLiveTables(_ header: UnsafePointer<ExactSceneHeader>)"));
        assert!(swift.contains("func sceneApplyHiddenRoots<R: SceneRevision>("));
        assert!(swift.contains("func tier(activeTables: UInt64, row:"));
        assert!(swift.contains("static let authoredBit: UInt64 ="));
        assert!(swift.contains("static let advisoryTitleBit: UInt64 ="));
        assert!(swift.contains("static let contextMenuBit: UInt64 ="));
        assert!(swift.contains("static let pointerTargetBit: UInt64 ="));
        assert!(swift.contains("guard count > 0 else { return \"\" }"));
    }
    assert!(
        ACCESSIBILITY_SWIFT.contains("var control: Bool { switch self { case "),
        "SceneRole.control must compile as a switch without array allocation"
    );
    assert!(
        !ACCESSIBILITY_SWIFT.contains("].contains(self)"),
        "SceneRole.control must not allocate an array per lookup"
    );
}
