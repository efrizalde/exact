use super::*;

fn reserve(group: &Arc<Budget>) -> Reservation {
    Reservation {
        group: group.clone(),
        window: Usage::default(),
        used: Usage::default(),
    }
}

#[test]
fn seeded_file_import_pins_private_copies_and_releases_the_last_preview() {
    let folder = tempfile::tempdir().unwrap();
    let image = folder.path().join("été\nmarin.png");
    let other = folder.path().join("note.txt");
    let png = include_bytes!("../../../../apps/apple-images/assets/sample.png");
    std::fs::write(&image, png).unwrap();
    std::fs::write(&other, b"hello").unwrap();
    let group = Arc::default();
    let cancel = gio::Cancellable::new();
    let batch = copy(vec![other, image.clone()], reserve(&group), &cancel).unwrap();
    let again = copy(vec![image.clone()], reserve(&group), &cancel).unwrap();
    std::fs::remove_file(image).unwrap();
    let fields: Vec<_> = batch.wire.split('\0').collect();
    assert_eq!(fields.len(), 8);
    assert_eq!(&fields[1..4], ["note.txt", "text/plain", "5"]);
    assert_eq!(fields[5], "été\nmarin.png");
    assert_eq!(fields[6], "image/png");
    assert_eq!(fields[7], png.len().to_string());
    assert!(!batch.wire.contains(folder.path().to_str().unwrap()));
    assert!(fields[0].starts_with("app:/tmp/picked/"));
    assert_eq!(fields[0], batch.entries[0].0);
    assert_eq!(fields[4], batch.entries[1].0);
    assert_ne!(fields[0], again.entries[0].0);
    assert_ne!(fields[4], again.entries[0].0);
    drop(again);
    assert!(batch.entries[0].1.clone().decode().is_none());
    let preview = batch.entries[1].1.clone();
    drop(batch);
    assert_eq!(group.storage.lock().unwrap().bytes, png.len() + 5);
    assert!(preview.decode().is_some());
    assert_eq!(group.storage.lock().unwrap().files, 0);
    assert_eq!(group.storage.lock().unwrap().bytes, 0);
}

#[test]
fn seeded_file_import_refuses_partial_special_cancelled_and_oversized_batches() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one");
    let link = dir.path().join("two");
    std::fs::write(&path, b"12").unwrap();
    std::os::unix::fs::symlink(&path, &link).unwrap();
    let group = Arc::default();
    let cancel = gio::Cancellable::new();
    for invalid in [
        link,
        dir.path().to_owned(),
        dir.path().join("missing"),
        "/dev/null".into(),
    ] {
        assert!(copy(vec![path.clone(), invalid], reserve(&group), &cancel).is_err());
        assert_eq!(group.storage.lock().unwrap().bytes, 0);
        assert_eq!(group.storage.lock().unwrap().files, 0);
    }
    assert!(copy(vec![path.clone(); MAX_BATCH + 1], reserve(&group), &cancel).is_err());
    let mut last = reserve(&group);
    last.window.bytes = MAX_BYTES - 1;
    assert_eq!(copy(vec![path.clone()], last, &cancel).err(), Some(FULL));
    let mut full = reserve(&group);
    full.window.files = MAX_FILES;
    assert_eq!(copy(vec![path.clone()], full, &cancel).err(), Some(FULL));
    let readers = [(); 4].map(|_| Reader::start(&group, &cancel).unwrap());
    assert!(Reader::start(&group, &cancel).is_none());
    drop(readers);
    assert!(Reader::start(&group, &cancel).is_some());
    let mut windows = [reserve(&group), reserve(&group)];
    for w in &mut windows {
        w.charge(MAX_FILES, MAX_BYTES).unwrap();
    }
    assert!(copy(vec![path.clone()], reserve(&group), &cancel).is_err());
    drop(windows);
    cancel.cancel();
    assert!(copy(vec![path.clone()], reserve(&group), &cancel).is_err());
    assert!(copy(vec![path], reserve(&group), &gio::Cancellable::new()).is_ok());
}

