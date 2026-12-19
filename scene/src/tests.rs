use super::*;

#[test]
fn schema_owns_tiering_roles_and_debug_fields() {
    assert_eq!(Kind::Box.tier(Host::Uikit, 0), Tier::Nothing);
    assert_eq!(Kind::Box.tier(Host::Uikit, flag::FOCUSABLE), Tier::View);
    assert_eq!(Kind::Text.tier(Host::Uikit, 0), Tier::View);
    assert_eq!(Kind::Text.tier(Host::Painted, 0), Tier::Layer);
    assert_eq!(Kind::Pressable.tier(Host::Painted, Kind::Pressable.flags()), Tier::Nothing);
    assert_eq!(Kind::Pressable.role(), Role::Button);
    assert!(Kind::Button.drawn_by_role() && Kind::Field.drawn_by_role());
    assert!(!Kind::Pressable.drawn_by_role() && !Kind::Text.drawn_by_role());
    assert!(Role::Button.from_content() && !Role::Textbox.from_content());
    assert_ne!(Kind::Field.flags() & flag::EDITABLE, 0);
    assert_eq!(Role::named("textbox"), Some(Role::Textbox));
    assert_eq!(Role::of(Role::List as u32), Some(Role::List));
    assert_eq!(Presentation::from_kernel("modal"), Some(Presentation::Sheet));
    assert_eq!(Presentation::from_kernel(""), Some(Presentation::Push));
    assert_eq!(Presentation::from_kernel("fullscreen"), Some(Presentation::FullScreen));
    assert_eq!(Presentation::from_kernel("modal-on-compact"), Some(Presentation::ModalOnCompact));
    assert_eq!(Presentation::from_kernel("unknown"), None);
    let non_modal = Entry::new(1, 2, 1, 0, Presentation::Push as u32, 1, 0, 0);
    assert_eq!(non_modal.modal_group_id(), None);
    let modal = Entry::new(2, 3, 1, 0, Presentation::Sheet as u32, 2, 2, 0);
    assert_eq!(modal.modal_group_id(), Some(2));
    use exact_schema::{ControlKind, NodeType};
    assert_eq!(kind_of_schema(NodeType::Control, Some(ControlKind::Button)), Some(Kind::Button));
    assert_eq!(kind_of_schema(NodeType::Control, Some(ControlKind::Switch)), Some(Kind::Switch));
    assert_eq!(kind_of_schema(NodeType::SvgPath, None), Some(Kind::SvgPart));
    assert_eq!(kind_of_schema(NodeType::Control, None), None);
    assert!(Role::Tab.control() && Role::Tab.from_content() && !Role::Tabpanel.control());
    assert!(!Role::Generic.takes_name() && Role::Region.takes_name());
    assert_eq!(Role::List.contains(), &[Role::Listitem]);
    assert_eq!(Role::authored("Presentation"), Ok(Some(Role::None)));
    assert_eq!(Role::authored("nonsense tab link"), Ok(Some(Role::Tab)));
    assert!(Role::authored("doc-noteref").unwrap_err().contains("doc-noteref"), "an excluded role");
    assert_eq!(Role::authored(" "), Ok(None));
    assert!(Role::authored("nonsense").is_err());
    assert!(Role::Heading.presented(Host::Uikit) && !Role::Feed.presented(Host::Uikit));
    assert!(Role::Listitem.presented(Host::Uikit), "a list's row is a plain UIKit element");
    assert!(Role::Link.presented(Host::Uikit) && Kind::Progress.presented(Host::Uikit));
    assert!(Role::Listitem.presented(Host::Painted));
    assert!(Kind::Scroll.presented(Host::Uikit) && !Kind::Canvas.presented(Host::Uikit));
    assert_eq!(serde_json::to_value(Node { node: 7, ..Node::default() }).unwrap()["node"], 7);
    assert!(C_HEADER.contains("uint64_t session;") && C_HEADER.contains("uint32_t text_offset;"));
    assert!(SWIFT.contains("var texts: UnsafeBufferPointer<ExactSceneText>"));
    assert!(SWIFT.contains("case .`button`: return .button"));
    assert!(SWIFT.contains("case .`switch`: return []"));
    assert!(SWIFT.contains("case `graphicsdocument` = "));
    assert!(SWIFT.contains("case .`box`: t = .`nothing`"));
}

#[test]
fn a_revision_reads_back_from_its_serialized_form() {
    let mut sides = Sides::default();
    let text = Text { node: 3, ..Text::default() };
    sides.texts.insert(3, (text, "Hello".into()));
    let item = Item { node: Node { node: 3, generation: 1, ..Node::default() }, children: vec![] };
    let header = Header { schema: SCHEMA, session: 2, revision: 1, whole: 1, ..Header::default() };
    let revision = encode(header, &[3], &[&item], &sides, vec![]).unwrap();
    assert_eq!(revision.header.tables, 1 << Table::Node as u32 | 1 << Table::Text as u32);
    let back: Revision = serde_json::from_value(serde_json::to_value(&revision).unwrap()).unwrap();
    assert_eq!(back, revision);
    assert_eq!(Tables::of(&back).unwrap().sides.texts[&3].1, "Hello");
}

