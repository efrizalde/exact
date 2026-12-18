//! LLP 1017 P4a/P4b: `provide`/`inject` and `slot`/`children`, proven on
//! the kernel after boot; `provide` is a component section (LLP
//! 1035.005.000 D9).

use crate::exact_runner::Kernel;
use crate::exact_runner::{DataError, DataSource, Runner};
use exact_kernel_style::{Color, PropValue};
use exact_plan::Value;
use std::path::Path;

#[derive(Default)]
struct NoData;

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

fn corpus(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../corpus")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn boot(name: &str) -> Runner<NoData> {
    let plan = contract::compile(&corpus(name)).unwrap();
    let plan = contract::bake(plan, NoData).unwrap();
    Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap()
}

#[test]
fn a_slot_takes_the_nodes_under_a_use_in_the_use_sites_scope() {
    let r = boot("slot.contract");
    let k = r.kernel();
    let body = k.find_by_test_id("body")[0];
    let body = k.node_by_key(body).unwrap();
    let text = body.props.iter().find_map(|(id, v)| match v {
        PropValue::Str(s) if id.name() == "text" => Some(s.to_string()),
        _ => None,
    });
    assert_eq!(text.as_deref(), Some("2 trains"));
    // The body sits inside the shell's content column, under its title.
    let content = k.find_by_test_id("content-Stations")[0];
    let content = k.node_by_key(content).unwrap();
    assert_eq!(content.children(), vec![body.id]);
    assert_eq!(k.find_by_test_id("title-Stations").len(), 1);
    // An empty fill is fine.
    let empty = k.find_by_test_id("content-Empty")[0];
    assert!(k.node_by_key(empty).unwrap().children().is_empty());
}

#[test]
fn a_provide_section_fills_an_inject_and_the_nearest_component_wins() {
    let r = boot("provide.contract");
    let k = r.kernel();
    let color_of = |id: &str| {
        let key = k.find_by_test_id(id)[0];
        k.node_by_key(key).unwrap().style.text_color
    };
    // LLP 1035.005.000 D9: a section covers its component's whole view, an
    // inner component's overrides an outer one's, and a slot's fill keeps
    // its caller's context.
    for (id, hex) in [
        ("label-outer", "#112233"),
        ("label-through", "#112233"),
        ("label-inner", "#ff0000"),
        ("label-framed", "#00ff00"),
        ("label-fill", "#ff0000"),
    ] {
        assert_eq!(color_of(id), Color::parse_hex(hex).unwrap().into(), "{id}");
    }
}

#[test]
fn a_forwarded_slot_fill_checks_its_injected_provider_type() {
    let source = "component App\n  provide\n    accent = 1\n  view\n    Shell()\n      Label()\ncomponent Shell\n  slot\n  view\n    Pass()\n      children\ncomponent Pass\n  slot\n  view\n    children\ncomponent Label\n  inject\n    accent: string\n  view\n    text accent.toString()\n";
    let error = contract::compile(source).unwrap_err();
    assert_eq!(error.id, "type-provide", "{error}");
}

#[test]
fn valid_first_slot_use_does_not_suppress_failing_forwarded_fill() {
    // LLP 1243.000 D2.8 W1: a valid first use of a `slot` wrapper must never
    // memoize away a `type-provide` failure inside a later use's forwarded fill.
    let source = "\
component App
  provide
    accent = 1
  view
    column
      Shell()
        text \"ok\"
      Shell()
        Label()
component Shell
  slot
  view
    Pass()
      children
component Pass
  slot
  view
    children
component Label
  inject
    accent: string
  view
    text accent
";
    let error = contract::compile(source).unwrap_err();
    assert_eq!(error.id, "type-provide", "{error}");
}

#[test]
fn nested_mixed_carrier_id_ternary_preserves_exact_coercion() {
    // LLP 1243.000 D2.7: inner ternary `(c2 ? numA : numB)` has type `Id<Item, number>`,
    // while outer ternary `(c1 ? (c2 ? numA : numB) : strId)` widens to `Id<Item, string>`.
    // Coercion (`ToString`) must land once at the outer `a` branch exit, matching direct inference.
    let source = "\
type Item = {
  id: Id<Item, number>,
}

component App
  state c1 = true
  state c2 = false
  state numA: Id<Item, number> = parseId<Item, number>(1)
  state numB: Id<Item, number> = parseId<Item, number>(2)
  state strId: Id<Item, string> = parseId<Item, string>(\"3\")
  derive chosen = c1 ? (c2 ? numA : numB) : strId
  view
    text formatId(chosen) testId=\"out\"
";
    let plan = contract::compile(source).unwrap();
    let derive_row = plan
        .derives
        .iter()
        .find(|d| plan.str(d.name) == "chosen")
        .expect("chosen derive");
    let to_strings = plan
        .code(derive_row.body)
        .windows(2)
        .filter(|w| {
            w[0] == exact_plan::Opcode::Call as u8 && w[1] == exact_plan::Stdlib::ToString as u8
        })
        .count();
    assert_eq!(
        to_strings, 1,
        "outer ternary must emit exactly one ToString coercion after the inner numeric ternary"
    );
    let r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let key = r.kernel().find_by_test_id("out")[0];
    let text = r
        .kernel()
        .node_by_key(key)
        .unwrap()
        .props
        .iter()
        .find_map(|(id, v)| match v {
            PropValue::Str(s) if id.name() == "text" => Some(s.to_string()),
            _ => None,
        });
    assert_eq!(text.as_deref(), Some("2"));
}

