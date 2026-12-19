//! Cost-law (W10) and release-profile timing checks for `Snapshot::apply`, plus shared test helpers.
use super::*;
use std::time::Instant;

/// Include the index and count when both snapshots use in-place apply.
pub(super) fn assert_snapshot_eq(
    actual: &Snapshot,
    expected: &Snapshot,
    check_counter: bool,
    context: &str,
) {
    let Snapshot {
        header: a_header,
        roots: a_roots,
        items: a_items,
        parents: a_parents,
        sides: a_sides,
        covered: a_covered,
        authored_inert: a_authored_inert,
        modals: a_modals,
        #[cfg(any(not(target_os = "ios"), exact_native))]
            entry_index: a_entry_index,
        copied_side_rows: a_copied,
        work: _,
    } = actual;
    let Snapshot {
        header: e_header,
        roots: e_roots,
        items: e_items,
        parents: e_parents,
        sides: e_sides,
        covered: e_covered,
        authored_inert: e_authored_inert,
        modals: e_modals,
        #[cfg(any(not(target_os = "ios"), exact_native))]
            entry_index: e_entry_index,
        copied_side_rows: e_copied,
        work: _,
    } = expected;
    assert_eq!(a_header, e_header, "{context}: header differs");
    assert_eq!(a_roots, e_roots, "{context}: roots differ");
    assert_eq!(a_items, e_items, "{context}: items differ");
    assert_eq!(a_parents, e_parents, "{context}: parents differ");
    assert_eq!(a_sides, e_sides, "{context}: sides differ");
    assert_eq!(a_covered, e_covered, "{context}: covered differs");
    assert_eq!(a_authored_inert, e_authored_inert, "{context}: authored_inert differs");
    if check_counter || *a_authored_inert != 0 {
        assert_eq!(a_modals, e_modals, "{context}: modals differ");
    }

    if check_counter {
        #[cfg(any(not(target_os = "ios"), exact_native))]
        assert_eq!(a_entry_index, e_entry_index, "{context}: entry_index differs");
        assert_eq!(a_copied, e_copied, "{context}: copied_side_rows differs");
    }
}

/// Compare the retained navigation references with the entry rows.
pub(super) fn assert_entry_refs_consistent(snapshot: &Snapshot, context: &str) {
    #[cfg(all(target_os = "ios", not(exact_native)))]
    let _ = (snapshot, context);
    #[cfg(any(not(target_os = "ios"), exact_native))]
    {
        let mut expected: BTreeMap<u32, std::collections::BTreeSet<u64>> = BTreeMap::new();
        for (&visit, (entry, _)) in &snapshot.sides.entries {
            for node in [entry.node, entry.outlet] {
                if node != 0 {
                    expected.entry(node).or_default().insert(visit);
                }
            }
        }
        let actual = snapshot.entry_index.as_ref().map(|index| index.refs());
        if snapshot.sides.entries.is_empty() {
            assert!(actual.is_none(), "{context}: an entry-free snapshot owns an index");
        } else {
            assert_eq!(actual, Some(expected), "{context}: references differ from entries");
        }
    }
    entry_index_matches_rebuild(snapshot).unwrap_or_else(|e| panic!("{context}: {e}"));
}

/// Every relation of the retained entry index, and the coverage it keeps, against an index
/// built from the entry rows alone.
pub(super) fn entry_index_matches_rebuild(snapshot: &Snapshot) -> Result<(), String> {
    let mut rebuilt = snapshot.clone();
    rebuilt.cover();
    #[cfg(any(not(target_os = "ios"), exact_native))]
    if snapshot.entry_index != rebuilt.entry_index {
        return Err(format!(
            "the entry index differs from a rebuild: {:?} against {:?}",
            snapshot.entry_index, rebuilt.entry_index
        ));
    }
    if (&snapshot.covered, &snapshot.modals) != (&rebuilt.covered, &rebuilt.modals) {
        return Err("coverage differs from a rebuild".into());
    }
    Ok(())
}

/// Count how many `BY_NODE` side tables exist in the active catalogue.
pub(super) fn by_node_side_table_count() -> usize {
    struct Count(usize);
    impl Visit for Count {
        fn side<R: Side>(&mut self) {
            if R::BY_NODE {
                self.0 += 1;
            }
        }
    }
    let mut c = Count(0);
    each_side(&mut c);
    c.0
}

/// Assert that every side table present in this catalogue has at least one row.
pub(super) fn assert_all_side_tables_populated(sides: &Sides) {
    struct CheckPopulated<'a>(&'a Sides, Vec<&'static str>);
    impl Visit for CheckPopulated<'_> {
        fn side<R: Side>(&mut self) {
            if R::of(self.0).is_empty() {
                self.1.push(R::TABLE.name());
            }
        }
    }
    let mut check = CheckPopulated(sides, Vec::new());
    each_side(&mut check);
    assert!(check.1.is_empty(), "unpopulated side tables in test fixture: {:?}", check.1);
}