#[test]
fn snapshots_refuse_wrong_order_session_and_generation() {
    let header = Header {
        schema: SCHEMA,
        session: 4,
        generation: 2,
        revision: 9,
        base: 7,
        ..Header::default()
    };
    let follows = |r: &Revision, (session, generation, revision)| {
        let header = Header { session, generation, revision, ..header };
        Snapshot { header, ..Snapshot::default() }.apply(r).is_ok()
    };
    let change = Revision { header, ..Revision::default() };
    for schema in [220, 222, 223, 224, 227, 228, 229, 230, 231, 232, 233, 234, 235, 236, 237, 238] {
        let old = Revision { header: Header { schema, ..header }, ..Revision::default() };
        assert!(!follows(&old, (4, 2, 7)), "accepted obsolete native schema {schema}");
    }
    assert!(follows(&change, (4, 2, 7)), "a change need not be its base plus one");
    assert!(!follows(&change, (5, 2, 7)));
    assert!(!follows(&change, (4, 1, 7)));
    assert!(!follows(&change, (4, 2, 6)));
    assert!(!follows(&change, (4, 2, 8)));
    let whole = Revision { header: Header { whole: 1, ..header }, ..Revision::default() };
    assert!(follows(&whole, (4, 2, 3)) && !follows(&whole, (4, 2, 9)));
}

/// Root 1 over node 2, which shows `text`.
fn text(text: &str) -> Tables {
    let item = |node, children: Vec<u32>| Item {
        node: Node { node, generation: 1, ..Node::default() },
        children,
    };
    let mut tables = Tables {
        roots: vec![1],
        items: vec![item(1, vec![2]), item(2, vec![])],
        ..Tables::default()
    };
    tables.sides.texts.insert(2, (Text { node: 2, ..Text::default() }, text.into()));
    tables
}

fn ack(revision: u64) -> Acknowledgement {
    Acknowledgement { session: 1, generation: 1, revision }
}

#[test]
fn an_unchanged_walk_needs_no_revision_number() {
    let mut producer = Producer::new(1, 1).unwrap();
    producer.revision = u64::MAX - 1;
    producer.walked(text("held")).unwrap().unwrap();
    producer.acknowledge(&ack(u64::MAX)).unwrap();
    assert!(producer.walked(text("held")).unwrap().is_none());
    assert!(producer.walked(text("changed")).unwrap_err().contains("sequence exhausted"));
    assert!(producer.based());
}

/// Hold 1, take 2 and apply it, change twice, acknowledge 2: one change follows, against 2.
/// Seeded, the producer forgets what is in flight, and so publishes while it is.
fn in_flight(seeded: bool) -> Refusal {
    let (mut producer, mut consumer) = (Producer::new(1, 1)?, Snapshot::default());
    consumer.apply(&producer.next(text("a"))?.ok_or("whole")?)?;
    producer.acknowledge(&ack(1))?;
    consumer.apply(&producer.next(text("b"))?.ok_or("a change")?)?;
    for t in ["c", "d"] {
        if seeded {
            producer.out = None;
        }
        if let Some(r) = producer.next(text(t))? {
            consumer.apply(&r)?;
        }
    }
    producer.acknowledge(&ack(2))?;
    let change = producer.take().ok_or("the change made on the acknowledgement")?;
    assert_eq!((change.header.revision, change.header.base, producer.take()), (3, 2, None));
    consumer.apply(&change)?;
    match consumer.tables() == text("d") {
        true => Ok(()),
        false => Err("revision 3 applied is not the fresh walk".into()),
    }
}

#[test]
fn one_revision_is_in_flight_and_what_changes_meanwhile_coalesces() {
    assert_eq!(in_flight(false), Ok(()));
}

#[test]
fn seeded_a_producer_that_publishes_while_one_is_in_flight() {
    let refusal = in_flight(true).unwrap_err();
    assert!(refusal.contains("revision 3 on base 1 does not follow the held 2"), "{refusal}");
}

#[test]
fn an_acknowledgement_of_a_replaced_revision_is_refused_by_name() {
    let mut producer = Producer::new(1, 1).unwrap();
    producer.next(text("a")).unwrap();
    producer.acknowledge(&ack(1)).unwrap();
    producer.offer(text("b")).unwrap();
    producer.offer(text("c")).unwrap();
    let refusal = producer.acknowledge(&ack(2)).unwrap_err();
    assert!(refusal.contains("revision 2 was replaced before it was taken"), "{refusal}");
    let refusal = producer.acknowledge(&ack(3)).unwrap_err();
    assert!(refusal.contains("revision 3 was published but not taken"), "{refusal}");
    let taken = producer.take().unwrap();
    assert_eq!((taken.header.revision, taken.header.base), (3, 1));
    producer.acknowledge(&ack(3)).unwrap();
    producer.offer(text("a")).unwrap();
    assert!(producer.acknowledge(&ack(2)).unwrap_err().contains("not published since"));
}

