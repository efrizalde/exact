use super::*;

#[test]
fn seeded_popover_needs_a_supported_invoker_before_stamping() {
    let app = TempDir::new().unwrap();
    write_hello_app(
        app.path(),
        serde_json::json!({"app":{"id":"com.example.menu","name":"Menu"}}),
    );
    let menu = r#"routes nav:
  home "/"
component App:
  state picked = false
  action pick:
    picked = true
  view:
    main:
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          header:
            h2 "Page"
            row role="group":
              button "Add" popovertarget="picker"
          column id="picker" popover="auto" role="menu":
            button "Photo" press=pick popovertarget="picker" popovertargetaction="hide"
"#;
    for sdk in [SdkTarget::Simulator, SdkTarget::Device] {
        let manifest = HostPackManifest::default_for(sdk);
        let inspect = |source: &str| {
            fs::write(app.path().join("app.contract"), source).unwrap();
            classify(&ClassifyRequest {
                app_dir: app.path(),
                overrides: Default::default(),
                sdk,
                host_target: Target::LinuxX64,
                host_env: HostEnvironment::default(),
                development_host: Some(DevelopmentHost {
                    manifest: &manifest,
                    part_pin: None,
                }),
            })
            .unwrap()
        };
        let valid = inspect(menu);
        assert!(valid.stampable, "{sdk:?} {:?}", valid.native_reasons);
        let body = menu.replace("header:", "column:");
        for invalid in [
            body.replace(
                "button \"Add\" popovertarget",
                "button \"Add\" press=pick contextmenu=pick contextPopover",
            ),
            body,
            menu.replace("action=\"hide\"", "action=\"show\""),
        ] {
            let result = inspect(&invalid);
            assert!(
                !result.stampable && !result.module_link,
                "{sdk:?} {invalid}"
            );
            assert!(
                result
                    .native_reasons
                    .iter()
                    .any(|r| r.kind == "uikit_popover_unsupported"),
                "{:?}",
                result.native_reasons
            );
        }
    }
}
