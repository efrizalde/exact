use super::*;

#[test]
fn landmark_activity_updates_the_native_symbol_without_replacing_the_button() {
    let plan = compile(
        r##"component App:
  state checked = false
  action toggle:
    checked = !checked
  view:
    main:
      button appearance="auto" press=toggle aria-label="Hike" testId="hike":
        image (checked ? "symbol:select-fill" : "symbol:circle") testId="status"
          -exact-symbol-rendering=(checked ? "palette" : "monochrome")
          -exact-symbol-palette="#ffffff -exact-system-indigo"
      button press=toggle display="flex" align-items="center" text-align="start" testId="activity":
        text "Hike" flex=1
        image (checked ? "symbol:select-fill" : "symbol:circle") font="-exact-title1" color="-exact-system-gray" testId="customStatus"
          -exact-symbol-rendering=(checked ? "palette" : "monochrome")
          -exact-symbol-palette="#ffffff -exact-system-indigo"
      image "symbol:select-fill" testId="colors" -exact-symbol-rendering="palette"
        -exact-symbol-palette=(checked ? "white blue" : "white red")
      image "symbol:sf/checkmark.circle.fill" testId="same"
        -exact-symbol-rendering=(checked ? "palette" : "hierarchical")
        -exact-symbol-palette="light-dark(#222, #eee) transparent #112233"
"##,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let node = node_id(&mut engine, "hike");
    let status = node_id(&mut engine, "status");
    let same = node_id(&mut engine, "same");
    let colors = node_id(&mut engine, "colors");
    for turn in 0..3 {
        if turn != 0 {
            engine.post(exact_engine_api::Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        sync_snapshot(&mut engine, &mut scene);
        let (images, _) = engine.image_and_vector_rows().unwrap();
        let row = |id| images.iter().find(|i| i.node == id).unwrap();
        assert_eq!(node_id(&mut engine, "hike"), node);
        let second = if turn == 1 { 0x0000ffff } else { 0xff0000ff };
        assert_eq!(
            row(colors).palette.as_ref().unwrap()[1],
            [second, second, 0]
        );
        assert_eq!(row(colors).source, row(same).source);
        #[cfg(exact_canvas_images)]
        {
            let (style, _) = scene.row::<exact_scene::ImageStyle>(colors).unwrap();
            assert_eq!([style.palette_2_light, style.palette_2_dark], [second; 2]);
        }
        let custom = node_id(&mut engine, "customStatus");
        assert_eq!(row(custom).palette, row(status).palette);
        assert!(
            row(custom).tint_role.is_some() || row(custom).tint.is_some_and(|c| c[0] & 255 != 0),
            "a named gray must not turn into transparent RGBA"
        );
        assert_eq!(row(custom).source, row(status).source);
        assert_eq!(
            row(status).source,
            if turn == 1 {
                "checkmark.circle.fill"
            } else {
                "circle"
            }
        );
        assert_eq!(row(same).source, "checkmark.circle.fill");
        assert_eq!(row(status).symbol_rendering, if turn == 1 { 2 } else { 0 });
        assert_eq!(row(same).symbol_rendering, if turn == 1 { 2 } else { 1 });
        if turn == 1 {
            let colors = row(status).palette.as_deref().unwrap();
            assert_eq!(colors.len(), 2);
            assert_eq!(colors[0], [0xffffffff, 0xffffffff, 0]);
            assert_ne!(colors[1][2], 0);
            assert_eq!(
                row(same).palette.as_deref().unwrap(),
                &[
                    [0x222222ff, 0xeeeeeeff, 0],
                    [0, 0, 0],
                    [0x112233ff, 0x112233ff, 0]
                ]
            );
        } else {
            assert!(row(same).palette.is_none() && row(status).palette.is_none());
        }
        #[cfg(exact_canvas_images)]
        for id in [same, status] {
            let expected = row(id);
            let style = scene.row::<exact_scene::ImageStyle>(id).map(|(r, _)| r);
            assert_eq!(
                style.map_or(0, |r| r.symbol_rendering),
                expected.symbol_rendering
            );
            assert_eq!(
                style.map_or(0, |r| r.palette_count),
                expected.palette.as_deref().unwrap_or_default().len() as u32
            );
        }
    }
}

#[cfg(exact_canvas_images)]
#[test]
fn native_button_caption_keeps_the_symbol_and_title_fonts_separate() {
    let plan = compile(
        r#"
component App:
  state show = true
  action toggle:
    show = !show
  view:
    main:
      button press=toggle buttonStyle="filled" testId="trail":
        image (show ? "symbol:sf/map.fill" : "symbol:close") font-size=24 font-weight=700 testId="mark"
        text "Trail" font-size=14 font-weight=400 testId="title"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.set_native_button_sizing(true);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let node = node_id(&mut engine, "trail");
    for turn in 0..3 {
        if turn != 0 {
            engine.post(exact_engine_api::Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
        }
        for (id, size, weight) in [("title", 14., 400), ("mark", 24., 700)] {
            let child = node_id(&mut engine, id);
            assert_eq!(
                scene.row::<exact_scene::Font>(child).map(|(f, _)| f.size),
                Some(size),
                "{id}"
            );
            assert_eq!(
                scene
                    .row::<exact_scene::TextStyle>(child)
                    .map(|(s, _)| s.weight),
                Some(weight),
                "{id}"
            );
        }
    }
}

#[cfg(exact_canvas_images)]
#[test]
fn standalone_symbol_publishes_the_requested_point_size() {
    let plan = compile(
        r#"
component App:
  state large = true
  action toggle:
    large = !large
  view:
    main:
      button press=toggle testId="resize":
        text "Resize"
      image "symbol:sf/hexagon.fill" font-size=(large ? 48 : 24) font-weight=(large ? 500 : 700) testId="badge"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    for (turn, expected) in [48., 24., 48.].into_iter().enumerate() {
        if turn != 0 {
            let node = node_id(&mut engine, "resize");
            engine.post(exact_engine_api::Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        sync_snapshot(&mut engine, &mut scene);
        let badge = node_id(&mut engine, "badge");
        assert_eq!(
            scene.row::<exact_scene::Font>(badge).map(|(f, _)| f.size),
            Some(expected)
        );
        assert_eq!(
            scene
                .row::<exact_scene::TextStyle>(badge)
                .map(|(row, _)| row.weight),
            Some(if turn == 1 { 700 } else { 500 })
        );
    }
}

#[test]
fn symbol_tint_belongs_to_the_native_button_face() {
    let plan = compile(
        r##"
component App:
  state show = true
  action toggle:
    show = !show
  view:
    main:
      button press=toggle aria-label="Toggle" testId="trail":
        image "symbol:sf/map.fill" -exact-tint-color=(show ? "light-dark(#ff0055, #00ff55)" : "#123456") testId="mark"
      button press=toggle aria-label="Close" color="light-dark(#aa0099, #004466)":
        image "symbol:close" testId="automatic"
      button press=toggle aria-label="Back":
        image "symbol:close" -exact-tint-color="currentcolor" testId="current"
      button press=toggle aria-label="Cancel" color="light-dark(#aa0099, #004466)":
        image "symbol:close" -exact-tint-color="currentcolor" testId="inherited"
      button press=toggle appearance="none" aria-label="Dismiss":
        image "symbol:close" color="#123456" -exact-tint-color="blue" testId="custom"
      image "symbol:close" color="#123456" -exact-tint-color="blue" testId="single"
"##,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.set_native_button_sizing(true);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let node = node_id(&mut engine, "trail");
    for turn in 0..3 {
        if turn != 0 {
            engine.post(exact_engine_api::Event::Press { node });
            assert_eq!(engine.run(), Verdict::Accepted);
        }
        sync_snapshot(&mut engine, &mut scene);
        let plain = Some([0x123456ff; 2]);
        let mark = if turn != 1 {
            Some([0xff0055ff, 0x00ff55ff])
        } else {
            plain
        };
        let (images, _) = engine.image_and_vector_rows().unwrap();
        for (id, tint) in [
            ("mark", mark),
            ("automatic", None),
            ("current", None),
            ("inherited", Some([0xaa0099ff, 0x004466ff])),
            ("single", plain),
            ("custom", plain),
        ] {
            let child = node_id(&mut engine, id);
            let image = images.iter().find(|i| i.node == child).unwrap();
            assert_eq!(image.tint, tint, "{id}");
            #[cfg(exact_canvas_images)]
            assert_eq!(
                scene
                    .row::<exact_scene::ImageStyle>(child)
                    .map(|(s, _)| (s.tint, [s.light, s.dark])),
                tint.map(|t| (1, t)),
                "{id}"
            );
        }
    }
}

#[test]
fn a_native_button_owns_its_only_conditional_region() {
    let plan = compile(
        r#"component App:
  state visible = true
  action toggle:
    visible = !visible
  view:
    row:
      button press=toggle testId="park":
        if visible:
          image "symbol:star-fill" testId="star"
        text "Park" font-size=14 testId="title"
      text "Next" testId="next"
"#,
    );
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.set_native_button_sizing(true);
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let node = node_id(&mut engine, "park");
    let generation = scene.item(node).unwrap().node.generation;
    let title = node_id(&mut engine, "title");
    let plain = node_frame(&mut engine, &scene, "park").2;
    for _ in 0..2 {
        let star = node_id(&mut engine, "star");
        let item = scene.item(node).unwrap();
        assert_eq!(item.node.generation, generation);
        assert_eq!(&item.children[..], &[star, title]);
        assert_eq!(node_frame(&mut engine, &scene, "star").2, 0.);
        let report = exact_image_api::ImageSize {
            session: scene.header.session,
            revision: scene.header.revision,
            node: star,
            generation: scene.item(star).unwrap().node.generation,
            source: "star.fill".into(),
            width: 112.,
            height: 40.,
        };
        assert_eq!(engine.image_sizes(&[report.clone()]), Verdict::Accepted);
        sync_snapshot(&mut engine, &mut scene);
        assert_eq!(node_frame(&mut engine, &scene, "next").0, 112.);
        for hidden in [true, false] {
            assert_eq!(
                engine.post(exact_engine_api::Event::Press { node }),
                Verdict::Queued
            );
            assert_eq!(engine.run(), Verdict::Accepted);
            sync_snapshot(&mut engine, &mut scene);
            assert_eq!(node_id(&mut engine, "park"), node);
            assert_eq!(node_frame(&mut engine, &scene, "next").0, plain);
            if hidden {
                assert_eq!(&scene.item(node).unwrap().children[..], &[title]);
                assert!(scene.item(star).is_none());
            }
            assert_eq!(engine.image_sizes(&[report.clone()]), Verdict::Dropped);
        }
    }
}

#[test]
fn landmark_activity_selects_symbol_paint_per_keyed_row() {
    let plan = compile(
        r##"fn tasks() -> string[] = ["photo", "read"]
fn isDone(p: string, a: string, checked: string[]) -> bool = (p == "a" ? ["photo"] : ["read"]).includes(a) != checked.includes(`${p}:${a}`)

component App:
  state places: string[] = ["a", "b"]
  state checked: string[] = []
  state open = false
  action show:
    open = !open
  action check(id: string, a: string):
    let k = `${id}:${a}`
    checked = checked.includes(k) ? checked.filter((x) => x != k) : checked.concat([k])
  view:
    main:
      button "Show" press=show testId="show"
      for p in places key=p:
        if open:
          column:
            for a in tasks() key=a:
              button press=check(p, a) display="flex" align-items="center" testId=`task-${p}-${a}`:
                text a flex=1
                image (isDone(p, a, checked) ? "symbol:select-fill" : "symbol:circle") testId=`symbol-${p}-${a}`
                  color="-exact-system-gray"
                  -exact-symbol-rendering=(isDone(p, a, checked) ? "palette" : "monochrome")
                  -exact-symbol-palette=(checked.includes(`${p}:${a}`) ? "white blue" : "white red")
"##,
    );
    // The general engine can parse a mode at runtime even if a native product
    // omitted its alternatives. Check both generated parsers as well.
    for emit in [exact_core_link::emit_uikit, exact_core_link::emit_appkit] {
        let links = emit(&plan, true, true, true, true).unwrap();
        assert!(links.contains("symbol_rendering(2)") && links.contains("symbol_rendering(0)"));
        assert_eq!(links.matches("Palette(vec!").count(), 2);
    }
    let mut engine = CoreEngine::new(&plan, 1, host(sample_at(402., 874.).viewport())).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    sync_snapshot(&mut engine, &mut scene);
    let mut mounted = None;
    for (action, modes) in [
        ("show", [2, 0, 0, 2]),
        ("task-a-photo", [0, 0, 0, 2]),
        ("task-b-photo", [0, 0, 2, 2]),
        ("task-a-photo", [2, 0, 2, 2]),
    ] {
        let node = node_id(&mut engine, action);
        engine.post(exact_engine_api::Event::Press { node });
        assert_eq!(engine.run(), Verdict::Accepted, "{action}");
        sync_snapshot(&mut engine, &mut scene);
        let (images, _) = engine.image_and_vector_rows().unwrap();
        let mut current = Vec::new();
        for (key, mode) in ["a-photo", "a-read", "b-photo", "b-read"]
            .into_iter()
            .zip(modes)
        {
            let id = node_id(&mut engine, &format!("symbol-{key}"));
            current.push(id);
            let row = images.iter().find(|r| r.node == id).unwrap();
            assert_eq!(row.symbol_rendering, mode, "{key} after {action}");
            if mode == 2 {
                let ink = if key == "b-photo" {
                    0x0000ffff
                } else {
                    0xff0000ff
                };
                assert_eq!(row.palette.as_ref().unwrap()[1], [ink, ink, 0]);
                assert_eq!(row.source, "checkmark.circle.fill");
            } else {
                assert!(row.palette.is_none());
                assert_eq!(row.source, "circle");
            }
        }
        assert_eq!(*mounted.get_or_insert_with(|| current.clone()), current);
    }
}
