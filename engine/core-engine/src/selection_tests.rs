fn selection_host(
    plan: exact_plan::Plan,
    links: Option<exact_core_plan::Links>,
) -> Option<crate::failure_tests::Host> {
    use super::*;
    use crate::failure_tests::{test_host, Host};
    use exact_core_plan::AdmissionHost;

    let mut inputs = test_host(DEFAULT_VIEWPORT);
    inputs.column = exact_core_plan::StyleColumn::Ios;
    let engine = match links {
        Some(links) => CoreEngine::selected(plan, 7, inputs, links),
        None => CoreEngine::new(plan, 7, inputs),
    };
    if matches!(
        AdmissionHost::CURRENT,
        AdmissionHost::AppKit | AdmissionHost::AndroidCanvas
    ) {
        let error = engine.err().expect("selection groups require UIKit");
        assert!(error.contains("value.style.user_select"), "{error}");
        return None;
    }
    let mut host = Host {
        engine: engine.unwrap(),
        scene: Default::default(),
        last: None,
    };
    host.engine.open("/").unwrap();
    Some(host)
}

#[test]
fn explicit_boundaries_keep_their_value_and_only_owners_raise_a_box() {
    use crate::failure_tests::Op;
    use exact_scene::{Host, TextSelection, Tier};

    let plan = contract::compile(
        r#"component App:
  view:
    column user-select="text" testId="article":
      text "Body"
      column disabled=true user-select="none" testId="disabled":
        text "Unavailable"
      scroll height=40:
        row user-select="none" testId="aside":
          text "Aside"
      column user-select="none" testId="excluded":
        text "Caption" user-select="none" testId="caption"
        column user-select="text" testId="quote":
          text "Quote"
          text "Credit" user-select="none" testId="credit"
"#,
    )
    .unwrap();
    let Some(mut host) = selection_host(plan, None) else {
        return;
    };
    host.apply(&Op::Present);
    for (name, enabled, tier) in [
        ("article", 1, Tier::View),
        ("disabled", 0, Tier::Nothing),
        ("aside", 0, Tier::Nothing),
        ("excluded", 0, Tier::Nothing),
        ("caption", 0, Tier::View),
        ("quote", 1, Tier::View),
        ("credit", 0, Tier::View),
    ] {
        let id = host.node(name);
        assert_eq!(
            host.scene.row::<TextSelection>(id).map(|(s, _)| s.enabled),
            Some(enabled),
            "{name}"
        );
        assert_eq!(host.scene.tier(id, Host::Uikit), Some(tier), "{name}");
    }
    assert_eq!(host.scene.tables().sides.text_selections.len(), 7);
}

#[test]
fn selection_exclusions_survive_changes_to_interactive_ancestors() {
    use crate::failure_tests::Op;
    use exact_scene::flag::{AUTHOREDINERT, DISABLED, PRESSABLE};
    use exact_scene::TextSelection;

    let plan = contract::compile(
        r#"component App:
  state active = true
  action toggle:
    active = !active
  view:
    column:
      button "Toggle" press=toggle testId="toggle"
      column user-select="text":
        column href=(active ? "/read" : "") testId="link":
          row user-select="none":
            text "Caption"
        column disabled=active testId="off":
          text "Credit" user-select="none"
        column inert=active testId="inert":
          text "Aside" user-select="none"
        column disabled=active user-select="none" testId="disabledBox":
          text "Unavailable"
        text "Inactive" inert=active user-select="none" testId="inertLabel"
"#,
    )
    .unwrap();
    let Some(mut host) = selection_host(plan, None) else {
        return;
    };
    for turn in 0..3 {
        if turn > 0 {
            host.apply(&Op::Press("toggle"));
        }
        host.apply(&Op::Present);
        for (name, flag) in [
            ("link", PRESSABLE),
            ("off", DISABLED),
            ("inert", AUTHOREDINERT),
        ] {
            let id = host.node(name);
            let parent = host.scene.item(id).unwrap();
            assert_eq!(parent.node.flags & flag != 0, turn != 1, "{name}");
            let exclusion = host.scene.row::<TextSelection>(parent.children[0]);
            assert_eq!(exclusion.map(|(s, _)| s.enabled), Some(0), "{name}");
        }
        for name in ["disabledBox", "inertLabel"] {
            let id = host.node(name);
            assert_eq!(
                host.scene.row::<TextSelection>(id).map(|(s, _)| s.enabled),
                Some(0),
                "{name}"
            );
        }
    }
}

