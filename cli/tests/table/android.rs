use super::{finding, finding_sites, run};

#[test]
fn check_and_build_locate_unplayed_transitions_and_patterned_borders() {
    let source = r##"component App:
  state on = false
  action flip:
    on = !on
  view:
    column:
      button "Flip" press=flip
      view translate=(on ? "240px 0px" : "0px 0px") transition="translate 3000ms linear"
      view opacity=(on ? 0.1 : 1) transition="opacity 3000ms linear"
      view border-width=3 border-style="dashed" border-color="#ffffff"
      view scale=1.25 transition="scale 150ms ease"
      view transition="scale 150ms ease, opacity 1s linear"
      view border-top-style=(on ? "dotted" : "solid") border-top-color="#ffffff"
      view border="1px solid #ffffff"
      view border-left="1px dashed #ffffff"
"##;
    let files = [("app.contract", source.as_bytes())];
    for command in [
        "exact check android",
        "exact build android --profile app-drop --plan",
    ] {
        let (out, _) = run(command, &files);
        assert_eq!(out.exit_code, 1, "{command}");
        let check = |key, lines: &[usize], attr, fix: &str| {
            let sites = finding_sites(&out, key);
            assert_eq!(
                sites.iter().map(|s| s.1).collect::<Vec<_>>(),
                lines,
                "{key}"
            );
            let issue = finding(&out, key).unwrap();
            let range = issue.range.as_ref().unwrap();
            assert_eq!(&source[range.start..range.end], attr);
            assert!(issue.expected.as_deref().unwrap().contains(fix));
        };
        check(
            "host.android.transition.translate",
            &[8],
            "transition",
            "translate",
        );
        check(
            "host.android.transition.opacity",
            &[9, 12],
            "transition",
            "opacity",
        );
        check(
            "host.android.border-pattern",
            &[10, 13, 15],
            "border-style",
            "solid",
        );
    }
    let (ios, _) = run("exact check ios", &files);
    assert_eq!(ios.exit_code, 0, "{:?}", ios.findings);
}

#[test]
fn immediate_changes_and_scale_timing_pass() {
    let source = br##"component App:
  state on = false
  view:
    column:
      view translate=(on ? "240px 0px" : "0px 0px") opacity=(on ? 0.1 : 1)
      view scale=1.25 transition="scale 150ms ease" -exact-layout-transition="200ms linear"
      view transition="opacity 1s, opacity 0s, translate 0s"
      view transition="none" border-style=(on ? "solid" : "none") border-color="#ffffff"
"##;
    let (out, _) = run("exact check android", &[("app.contract", source)]);
    assert_eq!(out.exit_code, 0, "{:?}", out.findings);
}
