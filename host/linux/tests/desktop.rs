//! Seeded substitutions for the installed Linux host (LLP 1231.000).
use exact_linux_api::{decode, describe, encode, Provider};
use std::path::Path;

#[path = "desktop/account.rs"]
mod account;
#[path = "desktop/documents.rs"]
mod documents;
#[path = "desktop/editor.rs"]
mod editor;
#[path = "desktop/forms.rs"]
mod forms;
#[path = "desktop/height.rs"]
mod height;
#[path = "desktop/images.rs"]
mod images;
#[path = "desktop/interactive_motion.rs"]
mod interactive_motion;
#[path = "desktop/live.rs"]
mod live;
#[path = "desktop/menus.rs"]
mod menus;
#[path = "desktop/metadata.rs"]
mod metadata;

#[path = "desktop/reader.rs"]
mod reader;

#[path = "desktop/regions.rs"]
mod regions;
#[path = "desktop/scroll.rs"]
mod scroll;
#[path = "desktop/transfers.rs"]
mod transfers;

#[cfg(all(
    feature = "desktop",
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu"
))]
#[test]
fn seeded_desktop_packs_relative_relocations() {
    let output = std::process::Command::new("readelf")
        .args(["-dW", env!("CARGO_BIN_EXE_exact-linux-desktop")])
        .output()
        .expect("read the desktop executable with binutils");
    assert!(output.status.success());
    let tags = String::from_utf8(output.stdout).unwrap();
    assert!(tags.contains("(RELR)"), "missing packed relocations");
}

#[test]
fn seeded_script_packages_verify_the_export_on_every_load() {
    use exact_linux_api::{script, Payload};
    let (dir, plan) = app("web-fixture/data");
    let module = |source| {
        exact_js_ibex_compile::compile_module("app.ts", source)
            .unwrap()
            .bytes
    };
    let code = module(include_str!("../../../apps/web-fixture/data/app.ts"));
    let product = script::describe(&dir, &plan, false, code).unwrap();
    assert_eq!(product.provider(&plan), Provider::Script);
    let package = encode(&product, &plan).unwrap();
    assert!(decode(&package).is_err());
    let (loaded, decoded) = script::decode(&package).unwrap();
    assert_eq!(encode(&loaded, &decoded).unwrap(), package);
    let mut changed = product;
    for bytes in [
        vec![],
        vec![0; 18],
        module("export function other() { return 6; }"),
    ] {
        changed.payload = Some(Payload::Script(bytes));
        assert!(script::decode(&encode(&changed, &plan).unwrap()).is_err());
    }
}

fn app(name: &str) -> (std::path::PathBuf, exact_plan::Plan) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps")
        .join(name);
    let plan = contract::compile_path(&dir.join("app.contract")).unwrap();
    (dir, plan)
}

#[test]
fn seeded_mixed_package_cannot_launch() {
    let (root, plan) = app("hello");
    let info = describe(&root, &plan, false).unwrap();
    assert_eq!(info.id, "com.exact.hello");
    let protocol = Provider::Plain.protocol();
    assert_ne!(Provider::Local.protocol(), protocol);
    assert!(protocol.contains(&format!("/{:016x}/", plan.kernel_schema_digest)));
    // Earlier runners cannot load a closed image list from prepared data.
    assert!(!Provider::Motion.protocol().ends_with("/motion-v2"));
    assert!(!Provider::Plain.protocol().ends_with("/plain"));
    let mut bytes = encode(&info, &plan).unwrap();
    let (copy, restored) = decode(&bytes).unwrap();
    assert_eq!(info.id, copy.id);
    assert_eq!(plan.encode(), restored.encode());
    let mut obsolete = bytes.clone();
    let marker = b"gtk4-v13";
    let at = obsolete
        .windows(marker.len())
        .position(|chunk| chunk == marker)
        .unwrap();
    obsolete[at + marker.len() - 1] = b'2';
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(&obsolete[32..]);
    obsolete[..32].copy_from_slice(&digest);
    assert_eq!(
        decode(&obsolete).err().unwrap(),
        "incompatible Linux application"
    );
    *bytes.last_mut().unwrap() ^= 1;
    assert!(decode(&bytes).is_err());
}

#[test]
fn seeded_unbound_network_and_unsupported_views_fail_admission() {
    let (dir, notes) = app("notes");
    let (hello, _) = app("hello");
    assert!(describe(&hello, &notes, false).is_err());
    let info = describe(&dir, &notes, false).unwrap();
    let bytes = encode(&info, &notes).unwrap();
    assert!(exact_linux_api::decode_desktop::<false, false>(&bytes).is_err());
    assert!(exact_linux_api::decode_desktop::<false, true>(&bytes).is_ok());
    assert_eq!(info.binding.unwrap().rows.len(), 2);
    let view = contract::compile("component App:\n  view:\n    image \"a.png\"\n").unwrap();
    assert!(describe(&hello, &view, false).is_err());
}