#[test]
fn the_nested_provide_form_and_a_twice_provided_name_are_refused() {
    let nested = "component App\n  view\n    column\n      provide accent = \"#fff\"\n        Label()\ncomponent Label\n  inject\n    accent: string\n  view\n    text accent\n";
    let error = contract::compile(nested).unwrap_err();
    assert_eq!(
        (error.id.as_str(), error.span.line, error.span.col),
        ("syntax-provide-in-view", 4, 7)
    );
    assert!(
        error
            .message
            .contains("write `provide` beside `props` and `inject`, with `accent = …`"),
        "{error}"
    );
    let twice =
        "component App\n  provide\n    accent = \"#fff\"\n    accent\n  view\n    text \"a\"\n";
    let error = contract::compile(twice).unwrap_err();
    assert_eq!(
        (error.id.as_str(), error.span.line, error.span.col),
        ("syntax-duplicate-declaration", 4, 5)
    );
}

#[test]
fn a_provided_value_may_be_state_and_follows_it() {
    let src = "component App\n  state ink = \"#112233\"\n  action paint\n    ink = \"#00ff00\"\n  provide\n    accent = ink\n  view\n    column testId=\"root\"\n      Label(text=\"x\")\ncomponent Label\n  props\n    text: string\n  inject\n    accent: string\n  view\n    text text color=accent testId=`label-${text}`\n";
    let plan = contract::compile(src).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    r.act("paint", vec![]).unwrap();
    let k = r.kernel();
    let key = k.find_by_test_id("label-x")[0];
    assert_eq!(
        k.node_by_key(key).unwrap().style.text_color,
        Color::parse_hex("#00ff00").unwrap().into()
    );
}

