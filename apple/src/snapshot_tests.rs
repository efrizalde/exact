//! What the applied snapshot answers, of scenes no engine made.
use super::*;

#[test]
fn parent_only_removal_needs_the_scene_consumer_to_cascade() {
    use exact_scene::*;
    let header = Header {
        session: 1,
        generation: 1,
        revision: 1,
        schema: SCHEMA,
        whole: 1,
        roots: 1,
        tables: 1,
        ..Header::default()
    };
    let mut held = Snapshot::default();
    held.apply(&Revision {
        header,
        nodes: vec![
            Node {
                node: 1,
                generation: 1,
                children_offset: 1,
                children_count: 1,
                ..Node::default()
            },
            Node {
                node: 2,
                generation: 1,
                ..Node::default()
            },
        ],
        children: vec![1, 2],
        ..Revision::default()
    })
    .unwrap();
    let change = Revision {
        header: Header {
            revision: 2,
            base: 1,
            whole: 0,
            roots: 0,
            ..header
        },
        removals: vec![Removal {
            key: 1 | 1 << 32,
            table: Table::Node as u32,
        }],
        ..Revision::default()
    };
    let refusal = held.apply(&change).unwrap_err();
    assert!(
        refusal.contains("node 2") && refusal.contains("no parent"),
        "{refusal}"
    );
    assert!(held.item(1).is_some() && held.item(2).is_some());
}

#[test]
fn node_zero_parent_is_distinct_from_no_parent() {
    let mut p = exact_scene::Producer::new(1, 1).unwrap();
    let r = p
        .next(exact_scene::Tables {
            roots: vec![0],
            items: vec![
                exact_scene::Item {
                    node: exact_scene::Node {
                        node: 0,
                        generation: 1,
                        ..Default::default()
                    },
                    children: vec![1],
                },
                exact_scene::Item {
                    node: exact_scene::Node {
                        node: 1,
                        generation: 1,
                        ..Default::default()
                    },
                    children: vec![],
                },
            ],
            ..Default::default()
        })
        .unwrap()
        .unwrap();
    unsafe {
        let h = exact_snapshot_create();
        assert!(exact_snapshot_apply(h, (&r as *const Revision).cast()));
        assert_eq!(exact_snapshot_parent(h, 1), 0);
        assert_eq!(exact_snapshot_parent(h, 0), -1);
        exact_snapshot_free(h);
    }
}

/// A node's place is its position in the applied scene's order, whichever number it
/// has, and follows each apply; a node the scene does not show has none.
#[test]
fn a_nodes_place_follows_the_applied_scenes_order() {
    use exact_scene::*;
    let scene = |revision: u64, roots: [u32; 2]| {
        let node = |node, children_offset, children_count| Node {
            node,
            generation: 1,
            children_offset,
            children_count,
            ..Node::default()
        };
        Revision {
            header: Header {
                session: 1,
                generation: 1,
                revision,
                schema: SCHEMA,
                whole: 1,
                roots: 2,
                tables: 1,
                ..Header::default()
            },
            nodes: vec![node(9, 2, 1), node(7, 3, 1), node(8, 0, 0), node(3, 0, 0)],
            children: vec![roots[0], roots[1], 7, 8],
            ..Revision::default()
        }
    };
    unsafe {
        let h = exact_snapshot_create();
        let places = |h| [9, 7, 8, 3, 5].map(|id| exact_snapshot_place(h, id));
        let first = scene(1, [9, 3]);
        assert!(exact_snapshot_apply(h, (&first as *const Revision).cast()));
        assert_eq!(places(h), [0, 1, 2, 3, -1]);
        let exchanged = scene(2, [3, 9]);
        assert!(exact_snapshot_apply(
            h,
            (&exchanged as *const Revision).cast()
        ));
        assert_eq!(places(h), [1, 2, 3, 0, -1]);
        exact_snapshot_free(h);
    }
}

