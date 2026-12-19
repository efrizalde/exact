use super::*;
use std::os::unix::ffi::OsStringExt;

fn parse(args: &[&str]) -> Result<LaunchUrl, String> {
    LaunchUrl::split(&args.iter().map(OsString::from).collect::<Vec<_>>()).map(|v| v.0)
}

#[test]
fn seeded_entry_requires_a_single_local_path() {
    assert_eq!(parse(&[]).unwrap().url(), "/");
    for path in [
        "",
        "notes",
        "https://example.org",
        "//remote",
        "/a#b",
        "/a\\b",
        "/a\nb",
    ] {
        assert!(parse(&["--url", path]).is_err(), "{path:?}");
    }
    assert!(parse(&["--url", &format!("/{}", "a".repeat(8192))]).is_err());
    assert!(LaunchUrl::split(&["--url".into(), OsString::from_vec(vec![b'/', 0xff])]).is_err());
    for args in [
        &["--url"][..],
        &["--url", "/", "--verify"],
        &["--dev", "--url", "/"],
    ] {
        assert!(parse(args).is_err(), "{args:?}");
    }
    let flags = [OsString::from("--protocol")];
    assert_eq!(LaunchUrl::split(&flags).unwrap().1, &flags);
}

#[test]
fn seeded_entry_checks_the_router_before_opening_the_first_frame() {
    let source = r#"routes nav:
  home "/":
    note "/notes/:id: uint" ?edit: bool = false
component App:
  view:
    column:
      if top(nav).name == "note":
        text "Editor" testId="editor"
      else:
        text "Home" testId="home"
"#;
    let plan = contract::compile(source).unwrap();
    let plain = contract::compile("component App:\n  view:\n    text \"Plain\"\n").unwrap();
    parse(&["--url", "/"]).unwrap().check(&plain).unwrap();
    for bad in ["/missing", "/notes/abc", "/notes/1?edit=wrong"] {
        let entry = parse(&["--url", bad]).unwrap();
        assert!(entry.check(&plan).is_err(), "{bad}");
    }
    let path = "/notes/42?edit=true";
    let entry = parse(&["--url", path]).unwrap();
    assert!(entry.check(&plain).is_err());
    entry.check(&plan).unwrap();
    let mut host: crate::Host = crate::Host::boot(plan, entry.url(), (), (), (540, 480)).unwrap();
    host.frame().unwrap();
    assert_eq!(host.url(), path);
    assert!(host.find("home").is_none());
    assert_eq!(host.text("editor").as_deref(), Some("Editor"));
}

#[test]
fn seeded_entry_keeps_redirects_and_declared_not_found_destinations() {
    let plan = contract::compile(
        r#"routes nav:
  home "/":
    note "/notes/:id: uint"
  redirect "/n/:id: uint" -> note status=301
  notfound
component App:
  view:
    text top(nav).name testId="route"
"#,
    )
    .unwrap();
    for (path, destination, screen) in [
        ("/n/7", "/notes/7", "note"),
        ("/removed", "/removed", "notfound"),
    ] {
        let entry = parse(&["--url", path]).unwrap();
        entry.check(&plan).unwrap();
        let mut host: crate::Host =
            crate::Host::boot(plan.clone(), entry.url(), (), (), (540, 480)).unwrap();
        host.frame().unwrap();
        assert_eq!(host.url(), destination);
        assert_eq!(host.text("route").as_deref(), Some(screen));
    }
}