#[test]
fn view_binders_preserve_class_names() {
    let component = r##"style Card
  color="#ff0000"
style Other
  color="#0000ff"
component Child
  state Card = false
  view
    column
      for Card in [true, false] key=Card.toString()
        text Card.toString() class=Card testId=`direct-${Card}`
        text Card.toString() class=(Card ? Card : Other) testId=`yes-${Card}`
        text Card.toString() class=(Card ? Other : Card) testId=`no-${Card}`
"##;
    for prefix in ["", "component App\n  view\n    Child()\n"] {
        let r = Runner::boot(
            contract::compile(&format!("{prefix}{component}")).unwrap(),
            NoData,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        for (id, hex, text) in [
            ("direct-true", "#ff0000", "true"),
            ("direct-false", "#ff0000", "false"),
            ("yes-true", "#ff0000", "true"),
            ("yes-false", "#0000ff", "false"),
            ("no-true", "#0000ff", "true"),
            ("no-false", "#ff0000", "false"),
        ] {
            let k = r.kernel();
            let node = k.node_by_key(k.find_by_test_id(id)[0]).unwrap();
            assert_eq!(node.style.text_color, Color::parse_hex(hex).unwrap().into());
            assert_eq!(node.props.str(exact_kernel_style::PropId::Text), Some(text));
        }
    }
}

#[test]
fn view_binders_do_not_capture_provided_values() {
    let source = r#"component Provider:
  state item = "root"
  state index = 9
  state items = ["a", "b"]
  state option = some("bound")
  provide:
    current = item
    number = index
  action change:
    item = "next"
    index = 10
  view:
    column:
      Row(id="outside")
      for item, index in items key=item:
        Row(id=`${item}-${index}`)
      match option:
        some(item):
          Row(id=item)
        none:
          Row(id="none")
      button "Change" press=change testId="change"
component Row:
  props:
    id: string
  inject:
    current: string
    number: number
  view:
    text `${current}:${number}` testId=`row-${id}`
"#;
    for prefix in ["", "component App\n  view\n    Provider()\n"] {
        let mut r = Runner::boot(
            contract::compile(&format!("{prefix}{source}")).unwrap(),
            NoData,
            Kernel::with_monospace(),
            Default::default(),
            "/",
        )
        .unwrap();
        for expected in ["root:9", "next:10"] {
            let texts = ["row-outside", "row-a-0", "row-b-1", "row-bound"].map(|id| {
                let k = r.kernel();
                let key = k.find_by_test_id(id)[0];
                k.node_by_key(key)
                    .unwrap()
                    .props
                    .iter()
                    .find_map(|(p, v)| match v {
                        PropValue::Str(s) if p.name() == "text" => Some(s.to_string()),
                        _ => None,
                    })
                    .unwrap()
            });
            assert_eq!(texts, [expected; 4], "{prefix}");
            let key = r.kernel().find_by_test_id("change")[0];
            let id = r.kernel().node_by_key(key).unwrap().id;
            r.dispatch(id, crate::exact_runner::Event::Press).unwrap();
        }
    }
}

#[test]
fn a_misspelled_or_mistyped_prop_is_refused_where_it_is_written() {
    let source = |args: &str| {
        format!("type Todo = {{\n  title: string,\n}}\ncomponent App\n  resource todo = todo() as shape Todo\n  state count = 0\n  action pick\n    count = 1\n  view\n    Row({args})\ncomponent Row\n  props\n    todo: Todo\n    onPick: action\n  view\n    button press=onPick\n      text todo.title\n")
    };
    let error = contract::compile(&source("todo=todo, onPik=pick")).unwrap_err();
    assert_eq!(
        (error.id.as_str(), error.span.line, error.span.col),
        ("type-unknown-prop", 10, 20)
    );
    assert!(
        error.message.ends_with("; did you mean `onPick`?"),
        "{error}"
    );
    let error = contract::compile(&source("todo=\"hello\", onPick=pick")).unwrap_err();
    assert_eq!((error.id.as_str(), error.span.line), ("type-prop", 10));
    assert_eq!(error.message, "`todo` expects `Todo`, given `string`");
    contract::compile(&source("todo=todo, onPick=pick")).unwrap();
}

#[test]
fn a_declaration_continued_on_an_indented_line_is_told_to_join_it() {
    let src = "type Task = {\n  id: string,\n}\ncomponent App\n  resource tasks = loadTasks() as shape Task[]\n    else empty()\n  view\n    text \"a\"\n";
    let error = contract::compile(src).unwrap_err();
    assert_eq!(error.id, "syntax-expected-section");
    assert_eq!(
        error.message,
        "`else …` is indented under the line above, and a declaration is one line: join them (like `resource tasks = loadTasks() as shape Task[] else empty()`)"
    );
    // An over-indented section is not a continuation: the plain message stands.
    let src = "component App\n  state n = 0\n    view\n      text \"a\"\n";
    let error = contract::compile(src).unwrap_err();
    assert_eq!(error.message, "expected a section, found an indented block");
}

#[test]
fn failed_and_failure_name_mutations() {
    let src = "type Saved = {\n  ok: bool,\n}\ncomponent App:\n  mutation save as shape Saved\n  view:\n    text (match failure(save) { case some(f) => f.code, case none => failed(save) ? \"x\" : \"y\" })\n";
    contract::compile(src).unwrap();
}

#[test]
fn a_state_may_declare_its_type_and_a_derive_is_told_its_type_is_inferred() {
    let state = "type Task = {\n  id: string,\n}\ncomponent App:\n  state deleted: Task? = none\n  view:\n    text \"a\"\n";
    contract::compile(state).unwrap();
    let derive = "component App\n  derive n: number = 2\n  view\n    text \"a\"\n";
    let error = contract::compile(derive).unwrap_err();
    assert_eq!(
        error.message,
        "drop `: number`; a derive's type is its expression's"
    );
}

#[test]
fn an_html_label_names_the_text_and_the_field_name() {
    let src = "component App\n  view\n    label \"Name\"\n";
    let error = contract::compile(src).unwrap_err();
    assert!(
        error
            .message
            .contains("a label is `text` beside its field, and the field is named by `aria-label`"),
        "{error}"
    );
}

#[test]
fn a_view_when_and_a_state_as_name_the_contract_form() {
    let view_if = "component App\n  state on = false\n  view\n    column\n      when on\n        text \"a\"\n      else\n        text \"b\"\n";
    let error = contract::compile(view_if).unwrap_err();
    assert_eq!(
        (error.id.as_str(), error.message.as_str()),
        (
            "syntax-view-keyword",
            "a view chooses with `if`: write `if <condition>:`, and `elif` for `else when`"
        )
    );
    let state_as =
        "component App\n  state draft = none as option<string>\n  view\n    text \"a\"\n";
    let error = contract::compile(state_as).unwrap_err();
    assert_eq!(
        (error.id.as_str(), error.message.as_str()),
        ("syntax-expected-newline", "drop `as option<string>`; a state's type is inferred from its initializer and the writes to it (a `none` takes its type from a write such as `draft = some(…)`)")
    );
    let count_as = "component App\n  state n = 0 as number\n  view\n    text \"a\"\n";
    let error = contract::compile(count_as).unwrap_err();
    assert_eq!(
        error.message,
        "drop `as number`; a state's type is inferred from its initializer and the writes to it"
    );
    let derive_as = "component App\n  derive n = 2 as number\n  view\n    text \"a\"\n";
    let error = contract::compile(derive_as).unwrap_err();
    assert_eq!(
        error.message,
        "drop `as number`; a derive's type is inferred from its expression"
    );
}

#[test]
fn invalid_position_literals_name_the_value_and_the_fix() {
    for position in ["fixed", "fixd"] {
        let mut expected = format!(
            "`position=\"{position}\"` is not a valid `position`: expected one of \"relative\", \"absolute\", \"static\", \"sticky\""
        );
        if position == "fixed" {
            expected.push_str("; `fixed` is not a row (LLP 1001): pin a box to the viewport with `absolute`, directly inside a viewport-sized root that does not scroll (its content scrolls in a `scroll` beside it)");
        }
        for (tag, attrs) in [
            ("text \"toast\"", "bottom=0"),
            ("column", "top=0"),
            ("column", "top=0 opacity=0.5"),
            ("column", "top=0 transition=\"opacity 200ms\""),
            ("column", "top=0 overflow=\"hidden\""),
            ("column", "top=0 translate=\"1px 0\""),
            ("scroll", "top=0 height=100"),
        ] {
            let src = format!(
                "component App\n  view\n    column\n      {tag} position=\"{position}\" {attrs}\n"
            );
            let error = contract::compile(&src).unwrap_err();
            assert_eq!(error.id, "lower-attr-value", "{src}: {error}");
            assert_eq!(error.message, expected, "{src}: {error}");
        }
    }
}

#[test]
fn clearing_position_on_a_clipping_box_is_refused() {
    for position in ["", "unset", " UNSET "] {
        let src =
            format!("component App\n  view\n    box position=\"{position}\" overflow=\"hidden\"\n");
        let error = contract::compile(&src).unwrap_err();
        assert_eq!(error.id, "lower-attr-value", "{src}: {error}");
        assert!(error.message.contains("containing block"), "{src}: {error}");
        contract::compile(&src.replace(" overflow=\"hidden\"", "")).unwrap();
    }
}

#[test]
fn a_mutation_clause_out_of_order_names_the_order() {
    let src = "type Ack = {\n  ok: bool,\n}\ntype Card = {\n  id: string,\n}\n\ncomponent App\n  resource cards = board() as shape Card[]\n  mutation changed as shape Ack refreshes cards queue\n  view\n    text \"a\"\n";
    let error = contract::compile(src).unwrap_err();
    assert_eq!(error.id, "syntax-expected-newline", "{error}");
    assert!(
        error.message.starts_with("`queue` is out of place: a mutation's clauses go `as shape T`, then `queue` or `parallel`, then `refreshes a, b`, then `then action`"),
        "{error}"
    );
}

#[test]
fn a_runner_source_called_as_a_function_says_to_declare_it() {
    for (call, declared) in [
        ("exactTime().epochAtZero", "exactTime()"),
        ("exactSurface(\"world\").score", "exactSurface(\"world\")"),
    ] {
        let src =
            format!("component App\n  derive today = {call}\n  view\n    text `${{today}}`\n");
        let error = contract::compile(&src).unwrap_err();
        assert_eq!(error.id, "type-unknown-function", "{error}");
        assert!(
            error.message.ends_with(&format!("is a source the runner answers: declare `resource r = {declared} as shape S` in the root component, with a shape S of the fields you read, and read `r.field`")),
            "{error}"
        );
    }
}

#[test]
fn an_unsupported_logical_box_property_names_the_available_longhands() {
    for (attr, says) in [
        (
            "padding-block-start=8",
            "`padding-block-start` is not admitted: write `padding-top`",
        ),
        (
            "margin-inline-start=4",
            "`margin-inline-start` is not admitted: write `margin-left` in a left-to-right flow",
        ),
        (
            "inset-block=0",
            "`inset-block` is not admitted: write `inset-block-start` and `inset-block-end`",
        ),
        (
            "inset-inline=0",
            "`inset-inline` is not admitted: write `inset-inline-start` and `inset-inline-end`",
        ),
    ] {
        let src = format!("component App\n  view\n    column {attr}\n      text \"a\"\n");
        let error = contract::compile(&src).unwrap_err();
        assert_eq!(error.id, "lower-unknown-attr", "{error}");
        assert!(error.message.ends_with(says), "{error}");
    }
}

#[test]
fn a_maximum_of_none_and_a_pixel_text_compile() {
    // CSS's initial maximum (LLP 1102 §3.11) and `px` on a pixel row (§3.10).
    for src in [
        "component App\n  view\n    column max-height=\"none\"\n      text \"a\" font-size=\"14px\" letter-spacing=\"-0.5px\"\n",
        "component App\n  state narrow = false\n  view\n    column max-width=(narrow ? \"320px\" : \"none\")\n      text \"a\"\n",
    ] {
        contract::compile(src).unwrap_or_else(|e| panic!("{e}"));
    }
}

#[test]
fn an_expression_continued_on_an_indented_line_is_told_to_wrap_it() {
    let wrap = "an indented line that starts with an operator continues the line above";
    let derive = "component App\n  state done = false\n  derive label = done\n    ? \"Done\"\n    : \"Open\"\n  view\n    text label\n";
    let error = contract::compile(derive).unwrap_err();
    assert_eq!(error.id, "syntax-expected-section");
    assert!(error.message.starts_with(wrap), "{error}");
    let top = "fn label(done: bool) -> string = done\n  ? \"Done\"\n  : \"Open\"\ncomponent App\n  view\n    text label(true)\n";
    let error = contract::compile(top).unwrap_err();
    assert_eq!(error.id, "syntax-expected-declaration");
    assert!(error.message.starts_with(wrap), "{error}");
    // The form it names compiles.
    contract::compile("component App\n  state done = false\n  derive label = (done\n    ? \"Done\"\n    : \"Open\")\n  view\n    text label\n").unwrap();
}

#[test]
fn a_ternary_broken_before_its_colon_is_told_to_wrap_it() {
    let src = "component App\n  state done = false\n  state label = \"\"\n  action go\n    let next = done ? \"Done\"\n      : \"Open\"\n    label = next\n  view\n    text label press=go role=\"button\"\n";
    let error = contract::compile(src).unwrap_err();
    assert_eq!(error.id, "syntax-expected");
    assert!(
        error
            .message
            .starts_with("the ternary's `:` is on the next line"),
        "{error}"
    );
    // A missing `:` is not told it is on the next line.
    let missing = "component App\n  state done = false\n  state label = \"\"\n  action go\n    let next = done ? \"Done\"\n    label = next\n  view\n    text label press=go role=\"button\"\n";
    let error = contract::compile(missing).unwrap_err();
    assert!(!error.message.contains("next line"), "{error}");
    contract::compile("component App\n  state done = false\n  state label = \"\"\n  action go\n    let next = (done\n      ? \"Done\"\n      : \"Open\")\n    label = next\n  view\n    text label press=go role=\"button\"\n").unwrap();
}

#[test]
fn a_mistaken_section_word_names_the_section() {
    let src = "component App\n  view\n    Meter(pct=1)\ncomponent Meter\n  prop pct: number\n  view\n    text \"a\"\n";
    let error = contract::compile(src).unwrap_err();
    assert_eq!(
        (error.id.as_str(), error.message.as_str()),
        (
            "syntax-unknown-section",
            "unknown section `prop`: did you mean `props` (any component but the first in the file declares them)?"
        )
    );
}

#[test]
fn a_stray_else_and_a_body_on_the_next_line_say_where_they_go() {
    let deep = "component App\n  state on = false\n  view\n    column\n      if on\n        text \"a\"\n        else\n          text \"b\"\n";
    let error = contract::compile(deep).unwrap_err();
    assert!(
        error.message.ends_with(
            "an `else` sits at its `if`'s indentation, on the line after the `if`'s block"
        ),
        "{error}"
    );
    // A `fn`'s body may start on the next line (LLP 1116.017 D2); a derive's may not.
    let body = "fn label(done: bool) -> string =\n  done ? \"Done\" : \"Open\"\ncomponent App:\n  view:\n    text label(true)\n";
    contract::compile(body).unwrap();
    let derive = "component App\n  state done = false\n  derive label =\n    done ? \"Done\" : \"Open\"\n  view\n    text label\n";
    let error = contract::compile(derive).unwrap_err();
    assert!(
        error
            .message
            .starts_with("a derive's expression starts on its `=` line"),
        "{error}"
    );
    contract::compile("fn label(done: bool) -> string = (done\n  ? \"Done\"\n  : \"Open\")\ncomponent App:\n  view:\n    text label(true)\n").unwrap();
}

#[test]
fn flex_none_beside_another_error_is_not_refused() {
    let src = "component App\n  state done = false\n  state text = \"\"\n  action toggle(v: bool)\n    done = v\n  action commit\n    text = \"\"\n  view\n    column\n      input type=\"checkbox\" checked=done change=toggle aria-label=\"Done\" flex=\"none\"\n      textarea value=text change=commit aria-label=\"Text\"\n";
    let Err(errors) =
        contract::compile_path_source_all(std::path::Path::new("app.contract"), src, false)
    else {
        panic!("the arity error refuses this app")
    };
    assert!(
        errors.iter().all(|e| !e.message.contains("`flex")),
        "{errors:?}"
    );
    assert!(
        errors.iter().any(|e| e.id == "analyze-handler-arity"),
        "{errors:?}"
    );
}

#[test]
fn a_shape_named_like_a_built_in_says_so() {
    let error = contract::compile(
        "type Geometry = {\n  x: number,\n}\ncomponent App:\n  view:\n    text \"a\"\n",
    )
    .unwrap_err();
    assert_eq!(
        error.message,
        "`Geometry` is a shape the compiler declares; name the app's shape another way"
    );
    let error = contract::compile(
        "type A = {\n  x: number,\n}\ntype A = {\n  y: number,\n}\ncomponent App:\n  view:\n    text \"a\"\n",
    )
    .unwrap_err();
    assert_eq!(error.message, "shape `A` declared twice");
}

#[test]
fn enum_parameters_generate_literal_unions_and_refuse_unknown_members() {
    let src = r#"type Choice = {
  value: enum<"draft", "published">,
}
fn echo(value: enum<"draft", "published">) -> enum<"draft", "published"> = value
component App:
  resource choice = choice() as shape Choice else empty()
  action choose(value: enum<"draft", "published">):
    focus(value)
  action go:
    choose("draft")
  view:
    button "Choose" press=go
"#;
    let plan = contract::compile(src).unwrap();
    let declarations = contract::typescript(&plan).unwrap();
    assert!(
        declarations.contains("\"draft\" | \"published\""),
        "{declarations}"
    );
    for (good, bad) in [
        ("choose(\"draft\")", "choose(\"missing\")"),
        (
            "enum<\"draft\", \"published\">",
            "enum<\"draft\", \"draft\">",
        ),
    ] {
        assert!(contract::compile(&src.replace(good, bad)).is_err(), "{bad}");
    }
    contract::compile(&src.replace("button \"Choose\" press=go", "column\n      text choice.value\n      text (choice.value == \"draft\" ? choice.value.slice(0, 2) : choice.value + \"!\")\n      button \"Choose\" press=go")).unwrap();
    let style_error =
        contract::compile(&src.replace("button \"Choose\" press=go", "view opacity=choice.value"))
            .unwrap_err();
    assert_eq!(style_error.id, "lower-attr-type");
    let props = "component App\n  state value = \"draft\"\n  view\n    Child(value=VALUE)\ncomponent Child\n  props\n    value: enum<\"draft\", \"published\">\n  view\n    text value\n";
    contract::compile(&props.replace("VALUE", "\"draft\"")).unwrap();
    for value in ["\"missing\"", "value"] {
        assert!(contract::compile(&props.replace("VALUE", value)).is_err());
    }
    assert!(contract::compile(&src.replace(
        "= value\ncomponent",
        "= false ? value : \"missing\"\ncomponent"
    ))
    .is_err());
    let enum_ty = plan
        .types
        .iter()
        .position(|t| plan.str(t.name) == "enum")
        .unwrap();
    assert!(
        exact_plan::Value::str("published").conforms(&plan, exact_plan::TypesId(enum_ty as u32))
    );
    assert!(!exact_plan::Value::str("missing").conforms(&plan, exact_plan::TypesId(enum_ty as u32)));
}