#[test]
fn seeded_file_import_requires_the_original_live_session_even_after_copying() {
    let plan = contract::compile(
        r#"component Attach:
  state count = 0
  action picked(items: Picked[]):
    count = count + 1
  view:
    column:
      input type="file" change=picked testId="attach" aria-label="Attachment"
      text `Count ${count}`
"#,
    )
    .unwrap();
    let mut host: crate::Host = crate::Host::boot(plan, "/", (), (), (300, 300)).unwrap();
    host.frame().unwrap();
    let node = host.find("attach").unwrap();
    let field = Arc::new(host.engine.picker(node).unwrap());
    let (tx, rx) = mpsc::channel();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("image.png");
    std::fs::write(
        &path,
        include_bytes!("../../../../apps/apple-images/assets/sample.png"),
    )
    .unwrap();
    let mut store = Store::default();
    for attempt in ["cancel", "reset", "commit", "replace"] {
        let (reply, mut result) = futures_channel::oneshot::channel();
        let cancel = gio::Cancellable::new();
        let request = Request {
            target: Target {
                visit: 0,
                node,
                generation: 0,
            },
            field: field.clone(),
            step: Step::Read(vec![path.clone()]),
            cancel: cancel.clone(),
            reply,
        };
        assert!(!store.handle(request, &tx, None, &mut host).unwrap());
        let Action::Files(done) = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap()
        else {
            panic!("missing selection")
        };
        match attempt {
            "reset" => {
                store.revoke();
                assert!(cancel.is_cancelled());
                assert!(store.reading.upgrade().is_some());
            }
            "cancel" => cancel.cancel(),
            _ => {}
        }
        let committed = store.handle(*done, &tx, None, &mut host).unwrap();
        if matches!(attempt, "reset" | "cancel") {
            assert!(!committed && store.previews.is_empty());
            assert!(result.try_recv().is_err());
        } else {
            assert!(committed);
            assert_eq!(result.try_recv().unwrap().unwrap(), Ok("image.png".into()));
            host.frame().unwrap();
        }
    }
    assert_eq!(store.previews.len(), 2);
    for (key, preview) in &store.previews {
        assert!(!store.previews.contains_key(&format!("{key}/..")));
        assert!(preview.clone().decode().is_some());
    }
    let decoding = store.previews.values().next().unwrap().clone();
    store.revoke();
    assert!(store.previews.is_empty());
    let budget = store.private.as_ref().unwrap();
    assert_eq!(budget.storage.lock().unwrap().files, 1);
    drop(decoding);
    assert_eq!(budget.storage.lock().unwrap().files, 0);
}

#[cfg(feature = "origin")]
pub(in crate::desktop) fn pick(
    input: &Sender<Action>,
    control: &Control,
    paths: Vec<PathBuf>,
    mut pages: Option<&mut origin::tests::Pages>,
) -> Result<String> {
    let (reply, answer) = futures_channel::oneshot::channel();
    let job = Request {
        target: control.target,
        field: control.picker.clone().unwrap(),
        cancel: gio::Cancellable::new(),
        step: Step::Read(paths),
        reply,
    };
    input.send(Action::Files(Box::new(job))).unwrap();
    glib::MainContext::new().block_on(async {
        let limit = glib::timeout_future(std::time::Duration::from_secs(8));
        let mut result = select(answer, limit);
        loop {
            let next = if let Some(frames) = pages.as_mut() {
                match select(result, frames.next()).await {
                    Either::Left((ready, _)) => ready,
                    Either::Right((frame, pending)) => {
                        let frame = frame.unwrap().unwrap();
                        input.send(Action::Presented(frame.receipt.id)).unwrap();
                        result = pending;
                        continue;
                    }
                }
            } else {
                result.await
            };
            break match next {
                Either::Left((answer, _)) => answer.unwrap_or(Err("retired")),
                _ => panic!("collection worker did not answer the file request"),
            };
        }
    })
}