#[test]
fn selection_exclusions_survive_competing_property_writers() {
    use crate::failure_tests::Op;
    use exact_core_plan::vocab::PropId;
    use exact_plan::{BindingKind, Plan};
    use exact_scene::flag::{AUTHOREDINERT, DISABLED, PRESSABLE};
    use exact_scene::TextSelection;

    let plan = contract::compile(
        r#"component App:
  state active = true
  action enable:
    active = false
  view:
    column:
      button "Enable" press=enable testId="enable"
      column user-select="text":
        column disabled=active inert=true testId="off":
          text "Caption" user-select="none"
        column inert=active disabled=true testId="inert":
          text "Credit" user-select="none"
        column href=(active ? "/read" : "") id="/read" testId="link":
          text "Aside" user-select="none"
"#,
    )
    .unwrap();
    // The wire format allows another binding to write the same property.
    let mut edited = plan.clone();
    for node in plan.nodes.iter() {
        let mut writers = node.bindings.iter().filter(|&id| {
            let b = plan.binding(id);
            b.kind == BindingKind::Prop
                && matches!(
                    PropId::from_wire(b.id),
                    Some(PropId::Disabled | PropId::Inert | PropId::Href | PropId::Id)
                )
        });
        if let (Some(first), Some(second)) = (writers.next(), writers.next()) {
            edited.bindings.to_mut()[second.0 as usize].id = plan.binding(first).id;
        }
    }
    let Some(mut host) = selection_host(Plan::decode(&edited.encode()).unwrap(), None) else {
        return;
    };
    host.apply(&Op::Present);
    let controls = [
        ("off", DISABLED),
        ("inert", AUTHOREDINERT),
        ("link", PRESSABLE),
    ];
    for (name, flag) in controls {
        let id = host.node(name);
        assert_ne!(host.scene.item(id).unwrap().node.flags & flag, 0, "{name}");
    }
    host.apply(&Op::Press("enable"));
    host.apply(&Op::Present);
    for (name, flag) in controls {
        let id = host.node(name);
        let parent = host.scene.item(id).unwrap();
        assert_eq!(parent.node.flags & flag, 0, "{name}");
        assert_eq!(
            host.scene
                .row::<TextSelection>(parent.children[0])
                .map(|(s, _)| s.enabled),
            Some(0),
            "{name}"
        );
    }
}

#[test]
fn selection_cannot_depend_on_an_unlinked_property_column() {
    use crate::failure_tests::Op;
    use exact_core_plan::{StyleColumn, CONTROLS};
    use exact_scene::flag::{AUTHOREDINERT, DISABLED};
    use exact_scene::TextSelection;

    let plan = contract::compile(
        r#"component App:
  view:
    column user-select="text":
      column disabled=true testId="off":
        text "Caption" user-select="none"
      column inert=true testId="inert":
        text "Credit" user-select="none"
"#,
    )
    .unwrap();
    let mut links = exact_core_link::dynamic(StyleColumn::Ios);
    links.property_mask |= CONTROLS;
    links.columns = None;
    let Some(mut host) = selection_host(plan, Some(links)) else {
        return;
    };
    host.apply(&Op::Present);
    for (name, flag) in [("off", DISABLED), ("inert", AUTHOREDINERT)] {
        let id = host.node(name);
        let parent = host.scene.item(id).unwrap();
        assert_eq!(parent.node.flags & flag, 0, "{name}");
        assert_eq!(
            host.scene
                .row::<TextSelection>(parent.children[0])
                .map(|(s, _)| s.enabled),
            Some(0),
            "{name}"
        );
    }
}