/// Populate one valid row in every `BY_NODE` side table of this catalogue for `node`,
/// plus a valid `Entry` row if `visit` is given.
pub(super) fn populate_all_sides_for_node(
    sides: &mut Sides,
    node: u32,
    outlet: u32,
    visit: Option<u64>,
) {
    let key = u64::from(node);
    sides.texts.insert(key, (Text { node, ..Text::default() }, format!("row-{node}")));
    sides.labels.insert(key, (Label { node, ..Label::default() }, format!("label-{node}")));
    sides.roles.insert(
        key,
        (Authored { node, role: Role::Button as u32, ..Authored::default() }, String::new()),
    );
    sides.fonts.insert(key, (Font { node, size: 14.0 }, String::new()));
    sides
        .slops
        .insert(key, (Slop { node, top: 4.0, right: 4.0, bottom: 4.0, left: 4.0 }, String::new()));
    sides.sites.insert(key, (Site::new(node, node), String::new()));
    sides.paints.insert(
        key,
        (
            Paint {
                node,
                background_light: 0xff112233,
                top: 1.0,
                top_light: u32::MAX,
                top_dark: u32::MAX,
                ..Paint::default()
            },
            String::new(),
        ),
    );
    sides
        .border_patterns
        .insert(key, (BorderPattern::new(node, KernelBorderStyle::Dashed as u32), String::new()));
    sides.stacking.insert(
        key,
        (PaintOrder { node, rank: i64::from(node), isolated: 0, policy: 0 }, String::new()),
    );
    sides
        .colours
        .insert(key, (TextColour { node, light: 0xff000000, dark: 0xffffffff }, String::new()));
    sides.clips.insert(
        key,
        (ClipRect { node, x: 0.0, y: 0.0, width: 100.0, height: 40.0 }, String::new()),
    );
    sides.scroll_extents.insert(key, (ScrollExtent::new(node, 100., 80., 1, 2), String::new()));
    sides
        .headings
        .insert(key, (Heading { node, level: 2, size: 20.0, weight: 600 }, String::new()));
    sides.typography.insert(
        key,
        (
            TextStyle {
                node,
                weight: 400,
                alignment: 0,
                own_weight: 1,
                #[cfg(exact_typography)]
                hyphens: exact_schema::Hyphens::Auto as u32,
                ..TextStyle::default()
            },
            String::new(),
        ),
    );
    #[cfg(exact_tier2_text)]
    sides.glyph_lines.insert(
        key,
        (GlyphLines { node, flags: 0, ..GlyphLines::default() }, format!("EXGL-{node}")),
    );
    #[cfg(exact_scene_colours)]
    {
        sides
            .colour_roles
            .insert(key, (ColourRoles { node, inset: 1, ..ColourRoles::default() }, String::new()));
        sides
            .row_templates
            .insert(key, (RowTemplate { node, template_id: node % 4 }, String::new()));
        sides.runtime_vectors.insert(
            key,
            (
                RuntimeVector {
                    node,
                    flags: 1,
                    fill_role: 0,
                    stroke_role: 0,
                    grad_top: 0,
                    grad_bottom: 0,
                    ..RuntimeVector::default()
                },
                format!("vec-{node}"),
            ),
        );
        sides.vector_hit_targets.insert(
            key,
            (
                VectorHitTarget {
                    node,
                    point_count: 1,
                    x_min: 0.0,
                    x_max: 1.0,
                    y_min: 0.0,
                    y_max: 1.0,
                    ..VectorHitTarget::default()
                },
                format!("0,0,0,0,p-{node}"),
            ),
        );
    }
    if let Some(visit) = visit {
        let entry = Entry {
            visit,
            node,
            outlet,
            order: (visit as u32) & 0x7fff_ffff,
            presentation: Presentation::Push as u32,
            ..Entry::default()
        };
        sides.entries.insert(visit, (entry, format!("/item/{visit}")));
    }
    crate::populate_images(sides, node);
    #[cfg(exact_audio)]
    sides.audio_playback.insert(key, (AudioPlayback::new(node, 0.5, 1.5), String::new()));
    #[cfg(exact_native)]
    {
        sides
            .native_views
            .insert(key, (NativeViewData { node, ..Default::default() }, format!("view-{node}")));
        sides
            .transforms
            .insert(key, (Transform { node, tx: 2., ..Default::default() }, String::new()));
        sides
            .menu_commands
            .insert(key, (MenuCommand { node, ..Default::default() }, format!("command-{node}")));
        sides.system_bars.insert(key, (SystemBars::new(node, 1, 0, 1), String::new()));
        sides.scroll_positions.insert(key, (ScrollPosition::new(node, 3, 8., 12.), String::new()));
        let length = sides.texts[&key].1.encode_utf16().count() as u32;
        let mut run = [0; MarkdownRun::LAYOUT_SIZE];
        for (offset, value) in [
            (MarkdownRun::OFFSET_LENGTH, length),
            (MarkdownRun::OFFSET_SIZE, 14_f32.to_bits()),
            (MarkdownRun::OFFSET_WEIGHT, 700),
        ] {
            run[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        sides.markdown_runs.insert(key, (MarkdownRuns::new(node), exgl::encode_base64(&run)));
        sides.scroll_policies.insert(
            key,
            (ScrollPolicy { node, content_top: 12., ..Default::default() }, String::new()),
        );
        sides.view_margins.insert(
            key,
            (ViewMargins { node, mode: 1, top: 8., ..Default::default() }, String::new()),
        );
        sides.controller_margins.insert(key, (ControllerMargins::new(node, 1), String::new()));
        sides
            .field_insets
            .insert(key, (FieldInsets { node, top: 4., ..Default::default() }, String::new()));
        sides
            .webview_sources
            .insert(key, (WebViewSource { node, ..Default::default() }, format!("page-{node}")));
        sides
            .advisory_titles
            .insert(key, (AdvisoryTitle { node, ..Default::default() }, format!("title-{node}")));
        sides
            .keyboard_hints
            .insert(key, (KeyboardHints { node, ..KeyboardHints::default() }, String::new()));
        sides
            .scroll_placements
            .insert(key, (ScrollPlacement::new(node, 1, 0, 1, 1, -35.), String::new()));
        sides
            .fields
            .insert(key, (FieldHints { node, ..FieldHints::default() }, format!("ph-{node}")));
        sides.dialogs.insert(key, (Dialog { node, ..Dialog::default() }, format!("dlg-{node}")));
        sides
            .dialogparts
            .insert(key, (DialogPart { node, owner: outlet, part: 1, style: 0 }, String::new()));
        sides
            .invocations
            .insert(key, (Invocation { node, target: outlet, command: 1 }, String::new()));
        sides.effects.insert(
            key,
            (Effect { node, opacity: 1.0, interactive: 1, disabled_styled: 0 }, String::new()),
        );
        sides
            .snapports
            .insert(key, (SnapPort { node, axes: 1, ..SnapPort::default() }, String::new()));
        sides.snapareas.insert(
            key,
            (SnapArea { node, owner: outlet, x_align: 1, ..SnapArea::default() }, String::new()),
        );
        sides.hrefs.insert(
            key,
            (Href { node, external: 0, ..Href::default() }, format!("https://example.test/{node}")),
        );
        sides.chrome.insert(key, (Chrome { node, ..Chrome::default() }, format!("chr-{node}")));
        sides.chrome_items.insert(
            key,
            (
                ChromeItem { node, route: outlet, header: outlet, ..ChromeItem::default() },
                format!("btn-{node}\0\0"),
            ),
        );
        sides.gestures.insert(key, (Gesture { node, ..Gesture::default() }, String::new()));
        sides.reorders.insert(key, (Reorder { node, ..Reorder::default() }, String::new()));
        sides.videos.insert(key, (VideoMedia { node, ..VideoMedia::default() }, String::new()));
        sides
            .native_views
            .insert(key, (NativeViewData { node, ..NativeViewData::default() }, String::new()));
        sides.materials.insert(key, (Material { node, ..Material::default() }, String::new()));
        sides.tab_bars.insert(key, (TabBar { node, outlet, ..TabBar::default() }, String::new()));
        sides
            .tab_bar_accessories
            .insert(key, (TabBarAccessory { node, bar: outlet }, String::new()));
        sides.tab_bar_items.insert(
            key,
            (TabBarItem { node, bar: outlet, ..TabBarItem::default() }, String::new()),
        );
        sides.shadows.insert(key, (BoxShadow { node, ..BoxShadow::default() }, String::new()));
        sides.pointer_targets.insert(key, (PointerTarget::new(node, 1, 0, 0), "pointer".into()));
        sides.drag_offers.insert(
            key,
            (DragOffer::new(node, 4, 4, 4, 4, 4, 0, 1, 1, 1, 2., 6., 2), "Link".into()),
        );
        sides.drop_targets.insert(key, (DropTarget::new(node, 4, 1, 1, 1), "link".into()));
        sides.press_cues.insert(key, (PressCue::new(node, 1), String::new()));
        sides.text_selections.insert(key, (TextSelection::new(node, 1), String::new()));
        sides.system_bars.insert(key, (SystemBars::new(node, 1, 1, 1), String::new()));
        sides
            .scroll_policies
            .insert(key, (ScrollPolicy { node, mode: 1, ..Default::default() }, String::new()));
        sides
            .view_margins
            .insert(key, (ViewMargins { node, mode: 1, ..Default::default() }, String::new()));
        sides.controller_margins.insert(
            key,
            (ControllerMargins { node, minimum: 1, ..Default::default() }, String::new()),
        );
        sides
            .paragraph_links
            .insert(key, (ParagraphLinks::new(node), "0:1:https://example.org/".into()));
        let mut ramp = GradientRamp { count: 2, ..Default::default() };
        ramp.stops[0] = GradientStop::new(0., 0xff000000);
        ramp.stops[1] = GradientStop::new(1., 0xffffffff);
        sides
            .gradients
            .insert(key, (LinearGradient::new(node, 0., 0., 1., 0., ramp, ramp), String::new()));
        sides.foreground_blurs.insert(key, (ForegroundBlur::new(node, 3.), String::new()));
        sides.scroll_edges.insert(key, (ScrollEdge::new(node, 1, 0, 0, 0), String::new()));
        sides
            .form_controls
            .insert(key, (FormControl { node, ..FormControl::default() }, String::new()));
        sides
            .shortcuts
            .insert(key, (Shortcut { node, ..Shortcut::default() }, format!("Meta+{node}")));
        sides.context_menus.insert(key, (ContextMenu { node, target: outlet }, String::new()));
        sides.refreshes.insert(key, (Refresh::new(node, 0b10), String::new()));
        sides.press_feedback.insert(
            key,
            (
                PressFeedback {
                    node,
                    opacity: 0.8,
                    scale: 0.96,
                    flags: 5,
                    ..PressFeedback::default()
                },
                String::new(),
            ),
        );
        sides.keyframe_anims.insert(
            key,
            (
                KeyframeAnim { node, flags: 0, ..KeyframeAnim::default() },
                crate::motion::encode_base64_wire(&[], &[]).unwrap(),
            ),
        );
        sides.pointer_targets.insert(key, (PointerTarget::new(node, 1, 0, 1), "pointer".into()));
        sides.viewports.insert(key, (ViewportFit { node, cover: 0 }, String::new()));
        sides.covered.insert(key, (Covered { node, whole: 0 }, String::new()));
    }
    #[cfg(exact_scene_admission)]
    {
        sides.titles.insert(
            key,
            (DocumentTitle { node, ..DocumentTitle::default() }, format!("title-{node}")),
        );
        sides.scopes.insert(key, (ColourScope { node, ..ColourScope::default() }, String::new()));
    }
    #[cfg(exact_vectors)]
    {
        sides.vectors.insert(key, (VectorPaint { node, ..VectorPaint::default() }, String::new()));
    }
}

#[cfg(exact_scene_colours)]
#[test]
fn vector_hit_target_updates_and_removals_keep_their_table_identity() {
    let mut producer = Producer::new(1, 1).unwrap();
    let mut scene = Snapshot::default();
    let mut tables =
        Tables { roots: vec![1], items: vec![node_item(1, 1, 0., 0, vec![])], ..Tables::default() };
    tables.sides.labels.insert(1, (Label { node: 1, ..Label::default() }, "target".into()));
    tables.sides.row_templates.insert(1, (RowTemplate { node: 1, template_id: 7 }, String::new()));
    let hit = VectorHitTarget {
        node: 1,
        point_count: 1,
        x_max: 1.,
        y_max: 1.,
        ..VectorHitTarget::default()
    };
    for (i, path) in [Some("first"), Some("second"), None].into_iter().enumerate() {
        match path {
            Some(path) => {
                tables.sides.vector_hit_targets.insert(1, (hit, format!("0,0,0,0,{path}")));
            }
            None => {
                tables.sides.vector_hit_targets.remove(&1);
            }
        }
        let revision = producer.walked(tables.clone()).unwrap().unwrap();
        if i > 0 {
            assert_ne!(revision.header.tables, 0);
            assert_eq!(revision.header.tables & (1 << Table::Node as u32), 0);
        }
        scene.apply(&revision).unwrap();
        assert_eq!(scene.tables(), tables);
        producer
            .acknowledge(&Acknowledgement {
                session: 1,
                generation: 1,
                revision: revision.header.revision,
            })
            .unwrap();
    }
}

pub(super) fn node_item(id: u32, generation: u32, y: f32, flags: u32, children: Vec<u32>) -> Item {
    Item {
        node: Node {
            node: id,
            generation,
            kind: Kind::Box as u32,
            flags,
            x: 0.0,
            y,
            width: 320.0,
            height: 44.0,
            children_offset: 0,
            children_count: 0,
        },
        children,
    }
}

/// Build a base snapshot with `retained` nodes (either all side tables populated or sparse
/// `texts`+`paints` only) plus a 20-row list container (node 2, rows 10..30), and the identical
/// 10-row list change (removes 10..15, updates 15..20, adds 30..35, removes `Label` on 15).
fn fixture_10_row_change(retained: usize, populate_all: bool) -> (Snapshot, Revision) {
    let list_rows: Vec<u32> = (10..30).collect();
    let padding = retained - 3 - list_rows.len();
    let retained_ids: Vec<u32> = (1000..1000 + padding as u32).collect();
    let mut items = Vec::with_capacity(3 + list_rows.len() + retained);
    items.push(node_item(1, 1, 0.0, 0, vec![2, 3]));
    items.push(node_item(2, 1, 0.0, flag::SCROLLS, list_rows.clone()));
    items.push(node_item(3, 1, 0.0, 0, retained_ids.clone()));
    let mut sides = Sides::default();
    for (i, &id) in list_rows.iter().enumerate() {
        items.push(node_item(id, 1, (i as f32) * 44.0, flag::PRESSABLE, vec![]));
        let k = u64::from(id);
        sides.texts.insert(k, (Text { node: id, ..Text::default() }, format!("list-{id}")));
        sides.labels.insert(k, (Label { node: id, ..Label::default() }, format!("l-{id}")));
        sides.fonts.insert(k, (Font { node: id, size: 15.0 }, String::new()));
        sides.paints.insert(
            k,
            (Paint { node: id, background_light: 0xffffffff, ..Paint::default() }, String::new()),
        );
        sides.colours.insert(
            k,
            (TextColour { node: id, light: 0xff111111, dark: 0xffeeeeee }, String::new()),
        );
    }
    for (i, &id) in retained_ids.iter().enumerate() {
        items.push(node_item(id, 1, (i as f32) * 20.0, 0, vec![]));
        if populate_all {
            populate_all_sides_for_node(&mut sides, id, 3, Some(u64::from(i as u32 + 1)));
        } else {
            let k = u64::from(id);
            sides.texts.insert(k, (Text { node: id, ..Text::default() }, format!("row-{id}")));
            sides.paints.insert(
                k,
                (
                    Paint { node: id, background_light: 0xff112233, ..Paint::default() },
                    String::new(),
                ),
            );
        }
    }
    if populate_all {
        assert_all_side_tables_populated(&sides);
    }
    let header_whole = Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision: 1,
        base: 0,
        whole: 1,
        ..Header::default()
    };
    let item_refs: Vec<&Item> = items.iter().collect();
    let whole_rev = encode(header_whole, &[1], &item_refs, &sides, vec![]).unwrap();
    let mut snapshot = Snapshot::default();
    snapshot.apply(&whole_rev).unwrap();
    assert_eq!(snapshot.items.len(), retained);

    // Exact same 10-row list window change at every retained size:
    // G = 5 removed nodes (10..15), M = 1 explicit side removal (Label 15),
    // U = 35 upserted side rows (5 updated * 2 + 5 inserted * 5), E_up = 0, E_ref = 0.
    let next_list_rows: Vec<u32> = (15..35).collect();
    let mut delta_items = Vec::new();
    delta_items.push(node_item(2, 1, 0.0, flag::SCROLLS, next_list_rows.clone()));
    let mut delta_sides = Sides::default();
    for (i, id) in (15u32..20).enumerate() {
        delta_items.push(node_item(id, 1, (i as f32) * 44.0, flag::PRESSABLE, vec![]));
        let k = u64::from(id);
        delta_sides
            .texts
            .insert(k, (Text { node: id, ..Text::default() }, format!("updated-{id}")));
        delta_sides.paints.insert(
            k,
            (Paint { node: id, background_light: 0xffdddddd, ..Paint::default() }, String::new()),
        );
    }
    for (i, id) in (30u32..35).enumerate() {
        delta_items.push(node_item(id, 1, ((i + 15) as f32) * 44.0, flag::PRESSABLE, vec![]));
        let k = u64::from(id);
        delta_sides.texts.insert(k, (Text { node: id, ..Text::default() }, format!("new-{id}")));
        delta_sides.labels.insert(k, (Label { node: id, ..Label::default() }, format!("l-{id}")));
        delta_sides.fonts.insert(k, (Font { node: id, size: 15.0 }, String::new()));
        delta_sides.paints.insert(
            k,
            (Paint { node: id, background_light: 0xffffffff, ..Paint::default() }, String::new()),
        );
        delta_sides.colours.insert(
            k,
            (TextColour { node: id, light: 0xff111111, dark: 0xffeeeeee }, String::new()),
        );
    }
    let mut removals: Vec<Removal> = (10u32..15)
        .map(|id| Removal::new(u64::from(id) | (1u64 << 32), Table::Node as u32))
        .collect();
    removals.push(Removal::new(15, Table::Label as u32));
    let delta_header = Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision: 2,
        base: 1,
        whole: 0,
        ..Header::default()
    };
    let delta_refs: Vec<&Item> = delta_items.iter().collect();
    let delta = encode(delta_header, &[1], &delta_refs, &delta_sides, removals).unwrap();
    (snapshot, delta)
}

