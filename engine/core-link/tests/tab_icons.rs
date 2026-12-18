#[test]
fn native_tabs_accept_bundled_png_icons() {
    let source = r#"routes nav
  tab home "/"
  tab saved "/saved"
component App
  action pick(name: string)
    nav = select(nav, name)
  view
    row role="tablist"
      button role="tab" press=pick("home")
        image "symbol:house" alt=""
        text "Home"
      button role="tab" press=pick("saved")
        image "symbol:star" alt=""
        text "Saved"
"#;
    for (icon, native) in [
        ("symbol:house", true),
        ("assets/icons/home.png", true),
        ("assets/icons/home.jpg", false),
        ("assets/../home.png", false),
        ("https://example.org/home.png", false),
    ] {
        let plan = contract::compile(&source.replace("symbol:house", icon)).unwrap();
        assert_eq!(
            exact_core_link::plan_uses_native_tab_bar(&plan),
            native,
            "{icon}"
        );
    }
}