#[test]
fn selection_boundary_follows_the_excluded_box_through_remounts() {
    use crate::failure_tests::Op;
    use exact_scene::{Text, TextSelection};

    let plan = contract::compile_at_tier(
        r#"component App:
  state step = 0
  action toggle:
    step = step + 1
  view:
    column testId="page":
      button "Toggle" press=toggle testId="toggle"
      if step != 2:
        column user-select="text":
          text "Before"
          if step != 1:
            Caption()
          text "After"
      else:
        Caption()
      Caption()

component Caption:
  view:
    row user-select="none":
      text "Caption"
      text "Credit"
"#,
        contract::ComponentTier::Frames,
    )
    .unwrap();
    assert_eq!(plan.component_uses.len(), 3);
    let Some(mut host) = selection_host(plan, None) else {
        return;
    };
    for turn in 0..4 {
        if turn > 0 {
            host.apply(&Op::Press("toggle"));
        }
        host.apply(&Op::Present);
        let page = host.node("page");
        let scene = &host.scene;
        let row = &scene.item(page).unwrap().children;
        assert_eq!(row.len(), 3);
        let check_caption = |id| {
            let children = &scene.item(id).unwrap().children;
            assert_eq!(scene.row::<Text>(children[0]).unwrap().1, "Caption");
            assert_eq!(scene.row::<Text>(children[1]).unwrap().1, "Credit");
            assert_eq!(
                scene.row::<TextSelection>(id).map(|(s, _)| s.enabled),
                Some(0)
            );
            assert_eq!(
                scene.tier(id, exact_scene::Host::Uikit),
                Some(exact_scene::Tier::Nothing)
            );
        };
        check_caption(row[2]);
        if turn == 2 {
            check_caption(row[1]);
            assert_eq!(scene.tables().sides.text_selections.len(), 2);
        } else {
            let owner = row[1];
            assert_eq!(scene.row::<TextSelection>(owner).unwrap().0.enabled, 1);
            let members = &scene.item(owner).unwrap().children;
            let has_caption = turn != 1;
            assert_eq!(members.len(), 2 + usize::from(has_caption));
            if has_caption {
                check_caption(members[1]);
            }
            assert_eq!(
                scene.tables().sides.text_selections.len(),
                2 + usize::from(has_caption)
            );
        }
    }
}

#[test]
fn host_controls_cannot_replace_native_readers_in_a_selection_group() {
    use exact_core_plan::{native_tables::NativeTables, AdmissionHost, CONTROLS};

    const NO_PRESENTATION: NativeTables = {
        let mut tables = NativeTables::select::<{ u8::MAX }>();
        tables.presentation = None;
        tables
    };
    const NO_EFFECT: NativeTables = {
        let mut tables = NativeTables::select::<{ u8::MAX }>();
        tables.effect = None;
        tables
    };

    let plan = contract::compile(
        r#"component App:
  view:
    column user-select="text" opacity=0.5:
      text "Caption"
"#,
    )
    .unwrap();
    for controls in [0, CONTROLS] {
        let mut links = exact_core_link::DYNAMIC;
        links.property_mask |= controls;
        let missing = |links: exact_core_plan::Links| {
            links
                .admit_on(AdmissionHost::UIKit, &plan, |_, _| {})
                .unwrap()
                .missing
        };
        assert!(missing(links).is_empty());
        for (native, absent) in [
            (None, 2),
            (Some(&NO_PRESENTATION), 1),
            (Some(&NO_EFFECT), 1),
        ] {
            links.native = native;
            assert_eq!(
                missing(links).get("prop.native-tables-unlinked"),
                Some(&absent),
                "{controls}"
            );
        }
    }
}

