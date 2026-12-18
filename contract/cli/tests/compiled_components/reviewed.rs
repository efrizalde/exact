//! Programs on which a shared body once differed from inline expansion: each must compile
//! identically, or be refused identically, on both paths (LLP 1191 S4a). Their `test`
//! blocks are replayed step by step.

pub const PROGRAMS: &[(&str, &str)] = &[
    (
        "display-uses-follow-taps",
        r#"component App:
  state on = false
  action flip:
    on = !on
  view:
    column:
      button "flip" press=flip testId="flip"
      Badge(label="a", disabled=on)
      Badge(label="b", disabled=!on)
component Badge:
  props:
    label: string
    disabled: bool
  derive caption = disabled ? `${label} (off)` : label
  view:
    row gap=4:
      if label == "a":
        text caption testId="a"
      else:
        text caption testId="b"
      if disabled:
        text "off"
test "flip":
  tap "flip"
  expect text "a" == "a (off)"
  tap "flip"
  tap "flip"
"#,
    ),
    (
        "class-choice-beside-compiled-uses",
        r#"style A:
  gap=3
style B:
  gap=4
component App:
  state flag = true
  derive wide = flag
  action flip:
    flag = !flag
  view:
    column class=(wide ? A : B):
      button "flip" press=flip testId="flip"
      Badge(label="a")
      Badge(label="b")
component Badge:
  props:
    label: string
  view:
    text label class=(label == "a" ? A : B)
test "flip":
  tap "flip"
  tap "flip"
"#,
    ),
    (
        "display-uses-follow-typing",
        r#"component App
  state name = "x"
  action rename(v: string)
    name = v
  view
    column
      Label(text=name)
      Label(text=`${name}!`)
      input value=name change=rename testId="name" aria-label="Name"
component Label
  props
    text: string
  view
    text text
test "typing reaches both uses"
  type "name" "yo"
"#,
    ),
    (
        "stateful-uses-reload",
        r#"component App
  view
    column
      Counter(tag="a")
      Counter(tag="b")
component Counter
  props
    tag: string
  state n = 0
  action bump
    n = n + 1
  view
    button press=bump testId=tag
      text `${tag}:${n}`
test "reload keeps the second counter"
  tap "b"
  reload
  tap "a"
"#,
    ),
    (
        "scroll-root-under-row",
        r#"component App
  view
    row height=100
      Pane()
      Pane()
component Pane
  view
    scroll
      text "body"
"#,
    ),
    (
        "scroll-root-under-unbounded-row",
        r#"component App
  view
    row
      Pane()
      Pane()
component Pane
  view
    scroll
      text "body"
"#,
    ),
    (
        "unread-prop-on-press",
        r#"component App
  state n = -1
  view
    column
      Child(values=range(n), tag="a")
      Child(values=range(n), tag="b")
component Child
  props
    values: number[]
    tag: string
  state k = 0
  action inc
    k = k + 1
  view
    button press=inc testId=tag
      text `${k}`
test "press"
  tap "a"
"#,
    ),
    (
        "unreached-declaration-uses",
        r#"component App
  view
    text "Hello"
component Unused
  view
    column
      Badge(label="a")
      Badge(label="b")
component Badge
  props
    label: string
  view
    text label
"#,
    ),
    (
        "wrap-flow-under-column",
        r#"component App
  view
    column
      Floater()
      Floater()
component Floater
  view
    view wrap-flow="both" position="absolute"
      text "x"
"#,
    ),
    (
        "wrap-flow-through-a-class",
        r#"style Float
  wrap-flow="both"
  position="absolute"
component App
  view
    column
      Floater()
      Floater()
component Floater
  view
    view
      view class=Float
        text "x"
"#,
    ),
    (
        "menu-remove-root",
        r#"component App
  view
    column
      Bar()
      Bar()
component Bar
  view
    view -exact-menu-remove="close-all"
      text "x"
"#,
    ),
    (
        "context-target-sibling",
        r#"component App
  view
    column
      Card()
      Card()
component Card
  view
    view position="absolute"
      view
        text "a"
      view contextTarget="mark"
        text "b"
    view id="mark"
      text "c"
"#,
    ),
    (
        "native-button-under-popover-child",
        r#"component App
  view
    column
      column popover="auto" id="menu"
        view
          Item()
          Item()
component Item
  view
    button appearance="auto"
      text "x"
"#,
    ),
];