#[test]
fn nested_enum_parameters_keep_membership_and_enum_keys_and_overrides_work() {
    let app = "component App\n  action pick(a: option<enum<\"a\", \"b\">>, b: enum<\"a\", \"b\">[])\n    focus(\"ok\")\n  action go\n    pick(some(\"a\"), [\"a\", \"b\"])\n  view\n    button \"Pick\" press=go\n";
    contract::compile(app).unwrap();
    for (good, bad) in [
        ("some(\"a\")", "some(\"bad\")"),
        ("[\"a\", \"b\"]", "[\"a\", \"bad\"]"),
    ] {
        assert!(contract::compile(&app.replace(good, bad)).is_err(), "{bad}");
    }
    let keyed = "type Choice = {\n  value: enum<\"a\", \"b\">,\n}\ncomponent App:\n  resource choices = choices() as shape Choice[] else empty()\n  resource choice = choice() as shape Choice else empty(value=\"b\")\n  view:\n    column:\n      text choice.value\n      for x in choices key=x.value:\n        text x.value testId=\"enum-row\"\n";
    let plan = contract::compile(keyed).unwrap();
    assert!(contract::compile(&keyed.replace("value=\"b\"", "value=\"bad\"")).is_err());
    struct Choices;
    impl DataSource for Choices {
        fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
            Ok(if source == "choices" {
                Value::list(vec![
                    Value::record(vec![Value::str("a")]),
                    Value::record(vec![Value::str("b")]),
                ])
            } else {
                Value::record(vec![Value::str("b")])
            })
        }
    }
    let baked = contract::bake(plan, Choices).unwrap();
    let runner = Runner::boot(
        baked,
        Choices,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(runner.kernel().find_by_test_id("enum-row").len(), 2);

    let wrapped = "type Choice = {\n  value: option<enum<\"a\", \"b\">>[],\n}\ncomponent App:\n  resource choice = choice() as shape Choice else empty(value=[some(\"b\"), none])\n  view:\n    text \"nested\"\n";
    contract::compile(wrapped).unwrap();
    assert!(contract::compile(&wrapped.replace("some(\"b\")", "some(\"bad\")")).is_err());
}