#[test]
fn presentation_reports_the_first_kind_before_roles_even_with_a_drawer() {
    let mut revision = Revision {
        nodes: vec![
            Node { kind: Kind::Canvas as u32, node: 9, ..Node::default() },
            Node { kind: u32::MAX, node: 7, ..Node::default() },
        ],
        roles: vec![Authored::new(9, u32::MAX, 0, 0)],
        ..Revision::default()
    };
    let check = |result: Refusal, name: &str, node: u32| {
        assert_eq!(
            result.unwrap_err(),
            format!("appkit does not present {name} (node {node}); see scene/tables/scene.json")
        );
    };
    let unknown = "a value outside the scene's table";
    check(revision.presentable(Host::Appkit), "Canvas", 9);
    check(revision.presentable_with_canvas(Host::Appkit), unknown, 7);
    revision.nodes.pop();
    check(revision.presentable_with_canvas(Host::Appkit), unknown, 9);
    revision.nodes[0].kind = Kind::Text as u32;
    check(revision.presentable(Host::Appkit), unknown, 9);
}

#[test]
fn only_uikit_with_a_canvas_drawer_admits_a_canvas() {
    let mut fixture = Revision {
        nodes: vec![Node { kind: Kind::Canvas as u32, node: 4, ..Node::default() }],
        ..Revision::default()
    };
    assert_eq!(
        fixture.presentable(Host::Uikit).unwrap_err(),
        "uikit does not present Canvas (node 4); see scene/tables/scene.json"
    );
    assert_eq!(fixture.presentable_with_canvas(Host::Uikit), Ok(()));
    assert_eq!(fixture.presentable_with_canvas(Host::Appkit), Ok(()));
    assert_eq!(fixture.presentable_with_canvas(Host::Painted), fixture.presentable(Host::Painted));
    fixture.roles.push(Authored::new(4, Role::Feed as u32, 0, 0));
    assert_eq!(
        fixture.presentable_with_canvas(Host::Uikit).unwrap_err(),
        "uikit does not present feed (node 4); see scene/tables/scene.json"
    );
}

#[test]
fn appkit_inherits_native_controls_and_adds_desktop_controls() {
    assert!(!Kind::Checkbox.presented(Host::Uikit));
    for host in [Host::Uikit, Host::Appkit] {
        assert!(Role::Switch.presented(host));
        assert!(Role::Checkbox.presented(host));
        assert_eq!(Kind::Switch.presented(host), Kind::Select.presented(host));
        assert_eq!(Kind::Range.presented(host), Kind::Select.presented(host));
        assert_eq!(Role::Slider.presented(host), Kind::Range.presented(host));
    }
    assert!(Kind::Checkbox.presented(Host::Appkit));
    assert!(!Kind::Radio.presented(Host::Appkit));
    assert!(!Kind::WebView.presented(Host::Uikit));
    assert_eq!(Kind::WebView.presented(Host::Appkit), Kind::Video.presented(Host::Uikit));
    assert!(Role::Dialog.presented(Host::Appkit) && !Role::Dialog.presented(Host::Uikit));
    assert!(Role::Listbox.presented(Host::Appkit));
    assert!(!Role::Listbox.presented(Host::Uikit));
    assert!(Role::Listbox.contains().contains(&Role::Option));
    assert!(Role::Option.presented(Host::Appkit));
    assert!(Role::Menu.presented(Host::Appkit) && Role::Menu.presented(Host::Uikit));
    assert!(Role::Menuitem.presented(Host::Appkit) && Role::Menuitem.presented(Host::Uikit));
    // Desktop landmarks and widgets AppKit presents and UIKit does not (Core-AAM 1.2's AX API).
    for role in [Role::Navigation, Role::Complementary, Role::Search, Role::Toolbar, Role::Tree] {
        assert!(role.presented(Host::Appkit) && !role.presented(Host::Uikit), "{role:?}");
    }
    // Tiers match UIKit 1:1 (preventing Rust/Swift drift).
    for kind in [Kind::Box, Kind::Text, Kind::Button, Kind::Checkbox, Kind::Switch, Kind::Range] {
        assert_eq!(kind.tier(Host::Appkit, 0), kind.tier(Host::Uikit, 0));
    }
}

