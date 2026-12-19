use super::*;
use crate::{paint::Reader, vocab::StyleId};
use exact_core::{style_ir::literal::Literal, CoreSession};

fn plan(source: &str) -> Plan {
    Plan::decode(&contract::compile(source).unwrap().encode()).unwrap()
}

fn rows(p: &Plan) -> Option<paint::PaintRows> {
    let unit = DYNAMIC.styles.unwrap();
    (unit.paint.unwrap().prepare)(p, unit.parse, unit.metric, DYNAMIC.style_column)
}

fn reader<'a>(plan: &'a Plan, paint: &'a paint::PaintRows, core: &'a CoreSession) -> Reader<'a> {
    Reader {
        plan,
        windows: None,
        paint: Some(paint),
        core,
    }
}

#[test]
fn paint_rows_isolate_choices_and_empty_declarations() {
    let p = plan(&format!(
        "component App\n  state dim = false\n  view\n    view\n      view scale=1.5 opacity=(dim ? 0.25 : 1)\n{}      view opacity=(dim ? 0.5 : 1)\n",
        "      view\n".repeat(64)
    ));
    let paint = rows(&p).unwrap();
    let mut core = CoreSession::new(1);
    let field = StyleId::Opacity as u16;
    let sites = core
        .turn(|turn| {
            let a = turn.create_text("a")?;
            let b = turn.create_text("b")?;
            turn.set_style_choice(a, field, 0)?;
            turn.set_style_choice(b, field, 2)?;
            Ok([a, b])
        })
        .unwrap();
    let [a, b] = sites.map(|site| core.reader().get(site).unwrap());
    let read = reader(&p, &paint, &core);
    let first = read.paint(1, &a, [0.; 2]).unwrap();
    assert_eq!((first.scale, first.opacity), (Some(1.5), Some(0.25)));
    assert_eq!(read.paint(66, &a, [0.; 2]).unwrap().opacity, Some(0.5));
    assert_eq!(read.paint(1, &b, [0.; 2]).unwrap().opacity, None);
    for id in [0, 2, 65, 130, u32::MAX] {
        assert!(read.paint(id, &a, [0.; 2]).is_none());
    }
    assert!(rows(&plan("component App\n  view\n    view\n")).is_none());
}

#[test]
fn paint_rows_resolve_regional_choices_and_root_relative_corners() {
    let p = plan(
        r#"component App
  state shown = true
  view
    view
      if shown
        view border-radius="1rem" opacity=(shown ? 0.75 : 1)
"#,
    );
    let paint = rows(&p).unwrap();
    let id = p.nodes.iter().position(|n| n.arm.is_some()).unwrap() as u32;
    let field = StyleId::Opacity as u16;
    let index = paint
        .regional_choice(&p, id, field, Literal::Number(0.75))
        .unwrap();
    assert_eq!(
        paint.regional_choice(&p, id, field, Literal::Number(0.5)),
        None
    );
    assert!(paint.reads_body(&p, id));
    let mut core = CoreSession::new(1);
    let site = core
        .turn(|turn| {
            let site = turn.create_text("")?;
            turn.set_style_choice(site, field, index)?;
            Ok(site)
        })
        .unwrap();
    let node = core.reader().get(site).unwrap();
    let result = reader(&p, &paint, &core).paint(id, &node, [0.; 2]).unwrap();
    assert_eq!(result.opacity, Some(0.75));
    assert_eq!(result.corners, [[core.body_font().points(); 2]; 4]);
}

#[test]
fn paint_rows_read_dynamic_and_inline_values_from_the_mount() {
    let p = plan(
        r#"component App
  state x = 1
  state offset = "1px 2px"
  view
    view opacity=(x / 2) translate=(x == 1 ? "0px 0px" : offset)
"#,
    );
    let paint = rows(&p).unwrap();
    let mut core = CoreSession::new(1);
    let site = core
        .turn(|turn| {
            let site = turn.create_text("")?;
            for (field, value) in [
                (StyleId::Opacity, Value::Number(0.375)),
                (StyleId::Translate, Value::str("3px 5px")),
            ] {
                paint.publish_host_style(&p, 0, field as u16, &value, turn, site)?;
            }
            Ok(site)
        })
        .unwrap();
    let node = core.reader().get(site).unwrap();
    let result = reader(&p, &paint, &core).paint(0, &node, [0.; 2]).unwrap();
    assert_eq!(result.opacity, Some(0.375));
    assert_eq!(result.translate, Some([3., 5.]));
}