#[cfg(all(target_os = "linux", feature = "local"))]
#[test]
fn seeded_dropped_commit_or_incompatible_upgrade_preserves_data() {
    use exact_engine_api::Reply;
    use exact_linux::{local::Local, Http};
    let (dir, plan) = app("notes");
    let binding = describe(&dir, &plan, false).unwrap().binding.unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("data");
    let mut store = Local::open(&root, binding.clone()).unwrap();
    assert!(Local::open(&root, binding.clone()).is_err());
    let fetch = |db: &mut Local, method, body: &[u8]| {
        let url = format!("{}/2", binding.url);
        let Reply::Response { status, body, .. } = db.fetch(method, &url, body) else {
            panic!("no response")
        };
        (
            status,
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        )
    };
    assert_eq!(
        fetch(&mut store, "PATCH", br#"{"id":"2","title":"Offline"}"#).0,
        200
    );
    for invalid in [
        br#"{"id":"1","title":"Lost"}"#.as_slice(),
        br#"{"id":"02","title":"Lost"}"#,
        br#"{"id":2,"title":"Lost"}"#,
    ] {
        assert_eq!(fetch(&mut store, "PATCH", invalid).0, 400);
    }
    drop(store);
    let mut changed = binding.clone();
    changed.rows[1].id = 42;
    assert!(Local::open(&root, changed).is_err());
    let mut upgrade = binding.clone();
    upgrade.rows[1].title = "Replaced seed".into();
    let mut restored = Local::open(&root, upgrade).unwrap();
    assert_eq!(fetch(&mut restored, "GET", b"").1["title"], "Offline");
    let mut second = Local::open(&tmp.path().join("other"), binding.clone()).unwrap();
    assert_eq!(fetch(&mut second, "GET", b"").1["title"], "Ideas");
}

#[test]
fn seeded_desktop_controls_survive_packaging() {
    let mut failures = Vec::new();
    for name in [
        "apple-alerts",
        "apple-navigation",
        "apple-fields",
        "product-tabs",
        "forma-starter",
        "apple-text",
        "tier2-text",
    ] {
        let (dir, plan) = app(name);
        if let Err(e) = describe(&dir, &plan, false).and_then(|a| decode(&encode(&a, &plan)?)) {
            failures.push(format!("{name}: {e}"));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
    let (dir, _) = app("hello");
    for source in [
        "image \"symbol:sf/unknown\"",
        "image \"logo.png\"",
        "link href=\"http://example.com\":\n      text \"Web\"",
    ] {
        let plan = contract::compile(&format!("component App:\n  view:\n    {source}\n")).unwrap();
        assert!(describe(&dir, &plan, false).is_err(), "{source}");
    }
}

#[test]
fn seeded_modal_dispatch_ignores_the_underlying_page() {
    let (_, plan) = app("apple-alerts");
    let mut h: exact_linux::Host = exact_linux::Host::boot(plan, "/", (), (), (540, 480)).unwrap();
    let shown = |h: &mut exact_linux::Host| {
        h.frame().unwrap();
        h.presented()
            .unwrap()
            .controls
            .iter()
            .map(|c| c.node)
            .collect::<Vec<_>>()
    };
    let open = h.find("open").unwrap();
    let guarded = h.find("open-guarded").unwrap();
    let remove = h.find("remove").unwrap();
    assert!(!shown(&mut h).contains(&remove));
    h.press(guarded).unwrap();
    assert!(!shown(&mut h).contains(&open));
    h.key(exact_linux::Key::Back).unwrap();
    assert!(!shown(&mut h).contains(&open));
    assert_eq!(h.text("cancels").as_deref(), Some("cancels:1"));
    let done = h.presented().unwrap().controls[0].node;
    h.press(done).unwrap();
    assert!(shown(&mut h).contains(&open));
    h.press(open).unwrap();
    assert!(shown(&mut h).contains(&remove));
    h.press(remove).unwrap();
    shown(&mut h);
    assert_eq!(h.text("state").as_deref(), Some("remove|2"));
}

#[test]
fn seeded_duplicate_local_rows_are_rejected_beyond_the_first_pair() {
    let (dir, plan) = app("notes");
    let mut info = describe(&dir, &plan, false).unwrap();
    let mut row = info.binding.as_ref().unwrap().rows[0].clone();
    row.id = 37;
    info.binding.as_mut().unwrap().rows.push(row.clone());
    let (decoded, _) = decode(&encode(&info, &plan).unwrap()).unwrap();
    assert_eq!(decoded.binding.unwrap().rows.len(), 3);
    info.binding.as_mut().unwrap().rows.push(row);
    assert!(decode(&encode(&info, &plan).unwrap()).is_err());
}

#[test]
fn seeded_field_preferences_change_with_the_input() {
    let (_, plan) = app("apple-fields");
    let mut host: exact_linux::Host =
        exact_linux::Host::boot(plan, "/", (), (), (540, 480)).unwrap();
    let name = host.find("name").unwrap();
    let tint = host.find("tinted").unwrap();
    let prefs = |h: &exact_linux::Host, id| h.companion().nodes[&id].preferences.clone().unwrap();
    host.frame().unwrap();
    assert_eq!(prefs(&host, name).enter_key.as_deref(), Some("next"));
    assert_eq!(
        prefs(&host, tint).placeholder_colour.unwrap()[0],
        0xff000080
    );
    host.press(host.find("advance").unwrap()).unwrap();
    host.frame().unwrap();
    let next = prefs(&host, name);
    assert_eq!(next.input_mode.as_deref(), Some("email"));
    assert_eq!(next.capitalization.as_deref(), Some("characters"));
    assert_eq!(next.completion.as_deref(), Some("off"));
    assert_eq!(
        prefs(&host, tint).placeholder_colour.unwrap()[0],
        0x0000ffff
    );
}

#[test]
fn seeded_multiline_text_reaches_the_engine_without_flattening() {
    let (dir, _) = app("hello");
    let plan = contract::compile(include_str!("../trials/gtk/message.contract")).unwrap();
    describe(&dir, &plan, false).unwrap();
    let mut h: exact_linux::Host = exact_linux::Host::boot(plan, "/", (), (), (540, 480)).unwrap();
    h.frame().unwrap();
    let field = h
        .companion()
        .nodes
        .iter()
        .find_map(|(&id, m)| (m.semantic_tag.as_deref() == Some("textarea")).then_some(id))
        .unwrap();

    h.enter(field, "one\ntwo".into()).unwrap();
    h.frame().unwrap();
    assert_eq!(h.field_text(field), "one\ntwo");
}

#[test]
fn seeded_local_link_opens_the_declared_route() {
    let plan = contract::compile(
        r#"routes nav:
  home "/":
    details "/details"
component App:
  view:
    column:
      if top(nav).name == "home":
        link href="/details" testId="details":
          text "Details"
      else:
        text "Opened" testId="opened"
"#,
    )
    .unwrap();
    let (dir, _) = app("hello");
    describe(&dir, &plan, false).unwrap();
    let mut h: exact_linux::Host = exact_linux::Host::boot(plan, "/", (), (), (540, 480)).unwrap();
    h.frame().unwrap();
    h.press(h.find("details").unwrap()).unwrap();
    h.frame().unwrap();
    assert_eq!(h.url(), "/details");
    assert_eq!(h.text("opened").as_deref(), Some("Opened"));
}

#[test]
fn seeded_desktop_text_keeps_styles_and_snap_targets() {
    let (_, plan) = app("apple-text");
    let h: exact_linux::Host = exact_linux::Host::boot(plan, "/", (), (), (540, 480)).unwrap();
    let meta = |key| &h.companion().nodes[&h.find(key).unwrap()];
    assert_eq!(meta("heading").paragraph.unwrap().weight, 600);
    assert_eq!(meta("title").paragraph.unwrap().clamp, 2);
    assert_eq!(meta("caption").paragraph.unwrap().spacing, 2.);
    assert_eq!(meta("paragraph").paragraph.unwrap().line_height, Some(24.));
    assert_eq!(meta("price").paragraph.unwrap().numeric, 1);
    assert_eq!(meta("note").font_slant, 1);
    assert_eq!(meta("old-price").text_decoration_line, 2);
    assert!(meta("pointer").pointer_ignored);
    assert_eq!(meta("strip").snap.unwrap().axes, (true, false, true));
    assert_eq!(meta("first").snap.unwrap().align, [1, 1]);
}

#[test]
fn seeded_withheld_frame_allows_time_to_advance_without_publishing() {
    let app = r#"component Clock:
  state ticks = 0
  task run mount:
    every(100, tick)
  action tick:
    ticks = ticks + 1
  view:
    text `${ticks}` testId="ticks"
"#;
    let mut h: exact_linux::Host =
        exact_linux::Host::boot(contract::compile(app).unwrap(), "/", (), (), (540, 480)).unwrap();
    let now = std::rc::Rc::new(std::cell::Cell::new(0.));
    let read = now.clone();
    h.lend_clock(Box::new(move || read.get())).unwrap();
    h.frame().unwrap();
    let painted = h.stage();
    h.hold_presentation();
    let before = h.snapshot().header.revision;
    now.set(100.);
    h.wake(100.).unwrap();
    assert_eq!(h.deadline(), Some(200.));
    assert_eq!(h.snapshot().header.revision, before);
    assert_eq!(h.text("ticks").as_deref(), Some("0"));
    h.present(painted).unwrap();
    assert!(h.stale());
    assert_eq!(h.text("ticks").as_deref(), Some("1"));
}

#[test]
fn seeded_remote_reads_cannot_replace_a_local_binding_or_send_a_write() {
    let (root, paged) = app("apple-list");
    let (notes_dir, notes) = app("notes");
    assert!(describe(&notes_dir, &paged, false).is_err());
    assert!(describe(&root, &notes, false).is_err());
    let app = describe(&root, &paged, false).unwrap();
    assert_eq!(app.provider(&paged), Provider::Reads);
    let (_, plan) = decode(&encode(&app, &paged).unwrap()).unwrap();
    assert_eq!(plan.fetches.len(), 2);
    let source = std::fs::read_to_string(root.join("app.contract")).unwrap();
    assert!(!exact_linux_api::read_url("https://app@list.example/"));
    for host in ["http://list.example", "http://127.0.0.1.example"] {
        let broken = contract::compile(&source.replace("https://list.example", host)).unwrap();
        assert!(describe(&root, &broken, false).is_err(), "{host}");
    }
}

#[test]
fn seeded_old_read_cannot_overwrite_the_current_resource() {
    use exact_engine_api::{Reply, Work};
    use exact_linux::{Host, Http, HttpAnswer};
    use std::cell::RefCell;
    use std::rc::Rc;
    #[derive(Clone, Default)]
    struct Deferred(Rc<RefCell<Vec<HttpAnswer>>>);
    impl Http for Deferred {
        fn submit(&mut self, _: &Work<exact_core_engine::Capability>, answer: HttpAnswer) {
            self.0.borrow_mut().push(answer);
        }
    }
    let source = r#"type Item = {
  title: string,
}
source item(id: number) -> Item:
  url "https://read.example/items/{id}"
component Browser:
  state id = 1
  resource row = item(id) as shape Item else empty()
  action next:
    id = id + 1
  view:
    column:
      button "Next" testId="next" press=next
      text row.title testId="title"
"#;
    let http = Deferred::default();
    let plan = contract::compile(source).unwrap();
    let open = || Host::boot(plan.clone(), "/", (), http.clone(), (550, 380)).unwrap();
    let mut host: Host<(), Deferred> = open();
    let take = || http.0.borrow_mut().pop().unwrap();
    let page = |title: &str| Reply::Response {
        status: 200,
        headers: vec![],
        body: serde_json::to_vec(&serde_json::json!({"title":title})).unwrap(),
    };
    let first = take();
    host.frame().unwrap();
    host.press(host.find("next").unwrap()).unwrap();
    let second = take();
    let ready = host.stage();
    host.hold_presentation();
    let mut independent = open();
    let other = take();
    independent.frame().unwrap();
    other.give(page("Other window"));
    independent.settle().unwrap();
    independent.frame().unwrap();
    assert_eq!(independent.text("title").as_deref(), Some("Other window"));
    independent
        .press(independent.find("next").unwrap())
        .unwrap();
    let closing = take();
    independent.hold_presentation();
    drop(independent);
    assert!(closing.closed());
    assert!(!second.closed());
    second.give(page("Current"));
    host.settle().unwrap();
    assert_ne!(host.text("title").as_deref(), Some("Current"));
    host.present(ready).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("title").as_deref(), Some("Current"));
    first.give(page("Retired"));
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("title").as_deref(), Some("Current"));
    host.press(host.find("next").unwrap()).unwrap();
    let outstanding = take();
    drop(host);
    assert!(outstanding.closed());
}