#[test]
fn no_parent_is_outside_the_entire_wire_node_space() {
    let mut p = exact_scene::Producer::new(1, 1).unwrap();
    let r = p
        .next(exact_scene::Tables {
            roots: vec![u32::MAX],
            items: vec![
                exact_scene::Item {
                    node: exact_scene::Node {
                        node: u32::MAX,
                        generation: 1,
                        ..Default::default()
                    },
                    children: vec![0],
                },
                exact_scene::Item {
                    node: exact_scene::Node {
                        node: 0,
                        generation: 1,
                        ..Default::default()
                    },
                    children: vec![],
                },
            ],
            ..Default::default()
        })
        .unwrap()
        .unwrap();
    unsafe {
        let raw = exact_snapshot_create();
        assert!(exact_snapshot_apply(raw, (&r as *const Revision).cast()));
        assert_eq!(exact_snapshot_parent(raw, 0), i64::from(u32::MAX));
        assert_eq!(exact_snapshot_parent(raw, u32::MAX), -1);
        exact_snapshot_free(raw);
    }
}

/// UIKit refuses, by name, a scene kind or authored role it does not present, and changes
/// nothing; one it presents applies. Seeded (LLP 1177.010 W1): a canvas and a feed.
#[test]
fn a_kind_or_role_uikit_does_not_present_is_refused_by_name() {
    use exact_scene::{Authored, Item, Kind, Node, Role, Tables};
    let revision = |kind: Kind, role: Option<Role>| {
        let mut t = Tables {
            roots: vec![1],
            ..Default::default()
        };
        let node = Node {
            node: 1,
            generation: 1,
            kind: kind as u32,
            ..Default::default()
        };
        t.items.push(Item {
            node,
            children: vec![],
        });
        if let Some(role) = role {
            t.sides
                .roles
                .insert(1, (Authored::new(1, role as u32, 0, 0), String::new()));
        }
        exact_scene::Producer::new(1, 1)
            .unwrap()
            .walked(t)
            .unwrap()
            .unwrap()
    };
    let applied = |r: &Revision| unsafe {
        let raw = exact_snapshot_create();
        let ok = exact_snapshot_apply(raw, (r as *const Revision).cast());
        let mut len = 0;
        let at = exact_snapshot_error(raw, &mut len);
        let error = String::from_utf8_lossy(std::slice::from_raw_parts(at, len)).into_owned();
        let held = (*raw.cast::<Held>()).scene.item(1).is_some();
        exact_snapshot_free(raw);
        (ok, error, held)
    };
    let (ok, error, held) = applied(&revision(Kind::Canvas, None));
    assert!(!ok && !held, "a canvas is refused and nothing is applied");
    assert!(
        error.contains("does not present Canvas (node 1)"),
        "{error}"
    );
    let (ok, error, _) = applied(&revision(Kind::Box, Some(Role::Feed)));
    assert!(
        !ok && error.contains("does not present feed (node 1)"),
        "{error}"
    );
    assert!(applied(&revision(Kind::Box, Some(Role::Heading))).0);
}

fn measure_scroll_extent(r: &Revision) -> (f32, f32) {
    unsafe {
        let raw = exact_snapshot_create();
        assert!(exact_snapshot_apply(raw, (r as *const Revision).cast()));
        let (mut w, mut h) = (-1.0f32, -1.0f32);
        exact_snapshot_scroll_extent(raw, 1, &mut w, &mut h);
        exact_snapshot_free(raw);
        (w, h)
    }
}

#[cfg(exact_native)]
#[test]
fn a_dialog_only_extends_the_scroll_view_when_mounted_inline() {
    use exact_scene::{flag, Dialog, Item, Kind, Node, Producer, Tables};
    let mut tables = Tables {
        roots: vec![1],
        ..Default::default()
    };
    let mut add = |node, flags, y, height, children| {
        tables.items.push(Item {
            node: Node {
                node,
                generation: 1,
                kind: Kind::Box as u32,
                flags,
                y,
                width: 200.,
                height,
                ..Default::default()
            },
            children,
        });
    };
    add(1, flag::SCROLLS, 0., 300., vec![2]);
    add(2, 0, 0., 250., vec![3]);
    add(3, 0, -68., 200., vec![4]);
    add(4, 0, 0., 500., vec![]);
    let extent = |mut scene: Tables, kind, commanded| {
        scene
            .sides
            .dialogs
            .insert(3, (Dialog::new(3, kind, commanded, 0, 0, 0), String::new()));
        let revision = Producer::new(1, 1).unwrap().walked(scene).unwrap().unwrap();
        measure_scroll_extent(&revision)
    };
    assert_eq!(extent(tables.clone(), 1, 1), (200., 250.));
    assert_eq!(extent(tables, 0, 0), (200., 500.));
}