#[test]
fn paint_rows_keep_the_last_operand_for_each_field() {
    let mut p = plan("component App\n  view\n    view opacity=0.25 scale=0.75\n");
    for binding in p.bindings.to_mut() {
        binding.id = StyleId::Opacity as u16;
    }
    let unit = DYNAMIC.styles.unwrap();
    let paint = (paint::FIXED.prepare)(&p, unit.parse, None, None).unwrap();
    let mut core = CoreSession::new(1);
    let site = core.turn(|turn| turn.create_text("")).unwrap();
    let node = core.reader().get(site).unwrap();
    let result = reader(&p, &paint, &core).paint(0, &node, [0.; 2]).unwrap();
    assert_eq!(result.opacity, Some(0.75));
    assert_eq!(result.scale, None);
}

#[test]
fn keyed_width_uses_the_last_binding_on_its_declaration() {
    use exact_core::style_ir::{StylePropId, StyleValue};
    use exact_plan::BindingKind;

    for (fields, dynamic) in [
        ("width=raw height=10", false),
        ("width=10 height=raw", true),
    ] {
        let mut p = plan(&format!(
            "component App\n  state raw = \"50%\"\n  view\n    column\n      for id in [1] key=id\n        row {fields}\n"
        ));
        // Give the two authored dimensions the same property after the authoring check.
        let (id, key) = p
            .nodes
            .iter()
            .enumerate()
            .find_map(|(id, node)| {
                let key = node.bindings.iter().find(|&key| {
                    let b = p.binding(key);
                    b.kind == BindingKind::Style && b.id == StyleId::Height as u16
                })?;
                Some((id as u32, key))
            })
            .unwrap();
        let height = &mut p.bindings.to_mut()[key.0 as usize];
        height.id = StyleId::Width as u16;
        let written = height.written;
        let operands = crate::baked::mount_operands(&PlanRef::new(p), DYNAMIC, true);
        for (raw, basis_points) in [("33.33%", 3333), ("66.67%", 6667)] {
            let value = operands
                .as_ref()
                .and_then(|o| o.values())
                .and_then(|v| v.get(Some(id), StylePropId::WIDTH, written, Literal::Str(raw)));
            assert_eq!(
                value,
                dynamic.then_some(StyleValue::Percent(basis_points)),
                "{fields}"
            );
        }
    }
}

#[test]
fn paint_rows_reuse_the_operation_range_for_repeated_guards() {
    let allocations = |n| {
        let p = plan(&format!(
            "component App\n  state dim = false\n  view\n    view\n{}",
            "      view opacity=(dim ? 0.25 : 1)\n".repeat(n)
        ));
        state::work_tests::allocations(|| {
            rows(&p).unwrap();
        })
    };
    let single = allocations(1);
    let repeated = allocations(512);
    assert!(repeated <= single + 2, "{single} vs {repeated}");
}

#[test]
fn translation_borrows_the_plan_when_checking_for_paint() {
    for (style, needs_session) in [("", false), (" opacity=0.5", true)] {
        let mut p = plan(&format!("component App\n  view\n    view{style}\n"));
        p.strings.push("x".repeat(128 * 1024));
        let (_, bytes) = state::work_tests::allocation_work(|| {
            let result = translate(&p, Constraints::new(640, 640), DYNAMIC);
            if needs_session {
                assert!(result.unwrap_err().contains("host style rows"));
            } else {
                result.unwrap();
            }
        });
        assert!(bytes < 128 * 1024, "translation allocated {bytes} bytes");
    }
}

#[test]
fn layout_only_rows_do_not_call_the_paint_parser() {
    let p = plan(
        "component App:\n  state wide = true\n  view:\n    view:\n      if wide:\n        view width=(wide ? 24 : 12) height=16\n",
    );
    let unit = DYNAMIC.styles.unwrap();
    let parsed = (unit.paint.unwrap().prepare)(
        &p,
        |_, _, _| panic!("layout rows reached paint"),
        None,
        DYNAMIC.style_column,
    );
    assert!(parsed.is_none());
    const LINKS: Links = Links {
        styles: Some(&StyleUnit {
            parse: |_, _, _| panic!("scalar widths need no linked parser"),
            ..*DYNAMIC.styles.unwrap()
        }),
        ..DYNAMIC
    };
    assert!(baked::prepare(&p, LINKS).is_none());
}

