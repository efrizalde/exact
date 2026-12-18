//! CSS rows beside the named styles (styles.rs): `order`, the CSS-wide
//! keywords and `currentcolor`, and `position-area`, proven on the kernel's
//! rows after boot. Split from styles.rs.

use crate::exact_runner::Kernel;
use crate::exact_runner::{DataError, DataSource, Runner};
use exact_kernel_style::Color;
use exact_plan::Value;

#[derive(Default)]
struct NoData;

impl DataSource for NoData {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
}

#[test]
fn scroll_padding_and_svg_radii_refuse_negative_literals() {
    let mut admitted = Vec::new();
    for (parent, tag, row) in [
        ("column", "column", "scroll-padding-top"),
        ("column", "column", "scroll-padding-right"),
        ("column", "column", "scroll-padding-bottom"),
        ("column", "column", "scroll-padding-left"),
        ("column", "column", "scroll-padding"),
        ("svg", "circle", "r"),
        ("svg", "rect", "rx"),
        ("svg", "rect", "ry"),
    ] {
        for value in [
            "\"-10px\"",
            "\"-5%\"",
            "-10",
            "\"-1rem\"",
            "\"-1em\"",
            "\"-1vh\"",
            "\"-1cm\"",
        ] {
            let source =
                format!("component App\n  view\n    {parent}\n      {tag} {row}={value}\n");
            match contract::compile(&source) {
                Ok(_) => admitted.push(format!("{tag} {row}={value}")),
                Err(error) => {
                    let error = error.to_string();
                    assert!(error.contains("lower-attr-value"), "{source}: {error}");
                    assert!(error.contains("nonnegative"), "{source}: {error}");
                }
            }
        }
        for value in ["0", "10", "\"5%\"", "\"1rem\"", "\"calc(-10px)\""] {
            let source =
                format!("component App\n  view\n    {parent}\n      {tag} {row}={value}\n");
            contract::compile(&source).unwrap_or_else(|error| panic!("{source}: {error}"));
        }
    }
    assert!(
        admitted.is_empty(),
        "negative literals compiled: {admitted:#?}"
    );
}

fn check_cleared_flex(attrs: &str, conditional: bool) {
    use crate::exact_runner::Offer;
    use exact_kernel_style::Dimension;
    let src = format!(
        r#"style Grow
  flex="2 3 40px"
style Plain
  color="red"
component App
  state on = false
  action flip
    on = !on
  view
    row width=300
      box testId="item" {attrs}
        text "aaa bbb ccc ddd"
"#
    );
    let plan = contract::bake(contract::compile(&src).unwrap(), NoData).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    for on in [false, true, false] {
        let root = r.kernel().roots()[0];
        r.kernel_mut()
            .compute_layout(root, Offer::definite(300.0, 200.0))
            .unwrap();
        let k = r.kernel();
        let item = k.node_by_key(k.find_by_test_id("item")[0]).unwrap();
        let s = &item.style;
        let (longhands, width) = if conditional && on {
            ((2.0, 3.0, Dimension::Points(40.0)), 300.0)
        } else {
            ((0.0, 1.0, Dimension::Auto), 144.0)
        };
        assert_eq!(
            (s.flex_grow, s.flex_shrink, s.flex_basis.clone()),
            longhands,
            "{attrs}, on={on}, width={}",
            item.frame.width
        );
        assert!(
            (item.frame.width - width).abs() < 0.01,
            "{attrs}, on={on}: expected {width}, got {}",
            item.frame.width
        );
        r.act("flip", vec![]).unwrap();
    }
}

#[test]
fn absent_flex_restores_initial_longhands_and_intrinsic_width() {
    for (attrs, conditional) in [
        ("class=Plain", false),
        ("class=(on ? Grow : Plain)", true),
        ("flex=(on ? \"2 3 40px\" : none)", true),
    ] {
        check_cleared_flex(attrs, conditional);
    }
}

#[test]
fn unset_flex_restores_initial_longhands_and_intrinsic_width() {
    for (attrs, conditional) in [
        ("flex=\"initial\"", false),
        ("flex=\"unset\"", false),
        ("flex=\" UnSeT \"", false),
        ("flex=(on ? \"2 3 40px\" : \"unset\")", true),
    ] {
        check_cleared_flex(attrs, conditional);
    }
}

#[test]
fn explicit_clear_intent_differs_from_a_missing_class_row() {
    use exact_kernel_style::StyleId::TextColor;
    for parent in ["", "color=\"#123456\""] {
        for keyword in ["inherit", "unset", "currentcolor"] {
            let src = format!(
                r##"style Colored
  color="#123456"
style Plain
  opacity=1
component App
  state on = false
  state parentInk = "#123456"
  action flip
    on = !on
  action retint
    parentInk = "#654321"
  view
    column {parent}
      view color=parentInk
        text "changing parent" color="{keyword}" testId="retint"
      text "plain" testId="plain"
      text "static" color="{keyword}" testId="static"
      text "dynamic" color=(on ? "#123456" : "{keyword}") testId="dynamic"
      text "class" class=(on ? Colored : Plain) testId="class"
      text "same" color="#123456" testId="same"
"##
            );
            let plan = contract::bake(contract::compile(&src).unwrap(), NoData).unwrap();
            let mut r = Runner::boot(
                plan,
                NoData,
                Kernel::with_monospace(),
                Default::default(),
                "/",
            )
            .unwrap();
            let style = |r: &Runner<NoData>, id: &str| {
                let k = r.kernel();
                let n = k.node_by_key(k.find_by_test_id(id)[0]).unwrap();
                (
                    n.style.mask.has(TextColor),
                    n.style.written.has(TextColor),
                    n.text_color(),
                )
            };
            for on in [false, true, false] {
                let inherited = style(&r, "plain").2;
                assert_eq!(
                    style(&r, "static"),
                    (false, true, inherited),
                    "static {keyword}, {parent}"
                );
                let dynamic = style(&r, "dynamic");
                assert_eq!(
                    (dynamic.0, dynamic.1),
                    (on, true),
                    "dynamic {keyword}, {parent}"
                );
                let class = style(&r, "class");
                assert_eq!((class.0, class.1), (on, on), "class {keyword}, {parent}");
                if !on {
                    assert_eq!(dynamic.2, inherited);
                    assert_eq!(class.2, inherited);
                }
                let same = style(&r, "same");
                assert_eq!((same.0, same.1), (true, true));
                r.act("flip", vec![]).unwrap();
            }
            r.act("retint", vec![]).unwrap();
            let inherited = style(&r, "retint");
            assert_eq!((inherited.0, inherited.1), (false, true));
            assert_eq!(inherited.2, Color::parse_hex("#654321").unwrap().into());
            assert!(r.journal().all(|line| !line.contains("invalid")));
        }
    }
}

