use exact_macos::build::{emit_links, select_for_plan};
use exact_macos::MacosAppConfig;

#[test]
fn display_none_uses_the_scene_bit_without_a_router_or_dialog_host() {
    let plan = contract::compile(
        r#"component App:
  view:
    input aria-label="Hidden field" display="none"
"#,
    )
    .unwrap();
    let config = MacosAppConfig::parse_json("{}", "sample").unwrap();
    let selected = select_for_plan(&plan, &config, true);
    assert!(!selected.router && !selected.dialogs);
    let (_, swift) = emit_links(&selected);
    let mask = format!(
        "let macDisplayNoneMask: UInt32 = {}",
        exact_scene::state::DISPLAYNONE
    );
    assert!(swift.lines().any(|line| line == mask));
}