#[test]
fn regional_paint_rows_share_choices_across_repeated_declarations() {
    let build = |n| {
        plan(&format!(
            "component App\n  state dim = false\n  view\n    view\n      if dim\n{}",
            "        view background-color=\"#2563eb\" opacity=(dim ? 0.25 : 1)\n".repeat(n)
        ))
    };
    let allocations = |n| {
        let p = build(n);
        state::work_tests::allocations(|| {
            rows(&p).unwrap();
        })
    };
    assert_eq!(allocations(1), 0);
    assert_eq!(allocations(512), 0);

    let p = build(8);
    let paint = rows(&p).unwrap();
    let field = StyleId::Opacity as u16;
    let arm_nodes: Vec<u32> = p
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.arm.is_some())
        .map(|(i, _)| i as u32)
        .collect();
    assert_eq!(arm_nodes.len(), 8);
    for id in arm_nodes {
        assert_eq!(
            paint.regional_choice(&p, id, field, Literal::Number(0.25)),
            Some(0)
        );
        assert_eq!(
            paint.regional_choice(&p, id, field, Literal::Number(1.0)),
            Some(1)
        );
        assert_eq!(
            paint.regional_choice(&p, id, field, Literal::Number(0.5)),
            None
        );
    }
}

#[test]
fn regional_paint_keeps_key_ranges_and_exact_spellings() {
    use exact_plan::{asm::Asm, builder::PlanBuilder, BindingKind, BindingsRow, RegionKind};
    let mut b = PlanBuilder::new(1, 1);
    let flag = b.primitive(exact_plan::TypeKind::Bool);
    let yes = b.constant(&Value::Bool(true));
    let slot = b.slot("enabled", flag, yes);
    let unit = b.constant(&Value::Unit);
    b.region(RegionKind::When, None, None, 0, yes, unit, 2);
    b.theme_entry("ink", "", "#001122");
    b.theme_entry("accent", "", "#334455");
    let field = StyleId::BackgroundColor as u16;
    for (i, pair) in [["ink", "#001122"], ["accent", "é"], ["", "ink"]]
        .iter()
        .enumerate()
    {
        let mut asm = Asm::new();
        let no = asm.label();
        let end = asm.label();
        asm.load_slot(slot)
            .jump_if_false(no)
            .str(b.str(pair[0]))
            .jump(end)
            .place(no)
            .str(b.str(pair[1]))
            .place(end);
        let binding = BindingsRow {
            kind: BindingKind::Style,
            id: field,
            expr: b.code(asm),
            written: true,
        };
        b.node(0, None, None, i as u32 + 1, &[binding], &[], None);
    }
    let p = b.finish().unwrap();
    let rows = (paint::BOUND.prepare)(
        &p,
        |_, _, v| {
            let color = match v.as_str()? {
                "ink" => 1,
                "accent" | "é" => 2,
                _ => 3,
            };
            Some(Declaration::Paint(paint::PaintOp::background([color; 2])))
        },
        None,
        None,
    )
    .unwrap();
    let find = |node, s: &str| rows.choice_index(&p, node, field, &Value::str(s));
    assert_eq!(find(0, "#001122"), Some(0));
    assert_eq!(find(0, "ink"), Some(1));
    assert_eq!(find(1, "#334455"), Some(0));
    assert_eq!(find(1, "é"), Some(0));
    assert_eq!(find(1, "ink"), None);
    assert_eq!(find(2, ""), Some(0));
    assert_eq!(find(2, "#001122"), Some(1));
    assert_eq!(find(3, "ink"), None);
}

#[test]
fn a_paint_choice_can_call_a_helper_in_just_its_last_arm() {
    let choice = r#"tone == "ok" ? "-exact-secondary-label" : hue(tone)"#;
    let alternatives = |expression: &str, fallback: &str| {
        let p = plan(&format!(
            r#"fn hue(tone: string) -> string = tone == "warn" ? "-exact-system-orange" : {fallback}
fn fill(tone: string) -> string = {choice}

component App:
  state tone = "ok"
  view:
    view background-color=({expression})
"#
        ));
        let b = p
            .bindings
            .iter()
            .find(|b| {
                b.kind == exact_plan::BindingKind::Style && b.id == StyleId::BackgroundColor as u16
            })
            .unwrap();
        let mut words = Vec::new();
        crate::closed_string_words(&p, &b, |word| words.push(word.to_owned())).then_some(words)
    };
    let expected = [
        "-exact-secondary-label",
        "-exact-system-orange",
        "-exact-tertiary-label",
    ];
    let fixed = r#""-exact-tertiary-label""#;
    assert_eq!(alternatives(choice, fixed).unwrap(), expected);
    // The outer helper drops its parameter on both paths. Only the last
    // arm also drops the inner helper's parameter.
    assert_eq!(alternatives("fill(tone)", fixed).unwrap(), expected);
    assert_eq!(alternatives(choice, "tone"), None);
}