/// CSS `order` is a box's style row, bound or literal: a flex item moves in
/// its row, as on the web.
#[test]
fn order_moves_a_flex_item_and_a_bound_order_moves_it_again() {
    let src = "component A:\n  state rail = true\n  action flip:\n    rail = !rail\n  view:\n    row testId=\"row\" width=300:\n      view testId=\"main\" width=200 height=10\n      view testId=\"rail\" width=100 height=10 order=(rail ? -1 : 0)\n      view testId=\"last\" width=0 height=10 order=1\n";
    let plan = contract::bake(contract::compile(src).unwrap(), NoData).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let x = |r: &mut Runner<NoData>, id: &str| {
        let root = r.roots()[0];
        r.kernel_mut()
            .compute_layout(root, crate::exact_runner::Offer::definite(400.0, 400.0))
            .unwrap();
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(id)[0]).unwrap().frame.x
    };
    assert_eq!((x(&mut r, "rail"), x(&mut r, "main")), (0.0, 100.0));
    r.act("flip", vec![]).unwrap();
    assert_eq!((x(&mut r, "main"), x(&mut r, "rail")), (0.0, 200.0));
    assert_eq!(x(&mut r, "last"), 300.0);
}

/// CSS-wide keywords and `currentcolor`: `inherit` on an
/// inherited row and `unset` leave the row unset, so the parent's colour
/// shows, bound or literal, over a class's row; `currentcolor` on a
/// background or a tint is the keyword, which each host paints in `color`.
#[test]
fn inherit_unset_and_currentcolor_are_csss() {
    let src = "style Loud:\n  color=\"#ff0000\"\ncomponent A:\n  state on = false\n  action flip:\n    on = !on\n  view:\n    column color=\"#0000ff\":\n      text \"a\" testId=\"inherit\" class=Loud color=\"inherit\"\n      text \"b\" testId=\"bound\" color=(on ? \"unset\" : \"#00ff00\")\n      view testId=\"swatch\" background-color=\"currentcolor\"\n      image \"symbol:add\" testId=\"icon\" -exact-tint-color=\"currentColor\" alt=\"Add\"\n      input testId=\"field\" value=\"\" enterkeyhint=\"send\" aria-label=\"Field\"\n";
    let plan = contract::bake(contract::compile(src).unwrap(), NoData).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let node = |r: &Runner<NoData>, id: &str| {
        let k = r.kernel();
        let key = k.find_by_test_id(id)[0];
        let n = k.node_by_key(key).unwrap();
        (n.style.clone(), n.text_color())
    };
    let blue: exact_kernel_style::ColorValue = Color::parse_hex("#0000ff").unwrap().into();
    let (inherit, color) = node(&r, "inherit");
    assert!(!inherit.mask.has(exact_kernel_style::StyleId::TextColor));
    assert_eq!(color, blue, "the class's red is not the node's");
    assert_eq!(
        node(&r, "bound").1,
        Color::parse_hex("#00ff00").unwrap().into()
    );
    r.act("flip", vec![]).unwrap();
    assert_eq!(node(&r, "bound").1, blue);
    assert!(
        r.journal().all(|l| !l.contains("invalid")),
        "{:?}",
        r.journal().collect::<Vec<_>>()
    );
    let (swatch, _) = node(&r, "swatch");
    assert!(swatch
        .mask
        .has(exact_kernel_style::StyleId::BackgroundColor));
    assert_eq!(swatch.background_color, None);
    let (icon, _) = node(&r, "icon");
    assert_eq!(icon.tint_color, None);
    let k = r.kernel();
    let icon = k.node_by_key(k.find_by_test_id("icon")[0]).unwrap();
    assert_eq!(
        icon.props
            .str(exact_kernel_style::PropId::AccessibilityLabel),
        Some("Add")
    );
    let field = k.node_by_key(k.find_by_test_id("field")[0]).unwrap();
    assert_eq!(
        field.props.str(exact_kernel_style::PropId::EnterKeyHint),
        Some("send")
    );
}

#[test]
fn position_area_places_a_popover_in_the_admitted_subset_only() {
    let popover = |value: &str| {
        format!("component App\n  view\n    column\n      button \"Open\" popovertarget=\"p\"\n      column id=\"p\" popover=\"auto\" position-area=\"{value}\"\n        text \"x\"\n")
    };
    for value in [
        "none",
        "bottom",
        "bottom span-right",
        "bottom span-all",
        "top",
        "top span-right",
        "top span-all",
        "center",
        "right span-bottom",
        "bottom span-left",
        "top span-left",
        "left",
        "right",
        "left span-top",
        "left span-bottom",
        "left span-all",
        "right span-top",
        "right span-all",
        "top left",
        "top right",
        "bottom left",
        "bottom right",
    ] {
        contract::compile(&popover(value)).unwrap_or_else(|e| panic!("{value}: {e}"));
    }
    for value in [
        "span-bottom right",
        "span-all top",
        "block-start",
        "nonsense",
    ] {
        let error = contract::compile(&popover(value)).unwrap_err().to_string();
        assert!(
            error.contains("subset of CSS `position-area`") && error.contains("top span-all"),
            "{value}: {error}"
        );
    }
    let error = contract::compile("component App\n  view\n    column position-area=\"top\"\n")
        .unwrap_err()
        .to_string();
    assert!(error.contains("on a `popover` only"), "{error}");
}

#[test]
fn popover_flip_fallbacks_compile_in_authored_order() {
    let source = "component App\n  view\n    column popover=\"auto\" position-area=\"bottom span-right\" position-try-fallbacks=\"flip-block, flip-inline, flip-start flip-block\"\n";
    let plan = contract::bake(contract::compile(source).unwrap(), NoData).unwrap();
    let runner = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let node = runner.kernel().node(runner.roots()[0]).unwrap();
    assert_eq!(
        node.style.position_try_fallbacks.css(),
        "flip-block, flip-inline, flip-start flip-block"
    );
    for invalid in [
        "flip-x",
        "flip-block flip-block",
        "flip-inline,",
        "none, flip-block",
        "--custom",
    ] {
        let bad = source.replace("flip-block, flip-inline, flip-start flip-block", invalid);
        let error = contract::compile(&bad).unwrap_err().to_string();
        assert!(
            error.contains("flip-block, flip-inline and flip-start"),
            "{invalid}: {error}"
        );
    }
    let error = contract::compile(
        &source.replace("popover=\"auto\" position-area=\"bottom span-right\" ", ""),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("on a `popover` only"), "{error}");
}

