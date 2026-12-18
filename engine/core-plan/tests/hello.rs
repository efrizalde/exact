use exact_core_link::{admit, boot};
use exact_plan::Plan;
use std::path::Path;

#[test]
fn real_hello_publishes_its_text_twice() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/hello/app.contract");
    let compiled = contract::compile_path(&source).unwrap();
    let plan = Plan::decode(&compiled.encode()).unwrap();
    assert!(admit(&plan).unwrap().missing.is_empty());
    let first = |session_id| {
        let mut session = boot(
            &plan,
            session_id,
            exact_core::layout_seam::Constraints::new(320 * 64, 640 * 64),
            exact_core_plan::StyleColumn::Web,
        )
        .unwrap();
        let reader = session.reader();
        assert_eq!(reader.len(), 1);
        assert_eq!(reader.node_at(0).unwrap().text, "Hello world");
        let revision = session.take_revision().unwrap();
        (
            revision.base,
            revision.epoch,
            revision.delta.encode().unwrap(),
        )
    };
    assert_eq!(first(1), first(2));
}

#[path = "hello/visibility.rs"]
mod visibility;

#[test]
fn compiled_layout_reaches_the_scene_with_asymmetric_padding() {
    use exact_core::layout_seam::Constraints;
    let source = "component App\n  view\n    view display=\"flex\" flex-direction=\"column\" height=40 gap=2\n      text \"First\" height=12 font-size=12 color=\"#224466\"\n      text \"Second\" height=16\n";
    let compile = |s| Plan::decode(&contract::compile(s).unwrap().encode()).unwrap();
    let p = compile(source);
    assert_eq!(admit(&p).unwrap().missing, Default::default());
    let session = boot(
        &p,
        1,
        Constraints::new(320 * 64, 640 * 64),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
    let scene = session.reader();
    assert_eq!(scene.len(), 3);
    let root = scene.node_at(0).unwrap();
    let first = scene.node_at(1).unwrap();
    let second = scene.node_at(2).unwrap();
    assert_eq!(first.text, "First");
    assert_eq!(second.text, "Second");
    let layout = first.layout.unwrap();
    assert_eq!(layout.parent, Some(root.id));
    assert_eq!(layout.font_size, 12 * 64);
    assert_eq!(layout.color, 0x224466ff);
    assert_eq!((layout.rect.x, layout.rect.y), (0, 0));
    assert_eq!(
        second.layout.unwrap().rect.y,
        layout.rect.y + layout.rect.height + 2 * 64
    );
    assert_eq!(root.layout.unwrap().rect.height, 40 * 64);
    let asymmetric = compile(&source.replace("gap=2", "gap=2 padding-left=4"));
    assert!(admit(&asymmetric).unwrap().missing.is_empty());
    let rects = self::layout(&asymmetric);
    assert_eq!((rects[1].x, rects[2].x), (4 * 64, 4 * 64));
}

fn compile(source: &str) -> Plan {
    Plan::decode(&contract::compile(source).unwrap().encode()).unwrap()
}

#[test]
fn plain_text_accepts_only_inert_selection_and_outline_literals() {
    for (name, key) in [
        ("outline-style", "outline_style"),
        ("user-select", "user_select"),
    ] {
        let plan = |node: &str, value: &str| {
            compile(&format!(
                "component App:\n  view:\n    {node} {name}=\"{value}\"\n"
            ))
        };
        let label = plan("text \"Hello\"", "none");
        assert_eq!(admit(&label).unwrap().missing, Default::default(), "{name}");
        exact_core_link::admit_ios(&label, false).unwrap();
        for node in [
            "input aria-label=\"Name\"",
            "text \"Hello\" tabindex=0",
            "text \"Hello\" autofocus=true",
        ] {
            let control = plan(node, "none");
            let mac = exact_core_link::DYNAMIC.admit_appkit(&control).unwrap();
            assert_eq!(
                mac.missing.contains_key(&format!("value.style.{key}")),
                name != "outline-style" && node.starts_with("input"),
                "{node} {name}"
            );
            let missing = admit(&control).unwrap().missing;
            assert_eq!(missing.get(&format!("value.style.{key}")), Some(&1));
        }
    }
    let computed = compile(
        r#"component App:
  state on = true
  view:
    input aria-label="Field" outline-style=(on ? "none" : "solid")
"#,
    );
    let mac = exact_core_link::DYNAMIC.admit_appkit(&computed).unwrap();
    assert_eq!(mac.missing.get("value.style.outline_style"), Some(&1));
    let dynamic = compile(
        r#"component App:
  state on = true
  view:
    text "Hello" user-select=(on ? "none" : "text")
"#,
    );
    assert_eq!(
        admit(&dynamic)
            .unwrap()
            .missing
            .get("value.style.user_select"),
        Some(&1)
    );
    for value in ["text", "all"] {
        let label = compile(&format!(
            "component App:\n  view:\n    text \"Hello\" user-select=\"{value}\"\n"
        ));
        let missing = admit(&label).unwrap().missing;
        assert_eq!(missing.get("value.style.user_select"), Some(&1));
    }
}

fn layout(plan: &Plan) -> Vec<exact_core::layout_seam::Rect> {
    let session = boot(
        plan,
        1,
        exact_core::layout_seam::Constraints::new(320 * 64, 640 * 64),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
    let scene = session.reader();
    (0..scene.len())
        .map(|i| scene.node_at(i).unwrap().layout.unwrap().rect)
        .collect()
}

#[test]
fn optional_display_has_only_two_closed_forms() {
    let p = compile(include_str!("fixtures/optional-display.contract"));
    let missing = admit(&p).unwrap().missing;
    assert!(missing.is_empty(), "{missing:?}");
    assert_eq!(
        exact_core_plan::display_forms(&p)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        ["flex", "none"]
    );
    assert_eq!(exact_core_plan::guard_calls(&p), 0);
    assert_eq!(
        exact_core_link::layout_link(&p),
        "Some(exact_core_layout::driver_rows_without_inline)"
    );
    let links = exact_core_link::emit(&p).unwrap();
    for keyword in ["Flex", "None"] {
        assert!(links.contains(&format!(
            "Set(Display(exact_core::style_ir::Display::{keyword}))"
        )));
    }
}

#[test]
fn optional_display_refuses_open_arms_and_malformed_matches() {
    use exact_plan::Opcode;
    let source = include_str!("fixtures/optional-display.contract");
    let refused = |plan: &Plan| {
        let missing = admit(plan).unwrap().missing;
        assert_eq!(
            missing.get("style-binding.computed"),
            Some(&1),
            "{missing:?}"
        );
    };
    for seed in [
        source.replace(r#""flex""#, r#""grid""#),
        source.replace(r#""none""#, r#""unset""#),
        source.replace(r#""flex""#, r#""none""#),
        source
            .replace("some(24)", r#"some("flex")"#)
            .replace(r#"=> "flex""#, "=> h"),
        source
            .replace("  action show:", "  derive alias = fixed\n  action show:")
            .replace("display=(match fixed", "display=(match alias"),
    ] {
        refused(&compile(&seed));
    }
    let mut p = compile(source);
    p.slots[0].late = true;
    refused(&p);
    p.slots[0].late = false;
    p.slots[0].ty = p.type_(p.slots[0].ty).elem.unwrap();
    refused(&p);

    let region = compile(&source.replace(
        "      view display=",
        "      if true:\n        view display=",
    ));
    assert_eq!(exact_core_plan::optional_displays(&region), 0);
    let gaps = admit(&region).unwrap().missing;
    assert!(
        gaps.contains_key("regions.style-binding.computed"),
        "{gaps:?}"
    );

    for target in [
        Opcode::JumpIfNone,
        Opcode::Jump,
        Opcode::BindLocal,
        Opcode::DropLocal,
        Opcode::Pop,
    ] {
        let mut p = compile(source);
        let expr = p
            .bindings
            .iter()
            .find(|b| {
                b.kind == exact_plan::BindingKind::Style
                    && b.id == exact_core_plan::vocab::StyleId::Display as u16
            })
            .unwrap()
            .expr;
        let mut r = exact_plan::bytes::Reader::new(p.code(expr));
        let mut instructions = Vec::new();
        while !r.is_empty() {
            instructions.push((
                r.position(),
                exact_core_eval::instruction(&mut r).unwrap().0,
            ));
        }
        let position = |op| {
            instructions
                .iter()
                .rev()
                .find(|(_, code)| *code == op)
                .unwrap()
                .0
        };
        let offset = expr.offset as usize + position(target);
        // Redirect each jump to the last literal, skipping Pop or overwriting the some arm.
        match target {
            Opcode::JumpIfNone | Opcode::Jump => p.code.to_mut()[offset + 1..offset + 5]
                .copy_from_slice(&(position(Opcode::Str) as u32).to_le_bytes()),
            Opcode::Pop => p.code.to_mut()[offset] = Opcode::DropLocal as u8,
            _ => p.code.to_mut()[offset] = Opcode::Pop as u8,
        }
        refused(&p);
    }
}

#[test]
fn explicit_content_width_with_padding_requires_content_box() {
    let source = "component App\n  view\n    view width=100 padding=4\n      view\n";
    let plan = compile(source);
    let rects = layout(&plan);
    assert_eq!((rects[0].width, rects[1].width), (108 * 64, 100 * 64));
    let border = layout(&compile(
        &source.replace("padding=4", "padding=4 box-sizing=\"border-box\""),
    ));
    assert_eq!((border[0].width, border[1].width), (100 * 64, 92 * 64));
    let supported = compile(&source.replace(" padding=4", ""));
    let rects = layout(&supported);
    assert_eq!((rects[0].width, rects[1].width), (100 * 64, 100 * 64));
}

#[test]
fn a_box_line_shrinks_on_each_axis_including_stretched_nested_column() {
    let missing = |source: &str| {
        let admission = exact_core_link::admit(&compile(source)).unwrap();
        admission.missing.keys().any(|k| k.starts_with("layout."))
    };
    let row =
        "component App\n  view\n    row width=100\n      view width=80\n      view width=80\n";
    assert!(!missing(row));
    assert_eq!(layout(&compile(row))[1].width, 50 * 64);
    assert!(!missing(&row.replace("width=100", "width=160")));
    let column = "component App\n  view\n    column\n      view height=80\n      view height=80\n";
    assert!(!missing(column));
    let fixed = column.replace("column", "column height=100");
    assert!(!missing(&fixed));
    assert_eq!(layout(&compile(&fixed))[1].height, 50 * 64);
    // A row's stretch gives an automatic column a definite height; delegated flex shrinks both items.
    let nested = "component App\n  view\n    row height=100\n      column\n        view height=80\n        view height=80\n";
    assert!(!missing(nested));
    assert_eq!(layout(&compile(nested))[2].height, 50 * 64);
}

/// A column item whose height is automatic, whose overflow is visible and which has no
/// limits has its content height as its automatic minimum, so it cannot shrink: a column
/// of such items that overflows its height keeps every one at its base size. An item
/// that can shrink (a declared height, a scroll port) takes the whole deficit, and a
/// zero shrink factor keeps it.
#[test]
fn a_column_item_keeps_its_content_height_and_one_that_can_shrink_gives_way() {
    let admitted = |source: &str| {
        let missing = exact_core_link::admit(&compile(source)).unwrap().missing;
        assert!(missing.is_empty(), "{source}: {missing:?}");
        layout(&compile(source))
    };
    let heights =
        |source: &str| -> Vec<i32> { admitted(source).iter().map(|r| r.height / 64).collect() };
    let items = "      text \"one\" font-size=13\n      column\n        text \"two\"\n";
    let definite = format!("component App\n  view\n    column height=10 gap=8\n{items}");
    let padded = format!("component App\n  view\n    column gap=8 padding=5\n{items}");
    assert_eq!(heights(&definite), [10, 13, 16, 16]);
    assert_eq!(heights(&padded), [47, 13, 16, 16]);
    for (item, own, shrunk) in [
        ("      view height=12\n", 12, 0),
        (
            "      scroll height=30\n        text \"in a port\"\n",
            30,
            0,
        ),
        (
            "      view max-height=40\n        text \"limited\"\n",
            16,
            16,
        ),
        ("      view height=12 flex-shrink=0\n", 12, 12),
    ] {
        assert_eq!(
            heights(&format!("{definite}{item}"))[..5],
            [10, 13, 16, 16, shrunk]
        );
        assert_eq!(
            heights(&format!("{padded}{item}"))[..5],
            [47 + 8 + own, 13, 16, 16, own]
        );
    }
    // A region's items are laid out where the region fills its parent.
    let repeated = "component App\n  view\n    column height=10\n      for item in [\"a\", \"b\"] key=item\n        view height=12\n";
    assert_eq!(heights(repeated), [10, 5, 5]);
    assert_eq!(
        heights(&repeated.replace("view height=12", "text item")),
        [10, 16, 16]
    );
}

/// A pressable without a destination is a button box: a block one centres its content
/// safely in a definite height, a flex one lays out as any flex container, and one whose
/// width is automatic takes its fit-content width outside a stretching column. One whose
/// destination is computed is a button or a link only at run time and is refused.
#[test]
fn a_button_box_centres_its_content_and_fits_it() {
    let keys = |source: &str| exact_core_link::admit(&compile(source)).unwrap().missing;
    let source = |parent: &str, button: &str| {
        format!("component App\n  view\n    {parent}\n      button press=go appearance=\"none\"{button}\n        text \"Go\"\n  action go\n")
    };
    let centred = source("column", " height=60");
    assert!(keys(&centred).is_empty(), "{:?}", keys(&centred));
    let rects = layout(&compile(&centred));
    let (button, text) = (rects[1], rects[2]);
    assert_eq!(button.height, 60 * 64);
    assert_eq!(text.y, (button.height - text.height) / 2, "centred");
    let short = layout(&compile(&source("column", " height=4")));
    assert_eq!(
        short[2].y, 0,
        "content taller than the box stays at the top"
    );
    let flex = layout(&compile(&source("column", " height=60 display=\"flex\"")));
    assert_eq!(flex[2].y, 0, "a flex button lays out as any flex container");
    assert!(keys(&source("column", " width=120")).is_empty());
    // "Go" is 16 units wide at the fixtures' half-size advance.
    for (parent, x) in [
        ("view", 0),
        ("column align-items=\"center\"", 152),
        ("row", 0),
    ] {
        let fitted = source(parent, "");
        assert!(keys(&fitted).is_empty(), "{parent}: {:?}", keys(&fitted));
        let button = layout(&compile(&fitted))[1];
        assert_eq!((button.x, button.width), (x * 64, 16 * 64), "{parent}");
    }
    let computed = "component App\n  state to = \"/a\"\n  view\n    column\n      link role=\"link\" href=to\n        text \"Go\"\n";
    assert!(keys(computed).is_empty(), "{:?}", keys(computed));
}

#[path = "hello/relative_percent_offset.rs"]
mod relative_percent_offset;

/// An absolutely positioned box is out of flow and placed at its insets in its
/// containing block: the nearest positioned ancestor's padding box, or the viewport.
/// Its frame is published relative to its parent. A box sized by neither its insets nor
/// a declaration shrinks to fit its content.
#[test]
fn an_absolute_box_is_placed_at_its_insets_in_its_containing_block() {
    let keys = |source: &str| exact_core_link::admit(&compile(source)).unwrap().missing;
    let page = |block: &str, boxes: &str| format!("component App\n  view\n    {block}\n{boxes}");
    let root = "main width=\"100%\" height=\"100%\"";
    let inset = "      column position=\"absolute\" top=10 right=30 bottom=40 left=20\n        text \"in\"\n";
    let sized = "      view position=\"absolute\" top=5 left=6 width=100 height=50\n";
    let r = |x: i32, y: i32, w: i32, h: i32| (x * 64, y * 64, w * 64, h * 64);
    let frames = |source: &str| -> Vec<(i32, i32, i32, i32)> {
        assert!(keys(source).is_empty(), "{source}: {:?}", keys(source));
        layout(&compile(source))
            .iter()
            .map(|f| (f.x, f.y, f.width, f.height))
            .collect()
    };
    let got = frames(&page(root, &format!("{inset}{sized}")));
    assert_eq!(got[0], r(0, 0, 320, 640));
    assert_eq!(got[1], r(20, 10, 270, 590), "sized by its insets");
    assert_eq!(
        got[3],
        r(6, 5, 100, 50),
        "sized by its own size, out of flow"
    );
    let leaves = page(
        root,
        &format!("{sized}      view position=\"absolute\" inset=40\n"),
    );
    let got = frames(&leaves);
    assert_eq!(got[1], r(6, 5, 100, 50));
    assert_eq!(got[2], r(40, 40, 240, 560));
    let auto = "      column position=\"absolute\" top=5 left=6\n        text \"in\"\n";
    assert_eq!(
        frames(&page(root, auto))[1],
        r(6, 5, 16, 16),
        "shrinks to fit"
    );
    // Under a static parent the containing block is the viewport; under a positioned
    // one, that parent.
    let nested: String = inset.lines().map(|l| format!("  {l}\n")).collect();
    let static_block = "column width=\"100%\" height=\"100%\"\n      column width=200 height=300";
    assert_eq!(frames(&page(static_block, &nested))[2], r(20, 10, 270, 590));
    let relative = "column width=\"100%\" height=\"100%\"\n      column width=200 height=300 position=\"relative\"";
    assert_eq!(frames(&page(relative, &nested))[2], r(20, 10, 150, 250));
    // A box in flow beside it keeps its place.
    let beside = frames(&page(root, &format!("{inset}      text \"in flow\"\n")));
    assert_eq!(
        (beside[1], beside[3]),
        (r(20, 10, 270, 590), r(0, 0, 320, 16))
    );
}

#[test]
fn viewport_zero_minima_require_a_full_static_root() {
    let missing = |root: &str| {
        let source = format!(
            "component App\n  state wide = false\n  view\n    {root}\n      view position=\"absolute\" right=0 bottom=0 width=20 height=20\n"
        );
        admit(&compile(&source)).unwrap().missing
    };
    let full = r#"view width="100%" height="100%""#;
    for limits in [
        "min-width=0",
        "min-height=0",
        "min-width=0 min-height=0",
        r#"display="block" min-height="0px""#,
        r#"position="static" min-width=0"#,
        r#"min-height=0 padding-left=0 margin-bottom="0px" border-top-width=0"#,
    ] {
        let gaps = missing(&format!("{full} {limits}"));
        assert!(gaps.is_empty(), "{limits}: {gaps:?}");
    }
    let root = format!("{full} min-width=0");
    for seed in [
        root.replacen("100%", "90%", 1),
        root.replace(r#" height="100%""#, ""),
        root.replace("view", "dl"),
        format!("{root} min-height=1"),
        format!("{root} max-width=0"),
        format!("{root} max-height=0"),
        format!("{root} min-height=(wide ? 40 : 0)"),
        format!(r#"{root} min-height="0%""#),
        format!("{root} padding-left=(wide ? 4 : 0)"),
        format!("{root} padding-top=1"),
        format!("{root} margin-left=1"),
        format!(r#"{root} border-top-width=1 border-top-style="solid""#),
        format!("{root} display=\"none\""),
        format!(r#"{root} display=(wide ? "flex" : "none")"#),
        format!(r#"{root} position=(wide ? "relative" : "static") top=10"#),
        format!(r#"{root} popover="auto""#),
    ] {
        let gaps = missing(&seed);
        assert_eq!(
            gaps.get("layout.positioned-viewport-geometry"),
            Some(&1),
            "{seed}: {gaps:?}"
        );
    }
    let nested = compile(&format!(
        "component App\n  view\n    {root}\n      {root}\n        view position=\"absolute\" right=0 width=20 height=20\n"
    ));
    assert_eq!(
        admit(&nested)
            .unwrap()
            .missing
            .get("layout.positioned-viewport-geometry"),
        Some(&1)
    );
    let mixed = |position: &str| {
        let plan = compile(&format!(
            r#"component App:
  state wide = true
  view:
    {root}:
      view position="absolute" right=0 width=20 height=20
      view:
        view position={position} right=0 width=20 height=20
"#
        ));
        admit(&plan).unwrap()
    };
    let key = "layout.positioned-viewport-geometry";
    let admission = mixed(r#""absolute""#);
    assert_eq!(admission.used.get(key), Some(&2));
    assert_eq!(admission.missing.get(key), Some(&1));
    let computed = mixed(r#"(wide ? "absolute" : "relative")"#);
    assert_eq!(computed.missing.get(key), Some(&1));
    assert!(mixed(r#""static""#).missing.is_empty());
}

#[test]
fn viewport_zero_minima_refuse_a_surface_or_a_themed_viewport_size() {
    use exact_plan::builder::PlanBuilder;
    let source = r#"component App:
  view:
    view width="100%" height="100%" min-width=0:
      view position="absolute" right=0 bottom=0 width=20 height=20
"#;
    let mut surface = compile(source);
    surface.nodes.to_mut()[0].surface = Some(exact_plan::SurfacesId(0));
    let mut surface = PlanBuilder::from_plan(surface);
    surface.surface("canvas", &[]);
    let mut themed = compile(source);
    let size = themed.strings.iter().position(|s| s == "100%").unwrap();
    themed.strings.set(size, "box.full%");
    let mut themed = PlanBuilder::from_plan(themed);
    themed.theme_token("box.full%", "", "100%", 1, &[]);
    let mut shadowed = PlanBuilder::from_plan(compile(source));
    shadowed.theme_token("100%", "", "100%", 1, &[]);
    for builder in [surface, themed, shadowed] {
        let plan = builder.finish().unwrap();
        let gaps = admit(&plan).unwrap().missing;
        assert_eq!(
            gaps.get("layout.positioned-viewport-geometry"),
            Some(&1),
            "{gaps:?}"
        );
    }
}

#[test]
fn viewport_zero_minima_refuse_a_cleared_border_width() {
    use exact_kernel_style::StyleId;
    let source = r#"component App:
  view:
    view width="100%" height="100%" min-width=0 border-top-style="solid" border-top-width=0 border-right-width=0:
      view position="absolute" right=0 bottom=0 width=20 height=20
"#;
    let control = compile(source);
    assert!(admit(&control).unwrap().missing.is_empty());
    let mut builder = exact_plan::builder::PlanBuilder::from_plan(control);
    let unset = builder.constant(&exact_plan::Value::str("unset"));
    let mut plan = builder.finish().unwrap();
    let later = plan
        .bindings
        .to_mut()
        .iter_mut()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style && b.id == StyleId::BorderWidthRight as u16
        })
        .unwrap();
    later.id = StyleId::BorderWidthTop as u16;
    later.expr = unset;
    let plan = Plan::decode(&plan.encode()).unwrap();
    let gaps = admit(&plan).unwrap().missing;
    assert_eq!(
        gaps.get("layout.positioned-viewport-geometry"),
        Some(&1),
        "{gaps:?}"
    );
}

#[test]
fn viewport_zero_minima_need_fixed_descendant_positions() {
    use exact_kernel_style::{PropId, StyleId};
    let source = r#"component App:
  view:
    view width="100%" height="100%" min-width=0:
      view position="absolute" right=0 width=20 height=20
      view position="relative" testId="unset" width=100 height=100:
        view position="absolute" right=0 width=20 height=20
"#;
    let mut plan = compile(source);
    let key = "layout.positioned-viewport-geometry";
    assert!(admit(&plan).unwrap().missing.is_empty());
    assert_eq!(layout(&plan)[3].x, (100 - 20) * 64);
    let mut themed = exact_plan::builder::PlanBuilder::from_plan(plan.clone());
    themed.theme_token("relative", "", "relative", 0, &[]);
    let later = plan
        .bindings
        .to_mut()
        .iter_mut()
        .find(|b| b.kind == exact_plan::BindingKind::Prop && b.id == PropId::TestId as u16)
        .unwrap();
    later.kind = exact_plan::BindingKind::Style;
    later.id = StyleId::PositionType as u16;
    let cleared = Plan::decode(&plan.encode()).unwrap();
    let themed = themed.finish().unwrap();
    let gaps = |p: &Plan| admit(p).unwrap().missing.get(key).copied();
    assert_eq!((gaps(&cleared), gaps(&themed)), (Some(1), Some(1)));
}

#[test]
fn viewport_zero_minima_require_a_document_root_with_a_fixed_origin() {
    let key = "layout.positioned-viewport-geometry";
    let gaps = |s: &str| admit(&compile(s)).unwrap().missing.get(key).copied();
    let arm = r#"component App:
  state wide = false
  view:
    view max-width=100:
      if wide:
        view width="100%" height="100%" min-width=0:
          view position="absolute" right=0 bottom=0 width=20 height=20
"#;
    assert_eq!(gaps(arm), Some(1));
    for first in [
        "view height=10 margin-top=8",
        "view:\n        view margin-top=(wide ? 8 : 0)",
        "view margin-bottom=8",
        "dl:\n        dt\n        dd",
        "if wide:\n        view height=10 margin-top=8",
    ] {
        let source = format!(
            r#"component App:
  state wide = false
  view:
    view width="100%" height="100%" min-width=0:
      {first}
      view position="absolute" right=0 bottom=0 width=20 height=20
"#
        );
        assert_eq!(gaps(&source), Some(1), "{first}");
    }
    let component = compile(
        r#"component App:
  state wide = false
  view:
    view width="100%" height="100%" min-width=0:
      Card(active=wide)
      Card(active=wide)
      view position="absolute" right=0 bottom=0 width=20 height=20
component Card(active: bool):
  view:
    view margin-top=(active ? 8 : 0):
      text "Card"
"#,
    );
    assert_eq!(component.component_uses.len(), 2);
    assert_eq!(admit(&component).unwrap().missing.get(key), Some(&1));
}

#[test]
fn indefinite_row_alignment_requires_the_flex_line_cross_size() {
    let row = |style: &str| {
        compile(&format!(
            "component App\n  view\n    view display=\"flex\" width=100{style}\n      view width=40\n        view height=10\n      view width=40 height=30\n"
        ))
    };
    let geometry = |plan: &Plan| {
        let rects = layout(plan);
        (
            rects[0].height / 64,
            (rects[1].y / 64, rects[1].height / 64),
            (rects[3].y / 64, rects[3].height / 64),
        )
    };
    for (align, intrinsic, definite) in [
        (
            " align-items=\"center\"",
            (30, (10, 10), (0, 30)),
            (40, (15, 10), (5, 30)),
        ),
        (
            " align-items=\"end\"",
            (30, (20, 10), (0, 30)),
            (40, (30, 10), (10, 30)),
        ),
        ("", (30, (0, 30), (0, 30)), (40, (0, 40), (0, 30))),
    ] {
        assert_eq!(geometry(&row(align)), intrinsic);
        assert_eq!(geometry(&row(&format!("{align} height=40"))), definite);
    }
    assert_eq!(
        geometry(&row(" align-items=\"start\"")),
        (30, (0, 10), (0, 30))
    );
    let tall = row(" flex-direction=\"row\" align-items=\"center\" height=320");
    assert_eq!(geometry(&tall), (320, (155, 10), (145, 30)));
}

#[test]
fn indefinite_rows_admit_alignment_with_no_cross_axis_effect() {
    let source = "component App\n  view\n    view display=\"flex\" width=100\n      view width=40 height=10\n      view width=40 height=30\n";
    assert!(admit(&compile(source)).unwrap().missing.is_empty());
    let center = source.replace("width=100", "width=100 align-items=\"center\"");
    let equal = center.replace("height=30", "height=10");
    assert!(admit(&compile(&equal)).unwrap().missing.is_empty());
    let hidden = center.replace("height=30", "display=\"none\" height=30");
    assert!(admit(&compile(&hidden)).unwrap().missing.is_empty());
}

#[test]
fn display_prefix_suffix_and_index_of_require_closed_keywords() {
    for source in [
        include_str!("fixtures/display-prefix-suffix.contract"),
        include_str!("fixtures/display-index-of.contract"),
    ] {
        let plan = compile(source);
        assert_eq!(admit(&plan).unwrap().missing, Default::default());
        assert_eq!(
            exact_core_plan::guard_calls(&plan),
            exact_core_plan::GUARD_CALLS
        );
        for value in [r#""grid""#, "name"] {
            let seed = source.replace(r#""none""#, value);
            let gaps = admit(&compile(&seed)).unwrap().missing;
            assert_eq!(
                gaps.get("style-binding.computed"),
                Some(&2),
                "{seed}: {gaps:?}"
            );
        }
    }
}

#[test]
fn display_includes_requires_supported_values_on_both_branches() {
    let source = r#"component App:
  state tags = ["work"]
  state mode = "none"
  action setMode(value: string):
    mode = value
  view:
    view display=(tags.includes("work") ? "flex" : "none")
"#;
    for candidate in [
        source.replace("flex", "grid"),
        source.replace(r#": "none""#, ": mode"),
    ] {
        let missing = admit(&compile(&candidate)).unwrap().missing;
        assert_eq!(
            missing.get("style-binding.computed"),
            Some(&1),
            "{missing:?}"
        );
    }
    let plan = compile(source);
    assert_eq!(admit(&plan).unwrap().missing, Default::default());
    assert_eq!(
        exact_core_plan::guard_calls(&plan),
        exact_core_plan::GUARD_CALLS
    );
}

#[path = "hello/bound_display.rs"]
mod bound_display;

#[test]
fn display_slot_toggle_has_only_two_possible_keywords() {
    let source = include_str!("fixtures/display-toggle.contract");
    let p = compile(source);
    let missing = admit(&p).unwrap().missing;
    assert!(missing.is_empty(), "{missing:?}");
    assert_eq!(
        exact_core_plan::display_forms(&p)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>(),
        ["flex", "none"]
    );
    assert_eq!(exact_core_plan::guard_calls(&p), 0);
    assert_eq!(
        exact_core_link::layout_link(&p),
        "Some(exact_core_layout::driver_rows_without_inline)"
    );
    let links = exact_core_link::emit(&p).unwrap();
    for keyword in ["Flex", "None"] {
        assert!(links.contains(&format!(
            "Set(Display(exact_core::style_ir::Display::{keyword}))"
        )));
    }
}

#[test]
fn display_slot_toggle_refuses_unproven_writes() {
    use exact_plan::Opcode;
    let source = include_str!("fixtures/display-toggle.contract");
    let refused = |p: &Plan| {
        let gaps = admit(p).unwrap().missing;
        assert_eq!(gaps.get("style-binding.computed"), Some(&1), "{gaps:?}");
    };
    for seed in [
        source.replace(r#""none""#, r#""grid""#),
        source.replace(r#": "flex")"#, r#": "unset")"#),
        source.replace(r#""none""#, "shown"),
        source
            .replace(r#""none""#, "mode")
            .replace("action toggle:", "action toggle(mode: string):")
            .replace("press=toggle", r#"press=toggle("none")"#),
        source.replace(r#"shown == "flex""#, r#"shown.endsWith("x")"#),
        source
            .replace(
                "  action toggle:",
                "  derive alias = shown\n  action toggle:",
            )
            .replace("display=shown", "display=alias"),
        source.replacen(
            "  view:",
            "  action set(mode: string):\n    shown = mode\n  view:",
            1,
        ),
    ] {
        refused(&compile(&seed));
    }
    let mut p = compile(source);
    p.slots[0].persist = true;
    refused(&p);
    p.slots[0].persist = false;
    p.surface = "terminal".into();
    assert_eq!(exact_core_plan::display_toggles(&p), 0);

    let region = compile(&source.replace(
        "      view display=shown",
        "      if shown == \"flex\":\n        view display=shown",
    ));
    assert_eq!(exact_core_plan::display_toggles(&region), 0);
    let gaps = admit(&region).unwrap().missing;
    assert!(
        gaps.contains_key("regions.style-binding.computed"),
        "{gaps:?}"
    );

    for jump in [Opcode::JumpIfFalse, Opcode::Jump] {
        let mut p = compile(source);
        let body = p.actions[0].body;
        let mut reader = exact_plan::bytes::Reader::new(p.code(body));
        let operand = loop {
            let pc = reader.position();
            if exact_core_eval::instruction(&mut reader).unwrap().0 == jump {
                break body.offset as usize + pc + 1;
            }
        };
        p.code.to_mut()[operand..operand + 4].copy_from_slice(&(body.len - 1).to_le_bytes());
        refused(&p);
    }
}

#[test]
fn gap_separates_flex_children_only() {
    let source = "component App\n  view\n    view gap=4 height=100\n      view height=10\n      view height=10\n";
    let block = layout(&compile(source));
    let flex = layout(&compile(&source.replace(
        "view gap",
        "view display=\"flex\" flex-direction=\"column\" gap",
    )));
    assert_eq!((block[2].y, flex[2].y), (10 * 64, 14 * 64));
}

#[path = "hello/display_guards.rs"]
mod display_guards;

#[test]
fn layout_depth_boundary_is_admitted_before_boot() {
    let mut plan = compile("component App\n  view\n    view width=100\n      view height=1\n");
    let mut node = plan.nodes.get(0).unwrap();
    plan.nodes.to_mut().truncate(1);
    for count in 2..=129 {
        node.parent = Some(exact_plan::NodesId(count - 2));
        plan.nodes.to_mut().push(node);
        if count == 128 {
            assert!(admit(&plan).unwrap().missing.is_empty());
            assert_eq!(layout(&plan).len(), 128);
        }
    }
    let gaps = admit(&plan).unwrap().missing;
    if gaps.is_empty() {
        let e = boot(
            &plan,
            1,
            exact_core::layout_seam::Constraints::new(640, 640),
            exact_core_plan::StyleColumn::Web,
        )
        .err();
        panic!("admitted depth 129; boot error {e:?}");
    }
    assert_eq!(gaps.get("layout.depth"), Some(&1));
}

#[path = "hello/scroll_overflow.rs"]
mod scroll_overflow;

#[test]
fn written_bit_belongs_to_the_winning_color_binding() {
    use exact_core::style_ir::StylePropId;
    let mut plan = compile("component App\n  view\n    text \"Color\" color=\"#224466\"\n");
    let index = plan
        .bindings
        .iter()
        .position(|b| b.kind == exact_plan::BindingKind::Style)
        .unwrap();
    for written in [false, true] {
        plan.bindings.to_mut()[index].written = written;
        let s = boot(
            &plan,
            1,
            Default::default(),
            exact_core_plan::StyleColumn::Web,
        )
        .unwrap();
        let style = s
            .core()
            .computed_style(s.reader().node_at(0).unwrap().id)
            .unwrap();
        assert_eq!(style.color, 0x224466ff);
        assert_eq!(style.written(StylePropId::COLOR), written);
    }
}

#[test]
fn a_dynamic_duplicate_style_requires_ordered_winners() {
    let mut p =
        compile("component App\n  state ink = \"#102030\"\n  view\n    text \"value\" color=ink\n");
    let node = p.node(exact_plan::NodesId(0));
    let mut bindings: Vec<_> = node.bindings.iter().map(|id| p.binding(id)).collect();
    let style = *bindings
        .iter()
        .find(|b| b.kind == exact_plan::BindingKind::Style && b.written)
        .unwrap();
    bindings.push(style);
    let start = p.bindings.len() as u32;
    p.nodes.to_mut()[0].bindings = exact_plan::BindingsRange {
        start,
        len: bindings.len() as u32,
    };
    p.bindings.to_mut().extend(bindings);
    let p = Plan::decode(&p.encode()).unwrap();
    assert_eq!(
        admit(&p)
            .unwrap()
            .missing
            .get("style-binding.duplicate-computed"),
        Some(&1)
    );
    assert!(
        boot(&p, 1, Default::default(), exact_core_plan::StyleColumn::Web)
            .err()
            .unwrap()
            .contains("duplicate-computed")
    );
}

#[test]
fn root_font_command_accepts_calculated_rem_lengths() {
    let source = r#"component App:
  action resize:
    setRootFontSize(20)
  view:
    view width="min(2rem, 100px)"
"#;
    let missing = |s: &str| admit(&compile(s)).unwrap().missing;
    assert!(missing(source).is_empty());
    exact_core_link::emit_native(&compile(source), false, false, true, true).unwrap();
    assert!(missing(&source.replace("2rem", "50vw")).is_empty());
    assert!(missing(&source.replace("  action resize:\n    setRootFontSize(20)\n", "")).is_empty());
}

#[test]
fn root_font_command_tracks_the_host_and_rejects_invalid_values() {
    use exact_core::layout_seam::Constraints;
    use exact_core::style_ir::BodyFont;
    use exact_plan::{ActionsId, Value};
    let p = compile(
        r#"component App:
  action pick(size: string):
    setRootFontSize(size)
  action fixed:
    setRootFontSize(22)
  view:
    text "Sample"
"#,
    );
    assert_eq!(admit(&p).unwrap().missing, Default::default());
    let space = Constraints::new(320 * 64, 640 * 64);
    let mut session = boot(&p, 1, space, exact_core_plan::StyleColumn::Web).unwrap();
    let roots = [session.reader().node_at(0).unwrap().id];
    let pick = ActionsId(0);
    session.action(pick, &[Value::str("135%")]).unwrap();
    assert_eq!(session.core().body_font().points(), 21.6);
    assert!(session.commands().is_empty());
    session.action(pick, &[Value::str("0%")]).unwrap();
    assert_eq!(session.core().body_font().points(), 21.6);
    assert!(session.commands().is_empty());
    assert!(session
        .journal()
        .last()
        .unwrap()
        .contains(r#"setRootFontSize("0%") refused"#));
    session.action(ActionsId(1), &[]).unwrap();
    session
        .resize_session(&roots, space, BodyFont::from_points(18.).unwrap())
        .unwrap();
    session.limits().outcome_records = session.core().outcomes().len();
    assert!(session
        .resize_session(&roots, space, BodyFont::from_points(19.).unwrap())
        .is_err());
    session.limits().outcome_records = usize::MAX;
    assert_eq!(session.core().body_font().points(), 22.);
    session.action(pick, &[Value::str("medium")]).unwrap();
    assert_eq!(session.core().body_font().points(), 18.);
    session
        .resize_session(&roots, space, BodyFont::from_points(19.).unwrap())
        .unwrap();
    assert_eq!(session.core().body_font().points(), 19.);

    let mut adapter = exact_core_link::boot_at_with_facts(
        &p,
        2,
        space,
        "/",
        0.,
        exact_core_plan::StyleColumn::Web,
        None,
    )
    .unwrap();
    adapter.action(pick, &[Value::str("135%")]).unwrap();
    adapter.action(pick, &[Value::str("0%")]).unwrap();
    assert_eq!(
        adapter.drain_commands(),
        [("setRootFontSize".into(), vec![Value::str("135%")])]
    );
}

#[test]
fn a_font_percentage_the_compiler_refuses_stays_a_wire_admission_gap() {
    let p = compile(
        r#"component App
  view
    text "relative" font-size="0.5em"
"#,
    );
    assert!(admit(&p).unwrap().missing.is_empty());
    let mut encoded = p.encode();
    let offsets: Vec<_> = encoded
        .windows(5)
        .enumerate()
        .filter_map(|(i, b)| (b == b"0.5em").then_some(i))
        .collect();
    assert_eq!(offsets.len(), 1);
    let index = offsets[0];
    encoded[index..index + 5].copy_from_slice(b"50.0%");
    let altered = Plan::decode(&encoded).unwrap();
    assert_eq!(
        admit(&altered)
            .unwrap()
            .missing
            .get("value.style.font_size"),
        Some(&1)
    );
}

#[cfg(exact_native)]
#[test]
fn review_duplicate_computed_placeholder_colours_are_refused() {
    let mut p = compile(
        r##"component App
  state active = true
  view
    column
      input aria-label="Name"
        ::placeholder
          color=(active ? "#102030" : "#403020")
      input aria-label="Second"
        ::placeholder
          color=(active ? "#ffeecc" : "#bbccdd")
"##,
    );
    assert!(admit(&p).unwrap().missing.is_empty());
    let field = p
        .nodes
        .iter()
        .position(|n| n.node_type == exact_kernel_style::NodeType::TextInput as u8)
        .unwrap();
    let node = p.node(exact_plan::NodesId(field as u32));
    let mut bindings: Vec<_> = node.bindings.iter().map(|id| p.binding(id)).collect();
    let colours: Vec<_> = p
        .bindings
        .iter()
        .filter(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_kernel_style::StyleId::PlaceholderColor as u16
        })
        .collect();
    assert_eq!(colours.len(), 2);
    assert_ne!(colours[0].expr.offset, colours[1].expr.offset);
    bindings.push(colours[1]);
    p.nodes.to_mut()[field].bindings = exact_plan::BindingsRange {
        start: p.bindings.len() as u32,
        len: bindings.len() as u32,
    };
    p.bindings.to_mut().extend(bindings);
    let duplicate = Plan::decode(&p.encode()).unwrap();
    assert_eq!(
        admit(&duplicate)
            .unwrap()
            .missing
            .get("style-binding.duplicate-computed"),
        Some(&1)
    );
}

#[test]
fn numeric_grid_lines_admit_literals_and_closed_choices() {
    use exact_kernel_style::StyleId;
    use exact_plan::{BindingKind, Value};
    let source = include_str!("fixtures/grid-lines.contract");
    let p = compile(source);
    let missing = admit(&p).unwrap().missing;
    assert!(missing.is_empty(), "{missing:?}");
    for (axis, id) in [("column", StyleId::GridColumn), ("row", StyleId::GridRow)] {
        let binding = p
            .bindings
            .iter()
            .find(|b| b.kind == BindingKind::Style && b.id == id as u16)
            .unwrap();
        let parse = |v| exact_core_link::parse_style(&p, &binding, &v);
        for n in [-10000., -2., -1., 1., 2., 10000.] {
            let text = parse(Value::str(&n.to_string())).unwrap();
            assert_eq!(parse(Value::Number(n)), Some(text), "{axis} {n}");
        }
        for n in [0., 1.5, -10001., 10001., f64::NAN, f64::INFINITY] {
            assert!(parse(Value::Number(n)).is_none(), "{axis} {n}");
        }
        for value in [r#"(right ? "rail" : "1")"#, "line"] {
            let invalid = format!(
                r#"component App:
  state right = false
  state line = 1
  action move:
    right = !right
    line = line + 1
  view:
    view display="grid":
      view grid-{axis}={value}
"#
            );
            let missing = admit(&compile(&invalid)).unwrap().missing;
            assert_eq!(
                missing.get("style-binding.computed"),
                Some(&1),
                "{axis} {value}: {missing:?}"
            );
        }
    }
}

#[path = "hello/eager_lists.rs"]
mod eager_lists;

#[path = "hello/grid_columns.rs"]
mod grid_columns;

#[test]
fn review_grid_track_limit_counts_axes_separately() {
    let limit = exact_core::layout_seam::GRID_TRACK_LIMIT;
    for (columns, children, refused) in [
        ("1fr 1fr", limit + 1, false),
        ("repeat(2, 1fr)", limit * 2, false),
        ("repeat(2, 1fr)", limit * 2 + 1, true),
        ("1fr", limit + 1, true),
    ] {
        let source = format!(
            "component App\n  view\n    view display=\"grid\" grid-template-columns=\"{columns}\"\n{}",
            "      view height=1\n".repeat(children)
        );
        let p = compile(&source);
        let missing = admit(&p).unwrap().missing;
        if refused {
            assert_eq!(
                missing.get("layout.grid-track-limit"),
                Some(&1),
                "{columns}, {children}: {missing:?}"
            );
        } else {
            assert!(missing.is_empty(), "{columns}, {children}: {missing:?}");
        }
    }
}

#[cfg(all(exact_native, exact_scene_admission))]
#[test]
fn styled_head_does_not_count_as_a_grid_child() {
    use exact_kernel_style::{NodeType, StyleId};
    use exact_plan::{BindingKind, BindingsRange};
    let limit = exact_core::layout_seam::GRID_TRACK_LIMIT;
    let source = format!(
        "component App\n  view\n    view display=\"grid\" grid-template-columns=\"1fr\"\n      head title=\"Grid\"\n      view display=\"block\" height=1\n{}",
        "      view height=1\n".repeat(limit - 1)
    );
    let mut plan = compile(&source);
    let head = plan
        .nodes
        .iter()
        .position(|n| n.node_type == NodeType::Head as u8)
        .unwrap();
    let block = plan
        .bindings
        .iter()
        .filter(|b| b.written && b.kind == BindingKind::Style && b.id == StyleId::Display as u16)
        .last()
        .unwrap();
    let mut bindings: Vec<_> = plan
        .nodes
        .get(head)
        .unwrap()
        .bindings
        .iter()
        .map(|id| plan.binding(id))
        .collect();
    bindings.push(block);
    plan.nodes.to_mut()[head].bindings = BindingsRange {
        start: plan.bindings.len() as u32,
        len: bindings.len() as u32,
    };
    plan.bindings.to_mut().extend(bindings);
    let plan = Plan::decode(&plan.encode()).unwrap();
    let missing = admit(&plan).unwrap().missing;
    assert!(missing.is_empty(), "{missing:?}");
}

#[test]
fn route_text_colour_has_two_closed_alternatives() {
    use exact_core_link::DYNAMIC;
    use exact_core_plan::{guard_calls, Links, StyleColumn, StyleUnit, GUARD_CALLS};

    const CLOSED: Links = Links {
        styles: Some(&StyleUnit {
            bind: Some(exact_core_plan::bind_guarded_style),
            ..*DYNAMIC.styles.unwrap()
        }),
        ..DYNAMIC
    };
    let source = r##"routes nav:
  tab home "/"
  tab cart "/cart"
  notfound

component App:
  view:
    text "Title" color=(top(nav).name == "home" ? "#111" : "#222")
"##;
    let missing = |plan: &Plan| {
        CLOSED
            .in_column(StyleColumn::Web)
            .admit_linked::<true, { CLOSED.selection() }>(plan)
            .unwrap()
            .missing
    };
    let plan = compile(source);
    assert_eq!(missing(&plan), Default::default());
    assert_eq!(guard_calls(&plan), GUARD_CALLS);
    for seed in [
        source.replace(r##""#222""##, "top(nav).name"),
        source.replace(
            r#"top(nav).name == "home""#,
            r#"top(nav).name.endsWith("e")"#,
        ),
    ] {
        let plan = compile(&seed);
        assert_eq!(guard_calls(&plan), 0, "{seed}");
        assert_eq!(
            missing(&plan).get("style-binding.computed"),
            Some(&1),
            "{seed}"
        );
    }
}

#[test]
fn computed_inherited_text_above_controls_is_admitted_and_stops_at_native_controls() {
    use exact_core::layout_seam::Constraints;
    use exact_core::style_ir::StylePropId;
    let source = r##"component App:
  state dark = false
  action flip:
    dark = !dark
  view:
    column color=(dark ? "#f8fafc" : "#0f172a") font-weight=(dark ? 700 : 400):
      text "Heading"
      button press=flip:
        text "Native"
      button press=flip appearance="none":
        text "Plain"
      input aria-label="Search"
"##;
    let p = compile(source);
    let missing = admit(&p).unwrap().missing;
    assert!(
        missing.is_empty(),
        "expected admission without control-inheritance refusal: {missing:?}"
    );
    let mut session = boot(
        &p,
        1,
        Constraints::new(320 * 64, 640 * 64),
        exact_core_plan::StyleColumn::Web,
    )
    .unwrap();
    let find_by_text = |r: exact_core::scene_delta::ReaderProjection, label: &str| {
        (0..r.len())
            .filter_map(|i| r.node_at(i))
            .find(|n| n.text == label)
            .unwrap()
            .layout
            .unwrap()
    };
    let last_layout = |r: exact_core::scene_delta::ReaderProjection| {
        r.node_at(r.len() - 1).unwrap().layout.unwrap()
    };
    // Initial light state: heading inherits #0f172a and weight 400; native button does NOT inherit authored color/weight; plain button does.
    let heading0 = find_by_text(session.reader(), "Heading");
    assert!(heading0.text.colour());
    assert_eq!(heading0.color, 0x0f17_2aff);
    assert_eq!(heading0.text.weight, 400);

    let native_btn_text0 = find_by_text(session.reader(), "Native");
    assert!(
        !native_btn_text0.text.colour(),
        "native button caption must not inherit ancestor color"
    );
    assert_eq!(
        native_btn_text0.text.weight, 0,
        "native button caption must not inherit ancestor weight"
    );

    let plain_btn_text0 = find_by_text(session.reader(), "Plain");
    assert!(
        plain_btn_text0.text.colour(),
        "appearance=none button inherits ancestor color"
    );
    assert_eq!(plain_btn_text0.color, 0x0f17_2aff);

    // Flip to dark mode at runtime: heading and plain button update to #f8fafc / 700, native button and native field stay unauthored.
    session.action(exact_plan::ActionsId(0), &[]).unwrap();
    let heading1 = find_by_text(session.reader(), "Heading");
    assert_eq!(heading1.color, 0xf8fa_fcff);
    assert_eq!(heading1.text.weight, 700);

    let native_btn_text1 = find_by_text(session.reader(), "Native");
    assert!(
        !native_btn_text1.text.colour(),
        "dynamic ancestor color must stop at native button"
    );
    assert_eq!(
        native_btn_text1.text.weight, 0,
        "dynamic ancestor weight must stop at native button"
    );

    let plain_btn_text1 = find_by_text(session.reader(), "Plain");
    assert_eq!(plain_btn_text1.color, 0xf8fa_fcff);

    // Native input is last mounted node; verify it neither inherits authored color nor weight.
    let field1 = last_layout(session.reader());
    assert!(
        !field1.text.colour(),
        "dynamic ancestor color must stop at native field"
    );
    assert_eq!(
        field1.text.weight, 0,
        "dynamic ancestor weight must stop at native field"
    );
    let _ = StylePropId::COLOR;
}

#[test]
fn centered_caption_requires_an_explicit_stable_alignment() {
    let source = r#"component App:
  state on = true
  view:
    view direction="rtl":
      button:
        text "Save" text-align="center"
"#;
    let aligned = r#" text-align="center""#;
    for candidate in [
        source.replace(aligned, ""),
        source.replace(aligned, r#" text-align="start""#),
        source.replace(aligned, r#" text-align=(on ? "center" : "start")"#),
        format!("{source}        text \"Later\"\n"),
        format!("{source}        if on:\n          text \"Later\"\n"),
    ] {
        let gaps = admit(&compile(&candidate)).unwrap().missing;
        assert_eq!(
            gaps.get("layout.button-text-direction"),
            Some(&1),
            "{candidate}: {gaps:?}"
        );
    }
    let plan = compile(source);
    let mut implied = plan.clone();
    let alignment = implied
        .bindings
        .to_mut()
        .iter_mut()
        .find(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == exact_schema::StyleId::TextAlign as u16
                && b.written
        })
        .unwrap();
    alignment.written = false;
    assert_eq!(
        admit(&implied)
            .unwrap()
            .missing
            .get("layout.button-text-direction"),
        Some(&1)
    );
    let admission = admit(&plan).unwrap();
    assert_eq!(admission.missing, Default::default());
    assert_eq!(admission.used.get("layout.button-text-direction"), Some(&1));
}

#[test]
fn centered_caption_uses_the_last_alignment() {
    use exact_plan::{BindingKind, BindingsRange, NodesId};
    use exact_schema::StyleId;

    // The compiler folds repeated styles. Give the wire plan both declarations.
    let mut plan = compile(
        r#"component App:
  view:
    view direction="rtl" text-align="start":
      button:
        text "Save" text-align="center"
"#,
    );
    let start = plan
        .node(NodesId(0))
        .bindings
        .iter()
        .map(|id| plan.binding(id))
        .find(|b| b.kind == BindingKind::Style && b.id == StyleId::TextAlign as u16)
        .unwrap();
    let caption = plan.node(NodesId(2));
    let mut bindings = vec![start];
    bindings.extend(caption.bindings.iter().map(|id| plan.binding(id)));
    let at = plan.bindings.len();
    plan.nodes.to_mut()[2].bindings = BindingsRange {
        start: at as u32,
        len: bindings.len() as u32,
    };
    plan.bindings.to_mut().extend(bindings);
    let missing = |p: &Plan| admit(&Plan::decode(&p.encode()).unwrap()).unwrap().missing;
    assert!(missing(&plan).is_empty());
    plan.bindings.to_mut()[at..].rotate_left(1);
    assert_eq!(missing(&plan).get("layout.button-text-direction"), Some(&1));
}

#[test]
fn computed_direction_above_control_still_refuses_control_inheritance() {
    let source = r##"component App:
  state rtl = false
  action flip:
    rtl = !rtl
  view:
    column direction=(rtl ? "rtl" : "ltr"):
      button press=flip:
        text "Go"
"##;
    let p = compile(source);
    assert_eq!(
        admit(&p)
            .unwrap()
            .missing
            .get("style-binding.control-inheritance"),
        Some(&1)
    );
}

#[path = "hello/descriptions.rs"]
mod descriptions;
#[path = "hello/selection.rs"]
mod selection;
