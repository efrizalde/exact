//! A cut between a staging name's creation and its rename leaves that name on reopen.
use super::*;
use exact_store_api::Operation;
use exact_store_faults::NativeOp;
use exact_store_files::FileLayer;
use exact_store_reader::{read_native, Outcome};
use std::{cell::Cell, rc::Rc};
use volume::{Contents, Entry};

fn row(n: u8) -> Batch {
    Batch::new([Operation::Put(vec![n], vec![n; 40])]).unwrap()
}
fn options() -> Options {
    Options {
        freeze_bytes: 1,
        slice_bytes: 4096,
        ..Default::default()
    }
}
/// Fails, with `kind`, the `k`th operation from now that `counts` accepts.
fn fail_at(
    fault: &names::Fault,
    k: usize,
    kind: io::ErrorKind,
    mut counts: impl FnMut(&NativeOp) -> bool + 'static,
) -> Rc<Cell<bool>> {
    let reached = Rc::new(Cell::new(false));
    let (seen, mut i) = (reached.clone(), 0);
    *fault.borrow_mut() = Some(Box::new(move |op| {
        i += usize::from(counts(op));
        seen.set(i == k);
        (i == k).then_some(kind)
    }));
    reached
}
/// Counts each creation, sync and rename of a file under its staging name.
fn staging() -> impl FnMut(&NativeOp) -> bool {
    let mut staged = Vec::new();
    move |op| match op {
        NativeOp::Create(id, _) => {
            staged.push(*id);
            true
        }
        // Between creation and sync a staged file holds any prefix of its bytes.
        NativeOp::Sync(id) => staged.contains(id),
        NativeOp::Rename(id, ..) => {
            staged.retain(|n| n != id);
            true
        }
        _ => false,
    }
}
/// Commits rows with a freeze, a flush and a compaction behind each; returns those acknowledged.
fn work(h: &mut Handle, rows: std::ops::Range<u8>) -> Vec<u8> {
    let mut acknowledged = Vec::new();
    for n in rows {
        let mode = [Durability::Relaxed, Durability::Strict][usize::from(n % 2)];
        if h.commit(&row(n), mode).is_err() {
            break;
        }
        acknowledged.push(n);
        while let Ok(true) = h.maintain() {}
    }
    acknowledged
}
fn rows(h: &Handle) -> Vec<u8> {
    (0..=255)
        .filter(|&n| h.get(&[n]).unwrap().is_some())
        .collect()
}
fn reader(root: &Path, host: &NativeDirectory) -> Result<u64, String> {
    let active = host.active(root).map_err(|e| format!("{e:?}"))?;
    let files = fs::read_dir(active)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let name = e.file_name().into_string().unwrap();
            (name, fs::read(e.path()).unwrap())
        })
        .collect();
    match read_native(7, &fs::read(root.join("selector")).unwrap(), &files) {
        Outcome::Store(s) => Ok(s.last_commit),
        other => Err(format!("{other:?}")),
    }
}
/// After the cut, the store reopens with every acknowledged row, publishes again and reopens.
fn resume(root: &Path, acknowledged: &[u8], epoch: Epoch) -> Result<(), String> {
    let host = NativeDirectory::new(7, options());
    reader(root, &host).map_err(|e| format!("reader refused: {e}"))?;
    let mut h = host
        .open(root, epoch)
        .map_err(|e| format!("reopen: {e:?}"))?;
    let held = rows(&h);
    if let Some(lost) = acknowledged.iter().find(|n| !held.contains(n)) {
        return Err(format!("row {lost} was lost"));
    }
    if work(&mut h, 200..202) != [200, 201] {
        return Err("the reopened writer refused a commit".into());
    }
    drop(h);
    let h = host
        .open(root, epoch + 1)
        .map_err(|e| format!("second reopen: {e:?}"))?;
    if !rows(&h).contains(&201) {
        return Err("the second reopen lost a row".into());
    }
    drop(h);
    reader(root, &host).map_err(|e| format!("reader refused after resuming: {e}"))?;
    Ok(())
}

fn copy(from: &Path, to: &Path, keep: &dyn Fn(&str) -> bool) {
    for e in fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let (name, path) = (e.file_name().into_string().unwrap(), to.join(e.file_name()));
        if e.file_type().unwrap().is_dir() {
            fs::create_dir(&path).unwrap();
            copy(&e.path(), &path, keep);
        } else if keep(&name) {
            fs::copy(e.path(), path).unwrap();
        }
    }
}

#[test]
fn every_cut_file_operation_reopens() {
    let mut failures = Vec::new();
    let mut cuts = [0; 2];
    for (phase, cut) in cuts.iter_mut().enumerate() {
        for k in 1.. {
            let root = tempfile::tempdir().unwrap();
            let host = NativeDirectory::new(7, options());
            let mut h = host.create(root.path(), 11, 1).unwrap();
            let mut acknowledged = work(&mut h, 1..3);
            let reached;
            if phase == 0 {
                let Disk::Two(v) = &h.disk else {
                    unreachable!()
                };
                let fault = v.borrow().names.fail.clone();
                reached = fail_at(&fault, k, io::ErrorKind::Other, staging());
                acknowledged.extend(work(&mut h, 3..7));
                drop(h);
            } else {
                drop(h);
                reached = fail_at(&host.fault, k, io::ErrorKind::Other, staging());
                drop(host.open(root.path(), 2));
            }
            if !reached.get() {
                *cut = k - 1;
                break;
            }
            // A name created since the directory's last sync may not survive the cut.
            let lost = tempfile::tempdir().unwrap();
            copy(root.path(), lost.path(), &|name| !name.starts_with('t'));
            for (dir, image) in [
                (root.path(), "as left"),
                (lost.path(), "without staged runs and logs"),
            ] {
                if let Err(e) = resume(dir, &acknowledged, 3) {
                    failures.push(format!("phase {phase}, operation {k}, {image}: {e}"));
                }
            }
        }
    }
    println!(
        "cut file operations: writer {}, reopen {}",
        cuts[0], cuts[1]
    );
    assert!(failures.is_empty(), "{failures:#?}");
}

