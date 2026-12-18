//! The dialog transaction ships its popover stack only where a popover can be open when the
//! dialog opens (`popovers`): a node with a `popover`, or a fragment in a host's document.
use super::*;

/// Every spelling of the popover stack, as the helper and the turn hooks print it, with the fact
/// that admits it.
const GATED: (&str, [&str; 9]) = (
    "popovers",
    [
        "const pStack=new Map();",
        "addEventListener('beforetoggle',",
        "function prepareDialogs(o,p){",
        "document.querySelectorAll('[popover]:popover-open')",
        "function restoreDialogs(f,p){",
        "q.showPopover(",
        "_po=[]",
        "prepareDialogs(_d,_po)",
        "restoreDialogs(_df,_po)",
    ],
);

/// The spellings a script gets wrong against its fact: shipped while the fact is false, or
/// missing while it is true.
fn misplaced(script: &str, admitted: bool) -> Vec<&'static str> {
    GATED
        .1
        .into_iter()
        .filter(|spelling| script.contains(spelling) != admitted)
        .collect()
}

/// A dialog a refused turn can open, beside `view`.
fn source(view: &str) -> String {
    format!(
        "component App\n  state count = 0\n  action reveal\n    count = count + 1\n    showModal(\"confirm\")\n  view\n    column\n      button press=reveal testId=\"reveal\"\n        text \"Reveal\"\n      dialog id=\"confirm\" max-width=\"none\" max-height=\"none\"\n        text \"Confirm\"\n{view}"
    )
}

fn published(source: &str, development: bool, fragment: Option<&str>) -> String {
    let dir = tempfile::tempdir().unwrap();
    let manifest = serde_json::json!({
        "name": "Dialog popovers",
        "app": {"id": "dev.exact.fixture.dialog-popovers", "name": "Dialog popovers"},
    });
    std::fs::write(dir.path().join("app.json"), manifest.to_string()).unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    let result = crate::build(&crate::Build {
        app: dir.path().into(),
        out: dir.path().join("site"),
        development,
        fragment: fragment.map(Into::into),
    });
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    std::fs::read_to_string(dir.path().join("site/index.html")).unwrap()
}

#[test]
fn dialog_can_clear_both_browser_size_limits() {
    let page = published(&source(""), false, None);
    assert!(page.contains("max-width:none;"));
    assert!(page.contains("max-height:none;"));
}

/// A dialog page with no popover ships none of the stack, nor does one whose menu is not a
/// popover; a `popover` on any node, or a fragment build, ships all of it, in release and
/// development.
#[test]
fn seeded_popover_stack_ships_only_with_a_popover_source() {
    let bare = source("");
    let pages = [
        (bare.clone(), None, false),
        // A menu is in the top layer only as a popover.
        (
            source("      column role=\"menu\"\n        text \"Menu\"\n"),
            None,
            false,
        ),
        (
            source("      column popover=\"auto\" role=\"menu\"\n        text \"Menu\"\n"),
            None,
            true,
        ),
        (bare, Some("embed"), true),
    ];
    for (source, fragment, admitted) in &pages {
        let compiled = contract::compile(source).unwrap();
        let plan = Plan::new(&compiled);
        assert!(transactional(&plan), "{source}");
        assert_eq!(popovers(&plan, fragment.is_some()), *admitted, "{source}");
        for development in [false, true] {
            let html = published(source, development, *fragment);
            assert_eq!(
                misplaced(&html, *admitted),
                Vec::<&str>::new(),
                "{} {source} {fragment:?} development={development}",
                GATED.0
            );
        }
    }
}

/// The same check refuses the stack forced onto a page without a popover, and the stack
/// dropped from a page with one, through the hooks and helper a page's script is written from.
#[test]
fn seeded_popover_stack_refuses_a_forced_fact() {
    let script = |source: &str, popovers: bool| {
        let compiled = contract::compile(source).unwrap();
        let plan = Plan::new(&compiled);
        let template = turn_template(&plan, include_str!("mutation.js"), popovers).unwrap();
        wire(&plan, template, false, popovers, false).unwrap()
    };
    let bare = source("");
    let menu = source("      column popover=\"auto\" role=\"menu\"\n        text \"Menu\"\n");
    assert_eq!(misplaced(&script(&bare, false), false), Vec::<&str>::new());
    assert_eq!(misplaced(&script(&menu, true), true), Vec::<&str>::new());
    // Seed: the stack emitted on a popover-free page.
    assert_eq!(misplaced(&script(&bare, true), false), GATED.1);
    // Seed: the stack dropped from a page with a popover.
    assert_eq!(misplaced(&script(&menu, false), true), GATED.1);
}
