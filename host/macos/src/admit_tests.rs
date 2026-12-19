use crate::admit::*;

#[test]
fn macos_refuses_pull_to_refresh_even_when_unrelated_styling_enables_native_hints() {
    let source = r#"component App
  state count = 0
  action tick
    count = count + 1
  view
    scroll refresh=tick opacity=0.9 height=200
      text `${count}`
"#;
    let plan = contract::compile(source).expect("compile pull-to-refresh contract");
    let dir = tempfile::tempdir().expect("tempdir");
    let refusals = admit_plan(&plan, dir.path(), false)
        .expect_err("macOS must refuse <scroll refresh=tick opacity=0.9>");
    assert!(
        refusals
            .iter()
            .any(|r| r.key.as_deref() == Some("host.macos.pull-to-refresh")),
        "expected host.macos.pull-to-refresh refusal, got {refusals:?}"
    );
}

/// A standalone AppKit product links the placement consumer and admits a list that opens at
/// its end; a shared host has no consumer and refuses it. Following needs no consumer
/// (LLP 1172.002.001).
#[test]
fn macos_admits_an_end_start_only_where_the_placement_consumer_is_linked() {
    let source = |option: &str| {
        format!(
            "component App\n  view\n    list virtualized=true listStyle=\"none\" height=200 {option}\n      for i in range(40) key=i\n        row height=40\n          text `Row ${{i}}`\n"
        )
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let refused = |refusals: &[MacosAdmissionRefusal]| {
        refusals
            .iter()
            .any(|r| r.key.as_deref() == Some("list.window-policy"))
    };
    let end = contract::compile(&source("scroll-start=\"end\"")).unwrap();
    let follow = contract::compile(&source("scrollFollowEnd=true")).unwrap();
    admit_plan(&end, dir.path(), false).expect("a standalone product links the consumer");
    let shared = admit_plan(&end, dir.path(), true).expect_err("a shared host has no consumer");
    assert!(refused(&shared), "{shared:?}");
    admit_plan(&follow, dir.path(), false).expect("following needs no consumer");
    if let Err(refusals) = admit_plan(&follow, dir.path(), true) {
        assert!(!refused(&refusals), "{refusals:?}");
    }
    // `exact check macos` and `exact build macos` decide on the same selection.
    for release in [false, true] {
        let config = crate::MacosAppConfig::defaults_for("End");
        let mut selected = crate::build::select_for_plan(&end, &config, release);
        assert!(crate::links_optional::list_placement_prefix(&selected).is_some());
        selected.origin = true;
        assert!(crate::links_optional::list_placement_prefix(&selected).is_none());
    }
    assert!(check_list_placement(&end, true).is_ok());
    let refusal = check_list_placement(&end, false).unwrap_err();
    assert!(refusal.message.contains("scroll-start=\"start\""));
    assert!(check_list_placement(&follow, false).is_ok());
}
