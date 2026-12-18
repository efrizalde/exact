use super::{build, bytes, engine, pages, row_fixture, rows, unused};

const _: &str = include_str!("../ratchets/expr_days.toml");

const CASES: [(&str, &str); 4] = [
    ("section", "r.n * 86400000, 0, 0"),
    // With r.m = 0 the wall time is just short of the first minute.
    ("list", "-r.m * 86400000, 0, 0.9999999999999999"),
    ("day", "r.m * 86400000, 0, -60"),
    ("day-time", "r.n, 0, 330"),
];

pub(super) fn source() -> String {
    let mut source = row_fixture();
    for (style, args) in CASES {
        source.push_str(&format!(
            "        text formatDay({args}, \"{style}\") testId=`{style}-${{r.id}}`\n"
        ));
    }
    source
}

pub(super) fn ids() -> Vec<String> {
    let mut ids = vec![];
    let rows = rows();
    for (style, _) in CASES {
        for row in rows.as_array().unwrap() {
            ids.push(format!("{style}-{}", row["id"].as_str().unwrap()));
        }
    }
    ids
}

#[test]
fn day_labels_match_the_runner() {
    let source = source();
    let ids = ids();
    let html = build(&source).unwrap();
    assert!(unused(&html).is_empty());
    let shown = pages(std::slice::from_ref(&html), &ids).remove(0);
    assert_eq!(shown, engine(&source, &ids));
    let failures = bytes("expr_days", &html);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
