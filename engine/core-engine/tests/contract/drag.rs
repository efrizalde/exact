use super::*;

#[test]
fn seeded_drag_offer_and_live_rejection_share_the_mounted_item() {
    let plan = contract::compile(
        r#"component App:
  state members: string[] = []
  state phase = ""
  state received = ""
  action record(name: string):
    phase = phase + name
  action block:
    members = ["a É"]
  action take(e: DragEvent):
    received = `${e.items.map((it) => it.data).join("")}/${e.clientX}/${e.offsetY}`
  view:
    column:
      link href="/detail" draggable=true dataTransfer=DataTransfer(text="Public", type="x-exact/card", data="a É") dragstart=record("S") dragend=record("E"):
        text "Card"
      view dropAccept="x-exact/card" dropReject=members drop=take:
        text "Destination"
      button "Block" press=block
      text `${phase}/${received}`
"#,
    ).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let update = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        let shown = received(engine, scene);
        assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    };
    update(&mut engine, &mut scene);
    let row = scene.item(scene.tables().roots[0]).unwrap();
    let (card, tile, block, result) = (
        row.children[0],
        row.children[1],
        row.children[2],
        row.children[3],
    );
    assert!(engine.drag_source(tile).is_none());
    let source = engine.drag_source(card).expect("mounted text offer");
    let receiver = engine.drop_receiver(tile).expect("mounted target");
    assert_eq!(source.text(), "Public");
    // Each independent desktop can start numbering sessions at one.
    let mut other = exact_core_engine::CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
    other.open("/").unwrap();
    update(&mut other, &mut Snapshot::default());
    assert!(!other.drop_receiver(tile).unwrap().accepts(&source));
    assert!(other.begin_drag(&source).unwrap().is_none());
    assert!(receiver.accepts(&source));
    let mut drag = engine.begin_drag(&source).unwrap().unwrap();
    update(&mut engine, &mut scene);
    assert!(engine
        .drop_item(&mut drag, &receiver, [28., 42., 3., 9.])
        .unwrap());
    assert!(!engine.drop_item(&mut drag, &receiver, [99.; 4]).unwrap());
    engine.end_drag(drag).unwrap();
    update(&mut engine, &mut scene);
    assert_eq!(scene.row::<Text>(result).unwrap().1, "SE/a É/28/9");

    let mut cancelled = engine.begin_drag(&source).unwrap().unwrap();
    update(&mut engine, &mut scene);
    assert!(!engine
        .drop_item_if(&mut cancelled, &receiver, [55.; 4], || false)
        .unwrap());
    assert!(!engine
        .drop_item(&mut cancelled, &receiver, [55.; 4])
        .unwrap());
    engine.end_drag(cancelled).unwrap();
    update(&mut engine, &mut scene);
    assert_eq!(scene.row::<Text>(result).unwrap().1, "SESE/a É/28/9");

    let mut drag = engine.begin_drag(&source).unwrap().unwrap();
    update(&mut engine, &mut scene);
    assert_eq!(engine.post(Event::Press { node: block }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    if let Some(rev) = engine.take_revision().unwrap() {
        scene.apply(&rev).unwrap();
        assert_eq!(engine.acknowledge(receipt(rev.header)), Verdict::Accepted);
    }
    assert!(!engine.drop_receiver(tile).unwrap().accepts(&source));
    assert!(!engine
        .drop_item_if(&mut drag, &receiver, [99.; 4], || panic!(
            "claimed a rejected item"
        ))
        .unwrap());
    engine.end_drag(drag).unwrap();
    update(&mut engine, &mut scene);
    assert_eq!(scene.row::<Text>(result).unwrap().1, "SESESE/a É/28/9");
}

#[test]
fn seeded_drag_cannot_write_after_the_origin_is_replaced() {
    let plan = contract::compile(
        r#"component App:
  state visible = true
  state trail = ""
  action toggle:
    visible = !visible
  action take(e: DragEvent):
    trail = trail + "D"
  action finish:
    trail = trail + "E"
  view:
    column:
      button "Toggle" press=toggle
      view dropAccept="x-exact/card" drop=take:
        text "Target"
      text `Trail ${trail}`
      if visible:
        link href="/item" draggable=true dataTransfer=DataTransfer(text="Public", type="x-exact/card", data="a") dragend=finish:
          text "Card"
"#,
    ).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let receipt = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(receipt), Verdict::Accepted);
    let root = scene.tables().roots[0];
    let row = scene.item(root).unwrap();
    let (toggle, tile, result, card) = (
        row.children[0],
        row.children[1],
        row.children[2],
        row.children[3],
    );
    let source = engine.drag_source(card).unwrap();
    let mut held = engine.begin_drag(&source).unwrap().unwrap();
    for count in [3, 4] {
        assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let receipt = received(&mut engine, &mut scene);
        assert_eq!(engine.acknowledge(receipt), Verdict::Accepted);
        assert_eq!(scene.item(root).unwrap().children.len(), count);
    }
    let receiver = engine.drop_receiver(tile).unwrap();
    assert!(receiver.accepts(&source));
    assert!(engine.begin_drag(&source).unwrap().is_none());
    assert!(!engine.drop_item(&mut held, &receiver, [0.; 4]).unwrap());
    engine.end_drag(held).unwrap();
    assert!(engine.take_revision().unwrap().is_none());
    assert_eq!(scene.row::<Text>(result).unwrap().1, "Trail ");
}