#[test]
fn seeded_vector_catalogue_requires_bound_geometry_and_paint() {
    let (root, plan) = app("apple-vectors");
    let mut info = describe(&root, &plan, false).unwrap();
    assert_eq!(info.vectors.len(), 5);
    let (_, restored) = decode(&encode(&info, &plan).unwrap()).unwrap();
    assert_eq!(restored.encode(), plan.encode());
    let (_, bytes) = info.vectors.first_key_value().unwrap();
    let icon = exact_vector::record::decode_runtime(bytes).unwrap();
    assert_eq!(icon.label.as_deref(), Some("Search"));
    assert_eq!(icon.nodes.len(), 2);
    assert!(!icon.rows.is_empty());
    info.vectors.values_mut().next().unwrap().pop();
    assert!(decode(&encode(&info, &plan).unwrap()).is_err());
    info.vectors.clear();
    assert!(decode(&encode(&info, &plan).unwrap()).is_err());
}

#[test]
fn seeded_tab_change_preserves_the_detail_stack_and_cover_order() {
    let (root, plan) = app("apple-tabs");
    describe(&root, &plan, false).unwrap();
    let mut host: exact_linux::Host =
        exact_linux::Host::boot(plan, "/", (), (), (540, 480)).unwrap();
    host.frame().unwrap();
    for (id, path) in [
        ("tab-search", "/search"),
        ("tab-saved", "/saved"),
        ("tab-home", "/"),
        ("pending", "/detail"),
        ("tab-search", "/search"),
        ("tab-home", "/detail"),
    ] {
        host.press(host.find(id).unwrap()).unwrap();
        host.frame().unwrap();
        assert_eq!(host.url(), path, "{id}");
    }
    host.key(exact_linux::Key::Back).unwrap();
    host.frame().unwrap();
    assert_eq!(host.url(), "/");
    host.press(host.find("cover").unwrap()).unwrap();
    host.frame().unwrap();
    let panel = host.find("cover-panel").unwrap();
    let order = host
        .snapshot()
        .row::<exact_scene::PaintOrder>(panel)
        .unwrap()
        .0;
    assert_eq!(order.rank, 200);
    let paint = host.snapshot().row::<exact_scene::Paint>(panel).unwrap().0;
    assert_eq!(paint.background_light, 0xffffffff);
    host.press(host.find("uncover").unwrap()).unwrap();
    host.frame().unwrap();
    assert!(host.find("cover-panel").is_none());
}

#[test]
fn seeded_link_must_reach_the_authored_navigation_handler() {
    let (root, plan) = app("apple-navigation");
    describe(&root, &plan, false).unwrap();
    let mut host: exact_linux::Host =
        exact_linux::Host::boot(plan, "/", (), (), (540, 480)).unwrap();
    host.frame().unwrap();
    let detail = host.find("detail").unwrap();
    host.press(detail).unwrap();
    host.frame().unwrap();
    assert_eq!(host.url(), "/detail");
    host.key(exact_linux::Key::Back).unwrap();
    host.frame().unwrap();
    assert_eq!(host.url(), "/");
    let moves = host
        .snapshot()
        .rows::<exact_scene::Text>()
        .values()
        .filter(|(_, t)| t == "1")
        .count();
    assert_eq!(moves, 1);
    let scroll = host.find("home-body").unwrap();
    for expected in ["transparent", "none"] {
        host.press(host.find("chrome").unwrap()).unwrap();
        host.frame().unwrap();
        let bar = host
            .companion()
            .nodes
            .values()
            .filter_map(|m| m.navigation.as_deref())
            .find(|bar| bar.scroll.as_deref() == Some("home-body"))
            .unwrap();
        assert_eq!(bar.bar, expected);
    }
    assert!(exact_linux_api::web_link("https://example.org/docs#a"));
    for bad in [
        "//example.org",
        "https://user@example.org",
        "file:///tmp/x",
        "http://127.0.0.1",
        "https://example.org/#\n",
    ] {
        assert!(!exact_linux_api::web_link(bad), "{bad}");
    }
    host.press(host.find("pad").unwrap()).unwrap();
    host.frame().unwrap();
    assert_ne!(
        host.snapshot().item(scroll).unwrap().node.flags & exact_scene::flag::SCROLLBARHIDDEN,
        0
    );
}