/// Evaluate the W10 cost law for the 10-row change across 100, 1,000 and 8,000 retained nodes.
/// Predeclared bound (entries & authored_inert unchanged):
///   touched <= 2*U + 2*M + G*T_by_node  (U=35 upserted rows, M=1 side removal, G=5 gone nodes)
/// and touched(100) == touched(1_000) == touched(8_000).
fn check_growth_law(
    fixtures: &[(usize, Snapshot, Revision)],
    seed: ApplySeed,
) -> Result<([usize; 3], Vec<Snapshot>), String> {
    let bound = 2 * 35 + 2 * 1 + 5 * by_node_side_table_count();
    let mut counts = [0usize; 3];
    let mut copies = [0usize; 3];
    let mut delta_bytes = [0usize; 3];
    let mut applied = Vec::with_capacity(3);
    for (idx, (retained, base, delta)) in fixtures.iter().enumerate() {
        let mut snapshot = base.clone();
        delta_bytes[idx] = delta.size();
        snapshot.reset_work();
        let start = Instant::now();
        let result = snapshot.apply_seeded(delta, seed);
        let work = snapshot.work.finish();
        result?;
        let elapsed = start.elapsed();
        let touched = work.side_rows;
        println!(
            "seed={} retained={retained}: delta_bytes={}, side_rows_touched={touched}, bound={bound}, records_copied={}, elapsed={elapsed:?}",
            seed as u8,
            delta.size(),
            work.record_copies
        );
        for id in 10u32..15 {
            assert!(snapshot.item(id).is_none() && snapshot.row::<Text>(id).is_none());
        }
        assert!(snapshot.row::<Label>(15).is_none());
        for id in 15u32..20 {
            assert_eq!(snapshot.row::<Text>(id).unwrap().1, format!("updated-{id}"));
        }
        for id in 30u32..35 {
            assert_eq!(snapshot.row::<Text>(id).unwrap().1, format!("new-{id}"));
        }
        assert_entry_refs_consistent(&snapshot, &format!("growth retained={retained}"));
        counts[idx] = touched;
        copies[idx] = work.record_copies;
        applied.push(snapshot);
    }
    if delta_bytes[0] != delta_bytes[1] || delta_bytes[1] != delta_bytes[2] {
        return Err(format!("delta byte sizes differed: {delta_bytes:?}"));
    }
    if counts.iter().any(|&c| c > bound) {
        return Err(format!("side rows touched {counts:?} exceeded predeclared bound {bound}"));
    }
    if counts[0] != counts[1] || counts[1] != counts[2] {
        return Err(format!(
            "side rows touched grew with retained scene size: 100->{}, 1000->{}, 8000->{}",
            counts[0], counts[1], counts[2]
        ));
    }
    if copies != [0; 3] {
        return Err(format!("records copied {copies:?} while applying a change"));
    }
    Ok((counts, applied))
}

