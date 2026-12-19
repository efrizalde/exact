use super::*;
use exact_core_plan::StyleColumn;
use exact_engine_api::Event;

#[test]
fn accessibility_text_size_follows_the_ios_host_at_boot_and_on_both_resize_paths() {
    let plan = compile(
        r#"type Media = { accessibilityTextSize: bool }
component App:
  resource media = exactViewport() as shape Media
  action pin:
    setRootFontSize(16)
  view:
    column:
      text (media.accessibilityTextSize ? "large" : "standard") testId="size"
      button "Pin" testId="pin" press=pin
"#,
    );
    for column in [StyleColumn::Ios, StyleColumn::Web] {
        let mut sample = sample_at(390., 844.);
        sample.font = 28.;
        let mut inputs = host(sample.viewport());
        inputs.column = column;
        let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        let large = if column == StyleColumn::Ios {
            "large"
        } else {
            "standard"
        };
        let mut check = |engine: &mut CoreEngine, expected| {
            sync_snapshot(engine, &mut scene);
            assert_eq!(node_text(engine, &scene, "size"), expected);
        };
        check(&mut engine, large);
        let node = node_id(&mut engine, "pin");
        assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        check(&mut engine, large);
        for full in [false, true] {
            for (font, expected) in [
                (23., "standard"),
                (27.99, "standard"),
                (28., large),
                (53., large),
                (17., "standard"),
            ] {
                sample.font = font;
                let result = if full {
                    engine.resize_with_sample(sample)
                } else {
                    engine.resize(sample.viewport())
                };
                assert_eq!(result, Verdict::Accepted);
                check(&mut engine, expected);
            }
        }
    }
}

#[test]
fn a_refused_change_keeps_the_last_dynamic_type_category() {
    // Large text wraps to twelve lines, exceeding the layout coordinate range.
    let plan = compile(
        r#"type Media = { accessibilityTextSize: bool }
component App:
  resource media = exactViewport() as shape Media
  view:
    text (media.accessibilityTextSize ? "abcdefghijkl" : "x") font-size=3000000 testId="size"
"#,
    );
    let mut sample = sample_at(390., 844.);
    let mut inputs = host(sample.viewport());
    inputs.column = StyleColumn::Ios;
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    assert_eq!(node_text(&mut engine, &scene, "size"), "x");
    let initial = engine.viewport_sample();
    sample.font = 28.;
    // A stale sample would skip refreshing the resource on the next attempt.
    for full in [false, false, true, true] {
        let verdict = if full {
            engine.resize_with_sample(sample)
        } else {
            engine.resize(sample.viewport())
        };
        assert_eq!(verdict, Verdict::CommitRefused);
        assert_eq!(engine.viewport_sample(), initial);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

const SHEET: &str = r#"component App:
  view:
    column:
      button "Open" command="show-modal" commandfor="sheet" testId="open"
      dialog id="sheet" width="100%" testId="sheet":
        header testId="header":
          text "Another Agent" role="heading" aria-level=2 testId="title"
        column padding=20 testId="body":
          button "Close" command="close" commandfor="sheet" testId="close"
"#;

#[test]
fn plain_dialog_header_centres_its_heading_and_grows_with_text() {
    for detents in [
        "",
        #[cfg(exact_native)]
        "medium large",
        #[cfg(exact_native)]
        "240",
    ] {
        let source = if detents.is_empty() {
            SHEET.to_owned()
        } else {
            SHEET.replace(
                "dialog id",
                &format!("dialog navigationDetent=\"{detents}\" id"),
            )
        };
        let plan = compile(&source);
        let mut inputs = host(sample_at(320., 568.).viewport());
        inputs.column = StyleColumn::Ios;
        let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        for (width, font) in [(320., 16.), (320., 53.), (280., 40.), (390., 17.)] {
            let mut sample = sample_at(width, 568.);
            sample.font = font;
            if font != 16. {
                assert_eq!(engine.resize(sample.viewport()), Verdict::Accepted);
            }
            sync_snapshot(&mut engine, &mut scene);
            let sheet = node_frame(&mut engine, &scene, "sheet");
            let header = node_frame(&mut engine, &scene, "header");
            let title = node_frame(&mut engine, &scene, "title");
            let body = node_frame(&mut engine, &scene, "body");
            #[cfg(exact_native)]
            if !detents.is_empty() {
                let id = node_id(&mut engine, "sheet");
                let (row, value) = scene.row::<exact_scene::Dialog>(id).unwrap();
                assert_eq!((row.kind, row.has_detents, value.as_str()), (1, 1, detents));
            }
            assert_eq!(header, (0., 0., width, (title.3 + 24.).max(56.)));
            assert_eq!(title.0 * 2. + title.2, width);
            assert_eq!(title.1 * 2. + title.3, header.3);
            assert!(title.0 >= 20.);
            assert_eq!(title.3 > 56., font >= 40.);
            let id = node_id(&mut engine, "title");
            let alignment = scene
                .row::<exact_scene::TextStyle>(id)
                .map(|(s, _)| s.alignment);
            assert_eq!(alignment, Some(2), "centre each line of the heading");
            assert_eq!(body.1, header.3);
            assert_eq!(sheet.3, body.1 + body.3);
        }
    }
}

#[test]
fn plain_dialog_header_survives_remount_and_respects_authored_layout() {
    let plan = compile(
        r#"style Custom:
  padding=7
component App:
  state visible = true
  action toggle:
    visible = !visible
  view:
    column:
      button "Toggle" press=toggle testId="toggle"
      if visible:
        dialog id="plain" width="100%":
          header:
            text "Title" role="heading" testId="plain"
        dialog id="custom" width="100%":
          header class=Custom:
            text "Title" role="heading" testId="custom"
        dialog id="actions" width="100%":
          header:
            text "Title" role="heading" testId="actions"
            button "Close" command="close" commandfor="actions"
"#,
    );
    for column in [StyleColumn::Ios, StyleColumn::Web] {
        let mut inputs = host(sample_at(320., 568.).viewport());
        inputs.column = column;
        let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        for step in 0..3 {
            if step > 0 {
                let node = node_id(&mut engine, "toggle");
                assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
                assert_eq!(engine.run(), Verdict::Accepted);
            }
            sync_snapshot(&mut engine, &mut scene);
            if step == 1 {
                let title = engine
                    .sync(Question::Find {
                        test_id: "plain".into(),
                    })
                    .unwrap();
                assert!(matches!(title, Answered::Node(None)));
            } else {
                let mut frame = |name| node_frame(&mut engine, &scene, name);
                assert_eq!(frame("custom").0, 7.);
                assert_eq!(frame("actions").0, 0.);
                assert_eq!(frame("plain").0 >= 20., column == StyleColumn::Ios);
            }
        }
    }
}
