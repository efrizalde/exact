use exact_plan::{ActionsId, Plan, SlotsId, Value};

fn compile(source: &str) -> Plan {
    Plan::decode(&contract::compile(source).unwrap().encode()).unwrap()
}

#[test]
fn a_trap_after_a_write_preserves_slot_derive_scene_and_the_next_action() {
    let mut p = compile("component App\n  state a = \"old\"\n  state b = 2\n  derive label = a\n  action broken\n    a = \"new\"\n    b = 3\n  action good\n    a = \"ok\"\n  view\n    text label\n");
    let body = p.actions[0].body;
    let bytes = p.code(body);
    let str_operand = bytes[1..5].to_vec();
    let mut wrong = bytes.to_vec();
    let at = 10;
    assert_eq!(wrong[at], exact_plan::Opcode::Number as u8);
    wrong.splice(
        at..at + 9,
        [vec![exact_plan::Opcode::Str as u8], str_operand].concat(),
    );
    p.actions[0].body = exact_plan::Code {
        offset: p.code.len() as u32,
        len: wrong.len() as u32,
    };
    p.code.to_mut().extend(wrong);
    let p = Plan::decode(&p.encode()).unwrap();
    let mut s = exact_core_link::boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web)
        .unwrap();
    let old = s.take_revision().unwrap();
    s.acknowledge(old.epoch).unwrap();
    assert_eq!(
        s.action(ActionsId(0), &[]),
        Err(exact_core_plan::ActionError::SlotType { slot: "b".into() })
    );
    assert_eq!(s.slot(SlotsId(0)), Some(&Value::str("old")));
    assert_eq!(s.slot(SlotsId(1)), Some(&Value::Number(2.0)));
    assert_eq!(s.derive(exact_plan::DerivesId(0)), Some(&Value::str("old")));
    assert_eq!(s.reader().node_at(0).unwrap().text, "old");
    assert!(s.take_revision().is_none());
    s.action(ActionsId(1), &[]).unwrap();
    assert_eq!(s.reader().node_at(0).unwrap().text, "ok");
}

/// The clock limit is the session's, whether or not the plan has state.
#[test]
fn the_clock_limit_holds_with_and_without_state() {
    const MAX: f64 = 9_007_199_254_740_991.;
    for source in [
        include_str!("../../../apps/hello/app.contract"),
        "component App\n  state n = 1\n  view\n    text \"x\"\n",
    ] {
        let p = contract::compile(source).unwrap();
        let mut s = exact_core_link::boot_at(
            &p,
            1,
            Default::default(),
            "/",
            MAX - 1.,
            exact_core_plan::StyleColumn::Web,
        )
        .unwrap();
        s.advance(1.).unwrap();
        assert_eq!(
            s.advance(1.),
            Err(exact_core_plan::ActionError::ClockOutOfRange)
        );
        s.advance(0.).unwrap();
    }
}

#[test]
fn live_design_replacement_preserves_non_keyed_and_keyed_dynamic_widths() {
    use exact_core::{layout_seam::Constraints, style_ir::StyleValue};
    use exact_core_plan::{PlanRef, StyleColumn};

    let source = r##"component App:
  state raw = "50%"
  state flag = true
  action setRaw(s: string):
    raw = s
  view:
    column width=300:
      text "Label" color="#112233" testId="label"
      row width=raw height=12 testId="static-bar"
"##;
    let loops = r#"      for k in [1, 2] key=k:
        row width=(flag ? 2 : 1) height=4
      for id in [1] key=id:
        row width=raw height=12 testId="keyed-bar"
"#;
    let bounds = Constraints::new(400 * 64, 600 * 64);
    for extra in ["", loops] {
        let mut base = contract::compile(&format!("{source}{extra}")).unwrap();
        let word = base.strings.iter().position(|s| s == "#112233").unwrap();
        base.strings.set(word, "accent");
        let with_accent = |colour: &str| {
            let mut builder = exact_plan::builder::PlanBuilder::from_plan(base.clone());
            builder.theme_entry("accent", "", colour);
            builder.finish().unwrap()
        };
        let mut session =
            exact_core_link::boot(&with_accent("#112233"), 7, bounds, StyleColumn::Ios).unwrap();
        let root = session.reader().node_at(0).unwrap().id;
        let label = session.target("label").unwrap();
        let mut bars = vec![session.target("static-bar").unwrap()];
        if !extra.is_empty() {
            bars.push(session.target("keyed-bar").unwrap());
        }
        for (raw, accent, expected) in [
            ("66.6666667%", 0x445566, StyleValue::Percent(6667)),
            ("UnSeT", 0x778899, StyleValue::Auto),
            ("75%", 0xaabbcc, StyleValue::Percent(7500)),
        ] {
            session.action(ActionsId(0), &[Value::str(raw)]).unwrap();
            session
                .replace_design_plan(
                    PlanRef::new(with_accent(&format!("#{accent:06x}"))),
                    exact_core_link::dynamic(StyleColumn::Ios),
                    &[root],
                )
                .unwrap();
            let reader = session.reader();
            assert_eq!(
                reader.get(label).unwrap().layout.unwrap().color,
                accent << 8 | 0xff
            );
            for &bar in &bars {
                assert_eq!(
                    session.core().computed_style(bar).unwrap().width,
                    expected,
                    "{raw}"
                );
                if let StyleValue::Percent(points) = expected {
                    let width = reader.get(bar).unwrap().layout.unwrap().rect.width as f64 / 64.;
                    assert!(
                        (width - 300. * f64::from(points) / 10000.).abs() <= 1. / 64.,
                        "{raw}: {width}"
                    );
                }
            }
        }
    }
}