#[test]
fn seeded_image_catalogue_requires_a_real_project_asset() {
    let (root, plan) = app("apple-images");
    let info = describe(&root, &plan, false).unwrap();
    assert_eq!(info.provider(&plan), Provider::Reads);
    let (mut loaded, _) = decode(&encode(&info, &plan).unwrap()).unwrap();
    assert!(loaded.images.permits("http://127.0.0.1:1/different-path"));
    for other in [
        "http://127.0.0.1:12/fast",
        "https://other.invalid/photo.png",
        "http://127.0.0.1:1@elsewhere.invalid/test",
        "file:///assets/sample.png",
    ] {
        assert!(!loaded.images.permits(other), "{other}");
    }
    loaded.images.files.clear();
    assert!(decode(&encode(&loaded, &plan).unwrap()).is_err());
    let other = tempfile::tempdir().unwrap();
    assert!(describe(other.path(), &plan, false).is_err());
    let assets = other.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    let file = assets.join("sample.png");
    std::fs::write(&file, b"broken").unwrap();
    assert!(describe(other.path(), &plan, false).is_err());
    let png = std::fs::read(root.join("assets/sample.png")).unwrap();
    std::fs::write(&file, &png).unwrap();
    let packaged = describe(other.path(), &plan, false).unwrap();
    let bytes = encode(&packaged, &plan).unwrap();
    std::fs::remove_file(&file).unwrap();
    decode(&bytes).unwrap();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("assets/sample.png"), &file).unwrap();
        assert!(describe(other.path(), &plan, false).is_err());
    }
}

#[test]
fn seeded_image_change_publishes_without_layout_or_label_changes() {
    let plan = contract::compile(
        r#"
component App:
  state replaced = false
  action swap:
    replaced = true
  view:
    column:
      button press=swap testId="replace":
        text "Replace"
      image (replaced ? "assets/new.png" : "assets/old.png") width=80 height=80 testId="photo"
"#,
    )
    .unwrap();
    let mut host: exact_linux::Host =
        exact_linux::Host::boot(plan, "/", (), (), (540, 480)).unwrap();
    host.frame().unwrap();
    let node = host.find("photo").unwrap();
    assert_eq!(
        host.companion().nodes[&node].image_source.as_deref(),
        Some("assets/old.png")
    );
    host.press(host.find("replace").unwrap()).unwrap();
    assert!(host.stale());
    host.frame().unwrap();
    assert_eq!(
        host.companion().nodes[&node].image_source.as_deref(),
        Some("assets/new.png")
    );
}

#[test]
fn seeded_appearance_requires_spacing_and_live_pointer_state() {
    let (root, plan) = app("apple-appearance");
    let info = describe(&root, &plan, false).unwrap();
    let (_, plan) = decode(&encode(&info, &plan).unwrap()).unwrap();
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan,
        "/",
        (),
        (),
        (540, 640),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let snap = host.find("snap").unwrap();
    let hover = host
        .companion()
        .nodes
        .iter()
        .find_map(|(&id, m)| m.has_hover.then_some(id))
        .unwrap();
    assert!(host.companion().nodes[&hover].sticky);
    for (entered, label) in [(true, "Lake"), (false, "Water")] {
        host.hover(hover, entered).unwrap();
        host.frame().unwrap();
        assert!(host
            .snapshot()
            .rows::<exact_scene::Text>()
            .values()
            .any(|(_, s)| s == label));
    }
    let disabled = host.find("styled-disabled").unwrap();
    host.press(disabled).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("count").as_deref(), Some("0"));
    host.press(host.find("toggle-disabled").unwrap()).unwrap();
    host.frame().unwrap();
    host.press(disabled).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("count").as_deref(), Some("1"));
    assert_eq!(
        host.companion().nodes[&snap].snap.unwrap().axes,
        (true, false, true)
    );
    host.press(host.find("advance").unwrap()).unwrap();
    host.frame().unwrap();
    assert_eq!(
        host.companion().nodes[&snap].snap.unwrap().axes,
        (true, false, false)
    );
    let snap = host.companion().nodes[&snap].snap.unwrap();
    assert_eq!(snap.padding, [0, 3 * 64, 0, 12 * 64]);
    assert!(host
        .companion()
        .nodes
        .values()
        .filter_map(|m| m.snap)
        .any(|s| s.margin[3] == 6 * 64));
}

#[test]
fn seeded_document_tracks_title_and_same_route_links() {
    let (root, plan) = app("web-fixture");
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan.clone(),
        "/",
        (),
        (),
        (960, 740),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    assert_eq!(host.title(), Some("Foldroom: a fixture shop"));
    host.press(host.find("nav-products").unwrap()).unwrap();

    host.frame().unwrap();
    assert_eq!(host.url(), "/products");
    host.press(host.find("filter-storage").unwrap()).unwrap();
    host.frame().unwrap();
    assert_eq!(host.url(), "/products?category=storage");
    assert_eq!(host.title(), Some("Foldroom objects"));
    assert!(host.find("product-paper-lamp").is_none());
    host.take_native_aim();
    host.press(host.find("nav-docs").unwrap()).unwrap();
    host.frame().unwrap();
    host.press(host.find("article-repeat-link").unwrap())
        .unwrap();
    host.frame().unwrap();
    let target = host.find("article-repeat").unwrap();
    assert!(host.take_native_aim().contains(&(target, false)));
    host.press(host.find("nav-form").unwrap()).unwrap();
    host.frame().unwrap();
    let field = host.find("reply-address").unwrap();
    host.submit(field).unwrap();
    host.frame().unwrap();
    assert!(host.find("form-error").is_some());
    host.enter(field, "user@example.test".into()).unwrap();
    host.frame().unwrap();
    host.submit(field).unwrap();
    host.frame().unwrap();
    assert!(host.find("form-success").is_some());
    let mut info = describe(&root, &plan, false).unwrap();
    decode(&encode(&info, &plan).unwrap()).unwrap();
    let hero = info.images.files.get_mut("assets/hero.svg").unwrap();
    let (size, record) = exact_linux_api::illustration(hero).unwrap();
    assert_eq!(size, (960., 480.));
    assert!(record.nodes.len() >= 7);
    hero.truncate(8);
    assert!(encode(&info, &plan)
        .and_then(|bytes| decode(&bytes))
        .is_err());
    let other = tempfile::tempdir().unwrap();
    let assets = other.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    std::fs::copy(root.join("assets/object.svg"), assets.join("object.svg")).unwrap();
    std::fs::write(
        assets.join("hero.svg"),
        r#"<svg><image href="https://example.invalid/image.png"/></svg>"#,
    )
    .unwrap();
    let error = describe(other.path(), &plan, false).unwrap_err();
    assert!(error.contains("hero.svg"), "{error}");
}

