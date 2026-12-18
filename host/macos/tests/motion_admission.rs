use std::fs;

#[test]
fn macos_refuses_press_feedback_and_unsupported_keyframes_even_with_opacity_and_box_shadow() {
    let press_src = r#"component App:
  view:
    column opacity=0.9 box-shadow="0 2px 6px rgba(0, 0, 0, 0.12)":
      button -exact-press-opacity=0.72:
        text "Tap"
"#;
    let anim_src = r#"keyframes fadeIn:
  from scale=0.5
  to opacity=1

component App:
  view:
    column opacity=0.9 box-shadow="0 2px 6px rgba(0, 0, 0, 0.12)":
      box animation="fadeIn 200ms linear forwards":
        text "Fade"
"#;
    let inert_src = r#"component App:
  view:
    column opacity=0.9 box-shadow="0 2px 6px rgba(0, 0, 0, 0.12)":
      box animation="none":
        button -exact-press-opacity=1:
          text "Inert"
"#;

    let tmp =
        std::env::temp_dir().join(format!("exact-macos-motion-refuse-{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let inert_plan = contract::compile(inert_src).unwrap();
    exact_macos::admit::admit_plan(&inert_plan, &tmp, false)
        .expect("static animation=none and -exact-press-opacity=1 must stay admitted on macOS");

    for (slug, src, key, needle) in [
        (
            "press",
            press_src,
            "host.macos.press-feedback",
            "Table::PressFeedback",
        ),
        (
            "anim",
            anim_src,
            "host.macos.keyframe-animations",
            "Table::KeyframeAnim",
        ),
    ] {
        let dir = tmp.join(slug);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("app.contract"), src).unwrap();
        let plan = contract::compile(src).unwrap();
        let refusals = exact_macos::admit::admit_plan(&plan, &dir, false).unwrap_err();
        assert!(
            refusals.iter().any(|r| r.key.as_deref() == Some(key)
                && r.message.contains(needle)
                && r.guidance
                    .as_deref()
                    .is_some_and(|g| g.ends_with("or target iOS") && !g.contains("/ web"))),
            "admit_plan({slug}) must refuse with key {key}, got: {refusals:?}"
        );
        // Admission is portable. Both build commands check the host SDK first.
        if !cfg!(target_os = "macos") {
            continue;
        }
        let build_err = exact_macos::build::build_app(&dir, &Default::default()).unwrap_err();
        assert!(
            build_err.contains(needle) && build_err.contains("fix:"),
            "build_app({slug}) must refuse fail-fast with {needle} + fix, got: {build_err}"
        );
        let dev_err =
            exact_macos::build::build_or_stamp_dev_host(&dir, &tmp.join("cache")).unwrap_err();
        assert!(
            dev_err.contains(needle) && dev_err.contains("fix:"),
            "build_or_stamp_dev_host({slug}) must refuse fail-fast with {needle} + fix, got: {dev_err}"
        );
    }

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn macos_plays_opacity_keyframes_only_when_selected() {
    use exact_macos::{
        build::{emit_links, select_for_plan},
        MacosAppConfig,
    };
    let source = r#"keyframes appear:
  from opacity=0
keyframes vanish:
  to opacity=0
component App:
  state returning = ["park"]
  view:
    column animation=(returning.includes("park") ? "appear 200ms ease both" : "none") -exact-exit-animation="vanish 350ms ease both":
      text "Card"
"#;
    let dir = tempfile::tempdir().unwrap();
    let config = MacosAppConfig::defaults_for("Favorites");
    for (src, expected) in [
        (source, true),
        (
            "component App:\n  view:\n    view animation=\"none\"\n",
            false,
        ),
    ] {
        let plan = contract::compile(src).unwrap();
        exact_macos::admit::admit_plan(&plan, dir.path(), false).unwrap();
        let (_, swift) = emit_links(&select_for_plan(&plan, &config, true));
        assert_eq!(swift.contains("enum MotionWire"), expected);
        assert_eq!(swift.contains("CAKeyframeAnimation"), expected);
    }
    let bad =
        contract::compile(&source.replace("from opacity=0", "from opacity=0 scale=0.5")).unwrap();
    let errors = exact_macos::admit::admit_plan(&bad, dir.path(), false).unwrap_err();
    assert!(errors
        .iter()
        .any(|r| r.key.as_deref() == Some("host.macos.keyframe-animations")));
}

#[test]
fn macos_admits_planar_rotate_and_translate_keyframes_only() {
    use exact_macos::{
        build::{emit_links, select_for_plan},
        MacosAppConfig,
    };
    let source = r#"keyframes spin:
  from rotate="0deg"
  to rotate="360deg"
keyframes toast:
  from opacity=0 translate="0px 8px"
  to opacity=1 translate="0px 0px"
keyframes away:
  to opacity=0 translate="0% 50%"
component App:
  view:
    column:
      view width=20 height=20 animation="spin 800ms linear infinite"
      view width=120 height=40 animation="toast 200ms ease-out both" -exact-exit-animation="away 150ms ease-in forwards"
"#;
    let dir = tempfile::tempdir().unwrap();
    let plan = contract::compile(source).unwrap();
    exact_macos::admit::admit_plan(&plan, dir.path(), false)
        .expect("planar rotate and translate keyframes must be admitted on macOS");
    let (_, swift) = emit_links(&select_for_plan(
        &plan,
        &MacosAppConfig::defaults_for("Motion"),
        true,
    ));
    assert!(
        swift.contains("CAValueFunction(name: .rotateZ)") && swift.contains("CAKeyframeAnimation")
    );
    for unsupported in [
        source.replace("from rotate=\"0deg\"", "from rotate=\"0deg\" scale=0.5"),
        source.replace("to opacity=0", "to opacity=0 background-color=\"red\""),
    ] {
        let plan = contract::compile(&unsupported).unwrap();
        let errors = exact_macos::admit::admit_plan(&plan, dir.path(), false).unwrap_err();
        assert!(errors
            .iter()
            .any(|r| r.key.as_deref() == Some("host.macos.keyframe-animations")));
    }
    // Keyframes carry only planar angles. Contract refuses an axis before any host.
    for axis in ["rotate=\"x 360deg\"", "transform=\"rotateX(360deg)\""] {
        let source = source.replace("rotate=\"360deg\"", axis);
        assert!(
            contract::compile(&source).is_err(),
            "{axis} must stay refused"
        );
    }
}
