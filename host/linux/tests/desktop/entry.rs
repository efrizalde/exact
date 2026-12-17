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
