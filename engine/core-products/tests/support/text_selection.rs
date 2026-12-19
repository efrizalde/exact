use super::*;

#[test]
fn generated_selection_groups_keep_keyed_exclusions_while_ancestors_change() {
    use exact_core_plan::AdmissionHost;
    use exact_scene::flag::{AUTHOREDINERT, DISABLED};
    use exact_scene::{Host, TextSelection, Tier};

    const WITH: Links = include!(concat!(env!("OUT_DIR"), "/selection-group.with.rs"));
    const WITHOUT: Links = include!(concat!(env!("OUT_DIR"), "/selection-group.without.rs"));
    let plan = Plan::decode(include_bytes!(concat!(
        env!("OUT_DIR"),
        "/selection-group.plan"
    )))
    .unwrap();
    assert!(WITHOUT.native.is_none());
    assert!(WITH.native.unwrap().presentation.is_some());
    let inputs = || HostInputs {
        column: StyleColumn::Ios,
        ..measured()
    };
    let product = |links| {
        CoreEngine::<
            { WITH.data.is_some() },
            { edits(&WITH) },
            { routes(&WITH) },
            { WITH.selection() },
        >::product(&plan, 7, inputs(), links)
    };
    let selected = product(WITH);
    if matches!(
        AdmissionHost::CURRENT,
        AdmissionHost::AppKit | AdmissionHost::AndroidCanvas
    ) {
        assert!(selected.err().unwrap().contains("value.style.user_select"));
        return;
    }
    let missing = product(WITHOUT).err().expect("a group needs its reader");
    assert!(missing.contains("prop.native-tables-unlinked"), "{missing}");
    let mut selected = selected.unwrap();
    let mut full = CoreEngine::new(&plan, 7, inputs()).unwrap();
    selected.open("/").unwrap();
    full.open("/").unwrap();
    let (mut actual, mut expected) = (Snapshot::default(), Snapshot::default());
    fn toggle(engine: &mut impl Engine) {
        let node = find(engine, "apply");
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
    }
    for turn in 0..3 {
        if turn > 0 {
            toggle(&mut selected);
            toggle(&mut full);
        }
        drain_scene(&mut selected, &mut actual);
        drain_scene(&mut full, &mut expected);
        assert_eq!(actual.tables(), expected.tables());
        let owner = find(&mut selected, "owner");
        assert_eq!(actual.row::<TextSelection>(owner).unwrap().0.enabled, 1);
        let children = &actual.item(owner).unwrap().children;
        assert_eq!(children.len(), 3);
        for id in &children[1..] {
            let parent = actual.item(*id).unwrap();
            let flags = DISABLED | AUTHOREDINERT;
            assert_eq!(parent.node.flags & flags, if turn == 1 { 0 } else { flags });
            let row = parent.children[0];
            assert_eq!(actual.row::<TextSelection>(row).unwrap().0.enabled, 0);
            assert_eq!(actual.tier(row, Host::Uikit), Some(Tier::Nothing));
        }
    }
}

fn check_presenter<const SELECT: u32, const CONTROLS_SELECT: u32>(
    bytes: &[u8],
    passive: Links,
    selectable: Links,
    group: bool,
) {
    use exact_core_plan::AdmissionHost;
    let inputs = || HostInputs {
        column: StyleColumn::Ios,
        ..measured()
    };
    let mut plan = Plan::decode(bytes).unwrap();
    assert_eq!(SELECT, passive.selection());
    assert_eq!(passive.property_mask, selectable.property_mask);
    assert!(!passive
        .native
        .is_some_and(|n| n.selection_groups || n.selectable_paragraphs));
    let tables = selectable.native.unwrap();
    assert_eq!(tables.selection_groups, group);
    assert_eq!(tables.selectable_paragraphs, !group);
    for links in [passive, selectable] {
        let report = links.admit_linked::<false, SELECT>(&plan).unwrap();
        assert!(report.missing.is_empty(), "{:?}", report.missing);
        assert!(!links.publishes_selectable_text::<SELECT>(&plan, &report.used));
    }
    assert_eq!(
        passive.native.is_some_and(|n| n.presentation.is_some()),
        group
    );
    let product = |plan: &Plan, links| {
        CoreEngine::<false, false, false, SELECT>::product(plan, 7, inputs(), links)
    };
    product(&plan, passive).unwrap().open("/").unwrap();

    let index = plan.strings.iter().position(|s| s == "none").unwrap();
    plan.strings.set(index, "text");
    let changed = Plan::decode(&plan.encode()).unwrap();
    if AdmissionHost::CURRENT == AdmissionHost::AndroidCanvas
        || group && AdmissionHost::CURRENT == AdmissionHost::AppKit
    {
        assert!(product(&changed, selectable).is_err());
        return;
    }
    assert_eq!(SELECT, selectable.selection());
    let report = selectable.admit_linked::<false, SELECT>(&changed).unwrap();
    assert_eq!(
        selectable.publishes_selectable_text::<SELECT>(&changed, &report.used),
        !group
    );
    let mut selected = product(&changed, selectable).unwrap();
    let mut full = CoreEngine::new(&changed, 7, inputs()).unwrap();
    selected.open("/").unwrap();
    full.open("/").unwrap();
    let (mut actual, mut expected) = (Snapshot::default(), Snapshot::default());
    drain_scene(&mut selected, &mut actual);
    drain_scene(&mut full, &mut expected);
    assert_eq!(actual.tables(), expected.tables());
    let controls = Links {
        property_mask: passive.property_mask | CONTROLS,
        ..passive
    };
    let refusal = product(&changed, passive).err();
    let controls_refusal = CoreEngine::<false, false, false, CONTROLS_SELECT>::product(
        &changed,
        7,
        inputs(),
        controls,
    )
    .err();
    let images = Links {
        property_mask: passive.property_mask | exact_core_plan::IMAGE_ERRORS,
        ..passive
    };
    for error in [
        refusal,
        controls_refusal,
        product(&changed, images).err(),
        product(&changed, passive.with_orientationlock(true)).err(),
    ] {
        let message = error.expect("a passive product has no text selection presenter");
        assert!(message.contains("value.style.user_select"), "{message}");
    }
}

#[test]
fn transition_reader_cannot_supply_a_selection_group() {
    const PASSIVE: Links = include!(concat!(env!("OUT_DIR"), "/selection-transition.with.rs"));
    const GROUP: Links = include!(concat!(env!("OUT_DIR"), "/selection-transition.without.rs"));
    check_presenter::<{ PASSIVE.selection() }, { PASSIVE.selection() | CONTROLS }>(
        include_bytes!(concat!(env!("OUT_DIR"), "/selection-transition.plan")),
        PASSIVE,
        GROUP,
        true,
    );
}

#[test]
fn passive_label_cannot_supply_a_selectable_paragraph() {
    const PASSIVE: Links = include!(concat!(env!("OUT_DIR"), "/selection-paragraph.with.rs"));
    const PARAGRAPH: Links = include!(concat!(env!("OUT_DIR"), "/selection-paragraph.without.rs"));
    check_presenter::<{ PASSIVE.selection() }, { PASSIVE.selection() | CONTROLS }>(
        include_bytes!(concat!(env!("OUT_DIR"), "/selection-paragraph.plan")),
        PASSIVE,
        PARAGRAPH,
        false,
    );
}
