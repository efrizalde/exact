use super::*;

#[test]
fn system_scheme_selects_an_appkit_sample_without_inset_reads() {
    for (field, ty, reads) in [
        ("prefersColorScheme", "string", true),
        ("prefersContrast", "string", false),
        ("width", "number", false),
    ] {
        let plan = contract::compile(&format!(
            r#"type Sample = {{ {field}: {ty} }}
component App:
  resource vp = exactViewport() as shape Sample
  state rows = range(80)
  view:
    column:
      text `${{vp.{field}}}`
      list virtualized=true width=240 height=200 estimated-item-height=40:
        for i in rows key=`r${{i}}`:
          row height=40:
            text `Message ${{i}}`
"#
        ))
        .unwrap();
        for worker in [false, true] {
            let mut config = MacosAppConfig::defaults_for("Scheme");
            config.worker_engine = worker;
            let selected = select_for_plan(&plan, &config, true);
            assert_eq!(selected.worker_engine, worker);
            assert_eq!(selected.viewport, reads, "{field}");
            let (header, swift) = emit_links(&selected);
            let prefix = if worker {
                "exact_worker_"
            } else {
                "exact_clock_shown_"
            };
            let entry = format!("{prefix}resize_with_window_insets_and_scheme");
            assert_eq!(header.contains(&entry), reads);
            assert_eq!(swift.contains(&entry), reads);
            assert_eq!(swift.contains("NSApp.observe("), reads);
            assert_eq!(swift.contains("guard app.appearance == nil"), reads);
        }
    }
}

#[test]
fn plain_window_edges_link_the_scheme_observer_only_for_a_scheme_read() {
    let mut config = MacosAppConfig::defaults_for("Window");
    config.worker_engine = false;
    for field in ["prefersContrast", "prefersColorScheme"] {
        let plan = contract::compile(&format!(
            r#"type Sample = {{ {field}: string }}
component App:
  resource vp = exactViewport() as shape Sample
  view:
    text vp.{field} height="var(--exact-window-content-safe-area-inset-top, 1px)"
"#
        ))
        .unwrap();
        let selected = select_for_plan(&plan, &config, true);
        assert!(selected.window_content_insets && selected.captured.is_none());
        let (header, swift) = emit_links(&selected);
        let reads = field == "prefersColorScheme";
        let entry = if reads {
            "exact_session_resize_with_window_insets_and_scheme"
        } else {
            "exact_session_resize_with_window_insets"
        };
        assert!(header.contains(&format!("int32_t {entry}(")));
        assert!(swift.contains(&format!("private let reportWindowInsets = {entry}\n")));
        assert_eq!(swift.contains("NSApp.observe("), reads);
        assert_eq!(swift.contains("var dark: Bool?"), reads);
    }
}

#[test]
fn shared_windows_defer_both_open_paths_for_the_first_scheme() {
    let mut config = MacosAppConfig::defaults_for("Windows");
    for field in ["prefersColorScheme", "prefersContrast"] {
        let plan = contract::compile(&format!(
            r#"type Sample = {{ {field}: string }}
routes nav:
  home "/"
  note "/note" window=reuse
component App:
  resource vp = exactViewport() as shape Sample
  view:
    column:
      text vp.{field}
      list virtualized=true height=200:
        for i in range(80) key=i:
          text i
"#
        ))
        .unwrap();
        for worker in [false, true] {
            config.worker_engine = worker;
            let selected = select_for_plan(&plan, &config, true);
            assert!(selected.multi_window && selected.captured.is_some());
            assert_eq!(selected.worker_engine, worker);
            let (_, swift) = emit_links(&selected);
            let eager = !worker && field != "prefersColorScheme";
            assert!(swift.contains(&format!("let macWindowOpensAtCreation = {eager}")));
            if !worker {
                assert!(swift.contains("macWindowOpensAtCreation ? Array(url.utf8) : []"));
                assert!(swift.contains("appLinks(macWindowOpensAtCreation)"));
            }
        }
    }
    let session = include_str!("../../swift/SessionView.swift");
    assert!(session.contains("if appHandle == nil || !macWindowOpensAtCreation {"));
}