#[test]
fn fixed_scale_read_does_not_shift_dynamic_opacity_choice_index() {
    let p = plan(
        r##"component App
  state dim = false
  state x = 1
  view
    view
      view scale=1.5 background-color="#112233"
      view scale=2 opacity=(x / 2)
      view background-color=(dim ? "#445566" : "#778899") opacity=(x / 2)
"##,
    );
    let field = StyleId::Opacity as u16;
    let run = |read_fixed_first: bool| {
        let paint = rows(&p).unwrap();
        let mut core = CoreSession::new(1);
        let site = core.turn(|turn| turn.create_text("")).unwrap();
        if read_fixed_first {
            let empty = core.reader().get(site).unwrap();
            let first = reader(&p, &paint, &core).paint(1, &empty, [0.; 2]).unwrap();
            assert_eq!(first.scale.map(f32::to_bits), Some(1.5f32.to_bits()));
            assert_eq!(first.background, [0x112233ff; 2]);
            let third = reader(&p, &paint, &core).paint(3, &empty, [0.; 2]).unwrap();
            assert_eq!(third.opacity, None);
        }
        assert_eq!(
            paint.choice_index(&p, 2, field, &Value::Number(0.375)),
            Some(0)
        );
        assert_eq!(
            paint.choice_index(&p, 3, field, &Value::Number(0.625)),
            Some(1)
        );
        assert_eq!(
            paint.choice_index(&p, 2, field, &Value::Number(0.375)),
            Some(0)
        );
        let sites = core
            .turn(|turn| {
                let a = turn.create_text("a")?;
                let b = turn.create_text("b")?;
                paint.publish_host_style(&p, 2, field, &Value::Number(0.375), turn, a)?;
                paint.publish_host_style(&p, 3, field, &Value::Number(0.625), turn, b)?;
                Ok([a, b])
            })
            .unwrap();
        let [a, b] = sites.map(|s| core.reader().get(s).unwrap());
        assert_eq!(a.properties.style_choice(field), Some(0));
        assert_eq!(b.properties.style_choice(field), Some(1));
        // Grow the operation storage while the original choices are still mounted.
        for i in 1..=256 {
            let value = Value::Number(f64::from(i) / 257.);
            assert_eq!(paint.choice_index(&p, 2, field, &value), Some(i + 1));
        }
        let read = reader(&p, &paint, &core);
        let r1 = read.paint(1, &a, [0.; 2]).unwrap();
        let r2 = read.paint(2, &a, [0.; 2]).unwrap();
        let r3 = read.paint(3, &b, [0.; 2]).unwrap();
        (
            r1.scale.map(f32::to_bits),
            r1.background,
            r2.scale.map(f32::to_bits),
            r2.opacity.map(f32::to_bits),
            r3.opacity.map(f32::to_bits),
        )
    };
    let read_first = run(true);
    let publish_first = run(false);
    assert_eq!(read_first, publish_first);
    assert_eq!(
        read_first,
        (
            Some(1.5f32.to_bits()),
            [0x112233ff; 2],
            Some(2.0f32.to_bits()),
            Some(0.375f32.to_bits()),
            Some(0.625f32.to_bits()),
        )
    );
}

#[test]
fn corner_literal_scan_borrows_and_repeated_reads_reuse_scratch() {
    let p = plan(&format!(
        "component App\n  state dim = false\n  view\n    view\n{}",
        "      view border-radius=\"12px 12px 12px 12px\" opacity=(dim ? 0.25 : 1)\n".repeat(512)
    ));
    assert_eq!(
        state::work_tests::allocations(|| {
            rows(&p).unwrap();
        }),
        0
    );
    let paint = rows(&p).unwrap();
    let mut core = CoreSession::new(1);
    let site = core.turn(|turn| turn.create_text("")).unwrap();
    let node = core.reader().get(site).unwrap();
    let read = reader(&p, &paint, &core);
    let allocs = state::work_tests::allocations(|| {
        for id in 1..=512 {
            let inputs = read.paint(id, &node, [0.; 2]).unwrap();
            assert_eq!(inputs.corners, [[12.; 2]; 4]);
        }
    });
    assert!(allocs < 64, "repeated reads allocated {allocs} times");
}
