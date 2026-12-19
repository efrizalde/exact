use exact_android::entries_delta::{
    decode_entries_tail, encode_entries_tail, mark_back_incoming, EntryDeltaRow,
};
use exact_route::ColumnRect;

#[test]
fn mark_back_incoming_matches_scene_entry_index_and_inspector_dismiss_group() {
    let row =
        |visit, node_id, outlet, col_w, order, modal_group, column, is_back_top| EntryDeltaRow {
            visit,
            node_id,
            outlet,
            col_x: 0.0,
            col_w,
            order,
            modal_group,
            column,
            presentation: 0,
            selected: true,
            back_guarded: false,
            is_back_top,
            is_back_incoming: false,
        };

    // 1. Tabbed modal over mounted col-0 A + unmounted col-1 B (outlet=0, higher visit):
    //    after M pops, B is the highest selected entry with outlet=0 (`pending = true`), so A stays covered.
    #[cfg(exact_native)]
    let mut multi_col_pending = vec![
        row(1, 10, 100, 320.0, 0, 0, 0, false),
        row(2, 0, 0, 0.0, 0, 0, 1, false),
        row(3, 30, 200, 0.0, 0, 1, 0, true),
    ];
    #[cfg(exact_native)]
    {
        mark_back_incoming(&mut multi_col_pending, &[3], &[], true);
        assert!(
            !multi_col_pending[0].is_back_incoming,
            "pending unmounted col-1 entry must keep col-0 A covered when modal pops"
        );
    }

    // 2. Live inspector dismiss_group: Back pops BOTH M1 (visit=2) and Inspector (visit=3),
    //    so base A (visit=1) becomes incoming while dismissed M1 does NOT.
    let mut inspector_group = vec![
        row(1, 10, 100, 0.0, 0, 0, 0, false),
        row(2, 20, 200, 0.0, 1, 5, 0, false),
        row(3, 30, 200, 0.0, 2, 5, 0, true),
    ];
    mark_back_incoming(&mut inspector_group, &[2, 3], &[], true);
    assert!(
        inspector_group[0].is_back_incoming,
        "base A must be marked is_back_incoming when inspector dismiss_group pops M1+Inspector"
    );
    assert!(
        !inspector_group[1].is_back_incoming,
        "dismissed M1 must NOT be marked is_back_incoming"
    );

    // 2b. Cross-outlet hidden foldable column (`visible = false`) stays excluded even when visible
    //     columns belong to a different outlet (`col_rects` explicit visibility).
    let foldable_rects = [
        ColumnRect {
            column: 0,
            x_px: 0,
            width_px: 0,
            visible: false,
        },
        ColumnRect {
            column: 1,
            x_px: 0,
            width_px: 440,
            visible: true,
        },
        ColumnRect {
            column: 2,
            x_px: 460,
            width_px: 440,
            visible: true,
        },
    ];
    let mut cross_outlet_fold = vec![
        row(1, 10, 100, 0.0, 0, 0, 0, false),
        row(2, 20, 200, 440.0, 0, 0, 1, false),
        row(3, 30, 200, 440.0, 0, 0, 2, false),
        row(4, 40, 300, 0.0, 0, 5, 0, true),
    ];
    mark_back_incoming(&mut cross_outlet_fold, &[4], &foldable_rects, false);
    assert!(
        !cross_outlet_fold[0].is_back_incoming,
        "hidden foldable column 0 must stay excluded across distinct outlets"
    );
    assert!(cross_outlet_fold[1].is_back_incoming);
    assert!(cross_outlet_fold[2].is_back_incoming);

    // 2c. An unselected tab's positive-width entry in the same outlet must NOT suppress an
    //     unsplit (`col_w == 0`) selected entry when a modal pops.
    let mut unselected_other = row(9, 90, 100, 320.0, 0, 0, 1, false);
    unselected_other.selected = false;
    let mut tabbed_unsplit = vec![
        unselected_other,
        row(1, 10, 100, 0.0, 0, 0, 0, false),
        row(2, 20, 200, 0.0, 0, 3, 0, true),
    ];
    mark_back_incoming(&mut tabbed_unsplit, &[2], &[], true);
    assert!(
        tabbed_unsplit[1].is_back_incoming,
        "unselected tab row must not pollute split_outlets for selected col-0 row"
    );
    assert!(!tabbed_unsplit[0].is_back_incoming);

    // 3. Differential parity against real `exact_scene::Snapshot` (`EntryIndex`) before and after
    //    removing popped visits (untabbed cases run in default exact-android tests; tabbed and
    //    pending-top cases run under `exact_native`, matching every shipped Android build).
    let check_against_scene =
        |name: &str, rows_in: Vec<EntryDeltaRow>, popped: &[u64], tabbed: bool| {
            let build_snap = |entries: &[EntryDeltaRow]| -> exact_scene::Snapshot {
                let mut child_ids: Vec<u32> = entries
                    .iter()
                    .flat_map(|r| [r.node_id, r.outlet])
                    .filter(|&id| id != 0)
                    .collect();
                child_ids.sort_unstable();
                child_ids.dedup();
                let mut items = Vec::with_capacity(child_ids.len() + 1);
                items.push(exact_scene::Item {
                    node: exact_scene::Node {
                        node: 1,
                        generation: 1,
                        ..exact_scene::Node::default()
                    },
                    children: child_ids.clone(),
                });
                for nid in child_ids {
                    items.push(exact_scene::Item {
                        node: exact_scene::Node {
                            node: nid,
                            generation: 1,
                            ..exact_scene::Node::default()
                        },
                        children: Vec::new(),
                    });
                }
                let mut sides = exact_scene::Sides::default();
                for r in entries {
                    #[allow(unused_mut)]
                    let mut entry = exact_scene::Entry::new(
                        r.visit,
                        r.node_id,
                        r.outlet,
                        r.order,
                        u32::from(r.presentation),
                        1,
                        r.modal_group,
                        u32::from(r.column),
                    );
                    #[cfg(exact_native)]
                    {
                        entry.presented_stack = if tabbed && r.selected { 1 } else { 0 };
                    }
                    sides.entries.insert(r.visit, (entry, String::new()));
                }
                let mut producer = exact_scene::Producer::new(1, 1).expect("create producer");
                let rev = producer
                    .next(exact_scene::Tables {
                        roots: vec![1],
                        items,
                        sides,
                    })
                    .expect("encode differential snapshot")
                    .expect("expected initial revision");
                let mut snap = exact_scene::Snapshot::default();
                snap.apply(&rev).expect("apply differential snapshot");
                snap
            };
            let before_snap = build_snap(&rows_in);
            let remaining: Vec<EntryDeltaRow> = rows_in
                .iter()
                .copied()
                .filter(|r| !popped.contains(&r.visit))
                .collect();
            let after_snap = build_snap(&remaining);
            let mut predicted = rows_in.clone();
            mark_back_incoming(&mut predicted, popped, &[], tabbed);
            let predicted_nodes: Vec<u32> = predicted
                .iter()
                .filter(|r| r.is_back_incoming)
                .map(|r| r.node_id)
                .collect();
            let top_node = rows_in
                .iter()
                .find(|r| r.is_back_top)
                .map_or(0, |r| r.node_id);
            let actual_nodes: Vec<u32> = remaining
                .iter()
                .filter(|r| {
                    r.node_id != 0
                        && r.node_id != top_node
                        && before_snap.navigation_covered(r.node_id)
                        && !after_snap.navigation_covered(r.node_id)
                })
                .map(|r| r.node_id)
                .collect();
            assert_eq!(
                predicted_nodes, actual_nodes,
                "mark_back_incoming diverged from exact_scene::EntryIndex on case `{name}`"
            );
        };

    // Default untabbed differential checks.
    check_against_scene(
        "untabbed-modal-mounted-plus-same-outlet-unmounted",
        vec![
            row(1, 10, 100, 0.0, 0, 0, 0, false),
            row(2, 0, 100, 0.0, 1, 0, 0, false),
            row(3, 30, 200, 0.0, 2, 1, 0, true),
        ],
        &[3],
        false,
    );
    check_against_scene(
        "untabbed-inspector-dismiss-group",
        inspector_group.clone(),
        &[2, 3],
        false,
    );
    check_against_scene(
        "untabbed-nested-modals",
        vec![
            row(1, 10, 100, 0.0, 0, 0, 0, false),
            row(2, 20, 200, 0.0, 0, 1, 0, false),
            row(3, 30, 200, 0.0, 1, 1, 0, true),
        ],
        &[3],
        false,
    );
    check_against_scene(
        "untabbed-two-col-split-push",
        vec![
            row(1, 10, 100, 320.0, 0, 0, 0, false),
            row(2, 20, 100, 520.0, 0, 0, 1, false),
            row(3, 30, 100, 520.0, 1, 0, 1, true),
        ],
        &[3],
        false,
    );
    check_against_scene(
        "untabbed-modal-over-two-col-split",
        vec![
            row(1, 10, 100, 320.0, 0, 0, 0, false),
            row(2, 20, 100, 520.0, 0, 0, 1, false),
            row(3, 30, 200, 0.0, 0, 2, 0, true),
        ],
        &[3],
        false,
    );

    // Native differential checks (`exact_native` EntryIndex semantics: cross-outlet unmounted
    // entries do not cover earlier mounted outlets, plus tabbed `Entry::presented_stack`).
    #[cfg(exact_native)]
    {
        check_against_scene(
            "native-untabbed-modal-mounted-plus-cross-outlet-unmounted",
            vec![
                row(1, 10, 100, 0.0, 0, 0, 0, false),
                row(2, 0, 0, 0.0, 1, 0, 0, false),
                row(3, 30, 200, 0.0, 2, 1, 0, true),
            ],
            &[3],
            false,
        );
        check_against_scene(
            "tabbed-multi-col-pending",
            multi_col_pending.clone(),
            &[3],
            true,
        );
        check_against_scene(
            "tabbed-inspector-dismiss-group",
            inspector_group.clone(),
            &[2, 3],
            true,
        );
        check_against_scene(
            "tabbed-modal-with-unselected-tab",
            tabbed_unsplit.clone(),
            &[2],
            true,
        );
        // Unmounted pending selected top (node_id == 0, outlet == 0) covers the whole selected
        // stack while present; popping it uncovers the mounted entries underneath.
        check_against_scene(
            "native-tabbed-pending-top-uncovers-mounted",
            vec![
                row(1, 10, 100, 0.0, 0, 0, 0, false),
                row(2, 0, 0, 0.0, 1, 0, 0, true),
            ],
            &[2],
            true,
        );
    }

    // Back-guarded outgoing top must NOT mark any entry as is_back_incoming (P11/P12 single rule).
    let mut guarded_rows = vec![
        row(1, 10, 100, 0.0, 0, 0, 0, false),
        EntryDeltaRow {
            back_guarded: true,
            ..row(2, 20, 100, 0.0, 1, 0, 0, true)
        },
    ];
    mark_back_incoming(&mut guarded_rows, &[2], &[], false);
    assert!(
        !guarded_rows[0].is_back_incoming,
        "back-guarded top must emit zero is_back_incoming rows"
    );

    // 4. ENTR wire encode/decode preserves bit 4 is_back_incoming.
    let mut buf = Vec::new();
    encode_entries_tail(&mut buf, &inspector_group);
    let decoded = decode_entries_tail(&buf).expect("decode ENTR with bit 4");
    assert_eq!(decoded, inspector_group);
    for end in 0..buf.len() {
        assert_eq!(
            decode_entries_tail(&buf[..end]),
            None,
            "prefix of {end} bytes"
        );
    }
    buf[0] ^= 1;
    assert_eq!(decode_entries_tail(&buf), None, "wrong ENTR tag");

    // Kotlin reads bit 2 while Rust identifies placeholders by visit.
    let mut detail = row(2, 20, 100, 320.0, 1, 0, 0, true);
    for placeholder in [false, true] {
        if placeholder {
            detail.visit |= exact_route::PLACEHOLDER_VISIT_BIT;
            detail.is_back_top = false;
        }
        buf.clear();
        encode_entries_tail(&mut buf, &[detail]);
        assert_eq!(decode_entries_tail(&buf).unwrap(), [detail]);
        buf[8 + 34] ^= 1 << 2;
        assert_eq!(
            decode_entries_tail(&buf),
            None,
            "placeholder flag disagrees with the visit"
        );
    }
}