#[test]
fn inferred_scroll_extent_stops_at_clipped_content() {
    use exact_scene::{flag, ClipRect, Item, Kind, Node, Producer, Tables};

    let mut tables = Tables {
        roots: vec![1],
        ..Default::default()
    };
    let item = |node, flags, x, y, width, height, children| Item {
        node: Node {
            node,
            generation: 1,
            kind: Kind::Box as u32,
            flags,
            x,
            y,
            width,
            height,
            ..Default::default()
        },
        children,
    };
    tables.items = vec![
        item(1, flag::SCROLLS, 0., 0., 302.5, 100., vec![2, 4]),
        item(2, 0, 0., 10., 302.5, 140., vec![3]),
        item(3, 0, 0.17, -50., 302.5, 300., vec![]),
        item(4, 0, -15., 160., 30., 20., vec![]),
    ];
    let extent = |scene| {
        let revision = Producer::new(1, 1).unwrap().walked(scene).unwrap().unwrap();
        measure_scroll_extent(&revision)
    };
    let (width, height) = extent(tables.clone());
    assert!((width - 317.67).abs() < 0.001);
    assert_eq!(height, 300.);
    tables
        .sides
        .clips
        .insert(2, (ClipRect::new(2, 0., 0., 302.5, 140.), String::new()));
    assert_eq!(extent(tables), (317.5, 180.));
}

#[test]
fn scroll_extent_accounts_for_negative_and_rtl_origins() {
    use exact_scene::{flag, Item, Kind, Node, Producer, Tables};
    let build = |rtl: bool, children: Vec<Node>| {
        let mut t = Tables {
            roots: vec![1],
            ..Default::default()
        };
        let child_ids: Vec<u32> = children.iter().map(|n| n.node).collect();
        t.items.push(Item {
            node: Node {
                node: 1,
                generation: 1,
                kind: Kind::Box as u32,
                flags: flag::SCROLLS | if rtl { flag::LAYOUTRTL } else { 0 },
                x: 0.0,
                y: 0.0,
                width: 200.0,
                height: 100.0,
                ..Default::default()
            },
            children: child_ids,
        });
        for child in children {
            t.items.push(Item {
                node: child,
                children: vec![],
            });
        }
        Producer::new(1, 1).unwrap().walked(t).unwrap().unwrap()
    };
    // 1. RTL horizontal overflow extending left into negative x:
    //    child1 at x = 100..200, child2 at x = -150..-50 -> span [-150, 200] = 350 wide!
    let rtl_rev = build(
        true,
        vec![
            Node {
                node: 2,
                generation: 1,
                kind: Kind::Box as u32,
                x: 100.0,
                y: 0.0,
                width: 100.0,
                height: 50.0,
                ..Default::default()
            },
            Node {
                node: 3,
                generation: 1,
                kind: Kind::Box as u32,
                x: -150.0,
                y: 0.0,
                width: 100.0,
                height: 50.0,
                ..Default::default()
            },
        ],
    );
    let (w, h) = measure_scroll_extent(&rtl_rev);
    assert!(
        (w - 350.0).abs() < 0.01 && (h - 50.0).abs() < 0.01,
        "RTL negative x scroll extent must span full range [-150, 200] = 350; got ({w}, {h})"
    );

    // 2. Column-reverse / upward overflow into negative y:
    //    child at y = -220..80 -> span [-220, 80] = 300 tall!
    let rev_y = build(
        false,
        vec![Node {
            node: 2,
            generation: 1,
            kind: Kind::Box as u32,
            x: 0.0,
            y: -220.0,
            width: 200.0,
            height: 300.0,
            ..Default::default()
        }],
    );
    let (w, h) = measure_scroll_extent(&rev_y);
    assert!(
        (w - 200.0).abs() < 0.01 && (h - 300.0).abs() < 0.01,
        "negative y scroll extent must span [-220, 80] = 300; got ({w}, {h})"
    );

    // 3. Standard positive coordinates preserve exact [0, max] behavior (including leading offset).
    let pos_rev = build(
        false,
        vec![Node {
            node: 2,
            generation: 1,
            kind: Kind::Box as u32,
            x: 20.0,
            y: 30.0,
            width: 180.0,
            height: 320.0,
            ..Default::default()
        }],
    );
    let (w, h) = measure_scroll_extent(&pos_rev);
    assert!(
        (w - 200.0).abs() < 0.01 && (h - 350.0).abs() < 0.01,
        "positive offset extent must remain (200, 350); got ({w}, {h})"
    );

    // 4. Child completely in negative space (e.g. x = -300..-100 in a 200px container):
    //    extent from min_x=-300 to max(0, max_x=0) = 300 (or container edge).
    let all_neg = build(
        true,
        vec![Node {
            node: 2,
            generation: 1,
            kind: Kind::Box as u32,
            x: -300.0,
            y: -120.0,
            width: 200.0,
            height: 80.0,
            ..Default::default()
        }],
    );
    let (w, h) = measure_scroll_extent(&all_neg);
    assert!(
        (w - 300.0).abs() < 0.01 && (h - 120.0).abs() < 0.01,
        "fully negative child extent must span [-300, 0] x [-120, 0]; got ({w}, {h})"
    );
}