#[test]
fn bound_rem_box_styles_update_with_root_font_command_and_match_open_parser() {
    use exact_core::{layout_seam::Constraints, style_ir::StyleValue};
    use exact_core_plan::{Declaration, StyleColumn};
    use exact_kernel_style::StyleId;
    use exact_plan::BindingKind;

    let plan = compile(
        r#"component App:
  state open = true
  action toggle:
    open = !open
  action enlarge:
    setRootFontSize(24)
  view:
    column font-size=12 gap=(open ? "0.25rem" : "0.5rem") testId="stack":
      view height=(open ? "2.5rem" : "1.75rem") padding-left=(open ? "0.75rem" : "0px") margin-top=(open ? "-0.25rem" : "0px") min-width=(open ? "10rem" : "4rem") testId="box"
"#,
    );
    let admission = exact_core_link::admit(&plan).unwrap();
    assert!(admission.missing.is_empty(), "{:?}", admission.missing);

    for (style_id, raw, expected) in [
        (StyleId::Height, "2.5rem", Some(2.5f32)),
        (StyleId::Height, "-1rem", None),
        (StyleId::PaddingLeft, "0.75rem", Some(0.75)),
        (StyleId::PaddingLeft, "-0.5rem", None),
        (StyleId::MarginTop, "-0.25rem", Some(-0.25)),
        (StyleId::RowGap, "0.25rem", Some(0.25)),
        (StyleId::RowGap, "-0.25rem", None),
        (StyleId::MinWidth, "10rem", Some(10.0)),
        (StyleId::MinWidth, "-1rem", None),
    ] {
        let binding = plan
            .bindings
            .iter()
            .find(|b| b.kind == BindingKind::Style && b.id == style_id as u16)
            .unwrap();
        assert_eq!(
            exact_core_plan::parse_scalar_open(&plan, &binding, &Value::str(raw)),
            expected.map(|n| Declaration::Set(StyleValue::Rem(n.to_bits()))),
            "{style_id:?} {raw}"
        );
    }

    let space = Constraints::new(400 * 64, 600 * 64);
    let mut session = exact_core_link::boot(&plan, 1, space, StyleColumn::Web).unwrap();
    let stack = session.target("stack").unwrap();
    let boxed = session.target("box").unwrap();
    let points = |v: f32| StyleValue::Points(v.to_bits());

    assert_eq!(
        session.core().computed_style(boxed).unwrap().height,
        points(40.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().padding[3],
        points(12.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().margin[0],
        points(-4.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().limits[0][0],
        points(160.0)
    );
    assert_eq!(
        session.core().computed_style(stack).unwrap().gap,
        [points(4.0); 2]
    );

    session.action(ActionsId(1), &[]).unwrap();
    assert_eq!(
        session.core().computed_style(boxed).unwrap().height,
        points(60.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().padding[3],
        points(18.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().margin[0],
        points(-6.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().limits[0][0],
        points(240.0)
    );
    assert_eq!(
        session.core().computed_style(stack).unwrap().gap,
        [points(6.0); 2]
    );

    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(
        session.core().computed_style(boxed).unwrap().height,
        points(42.0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().padding[3],
        StyleValue::Length(0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().margin[0],
        StyleValue::Length(0)
    );
    assert_eq!(
        session.core().computed_style(boxed).unwrap().limits[0][0],
        points(96.0)
    );
    assert_eq!(
        session.core().computed_style(stack).unwrap().gap,
        [points(12.0); 2]
    );
}