#[test]
fn seeded_readonly_and_invalid_follow_the_current_field() {
    let plan=contract::compile(r#"
component App:
  state locked = true
  state draft = "kept"
  action unlock:
    locked = false
  action write(value: string):
    draft = value
  view:
    column:
      input value=draft input=write aria-label="Title" readonly=locked aria-invalid=(draft == "") testId="field"
      button press=unlock testId="unlock":
        text "Unlock"
      text draft testId="mirror"
"#).unwrap();
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan.clone(),
        "/",
        (),
        (),
        (440, 520),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let field = host.find("field").unwrap();
    host.enter(field, "discard".into()).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("mirror").as_deref(), Some("kept"));
    host.press(host.find("unlock").unwrap()).unwrap();
    host.frame().unwrap();
    host.enter(field, String::new()).unwrap();
    host.frame().unwrap();
    assert_eq!(host.field_text(field), "");
    let prefs = host.companion().nodes[&field]
        .preferences
        .as_deref()
        .unwrap();
    assert!(!prefs.read_only);
    assert_eq!(prefs.invalid.as_deref(), Some("true"));
    let root = tempfile::tempdir().unwrap();
    describe(root.path(), &plan, false).unwrap();
}

#[test]
fn seeded_grid_reflows_with_the_available_space() {
    let plan = contract::compile(include_str!("../trials/gtk/grid.contract")).unwrap();
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan.clone(),
        "/",
        (),
        (),
        (900, 500),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    fn point(host: &exact_linux::Host, id: &str) -> (i32, i32) {
        let n = host.snapshot().item(host.find(id).unwrap()).unwrap().node;
        (n.x.round() as i32, n.y.round() as i32)
    }
    host.frame().unwrap();
    assert_eq!(point(&host, "a").1, point(&host, "c").1);
    assert!(point(&host, "c").0 > 560);
    host.resize((480, 500)).unwrap();
    host.frame().unwrap();
    assert!(point(&host, "c").1 > point(&host, "a").1);
    assert_eq!(point(&host, "c").0, point(&host, "a").0);
    assert_eq!(point(&host, "left").1, point(&host, "right").1);
    assert!(point(&host, "right").0 >= 230);
    let swatch = host.snapshot().item(host.find("swatch").unwrap()).unwrap();
    assert_eq!(swatch.node.height.round(), 80.);
    let dir = tempfile::tempdir().unwrap();
    describe(dir.path(), &plan, false).unwrap();
    let dashed = include_str!("../trials/gtk/grid.contract").replacen("solid", "dashed", 1);
    assert!(describe(dir.path(), &contract::compile(&dashed).unwrap(), false).is_err());
}

#[test]
fn seeded_swipe_requires_the_motion_runner_and_a_single_program() {
    let source = include_str!("../trials/gtk/swipe.contract");
    let plan = contract::compile(source).unwrap();
    let root = tempfile::tempdir().unwrap();
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan.clone(),
        "/",
        (),
        (),
        (480, 450),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let node = host.find("item-Amber").unwrap();
    let generation = host.snapshot().item(node).unwrap().node.generation;
    let data = host.companion().nodes[&node].dataset.as_deref().unwrap();
    assert!(exact_linux_api::gesture_spec(data).is_some());
    host.gesture(
        node,
        generation.wrapping_add(1),
        exact_motion::gesture::GestureCommitKind::SwipeLeft,
    )
    .unwrap();
    host.frame().unwrap();
    assert_eq!(host.find("item-Amber"), Some(node));
    host.gesture(
        node,
        generation,
        exact_motion::gesture::GestureCommitKind::SwipeLeft,
    )
    .unwrap();
    host.frame().unwrap();
    assert!(host.find("item-Amber").is_none());
    assert!(host.find("item-Birch").is_some());
    let info = describe(root.path(), &plan, false).unwrap();
    assert_eq!(info.provider(&plan).runner(), "exact-linux-motion");
    let bytes = encode(&info, &plan).unwrap();
    assert!(exact_linux_api::decode_for::<false>(&bytes).is_err());
    assert!(decode(&bytes).is_ok());
    assert_ne!(info.provider(&plan).protocol(), Provider::Plain.protocol());
    let text = contract::compile(
        r#"
component App:
  view:
    text "label" gesture="swipe(left)"
"#,
    )
    .unwrap();
    assert!(describe(root.path(), &text, false).is_err());
    for other in [
        "swipe(left); tap(taps=2); simultaneous(0, 1)",
        "swipe(left); pan; simultaneous(0, 1)",
        "swipe(left, scroll=block)",
    ] {
        let changed = source.replace("swipe(left, knee=56, commit=110, resistance=0.2)", other);
        let plan = contract::compile(&changed).unwrap();
        assert!(describe(root.path(), &plan, false).is_err(), "{other}");
    }
}

#[test]
fn seeded_sheet_requires_handoff_and_a_mounted_detent_target() {
    let source = include_str!("../trials/gtk/sheet.contract");
    let plan = contract::compile(source).unwrap();
    let root = tempfile::tempdir().unwrap();
    let app = describe(root.path(), &plan, false).unwrap();
    assert_eq!(app.provider(&plan).runner(), "exact-linux-motion");
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan.clone(),
        "/",
        (),
        (),
        (540, 520),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let read_offset = |host: &exact_linux::Host| {
        host.companion().nodes[&host.find("sheet").unwrap()]
            .translation
            .unwrap_or_default()[1]
    };
    let node = host.find("sheet").unwrap();
    let generation = host.snapshot().item(node).unwrap().node.generation;
    for (target, velocity, expected) in [
        (-60., f64::NAN, 0.),
        (-120., -75.5, -120.),
        (-60., 5., -60.),
    ] {
        let action = exact_motion::gesture::GestureCommitKind::DetentRelease { target, velocity };
        host.gesture(node, generation, action).unwrap();
        host.frame().unwrap();
        assert_eq!(read_offset(&host), expected);
        let speed = if velocity.is_finite() { velocity } else { 0. };
        assert_eq!(
            host.text("speed").unwrap(),
            format!("Release speed: {speed}")
        );
    }
    host.press(host.find("reset").unwrap()).unwrap();
    host.frame().unwrap();
    assert_eq!(read_offset(&host), 0.);
    let no_transfer = contract::compile(&source.replace("handoff", "simultaneous")).unwrap();
    assert!(describe(root.path(), &no_transfer, false).is_err());
}