/// LLP 1115.000 D2: "written" is a fact each row carries, from where the
/// compiler emits it to the node the kernel keeps. An attribute and a
/// class's row are the author's; a tag's fixed row, a heading's style, a
/// link run's colour, `hr`'s rows and a sheet's are not, and where two set
/// one property the node has the winner's.
#[test]
fn a_node_knows_which_of_its_rows_its_author_wrote() {
    use exact_kernel_style::StyleId::{
        Appearance, BackgroundColor, BorderWidthTop, Display, FontSize, FontWeight, MarginBottom,
        MarginTop, MinHeight, PaddingTop, TextColor, TintColor, Width,
    };
    let src = r##"style Loud:
  color="#ff0000"
  padding=4
style Quiet:
  color="#888888"
component A:
  state on = false
  action flip:
    on = !on
  view:
    column testId="page" color="#111111":
      text "own" testId="own" color="-exact-system-red"
      text "same" testId="same" color="#111111"
      text "inherits" testId="inherits"
      text "class" testId="class" class=Loud
      text "both" testId="both" class=Loud color="#00ff00"
      text "choice" testId="choice" class=(on ? Loud : Quiet)
      text "Heading" testId="heading" role="heading" aria-level=1
      text "Sized" testId="sized" role="heading" font-size=20
      text testId="para":
        text "See "
        text "the docs" testId="link" href="https://example.com"
        text "in red" testId="link-red" href="https://example.com" color="#ff0000"
      hr testId="rule"
      hr testId="rule-red" color="#ff0000"
      textarea testId="editor" value="hi" markup="markdown" aria-label="Editor"
      textarea testId="editor-none"
        value="hi"
        markup="markdown"
        appearance="none"
        aria-label="Editor none"
      row testId="row"
      view testId="bound" width=(on ? 10 : 20)
      list listStyle="inset-grouped" testId="list":
        section testId="section" margin-bottom=30:
          header testId="header":
            text "Head"
          button press=flip testId="said" color="-exact-label":
            text "Says the sheet's own colour"
          button press=flip testId="unsaid":
            text "Says nothing"
          button press=flip disabled=true testId="off":
            image "symbol:sf/star" testId="icon"
            text "Off"
            image "symbol:checkmark" testId="check"
          row:
            image "symbol:sf/star" -exact-tint-color="AccentColor" testId="tinted"
            text "Tinted"
"##;
    let plan = contract::bake(contract::compile(src).unwrap(), NoData).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    // (set, written) for a row of the node `id`.
    let row = |r: &Runner<NoData>, id: &str, row: exact_kernel_style::StyleId| {
        let k = r.kernel();
        let style = k.node_by_key(k.find_by_test_id(id)[0]).unwrap().style;
        (style.mask.has(row), style.written.has(row))
    };
    let (written, implied, unset) = ((true, true), (true, false), (false, false));
    for (id, style, expected, why) in [
        ("page", TextColor, written, "an attribute"),
        ("own", TextColor, written, "a platform colour is a colour"),
        ("same", TextColor, written, "equal to its parent's"),
        ("inherits", TextColor, unset, "inherited: no row, no bit"),
        ("class", TextColor, written, "a class's row"),
        ("class", PaddingTop, written, "a class's shorthand"),
        ("both", TextColor, written, "its own over its class's"),
        ("choice", TextColor, written, "a row both chosen styles set"),
        ("choice", PaddingTop, unset, "the chosen style sets none"),
        ("heading", FontSize, implied, "a heading's size"),
        ("heading", FontWeight, implied, "and its weight"),
        ("sized", FontSize, written, "the author's size wins"),
        ("sized", FontWeight, implied, "beside the heading's weight"),
        ("link", TextColor, implied, "a link run's colour"),
        ("link-red", TextColor, written, "its author's colour"),
        ("rule", TextColor, implied, "`hr`'s separator colour"),
        ("rule", BorderWidthTop, implied, "and its hairline edge"),
        ("rule", MarginTop, unset, "no margin of its own"),
        ("rule-red", TextColor, written, "the author's on an `hr`"),
        (
            "rule-red",
            BorderWidthTop,
            implied,
            "keeps the tag's other rows",
        ),
        ("row", Display, implied, "a tag's fixed row"),
        ("editor", Appearance, implied, "a field never native"),
        ("editor-none", Appearance, written, "the same, written"),
        ("bound", Width, written, "a computed attribute"),
        ("list", BackgroundColor, implied, "the grouped sheet's"),
        ("section", MarginBottom, written, "over the sheet's"),
        ("section", MarginTop, implied, "the sheet's"),
        ("header", TextColor, implied, "the sheet's label colour"),
        ("said", TextColor, written, "the sheet's value, written"),
        ("said", MinHeight, implied, "beside the sheet's metrics"),
        ("unsaid", TextColor, implied, "the sheet's"),
        ("off", TextColor, implied, "the sheet's disabled grey"),
        ("icon", TintColor, implied, "the sheet's accent on a symbol"),
        ("check", TextColor, implied, "its ink on a checkmark"),
        ("tinted", TintColor, written, "the same accent, written"),
    ] {
        assert_eq!(row(&r, id, style), expected, "{id} {style:?}: {why}");
    }
    // The other choice sets the row: its bit comes with it.
    r.act("flip", vec![]).unwrap();
    assert_eq!(row(&r, "choice", PaddingTop), written);
    assert_eq!(row(&r, "bound", Width), written);
}