/// Check 1 (W10): the in-place path satisfies the constant-work law across 100, 1,000 and 8,000
/// retained nodes — both with all side tables populated and on a sparse scene — and the seeded
/// clone path is refused by the same check on both.
#[test]
fn apply_10_row_change_cost_is_independent_of_retained_scene_size() {
    let sizes = [100usize, 1_000, 8_000];
    let dense: Vec<_> = sizes
        .into_iter()
        .map(|n| {
            let (s, d) = fixture_10_row_change(n, true);
            (n, s, d)
        })
        .collect();
    let (_, dense_inplace) =
        check_growth_law(&dense, ApplySeed::None).expect("dense in-place path must satisfy W10");
    let dense_refusal = check_growth_law(&dense, ApplySeed::CopySides)
        .expect_err("seeded clone path must fail dense W10 law");
    assert!(dense_refusal.contains("exceeded predeclared bound"), "{dense_refusal}");
    let texts_refusal = check_growth_law(&dense, ApplySeed::CopyTexts)
        .expect_err("a copy of the text table alone must fail dense W10 law");
    assert!(texts_refusal.contains("records copied"), "{texts_refusal}");
    println!("text table copy refused: {texts_refusal}");
    let mut dense_ref_100 = dense[0].1.clone();
    dense_ref_100.apply_seeded(&dense[0].2, ApplySeed::CloneReference).unwrap();
    assert_snapshot_eq(&dense_inplace[0], &dense_ref_100, false, "dense 100 vs clone");

    // Sparse selection (only 5 tables populated by list/retained rows, 0 entries): skips empty tables.
    let sparse: Vec<_> = sizes
        .into_iter()
        .map(|n| {
            let (s, d) = fixture_10_row_change(n, false);
            (n, s, d)
        })
        .collect();
    let (_, sparse_inplace) =
        check_growth_law(&sparse, ApplySeed::None).expect("sparse in-place path must satisfy W10");
    let sparse_refusal = check_growth_law(&sparse, ApplySeed::CopySides)
        .expect_err("seeded clone path must fail sparse W10 law");
    assert!(sparse_refusal.contains("exceeded predeclared bound"), "{sparse_refusal}");
    let texts_refusal = check_growth_law(&sparse, ApplySeed::CopyTexts)
        .expect_err("a copy of the text table alone must fail sparse W10 law");
    assert!(texts_refusal.contains("records copied"), "{texts_refusal}");
    let mut sparse_ref_100 = sparse[0].1.clone();
    sparse_ref_100.apply_seeded(&sparse[0].2, ApplySeed::CloneReference).unwrap();
    assert_snapshot_eq(&sparse_inplace[0], &sparse_ref_100, false, "sparse 100 vs clone");
}