#[test]
fn seeded_package_releases_the_input_when_decode_returns() {
    use std::rc::Rc;
    for result in [Ok(42), Err(String::from("invalid package"))] {
        let bytes: Rc<[u8]> = Rc::from([42]);
        let input = Rc::downgrade(&bytes);
        let package = Package(bytes);
        let decoded = package.decode(|data| {
            assert_eq!(data, &[42]);
            result.clone()
        });
        assert_eq!(decoded, result);
        assert!(input.upgrade().is_none());
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_window_needs_a_back_button_only_for_routes_or_dialogs() {
    use gtk4::prelude::*;
    use std::{cell::Cell, rc::Rc, sync::mpsc};

    let page = "component App:\n  view:\n    main:\n      text \"Home\"\n";
    let routed = format!("routes nav:\n  home \"/\":\n    note \"/note\"\n{page}");
    let dialog = r#"component App:
  view:
    column:
      text "Page"
      dialog id="sheet" width=200 height=100:
        text "Details"
"#;
    for (source, needs_back) in [(page, false), (routed.as_str(), true), (dialog, true)] {
        let plan = contract::compile(source).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let app = api::describe(dir.path(), &plan, false).unwrap();
        let options = super::super::Options::single(&app, &plan, LaunchUrl::default(), false);
        let window = new_window("Title");
        let (tx, rx) = mpsc::channel();
        let visit = Rc::new(Cell::new(None));
        let button = back_button(&window, options.system_titlebar, tx, visit.clone());
        assert_eq!(window.titlebar().is_some(), needs_back, "{source}");
        assert_eq!(button.is_some(), needs_back);
        if let Some(back) = button {
            assert!(!back.is_visible());
            back.emit_clicked();
            assert!(rx.try_recv().is_err());
            for id in [1, 7] {
                visit.set(Some(id));
                back.emit_clicked();
                assert!(matches!(rx.try_recv(), Ok(super::super::Action::Back(v)) if v == id));
            }
        }
        window.destroy();
    }
}

#[test]
fn seeded_large_package_prepares_the_display_on_the_caller() {
    let caller = std::thread::current().id();
    let serial = |bytes| {
        let id = Package(bytes)
            .prepare(
                |_| Ok(std::thread::current().id()),
                || panic!("eager display"),
            )
            .unwrap();
        assert_eq!(id, caller);
    };
    serial(vec![0; (1 << 20) - 1]);
    let mut pictures = vec![0; 128 * 1024];
    pictures[64..72].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    serial(pictures.clone());
    pictures[65536..65544].copy_from_slice(b"\x89PNG\r\n\x1a\n");
    serial(pictures[1..].to_vec());
    let id = Package(pictures)
        .prepare(
            |_| Ok(std::thread::current().id()),
            || {
                assert_eq!(std::thread::current().id(), caller);
                Ok(())
            },
        )
        .unwrap();
    assert_ne!(id, caller);

    // Neither step may finish before both have started.
    let limit = std::time::Duration::from_secs(5);
    let (ready, reading) = std::sync::mpsc::channel();
    Package(vec![0; 1 << 20])
        .prepare(
            |_| {
                assert_ne!(std::thread::current().id(), caller);
                let (resume, paused) = std::sync::mpsc::channel();
                ready.send(resume).unwrap();
                paused.recv_timeout(limit).unwrap();
                Ok(())
            },
            || {
                assert_eq!(std::thread::current().id(), caller);
                reading.recv_timeout(limit).unwrap().send(()).unwrap();
                Ok(())
            },
        )
        .unwrap();
}

#[test]
fn seeded_large_package_reports_the_package_error_first() {
    let run = |result: Result<u32, String>| {
        Package(vec![0; 1 << 20]).prepare(|_| result.clone(), || Err("display".into()))
    };
    assert_eq!(run(Err("package".into())), Err("package".into()));
    assert_eq!(run(Ok(42)), Err("display".into()));
}

#[test]
fn seeded_window_skips_theme_probes_only_for_literal_pictures() {
    use super::super::Options;

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/apple-images");
    for (child, skip) in [
        (r#"image "assets/sample.png""#, true),
        (
            "svg width=30 height=30 aria-label=\"Indicator\":\n        circle cx=15 cy=15 r=10",
            true,
        ),
        ("if on:\n        image \"assets/sample.png\"", true),
        ("if on:\n        image \"symbol:home\"", false),
        (r#"image (on ? "symbol:refresh" : "symbol:add")"#, false),
        (
            "image \"assets/sample.png\"\n      if on:\n        text \"Later\"",
            false,
        ),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state on = false\n  view:\n    column:\n      {child}\n"
        ))
        .unwrap();
        let app = api::describe(&root, &plan, false).unwrap();
        let options = Options::single(&app, &plan, LaunchUrl::default(), false);
        assert_eq!(options.skip_theme_row, skip, "{child}");
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_window_measures_the_theme_unless_only_boxes_are_possible() {
    use super::super::{text, Options};

    let row = text::theme_row(false);
    assert!(row > 0.);
    for (child, expected) in [
        ("view(width=10, height=10)", 0.),
        (r#"text("Ready")"#, row),
        (r#"input(aria-label="Title", bind=title)"#, row),
        (r#"image "symbol:home""#, row),
        ("if title != \"\":\n        text(title)", row),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state title = \"\"\n  view:\n    column:\n      {child}\n"
        ))
        .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let app = api::describe(dir.path(), &plan, false).unwrap();
        let options = Options::single(&app, &plan, LaunchUrl::default(), false);
        assert_eq!(text::theme_row(options.skip_theme_row), expected, "{child}");
    }
}