/// Each host resolves selection inheritance. The wire keeps `text` and
/// `all` on the nodes that declare them (LLP 1115.000 D11.6).
#[test]
fn user_select_text_and_all_compile_and_contain_is_refused_by_name() {
    use contract::resolved_use::UseViews;
    use exact_kernel_style::{StyleId, StyleProps};
    use exact_plan::{BindingKind, Plan};

    let source = "component App\n  view\n    column\n      column user-select=\"text\" testId=\"prose\"\n        text \"x\" testId=\"said\"\n      text \"y\" testId=\"unsaid\"\n      text testId=\"para\"\n        text \"Folder: \"\n        text \"/tmp\" user-select=\"all\" testId=\"whole\"\n";
    let plan = contract::bake(contract::compile(source).unwrap(), NoData).unwrap();
    let plan = Plan::decode(&plan.encode()).unwrap();
    let views = UseViews::new(&plan);
    let select = |id: &str| {
        let node = views
            .nodes()
            .find(|n| n.test_id().as_deref() == Some(id))
            .unwrap();
        let mut style = StyleProps::default();
        for binding in node
            .bindings()
            .filter(|b| b.kind == BindingKind::Style && b.id == StyleId::UserSelect as u16)
        {
            let value = node.literal_value(binding.expr).unwrap();
            exact_plan_kernel_helpers::bridge::set_binding_style(
                &mut style, &binding, &value, &plan,
            )
            .unwrap();
        }
        style.user_select
    };
    assert_eq!(select("prose"), exact_kernel_style::UserSelect::Text);
    assert_eq!(select("said"), exact_kernel_style::UserSelect::Auto);
    assert_eq!(select("unsaid"), exact_kernel_style::UserSelect::Auto);
    assert_eq!(select("whole"), exact_kernel_style::UserSelect::All);
    assert_eq!(select("para"), exact_kernel_style::UserSelect::Auto);
    let source = "component App\n  view\n    text \"x\" user-select=\"contain\"\n";
    let error = contract::compile(source).unwrap_err().to_string();
    assert!(error.contains("`user-select=\"contain\"`"), "{error}");
    assert!(
        error.contains("Write one of auto, none, text, all"),
        "{error}"
    );
    assert!(!error.contains("unknown attribute"), "{error}");
}

/// @ref LLP 1053.000 D4 — every platform material by name, and `none`; others refused.
#[test]
fn a_material_is_a_name_in_the_table_or_none() {
    for name in [
        "ultra-thin",
        "chrome-dark",
        "prominent",
        "sidebar",
        "hud-window",
        "glass-clear",
    ] {
        contract::compile(&format!(
            "component App\n  view\n    box backgroundMaterial=\"{name}\"\n"
        ))
        .unwrap();
    }
    let error =
        contract::compile("component App\n  view\n    box backgroundMaterial=\"frosted\"\n")
            .unwrap_err();
    assert!(
        error
            .message
            .contains("`backgroundMaterial=\"frosted\"` is not a material; materials: ultra-thin,"),
        "{error}"
    );
    // `none` is no material, said or chosen (sample's capsule); each string a
    // computed value can take is checked, the arm's span named.
    for value in [
        "\"none\"",
        "(on ? \"none\" : \"glass\")",
        "(on ? \"thin\" : (on ? \"none\" : \"glass-clear\"))",
    ] {
        contract::compile(&format!(
            "component App\n  state on = false\n  view\n    box backgroundMaterial={value}\n"
        ))
        .unwrap();
    }
    let error = contract::compile(
        "component App\n  state on = false\n  view\n    box backgroundMaterial=(on ? \"glass\" : \"off\")\n",
    )
    .unwrap_err();
    assert!(
        error
            .message
            .contains("`backgroundMaterial=\"off\"` is not a material")
            && error.message.ends_with("or `none` for no material")
            && error.span.col == 44,
        "{error:?}"
    );
}

#[test]
fn calculated_grid_tracks_lower_in_attributes_and_styles() {
    let value = "repeat(auto-fill, minmax(min(100%, 200px), 1fr))";
    let src = format!(
        "component App\n  view\n    view display=\"grid\" grid-template-columns=\"{value}\"\n"
    );
    contract::compile(&src).unwrap();
    let src = format!("style Cards\n  grid-template-columns=\"{value}\"\ncomponent App\n  view\n    view class=Cards\n");
    contract::compile(&src).unwrap();
    let errors =
        contract::compile("component App\n  view\n    view grid-template-columns=\"10em 1fr\"\n")
            .unwrap_err();
    let message = format!("{errors:?}");
    assert!(
        message.contains("calc()") && message.contains("min()"),
        "{message}"
    );
}

/// `class=(on ? A : B)` is `class=A` while `on` and `class=B` otherwise:
/// the side that does not write a row leaves it as the node has it
/// without the class (the tag's fixed `flex-direction`, `display`, an
/// `hr`'s border), and a
/// row the chosen style writes under another name (a shorthand beside a
/// longhand) keeps its value. Compared on the rows set (not who wrote
/// them) and on the layout.
#[test]
fn a_class_choice_is_the_class_it_chooses() {
    use crate::exact_runner::Offer;
    use exact_kernel_style::StyleId::{OverflowX, OverflowY};
    for (tag, a, b) in [
        ("column", "flex-direction=\"row\"", "gap=0"),
        ("row", "display=\"none\"", "opacity=1"),
        ("view", "padding=10", "padding-top=4"),
        ("view", "margin=10", "margin-top=4"),
        (
            "view",
            "position=\"relative\"\n  inset=10",
            "position=\"relative\"\n  top=4",
        ),
        ("column", "gap=10", "row-gap=4"),
        ("view", "border=\"2px solid red\"", "border-color=\"blue\""),
        ("view", "border-radius=10", "border-top-left-radius=4"),
        ("view", "overflow=\"hidden\"", "overflow-y=\"scroll\""),
        ("view", "flex=\"2 3 40px\"", "flex-grow=5"),
        // An `hr` fixes its top border and colour, a metric among them.
        ("hr", "border-width=2\n  color=\"red\"", "opacity=1"),
    ] {
        let node = |id: &str, class: &str| {
            match tag {
            "hr" => format!("      hr testId=\"{id}\" class={class}\n"),
            _ => format!("      {tag} testId=\"{id}\" class={class}\n        view width=50 height=20\n        view width=50 height=20\n"),
        }
        };
        let src = format!(
            "style A\n  {a}\nstyle B\n  {b}\ncomponent App\n  state on = true\n  action flip\n    on = !on\n  view\n    row width=400 height=800 testId=\"root\"\n{}{}{}{}",
            node("a", "A"),
            node("b", "B"),
            node("ab", "(on ? A : B)"),
            node("ba", "(on ? B : A)"),
        );
        let plan = contract::bake(contract::compile(&src).unwrap(), NoData).unwrap();
        let mut live = crate::style_snapshot::Live::new(plan, |id, literal| {
            !literal && matches!(id, OverflowX | OverflowY)
        });
        for on in [true, false] {
            let snapshot = live.snapshot();
            let mut k = Kernel::from_tree(snapshot.tree().clone());
            let root = k.node_by_key(k.find_by_test_id("root")[0]).unwrap().id;
            k.compute_layout(root, Offer::definite(400.0, 800.0))
                .unwrap();
            let seen = |id: &str| {
                let n = k.node_by_key(k.find_by_test_id(id)[0]).unwrap();
                let mut style = n.style.clone();
                style.written = Default::default();
                let at = |c: crate::exact_runner::NodeRef| {
                    (c.frame.x - n.frame.x, c.frame.y - n.frame.y)
                };
                let children: Vec<_> = n.child_nodes().map(at).collect();
                (style, (n.frame.width, n.frame.height), children)
            };
            let (yes, no) = if on { ("a", "b") } else { ("b", "a") };
            assert_eq!(
                seen("ab"),
                seen(yes),
                "{tag} A: {a}; B: {b}; on={on}: (on ? A : B)"
            );
            assert_eq!(
                seen("ba"),
                seen(no),
                "{tag} A: {a}; B: {b}; on={on}: (on ? B : A)"
            );
            live.runner.act("flip", vec![]).unwrap();
        }
    }
}

