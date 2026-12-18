use super::*;

const CARDS: &str = include_str!("../../trials/gtk/transfer.contract");

#[test]
fn seeded_transfer_checks_the_whole_plan_on_build_and_load() {
    let root = tempfile::tempdir().unwrap();
    let cards = contract::compile(CARDS).unwrap();
    let plain = contract::compile("component App:\n  view:\n    text \"No cards\"\n").unwrap();
    for dev in [false, true] {
        let app = describe(root.path(), &cards, dev).unwrap();
        let presenter = app.provider(&cards);
        assert_eq!(presenter.runner(), "exact-linux-transfer");
        for other in [Provider::Plain, Provider::Commands] {
            assert_ne!(presenter.protocol(), other.protocol());
        }
        let bytes = encode(&app, &cards).unwrap();
        let (loaded, plan) = exact_linux_api::decode_desktop::<false, false>(&bytes).unwrap();
        assert_eq!(loaded.provider(&plan), presenter);
        assert_eq!(loaded.provider(&plain), Provider::Plain);
    }
    let dormant = contract::compile(r#"component App:
  state visible = false
  view:
    column:
      text "Notes"
      if visible:
        link href="/notes" draggable=true dataTransfer=DataTransfer(text="Tea", type="x-exact/card", data="42"):
          text "Tea"
"#).unwrap();
    let app = describe(root.path(), &dormant, false).unwrap();
    assert_eq!(app.provider(&dormant).runner(), "exact-linux-transfer");
}

#[test]
fn seeded_transfer_refuses_unsupported_offers_even_with_a_fresh_package_digest() {
    let root = tempfile::tempdir().unwrap();
    let cards = contract::compile(CARDS).unwrap();
    let app = describe(root.path(), &cards, false).unwrap();
    for (before, after) in [
        (r#"type="x-exact/card""#, r#"type="text/plain""#),
        (r#"type="x-exact/card""#, "type=item"),
    ] {
        let bad = contract::compile(&CARDS.replace(before, after)).unwrap();
        assert!(describe(root.path(), &bad, false).is_err(), "{after}");
        let wire = encode(&app, &bad).unwrap();
        assert!(decode(&wire).is_err(), "{after}");
    }
}

#[test]
fn seeded_transfer_public_text_keeps_commands_and_rejects_a_swapped_header() {
    use sha2::{Digest, Sha256};
    let root = tempfile::tempdir().unwrap();
    let plan = contract::compile(
        r#"component App:
  state title = "Tea"
  action edit(next: string):
    title = next
  view:
    column:
      input value=title input=edit aria-label="Title"
      link href="/" draggable=true dataTransfer=DataTransfer(text=title):
        text title
"#,
    )
    .unwrap();
    let app = describe(root.path(), &plan, false).unwrap();
    assert_eq!(app.provider(&plan).base(), Provider::Commands);
    let mut bytes = encode(&app, &plan).unwrap();
    let tag = b"transfer-v5";
    let at = bytes.windows(tag.len()).position(|s| s == tag).unwrap();
    bytes[at..at + tag.len()].copy_from_slice(b"commands-v8");
    let digest = Sha256::digest(&bytes[32..]);
    bytes[..32].copy_from_slice(&digest);
    assert_eq!(
        decode(&bytes).err().unwrap(),
        "incompatible Linux application"
    );
}

#[test]
fn seeded_transfer_rich_cards_and_photo_lists_keep_original_bytes() {
    use sha2::{Digest, Sha256};
    let root = tempfile::tempdir().unwrap();
    let assets = root.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    let path = assets.join("a.png");
    let sample = std::fs::read(app("apple-images").0.join("assets/sample.png")).unwrap();
    std::fs::write(&path, &sample).unwrap();
    std::fs::write(assets.join("unrelated.txt"), b"unrelated note").unwrap();
    let plain = contract::compile(CARDS).unwrap();
    for fields in [
        r#"text="Card", html="<b>Card</b>", pictures=["assets/a.png"]"#,
        r#"files=["assets/a.png"], names=["Trip"]"#,
    ] {
        let source = CARDS.replace(
            r#"text="Peak", type="x-exact/card", data="item-41""#,
            fields,
        );
        let plan = contract::compile(&source).unwrap();
        let info = describe(root.path(), &plan, false).unwrap();
        let bytes = encode(&info, &plan).unwrap();
        assert!(decode(&bytes).is_ok());
        assert!(!bytes.windows(14).any(|s| s == b"unrelated note"));
        assert!(decode(&encode(&info, &plain).unwrap()).is_err());
        let at = bytes
            .windows(sample.len())
            .position(|s| s == sample)
            .unwrap();
        let mut bad = bytes;
        bad[at] ^= 1;
        let digest = Sha256::digest(&bad[32..]);
        bad[..32].copy_from_slice(&digest);
        assert!(decode(&bad).is_err());
    }
    let rich =
        contract::compile(&CARDS.replace(r#"text="Peak","#, r#"text="Peak", html="<b>Peak</b>","#))
            .unwrap();
    let app = describe(root.path(), &rich, false).unwrap();
    let bytes = encode(&app, &rich).unwrap();
    assert!(decode(&bytes).is_ok());
    assert!(!bytes.windows(sample.len()).any(|s| s == sample));
}

#[cfg(unix)]
#[test]
fn seeded_transfer_rejects_links_outside_the_photo_root() {
    use std::{fs, os::unix::fs::symlink};
    let root = tempfile::tempdir().unwrap();
    let assets = root.path().join("assets");
    fs::create_dir(&assets).unwrap();
    let original = app("apple-images").0.join("assets/sample.png");
    symlink(&original, assets.join("a.png")).unwrap();
    let plan = contract::compile(&CARDS.replace(
        r#"text="Peak", type="x-exact/card", data="item-41""#,
        r#"files=["assets/a.png"], names=["Holiday"]"#,
    ))
    .unwrap();
    assert!(describe(root.path(), &plan, false).is_err());
    fs::remove_file(assets.join("a.png")).unwrap();
    fs::remove_dir(&assets).unwrap();
    symlink(original.parent().unwrap(), &assets).unwrap();
    assert!(describe(root.path(), &plan, true).is_err());
}

#[test]
fn seeded_transfer_spring_links_select_the_host_even_for_an_incoming_drag() {
    let dir = tempfile::tempdir().unwrap();
    let body = r#"routes nav:
  home "/":
    album "/album"
component App:
  state enabled = true
  view:
    column:
      link href="/album" springload=enabled:
        text "Album"
"#;
    let unrouted = contract::compile(&body[body.find("component App:").unwrap()..]).unwrap();
    assert!(describe(dir.path(), &unrouted, true).is_err());
    let ordinary = contract::compile(&body.replace(" springload=enabled", "")).unwrap();
    let plain = describe(dir.path(), &ordinary, false).unwrap();
    for content in [
        "",
        r#"
      link href="/album" draggable=true dataTransfer=DataTransfer(text="Peak", type="x-exact/card", data="42"):
        text "Card""#,
    ] {
        let plan = contract::compile(&format!("{body}{content}")).unwrap();
        let app = describe(dir.path(), &plan, false).expect("routed spring link");
        assert_eq!(app.provider(&plan).runner(), "exact-linux-transfer");
        let bytes = encode(&app, &plan).unwrap();
        assert!(decode(&bytes).is_ok());
        assert_ne!(plain.provider(&ordinary), app.provider(&plan));
        let mut older = bytes;
        let pos = older.windows(11).position(|s| s == b"transfer-v5").unwrap();
        older[pos + 10] = b'4';
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(&older[32..]);
        older[..32].copy_from_slice(&digest);
        assert!(decode(&older).is_err());
    }
}

#[test]
fn seeded_transfer_accepts_lift_appearance_and_checks_inactive_links_at_load() {
    use exact_schema::PropId;
    let root = tempfile::tempdir().unwrap();
    let mut plan = contract::compile(r#"component App:
  state show = false
  state radius = 9
  view:
    column:
      if show:
        link href="/" draggable=true dataTransfer=DataTransfer(text="Note") -exact-lift-shape=`inset(-8px round ${radius}px)` -exact-lift-background="-exact-grouped-background":
          text "Note"
"#).unwrap();
    let app = describe(root.path(), &plan, false).expect("styled lift");
    assert_eq!(app.provider(&plan).runner(), "exact-linux-transfer");
    assert!(decode(&encode(&app, &plan).unwrap()).is_ok());
    let index = |id: PropId| {
        plan.bindings
            .iter()
            .position(|b| b.kind == exact_plan::BindingKind::Prop && b.id == id as u16)
            .unwrap()
    };
    let ground = index(PropId::LiftBackground);
    let radius = index(PropId::LiftRadius);
    let draggable = index(PropId::Draggable);
    let rows = plan.bindings.iter().collect::<Vec<_>>();
    for (at, replacement) in [
        (ground, rows[radius]),
        (radius, rows[draggable]),
        (draggable, rows[radius]),
    ] {
        plan.bindings.to_mut()[at] = replacement;
        if at == ground {
            plan.bindings.to_mut()[at].id = PropId::LiftBackground as u16;
        }
        assert!(describe(root.path(), &plan, false).is_err());
        assert!(decode(&encode(&app, &plan).unwrap()).is_err());
        plan.bindings.to_mut()[at] = rows[at];
    }
    let role = plan
        .strings
        .iter()
        .position(|word| word == "-exact-grouped-background")
        .unwrap();
    plan.strings.set(role, "unknown");
    assert!(describe(root.path(), &plan, false).is_err());
    assert!(decode(&encode(&app, &plan).unwrap()).is_err());
}

#[test]
fn seeded_transfer_data_windows_require_both_the_service_and_the_transfer_protocol() {
    use exact_linux_api::decode_desktop;
    use sha2::{Digest, Sha256};
    use std::fs;

    let files = tempfile::tempdir().unwrap();
    let dir = files.path();
    let (notes, _) = app("notes");
    let original = fs::read_to_string(notes.join("app.contract")).unwrap();
    let text = original.replace(
        "      ListReadError()",
        r#"      ListReadError()
      link href="/" draggable=true dataTransfer=DataTransfer(text="Open note"):
        text "Card""#,
    );
    let file = dir.join("app.contract");
    fs::write(&file, text).unwrap();
    fs::copy(notes.join("app.forma"), dir.join("app.forma")).unwrap();
    fs::write(
        dir.join("app.json"),
        r#"{"app":{"id":"com.exact.notes","name":"Notes"}}"#,
    )
    .unwrap();
    let writable = contract::compile_path(&file).unwrap();
    let read = r#"source load() -> string:
  url "https://example.org/title"
component App:
  resource title = load() as shape string
  state visible = false
  view:
    column:
      text title
      if visible:
        link href="/" draggable=true dataTransfer=DataTransfer(text=title, type="x-exact/note", data="42"):
          text "Share"
"#;
    let readonly = contract::compile(read).unwrap();
    for (root, plan, base, name) in [
        (notes.as_path(), &writable, Provider::LocalCommands, "local"),
        (dir, &readonly, Provider::ReadsCommands, "reads"),
        (dir, &writable, Provider::SendsCommands, "sends"),
    ] {
        for dev in [false, true] {
            let app = describe(root, plan, dev).unwrap();
            let runner = app.provider(plan);
            assert_eq!(runner.base(), base);
            assert_eq!(runner.runner(), format!("exact-linux-{name}-transfer"));
            assert!(runner.protocol().ends_with(&format!("/{name}-transfer-v3")));
            let mut bytes = encode(&app, plan).unwrap();
            let (copy, decoded) = decode_desktop::<false, true>(&bytes).unwrap();
            assert_eq!(copy.provider(&decoded), runner);
            assert_eq!(
                decode_desktop::<false, false>(&bytes).err().unwrap(),
                "Linux application requires a data provider"
            );
            let original = runner.protocol();
            let pos = bytes
                .windows(original.len())
                .position(|b| b == original.as_bytes())
                .unwrap();
            bytes.splice(pos..pos + original.len(), base.protocol().bytes());
            let digest = Sha256::digest(&bytes[32..]);
            bytes[..32].copy_from_slice(&digest);
            assert_eq!(
                decode(&bytes).err().unwrap(),
                "incompatible Linux application"
            );
        }
    }
    let mut local = describe(&notes, &writable, false).unwrap();
    local.binding.as_mut().unwrap().rows.clear();
    assert!(decode(&encode(&local, &writable).unwrap()).is_err());
    let mut remote = describe(dir, &writable, false).unwrap();
    remote.id = "com.exact.other".into();
    assert!(decode(&encode(&remote, &writable).unwrap()).is_err());
    for bad in [
        read.replace("https:", "http:"),
        read.replace("text title", r#"text title gesture="swipe(left)""#),
        read.replace("x-exact/note", "text/plain"),
    ] {
        let plan = contract::compile(&bad).unwrap();
        assert!(describe(dir, &plan, false).is_err());
        let app = describe(dir, &readonly, false).unwrap();
        assert!(decode(&encode(&app, &plan).unwrap()).is_err());
    }
}