#[test]
fn measuring_a_snapshot_clone_keeps_the_other_sample_independent() {
    let (mut first, delta) = fixture_10_row_change(100, true);
    let retained = crate::sides::count_rows(&first.sides);
    let texts = first.sides.texts.len();
    first.reset_work();
    let mut second = first.clone();
    second.reset_work();
    first.apply_seeded(&delta, ApplySeed::CopyTexts).unwrap();
    assert_eq!(second.work.finish().record_copies, 0);
    assert_eq!(first.work.finish().record_copies, retained + texts);
}

#[test]
fn clone_reference_counts_incoming_rows_without_installing_an_index() {
    let root = node_item(1, 1, 0., 0, vec![]);
    let mut rows = Sides::default();
    rows.entries.insert(7, (Entry::new(7, 1, 0, 0, 0, 0, 0, 0), "/".into()));
    let h = Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision: 1,
        whole: 1,
        ..Header::default()
    };
    let first = encode(h, &[1], &[&root], &rows, vec![]).unwrap();
    let mut held = Snapshot::default();
    held.apply_reference::<false, true>(&first).unwrap();
    let mut incoming = Sides::default();
    incoming.texts.insert(1, (Text { node: 1, ..Text::default() }, "changed".into()));
    let delta =
        encode(Header { revision: 2, base: 1, whole: 0, ..h }, &[1], &[], &incoming, vec![])
            .unwrap();
    held.reset_work();
    held.apply_reference::<true, true>(&delta).unwrap();
    let work = held.work.finish();
    // One retained entry copy, one incoming binding check and one incoming write.
    assert!(work.side_rows >= 3, "the reference omitted side work: {work:?}");
    assert_eq!(held.row::<Text>(1).unwrap().1, "changed");
    assert_eq!(held.entries()[0].0.visit, 7);
    #[cfg(any(not(target_os = "ios"), exact_native))]
    assert!(held.entry_index.is_none(), "the reference ran navigation maintenance");
}