#[test]
fn seeded_drag_walks_ancestors_once_and_closes_only_the_remaining_previews() {
    let plan = contract::compile(
        r#"component App:
  state trail = ""
  action mark(phase: string):
    trail = trail + phase
  action aim(e: DragEvent):
    trail = trail + `/${e.items.length}:${e.offsetY}`
  view:
    column:
      link href="/item" draggable=true dataTransfer=DataTransfer(text="Public", type="x-exact/card", data="a") dragend=mark("E"):
        text "Card"
      view dragenter=mark("P") dragover=aim dragleave=mark("p"):
        view dropAccept="x-exact/card" drop=mark("D") dragenter=mark("C") dragover=aim dragleave=mark("c"):
          text "Target"
      text `Trail ${trail}`
"#,
    ).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 1, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let receipt = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(receipt), Verdict::Accepted);
    let row = scene.item(scene.tables().roots[0]).unwrap();
    let (card, parent, result) = (row.children[0], row.children[1], row.children[2]);
    let tile = scene.item(parent).unwrap().children[0];
    let source = engine.drag_source(card).unwrap();
    let outer = engine.drop_receiver(parent).expect("untyped observer");
    let inner = engine.drop_receiver(tile).unwrap();
    assert!(!outer.accepts(&source));
    let mut held = engine.begin_drag(&source).unwrap().unwrap();
    let mut path = [(inner, [11., 24., 4., 5.]), (outer, [11., 24., 4., 14.])];
    for _ in 0..2 {
        engine.preview_drag(&mut held, &path).unwrap();
    }
    path[0].1[3] = 7.;
    engine.preview_drag(&mut held, &path).unwrap();
    engine.preview_drag(&mut held, &[]).unwrap();
    engine.preview_drag(&mut held, &path).unwrap();
    assert!(engine.drop_item(&mut held, &path[0].0, path[0].1).unwrap());
    engine.preview_drag(&mut held, &path).unwrap();
    engine.end_drag(held).unwrap();
    let receipt = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(receipt), Verdict::Accepted);
    assert_eq!(
        scene.row::<Text>(result).unwrap().1,
        "Trail P/0:14C/0:5/0:7cpP/0:14C/0:7DpE"
    );
}