#[test]
fn image_rendering_is_inherited_and_changes_with_dynamic_styles() {
    use exact_kernel_style::{ImageRendering, StyleId};
    for mode in ["auto", "crisp-edges", "pixelated"] {
        contract::compile(&format!(
            "component App\n  view\n    image \"sprite.png\" width=96 height=96 image-rendering=\"{mode}\"\n"
        )).unwrap();
    }
    let plan = contract::compile(
        r#"style Smooth
  image-rendering="auto"
style Follow
  opacity=1
component App
  state mode = "pixelated"
  state own = true
  action crisp
    mode = "crisp-edges"
  action smooth
    mode = "auto"
  action release
    own = false
  view
    column image-rendering=mode
      image "sprite.png" testId="inherited"
      image "sprite.png" image-rendering="auto" testId="own"
      image "sprite.png" class=(own ? Smooth : Follow) testId="class"
      button aria-label="Sprite" testId="face"
        image "sprite.png"
"#,
    )
    .unwrap();
    let plan = contract::bake(plan, NoData).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let mode = |r: &Runner<NoData>, id| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .computed_row(StyleId::ImageRendering, |s| s.image_rendering)
    };
    assert_eq!(mode(&r, "inherited"), ImageRendering::Pixelated);
    assert_eq!(mode(&r, "own"), ImageRendering::Auto);
    assert_eq!(mode(&r, "class"), ImageRendering::Auto);
    r.act("crisp", vec![]).unwrap();
    assert_eq!(mode(&r, "inherited"), ImageRendering::CrispEdges);
    assert_eq!(mode(&r, "class"), ImageRendering::Auto);
    r.act("release", vec![]).unwrap();
    assert_eq!(mode(&r, "class"), ImageRendering::CrispEdges);
    r.act("smooth", vec![]).unwrap();
    assert_eq!(mode(&r, "inherited"), ImageRendering::Auto);
    for value in ["smooth", "nearest", "low-quality"] {
        let error = contract::compile(&format!(
            "component App\n  view\n    image \"sprite.png\" image-rendering=\"{value}\"\n"
        ))
        .unwrap_err();
        assert_eq!(error.id, "lower-attr-value");
    }
}

#[test]
fn logical_insets_follow_the_positioned_nodes_inherited_direction_after_mount() {
    let src = r#"component App:
  state flip = false
  action reverse:
    flip = !flip
  view:
    view direction=(flip ? "rtl" : "ltr") width=160:
      view testId="outer" position="relative" height=50:
        view testId="badge"
          position="absolute"
          inset-block-start=3
          inset-inline-end="10%"
          width=20
          height=10
      view testId="inner" direction=(flip ? "ltr" : "rtl") position="relative" height=50:
        view testId="other"
          position="absolute"
          inset-block-end=7
          inset-inline-start=-4
          width=20
          height=10
        view testId="sticky"
          position="sticky"
          inset-block-end=2
          inset-inline-start=6
          width=20
          height=10
"#;
    let plan = contract::compile(src).unwrap();
    let mut runner = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let root = runner.roots()[0];
    for flipped in [false, true, false] {
        let kernel = runner.kernel_mut();
        kernel
            .compute_layout(root, crate::exact_runner::Offer::definite(160.0, 160.0))
            .unwrap();
        let frame = |name: &str| {
            kernel
                .node_by_key(kernel.find_by_test_id(name)[0])
                .unwrap()
                .frame
        };
        let (outer, inner, badge, other) = (
            frame("outer"),
            frame("inner"),
            frame("badge"),
            frame("other"),
        );
        assert_eq!(
            (badge.x - outer.x, badge.y - outer.y),
            (if flipped { 16.0 } else { 124.0 }, 3.0)
        );
        assert_eq!(
            (other.x - inner.x, other.y - inner.y),
            (if flipped { -4.0 } else { 144.0 }, 33.0)
        );
        runner.act("reverse", vec![]).unwrap();
    }
}

#[test]
fn logical_insets_can_share_an_element_with_disjoint_physical_edges() {
    let src =
        |attrs: &str| format!("component App\n  view\n    view position=\"relative\" {attrs}\n");
    for attrs in [
        "inset-block-start=4 bottom=8",
        "left=4 inset-block-end=8",
        "inset-inline-start=4 top=8",
    ] {
        contract::compile(&src(attrs)).unwrap();
    }
    let mixed =
        "style Corner\n  inset-inline-end=4\ncomponent App\n  view\n    view class=Corner left=8\n";
    assert_eq!(contract::compile(mixed).unwrap_err().id, "lower-attr-value");
    let vertical =
        contract::compile(&src("inset-inline-start=4 writing-mode=\"vertical-rl\"")).unwrap_err();
    assert!(
        vertical.message.contains("horizontal writing only"),
        "{vertical}"
    );
    for (logical, physical) in [
        ("inset-block-start", "top"),
        ("inset-block-end", "bottom"),
        ("inset-inline-start", "right"),
        ("inset-inline-end", "left"),
        ("inset-inline-end", "inset"),
    ] {
        for attrs in [
            format!("{logical}=4 {physical}=8"),
            format!("{physical}=8 {logical}=4"),
        ] {
            let error = contract::compile(&src(&attrs)).unwrap_err();
            assert_eq!(error.id, "lower-attr-value");
            assert!(
                error.message.contains(logical) && error.message.contains(physical),
                "{error}"
            );
        }
    }
}

