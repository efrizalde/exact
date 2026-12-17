use super::*;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn serve(
    app: &mut Installation,
    mut replies: Vec<Vec<u8>>,
    check: impl FnOnce(&Installation),
) -> Vec<String> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let addr = listener.local_addr().unwrap();
    app.origin = format!("http://{addr}/release/update.json");
    replies.reverse();
    let server = thread::spawn(move || {
        let mut requests = Vec::new();
        for socket in listener.incoming() {
            let mut socket = socket.unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut request = BufReader::new(&socket);
            let mut first = String::new();
            if request.read_line(&mut first).unwrap() == 0 {
                break;
            }
            requests.push(first.split_whitespace().nth(1).unwrap().to_string());
            for line in request.lines() {
                let line = line.unwrap().to_ascii_lowercase();
                if line.is_empty() {
                    break;
                }
                assert!(!line.starts_with("authorization:") && !line.starts_with("cookie:"));
            }
            if let Some(reply) = replies.pop() {
                let _ = socket.write_all(&reply);
            }
        }
        requests
    });
    check(app);
    drop(TcpStream::connect(addr).unwrap());
    server.join().unwrap()
}

fn ok(body: &[u8]) -> Vec<u8> {
    let mut reply = format!(
        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )
    .into_bytes();
    reply.extend(body);
    reply
}

#[test]
fn seeded_network_gtk_discovers_verified_bytes_without_selecting_before_health() {
    let (f, mut app) = plain();
    let package = bytes("test.app", "Express", false);
    let meta = signed(&f, 1, &package);
    let expected = format!("/release/blobs/{}", encode_hex(blob(&package).sha256));
    let cancel = AtomicBool::new(false);
    let requests = serve(&mut app, vec![ok(&meta), ok(&package)], |app| {
        let pending = online::fetch(app, ActiveRelease::Embedded, &cancel, || Some(NOW)).unwrap();
        assert!(pending.is_some(), "a real signed update should be ready");
        assert_eq!(
            app.launch().unwrap().active_release(),
            ActiveRelease::Embedded
        );
    });
    assert_eq!(requests, ["/release/update.json", &expected]);
}

#[test]
fn seeded_network_gtk_reuses_verified_stage_after_close_and_rechecks_expiry() {
    let (f, mut app) = plain();
    let package = bytes("test.app", "Express", false);
    let meta = signed(&f, 1, &package);
    let fetch = |app: &Installation, active| {
        online::fetch(app, active, &AtomicBool::new(false), || Some(NOW)).unwrap()
    };
    let embedded = ActiveRelease::Embedded;
    serve(&mut app, vec![ok(&meta), ok(&package)], |app| {
        drop(fetch(app, embedded).unwrap());
    });
    let retry = serve(&mut app, vec![ok(&meta)], |app| {
        let p = fetch(app, embedded).unwrap();
        assert!(p.select(|| Some(NOW + 11)).is_err());
        assert_eq!(app.store().unwrap().select_launch().unwrap(), embedded);
    });
    assert_eq!(retry, ["/release/update.json"]);
}

#[test]
fn seeded_network_gtk_checks_trust_before_blobs_and_keeps_rotation_on_failure() {
    let (f, mut app) = plain();
    let package = bytes("test.app", "Express", false);
    let meta = signed(&f, 1, &package);
    let mut signed: SignedUpdateMetadata = serde_json::from_slice(&meta).unwrap();
    signed.targets.push(' ');
    let bad = serde_json::to_vec(&signed).unwrap();
    let active = ActiveRelease::Embedded;
    let check =
        |app: &Installation| online::fetch(app, active, &AtomicBool::new(false), || Some(NOW));
    for data in [
        ok(&bad),
        ok(&vec![b' '; METADATA_JSON_LIMIT + 1]),
        b"HTTP/1.1 302 Found\r\nLocation: /board/update.json\r\nContent-Length: 0\r\n\r\n".to_vec(),
        b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 0\r\n\r\n".to_vec(),
    ] {
        let requests = serve(&mut app, vec![data], |app| assert!(check(app).is_err()));
        assert_eq!(requests, ["/release/update.json"]);
    }
    let mut root = f.root.clone();
    root.version += 1;
    let mut rotated: SignedUpdateMetadata = serde_json::from_slice(&meta).unwrap();
    rotated
        .root_chain
        .push(String::from_utf8(f.sign(&exact_trust::serialize_root(&root))).unwrap());
    let next = serde_json::to_vec(&rotated).unwrap();
    for body in [
        ok(&package[..package.len() - 1]),
        ok(&vec![0; package.len()]),
        ok(&vec![0; package.len() + 1]),
    ] {
        let req = serve(&mut app, vec![ok(&next), body], |app| {
            assert!(check(app).is_err());
        });
        assert_eq!(req.len(), 2);
        assert_eq!(app.store().unwrap().select_launch().unwrap(), active);
    }
    // A different document with the same version is not an accepted rotation.
    root.expires_at += 1;
    rotated.root_chain[0] = String::from_utf8(f.sign(&exact_trust::serialize_root(&root))).unwrap();
    let other = serde_json::to_vec(&rotated).unwrap();
    let req = serve(&mut app, vec![ok(&other)], |app| {
        assert!(check(app).is_err())
    });
    assert_eq!(req, ["/release/update.json"]);
    let req = serve(&mut app, vec![ok(&next), ok(&package)], |app| {
        check(app).unwrap().unwrap().select(|| Some(NOW)).unwrap();
    });
    assert_eq!(req.len(), 2);
    assert_eq!(app.launch().unwrap().open_asset(ASSET).unwrap(), package);
}

#[test]
fn seeded_network_gtk_skips_present_and_quarantined_packages() {
    let (f, mut app) = plain();
    let data = bytes("test.app", "Limited", false);
    let meta = signed(&f, 1, &data);
    let selected = select(&f, &app, 1, &data);
    let requests = serve(&mut app, vec![ok(&meta)], |app| {
        assert!(
            online::fetch(app, selected, &AtomicBool::new(false), || Some(NOW))
                .unwrap()
                .is_none()
        );
    });
    assert_eq!(requests, ["/release/update.json"]);
    finish(app.launch().unwrap(), false, false, false);
    finish(app.launch().unwrap(), false, false, false);
    let active = app.launch().unwrap().active_release();
    assert_eq!(active, ActiveRelease::Embedded);
    let requests = serve(&mut app, vec![ok(&meta)], |app| {
        assert!(online::fetch(app, active, &AtomicBool::new(false), || Some(NOW)).is_err());
    });
    assert_eq!(requests, ["/release/update.json"]);
    assert_eq!(app.store().unwrap().select_launch().unwrap(), active);
}

#[test]
fn seeded_network_gtk_checks_the_signed_package_before_selection() {
    let (f, mut app) = plain();
    let wrong = bytes("other.app", "Express", false);
    let meta = signed(&f, 1, &wrong);
    let active = ActiveRelease::Embedded;
    let cancel = AtomicBool::new(false);
    let req = serve(&mut app, vec![ok(&meta), ok(&wrong)], |app| {
        assert!(online::fetch(app, active, &cancel, || Some(NOW)).is_err());
    });
    assert_eq!(req.len(), 2);
    assert_eq!(app.store().unwrap().select_launch().unwrap(), active);
    let req = serve(&mut app, vec![], |app| {
        assert!(online::fetch(app, active, &AtomicBool::new(true), || Some(NOW)).is_err());
    });
    assert!(req.is_empty());
}