#[test]
fn shadow_wire_codec_round_trips_multi_layer_and_inset_and_refuses_corrupt_wire() {
    use crate::shadow::{decode_base64_wire, encode_base64_wire, ShadowLayer};
    let layers = vec![
        ShadowLayer {
            inset: false,
            offset_x: 0.0,
            offset_y: 4.0,
            blur: 12.0,
            spread: -2.0,
            light_rgba: 0x0000_0040,
            dark_rgba: 0x0000_0080,
        },
        ShadowLayer {
            inset: true,
            offset_x: 1.5,
            offset_y: 2.0,
            blur: 6.0,
            spread: 1.0,
            light_rgba: 0xffff_ff30,
            dark_rgba: 0x1122_3344,
        },
    ];
    let wire = encode_base64_wire(&layers).expect("encode 2 shadow layers");
    let decoded = decode_base64_wire(&wire).expect("decode 2 shadow layers");
    assert_eq!(decoded, layers);

    // W1 seeds: empty, >8 layers, bad magic, bad version, trailing garbage, negative blur.
    assert!(encode_base64_wire(&[]).is_err());
    assert!(encode_base64_wire(&vec![layers[0]; 9]).is_err());
    assert!(decode_base64_wire("").is_err());
    assert!(decode_base64_wire("AAAA").is_err());
    let mut bad_bytes = crate::shadow::encode_bytes(&layers).unwrap();
    bad_bytes[0] = b'X';
    assert!(crate::shadow::decode_bytes(&bad_bytes).is_err());
    let mut bad_ver = crate::shadow::encode_bytes(&layers).unwrap();
    bad_ver[4] = 99;
    assert!(crate::shadow::decode_bytes(&bad_ver).is_err());
    let mut bad_flags = crate::shadow::encode_bytes(&layers).unwrap();
    bad_flags[6] = 0x02;
    assert!(crate::shadow::decode_bytes(&bad_flags).is_err());
}

#[test]
fn node_record_keeps_its_wire_layout() {
    assert_eq!(std::mem::size_of::<Node>(), 40);
    assert_eq!(std::mem::align_of::<Node>(), 4);
    assert_eq!(std::mem::offset_of!(Node, flags), 12);
    assert_eq!(std::mem::offset_of!(Node, children_count), 36);
}