#[test]
fn seeded_drawer_uses_the_current_height_and_valid_release() {
    use exact_motion::gesture::GestureCommitKind::HeightRelease;
    let source = include_str!("../trials/gtk/drawer.contract");
    let plan = contract::compile(source).unwrap();
    let root = tempfile::tempdir().unwrap();
    describe(root.path(), &plan, false).unwrap();
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan,
        "/",
        (),
        (),
        (540, 520),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let node = host.find("drawer").unwrap();
    let generation = host.snapshot().item(node).unwrap().node.generation;
    for (height, velocity, expected, count) in [
        (-20., 10., 64., 0),
        (124., f64::INFINITY, 64., 0),
        (124., 150., 124., 1),
        (64., -50., 64., 2),
    ] {
        host.gesture(node, generation, HeightRelease { height, velocity })
            .unwrap();
        host.frame().unwrap();
        assert_eq!(host.snapshot().item(node).unwrap().node.height, expected);
        assert_eq!(
            host.text("result").unwrap(),
            format!("Height: {expected}, releases: {count}")
        );
        if count > 0 {
            assert_eq!(host.text("speed").unwrap(), format!("Speed: {velocity}"));
        }
    }
    let leak = contract::compile(&source.replace("64 124)", "64 124, scroll=handoff)")).unwrap();
    assert!(describe(root.path(), &leak, false).is_err());
}

#[test]
fn seeded_hold_and_drag_preserves_event_order_and_rejects_a_second_owner() {
    use exact_motion::gesture::GestureCommitKind::*;
    let source = include_str!("../trials/gtk/hold.contract");
    let root = tempfile::tempdir().unwrap();
    let plan = contract::compile(source).unwrap();
    describe(root.path(), &plan, false).unwrap();
    for changed in [
        "simultaneous(0, 1)",
        "sequence(1, 0)",
        "sequence(0, 1, gap=0.4)",
    ] {
        let altered = contract::compile(&source.replace("sequence(0, 1)", changed)).unwrap();
        assert!(describe(root.path(), &altered, false).is_err());
    }
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan,
        "/",
        (),
        (),
        (540, 520),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let node = host.find("parcel").unwrap();
    let generation = host.snapshot().item(node).unwrap().node.generation;
    host.gesture(node, generation, LongPress).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").unwrap(), "Holds: 1, drops: 0");
    host.gesture(node, generation, PanRelease { vx: 22., vy: -6. })
        .unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").unwrap(), "Holds: 1, drops: 1");
    assert_eq!(host.text("speed").unwrap(), "Speed: 28");
}

#[test]
fn seeded_photo_has_one_transform_release_and_a_separate_double_tap() {
    use exact_motion::gesture::GestureCommitKind::*;
    let source = include_str!("../trials/gtk/photo.contract");
    let root = tempfile::tempdir().unwrap();
    let plan = contract::compile(source).unwrap();
    describe(root.path(), &plan, false).unwrap();
    for bad in [
        source.replace("taps=2", "taps=3"),
        source.replace("simultaneous", "exclusive"),
        source.replace("text \"December\"", "text \"December\" scale=zoom"),
    ] {
        let bad = contract::compile(&bad).unwrap();
        assert!(describe(root.path(), &bad, false).is_err());
    }
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan,
        "/",
        (),
        (),
        (540, 520),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    let node = host.find("card").unwrap();
    let generation = host.snapshot().item(node).unwrap().node.generation;
    for scale in [0., f64::NAN, 1.5] {
        host.gesture(
            node,
            generation,
            TransformRelease {
                x: 21.,
                y: -9.,
                scale,
                vx: 11.,
                vy: 6.,
                vscale: -3.,
            },
        )
        .unwrap();
        host.frame().unwrap();
    }
    assert_eq!(host.companion().nodes[&node].scale, Some(1.5));
    assert_eq!(
        host.text("details").unwrap(),
        "Transform: 21, -9, 1.5, speed: 14"
    );
    assert_eq!(host.text("status").unwrap(), "Releases: 1, resets: 0");
    host.gesture(node, generation, DoubleTap).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").unwrap(), "Releases: 1, resets: 1");
    assert_eq!(host.companion().nodes[&node].translation, Some([0., 0.]));
}

#[test]
fn seeded_reorder_uses_the_full_list_and_the_destination_generation() {
    use exact_motion::gesture::{GestureCommitKind, ReorderDropCommit};
    let (root, plan) = app("apple-gestures");
    let source = std::fs::read_to_string(root.join("app.contract")).unwrap();
    let conflict = source.replace(r#"touch-action="none""#, r#"touch-action="pan-y""#);
    assert!(describe(&root, &contract::compile(&conflict).unwrap(), false).is_err());
    let product = describe(&root, &plan, false).unwrap();
    assert_eq!(product.provider(&plan), Provider::Motion);
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan,
        "/",
        (),
        (),
        (740, 810),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    host.press(host.find("tab-reorder").unwrap()).unwrap();
    host.frame().unwrap();
    let commit = |host: &mut exact_linux::Host,
                  from: &str,
                  to: &str,
                  key: &str,
                  before: Option<&str>,
                  stale: bool| {
        let node = host.find(to).unwrap();
        let generation = host.snapshot().item(node).unwrap().node.generation;
        let action = GestureCommitKind::ReorderDrop(Box::new(ReorderDropCommit {
            from_list_id: from.into(),
            to_list_id: to.into(),
            item_key: key.into(),
            before_key: before.map(str::to_owned),
        }));
        host.gesture(node, generation + u32::from(stale), action)
            .unwrap();
        host.frame().unwrap();
    };
    let parts = host.reorders();
    use exact_core_engine::ReorderPart::{Handle, List, Row};
    assert!(parts
        .iter()
        .any(|p| matches!(p, List { id, count: 12, .. } if id == "single-list")));
    assert!(parts
        .iter()
        .any(|p| matches!(p, Handle { id, disabled: false, .. } if id == "col-todo")));
    assert!(parts
        .iter()
        .any(|p| matches!(p, Row { key, index: 0, .. } if key == "t1")));
    let list = "single-list";
    let todo = "col-todo";
    let done = "col-done";
    commit(&mut host, list, list, "t1", Some("t2"), false);
    commit(&mut host, list, list, "t1", Some("missing"), false);
    commit(&mut host, list, list, "t1", Some("t4"), true);
    commit(&mut host, list, done, "t1", None, false);
    assert_eq!(host.text("reorder-status").unwrap(), "Drops: 0 · none");
    commit(&mut host, list, list, "t12", Some("t2"), false);
    assert_eq!(
        host.text("single-summary").unwrap(),
        "1. Single List (t1, t12, t2, t3)"
    );
    commit(&mut host, todo, done, "c2", None, false);
    assert_eq!(
        host.text("board-summary").unwrap(),
        "2. Group Board (Todo: c1,c3 | Done: c2)"
    );
    commit(&mut host, todo, done, "c2", None, false);
    assert_eq!(
        host.text("reorder-status").unwrap(),
        "Drops: 2 · c2:col-todo->col-done@end"
    );
    commit(&mut host, done, todo, "c2", Some("c1"), false);
    assert_eq!(
        host.text("board-summary").unwrap(),
        "2. Group Board (Todo: c2,c1,c3 | Done: )"
    );
}

#[test]
fn seeded_device_routes_keep_the_origin_boundary() {
    use exact_linux_api::{origin, Payload};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    let project = tempfile::tempdir().unwrap();
    let dir = project.path();
    std::fs::copy(root.join("app.json"), dir.join("app.json")).unwrap();
    let compile = |detail: &str| {
        let body = include_str!("../../../apps/notes/fixtures/local/app.contract").replace(
            "    column gap=8:",
            &format!("    column gap=8:\n      if top(nav).name == \"note\":\n        {detail}"),
        );
        let path = dir.join("app.contract");
        std::fs::write(
            &path,
            format!("routes nav:\n  home \"/\":\n    note \"/notes/:id\"\n{body}"),
        )
        .unwrap();
        contract::compile_path_collection_mapped(&path)
            .unwrap()
            .envelope
    };
    let (mut app, plan) = origin::describe(dir, compile("text top(nav).params.id"), false).unwrap();
    let bytes = encode(&app, &plan).unwrap();
    let (_, selected) = origin::decode(&bytes).unwrap();
    assert!(selected.plan().router.is_some());
    assert!(decode(&bytes).is_err());

    // The root screen does not expose this link. Direct entry would.
    let link = compile("link href=\"/\":\n          text \"Home\"");
    assert!(origin::describe(dir, link.clone(), true).is_err());
    app.payload = Some(Payload::Device(link));
    assert!(origin::decode(&encode(&app, &plan).unwrap()).is_err());
}

#[test]
fn seeded_origin_requires_the_collection_runner() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/notes/fixtures/local");
    let c = contract::compile_path_collection_mapped(&root.join("app.contract")).unwrap();
    use exact_linux_api::origin;
    let (app, p) = origin::describe(&root, c.envelope, false).unwrap();
    assert_eq!(app.provider(&p).runner(), "exact-linux-origin");
    let bytes = encode(&app, &p).unwrap();
    assert!(decode(&bytes).is_err());
    let (mut restored, selected) = origin::decode(&bytes).unwrap();
    assert_eq!(p.app_id, selected.plan().app_id);
    restored.id = "com.exact.elsewhere".into();
    assert!(origin::decode(&encode(&restored, &p).unwrap()).is_err());
    let other = root.join("../../release");
    let c = contract::compile_path_collection_mapped(&other.join("app.contract")).unwrap();
    assert!(origin::describe(&other, c.envelope, false).is_err());
    let (root, ordinary) = self::app("hello");
    let plain = describe(&root, &ordinary, false).unwrap();
    assert!(origin::decode(&encode(&plain, &ordinary).unwrap()).is_err());
}