#[test]
fn native_admission_counts_only_installed_readers() {
    use exact_core_plan::native_tables::NativeTables;

    let all = NativeTables::select::<{ u8::MAX }>();
    let expected = if cfg!(exact_scene_admission) {
        u8::MAX
    } else {
        u8::MAX & !4
    };
    assert_eq!(all.mask(), expected);
    macro_rules! check {
        ($reader:ident, $bit:expr) => {{
            let mut missing = all;
            missing.$reader = None;
            assert_eq!(missing.mask(), expected & !$bit, stringify!($reader));
            let mut unselected = NativeTables::select::<0>();
            unselected.$reader = all.$reader;
            assert_eq!(unselected.mask(), 0, stringify!($reader));
        }};
    }
    check!(field, 1);
    check!(viewport, 2);
    #[cfg(exact_scene_admission)]
    check!(title, 4);
    check!(effect, 8);
    check!(dialog, 16);
    check!(dialog_part, 32);
    check!(snap, 64);
    check!(presentation, 128);
}

#[test]
fn only_a_selection_owner_raises_a_transparent_box() {
    use exact_scene::{
        Acknowledgement, Host, Item, Kind, Node, Producer, Snapshot, Tables, TextSelection, Tier,
    };

    let mut producer = Producer::new(1, 1).unwrap();
    let mut snap = Snapshot::default();
    for enabled in [Some(0), Some(1), Some(0), None] {
        let node = Node {
            node: 1,
            generation: 1,
            kind: Kind::Box as u32,
            width: 10.,
            height: 10.,
            ..Default::default()
        };
        let mut scene = Tables {
            roots: vec![1],
            items: vec![Item {
                node,
                children: vec![],
            }],
            ..Default::default()
        };
        if let Some(value) = enabled {
            scene
                .sides
                .text_selections
                .insert(1, (TextSelection::new(1, value), String::new()));
        }
        let rev = producer.next(scene).unwrap().unwrap();
        snap.apply(&rev).unwrap();
        producer
            .acknowledge(&Acknowledgement::new(1, rev.header.revision, 1))
            .unwrap();
        let owner = enabled == Some(1);
        for host in [Host::Uikit, Host::Appkit] {
            assert_eq!(
                snap.tier(1, host),
                Some(if owner { Tier::View } else { Tier::Nothing })
            );
        }
        assert_eq!(snap.tier(1, Host::Painted), Some(Tier::Nothing));
        if rev.header.whole == 0 {
            assert!(rev.nodes.is_empty());
            assert_eq!(rev.raising(), [1]);
        }
    }
}

#[test]
fn passive_text_publication_never_looks_up_a_selection_binding() {
    use crate::{publication::Sites, submit::text_record};
    use exact_core_plan::{vocab::NodeType, PlanRef, Site};

    for (box_style, text_style, selectable) in [
        (r#"user-select="none""#, "", false),
        ("", r#"user-select="none""#, false),
        ("", "", false),
        ("", r#"user-select="text""#, true),
    ] {
        let source = format!(
            "component App:\n  view:\n    column opacity=0.5 {box_style}:\n      text \"Caption\" {text_style}\n"
        );
        let plan = contract::compile(&source).unwrap();
        let links = exact_core_link::dynamic(exact_core_plan::StyleColumn::Ios);
        let used = links.admit(&plan).unwrap().used;
        let label = plan
            .nodes
            .iter()
            .position(|n| n.node_type == NodeType::Text as u8)
            .unwrap();
        let sites = Sites::<{ u32::MAX }>::new(PlanRef::new(plan), &used, links).unwrap();
        // An out-of-range declaration makes a lookup fail even when it would return false.
        let site = Site {
            node_type: NodeType::Text as u8,
            declaration: if selectable {
                label as u32
            } else {
                u32::MAX - 1
            },
            ..Default::default()
        };
        let row = text_record(&sites, site, Default::default());
        assert_eq!(row.selectable, u32::from(selectable));
    }
}