#[test]
fn logical_insets_size_scrollports_and_empty_press_targets() {
    for bounds in [
        "inset-block-start=0 inset-block-end=0",
        "top=0 inset-block-end=0",
        "inset-block-start=0 bottom=0",
    ] {
        let source = format!("component App\n  state n = 0\n  action open\n    n = n + 1\n  view\n    view position=\"relative\" width=120 height=100\n      scroll position=\"absolute\" {bounds}\n        text \"Row\"\n      button position=\"absolute\" {bounds} inset-inline-start=0 inset-inline-end=0 press=open aria-label=\"Open\"\n");
        contract::compile(&source).unwrap_or_else(|e| panic!("{bounds}: {e}"));
    }
}

#[test]
fn content_visibility_and_contain_intrinsic_height_lower_admitted_values() {
    use exact_kernel_style::{ContentVisibility, Dimension, StyleId};
    let source = r#"style FastRow:
  content-visibility="auto"
  contain-intrinsic-height="auto 36px"

component App:
  state active = true
  action flip:
    active = !active
  view:
    column:
      view testId="cv-visible" content-visibility="visible" contain-intrinsic-height="none"
      view testId="cv-auto" class=FastRow
      view testId="cih-zero" contain-intrinsic-height="auto 0px"
      view testId="cih-frac" contain-intrinsic-height="auto 36.5px"
      view testId="cv-unset" content-visibility="unset" contain-intrinsic-height="unset"
      view testId="bound"
        content-visibility=(active ? "auto" : "visible")
        contain-intrinsic-height=(active ? "auto 48px" : "none")
"#;
    let plan = contract::compile(source).unwrap();
    let mut r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let style_of = |r: &Runner<NoData>, id: &str| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .style
            .clone()
    };

    let visible = style_of(&r, "cv-visible");
    assert!(visible.mask.has(StyleId::ContentVisibility));
    assert_eq!(visible.rare.content_visibility, ContentVisibility::Visible);
    assert!(visible.mask.has(StyleId::ContainIntrinsicHeight));
    assert_eq!(visible.rare.contain_intrinsic_height, Dimension::Auto);

    let auto = style_of(&r, "cv-auto");
    assert_eq!(auto.rare.content_visibility, ContentVisibility::Auto);
    assert_eq!(auto.rare.contain_intrinsic_height, Dimension::Points(36.0));

    let zero = style_of(&r, "cih-zero");
    assert_eq!(zero.rare.contain_intrinsic_height, Dimension::Points(0.0));

    let frac = style_of(&r, "cih-frac");
    assert_eq!(frac.rare.contain_intrinsic_height, Dimension::Points(36.5));

    let unset = style_of(&r, "cv-unset");
    assert!(!unset.mask.has(StyleId::ContentVisibility));
    assert!(!unset.mask.has(StyleId::ContainIntrinsicHeight));

    let bound_on = style_of(&r, "bound");
    assert_eq!(bound_on.rare.content_visibility, ContentVisibility::Auto);
    assert_eq!(
        bound_on.rare.contain_intrinsic_height,
        Dimension::Points(48.0)
    );

    r.act("flip", vec![]).unwrap();
    let bound_off = style_of(&r, "bound");
    assert_eq!(
        bound_off.rare.content_visibility,
        ContentVisibility::Visible
    );
    assert_eq!(bound_off.rare.contain_intrinsic_height, Dimension::Auto);
}

#[test]
fn content_visibility_and_contain_intrinsic_height_refusals_name_rule_and_location() {
    for named_style in [false, true] {
        let wrap = |decl: &str| {
            if named_style {
                format!("style Row\n  {decl}\ncomponent App\n  view\n    view class=Row\n")
            } else {
                format!("component App\n  view\n    view {decl}\n")
            }
        };
        let line = if named_style { 2 } else { 3 };

        for hidden_decl in [
            "content-visibility=\"hidden\"",
            "content-visibility=\"HIDDEN\"",
        ] {
            let hidden = contract::compile(&wrap(hidden_decl)).unwrap_err();
            assert_eq!(hidden.id, "lower-attr-value", "{hidden_decl}");
            assert_eq!(hidden.span.line, line, "{hidden_decl}");
            assert!(
                hidden.message.to_ascii_lowercase().contains("hidden"),
                "{hidden}"
            );
            assert!(hidden.message.contains("find-in-page"), "{hidden}");
            assert!(hidden.message.contains("accessibility tree"), "{hidden}");
        }

        let bogus = contract::compile(&wrap("content-visibility=\"bogus\"")).unwrap_err();
        assert_eq!(bogus.id, "lower-attr-value");
        assert_eq!(bogus.span.line, line);
        assert!(
            bogus.message.contains("\"visible\", \"auto\"") && !bogus.message.contains("hidden"),
            "{bogus}"
        );

        for bare in [
            "contain-intrinsic-height=\"36px\"",
            "contain-intrinsic-height=36",
            "contain-intrinsic-height=\"2rem\"",
        ] {
            let err = contract::compile(&wrap(bare)).unwrap_err();
            assert_eq!(err.id, "lower-attr-value", "{bare}: {err}");
            assert_eq!(err.span.line, line, "{bare}: {err}");
            assert!(err.message.contains("auto <n>px"), "{bare}: {err}");
            assert!(
                err.message.contains("forgets a row's real height")
                    && err.message.contains("scroll position"),
                "{bare}: {err}"
            );
        }

        for invalid in [
            "contain-intrinsic-height=\"auto\"",
            "contain-intrinsic-height=\"auto auto\"",
            "contain-intrinsic-height=\"auto none\"",
            "contain-intrinsic-height=\"auto -36px\"",
            "contain-intrinsic-height=\"auto -1rem\"",
            "contain-intrinsic-height=\"auto -10vh\"",
            "contain-intrinsic-height=\"auto 50%\"",
            "contain-intrinsic-height=\"auto calc(50% + 4px)\"",
            "contain-intrinsic-height=\"auto 36px 48px\"",
            "contain-intrinsic-height=\"36px 48px\"",
        ] {
            let err = contract::compile(&wrap(invalid)).unwrap_err();
            assert_eq!(err.id, "lower-attr-value", "{invalid}: {err}");
            assert_eq!(err.span.line, line, "{invalid}: {err}");
        }

        let size = contract::compile(&wrap("contain-intrinsic-size=\"auto 36px\"")).unwrap_err();
        assert_eq!(size.id, "lower-unknown-attr");
        assert_eq!(size.span.line, line);
        assert!(
            size.message.contains("contain-intrinsic-height") && size.message.contains("width"),
            "{size}"
        );

        for sibling in [
            "contain-intrinsic-width=\"auto 100px\"",
            "contain-intrinsic-block-size=\"auto 36px\"",
            "contain-intrinsic-inline-size=\"auto 100px\"",
        ] {
            let err = contract::compile(&wrap(sibling)).unwrap_err();
            assert_eq!(err.id, "lower-unknown-attr", "{sibling}: {err}");
            assert_eq!(err.span.line, line, "{sibling}: {err}");
            assert!(
                err.message.contains("contain-intrinsic-height"),
                "{sibling}: {err}"
            );
        }
    }

    // Hidden inside an inactive ternary branch is still refused.
    let branch_hidden = contract::compile(
        "component App\n  state flag = false\n  view\n    view content-visibility=(flag ? \"hidden\" : \"auto\")\n",
    )
    .unwrap_err();
    assert_eq!(branch_hidden.id, "lower-attr-value");
    assert_eq!(branch_hidden.span.line, 4);
    assert!(
        branch_hidden.message.contains("accessibility tree"),
        "{branch_hidden}"
    );

    // Non-literal bound expressions are refused by name.
    for (decl, name) in [
        ("content-visibility=v", "content-visibility"),
        ("contain-intrinsic-height=v", "contain-intrinsic-height"),
    ] {
        let err = contract::compile(&format!(
            "component App\n  state v = \"auto\"\n  view\n    view {decl}\n"
        ))
        .unwrap_err();
        assert_eq!(err.id, "lower-attr-value", "{decl}: {err}");
        assert_eq!(err.span.line, 4, "{decl}: {err}");
        assert!(err.message.contains(name), "{decl}: {err}");
    }
}