#[cfg(feature = "gestures")]
#[test]
fn gesture_reorder_sync_reads_only_through_visitor_never_casting_held() {
    #[repr(C)]
    struct ForeignSnapshot {
        sentinel: [u64; 2],
    }
    extern "C" fn query_list(_ctx: *mut c_void, _list_node: u32, out8: *mut f64) -> bool {
        let g = unsafe { core::slice::from_raw_parts_mut(out8, 8) };
        g.copy_from_slice(&[0.0, 0.0, 320.0, 200.0, 0.0, 0.0, 100.0, 0.0]);
        true
    }
    extern "C" fn collect_handle(ctx: *mut c_void, handle_node: u32, disabled: bool) {
        let out = unsafe { &mut *ctx.cast::<Vec<(u32, bool)>>() };
        out.push((handle_node, disabled));
    }
    unsafe extern "C" fn visit_foreign(
        snapshot_raw: *const c_void,
        ctx: *mut c_void,
        emit: Option<ExactReorderRowEmit>,
    ) {
        let foreign = &*snapshot_raw.cast::<ForeignSnapshot>();
        assert_eq!(
            foreign.sentinel,
            [0xdead_beef_cafe_babe, 0x1234_5678_9abc_def0]
        );
        let emit = emit.expect("visitor emit callback");
        let list = ExactReorderRow {
            node: 100,
            role: 0,
            index: 2,
            id_len: 5,
            ..Default::default()
        };
        emit(ctx, &list, b"taskswork".as_ptr(), 9);
        // Both targets have no mounted rows. Only one is empty.
        for (node, count, name) in [(110, 2, b"nextwork"), (120, 0, b"donework")] {
            let target = ExactReorderRow {
                node,
                role: 0,
                index: count,
                id_len: 4,
                ..Default::default()
            };
            emit(ctx, &target, name.as_ptr(), name.len());
        }
        for (node, idx, key, y) in [(101, 0, b"a" as &[u8], 0.0), (102, 1, b"b", 50.0)] {
            let slot = ExactReorderRow {
                node,
                role: 1,
                parent_list: 100,
                row_node: node,
                index: idx,
                row_y: y,
                row_height: 50.0,
                ..Default::default()
            };
            emit(ctx, &slot, key.as_ptr(), key.len());
        }
        let handle = ExactReorderRow {
            node: 201,
            role: 2,
            parent_list: 100,
            row_node: 101,
            ..Default::default()
        };
        emit(ctx, &handle, ptr::null(), 0);
    }

    let foreign = ForeignSnapshot {
        sentinel: [0xdead_beef_cafe_babe, 0x1234_5678_9abc_def0],
    };
    unsafe {
        let gesture = gestures::exact_gesture_session_create();
        let mut handles: Vec<(u32, bool)> = Vec::new();
        assert!(!gestures::exact_gesture_reorder_sync_snapshot(
            gesture,
            (&foreign as *const ForeignSnapshot).cast(),
            Some(visit_foreign),
            0.0,
            (&raw mut handles).cast(),
            Some(query_list),
            Some(collect_handle),
        ));
        assert_eq!(handles, vec![(201, false)]);
        assert_eq!(
            gestures::exact_gesture_reorder_available_actions(gesture, 201, ptr::null_mut(), None),
            0b10
        );
        assert!(
            !gestures::exact_gesture_reorder_step_action(gesture, 201, 2, 110, 0.1),
            "a window without rows is not an empty list"
        );
        extern "C" fn covered(ctx: *mut c_void, node: u32, out: *mut f64) -> bool {
            let visible = query_list(ctx, node, out);
            if node == 120 {
                unsafe { *out.add(3) = 0.0 };
            }
            visible
        }
        // The same installed action becomes usable once the inset retreats.
        for (query, expected) in [
            (covered as gestures::ExactReorderListQuery, false),
            (query_list, true),
        ] {
            assert!(gestures::exact_gesture_reorder_refresh(
                gesture,
                0.2,
                201,
                ptr::null_mut(),
                Some(query)
            ));
            assert_eq!(
                gestures::exact_gesture_reorder_step_action(gesture, 201, 2, 120, 0.2),
                expected
            );
        }
        gestures::exact_gesture_session_free(gesture);
    }
}