#[test]
fn field_multiline_flag_projects_for_textarea_only_and_refuses_seed() {
    use exact_engine_api::{Engine, Measurement, Metrics, StyledPlatform, Viewport};
    struct Mono;
    impl StyledPlatform for Mono {
        fn measure(&self, r: &Measurement<'_>) -> Metrics {
            let size = r.runs.first().map_or(16.0, |run| run.style.font_size);
            Metrics::new(40.0, size, size * 0.8)
        }
    }
    assert_eq!(flag::FIELDMULTILINE, 1 << 19);
    assert_eq!(flag::FIELDMULTILINE & flag::LAYOUTRTL, 0);
    assert!(SWIFT.contains("static let fieldMultiline: UInt32 = 1 << 19"));
    assert_eq!(flag::IMAGELAZY, 1 << 20);
    assert!(SWIFT.contains("static let imageLazy: UInt32 = 1 << 20"));

    let plan = contract::compile(
        r#"component App
  state a = ""
  state b = ""
  view
    column
      input value=a aria-label="Single" testId="single"
      textarea value=b aria-label="Multi" testId="multi"
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(
        plan,
        1,
        exact_core_engine::HostInputs {
            viewport: Viewport { width: 390.0, height: 844.0, font: 17.0 },
            platform: Box::new(Mono),
            column: exact_core_plan::StyleColumn::Web,
        },
    )
    .unwrap();
    engine.open("/").unwrap();
    let rev = engine.take_revision().unwrap().unwrap();
    let fields: Vec<u32> =
        rev.nodes.iter().filter(|n| n.kind == Kind::Field as u32).map(|n| n.flags).collect();
    assert_eq!(fields.len(), 2);
    let multiline_count = fields.iter().filter(|&&f| f & flag::FIELDMULTILINE != 0).count();
    assert_eq!(
        multiline_count, 1,
        "exactly the textarea field must set flag::FIELDMULTILINE (input must keep it clear)"
    );
    let check_distinct = |flags: &[u32]| {
        flags.iter().filter(|&&f| f & flag::FIELDMULTILINE != 0).count() == 1
            && flags.iter().filter(|&&f| f & flag::FIELDMULTILINE == 0).count() == 1
    };
    assert!(check_distinct(&fields));
    // W1 negative control: stripping FIELDMULTILINE fails the invariant.
    let stripped: Vec<u32> = fields.iter().map(|&f| f & !flag::FIELDMULTILINE).collect();
    assert!(!check_distinct(&stripped));
}

fn projected_change(producer: &mut Producer, base: &mut Box<Tables>, value: &str) -> Revision {
    let before = producer.snapshot().tables();
    producer
        .publish_projected_delta(
            base,
            (),
            |_| (vec![], text(value).sides, vec![]),
            |held, _| assert_eq!(held.as_ref(), &before),
            |projection, (), rows, removed| {
                assert!(removed.is_empty());
                projection.sides = rows;
                Ok(())
            },
        )
        .unwrap()
        .unwrap()
}

#[test]
fn an_unchanged_overlay_keeps_the_displayed_base_when_the_projection_changes() {
    use alloc::borrow::Cow;
    let mut producer = Producer::new(1, 1).unwrap();
    let shown = text("shown");
    let edited = text("edited");
    let mut consumer = Snapshot::default();
    let first = producer.walk_projection(None, Cow::Borrowed(&shown)).unwrap().unwrap();
    consumer.apply(&first).unwrap();
    producer.acknowledge(&ack(1)).unwrap();
    assert!(producer.acknowledged_tables().is_none());

    // Composition hides the edit. The caller now holds the edited projection.
    assert!(producer.walk_projection(Some(&shown), Cow::Owned(shown.clone())).unwrap().is_none());
    let change = producer.walk_projection(Some(&edited), Cow::Borrowed(&edited)).unwrap().unwrap();
    assert_eq!(change.header.base, 1);
    consumer.apply(&change).unwrap();
    assert_eq!(consumer.tables(), edited);
    producer.acknowledge(&ack(2)).unwrap();
    assert!(producer.acknowledged_tables().is_none());
}

#[test]
fn the_projected_base_survives_an_effect_and_a_return_to_whole_comparison() {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut base = Box::new(text("a"));
    producer.walked(text("a")).unwrap();
    producer.acknowledge(&ack(1)).unwrap();
    let bad = Item { node: Node { node: 2, generation: 2, ..Node::default() }, children: vec![] };
    let refused = producer.publish_projected_delta(
        &mut base,
        bad,
        |bad| (vec![bad], Sides::default(), vec![]),
        |_, _| {},
        |_, _, _, _| panic!("installed a refused change"),
    );
    assert!(refused.is_err());
    assert_eq!(producer.snapshot().tables(), text("a"));
    assert_eq!(projected_change(&mut producer, &mut base, "b").header.base, 1);
    producer.acknowledge(&ack(2)).unwrap();
    assert!(producer.acknowledged_tables().is_none());
    assert_eq!(producer.effect_revision().unwrap().header.base, 2);
    producer.acknowledge(&ack(3)).unwrap();
    assert!(producer.walked(text("c")).is_err());
    assert!(producer.walked_from(Some(&base), text("b")).unwrap().is_none());
    let next = producer.walked_from(Some(&base), text("c")).unwrap().unwrap();
    assert_eq!((next.header.base, next.header.revision), (3, 4));
    assert_eq!(producer.snapshot().tables(), text("c"));
    producer.acknowledge(&ack(4)).unwrap();
    *base = text("c");
    assert_eq!(projected_change(&mut producer, &mut base, "d").header.base, 4);
    producer.refused();
    let whole = producer.walked_from(Some(&base), text("d")).unwrap().unwrap();
    assert_eq!((whole.header.base, whole.header.whole), (0, 1));
}

#[test]
fn queued_walks_coalesce_against_the_projected_revision_in_flight() {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut consumer = Snapshot::default();
    let mut base = Box::new(text("a"));
    consumer.apply(&producer.walked(text("a")).unwrap().unwrap()).unwrap();
    producer.acknowledge(&ack(1)).unwrap();
    consumer.apply(&projected_change(&mut producer, &mut base, "b")).unwrap();
    assert!(producer.next(text("c")).unwrap().is_none());
    assert!(producer.next(text("d")).unwrap().is_none());
    producer.acknowledge(&ack(2)).unwrap();
    let change = producer.take().unwrap();
    assert_eq!((change.header.base, change.header.revision), (2, 3));
    consumer.apply(&change).unwrap();
    assert_eq!(consumer.tables(), text("d"));
    assert!(producer.take().is_none());
}

#[test]
fn publish_delta_with_does_not_run_install_callback_when_walked_apply_refuses() {
    let mut producer = Producer::new(1, 1).unwrap();
    let rev1 = producer.walked(text("a")).unwrap().expect("whole revision");
    producer.acknowledge(&ack(rev1.header.revision)).unwrap();
    let mut installed = false;
    // Replacing node 2 with generation 2 without removing node 2 causes `walked.apply` to refuse.
    let bad_item =
        Item { node: Node { node: 2, generation: 2, ..Node::default() }, children: vec![] };
    let err = producer.publish_delta_with(
        &[1],
        &[&bad_item],
        &Sides::default(),
        vec![],
        |_, _| {},
        || {
            installed = true;
            Ok(text("b"))
        },
    );
    assert!(err.is_err(), "generation bump without removal must refuse");
    assert!(
        !installed,
        "build_next_tables / install must not execute when publish_delta_with refuses"
    );
    // Producer remains clean and based for a subsequent valid delta.
    assert!(producer.based());
}

#[test]
fn motion_exka_wire_codec_roundtrips_and_rejects_malformed_payloads() {
    use crate::motion::{
        decode_base64_wire, decode_wire, encode_base64_wire, encode_wire, WireAnim, WireEasing,
        WireStop,
    };
    let sample_stop = |offset: f32| WireStop {
        offset,
        easing: None,
        opacity: Some(offset),
        translate: Some([0.0, 12.0, 0.0, 0.0]),
        scale: Some(0.95),
        rotate: Some(-4.0),
        background: Some([0x1122_33ff, 0x4455_66ff]),
    };
    let valid_enter = vec![WireAnim {
        name: "onboardingIn".into(),
        duration_ms: 400.0,
        delay_ms: -50.0,
        iterations: 1.5,
        infinite: false,
        paused: false,
        direction: 2,
        fill_mode: 3,
        easing: WireEasing::CubicBezier { x1: 0.2, y1: 0.0, x2: 0.0, y2: 1.0 },
        stops: vec![sample_stop(0.0), sample_stop(1.0)],
    }];
    let valid_exit = vec![WireAnim {
        name: "fadeOut".into(),
        duration_ms: 180.0,
        delay_ms: 0.0,
        iterations: 1.0,
        infinite: false,
        paused: false,
        direction: 0,
        fill_mode: 1,
        easing: WireEasing::EaseIn,
        stops: vec![
            WireStop {
                offset: 0.0,
                easing: None,
                opacity: Some(1.0),
                translate: None,
                scale: None,
                rotate: None,
                background: None,
            },
            WireStop {
                offset: 1.0,
                easing: None,
                opacity: Some(0.0),
                translate: None,
                scale: None,
                rotate: None,
                background: None,
            },
        ],
    }];
    let b64 = encode_base64_wire(&valid_enter, &valid_exit).expect("encode EXKA");
    let (dec_enter, dec_exit) = decode_base64_wire(&b64).expect("decode EXKA");
    assert_eq!(dec_enter, valid_enter);
    assert_eq!(dec_exit, valid_exit);

    // Encoder rejects every invalid field fail-closed:
    let mut bad = valid_enter[0].clone();
    bad.duration_ms = -1.0;
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    bad.duration_ms = f32::NAN;
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    bad.duration_ms = 100.0;
    bad.delay_ms = f32::INFINITY;
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    bad.delay_ms = 0.0;
    bad.iterations = -0.5;
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    bad.iterations = f32::INFINITY;
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    bad.iterations = 1.0;
    bad.direction = 4;
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    bad.direction = 0;
    bad.fill_mode = 4;
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    bad.fill_mode = 0;
    bad.easing = WireEasing::CubicBezier { x1: f32::NAN, y1: 0.0, x2: 0.5, y2: 1.0 };
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    bad.easing = WireEasing::CubicBezier { x1: 1.5, y1: 0.0, x2: 0.5, y2: 1.0 };
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    bad.easing = WireEasing::Linear;
    // Unsorted / non-monotonic stop offsets:
    bad.stops = vec![sample_stop(0.8), sample_stop(0.2)];
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    // Out-of-range offset:
    bad.stops = vec![sample_stop(1.1)];
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    // Too many stops (>32):
    bad.stops = (0..33).map(|i| sample_stop(i as f32 / 33.0)).collect();
    assert!(encode_wire(&[bad.clone()], &[]).is_err());
    // Too many animations (>8):
    assert!(encode_wire(&vec![valid_enter[0].clone(); 9], &[]).is_err());

    // Decoder rejects corrupted raw bytes fail-closed:
    let raw = encode_wire(&valid_enter, &[]).unwrap();
    let mut bad_magic = raw.clone();
    bad_magic[0] = b'Z';
    assert!(decode_wire(&bad_magic).is_err());
    let mut bad_ver = raw.clone();
    bad_ver[4] = 2;
    assert!(decode_wire(&bad_ver).is_err());
    let mut trailing = raw.clone();
    trailing.push(0);
    assert!(decode_wire(&trailing).is_err());
    // Unknown entry flags (bit 2 = 0x04):
    // Header(7) + name_len(2) + "onboardingIn"(12) + dur(4) + delay(4) + iters(4) + dir(1) + fill(1) = offset 35
    let mut bad_entry_flags = raw.clone();
    bad_entry_flags[35] |= 0x04;
    assert!(decode_wire(&bad_entry_flags).is_err());
    // Unknown direction (>3): offset 33
    let mut bad_dir = raw.clone();
    bad_dir[33] = 4;
    assert!(decode_wire(&bad_dir).is_err());
    // Unknown fillMode (>3): offset 34
    let mut bad_fill = raw.clone();
    bad_fill[34] = 4;
    assert!(decode_wire(&bad_fill).is_err());
    // Unknown property mask bit (0x20) on stop 0:
    // After entry_flags(35): easing kind=5 (1) + 4*f32(16) + stop_count(1) + offset(4) + has_easing(1) = offset 58
    let mut bad_mask = raw.clone();
    bad_mask[58] |= 0x20;
    assert!(decode_wire(&bad_mask).is_err());
    // Base64 empty / invalid:
    assert!(decode_base64_wire("").is_err());
    assert!(decode_base64_wire("not-valid-base64!").is_err());
}

#[test]
fn malformed_border_patterns_cannot_replace_a_valid_snapshot() {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut snapshot = Snapshot::default();
    let mut screen = text("chart");
    screen.sides.paints.insert(1, (Paint { node: 1, top: 1., ..Paint::default() }, String::new()));
    snapshot.apply(&producer.next(screen.clone()).unwrap().unwrap()).unwrap();
    producer.acknowledge(&ack(1)).unwrap();
    let dash = KernelBorderStyle::Dashed as u32;
    screen.sides.border_patterns.insert(1, (BorderPattern::new(1, dash), String::new()));
    let mut change = producer.next(screen.clone()).unwrap().unwrap();
    let before = snapshot.tables();
    for styles in [0, KernelBorderStyle::Solid as u32, dash | (0xff << 24)] {
        change.border_patterns[0].styles = styles;
        let error = snapshot.apply(&change).unwrap_err();
        assert!(error.contains("BorderPattern.styles"), "{error}");
        assert_eq!(snapshot.tables(), before);
    }
    change.border_patterns[0].styles = dash;
    snapshot.apply(&change).unwrap();
    assert_eq!(snapshot.tables(), screen);
}

#[cfg(exact_native)]
#[test]
fn snapshot_apply_refuses_invalid_press_feedback_and_keyframe_anim_rows() {
    use crate::motion::{anim_flag, encode_base64_wire, WireAnim, WireEasing};
    let make_rev = |sides: &Sides| {
        let items =
            [Item { node: Node { node: 1, generation: 1, ..Node::default() }, children: vec![] }];
        let refs = [&items[0]];
        let header = Header {
            schema: SCHEMA,
            session: 1,
            generation: 1,
            revision: 1,
            base: 0,
            whole: 1,
            ..Header::default()
        };
        encode(header, &[1], &refs, sides, vec![]).unwrap()
    };
    // Invalid PressFeedback: NaN opacity, negative scale, out-of-range flags (>15)
    for pf in [
        PressFeedback::new(1, f32::NAN, 1.0, 0, 0, 1),
        PressFeedback::new(1, 1.5, 1.0, 0, 0, 1),
        PressFeedback::new(1, 0.8, -0.5, 0, 0, 4),
        PressFeedback::new(1, 0.8, f32::INFINITY, 0, 0, 4),
        PressFeedback::new(1, 0.8, 0.95, 0, 0, 16),
    ] {
        let mut sides = Sides::default();
        sides.press_feedback.insert(1, (pf, String::new()));
        let mut snap = Snapshot::default();
        assert!(snap.apply(&make_rev(&sides)).is_err(), "expected refusal for {pf:?}");
    }
    // Invalid KeyframeAnim: flags > 3, corrupt EXKA wire, flags/wire mismatch
    let mut bad_flags = Sides::default();
    bad_flags
        .keyframe_anims
        .insert(1, (KeyframeAnim::new(1, 4), encode_base64_wire(&[], &[]).unwrap()));
    assert!(Snapshot::default().apply(&make_rev(&bad_flags)).is_err());

    let mut bad_wire = Sides::default();
    bad_wire.keyframe_anims.insert(1, (KeyframeAnim::new(1, anim_flag::HAS_ENTER), "AAAA".into()));
    assert!(Snapshot::default().apply(&make_rev(&bad_wire)).is_err());

    let mut mismatch = Sides::default();
    mismatch.keyframe_anims.insert(
        1,
        (KeyframeAnim::new(1, anim_flag::HAS_ENTER), encode_base64_wire(&[], &[]).unwrap()),
    );
    assert!(Snapshot::default().apply(&make_rev(&mismatch)).is_err());

    // Valid KeyframeAnim passes Snapshot::apply
    let enter = vec![WireAnim {
        name: "ok".into(),
        duration_ms: 200.0,
        delay_ms: 0.0,
        iterations: 1.0,
        infinite: false,
        paused: false,
        direction: 0,
        fill_mode: 1,
        easing: WireEasing::Linear,
        stops: vec![],
    }];
    let mut ok = Sides::default();
    ok.keyframe_anims.insert(
        1,
        (KeyframeAnim::new(1, anim_flag::HAS_ENTER), encode_base64_wire(&enter, &[]).unwrap()),
    );
    assert!(Snapshot::default().apply(&make_rev(&ok)).is_ok());
}

#[test]
fn motion_tables_append_after_glyph_lines_preserving_base_discriminants_across_catalogues() {
    let table: serde_json::Value =
        serde_json::from_str(include_str!("../tables/scene.json")).expect("parse scene.json");
    let tables = table["tables"].as_array().expect("tables array");
    let pos = |name: &str| {
        tables
            .iter()
            .position(|row| row["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("missing table {name}"))
    };
    // Exact base discriminants for admission / vectors / tier2_text tables must remain unchanged.
    assert_eq!(pos("ContextMenu"), 41);
    assert_eq!(pos("DocumentTitle"), 42);
    assert_eq!(pos("ColourScope"), 43);
    assert_eq!(pos("VectorPaint"), 44);
    assert_eq!(pos("ScrollExtent"), 45);
    assert_eq!(pos("GlyphLines"), 46);
    assert_eq!(pos("FieldInsets"), 47);
    assert_eq!(pos("WebViewSource"), 48);
    assert_eq!(pos("AdvisoryTitle"), 49);
    assert_eq!(pos("PointerTarget"), 50);
    assert_eq!(pos("DragOffer"), 51);
    assert_eq!(pos("DropTarget"), 52);
    assert_eq!(pos("PressCue"), 53);
    assert_eq!(pos("ForegroundBlur"), 54);
    assert_eq!(pos("ScrollEdge"), 55);
    assert_eq!(pos("Refresh"), 56);
    assert_eq!(pos("PressFeedback"), 57);
    assert_eq!(pos("KeyframeAnim"), 58);
    assert_eq!(pos("LinearGradient"), 59);
    assert_eq!(pos("TextSelection"), 60);
    assert_eq!(pos("KeyboardHints"), 61);
    assert_eq!(pos("ScrollPlacement"), 62);
    assert_eq!(pos("BorderPattern"), 63);
    assert_eq!(pos("SystemBars"), 64);
    assert_eq!(pos("ScrollPolicy"), 65);
    assert_eq!(pos("ViewMargins"), 66);
    assert_eq!(pos("ControllerMargins"), 67);
    assert_eq!(pos("ScrollPosition"), 68);
    assert_eq!(pos("MarkdownRuns"), 69);
    assert_eq!(pos("AudioPlayback"), 70);
    assert_eq!(pos("ParagraphLinks"), 71);
    assert_eq!(pos("ColourRoles"), 72);
    assert_eq!(tables[pos("KeyframeAnim")]["text_codec"].as_str(), Some("exka"));

    // The runtime catalogue includes the selected tables. The vectors header always
    // includes VectorPaint and omits GlyphLines.
    let admission = include_str!(concat!(env!("OUT_DIR"), "/Scene-images-admission.swift"));
    let vectors = include_str!(concat!(env!("OUT_DIR"), "/Scene-images-vectors-admission.swift"));
    for (swift, paint, glyphs) in
        [(admission, cfg!(exact_vectors), cfg!(exact_tier2_text)), (vectors, true, false)]
    {
        let mut number = 42;
        for row in &tables[42..pos("ColourRoles")] {
            let name = row["name"].as_str().unwrap().to_ascii_lowercase();
            let prefix = format!("case `{name}` = ");
            if (name == "vectorpaint" && !paint)
                || (name == "glyphlines" && !glyphs)
                || (name == "audioplayback" && !cfg!(exact_audio))
            {
                assert!(!swift.contains(&prefix), "{name}");
                continue;
            }
            assert!(swift.contains(&format!("{prefix}{number}\n")), "{name} at {number}");
            number += 1;
        }
    }
}

#[test]
fn image_role_is_shared_but_the_trait_needs_artwork_or_the_accessibility_presenter() {
    assert_eq!(Role::authored("unknown IMG heading"), Ok(Some(Role::Image)));
    assert!(Role::Image.presented(Host::Uikit));
    assert_eq!(Role::Image.presented(Host::Appkit), cfg!(any(exact_vectors, exact_canvas_images)));
    assert!(exact_scene_images::Role::Image.presented(exact_scene_images::Host::Appkit));
    assert!(!Role::Image.control() && !Role::Image.from_content());
    assert_eq!(Role::SPELLINGS, exact_scene_images::Role::SPELLINGS);
    let implicit = "case .`image`: return [.image]";
    assert_eq!(SWIFT.contains(implicit), cfg!(exact_vectors));
    assert!(exact_scene_images::SWIFT.contains(implicit));
    assert!(exact_scene_images::VECTORS_SWIFT.contains(implicit));
    assert!(ACCESSIBILITY_SWIFT
        .contains("case .`image`: return SceneAccess(element: true, traits: [.image]"));
}

#[test]
fn switch_role_uses_optional_accessibility_traits_without_growing_core_traits() {
    assert!(Role::Switch.presented(Host::Uikit));
    assert!(Role::Switch.control() && Role::Switch.from_content());
    assert!(
        !SWIFT.contains("toggleButton"),
        "core Scene.swift must not import iOS 17 toggleButton into apps without accessibility"
    );
    assert!(SWIFT.contains("case .`switch`: return []"));
    assert!(ACCESSIBILITY_SWIFT.contains("case .`switch`:"));
    assert!(ACCESSIBILITY_SWIFT.contains("var t: UIAccessibilityTraits = [.button]"));
    assert!(
        ACCESSIBILITY_SWIFT.contains("if #available(iOS 17.0, *) { t.formUnion([.toggleButton]) }")
    );
}