#[test]
fn enum_assignments_preserve_declared_membership() {
    for (ty, initial, good, bad) in [
        (
            r#"enum<"on", "off">"#,
            r#""on""#,
            r#""off""#,
            r#""sideways""#,
        ),
        (
            r#"option<enum<"on", "off">>"#,
            r#"some("on")"#,
            r#"some("off")"#,
            r#"some("sideways")"#,
        ),
        (
            r#"enum<"on", "off">[]"#,
            r#"["on"]"#,
            r#"["off"]"#,
            r#"["sideways"]"#,
        ),
    ] {
        let source = format!("component App\n  state mode: {ty} = {initial}\n  action go\n    mode = {good}\n  view\n    text \"x\"\n");
        let plan = contract::compile(&source).unwrap();
        assert!(plan.types.iter().any(|t| plan.str(t.name) == "enum"));
        assert_eq!(
            contract::compile(&source.replace(&format!("mode = {good}"), &format!("mode = {bad}")))
                .unwrap_err()
                .id,
            "type-assign"
        );
    }
    let mutation = "component App\n  mutation session as shape enum<\"on\", \"off\">\n  action go\n    session = some(\"on\")\n  view\n    text \"x\"\n";
    contract::compile(mutation).unwrap();
    let invalid =
        contract::compile(&mutation.replace("some(\"on\")", "some(\"sideways\")")).unwrap_err();
    assert_eq!(invalid.id, "type-assign");
    assert!(invalid.message.contains("sideways"));
    let unknown = "component App\n  state mode: enum<\"on\", \"off\"> = \"on\"\n  state other = \"off\"\n  action go\n    mode = other\n  view\n    text mode\n";
    assert_eq!(contract::compile(unknown).unwrap_err().id, "type-assign");
}