#[cfg(exact_native)]
#[test]
fn scroll_edge_effect_outside_range_is_refused() {
    let root = node_item(1, 1, 0., 0, vec![]);
    let h = Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision: 1,
        whole: 1,
        ..Header::default()
    };
    for (row, field) in [
        (ScrollEdge::new(1, 4, 0, 0, 0), "effect"),
        (ScrollEdge::new(1, 0, 64, 0, 0), "soft"),
        (ScrollEdge::new(1, 0, 0, 64, 0), "hard"),
        (ScrollEdge::new(1, 0, 0, 0, 64), "hidden"),
    ] {
        let mut bad = Sides::default();
        bad.scroll_edges.insert(1, (row, String::new()));
        let rev = encode(h, &[1], &[&root], &bad, vec![]).unwrap();
        let err = Snapshot::default().apply(&rev).unwrap_err();
        assert!(err.contains(&format!("ScrollEdge.{field} outside")), "unexpected refusal: {err}");
    }
}

#[cfg(feature = "native_headers")]
#[test]
fn scroll_edge_appends_without_shifting_existing_catalogue_discriminants() {
    let admission = crate::ADMISSION_HEADERS[0].1;
    assert!(admission.contains("case `documenttitle` = 40"), "DocumentTitle shifted in admission");
    assert!(admission.contains("case `colourscope` = 41"), "ColourScope shifted in admission");
    assert!(admission.contains("case `scrolledge` = 51"), "ScrollEdge missing at 51 in admission");
    let native_tier2 = crate::TIER2_HEADERS[2].1;
    assert!(native_tier2.contains("case `glyphlines` = 41"), "GlyphLines shifted in native-tier2");
    assert!(
        native_tier2.contains("case `scrolledge` = 50"),
        "ScrollEdge missing at 50 in native-tier2"
    );
    let vectors = crate::VECTORS_HEADERS[3].1;
    assert!(vectors.contains("case `vectorpaint` = 42\n"));
    assert!(vectors.contains("case `scrolledge` = 52\n"));
    assert!(vectors.contains("case `keyframeanim` = 55\n"));
    let vectors_tier2 = crate::TIER2_VECTORS_HEADERS[3].1;
    assert!(vectors_tier2.contains("case `glyphlines` = 44\n"));
    assert!(vectors_tier2.contains("case `scrolledge` = 53\n"));
    assert!(vectors_tier2.contains("case `keyframeanim` = 56\n"));
}