#[test]
fn sheet_card_frames_use_the_receiving_viewport() {
    use exact_engine_api::{ContentOwnerId, OwnerSample, SafeAreaInsets};
    let plan = contract::compile(r#"
routes nav:
  home "/":
    picker "/picker" modal
component App:
  state trace = ""
  action open:
    nav = push(nav, "/picker")
  action locate(e: DragEvent):
    let card = frame("tile")
    trace = trace + `${e.items.length}:${e.clientX - card.x}/${e.clientY - card.y},`
  view:
    main navigationKey=`${top(nav).id}` viewport-fit="cover" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` position="absolute" inset=0:
            button "Show" press=open testId="show"
        if e.name == "picker":
          column navigationKey=`${e.id}` position="absolute" inset=0 testId="owner":
            column padding-top="var(--exact-safe-area-inset-top, 0px)" padding-left="var(--exact-safe-area-inset-left, 0px)":
              view id="tile" testId="tile" width=180 height=54 dropAccept="x-exact/card" dragover=locate drop=locate:
                text "Destination"
              link href="/" testId="card" draggable=true dataTransfer=DataTransfer(text="Peak", type="x-exact/card", data="42"):
                text "Card"
              text trace testId="result"
"#).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    let present = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        let ack = received(engine, scene);
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    };
    engine.open("/").unwrap();
    present(&mut engine, &mut scene);
    let node = find(&mut engine, "show").unwrap();
    assert_eq!(engine.post(Event::Press { node }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    present(&mut engine, &mut scene);
    let node = find(&mut engine, "owner").unwrap();
    let owner = ContentOwnerId {
        node,
        generation: scene.item(node).unwrap().node.generation,
    };
    let resize =
        |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot, height, left, top| {
            let sample = OwnerSample {
                width: 290.,
                height,
                cover: 1,
                safe_area: SafeAreaInsets {
                    left,
                    top,
                    ..Default::default()
                },
            };
            assert_eq!(engine.update_owner(owner, Some(sample)), Verdict::Accepted);
            present(engine, scene);
        };
    resize(&mut engine, &mut scene, 280., 17., 29.);
    let card = find(&mut engine, "card").unwrap();
    let tile = find(&mut engine, "tile").unwrap();
    let source = engine.drag_source(card).unwrap();
    let mut drag = engine.begin_drag(&source).unwrap().unwrap();
    let path = [(engine.drop_receiver(tile).unwrap(), [52., 47., 35., 18.])];
    engine.preview_drag(&mut drag, &path).unwrap();
    present(&mut engine, &mut scene);
    resize(&mut engine, &mut scene, 452., 8., 61.);
    let receiver = engine.drop_receiver(tile).unwrap();
    assert!(engine
        .drop_item(&mut drag, &receiver, [43., 79., 35., 18.])
        .unwrap());
    engine.end_drag(drag).unwrap();
    present(&mut engine, &mut scene);
    let label = find(&mut engine, "result").unwrap();
    assert_eq!(scene.row::<Text>(label).unwrap().1, "0:35/18,1:35/18,");
}

#[test]
fn seeded_drag_public_text_has_no_local_item() {
    let plan = contract::compile(
        r#"component App:
  state title = "Café"
  action rename:
    title = "Tea"
  action take(e: DragEvent):
    title = "Unexpected"
  view:
    column:
      link href="/" draggable=true dataTransfer=DataTransfer(text=title) dragstart=rename:
        text title
      view dropAccept="x-exact/card" drop=take:
        text "Destination"
"#,
    )
    .unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let shown = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    let row = scene.item(scene.tables().roots[0]).unwrap();
    let (card, tile) = (row.children[0], row.children[1]);
    let original = engine.drag_source(card).unwrap();
    let mut drag = engine.begin_drag(&original).unwrap().unwrap();
    let shown = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    assert_eq!(original.text(), "Café");
    assert_eq!(engine.drag_source(card).unwrap().text(), "Tea");
    let receiver = engine.drop_receiver(tile).unwrap();
    assert!(!receiver.accepts(&original));
    assert!(!engine.drop_item(&mut drag, &receiver, [1.; 4]).unwrap());
    engine.end_drag(drag).unwrap();
    assert!(engine.begin_drag(&original).unwrap().is_none());
}

#[test]
fn seeded_drag_freezes_the_whole_card_and_ordered_collection_at_lift() {
    let plan = contract::compile(
        r#"component App:
  state files = ["assets/山.jpg", "assets/blue #1.png"]
  state names = ["山", "Blue"]
  action empty:
    files = []
    names = []
  view:
    column:
      link href="/" draggable=true dataTransfer=DataTransfer(text="Café", html="<b>Café</b>", pictures=files, type="x-exact/id", data="private"):
        text "Card"
      link href="/" draggable=true dataTransfer=DataTransfer(files=files, names=names) dragstart=empty:
        text "Photos"
"#,
    ).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let shown = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    let row = scene.item(scene.tables().roots[0]).unwrap();
    let (card, files) = (row.children[0], row.children[1]);
    let original = engine.drag_source(card).unwrap();
    let album = engine.drag_source(files).unwrap();
    let drag = engine.begin_drag(&album).unwrap().unwrap();
    if let Some(revision) = engine.take_revision().unwrap() {
        scene.apply(&revision).unwrap();
        assert_eq!(
            engine.acknowledge(receipt(revision.header)),
            Verdict::Accepted
        );
    }
    assert!(engine.drag_source(files).is_none());
    use exact_core_engine::drag::PublicOffer;
    let paths = "assets%2F%E5%B1%B1.jpg\nassets%2Fblue%20%231.png\n";
    assert_eq!(
        original.public(),
        PublicOffer::Card {
            text: "Café",
            html: "<b>Café</b>",
            pictures: Some(paths)
        }
    );
    assert_eq!(
        album.public(),
        PublicOffer::Files {
            paths,
            names: "%E5%B1%B1\nBlue\n"
        }
    );
    assert!(matches!(
        engine.drag_source(card).unwrap().public(),
        PublicOffer::Card {
            pictures: Some(""),
            ..
        }
    ));
    assert!(engine.begin_drag(&original).unwrap().is_none());
    engine.end_drag(drag).unwrap();
}

#[test]
fn seeded_drag_only_a_live_spring_can_carry_the_item_to_another_visit() {
    let plan = contract::compile(
        r#"routes nav:
  home "/":
    album "/album"
    shelf "/shelf"
component App:
  state href = "/album"
  state value = "Empty"
  action change:
    href = "/shelf"
  action take(e: DragEvent):
    value = e.items.map((item) => item.data).join("")
  view:
    column:
      if top(nav).name == "home":
        link href="/album" draggable=true dataTransfer=DataTransfer(text="Public", type="x-exact/card", data="42"):
          text "Card"
        link href=href springload=true:
          text href
        link href="/album" springload=false:
          text "Plain"
        link href="https://example.org/" springload=true:
          text "External"
        button "Change" press=change
      else:
        view dropAccept="x-exact/card" drop=take:
          text top(nav).name
        text value
"#,
    ).unwrap();
    let show = |engine: &mut exact_core_engine::CoreEngine, scene: &mut Snapshot| {
        let receipt = received(engine, scene);
        assert_eq!(engine.acknowledge(receipt), Verdict::Accepted);
        scene
            .item(scene.tables().roots[0])
            .unwrap()
            .children
            .to_vec()
    };
    for mode in ["ordinary", "spring", "later"] {
        let mut engine = exact_core_engine::CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
        let mut scene = Snapshot::default();
        engine.open("/").unwrap();
        let ids = show(&mut engine, &mut scene);
        let source = engine.drag_source(ids[0]).unwrap();
        let mut held = engine.begin_drag(&source).unwrap().unwrap();
        assert!(engine.spring_link(ids[2]).is_none());
        assert!(engine.spring_link(ids[3]).is_none());
        let link = engine.spring_link(ids[1]).unwrap();
        assert!(engine
            .open_spring(&link, Some(&mut held), || false)
            .unwrap()
            .is_none());
        assert_eq!(engine.url(), "/");
        assert_eq!(engine.post(Event::Press { node: ids[4] }), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        let ids = show(&mut engine, &mut scene);
        assert!(engine
            .open_spring(&link, Some(&mut held), || panic!("stale link"))
            .unwrap()
            .is_none());
        assert_eq!(engine.url(), "/");
        if mode == "ordinary" {
            engine.open("/shelf").unwrap();
        } else {
            let updated = engine.spring_link(ids[1]).unwrap();
            assert!(engine
                .open_spring(&updated, Some(&mut held), || true)
                .unwrap()
                .is_some());
        }
        assert_eq!(engine.url(), "/shelf");
        let mut ids = show(&mut engine, &mut scene);
        if mode == "later" {
            engine.open("/album").unwrap();
            ids = show(&mut engine, &mut scene);
        }
        let target = engine.drop_receiver(ids[0]).unwrap();
        assert_eq!(
            engine.drop_item(&mut held, &target, [3.; 4]).unwrap(),
            mode == "spring"
        );
        assert!(!engine.drop_item(&mut held, &target, [3.; 4]).unwrap());
        engine.end_drag(held).unwrap();
        if mode == "spring" {
            let ids = show(&mut engine, &mut scene);
            assert_eq!(scene.row::<Text>(ids[1]).unwrap().1, "42");
        }
    }
}

#[test]
fn seeded_drag_lift_style_changes_without_replacing_the_item() {
    use exact_core_engine::drag::LiftBackground;
    let plan = contract::compile(r#"component App:
  state radius = 15
  action shrink:
    radius = -1
  view:
    column:
      link href="/" draggable=true dataTransfer=DataTransfer(text="Book") -exact-lift-shape=`inset(-8px round ${radius}px)` -exact-lift-background="-exact-grouped-background":
        text "Book"
      button "Shrink" press=shrink
      link href="/" draggable=true dataTransfer=DataTransfer(text="Pen") -exact-lift-shape="inset(4px)":
        text "Pen"
"#).unwrap();
    let mut engine = exact_core_engine::CoreEngine::new(&plan, 7, host(VIEWPORT)).unwrap();
    let mut scene = Snapshot::default();
    engine.open("/").unwrap();
    let shown = received(&mut engine, &mut scene);
    assert_eq!(engine.acknowledge(shown), Verdict::Accepted);
    let row = scene.item(scene.tables().roots[0]).unwrap();
    let (link, button, plain) = (row.children[0], row.children[1], row.children[2]);
    let source = engine.drag_source(link).unwrap();
    let style = engine.lift_style(link).unwrap();
    assert_eq!(style.shape, Some((-8., 15.)));
    assert_eq!(style.background, LiftBackground::Grouped);
    let inset = engine.lift_style(plain).unwrap();
    assert_eq!(inset.shape, Some((4., 0.)));
    assert_eq!(inset.background, LiftBackground::Auto);
    assert_eq!(engine.post(Event::Press { node: button }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert!(engine.take_revision().unwrap().is_none());
    let next = engine.lift_style(link).unwrap();
    assert_eq!(next.shape, None);
    assert_eq!(next.background, style.background);
    let held = engine.begin_drag(&source).unwrap().expect("same item");
    engine.end_drag(held).unwrap();
}