#[test]
fn seeded_portable_glyphs_keep_their_paint_and_refuse_damaged_geometry() {
    let (root, _) = app("hello");
    let plan = contract::compile(
        "component App:\n  view:\n    row:\n      image \"symbol:bag-fill\"\n      image \"symbol:sparkles\"\n",
    ).unwrap();
    let mut app = describe(&root, &plan, false).unwrap();
    let bytes = app.images.files.get_mut("symbol:bag-fill").unwrap();
    let icon = exact_vector::record::decode_runtime(bytes).unwrap();
    let shape = icon.nodes[0].shape.as_ref().unwrap();
    assert!(shape.even_odd && matches!(shape.fill, exact_vector::record::Paint::Current));
    bytes.truncate(3);
    let package = encode(&app, &plan).unwrap();
    assert!(decode(&package).is_err());
}

#[test]
fn seeded_game_hud_edits_preserve_the_provider_contract() {
    for name in ["chronobounce", "vector-swarm", "plant-life"] {
        let (root, plan) = app(name);
        let game = describe(&root, &plan, false).unwrap();
        let runner = game.provider(&plan);
        assert_eq!(runner.runner(), format!("exact-linux-{name}"));
        let (copy, p) = decode(&encode(&game, &plan).unwrap()).unwrap();
        assert_eq!(copy.provider(&p), runner);
        let (other, _) = app(if name == "chronobounce" {
            "vector-swarm"
        } else {
            "chronobounce"
        });
        assert!(describe(&other, &plan, true).is_err());
    }
    let (root, plan) = app("chronobounce");
    let (plain, _) = app("hello");
    assert!(describe(&plain, &plan, false).is_err());
    let source = std::fs::read_to_string(root.join("app.contract")).unwrap();
    let edit = |from: &str, to: &str| {
        assert!(source.contains(from));
        contract::compile(&source.replace(from, to)).unwrap()
    };
    let edited = edit("button press=say(\"fire\")",
        "button press=say(\"fire\"):\n            text \"Launch\"\n          button press=say(\"fire\")");
    describe(&root, &edited, true).unwrap();
    assert!(contract::compile(&source.replace(
        r#"postMessage(cmd, "world")"#,
        r#"postMessage(cmd, "other")"#
    ))
    .is_err());
    for bad in [
        edit("say(\"fire\")", "say(\"misspelled\")"),
        edit(
            r#"postMessage(cmd, "world")"#,
            r#"postMessage("unexpected", "world")"#,
        ),
        edit("score: number,", "score: number,\n  extra: number,"),
        edit(
            "width=\"100%\" height=\"100%\"",
            "width=\"90%\" height=\"100%\"",
        ),
    ] {
        assert!(describe(&root, &bad, true).is_err());
        let package = encode(&describe(&root, &plan, false).unwrap(), &bad).unwrap();
        assert!(decode(&package).is_err());
    }
}

#[test]
fn seeded_desktop_commands_keep_their_window_owner() {
    let root = tempfile::tempdir().unwrap();
    let commands = include_str!("../../macos/tests/menus/app.contract");
    let plan = contract::compile(commands).unwrap();
    let app = describe(root.path(), &plan, false).unwrap();
    let runner = app.provider(&plan);
    assert_eq!(runner.runner(), "exact-linux-commands");
    assert_ne!(runner.protocol(), Provider::Plain.protocol());
    let package = encode(&app, &plan).unwrap();
    let (decoded, restored) = decode(&package).unwrap();
    assert_eq!(decoded.provider(&restored), runner);
    let status = commands.replacen("-exact-menu=\"edit\"", "-exact-menu=\"status\"", 1);
    let plan = contract::compile(&status).unwrap();
    assert!(describe(root.path(), &plan, false)
        .unwrap_err()
        .contains("status"));
    let plan = contract::compile(
        r#"component App:
  state n = 0
  action add:
    n = n + 1
  view:
    button "Add" press=add aria-keyshortcuts="Meta+I"
"#,
    )
    .unwrap();
    let shortcut = describe(root.path(), &plan, false).unwrap();
    assert_eq!(shortcut.provider(&plan), runner);
    let (_, hello) = self::app("hello");
    let simple = describe(root.path(), &hello, false).unwrap();
    assert_eq!(simple.provider(&hello), Provider::Plain);
}