#[cfg(all(exact_native, feature = "gestures"))]
#[test]
fn session_snapshot_visit_reorders_syncs_empty_and_populated_scenes() {
    use exact_scene::{Item, Kind, Node, Producer, Reorder, Tables};
    extern "C" fn query_list(_ctx: *mut c_void, list: u32, out: *mut f64) -> bool {
        let g = unsafe { core::slice::from_raw_parts_mut(out, 9) };
        let x = if list == 30 { 360. } else { 0. };
        g.copy_from_slice(&[x, 0., 320., 200., 0., 0., 100., x, 0.]);
        true
    }
    extern "C" fn collect_handle(ctx: *mut c_void, handle_node: u32, disabled: bool) {
        let out = unsafe { &mut *ctx.cast::<Vec<(u32, bool)>>() };
        out.push((handle_node, disabled));
    }

    let mut producer = Producer::new(1, 1).unwrap();
    let empty = producer
        .walked(Tables {
            roots: vec![1],
            items: vec![Item {
                node: Node {
                    node: 1,
                    generation: 1,
                    kind: Kind::Box as u32,
                    ..Default::default()
                },
                children: vec![],
            }],
            ..Default::default()
        })
        .unwrap()
        .unwrap();
    producer
        .acknowledge(&exact_scene::Acknowledgement::new(
            empty.header.session,
            empty.header.revision,
            empty.header.generation,
        ))
        .unwrap();

    let mut tables = Tables {
        roots: vec![10, 30],
        items: vec![
            Item {
                node: Node {
                    node: 10,
                    generation: 1,
                    kind: Kind::Box as u32,
                    width: 320.0,
                    height: 200.0,
                    ..Default::default()
                },
                children: vec![11, 12],
            },
            Item {
                node: Node {
                    node: 11,
                    generation: 1,
                    kind: Kind::Box as u32,
                    y: 0.0,
                    width: 320.0,
                    height: 44.0,
                    ..Default::default()
                },
                children: vec![21],
            },
            Item {
                node: Node {
                    node: 12,
                    generation: 1,
                    kind: Kind::Box as u32,
                    y: 44.0,
                    width: 320.0,
                    height: 44.0,
                    ..Default::default()
                },
                children: vec![22],
            },
            Item {
                node: Node {
                    node: 21,
                    generation: 1,
                    kind: Kind::Box as u32,
                    width: 24.0,
                    height: 24.0,
                    ..Default::default()
                },
                children: vec![],
            },
            Item {
                node: Node {
                    node: 22,
                    generation: 1,
                    kind: Kind::Box as u32,
                    width: 24.0,
                    height: 24.0,
                    ..Default::default()
                },
                children: vec![],
            },
        ],
        ..Default::default()
    };
    tables.items.push(Item {
        node: Node {
            node: 30,
            generation: 1,
            kind: Kind::Box as u32,
            x: 360.,
            width: 320.,
            height: 200.,
            ..Default::default()
        },
        children: vec![],
    });
    tables.sides.reorders.insert(
        30,
        (
            Reorder {
                node: 30,
                role: 0,
                first_y: 67.5,
                id_len: 4,
                ..Default::default()
            },
            "doneboard".into(),
        ),
    );
    tables.sides.reorders.insert(
        10,
        (
            Reorder {
                node: 10,
                role: 0,
                index: 2,
                id_len: 4,
                ..Default::default()
            },
            "listboard".into(),
        ),
    );
    for (node, idx, key) in [(11u32, 0, "first"), (12, 1, "second")] {
        tables.sides.reorders.insert(
            u64::from(node),
            (
                Reorder {
                    node,
                    role: 1,
                    parent_list: 10,
                    row_node: node,
                    index: idx,
                    ..Default::default()
                },
                key.into(),
            ),
        );
    }
    for (handle, row_node) in [(21u32, 11), (22, 12)] {
        tables.sides.reorders.insert(
            u64::from(handle),
            (
                Reorder {
                    node: handle,
                    role: 2,
                    parent_list: 10,
                    row_node,
                    ..Default::default()
                },
                String::new(),
            ),
        );
    }
    let populated = producer.walked(tables).unwrap().unwrap();

    unsafe {
        let snap = exact_snapshot_create();
        let gesture = gestures::exact_gesture_session_create();
        let mut handles: Vec<(u32, bool)> = Vec::new();
        assert!(exact_snapshot_apply(
            snap,
            (&empty as *const Revision).cast()
        ));
        assert!(!gestures::exact_gesture_reorder_sync_snapshot(
            gesture,
            snap,
            Some(exact_snapshot_visit_reorders),
            0.0,
            (&raw mut handles).cast(),
            Some(query_list),
            Some(collect_handle),
        ));
        assert!(handles.is_empty());

        assert!(exact_snapshot_apply(
            snap,
            (&populated as *const Revision).cast()
        ));
        assert!(!gestures::exact_gesture_reorder_sync_snapshot(
            gesture,
            snap,
            Some(exact_snapshot_visit_reorders),
            0.0,
            (&raw mut handles).cast(),
            Some(query_list),
            Some(collect_handle),
        ));
        assert_eq!(handles, vec![(21, false), (22, false)]);
        assert_eq!(
            gestures::exact_gesture_reorder_available_actions(gesture, 21, ptr::null_mut(), None),
            0b10
        );
        assert_eq!(
            gestures::exact_gesture_reorder_available_actions(gesture, 22, ptr::null_mut(), None),
            0b01
        );
        // Hold back the next snapshot until the release spring has nearly settled.
        for (phase, x, y, t) in [(0, 50., 22., 0.), (1, 410., 95., 0.1), (2, 410., 95., 0.2)] {
            gestures::exact_gesture_reorder_step_pointer(
                gesture,
                1,
                phase,
                x,
                y,
                t,
                &21,
                1,
                ptr::null_mut(),
                None,
            );
        }
        let mut nodes = [0; 4];
        let mut values = [0.; 9];
        gestures::exact_gesture_advance(gesture, 1.);
        assert!(gestures::exact_gesture_reorder_lifted(
            gesture,
            1.,
            nodes.as_mut_ptr(),
            values.as_mut_ptr()
        ));
        assert_eq!(nodes[3], 30);
        assert!((values[5] - 67.5).abs() < 0.1, "{values:?}");
        gestures::exact_gesture_session_free(gesture);
        exact_snapshot_free(snap);
    }
}