#[cfg(exact_native)]
#[test]
fn passive_readout_chrome_item_is_refused_by_accepts_target() {
    let route = node_item(1, 1, 0., 0, vec![2]);
    let header = node_item(2, 1, 0., 0, vec![3, 4]);
    let mut action = node_item(3, 1, 0., flag::PRESSABLE, vec![]);
    action.node.kind = Kind::Button as u32;
    let mut readout = node_item(4, 1, 0., flag::PRESSABLE, vec![]);
    readout.node.kind = Kind::Button as u32;
    let mut sides = Sides::default();
    sides
        .chrome
        .insert(1, (Chrome { node: 1, bar: 1, header: 2, ..Chrome::default() }, String::new()));
    sides.covered.insert(2, (Covered::new(2, 1), String::new()));
    sides.chrome_items.insert(3, (ChromeItem::new(3, 1, 2, 0, 1, 0), String::new()));
    sides.chrome_items.insert(4, (ChromeItem::new(4, 1, 2, 1, 1 | (1 << 5), 0), String::new()));
    let h = Header {
        schema: SCHEMA,
        session: 1,
        generation: 1,
        revision: 1,
        whole: 1,
        ..Header::default()
    };
    let rev = encode(h, &[1], &[&route, &header, &action, &readout], &sides, vec![]).unwrap();
    let mut snap = Snapshot::default();
    snap.apply(&rev).unwrap();
    assert!(
        snap.accepts_target(&Target { revision: 1, node: 3, generation: 1 }),
        "interactive ChromeItem button must pass accepts_target"
    );
    assert!(
        !snap.accepts_target(&Target { revision: 1, node: 4, generation: 1 }),
        "bit-3 passive readout must fail accepts_target even on Kind::Button"
    );
}