#[test]
fn seeded_duplicate_chords_follow_the_enabled_owner() {
    let plan = contract::compile(include_str!("../../macos/tests/menus/app.contract")).unwrap();
    let mut host: exact_linux::Host = exact_linux::Host::boot_product(
        plan,
        "/",
        (),
        (),
        (540, 620),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    let commands = |h: &exact_linux::Host| h.commands(|s| Some(s.replace("Meta+", "Control+")));
    host.frame().unwrap();
    let before = commands(&host);
    let winner = |items: &[exact_core_engine::DesktopCommand<String>], key: &str| {
        let mut matches = items
            .iter()
            .filter(|item| item.keys.iter().any(|k| k == key));
        let title = matches.next().unwrap().title.clone();
        assert!(matches.next().is_none());
        title
    };
    assert_eq!(winner(&before, "Control+Shift+Z"), "Send now");
    assert_eq!(winner(&before, "Control+U"), "Alternate");
    let mute = before.iter().find(|c| c.title == "Mute").unwrap();
    assert!(!mute.checked);
    host.press(mute.node).unwrap();
    host.frame().unwrap();
    let after = commands(&host);
    assert_eq!(winner(&after, "Control+Shift+Z"), "Retry");
    assert!(after.iter().any(|c| c.title == "Unmute" && c.checked));
    host.press(host.find("expand").unwrap()).unwrap();
    host.frame().unwrap();
    let expanded = commands(&host);
    assert_eq!(winner(&expanded, "Control+U"), "Other");
}

#[test]
fn seeded_shortcut_only_edit_updates_a_stationary_button() {
    let plan = contract::compile(
        r#"component Commands:
  state moved = false
  action rebind:
    moved = !moved
  view:
    button "Change key" press=rebind testId="change" aria-keyshortcuts=(moved ? "Meta+J" : "Meta+K")
"#,
    )
    .unwrap();
    let mut h: exact_linux::Host = exact_linux::Host::boot_product(
        plan,
        "/",
        (),
        (),
        (540, 620),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    h.frame().unwrap();
    let id = h.find("change").unwrap();
    assert_eq!(
        h.companion().nodes[&id].aria_keyshortcuts.as_deref(),
        Some("Meta+K")
    );
    h.press(id).unwrap();
    h.frame().unwrap();
    assert_eq!(
        h.companion().nodes[&id].aria_keyshortcuts.as_deref(),
        Some("Meta+J")
    );
}

#[test]
fn seeded_submission_selects_a_separate_presenter() {
    for name in ["navigation-forms", "studio"] {
        let (root, plan) = app(name);
        let info = describe(&root, &plan, false).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(info.provider(&plan).runner(), "exact-linux-sends");
        let (copy, restored) = decode(&encode(&info, &plan).unwrap()).unwrap();
        assert_eq!(copy.provider(&restored), info.provider(&plan));
    }
    let (root, _) = app("navigation-forms");
    let source = std::fs::read_to_string(root.join("app.contract")).unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(root.join("app.json"), dir.path().join("app.json")).unwrap();
    let file = dir.path().join("app.contract");
    std::fs::write(
        &file,
        source.replace(
            "url \"http://127.0.0.1:43189/api/items\"",
            "url \"http://127.0.0.1:43189/api/items\"\n  method \"POST\"",
        ),
    )
    .unwrap();
    let resource = contract::compile_path(&file).unwrap();
    assert!(describe(&root, &resource, false)
        .unwrap_err()
        .contains("read-only GraphQL"));
    for replacement in [
        "method \"DELETE\"",
        "method \"PATCH\"\n  header \"X-Custom\" \"one\"",
        "method \"PATCH\"\n  header \"Content-Type\" \"text/html\"",
    ] {
        std::fs::write(&file, source.replace("method \"PATCH\"", replacement)).unwrap();
        let plan = contract::compile_path(&file).unwrap();
        assert!(describe(&root, &plan, false).is_err(), "{replacement}");
    }
}

#[test]
fn seeded_photograph_has_the_same_rotated_pixels_offline_and_online() {
    use exact_linux_api::{png, raster};
    use image::{
        codecs::{jpeg::JpegEncoder, webp::WebPEncoder},
        ExtendedColorType, ImageEncoder,
    };
    // Little-endian TIFF with one Orientation entry, 90 degrees clockwise.
    let exif = [
        73, 73, 42, 0, 8, 0, 0, 0, 1, 0, 18, 1, 3, 0, 1, 0, 0, 0, 6, 0, 0, 0, 0, 0, 0, 0,
    ];
    let mut jpeg = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut jpeg, 95);
    encoder.set_exif_metadata(exif.to_vec()).unwrap();
    let mut rgb = vec![20; 16 * 8 * 3];
    rgb[16 * 4 * 3..].fill(210);
    encoder
        .write_image(&rgb, 16, 8, ExtendedColorType::Rgb8)
        .unwrap();
    let mut webp = Vec::new();
    let mut encoder = WebPEncoder::new_lossless(&mut webp);
    encoder.set_exif_metadata(exif.to_vec()).unwrap();
    let mut rgba = vec![20; 16 * 8 * 4];
    rgba[16 * 4 * 4..].fill(210);
    encoder
        .write_image(&rgba, 16, 8, ExtendedColorType::Rgba8)
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir(tmp.path().join("assets")).unwrap();
    for (ext, data) in [("jpg", &jpeg), ("jpeg", &jpeg), ("webp", &webp)] {
        let source = format!("assets/portrait.{ext}");
        let input =
            format!("component App:\n  view:\n    image \"{source}\" aria-label=\"Portrait\"\n");
        let plan = contract::compile(&input).unwrap();
        let path = tmp.path().join(&source);
        std::fs::write(&path, data).unwrap();
        let info = describe(tmp.path(), &plan, false).unwrap();
        let installed = encode(&info, &plan).unwrap();
        std::fs::remove_file(&path).unwrap();
        let (loaded, _) = decode(&installed).unwrap();
        let baked = png(&loaded.images.files[&source]).unwrap();
        let live = raster(data).unwrap();
        assert_eq!((live.width, live.height), (8, 16));
        assert_eq!((baked.width, baked.height), (8, 16));
        assert_eq!(live.rgba, baked.rgba);
        assert!(live.rgba[0] > 180 && live.rgba[7 * 4] < 45);
        assert_eq!(live.rgba[3], if ext == "webp" { 210 } else { 255 });
        assert!(raster(&data[..data.len() - 2]).is_err());
        std::fs::write(&path, if ext == "webp" { &jpeg } else { &webp }).unwrap();
        assert!(describe(tmp.path(), &plan, false).is_err());
    }
    let mut huge = Vec::new();
    WebPEncoder::new_lossless(&mut huge)
        .write_image(&vec![0; 8193 * 3], 8193, 1, ExtendedColorType::Rgb8)
        .unwrap();
    assert!(raster(&huge).is_err());
    // Set the animation bit on the extended WebP container.
    assert_eq!(&webp[12..16], b"VP8X");
    webp[20] |= 2;
    assert!(raster(&webp).is_err());
    assert!(raster(b"unrecognized").is_err());
    assert!(raster(&vec![0; 8 * 1024 * 1024 + 1]).is_err());
}