#[test]
fn enum_match_assignments_check_each_arms_scope() {
    let source = |declarations: &str, value: &str| {
        format!(
            "component App\n  state mode: enum<\"on\", \"off\"> = \"on\"\n{declarations}\n  action go\n    mode = {value}\n  view\n    text mode\n"
        )
    };
    for (declarations, value) in [
        (
            "  state opt = some(true)",
            r#"match opt { case some(x) => "on", case none => "off" }"#,
        ),
        (
            r#"  state opt: option<enum<"on", "off">> = some("on")"#,
            r#"match opt { case some(x) => x, case none => "off" }"#,
        ),
        (
            "  state x: enum<\"on\", \"off\"> = \"off\"\n  state opt = some(true)",
            r#"match opt { case some(x) => x ? "on" : "off", case none => x }"#,
        ),
        (
            "  state opt = some(true)",
            r#"match opt { case some(x) => match some(x) { case some(y) => y ? "on" : "off", case none => "off" }, case none => "off" }"#,
        ),
    ] {
        let plan = contract::compile(&source(declarations, value)).unwrap();
        let slot = plan
            .slots
            .iter()
            .find(|s| plan.str(s.name) == "mode")
            .unwrap();
        assert_eq!(plan.str(plan.types[slot.ty.0 as usize].name), "enum");
    }
    for value in [
        r#"match opt { case some(x) => "sideways", case none => "off" }"#,
        r#"match opt { case some(x) => "on", case none => "sideways" }"#,
    ] {
        let error = contract::compile(&source("  state opt = some(true)", value)).unwrap_err();
        assert_eq!(error.id, "type-assign");
        assert!(error.message.contains("sideways"));
    }
    for declarations in [
        "  state x: enum<\"on\", \"off\"> = \"off\"\n  state opt = some(\"sideways\")",
        "  state x = \"sideways\"\n  state opt: option<enum<\"on\", \"off\">> = some(\"on\")",
    ] {
        let error = contract::compile(&source(
            declarations,
            "match opt { case some(x) => x, case none => x }",
        ))
        .unwrap_err();
        assert_eq!(error.id, "type-assign");
    }
}