/// The newest head names a root this open published and a synced end within its log.
fn advertises_root(path: &Path, host: &NativeDirectory) -> bool {
    use exact_store_web::native::read_slot;
    let active = host.active(path).unwrap();
    let slots = fs::read(active.join("0")).unwrap();
    let selector = fs::read(path.join("selector")).unwrap();
    let head = exact_store_reader::native_head(&selector, &slots).unwrap();
    (0..3)
        .filter_map(|i| read_slot(&slots[i * UNIT..(i + 1) * UNIT], false))
        .any(|root| {
            let log = active.join(root.log_name(1));
            (head.root, head.next, head.logs, head.identities)
                == (root.generation, root.next, root.logs, root.ids)
                && fs::metadata(log).is_ok_and(|m| head.ends[1] <= m.len())
        })
}

/// No space while a reopen rewrites its log or publishes it refuses the open whole.
#[test]
fn reopen_without_space_writes_no_head_and_no_selector() {
    let allocates = || {
        |op: &NativeOp| {
            matches!(
                op,
                NativeOp::Create(..) | NativeOp::Write(..) | NativeOp::Sync(_)
            )
        }
    };
    let mut failures = Vec::new();
    let mut cuts = 0;
    for k in 1.. {
        let root = tempfile::tempdir().unwrap();
        let path = root.path();
        let host = NativeDirectory::new(7, options());
        let mut h = host.create(path, 11, 1).unwrap();
        let acknowledged = work(&mut h, 1..4);
        drop(h);
        let selector = fs::read(path.join("selector")).unwrap();
        let slots = host.active(path).unwrap().join("0");
        let heads = || fs::read(&slots).unwrap().split_off(2 * UNIT);
        let before = heads();
        let reached = fail_at(&host.fault, k, io::ErrorKind::StorageFull, allocates());
        let answer = host.open(path, 2).map(drop);
        if !reached.get() {
            cuts = k - 1;
            break;
        }
        // From the open's first visible write a failure is unknown, answered as the stop.
        let stopped = matches!(&answer, Err(Refusal::HostFailure(t)) if t.starts_with("the native writer stopped"));
        if answer != Err(Refusal::Full) && !stopped {
            failures.push(format!("operation {k}: open answered {answer:?}"));
        }
        // A head may follow a root this open published, never a state it did not.
        if heads() != before && !advertises_root(path, &host) {
            failures.push(format!("operation {k}: a refused open wrote a head slot"));
        }
        if fs::read(path.join("selector")).unwrap() != selector {
            failures.push(format!(
                "operation {k}: a refused open advanced the selector"
            ));
        }
        if let Err(e) = resume(path, &acknowledged, 3) {
            failures.push(format!("operation {k}: {e}"));
        }
        // The loaded log stays as it was until its rewrite is published.
        let lease = host.lock(path).unwrap();
        let s = host.selected(path).unwrap();
        let mut v = Volume::load(active_path(path, s), s, lease, host.names(), 1_000).unwrap();
        let (live, number) = (v.root.files[1], v.live_number());
        let state = |v: &Volume| match &v.files[&live] {
            Entry {
                path,
                id,
                contents: Contents::Log(l),
                ..
            } => (
                path.clone(),
                *id,
                l.physical,
                v.segs[&number].logical,
                v.segs[&number].view().to_vec(),
                l.chain().is_some(),
            ),
            _ => unreachable!(),
        };
        let loaded = state(&v);
        fail_at(&host.fault, k, io::ErrorKind::StorageFull, allocates());
        // Once a synced root names the new log, the volume holds that log.
        if v.flush(number).is_err() && v.root.ids[1] == loaded.1 && state(&v) != loaded {
            failures.push(format!(
                "operation {k}: a refused rewrite replaced the loaded log"
            ));
        }
    }
    println!("operations refused for space during a reopen: {cuts}");
    assert!(cuts > 0 && failures.is_empty(), "{failures:#?}");
}

#[cfg(target_vendor = "apple")]
#[test]
fn native_barrier_uses_apple_fullfsync_boundary() {
    let dev_null = File::open("/dev/null").expect("open /dev/null");
    assert!(
        rustix::fs::fsync(&dev_null).is_ok(),
        "plain fsync(2) must succeed on /dev/null so F_FULLFSYNC stays distinguishable"
    );
    let mut names = Names::default();
    names.medium.borrow_mut().counted = false;
    let err = names
        .barrier(&dev_null)
        .expect_err("Names::barrier must invoke F_FULLFSYNC, which /dev/null refuses");
    assert_eq!(
        err.raw_os_error(),
        Some(19),
        "expected ENODEV (19) from F_FULLFSYNC on /dev/null, got {err:?}"
    );
    println!("apple fullfsync boundary verified: dev_null barrier refused with ENODEV");
}