#[test]
fn vocab_answers_for_content_visibility_and_contain_intrinsic_height() {
    for (name, expected) in [
        ("content-visibility", &["visible", "auto", "hidden"][..]),
        (
            "contain-intrinsic-height",
            &["none", "auto <n>px", "default none"][..],
        ),
    ] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_contract"))
            .args(["vocab", name])
            .output()
            .unwrap();
        assert!(out.status.success(), "{name}: {:?}", out.status);
        let text = String::from_utf8(out.stdout).unwrap();
        for needle in expected {
            assert!(
                text.contains(needle),
                "{name}: missing `{needle}` in:\n{text}"
            );
        }
        if name == "contain-intrinsic-height" {
            assert!(
                !text.contains("default auto"),
                "{name}: must not advertise wire default `auto`:\n{text}"
            );
        }
    }
    let json_out = std::process::Command::new(env!("CARGO_BIN_EXE_contract"))
        .args(["vocab", "--json", "contain-intrinsic-height"])
        .output()
        .unwrap();
    assert!(json_out.status.success(), "{:?}", json_out.status);
    let doc: serde_json::Value = serde_json::from_slice(&json_out.stdout).unwrap();
    assert_eq!(doc["attribute"]["rows"][0]["default"], "none", "{doc}");
}

#[test]
fn contain_intrinsic_height_malformed_utf8_and_empty_refuse_without_panic() {
    for named_style in [false, true] {
        let wrap = |decl: &str| {
            if named_style {
                format!("style Row\n  {decl}\ncomponent App\n  view\n    view class=Row\n")
            } else {
                format!("component App\n  view\n    view {decl}\n")
            }
        };
        let line = if named_style { 2 } else { 3 };
        for bad in [
            "contain-intrinsic-height=\"ab€cd\"",
            "contain-intrinsic-height=\"\"",
            "contain-intrinsic-height=\"   \"",
        ] {
            let err = contract::compile(&wrap(bad)).unwrap_err();
            assert_eq!(err.id, "lower-attr-value", "{bad}: {err}");
            assert_eq!(err.span.line, line, "{bad}: {err}");
        }
    }
}