#[test]
fn enum_comparisons_check_literals_in_either_position() {
    let source = r#"fn testTool(tool: enum<"move", "pen", "text">, tools: enum<"move", "pen", "text">[], label: string) -> bool = EXPR
component App:
  view:
    text (testTool("pen", ["text"], "brush") ? "yes" : "no")
component Other:
  view:
    text "unused"
"#;
    for expr in [
        r#"tool == "text""#,
        r#""text" == tool"#,
        r#"tool != "text""#,
        r#""text" != tool"#,
        r#"tools.includes("text")"#,
        r#"some(tool) != some("text")"#,
        r#"some("text") == some(tool)"#,
        r#"tools == ["text"]"#,
        r#"[tool, "pen"] == ["text", "pen"]"#,
        r#"some(["text", "pen"]) != some([tool, "pen"])"#,
        r#"["text"] != tools"#,
        r#"[tool, "pen"].includes("text")"#,
        r#"["pen", tool].indexOf("text") >= 0"#,
        r#"tools.indexOf("text") >= 0"#,
        r#"["pen", "text"].includes(tool)"#,
        r#"[label, "text"].indexOf(tool) >= 0"#,
        r#"match some(tool) { case some(value) => value == "text", case none => false }"#,
    ] {
        contract::compile(&source.replace("EXPR", expr)).unwrap();
        let typo = expr.replace(r#""text""#, r#""txet""#);
        let invalid = source.replace("EXPR", &typo);
        let error = contract::compile(&invalid).unwrap_err();
        assert_eq!(error.id, "type-enum-comparison");
        assert_eq!(
            error.span.col,
            invalid.find(r#""txet""#).unwrap() as u32 + 1
        );
        assert!(
            error.message.contains(r#""txet" is not a declared member"#),
            "{expr}: {error}"
        );
        assert!(
            error.message.contains(r#"enum<"move", "pen", "text">"#),
            "{error}"
        );
        assert!(error.message.contains(r#"did you mean "text"?"#), "{error}");
    }
    for expr in [
        "label == tool",
        r#"tool == (label == "" ? "txet" : "text")"#,
        r#"tools.includes(label == "" ? "txet" : "text")"#,
        r#"tool == match some(label) { case some(v) => "txet", case none => "text" }"#,
        "some(tool) == some(label)",
        "tool != (label + label)",
        "tools.includes(label)",
        "[label].indexOf(tool) >= 0",
        r#"tool.includes("ex")"#,
        r#"tool.indexOf("ex") >= 0"#,
    ] {
        contract::compile(&source.replace("EXPR", expr)).unwrap();
    }
    let child = r#"component App:
  state tool: enum<"move", "pen"> = "move"
  view:
    Choice(tool=tool, label="brush", other=tool)
component Choice:
  props:
    tool: enum<"move", "pen">
    label: string
    other: string
  view:
    text (tool == label || other == "brush" || [label].includes(tool) ? "yes" : "no")
"#;
    contract::compile(child).unwrap();
    let typo = child.replace("tool == label", r#"tool == "pne""#);
    let error = contract::compile(&typo).unwrap_err();
    assert!(error.message.contains(r#"did you mean "pen"?"#), "{error}");
    let alias = child
        .replace(
            "  view:\n    text",
            "  derive alias = other\n  view:\n    text",
        )
        .replace("other ==", "alias ==");
    contract::compile(&alias).unwrap();

    let action = r#"component App
  state leaving: enum<"nowhere", "copy", "save"> = "nowhere"
  action leave
    if leaving == "cpoy"
      leaving = "save"
  view
    button "Leave" press=leave
component Other
  view
    text "unused"
"#;
    let error = contract::compile(action).unwrap_err();
    assert!(error.message.contains(r#"did you mean "copy"?"#), "{error}");
}

/// A literal searched for in a list of values of different enums is judged
/// against all their members together, whatever the items' order, and is
/// refused only when no item's enum declares it.
#[test]
fn includes_judges_a_literal_against_every_items_enum() {
    let source = |expr: &str, other: &str| {
        format!("component App\n  state a: enum<\"pen\"> = \"pen\"\n  state b: enum<\"move\"> = \"move\"\n  view\n    text ({expr} ? \"yes\" : \"no\")\n{other}")
    };
    for other in ["", "component Other\n  view\n    text \"unused\"\n"] {
        for expr in [
            r#"[a, b].includes("move")"#,
            r#"[b, a].includes("move")"#,
            r#"[a, b].includes("pen")"#,
            r#"[b, a].indexOf("pen") >= 0"#,
        ] {
            contract::compile(&source(expr, other)).unwrap_or_else(|e| panic!("{expr}: {e}"));
        }
        for (expr, typo, meant) in [
            (r#"[a, b].includes("mvoe")"#, r#""mvoe""#, "move"),
            (r#"[b, a].includes("mvoe")"#, r#""mvoe""#, "move"),
            (r#"[a, b].indexOf("pne") >= 0"#, r#""pne""#, "pen"),
        ] {
            let invalid = source(expr, other);
            let error = contract::compile(&invalid).unwrap_err();
            assert_eq!(error.id, "type-enum-comparison", "{expr}: {error}");
            let at = invalid.find(typo).unwrap();
            let line_start = invalid[..at].rfind('\n').map_or(0, |n| n + 1);
            assert_eq!(
                error.span.col as usize,
                at - line_start + 1,
                "{expr}: {error}"
            );
            assert!(
                error.message.contains(&format!("did you mean {meant:?}?")),
                "{expr}: {error}"
            );
        }
    }
}

/// An enum comparison outside every component body, in a route's guard or
/// an `assert` scenario's `expect`, is judged where it is written, in a file
/// of one component as in a file of several.
#[test]
fn guards_and_expectations_judge_enum_literals_as_written() {
    let guard = |value: &str| {
        format!("routes nav\n  home \"/\" Home\n    secret \"/secret\" Secret\n      when tool == \"{value}\" else redirect login\n  login \"/login\" Login\ncomponent App\n  state tool: enum<\"move\", \"pen\"> = \"pen\"\n  view\n    column\n      outlet\ncomponent Home\n  view\n    text \"Home\"\ncomponent Secret\n  view\n    text \"Secret\"\ncomponent Login\n  view\n    text \"Login\"\n")
    };
    contract::compile(&guard("pen")).unwrap_or_else(|e| panic!("{e}"));
    let invalid = guard("pne");
    let error = contract::compile(&invalid).unwrap_err();
    assert_eq!(error.id, "type-enum-comparison", "{error}");
    assert_eq!(error.span.line as usize, 4, "{error}");
    assert_eq!(
        error.span.col as usize,
        "      when tool == ".len() + 1,
        "{error}"
    );
    assert!(
        error.message.contains(r#""pne" is not a declared member"#),
        "{error}"
    );
    assert!(error.message.contains(r#"did you mean "pen"?"#), "{error}");

    let expectation = |value: &str, other: &str| {
        format!("component App\n  state drag: enum<\"idle\", \"move\"> = \"idle\"\n  action go\n    drag = \"move\"\n  view\n    button \"Go\" press=go\n{other}assert App()\n  do go\n  expect drag == \"{value}\"\n")
    };
    for other in ["", "component Other\n  view\n    text \"unused\"\n"] {
        contract::compile(&expectation("move", other)).unwrap_or_else(|e| panic!("{e}"));
        let error = contract::compile(&expectation("moev", other)).unwrap_err();
        assert_eq!(error.id, "type-enum-comparison", "{other:?}: {error}");
        assert!(error.message.contains(r#"did you mean "move"?"#), "{error}");
    }
}

#[test]
fn numeric_prop_templates_use_runtime_spelling_and_keep_live_inputs() {
    let plan = contract::compile(
        r#"
component App
  state live = 0
  action increment
    live = live + 1
  view
    column
      Label(n=0.0000001, live=live)
      button "Increment" testId="increment" press=increment

component Label
  props
    n: number
    live: number
  view
    column
      text `fixed-${n}`
      text `mixed-${n}-${live}` testId="mixed"
"#,
    )
    .unwrap();
    assert!(plan.strings.iter().any(|s| s == "fixed-1e-7"));
    let mut runner = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mixed = |runner: &Runner<NoData>| {
        let k = runner.kernel();
        let key = k.find_by_test_id("mixed")[0];
        k.node_by_key(key)
            .unwrap()
            .props
            .iter()
            .find_map(|(p, v)| match v {
                PropValue::Str(s) if p.name() == "text" => Some(s.to_string()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(mixed(&runner), "mixed-1e-7-0");
    let key = runner.kernel().find_by_test_id("increment")[0];
    let button = runner.kernel().node_by_key(key).unwrap().id;
    runner
        .dispatch(button, crate::exact_runner::Event::Press)
        .unwrap();
    assert_eq!(mixed(&runner), "mixed-1e-7-1");
}
