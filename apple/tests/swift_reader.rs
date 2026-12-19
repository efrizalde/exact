//! A Swift reader reaches every array a revision holds through the C boundary: a library
//! built from the generated `Scene.swift`, handed a live revision and `exact_revision_rows`,
//! walks a two-level tree from a whole snapshot and reads a change's removal.
#![cfg(target_os = "macos")]
use exact_apple_session::{exact_revision_header, exact_revision_rows};
use exact_scene::*;
use std::ffi::{c_char, c_void, CString};
use std::{fs, path::Path, process::Command};

extern "C" {
    fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
}

type HeaderOf = unsafe extern "C" fn(*const c_void) -> *const Header;
type RowsOf = unsafe extern "C" fn(*const c_void, u32, *mut usize) -> *const c_void;
type Read = unsafe extern "C" fn(*const c_void, HeaderOf, RowsOf, *mut u8, usize) -> usize;

/// The reader library, built into a directory of its own.
fn reader_fns() -> (Read, Read) {
    let dir = std::env::temp_dir().join(format!("exact-swift-reader-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("Scene.h"), C_HEADER).unwrap();
    fs::write(dir.join("Scene.swift"), SWIFT).unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source = manifest.join("tests/swift/Reader.swift");
    // The module cache outlives the run, so the system modules are compiled once.
    let cache = manifest.join("../target/swift-cache");
    let library = dir.join("reader.dylib");
    let path = |p: &Path| p.display().to_string();
    let out = Command::new("xcrun")
        .args([
            "swiftc",
            "-emit-library",
            "-parse-as-library",
            "-module-name",
            "SceneReader",
        ])
        .args(["-import-objc-header", &path(&dir.join("Scene.h"))])
        .args(["-module-cache-path", &path(&cache), "-o", &path(&library)])
        .args([path(&dir.join("Scene.swift")), path(&source)])
        .output()
        .expect("xcrun runs; install the Xcode command-line tools");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let library = CString::new(path(&library)).unwrap();
    let read_name = CString::new("exact_read_revision").unwrap();
    let parity_name = CString::new("exact_check_revision_parity").unwrap();
    // SAFETY: the library was just built from the sources above and exports these symbols with
    // the signature `Read` names.
    unsafe {
        let handle = dlopen(library.as_ptr(), 2);
        assert!(!handle.is_null(), "the reader library loads");
        let read = dlsym(handle, read_name.as_ptr());
        let parity = dlsym(handle, parity_name.as_ptr());
        assert!(!read.is_null(), "the reader exports exact_read_revision");
        assert!(
            !parity.is_null(),
            "the reader exports exact_check_revision_parity"
        );
        fs::remove_dir_all(&dir).unwrap();
        (
            std::mem::transmute::<*mut c_void, Read>(read),
            std::mem::transmute::<*mut c_void, Read>(parity),
        )
    }
}

fn read(reader: Read, revision: &Revision) -> String {
    let mut out = vec![0u8; 4096];
    let raw = (revision as *const Revision).cast();
    // SAFETY: the revision outlives the call and `out` holds `out.len()` bytes.
    let n = unsafe {
        reader(
            raw,
            exact_revision_header,
            exact_revision_rows,
            out.as_mut_ptr(),
            out.len(),
        )
    };
    out.truncate(n);
    String::from_utf8(out).unwrap()
}

/// Root 1 over 2 and 3; node 2 over 4, which shows `text`.
fn tables(with_three: bool, text: &str) -> Tables {
    let item = |node, children: Vec<u32>| Item {
        node: Node {
            node,
            generation: 1,
            ..Node::default()
        },
        children,
    };
    let mut t = Tables {
        roots: vec![1],
        ..Tables::default()
    };
    t.items = vec![
        item(1, if with_three { vec![2, 3] } else { vec![2] }),
        item(2, vec![4]),
        item(4, vec![]),
    ];
    if with_three {
        t.items.push(item(3, vec![]));
    }
    t.sides.texts.insert(
        4,
        (
            Text {
                node: 4,
                ..Text::default()
            },
            text.into(),
        ),
    );
    t
}

#[test]
fn a_swift_reader_walks_a_tree_and_reads_a_removal() {
    let ((reader, parity), mut producer) = (reader_fns(), Producer::new(1, 1).unwrap());
    let whole = producer.next(tables(true, "deep")).unwrap().unwrap();
    assert_eq!(read(reader, &whole), "1 \n  2 \n    4 deep\n  3 ");
    assert_eq!(read(parity, &whole), "presented=[4]/1 raising=[]/0");
    producer
        .acknowledge(&Acknowledgement::new(1, 1, 1))
        .unwrap();
    let change = producer.next(tables(false, "deep")).unwrap().unwrap();
    assert_eq!(
        read(reader, &change),
        format!(
            "1 \n  2 has no record\nremoves {} from node",
            3u64 | 1 << 32
        )
    );
    assert_eq!(read(parity, &change), "presented=[]/0 raising=[]/0");
    producer
        .acknowledge(&Acknowledgement::new(1, 2, 1))
        .unwrap();

    // Two rows exercise the stride of the single-table scan.
    let mut painted = tables(false, "deep");
    for node in [2, 4] {
        painted.sides.paints.insert(
            node,
            (
                Paint {
                    node: node as u32,
                    background_light: 0x1122_33ff,
                    ..Paint::default()
                },
                String::new(),
            ),
        );
    }
    let paint_delta = producer.next(painted.clone()).unwrap().unwrap();
    assert_eq!(
        read(parity, &paint_delta),
        "presented=[2, 4]/1 raising=[2, 4]/2"
    );
    assert_eq!(paint_delta.raising(), vec![2, 4]);
    producer
        .acknowledge(&Acknowledgement::new(1, paint_delta.header.revision, 1))
        .unwrap();

    // Upserts precede removals. Check the IDs as well as the number of row reads.
    painted.sides.paints.remove(&2);
    painted
        .sides
        .texts
        .insert(4, (Text::new(4), "updated".into()));
    painted.sides.stacking.insert(
        1,
        (
            PaintOrder {
                node: 1,
                rank: 4,
                isolated: 0,
                policy: 0,
            },
            String::new(),
        ),
    );
    let multi = producer.next(painted.clone()).unwrap().unwrap();
    assert_eq!(read(parity, &multi), "presented=[4, 1]/3 raising=[1, 2]/3");
    producer
        .acknowledge(&Acknowledgement::new(1, multi.header.revision, 1))
        .unwrap();
    painted.sides.paints.remove(&4);
    let removed = producer.next(painted.clone()).unwrap().unwrap();
    assert_eq!(read(parity, &removed), "presented=[]/1 raising=[4]/2");
    producer
        .acknowledge(&Acknowledgement::new(1, removed.header.revision, 1))
        .unwrap();
    painted.sides.stacking.remove(&1);
    painted.sides.roles.insert(
        2,
        (
            Authored::new(2, Role::Text as u32, state::HIDDEN, 0),
            String::new(),
        ),
    );
    let hidden = producer.next(painted).unwrap().unwrap();
    assert_eq!(read(parity, &hidden), "presented=[2]/2 raising=[1]/2");
}