#[test]
fn contain_intrinsic_height_admits_only_pixels_and_none() {
    use exact_kernel_style::{Dimension, StyleId};
    let ok = r#"component App
  view
    column
      view testId="px-int" contain-intrinsic-height="auto 36px"
      view testId="px-frac" contain-intrinsic-height="auto 36.5px"
      view testId="px-zero" contain-intrinsic-height="auto 0px"
      view testId="none" contain-intrinsic-height="none"
"#;
    let plan = contract::compile(ok).unwrap();
    let r = Runner::boot(
        plan,
        NoData,
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let cih = |id: &str| {
        let k = r.kernel();
        k.node_by_key(k.find_by_test_id(id)[0])
            .unwrap()
            .style
            .rare
            .contain_intrinsic_height
            .clone()
    };
    assert_eq!(cih("px-int"), Dimension::Points(36.0));
    assert_eq!(cih("px-frac"), Dimension::Points(36.5));
    assert_eq!(cih("px-zero"), Dimension::Points(0.0));
    assert_eq!(cih("none"), Dimension::Auto);
    assert!(r
        .kernel()
        .node_by_key(r.kernel().find_by_test_id("px-frac")[0])
        .unwrap()
        .style
        .relative
        .get(StyleId::ContainIntrinsicHeight)
        .is_none());

    for non_px in [
        "auto 2lh",
        "auto 4ch",
        "auto 1.5em",
        "auto 2.5rem",
        "auto 10vh",
        "auto 10vw",
        "auto 10dvh",
        "auto calc(2rem + 4px)",
        "auto calc(36px + 4px)",
        "auto 50%",
        "auto 0",
        "auto 12pt",
    ] {
        let err = contract::compile(&format!(
            "component App\n  view\n    view contain-intrinsic-height=\"{non_px}\"\n"
        ))
        .unwrap_err();
        assert_eq!(err.id, "lower-attr-value", "{non_px}: {err}");
        assert_eq!(err.span.line, 3, "{non_px}: {err}");
        assert!(
            err.message.contains("auto <n>px"),
            "{non_px}: expected `auto <n>px` in: {err}"
        );
    }
}

#[test]
fn non_web_hosts_accept_and_ignore_containment_properties() {
    use exact_kernel_style::StyleId;
    assert_eq!(
        contract::terminal::admission(StyleId::ContentVisibility),
        Some(contract::terminal::Admission::Admit)
    );
    assert_eq!(
        contract::terminal::admission(StyleId::ContainIntrinsicHeight),
        Some(contract::terminal::Admission::Admit)
    );
    assert!(contract::watch::admits(StyleId::ContentVisibility));
    assert!(contract::watch::admits(StyleId::ContainIntrinsicHeight));
    assert!(contract::snapshot::admits(StyleId::ContentVisibility));
    assert!(contract::snapshot::admits(StyleId::ContainIntrinsicHeight));

    let plain = "component App\n  view\n    column padding=\"1lh\"\n      view testId=\"row\" height=\"2lh\"\n        text \"Catalog item\" testId=\"label\"\n";
    let with_decl = plain.replace(
        "testId=\"row\" height=\"2lh\"",
        "testId=\"row\" height=\"2lh\" content-visibility=\"auto\" contain-intrinsic-height=\"auto 36px\"",
    );
    let render = |src: &str| {
        let plan = contract::compile_terminal(src).unwrap_or_else(|e| panic!("{src}: {e}"));
        let (snapshot, scene) = crate::exact_runner::first_scene(plan, 640., 480.);
        let row = snapshot.find_by_test_id("row").unwrap();
        let label = snapshot.find_by_test_id("label").unwrap();
        let row_frame = scene.window_frame(row).unwrap();
        let label_frame = scene.window_frame(label).unwrap();
        assert_eq!(row_frame.3, 32., "two terminal lines");
        let label = snapshot.node(label).unwrap();
        (
            row_frame,
            label_frame,
            label
                .props
                .str(exact_kernel_style::PropId::Text)
                .map(str::to_owned),
            label.text_color(),
        )
    };
    assert_eq!(render(&with_decl), render(plain));
}

#[test]
fn contain_intrinsic_height_keeps_common_style_checks() {
    // 1. Metric-name check.
    let metric = contract::compile(
        "component App\n  view\n    view contain-intrinsic-height=\"-exact-grouped-row-min-height\"\n",
    )
    .unwrap_err();
    assert_eq!(metric.id, "lower-attr-value", "{metric}");
    assert!(
        metric.message.contains("metric of the platform's own look"),
        "{metric}"
    );

    // 2. `--exact-` name check.
    let host_var = contract::compile(
        "component App\n  view\n    view contain-intrinsic-height=\"--exact-row-height\"\n",
    )
    .unwrap_err();
    assert_eq!(host_var.id, "lower-attr-value", "{host_var}");
    assert!(
        host_var
            .message
            .contains("`--exact-*` names are the host's own"),
        "{host_var}"
    );

    // 3. `renamed_token` check.
    let renamed = contract::compile(
        "component App\n  view\n    view contain-intrinsic-height=\"-apple-system-fill\"\n",
    )
    .unwrap_err();
    assert_eq!(renamed.id, "lower-attr-value", "{renamed}");
    assert!(
        renamed
            .message
            .contains("`-apple-system-fill` is spelled `-exact-fill`"),
        "{renamed}"
    );

    // 4. Theme token check (Forma colour & length tokens).
    let dir = std::env::temp_dir().join(format!("exact3-cih-theme-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("app.forma"),
        "forma t\n\ntheme\n  ink = #111111\n  space.row = 12px\n",
    )
    .unwrap();
    for token in ["ink", "space.row"] {
        let path = dir.join("app.contract");
        std::fs::write(
            &path,
            format!("component App\n  view\n    view contain-intrinsic-height=\"{token}\"\n"),
        )
        .unwrap();
        let err = contract::compile_path(&path).unwrap_err();
        assert_eq!(err.id, "forma-kind", "{token}: {err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn containment_inherit_refusal_names_css_wide_keywords() {
    for decl in [
        "contain-intrinsic-height=\"inherit\"",
        "content-visibility=\"inherit\"",
        "contain-intrinsic-height=\"initial\"",
        "content-visibility=\"initial\"",
    ] {
        let err =
            contract::compile(&format!("component App\n  view\n    view {decl}\n")).unwrap_err();
        assert_eq!(err.id, "lower-attr-value", "{decl}: {err}");
        assert!(
            !err.message.contains("does not inherit"),
            "{decl}: must not falsely say property does not inherit: {err}"
        );
        assert!(
            err.message.contains("CSS-wide"),
            "{decl}: expected CSS-wide explanation: {err}"
        );
    }
}

#[test]
fn contract_fmt_resolves_imported_styles_in_both_modes() {
    let app = super::diagnostics::App::new("format-imported-style");
    app.write(
        "styles.contract",
        "style Card:\n  padding=12\nstyle Private:\n  padding=8\n",
    );
    let source = "use { Card as Banner } from \"./styles.contract\"\n\ncomponent App:\n  view:\n    h1 (true ? \"Ready\" : \"Hidden\")  style=[Banner]\n";
    let run = |file: &std::path::Path, canonical: bool| {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_contract"));
        command.args(["fmt", "--stdout"]);
        if canonical {
            command.arg("--canonical");
        }
        command.arg(file).output().unwrap()
    };
    for canonical in [false, true] {
        let entry = app.write("app.contract", source);
        let output = run(&entry, canonical);
        assert!(output.status.success(), "{output:?}");
        let formatted = String::from_utf8(output.stdout).unwrap();
        assert!(formatted.contains("style=[Banner]"), "{formatted}");
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), source);
        let before = contract::compile_path(&entry).unwrap().encode();
        app.write("app.contract", &formatted);
        assert_eq!(contract::compile_path(&entry).unwrap().encode(), before);
        assert_eq!(run(&entry, canonical).stdout, formatted.as_bytes());

        for (text, name) in [
            (source.replace("Card as Banner", "Crad as Banner"), "Crad"),
            (
                source.replace("style=[Banner]", "style=[Private]"),
                "Private",
            ),
        ] {
            app.write("app.contract", &text);
            let output = run(&entry, canonical);
            assert!(!output.status.success(), "{output:?}");
            assert!(
                String::from_utf8_lossy(&output.stderr).contains(name),
                "{output:?}"
            );
        }
        let standalone = app.write(
            "standalone.contract",
            "component App:\n  view:\n    text \"Ready\" style=[Unknown]\n",
        );
        let output = run(&standalone, canonical);
        assert!(!output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stderr).contains("[syntax-unknown-style]"));
    }
}
