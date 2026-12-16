use super::*;

#[test]
fn seeded_modal_suspend_keeps_the_page_and_retires_the_dialog() {
    let mut visits = Visits::default();
    visits.change(true, false);
    let page = visits.active;
    visits.change(false, true);
    let dialog = visits.active;
    assert_eq!(visits.page, page);
    assert_ne!(dialog, page);
    visits.change(false, false);
    assert_eq!(visits.active, page);
    visits.change(false, true);
    assert_ne!(visits.active, dialog);
    visits.change(true, true);
    assert_ne!(visits.page, page);
    assert_ne!(visits.page, visits.active);
}

#[test]
fn seeded_button_owns_its_swatch_and_leaves_the_canvas_clear() {
    let plan = contract::compile(
        r##"component App:
  state count = 0
  action copy:
    count = count + 1
  view:
    button(testId="copy", appearance="none", press=copy, display="flex", width=150, height=50, background-color="#222420"):
      view(testId="swatch", width=24, height=24, background-color="#FF4F27")
      text("Copy")
"##,
    )
    .unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (200, 64)).unwrap();
    host.frame().unwrap();
    let (base, controls, _) = project(
        &host.surface(),
        None,
        Visits::default(),
        false,
        &HashMap::new(),
        Pictures::default(),
        #[cfg(feature = "world-trial")]
        &mut Receipt::default(),
    )
    .unwrap();
    let button = host.find("copy").unwrap();
    let dot = host.find("swatch").unwrap();
    let swatch = controls.iter().find(|c| c.target.node == dot).unwrap();
    assert_eq!(swatch.parent.unwrap().node, button);
    assert_eq!(swatch.background.unwrap().background_light, 0xff4f27ff);
    assert_eq!(base.frame.pixel(10, 10), base.frame.pixel(190, 10));
    assert_eq!(base.frame.pixels.len(), 1);
}

#[test]
fn seeded_background_reuses_only_identical_presented_pixels() {
    let frame = crate::Frame::new(2, 3, 0x123456ff);
    let fresh = background_bytes(&frame, None).unwrap();
    assert_eq!(fresh.len(), 4);
    assert_eq!(&fresh[0..4], &0xff123456_u32.to_ne_bytes());
    assert!(background_bytes(&frame, Some(&frame)).is_none());
    let mut changed = frame.clone();
    changed.pixels[5] ^= 1;
    let bytes = background_bytes(&changed, Some(&frame)).unwrap();
    assert_eq!(bytes.len(), 24);
    assert_eq!(&bytes[20..24], &0xff123457_u32.to_ne_bytes());
    let resized = crate::Frame::new(3, 2, 0x123456ff);
    assert_eq!(background_bytes(&resized, Some(&frame)).unwrap(), fresh);
}

#[cfg(feature = "canvas-trial")]
#[test]
fn seeded_canvas_keeps_controls_in_their_local_coordinates() {
    let plan = contract::compile(
        r#"component App:
  state count = 0
  action add:
    count = count + 1
  view:
    column padding=20:
      canvas surface=plot(count) width=200 height=100 testId="plot":
        column padding=8:
          button "Add" press=add testId="add"
"#,
    )
    .unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (260, 160)).unwrap();
    host.frame().unwrap();
    let map = host.find("plot").unwrap();
    let button = host.find("add").unwrap();
    let pixels = std::sync::Arc::new(api::Raster {
        width: 300,
        height: 150,
        rgba: vec![0; 300 * 150 * 4],
    });
    for bitmap in [None, Some(pixels)] {
        let pictures = Pictures {
            photos: HashMap::from([(map, raster::Photo::canvas(bitmap))]),
            ..Default::default()
        };
        let (_, controls, _) = project(
            &host.surface(),
            None,
            Visits::default(),
            false,
            &HashMap::new(),
            pictures,
            #[cfg(feature = "world-trial")]
            &mut Receipt::default(),
        )
        .unwrap();
        let owner = controls.iter().find(|c| c.target.node == map).unwrap();
        let child = controls.iter().find(|c| c.target.node == button).unwrap();
        assert!(owner.group && !owner.hidden);
        assert_eq!(child.parent, Some(owner.target));
        assert_eq!((owner.rect.x, owner.rect.y), (20, 20));
        assert_eq!((child.rect.x, child.rect.y), (8, 8));
        assert!(child.enabled && !child.hidden);
    }
}

#[test]
#[ignore = "requires a GTK display"]
fn seeded_ground_keeps_the_snapshot_node_and_paints_only_its_viewport() {
    gtk4::init().unwrap();
    let ground: Ground = glib::Object::new();
    let data = ground.imp();
    let mut frame = crate::Frame::new(3, 2, 0x123456ff);
    for solid in [true, false, true] {
        frame.pixels[5] = if solid { 0xff123456 } else { 0xffef9721 };
        let bytes = background_bytes(&frame, None).unwrap();
        let node = Ground::background(bytes, (3, 2)).unwrap();
        data.node.replace(Some(node.clone()));
        for _ in 0..2 {
            data.drawn.set(false);
            let snapshot = gtk4::Snapshot::new();
            data.snapshot(&snapshot);
            assert!(data.drawn.get());
            let shown = snapshot.to_node().unwrap();
            assert_eq!(shown.as_ptr(), node.as_ptr());
            let mut image = cairo::ImageSurface::create(cairo::Format::ARgb32, 4, 3).unwrap();
            shown.draw(&cairo::Context::new(&image).unwrap());
            let pixels = image.data().unwrap();
            for y in 0..3 {
                for x in 0..4 {
                    let i = 4 * (y * 4 + x);
                    let pixel = u32::from_ne_bytes(pixels[i..i + 4].try_into().unwrap());
                    assert_eq!(pixel, frame.pixel(x as i32, y as i32).unwrap_or(0));
                }
            }
        }
    }
}

#[test]
fn seeded_activation_only_marks_the_reply_to_an_accepted_press() {
    let plan = contract::compile(
        r#"component App:
  state n = 0
  action advance:
    n = n + 1
  view:
    button(testId="go", press=advance):
      text(`Next ${n}`)
"#,
    )
    .unwrap();
    let host: Host = Host::boot(plan, "/", (), (), (240, 96)).unwrap();
    let node = host.find("go").unwrap();
    let target = Target {
        visit: 1,
        node,
        generation: host
            .surface()
            .view
            .snapshot
            .item(node)
            .unwrap()
            .node
            .generation,
    };
    let (input, events) = mpsc::channel();
    let (frames, mut sent) = unbounded();
    for action in [
        Action::Presented(1),
        Action::Press(Target { visit: 0, ..target }),
        Action::Size(260, 96),
        Action::Presented(2),
        Action::Press(target),
        Action::Presented(3),
        Action::Size(280, 96),
        Action::End,
    ] {
        input.send(action).unwrap();
    }
    drive::<false>(
        host,
        Interactions::default(),
        HashMap::new(),
        api::Images::default(),
        16.,
        Instant::now(),
        Channels {
            #[cfg(feature = "commands")]
            commands: false,
            #[cfg(feature = "commands")]
            port: None,
            input,
            events,
            frames,
        },
    )
    .unwrap();
    let mut turns = Vec::new();
    while let Ok(frame) = sent.try_recv() {
        let frame = frame.unwrap();
        turns.push((frame.size.0, frame.activation));
    }
    assert_eq!(
        turns,
        [(240, false), (260, false), (260, true), (280, false)]
    );
}