#[test]
fn direct_side_apply_matches_reference_across_deltas_utf8_unsorted_and_fail_closed() {
    let mut direct = Snapshot::default();
    let mut reference = Snapshot::default();
    let mut rev_no = 1u64;
    let hdr = |rev: u64, base: u64, whole: u32| Header {
        schema: SCHEMA,
        session: 7,
        generation: 1,
        revision: rev,
        base,
        whole,
        ..Header::default()
    };
    let text_sides = |entries: &[(u32, &str)]| {
        let mut s = Sides::default();
        for &(id, txt) in entries {
            s.texts.insert(id.into(), (Text::new(id), txt.into()));
        }
        s
    };
    let assert_parity = |a: &Snapshot, b: &Snapshot| {
        assert_eq!(a.header, b.header);
        assert_eq!(a.roots, b.roots);
        assert_eq!(a.items, b.items);
        assert_eq!(a.parents, b.parents);
        assert_eq!(a.sides, b.sides);
    };

    // 1. Empty whole revision, then empty incremental delta.
    let empty_whole = encode(hdr(rev_no, 0, 1), &[], &[], &Sides::default(), vec![]).unwrap();
    direct.apply(&empty_whole).unwrap();
    reference.apply_reference::<false, true>(&empty_whole).unwrap();
    assert_parity(&direct, &reference);

    rev_no += 1;
    let empty_delta = encode(hdr(rev_no, 1, 0), &[], &[], &Sides::default(), vec![]).unwrap();
    direct.apply(&empty_delta).unwrap();
    reference.apply_reference::<false, true>(&empty_delta).unwrap();
    assert_parity(&direct, &reference);

    // 2. Large 2,000-node whole revision with UTF-8 multibyte text, empty text, and side tables.
    rev_no += 1;
    let count = 2_000u32;
    let children: Vec<u32> = (2..=count + 1).collect();
    let root = node_item(1, 1, 0., 0, children.clone());
    let mut items = vec![root];
    let mut sides = Sides::default();
    for &id in &children {
        items.push(node_item(id, 1, id as f32, 0, vec![]));
        let text = match id % 4 {
            0 => String::new(),
            1 => format!("row-{id}-caf\u{00e9}"),
            2 => format!("\u{d55c}\u{ae00}-{id}-\u{1f680}"),
            _ => format!("ascii-{id}"),
        };
        sides.texts.insert(id.into(), (Text::new(id), text));
        if id % 3 == 0 {
            sides.paints.insert(
                id.into(),
                (
                    Paint { node: id, background_light: 0x1122_33FF, ..Paint::default() },
                    String::new(),
                ),
            );
        }
    }
    let refs: Vec<&Item> = items.iter().collect();
    let large_whole = encode(hdr(rev_no, 0, 1), &[1], &refs, &sides, vec![]).unwrap();
    direct.apply(&large_whole).unwrap();
    reference.apply_reference::<false, true>(&large_whole).unwrap();
    assert_parity(&direct, &reference);

    // 3. Incremental delta: remove 1,000 nodes, reparent 10 nodes under a new container, and pass
    //    unsorted side-table rows so the non-monotonic duplicate check path is exercised.
    rev_no += 1;
    let container_id = count + 2;
    let reparented: Vec<u32> = (2..12).collect();
    let mut kept_children: Vec<u32> = vec![container_id];
    kept_children.extend(12..=1_001);
    let root_upd = node_item(1, 1, 0., 0, kept_children);
    let container = node_item(container_id, 1, 0., 0, reparented.clone());
    let moved_items: Vec<Item> =
        reparented.iter().map(|&id| node_item(id, 1, id as f32, 0, vec![])).collect();
    let mut delta_nodes: Vec<&Item> = vec![&root_upd, &container];
    delta_nodes.extend(moved_items.iter());
    let delta_sides =
        text_sides(&[(container_id, "group-\u{2728}"), (2, "updated-\u{65e5}\u{672c}\u{8a9e}")]);
    let mut removals: Vec<Removal> = (1_002..=count + 1)
        .map(|id| Removal::new(u64::from(id) | (1u64 << 32), Table::Node as u32))
        .collect();
    removals.push(Removal::new(3, Table::Paint as u32));
    let mut delta =
        encode(hdr(rev_no, rev_no - 1, 0), &[1], &delta_nodes, &delta_sides, removals).unwrap();
    // Reverse text rows so keys arrive out of ascending order (still unique and valid).
    delta.texts.reverse();
    direct.apply(&delta).unwrap();
    reference.apply_reference::<false, true>(&delta).unwrap();
    assert_parity(&direct, &reference);
    assert_eq!(direct.parent(2), Some(container_id));
    assert!(!direct.items.contains_key(&1_500));
    assert!(direct.sides.paints.get(&3).is_none());

    // 4. Fail-closed refusals leave held snapshot completely untouched.
    let before_items = direct.items.clone();
    let before_sides = direct.sides.clone();
    let before_header = direct.header;

    // 4a. Duplicate sorted key in side table.
    let mut dup_sorted =
        encode(hdr(rev_no + 1, rev_no, 0), &[1], &[], &text_sides(&[(2, "a")]), vec![]).unwrap();
    dup_sorted.texts.push(dup_sorted.texts[0]);
    assert!(direct.apply(&dup_sorted).is_err());

    // 4b. Duplicate unsorted key in side table.
    let mut dup_unsorted = encode(
        hdr(rev_no + 1, rev_no, 0),
        &[1],
        &[],
        &text_sides(&[(2, "a"), (5, "b"), (8, "c")]),
        vec![],
    )
    .unwrap();
    dup_unsorted.texts.reverse();
    let first = dup_unsorted.texts[0];
    dup_unsorted.texts.push(first);
    assert!(direct.apply(&dup_unsorted).is_err());

    // 4c. Truncated / out-of-bounds UTF-8 text byte range.
    let mut truncated =
        encode(hdr(rev_no + 1, rev_no, 0), &[1], &[], &text_sides(&[(2, "hello")]), vec![])
            .unwrap();
    truncated.utf8.truncate(2);
    assert!(direct.apply(&truncated).is_err());

    // 4d. Invalid UTF-8 bytes.
    let mut bad_utf8 =
        encode(hdr(rev_no + 1, rev_no, 0), &[1], &[], &text_sides(&[(2, "ab")]), vec![]).unwrap();
    bad_utf8.utf8 = vec![0xFF, 0xFE];
    assert!(direct.apply(&bad_utf8).is_err());

    assert_eq!(direct.header, before_header);
    assert_eq!(direct.items, before_items);
    assert_eq!(direct.sides, before_sides);
}