/// A component whose derives alias one another `links` deep, used twice.
pub fn alias_chain(links: usize) -> String {
    let mut s =
        String::from("component App\n  view\n    column\n      Chain(x=1)\n      Chain(x=2)\n");
    s.push_str("component Chain\n  props\n    x: number\n  derive d0 = x + 1\n");
    for i in 1..links {
        s.push_str(&format!("  derive d{i} = d{}\n", i - 1));
    }
    s.push_str(&format!("  view\n    text `${{d{}}}`\n", links - 1));
    s
}

mod checks {
    use super::super::*;
    use super::{alias_chain, PROGRAMS};

    fn program(name: &str) -> &'static str {
        PROGRAMS.iter().find(|(n, _)| *n == name).unwrap().1
    }

    #[test]
    fn an_unread_prop_keeps_a_stateful_button_shared() {
        let mut source = String::from("component App:\n  state n = -1\n  view:\n    column:\n");
        for i in 0..8 {
            source += &format!("      Counter(unused=range(n), tag=\"{i}\")\n");
        }
        source += r#"component Counter:
  props:
    unused: number[]
    tag: string
  state count = 0
  derive caption = `${tag}=${count}`
  action inc:
    count = count + 1
  view:
    button appearance="none" press=inc:
      text caption testId=tag
"#;
        let file = contract_syntax::parse(&source).unwrap();
        let checked = contract_types::check(&file, contract_lower::is_module_tag).unwrap();
        let analysis = contract_analyze::check(&checked).unwrap();
        let plan = contract_lower::lower(&checked, &analysis, None).unwrap();
        assert_eq!(plan.component_defs.len(), 1);
        assert!(checked.expanded.unexpanded.contains("Counter"));
        assert_eq!(plan.component_def_frames.len(), 1);
        assert_eq!(plan.component_uses.len(), 8);
        assert!(plan.component_uses.iter().all(|call| call.args.len == 1));

        let mut runner = boot(plan.redecode().unwrap()).unwrap();
        let buttons = pressable_views(&runner);
        runner.dispatch(buttons[0], Event::Press).unwrap();
        for (tag, expected) in [("0", "0=1"), ("1", "1=0")] {
            let view = find_by_test_id(&runner, tag).unwrap();
            let node = runner.kernel().node(view).unwrap();
            assert_eq!(node.props.str(PropId::Text), Some(expected));
        }

        let mistyped = source.replacen("range(n)", "false", 1);
        assert_eq!(contract::compile(&mistyped).unwrap_err().id, "type-prop");
    }

    #[test]
    fn lifted_actions_keep_each_callers_captured_types() {
        let source = r#"component App:
  state shown = ""
  action record(label: string):
    shown = label
  action count(value: number):
    shown = `count ${value}`
  action pair(value: number, label: string):
    shown = `${value} ${label}`
  view:
    column:
      Badge(label="a")
      Badge(label="b")
      Editor(key="pair", submit=pair(9, "items"))
      Editor(key="number", submit=count(7))
      Editor(key="word", submit=record("ready"))
      text shown testId="result"

component Badge(label: string):
  state times = 0
  action add():
    times = times + 1
  view:
    button `${label} ${times}` press=add

component Editor(key: string, submit: action()):
  state opened = false
  action save():
    opened = true
    submit()
  view:
    button "Save" testId=key press=save aria-pressed=opened
"#;
        let (compiled, inline) = accepted(source);
        assert_eq!(compiled.component_defs.len(), 1, "the badges share a body");
        for plan in [compiled, inline] {
            let mut runner = boot(plan.redecode().unwrap()).unwrap();
            for (id, expected) in [
                ("pair", "9 items"),
                ("word", "ready"),
                ("number", "count 7"),
            ] {
                let button = find_by_test_id(&runner, id).unwrap();
                runner.dispatch(button, Event::Press).unwrap();
                let result = find_by_test_id(&runner, "result").unwrap();
                let text = runner
                    .kernel()
                    .node(result)
                    .unwrap()
                    .props
                    .get(PropId::Text);
                assert!(
                    matches!(text, Some(PropValue::Str(s)) if s.as_str() == expected),
                    "{id}: {text:?}"
                );
            }
        }
    }

    #[test]
    fn a_queued_choice_compiles_under_its_own_declaration() {
        // The root's class choice is queued, then a body is lowered, then the choices
        // compile: each must see its own declaration's slots and props.
        let dir = std::env::temp_dir().join(format!("compiled-choice-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("app.contract");
        let src = program("class-choice-beside-compiled-uses");
        std::fs::write(&path, src.split("\ntest ").next().unwrap()).unwrap();
        let capture = contract_lower::CaptureSites::Selection;
        let (plan, map) = contract::SourceMap::compile_path_capturing(&path, capture).unwrap();
        assert_eq!(plan.component_defs.len(), 1, "Badge is compiled once");
        assert!(map.is_some());
        let (compiled, inline) = accepted(src);
        assert!(!compiled.component_defs.is_empty() && inline.component_defs.is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_use_inside_its_own_definition_is_refused_before_indexing() {
        let src = "component App\n  view\n    column\n      Pair(a=\"x\")\n      Pair(a=\"y\")\ncomponent Pair\n  props\n    a: string\n  view\n    text a\n";
        let (mut plan, _) = accepted(src);
        assert!(plan.redecode().is_ok());
        // Hand-built cycle: the first use moves into the definition it names.
        let def_arm = plan.component_defs[0].arm;
        plan.component_uses[0].parent = None;
        plan.component_uses[0].arm = Some(def_arm);
        let err = plan.redecode().expect_err("a cyclic use must be refused");
        let said = format!("{err:?}");
        assert!(
            said.contains("\"component_uses\"") && said.contains("\"arm\""),
            "{said}"
        );
    }

    #[test]
    fn a_deep_alias_chain_stays_inline_and_renders_on_both_paths() {
        let src = alias_chain(66);
        let (compiled, inline) = accepted(&src);
        let shared = !compiled.component_defs.is_empty();
        let (a, b) = (boot(compiled).unwrap(), boot(inline).unwrap());
        for (path, runner) in [("compiled", &a), ("inline", &b)] {
            let root = runner.kernel().node(runner.roots()[0]).unwrap();
            let view = root.children()[1];
            let text = runner.kernel().node(view).unwrap().props.get(PropId::Text);
            assert!(
                matches!(text, Some(PropValue::Str(s)) if s.as_str() == "3"),
                "{path}: {text:?}"
            );
        }
        assert!(!shared, "past the call depth: inline");
        // A short chain still compiles once.
        assert!(!accepted(&alias_chain(4)).0.component_defs.is_empty());
    }

    #[test]
    fn declarations_the_entry_never_reaches_select_no_component_runtime() {
        let (compiled, inline) = accepted(program("unreached-declaration-uses"));
        assert!(compiled.component_defs.is_empty());
        assert_eq!(compiled.encode(), inline.encode());
        let mut no_comp = exact_core_link::dynamic(exact_core_plan::StyleColumn::Web);
        no_comp.property_mask &=
            !(exact_core_plan::DECODE_COMPONENTS | exact_core_plan::COMPONENTS);
        assert!(no_comp.admit(&compiled).unwrap().missing.is_empty());
    }

    #[test]
    fn props_used_by_static_edit_targets_compile_once() {
        for body in [
            "      text label testId=label opacity=alpha",
            "      text label testId=id opacity=alpha",
            "      for item in [label] key=item\n        text item testId=item opacity=alpha",
        ] {
            let source = format!(
                "component App\n  view\n    column\n      Badge(label=\"a\", alpha=0.5)\n      Badge(label=\"b\", alpha=1)\ncomponent Badge\n  props\n    label: string\n    alpha: number\n  derive id = `badge-${{label}}`\n  view\n    column\n{body}\n"
            );
            let (default, warnings) = contract::compile_warned(&source);
            let plan = default.unwrap();
            assert_eq!(plan.component_defs.len(), 1, "{body}");
            assert_eq!(plan.component_uses.len(), 2, "{body}");
            assert!(
                warnings
                    .iter()
                    .all(|warning| warning.id != "lower-component-inline"),
                "{body}: {warnings:?}"
            );
            let inline = contract::compile_inline(&source).unwrap();
            compare(
                body,
                (Outcome::Accepted(plan), Outcome::Accepted(inline)),
                &[],
            )
            .unwrap();
        }
    }

    #[test]
    fn render_bounds_count_every_use_and_its_enclosing_rows() {
        use contract_lower::{termination_bounds, Bound, Site};
        let src = r#"component App
  derive xs = [1, 2, 3]
  view
    column
      for x in xs key=x
        column
          Badge(label="a")
          Badge(label="b")
      Badge(label="c")
component Badge
  props
    label: string
  view
    row
      text label
"#;
        let total = |plan: &Plan| {
            let mut sum = 0;
            for e in termination_bounds(plan) {
                if let (Site::RenderNode(n), Bound::AtMost(k)) = (e.site, e.instances) {
                    if plan.node(n).node_type == exact_kernel_style::NodeType::Text as u8 {
                        sum += k;
                    }
                }
            }
            sum
        };
        let (compiled, inline) = accepted(src);
        assert_eq!(compiled.component_uses.len(), 3);
        assert_eq!(total(&inline), 7);
        assert_eq!(total(&compiled), 7, "two uses in three rows, and one");
        let (compiled, _) = accepted(&fixture_source(400));
        assert!(termination_bounds(&compiled).iter().any(|e| {
            matches!(e.site, Site::RenderNode(n) if compiled.node(n).node_type == exact_kernel_style::NodeType::Text as u8)
                && e.instances == Bound::AtMost(400)
        }));
    }
}

#[test]
fn prop_test_ids_have_the_inline_driver_order_and_collisions() {
    use super::{accepted, boot};
    for second in ["b", "a"] {
        let source = format!(
            r#"component App
  view
    column
      Badge(id="a", label="first")
      Badge(id="{second}", label="second")
component Badge
  props
    id: string
    label: string
  view
    text label testId=id
"#
        );
        let (compiled, inline) = accepted(&source);
        assert_eq!(compiled.component_uses.len(), 2);
        for plan in [compiled, inline] {
            let runner = boot(plan).unwrap();
            let labels = |id| {
                runner
                    .kernel()
                    .find_by_test_id(id)
                    .into_iter()
                    .map(|key| {
                        let node = runner.kernel().node_by_key(key).unwrap();
                        node.props
                            .str(exact_kernel_style::PropId::Text)
                            .unwrap()
                            .to_string()
                    })
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                labels("a"),
                if second == "a" {
                    vec!["first", "second"]
                } else {
                    vec!["first"]
                }
            );
            assert_eq!(
                labels("b"),
                if second == "b" {
                    vec!["second"]
                } else {
                    vec![]
                }
            );
            let first = runner.kernel().find_first_by_test_id("a").unwrap();
            assert_eq!(
                runner
                    .kernel()
                    .node_by_key(first)
                    .unwrap()
                    .props
                    .str(exact_kernel_style::PropId::Text),
                Some("first")
            );
        }
    }
}

#[test]
fn prop_fed_literal_style_lowering_matches_inline() {
    for (property, first, second) in [
        ("padding", "4px 8px", "2px 6px"),
        ("content-visibility", "visible", "auto"),
    ] {
        let source = format!(
            "component App\n  view\n    column\n      Badge(id=\"a\", value={first:?})\n      Badge(id=\"b\", value={second:?})\ncomponent Badge\n  props\n    id: string\n    value: string\n  view\n    text id testId=id {property}=value\n"
        );
        let (compiled, inline) = super::accepted(&source);
        super::compare(
            property,
            (
                super::Outcome::Accepted(compiled),
                super::Outcome::Accepted(inline),
            ),
            &[],
        )
        .unwrap();
    }
}

#[test]
fn unread_arguments_select_no_formatting_or_binding_work() {
    use crate::exact_runner::{uses, Capability, Event};
    for count in [50, 400] {
        let mut source = String::from(
            r#"component App
  state counter = 1200
  action increment
    counter = counter + 1
  view
    column
      button "increase" testId="increase" press=increment
      text `${counter}` testId="counter"
"#,
        );
        for i in 0..count {
            source +=
                &format!("      Badge(id=\"{i}\", unused=formatNumber(counter, \"compact\"))\n");
        }
        source += "component Badge\n  props\n    id: string\n    unused: string\n  derive dead = unused\n  view\n    text id testId=id\n";
        let (compiled, inline) = super::accepted(&source);
        assert_eq!(compiled.component_uses.len(), count);
        assert!(compiled
            .component_uses
            .iter()
            .all(|call| call.args.len == 1));
        assert_eq!(compiled.component_defs[0].props.len, 1);
        assert!(!uses(&inline).has(Capability::Format));
        assert!(!uses(&compiled).has(Capability::Format));
        let run_press = |plan: exact_plan::Plan| {
            let mut runner = super::boot(plan.redecode().unwrap()).unwrap();
            let button = super::find_by_test_id(&runner, "increase").unwrap();
            runner.dispatch(button, Event::Press).unwrap();
            assert_eq!(
                runner.slot("counter"),
                Some(&exact_plan::Value::Number(1201.0))
            );
        };
        run_press(inline);
        run_press(compiled);
    }
}

#[path = "generated_styles.rs"]
mod generated_styles;

#[test]
fn shared_body_readers_follow_the_arguments_of_each_use() {
    use contract::resolved_use::UseViews;
    use exact_plan::BindingKind;

    let source = r#"component App
  view
    column
      Badge(id="a", label="First")
      Badge(id="b", label="Second")
component Badge
  props
    id: string
    label: string
  derive caption = label + "!"
  view
    text caption testId=id
"#;
    let (super::Outcome::Accepted(plan), _) = super::compile_both_source(source).unwrap() else {
        panic!("the shared declaration compiles");
    };
    assert_eq!(plan.component_defs.len(), 1);
    assert_eq!(plan.component_uses.len(), 2);
    let read = |plan: &exact_plan::Plan| {
        let views = UseViews::new(plan);
        views
            .nodes()
            .filter_map(|node| {
                let id = node.test_id()?;
                let body = node.bindings().find(|b| {
                    b.kind == BindingKind::Prop && b.id == exact_kernel_style::PropId::Text as u16
                })?;
                let text = node.literal_value(body.expr)?;
                Some((node.node, node.use_id, id, text.as_str()?.to_owned()))
            })
            .collect::<Vec<_>>()
    };
    let expected = [(0, "a", "First!"), (1, "b", "Second!")];
    let correct = |plan: &exact_plan::Plan| {
        let actual = read(plan);
        actual.len() == expected.len()
            && actual[0].0 == actual[1].0
            && actual.iter().zip(expected).all(
                |((_, use_id, id, text), (ordinal, want_id, want_text))| {
                    *use_id == Some(exact_plan::ComponentUsesId(ordinal))
                        && id == want_id
                        && text == want_text
                },
            )
    };
    assert!(correct(&plan), "{:?}", read(&plan));
    let mut seeded = plan.clone();
    seeded.component_uses[1].args = seeded.component_uses[0].args;
    let wrong = read(&seeded);
    assert_eq!((&wrong[1].2[..], &wrong[1].3[..]), ("a", "First!"));
    assert!(
        !correct(&seeded),
        "the second use read the first caller's arguments: {wrong:?}"
    );
}

#[test]
fn prop_fed_literal_attributes_match_inline() {
    for (name, ty, value, body, refusal) in [
        (
            "hover",
            "number",
            "0.5",
            "text id testId=id\n      :hover\n        opacity=value",
            None,
        ),
        (
            "loading",
            "string",
            r#""lazy""#,
            "column\n      image \"/sample.png\" loading=value testId=id",
            None,
        ),
        (
            "intersect-margin",
            "string",
            r#""20px""#,
            "text id testId=id intersect-margin=value",
            None,
        ),
        (
            "glassGroup",
            "number",
            "4",
            "column glassGroup=value testId=id",
            None,
        ),
        (
            "negative glassGroup",
            "number",
            "-2",
            "column glassGroup=value testId=id",
            Some("lower-attr-value"),
        ),
        (
            "image src",
            "string",
            r#""symbol:gear""#,
            "column\n      image value testId=id",
            None,
        ),
        (
            "backgroundMaterial",
            "string",
            r#""nope""#,
            "column testId=id backgroundMaterial=value",
            Some("lower-attr-value"),
        ),
        (
            "markup",
            "string",
            r#""nope""#,
            "text id testId=id markup=value",
            Some("lower-attr-value"),
        ),
    ] {
        let source = format!("component App\n  view\n    column\n      Badge(id=\"a\", value={value})\n      Badge(id=\"b\", value={value})\ncomponent Badge\n  props\n    id: string\n    value: {ty}\n  view\n    {body}\n");
        let pair = super::compile_both_source(&source).unwrap();
        match (&pair.0, &pair.1, refusal) {
            (super::Outcome::Accepted(compiled), super::Outcome::Accepted(_), None) => {
                assert!(compiled.component_uses.is_empty(), "{name}");
                if name == "image src" {
                    let runner = super::boot(compiled.redecode().unwrap()).unwrap();
                    for id in ["a", "b"] {
                        let node = runner
                            .kernel()
                            .node(super::find_by_test_id(&runner, id).unwrap())
                            .unwrap();
                        assert_eq!(
                            node.props.str(exact_kernel_style::PropId::ImageSource),
                            Some("symbol:settings")
                        );
                    }
                }
            }
            (super::Outcome::Refused(a), super::Outcome::Refused(b), Some(id)) => {
                assert_eq!((*a, *b), (id, id), "{name}");
            }
            _ => panic!("{name} has unexpected admission"),
        }
        super::compare(name, pair, &[]).unwrap();
    }
}

#[test]
fn a_class_name_is_not_a_read_of_the_same_named_prop() {
    let (plan, inline) = super::accepted(
        r#"style unused
  opacity=0.5
component App
  state counter = 1200
  view
    column
      Badge(id="a", unused=formatNumber(counter, "compact"))
      Badge(id="b", unused=formatNumber(counter, "compact"))
component Badge
  props
    unused: string
    id: string
  view
    text id testId=id class=unused
"#,
    );
    assert_eq!(plan.component_defs.len(), 1);
    assert_eq!(
        plan.component_def(exact_plan::ComponentDefsId(0)).props.len,
        1
    );
    assert_eq!(plan.component_uses.len(), 2);
    assert!(plan.component_uses.iter().all(|call| call.args.len == 1));
    assert!(!crate::exact_runner::uses(&plan).has(crate::exact_runner::Capability::Format));
    super::compare(
        "class syntax",
        (
            super::Outcome::Accepted(plan),
            super::Outcome::Accepted(inline),
        ),
        &[],
    )
    .unwrap();
}

#[test]
fn shared_admission_preserves_atom_lists() {
    let source = r#"atom mention prefix="@"
component App
  view
    column
      Badge(id="a", kinds="mention")
      Badge(id="b", kinds="mention")
component Badge
  props
    id: string
    kinds: string
  view
    text "@a" testId=id markup="markdown" atoms=kinds
"#;
    let (plan, inline) = super::accepted(source);
    assert!(plan.component_uses.is_empty());
    let runner = super::boot(plan.redecode().unwrap()).unwrap();
    for id in ["a", "b"] {
        let node = runner
            .kernel()
            .node(super::find_by_test_id(&runner, id).unwrap())
            .unwrap();
        assert!(node.props.get(exact_kernel_style::PropId::Atoms).is_some());
    }
    super::compare(
        "atom lists",
        (
            super::Outcome::Accepted(plan),
            super::Outcome::Accepted(inline),
        ),
        &[],
    )
    .unwrap();
}

#[test]
fn shared_admission_checks_style_values_behind_derive_aliases() {
    let source = r#"component App
  view
    column
      Badge(shade="red")
      Badge(shade="not-a-color")
component Badge
  props
    shade: string
  derive ink = shade
  derive painted = ink
  view
    text "Badge" color=painted
"#;
    let (compiled, inline) = super::compile_both_source(source).unwrap();
    let super::Outcome::Refused(id) = inline else {
        panic!("inline must refuse the invalid color");
    };
    assert!(matches!(compiled, super::Outcome::Refused(actual) if actual == id));
}

#[test]
fn shared_admission_checks_the_substituted_color_scheme_condition() {
    let scheme = r##"type M = {
  prefersColorScheme: string,
}
component App:
  resource m = exactViewport() as shape M
  view:
    column:
      Badge(dark=(m.prefersColorScheme == "dark"))
      Badge(dark=false)
component Badge:
  props:
    dark: bool
  view:
    text "Badge" color=(dark ? "#ffffff" : "#000000")
"##;
    assert!(matches!(
        super::compile_both_source(scheme).unwrap(),
        (
            super::Outcome::Refused("lower-scheme-color"),
            super::Outcome::Refused("lower-scheme-color")
        )
    ));
}

#[test]
fn shared_admission_checks_a_scheme_chosen_shorthand_colour() {
    let scheme = r##"type M = {
  prefersColorScheme: string,
}
component App:
  resource m = exactViewport() as shape M
  view:
    column:
      Badge(dark=(m.prefersColorScheme == "dark"))
      Badge(dark=false)
component Badge:
  props:
    dark: bool
  view:
    text "Badge" border=(dark ? "1px solid #000" : "1px solid #fff")
"##;
    assert!(matches!(
        super::compile_both_source(scheme).unwrap(),
        (
            super::Outcome::Refused("lower-scheme-color"),
            super::Outcome::Refused("lower-scheme-color")
        )
    ));
    // The same shorthand chosen by an ordinary condition stays compiled once.
    let (plan, inline) =
        super::accepted(&scheme.replace("m.prefersColorScheme == \"dark\"", "true"));
    assert_eq!(plan.component_defs.len(), 1);
    super::compare(
        "ordinary shorthand",
        (
            super::Outcome::Accepted(plan),
            super::Outcome::Accepted(inline),
        ),
        &[],
    )
    .unwrap();
}

#[test]
fn an_unread_derive_does_not_link_the_argument_it_reads() {
    let (plan, inline) = super::accepted(
        r#"component App
  state counter = 1200
  view
    column
      Badge(id="a", unused=formatNumber(counter, "compact"))
      Badge(id="b", unused=formatNumber(counter, "compact"))
component Badge
  props
    unused: string
    id: string
  derive dead = unused
  derive caption = id
  view
    text caption testId=id
"#,
    );
    assert_eq!(plan.component_defs.len(), 1);
    assert_eq!(plan.component_uses.len(), 2);
    assert!(plan.component_uses.iter().all(|call| call.args.len == 1));
    assert!(!plan.derives.iter().any(|row| plan.str(row.name) == "dead"));
    assert!(!crate::exact_runner::uses(&plan).has(crate::exact_runner::Capability::Format));
    super::compare(
        "unread derive",
        (
            super::Outcome::Accepted(plan),
            super::Outcome::Accepted(inline),
        ),
        &[],
    )
    .unwrap();
}

#[test]
fn shared_admission_checks_constant_style_derives() {
    for (row, value) in [("margin-top", "nope"), ("color", "not-a-color")] {
        let source = format!(
            "component App\n  view\n    column\n      Badge()\n      Badge()\n\
             component Badge\n  derive styled = {value:?}\n  view\n    text \"Badge\" {row}=styled\n"
        );
        assert!(
            matches!(
                super::compile_both_source(&source).unwrap(),
                (
                    super::Outcome::Refused("lower-attr-value"),
                    super::Outcome::Refused("lower-attr-value")
                )
            ),
            "{row}"
        );
    }
}

#[test]
fn shared_admission_checks_the_weights_available_in_bundled_faces() {
    struct Fixture(std::path::PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let path = std::env::temp_dir().join(format!("exact-font-admission-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let dir = Fixture(path);
    let entry = dir.0.join("app.contract");
    std::fs::create_dir(dir.0.join("assets")).unwrap();
    std::fs::copy(
        super::repo_root().join("layout/corpus/data/flow-square.ttf"),
        dir.0.join("assets/fixture.ttf"),
    )
    .unwrap();
    std::fs::write(
        &entry,
        r#"font "Bundled"
  400 = "assets/fixture.ttf"
component App
  view
    column
      Badge(weight=400)
      Badge(weight=700)
component Badge
  props
    weight: number
  view
    text "Badge" font-family="Bundled" font-weight=weight
"#,
    )
    .unwrap();
    assert!(matches!(
        super::compile_both_path(&entry).unwrap(),
        (
            super::Outcome::Refused("lower-font-face"),
            super::Outcome::Refused("lower-font-face")
        )
    ));

    let source = std::fs::read_to_string(&entry).unwrap();
    std::fs::write(
        &entry,
        source.replace("font-family=\"Bundled\"", "font-family=\"serif\""),
    )
    .unwrap();
    let (super::Outcome::Accepted(shared), super::Outcome::Accepted(inline)) =
        super::compile_both_path(&entry).unwrap()
    else {
        panic!("the unrelated bundled declaration does not restrict serif's weights");
    };
    assert_eq!(shared.component_defs.len(), 1);
    assert_eq!(shared.component_uses.len(), 2);
    super::compare(
        "unrelated bundled family",
        (
            super::Outcome::Accepted(shared),
            super::Outcome::Accepted(inline),
        ),
        &[],
    )
    .unwrap();

    std::fs::write(
        &entry,
        source.replace("font-family=\"Bundled\"", "font-family=\"appFace\""),
    )
    .unwrap();
    let design = dir.0.join("app.forma");
    std::fs::write(&design, "forma app\n\ntheme\n  appFace: family = serif\n").unwrap();
    let (super::Outcome::Accepted(shared), super::Outcome::Accepted(inline)) =
        super::compile_both_path(&entry).unwrap()
    else {
        panic!("a family token resolving to serif accepts both weights");
    };
    assert_eq!(shared.component_defs.len(), 1);
    assert_eq!(shared.component_uses.len(), 2);
    super::compare(
        "unrelated bundled family beside a token",
        (
            super::Outcome::Accepted(shared),
            super::Outcome::Accepted(inline),
        ),
        &[],
    )
    .unwrap();

    std::fs::write(
        &design,
        "forma app\n\ntheme\n  appFace: family = \"Bundled\"\n",
    )
    .unwrap();
    assert!(matches!(
        super::compile_both_path(&entry).unwrap(),
        (
            super::Outcome::Refused("lower-font-face"),
            super::Outcome::Refused("lower-font-face")
        )
    ));
}

#[test]
fn widget_paragraph_check_omits_callers_for_repeated_uses() {
    struct Fixture(std::path::PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let path = std::env::temp_dir().join(format!("exact-widget-callers-{}", std::process::id()));
    std::fs::create_dir(&path).unwrap();
    let app = Fixture(path);
    for count in [50, 400] {
        let entry = app.0.join("app.contract");
        let mut source = String::from(
            r#"type Props = {
  label: string,
}
component App:
  view:
    text "Main"
component Widget:
  props:
    label: string
  view:
    column
"#,
        );
        for id in 0..count {
            source += &format!("      Badge(id=\"badge-{id}\", label=label)\n");
        }
        source += "component Badge\n  props\n    id: string\n    label: string\n  view\n    text label testId=id\n";
        std::fs::write(&entry, source).unwrap();
        std::fs::write(app.0.join("app.json"),
            r#"{"app":{"id":"example.widget","name":"Badges"},"widgets":[{"kind":"badges","title":"Badges","description":"Badges","component":"Widget","props":"Props","refresh":"read","families":["systemSmall"],"preview":{"label":"Badge"}}]}"#
        ).unwrap();
        let start = std::time::Instant::now();
        let (plan, _) = contract::compile_path_for_verification(&entry).unwrap();
        let manifest = contract::Manifest::read(&app.0).unwrap();
        let released = contract::snapshot::compile_entries(&app.0, &manifest).unwrap();
        assert_eq!(released["badges"].plan.component_uses.len(), count);
        let report = contract::check_app_termination(&plan, &app.0);
        assert!(report.refused.is_empty(), "{:?}", report.refused);
        assert!(report
            .entries
            .iter()
            .any(|entry| entry.kind == "widget" && entry.name == "badges"));
        println!(
            "Widget paragraph check: {count} uses, zero caller locations, {:?}",
            start.elapsed()
        );
    }
}

#[test]
fn caller_supplied_list_marker_is_admitted_inline() {
    let source = r#"component App
  view
    column
      Badge(id="a", marker="none")
      Badge(id="b", marker="none")
component Badge
  props
    id: string
    marker: string
  view
    view testId=id list-style-type=marker
"#;
    let (shared, inline) = super::compile_both_source(source).unwrap();
    assert!(matches!(&shared, super::Outcome::Accepted(plan) if plan.component_uses.is_empty()));
    assert!(matches!(&inline, super::Outcome::Accepted(_)));
    super::compare("caller-supplied list marker", (shared, inline), &[]).unwrap();
}

#[test]
fn a_body_using_a_child_outside_its_retained_context_falls_back_selectively() {
    let src = r#"component App:
  view:
    column:
      BoxBadge(value="First")
      BoxBadge(value="Second")
      column popover="manual":
        Badge(value="tip")
        Badge(value="help")
component BoxBadge:
  props:
    value: string
  view:
    button:
      Badge(value=value)
component Badge:
  props:
    value: string
  view:
    text value
"#;
    let inline = contract::compile_inline(src).unwrap();
    let framed = contract::compile_at_tier(src, contract::ComponentTier::Frames).unwrap();
    let defs: Vec<&str> = framed
        .component_defs
        .iter()
        .map(|d| framed.str(d.name))
        .collect();
    assert_eq!(
        defs,
        vec!["Badge$pop"],
        "only the unsupported nested parent BoxBadge should fall back while Badge$pop stays compiled"
    );
    assert_eq!(framed.component_uses.len(), 2);
    super::compare(
        "selective nested-parent fallback",
        (
            super::Outcome::Accepted(framed),
            super::Outcome::Accepted(inline),
        ),
        &[],
    )
    .unwrap();
}
