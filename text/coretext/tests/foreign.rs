//! The package's `unsafe` (LLP 1186 §5.7): every block states the fact it
//! relies on in a `SAFETY:` comment directly above it, the library's blocks
//! are all in `src/ffi.rs` (the crate denies `unsafe` elsewhere), and the
//! number of blocks in each file is held here, so one more is a decision.
use std::{fs, path::Path};

/// The blocks of each file that has any, by path under the package.
const HELD: [(&str, usize); 4] = [
    ("src/ffi.rs", 56),
    ("tests/cost.rs", 1),
    ("tests/spike.rs", 5),
    ("tests/support/textkit.rs", 3),
];

/// How many `unsafe` blocks `source` has, and the lines of those no
/// `SAFETY:` comment stands directly above.
fn blocks(source: &str) -> (usize, Vec<usize>) {
    let block = concat!("unsafe", " {");
    let lines: Vec<&str> = source.lines().collect();
    let (mut count, mut bare) = (0, vec![]);
    for (i, line) in lines.iter().enumerate() {
        let code = line.split("//").next().unwrap_or_default();
        let found = code.matches(block).count();
        if found == 0 {
            continue;
        }
        count += found;
        let above = lines[..i].iter().rev();
        let mut comment = above.take_while(|line| line.trim_start().starts_with("//"));
        if !comment.any(|line| line.contains("SAFETY:")) {
            bare.push(i + 1);
        }
    }
    (count, bare)
}

fn sources(dir: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|x| x == "rs") {
            found.push(path);
        }
    }
}

#[test]
fn every_unsafe_block_states_its_fact_and_their_number_is_held() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![];
    sources(&root.join("src"), &mut files);
    sources(&root.join("tests"), &mut files);
    let mut held = vec![];
    // Every file but this one, whose seeds are blocks in strings.
    for file in files.iter().filter(|file| !file.ends_with("foreign.rs")) {
        let (count, bare) = blocks(&fs::read_to_string(file).unwrap());
        assert!(bare.is_empty(), "{file:?}: no fact stated at {bare:?}");
        if count > 0 {
            let path = file.strip_prefix(root).unwrap().to_str().unwrap();
            held.push((path.to_string(), count));
        }
    }
    held.sort();
    let expected: Vec<_> = HELD.iter().map(|(p, n)| (p.to_string(), *n)).collect();
    assert_eq!(held, expected);
    let library = fs::read_to_string(root.join("src/lib.rs")).unwrap();
    assert!(library.contains("#![deny(unsafe_code)]\n#[allow(unsafe_code)]\npub mod ffi;"));
}

/// Seeds: a block with no fact above it, a block whose comment states no
/// fact, and a block added to a file. Each is refused or counted.
#[test]
fn seeded_a_block_without_its_fact_is_refused() {
    let stated = "fn f() {\n    // SAFETY: the handle is live.\n    unsafe { g() }\n}";
    assert_eq!(blocks(stated), (1, vec![]));
    assert_eq!(blocks(&stated.replace("SAFETY: ", "")), (1, vec![3]));
    let apart = stated.replace("live.\n", "live.\n    let x = 1;\n");
    assert_eq!(blocks(&apart), (1, vec![4]));
    let added = format!("{stated}\nfn h() {{\n    unsafe {{ g() }}\n}}");
    assert_eq!(blocks(&added), (2, vec![6]));
}
