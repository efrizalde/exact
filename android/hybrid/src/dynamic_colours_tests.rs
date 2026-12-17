//! Unit tests for incremental `ColourScope` / `DynamicColourState` invalidation and
//! fail-closed `Session::take_delta` refusal without `--cfg exact_dynamic_colours`.

#[cfg(all(exact_dynamic_colours, exact_native, exact_scene_admission))]
#[test]
fn removing_sole_scope_parent_and_in_place_replacement_invalidate_incrementally() {
    use crate::{FixedMeasure, SafeAreaInsets, Session, Viewport};
    use exact_scene::{
        ColourRole, ColourRoles, ColourScope, Kind, Node, Removal, Revision, ScopeAccent,
        ScopeScheme, Snapshot, Table,
    };

    let mk_node = |node, children_offset, children_count| Node {
        node,
        generation: 1,
        kind: Kind::Box as u32,
        children_offset,
        children_count,
        ..Default::default()
    };
    let mut rev1 = Revision::default();
    rev1.header.schema = exact_scene::SCHEMA;
    rev1.header.session = 1;
    rev1.header.revision = 1;
    rev1.header.whole = 1;
    rev1.header.roots = 1;
    rev1.children = vec![1, 2, 3];
    rev1.nodes = vec![mk_node(1, 1, 1), mk_node(2, 2, 1), mk_node(3, 0, 0)];
    rev1.scopes = vec![ColourScope {
        node: 2,
        scheme: ScopeScheme::Inherit as u32,
        accent: ScopeAccent::Rgba as u32,
        light: 0x0A84_FFFF,
        dark: 0x0A84_FFFF,
        ..Default::default()
    }];
    rev1.colour_roles = vec![ColourRoles {
        node: 3,
        background: ColourRole::AccentColor,
        ..Default::default()
    }];

    let plan = contract::compile("component App\n  view\n    text \"Base\"\n")
        .unwrap()
        .encode();
    let vp = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut sess = Session::boot(&plan, 1, vp, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let _ = sess.take_and_acknowledge_delta();
    let mut words = [0xFF00_0000u32 as i32; 24];
    words[0] = 0xFF22_6633u32 as i32;
    assert!(sess.set_dynamic_palette(&words).unwrap());
    sess.snapshot = Snapshot::default();
    sess.snapshot.apply(&rev1).unwrap();
    sess.encode_delta(&rev1, &[], true);
    assert!(sess
        .delta_buf
        .windows(4)
        .any(|w| w == 0xFF0A_84FFu32.to_le_bytes()));

    let mut rev2 = Revision::default();
    rev2.header.schema = exact_scene::SCHEMA;
    rev2.header.session = 1;
    rev2.header.base = 1;
    rev2.header.revision = 2;
    rev2.header.roots = 1;
    rev2.children = vec![1, 3];
    rev2.nodes = vec![mk_node(1, 1, 1), mk_node(3, 0, 0)];
    rev2.removals = vec![Removal::new(2 | (1u64 << 32), Table::Node as u32)];
    sess.snapshot.apply(&rev2).unwrap();
    sess.encode_delta(&rev2, &[], false);
    assert!(
        sess.delta_buf
            .windows(4)
            .any(|w| w == 0xFF22_6633u32.to_le_bytes()),
        "removing sole ColourScope parent must re-encode surviving moved child with platform primary"
    );

    // Replacing a scoped node in place with an unscoped generation clears stale `sent_scopes`,
    // so re-applying the original scope in a later revision still invalidates its descendant.
    sess.snapshot = Snapshot::default();
    sess.snapshot.apply(&rev1).unwrap();
    sess.encode_delta(&rev1, &[], true);

    let mut rep = Revision::default();
    rep.header.schema = exact_scene::SCHEMA;
    rep.header.session = 1;
    rep.header.base = 1;
    rep.header.revision = 2;
    rep.header.roots = 1;
    rep.children = vec![1, 2, 3];
    rep.nodes = vec![
        mk_node(1, 1, 1),
        Node {
            generation: 2,
            ..mk_node(2, 2, 1)
        },
        mk_node(3, 0, 0),
    ];
    rep.removals = vec![Removal::new(2 | (1u64 << 32), Table::Node as u32)];
    sess.snapshot.apply(&rep).unwrap();
    sess.encode_delta(&rep, &[], false);
    assert!(
        sess.delta_buf
            .windows(4)
            .any(|w| w == 0xFF22_6633u32.to_le_bytes()),
        "in-place unscoped replacement must re-encode child with platform primary"
    );

    let mut restore = Revision::default();
    restore.header.schema = exact_scene::SCHEMA;
    restore.header.session = 1;
    restore.header.base = 2;
    restore.header.revision = 3;
    restore.header.roots = 1;
    restore.children = vec![1];
    restore.scopes = rev1.scopes.clone();
    sess.snapshot.apply(&restore).unwrap();
    sess.encode_delta(&restore, &[], false);
    assert!(
        sess.delta_buf
            .windows(4)
            .any(|w| w == 0xFF0A_84FFu32.to_le_bytes()),
        "re-applying original ColourScope after unscoped in-place replacement must re-encode child"
    );
}

#[cfg(all(not(exact_dynamic_colours), not(exact_no_scene_colours)))]
#[test]
fn flight_take_delta_refuses_emitted_colour_roles_without_exact_dynamic_colours() {
    use crate::{FixedMeasure, SafeAreaInsets, Session, Viewport};
    use exact_core_engine::{CoreEngine, HostInputs};
    use exact_core_plan::StyleColumn;
    use exact_engine_api::Engine;

    let lit = contract::compile("component App\n  view\n    text \"Base\"\n")
        .unwrap()
        .encode();
    let vp = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let check = |src: &str, expect_only_symbol_ink: bool| {
        let mut s = Session::boot(&lit, 1, vp, SafeAreaInsets::default(), FixedMeasure).unwrap();
        let _ = s.take_and_acknowledge_delta();
        let p = contract::compile(src).unwrap();
        if expect_only_symbol_ink {
            #[cfg(exact_canvas_images)]
            {
                let h_chk = HostInputs {
                    viewport: vp,
                    platform: Box::new(crate::measure::CachedMeasure::new(FixedMeasure)),
                    column: StyleColumn::Web,
                };
                let mut probe = CoreEngine::new(p.clone(), 3, h_chk).unwrap();
                probe.set_native_button_sizing(true);
                probe.open("/").unwrap();
                let rev = probe.take_revision().unwrap().expect("probe revision");
                assert!(
                    rev.colour_roles.is_empty(),
                    "symbol_ink fixture must isolate rev.imagery.symbol_ink without colour_roles"
                );
                assert!(
                    rev.imagery.iter().any(|img| img.symbol_ink != 0),
                    "symbol_ink fixture must emit nonzero ImageStyle.symbol_ink"
                );
            }
        }
        let h = HostInputs {
            viewport: vp,
            platform: Box::new(crate::measure::CachedMeasure::new(FixedMeasure)),
            column: StyleColumn::Web,
        };
        let mut eng = CoreEngine::new(p, 2, h).unwrap();
        eng.set_native_button_sizing(true);
        eng.open("/").unwrap();
        s.engine = eng;
        assert!(s.take_delta().is_none(), "must refuse: {src}");
        assert!(
            s.error.contains("--cfg exact_dynamic_colours"),
            "{}",
            s.error
        );
    };
    check(
        "component App\n  view\n    column background-color=\"Canvas\"\n      text \"R\" color=\"CanvasText\"\n",
        false,
    );
    #[cfg(exact_canvas_images)]
    check(
        "component App\n  action go\n    let x = 1\n  view\n    button color=\"#111111\" press=go\n      image \"symbol:star\" -exact-tint-color=\"AccentColor\"\n      text \"Go\"\n",
        true,
    );
}

#[cfg(exact_dynamic_colours)]
#[test]
fn unscoped_platform_accent_overlay_contrasts_and_updates_without_scene_admission() {
    use crate::{FixedMeasure, SafeAreaInsets, Session, Viewport};
    use exact_scene::{ColourRole, ColourRoles, Kind, Node, Paint, Revision, Snapshot};

    // Exercises shipping `--cfg exact_dynamic_colours` builds WITHOUT `--cfg exact_scene_admission`:
    // 1. An opaque white overlay over platform `AccentColor` resolves `AccentColorText` to black
    //    (not Material You light `OnPrimary` white), and updates incrementally when toggled.
    // 2. Reparenting an unrelated unscoped subtree does not repaint its untouched descendants.
    let plan = contract::compile("component App\n  view\n    text \"Base\"\n")
        .unwrap()
        .encode();
    let vp = Viewport {
        width: 390.0,
        height: 844.0,
        font: 16.0,
    };
    let mut sess = Session::boot(&plan, 1, vp, SafeAreaInsets::default(), FixedMeasure).unwrap();
    let _ = sess.take_and_acknowledge_delta();
    let mut words = [0xFF00_0000u32 as i32; 24];
    words[0] = 0xFF1B_5E20u32 as i32; // Primary (dark forest)
    words[1] = 0xFFFF_FFFFu32 as i32; // OnPrimary (white)
    words[3] = 0xFFFF_FFFFu32 as i32; // Surface (white)
    assert!(sess.set_dynamic_palette(&words).unwrap());

    let mk_node = |node, kind, children_offset, children_count| Node {
        node,
        generation: 1,
        kind: kind as u32,
        children_offset,
        children_count,
        ..Default::default()
    };
    // Tree: 1(root) -> [2(AccentColor bg) -> 3(overlay bg) -> 4(AccentColorText), 5(holder) -> 6(unrelated)]
    let mut rev1 = Revision::default();
    rev1.header.schema = exact_scene::SCHEMA;
    rev1.header.session = 1;
    rev1.header.revision = 1;
    rev1.header.whole = 1;
    rev1.header.roots = 1;
    rev1.children = vec![1, 2, 5, 3, 4, 6];
    rev1.nodes = vec![
        mk_node(1, Kind::Box, 1, 2),
        mk_node(2, Kind::Box, 3, 1),
        mk_node(3, Kind::Box, 4, 1),
        mk_node(4, Kind::Text, 0, 0),
        mk_node(5, Kind::Box, 5, 1),
        mk_node(6, Kind::Text, 0, 0),
    ];
    rev1.colour_roles = vec![
        ColourRoles {
            node: 2,
            background: ColourRole::AccentColor,
            ..Default::default()
        },
        ColourRoles {
            node: 4,
            text: ColourRole::AccentColorText,
            ..Default::default()
        },
    ];
    rev1.paints = vec![Paint {
        node: 3,
        background_light: 0xFFFF_FFFF,
        background_dark: 0xFFFF_FFFF,
        ..Default::default()
    }];
    sess.snapshot = Snapshot::default();
    sess.snapshot.apply(&rev1).unwrap();
    let mut ink1 = None;
    crate::dynamic_colours::apply_text_roles(
        &sess.snapshot,
        4,
        false,
        false,
        sess.dynamic_colours.palette.as_ref(),
        false,
        &mut ink1,
    );
    assert_eq!(
        ink1,
        Some(0xFF00_0000),
        "white overlay over platform AccentColor must resolve black ink for node 4 without exact_scene_admission"
    );
    sess.encode_delta(&rev1, &[], true);

    // Incremental flip of overlay node 3 to opaque black must invalidate node 4 to white ink.
    let mut rev2 = Revision::default();
    rev2.header.schema = exact_scene::SCHEMA;
    rev2.header.session = 1;
    rev2.header.base = 1;
    rev2.header.revision = 2;
    rev2.header.roots = 1;
    rev2.children = vec![1];
    rev2.paints = vec![Paint {
        node: 3,
        background_light: 0x0000_00FF,
        background_dark: 0x0000_00FF,
        ..Default::default()
    }];
    sess.snapshot.apply(&rev2).unwrap();
    let mut ink2 = None;
    crate::dynamic_colours::apply_text_roles(
        &sess.snapshot,
        4,
        false,
        false,
        sess.dynamic_colours.palette.as_ref(),
        false,
        &mut ink2,
    );
    assert_eq!(ink2, Some(0xFFFF_FFFF));
    sess.encode_delta(&rev2, &[], false);
    assert!(
        sess.delta_buf
            .windows(4)
            .any(|w| w == 0xFFFF_FFFFu32.to_le_bytes()),
        "incremental flip to black overlay over platform AccentColor must emit white ink for node 4"
    );

    // Reparenting unrelated unscoped subtree (node 5 with untouched child 6) must NOT re-encode node 4 or 6.
    let mut rev3 = Revision::default();
    rev3.header.schema = exact_scene::SCHEMA;
    rev3.header.session = 1;
    rev3.header.base = 2;
    rev3.header.revision = 3;
    rev3.header.roots = 1;
    rev3.children = vec![1, 5, 2, 6];
    rev3.nodes = vec![mk_node(1, Kind::Box, 1, 2), mk_node(5, Kind::Box, 3, 1)];
    sess.snapshot.apply(&rev3).unwrap();
    sess.encode_delta(&rev3, &[], false);
    assert!(
        !sess
            .delta_buf
            .windows(4)
            .any(|w| w == 0xFFFF_FFFFu32.to_le_bytes()),
        "moving unrelated unscoped subtree must not invalidate AccentColorText node 4"
    );

    // Field fallback background (`SurfaceContainerHighest`) overrides outer platform AccentColor
    // for contrast resolution: light #E6E0E9 field over dark forest Primary gets black ink, NOT white OnPrimary.
    let mut field_words = words;
    field_words[crate::dynamic_colours::MaterialRole::SurfaceContainerHighest as usize] =
        0xFFE6_E0E9u32 as i32; // SurfaceContainerHighest (light)
    assert!(sess.set_dynamic_palette(&field_words).unwrap());
    let mut rev_field = Revision::default();
    rev_field.header.schema = exact_scene::SCHEMA;
    rev_field.header.session = 1;
    rev_field.header.revision = 4;
    rev_field.header.whole = 1;
    rev_field.header.roots = 1;
    rev_field.children = vec![1, 2, 3];
    rev_field.nodes = vec![
        mk_node(1, Kind::Box, 1, 1),
        mk_node(2, Kind::Box, 2, 1),
        mk_node(3, Kind::Field, 0, 0),
    ];
    rev_field.colour_roles = vec![
        ColourRoles {
            node: 2,
            background: ColourRole::AccentColor,
            ..Default::default()
        },
        ColourRoles {
            node: 3,
            text: ColourRole::AccentColorText,
            ..Default::default()
        },
    ];
    let mut field_snap = Snapshot::default();
    field_snap.apply(&rev_field).unwrap();
    let mut field_ink = None;
    crate::dynamic_colours::apply_text_roles(
        &field_snap,
        3,
        false,
        false,
        sess.dynamic_colours.palette.as_ref(),
        false,
        &mut field_ink,
    );
    assert_eq!(
        field_ink,
        Some(0xFF00_0000),
        "Kind::Field without authored bg must contrast against light SurfaceContainerHighest, not outer Primary"
    );

    // Bare Kind::Field (`FIELDBARE`) without authored bg paints transparent, so AccentColorText
    // contrasts against the outer dark forest Primary (`OnPrimary` = white), not SurfaceContainerHighest.
    let mut bare_field_node = mk_node(3, Kind::Field, 0, 0);
    bare_field_node.flags = exact_scene::flag::FIELDBARE;
    rev_field.header.revision = 5;
    rev_field.nodes[2] = bare_field_node;
    let mut bare_field_snap = Snapshot::default();
    bare_field_snap.apply(&rev_field).unwrap();
    let mut bare_field_ink = None;
    crate::dynamic_colours::apply_text_roles(
        &bare_field_snap,
        3,
        false,
        false,
        sess.dynamic_colours.palette.as_ref(),
        false,
        &mut bare_field_ink,
    );
    assert_eq!(
        bare_field_ink,
        Some(0xFFFF_FFFF),
        "bare Kind::Field without authored bg must contrast against outer Primary, not SurfaceContainerHighest"
    );
}

#[cfg(all(exact_dynamic_colours, exact_native, exact_scene_admission))]
#[test]
fn unpainted_inner_accent_scope_preserves_outer_platform_on_primary_and_transparent_rgb_triggers_glass(
) {
    use exact_scene::{
        ColourRole, ColourRoles, ColourScope, Kind, Material, Node, Paint, Revision, ScopeAccent,
        Snapshot,
    };

    let mut words = [0xFF00_0000u32 as i32; 24];
    words[0] = 0xFF1B_5E20u32 as i32; // Primary (dark forest)
    words[1] = 0xFFFF_FFFFu32 as i32; // OnPrimary (white)
    words[3] = 0xFFFF_FFFFu32 as i32; // Surface (white)
    let palette = crate::dynamic_colours::DynamicPalette::from_words(&words).unwrap();

    let mk_node = |node, kind, children_offset, children_count| Node {
        node,
        generation: 1,
        kind: kind as u32,
        children_offset,
        children_count,
        ..Default::default()
    };
    // 1(root) -> 2(platform AccentColor bg) -> 3(unpainted accent-color="#FFFF00") -> 4(AccentColorText)
    //          -> 5(Glass + transparent non-zero RGB #FFFFFF00 bg) -> 6(AccentColorText)
    let mut rev = Revision::default();
    rev.header.schema = exact_scene::SCHEMA;
    rev.header.session = 1;
    rev.header.revision = 1;
    rev.header.whole = 1;
    rev.header.roots = 1;
    rev.children = vec![1, 2, 5, 3, 4, 6];
    rev.nodes = vec![
        mk_node(1, Kind::Box, 1, 2),
        mk_node(2, Kind::Box, 3, 1),
        mk_node(3, Kind::Box, 4, 1),
        mk_node(4, Kind::Text, 0, 0),
        mk_node(5, Kind::Box, 5, 1),
        mk_node(6, Kind::Text, 0, 0),
    ];
    rev.colour_roles = vec![
        ColourRoles {
            node: 2,
            background: ColourRole::AccentColor,
            ..Default::default()
        },
        ColourRoles {
            node: 4,
            text: ColourRole::AccentColorText,
            ..Default::default()
        },
        ColourRoles {
            node: 5,
            background: ColourRole::AccentColor,
            ..Default::default()
        },
        ColourRoles {
            node: 6,
            text: ColourRole::AccentColorText,
            ..Default::default()
        },
    ];
    rev.scopes = vec![
        ColourScope {
            node: 3,
            accent: ScopeAccent::Rgba as u32,
            light: 0xFFFF_00FF, // yellow, unpainted!
            dark: 0xFFFF_00FF,
            ..Default::default()
        },
        ColourScope {
            node: 5,
            accent: ScopeAccent::Rgba as u32,
            light: 0xFFFF_FF00, // transparent white (alpha=0, non-zero RGB)
            dark: 0xFFFF_FF00,
            ..Default::default()
        },
    ];
    rev.materials = vec![Material {
        node: 5,
        material: 1, // Glass
        ..Default::default()
    }];
    rev.paints = vec![Paint {
        node: 5,
        background_light: 0xFFFF_FF00,
        background_dark: 0xFFFF_FF00,
        ..Default::default()
    }];
    let mut snap = Snapshot::default();
    snap.apply(&rev).unwrap();

    // Node 4 sits on unobstructed dark platform Primary: unpainted yellow inner accent MUST NOT pick black ink.
    let mut inner_ink = None;
    crate::dynamic_colours::apply_text_roles(
        &snap,
        4,
        false,
        false,
        Some(&palette),
        false,
        &mut inner_ink,
    );
    assert_eq!(
        inner_ink,
        Some(0xFFFF_FFFF),
        "unpainted inner accent-color scope inside platform AccentColor must keep Material OnPrimary"
    );

    // Node 5 has transparent non-zero RGB #FFFFFF00 + Glass in dark mode: fallback applies dark glass fill -> white ink.
    let mut bg = 0xFFFF_FF00u32;
    let (mut t, mut r, mut b, mut l) = (0.0, 0.0, 0.0, 0.0);
    let (mut bt, mut br, mut bb, mut bl) = (0, 0, 0, 0);
    crate::material::apply_material_fallback(
        &rev.materials[0],
        true,
        &mut bg,
        &mut t,
        &mut r,
        &mut b,
        &mut l,
        &mut bt,
        &mut br,
        &mut bb,
        &mut bl,
    );
    assert_ne!(
        bg & 0xFF,
        0,
        "transparent non-zero RGB must receive Glass fallback"
    );
    let mut glass_ink = None;
    crate::dynamic_colours::apply_text_roles(
        &snap,
        6,
        true,
        true,
        Some(&palette),
        false,
        &mut glass_ink,
    );
    assert_eq!(
        glass_ink,
        Some(0xFFFF_FFFF),
        "dark Glass fallback over transparent non-zero RGB AccentColor must resolve white ink"
    );
}
