use super::*;

/// A reply of `k` records, each with a selected name and number and an unselected
/// member holding three numbers and a string.
fn body(k: usize) -> (Vec<u8>, usize) {
    let mut out = String::from(r#"{"items":["#);
    for i in 0..k {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&format!(
            r#"{{"name":"row {i}","n":{i}.5,"skip":{{"a":[1,2e3,-3],"b":"unselected {i}"}}}}"#
        ));
    }
    out.push_str("]}");
    let numbers = 4 * k;
    (out.into_bytes(), numbers)
}

/// The whole decode and projection reads each byte once, converts each number once and
/// builds each selected value once, at sizes eightfold apart. The seed traverses again
/// inside the decode and fails the same bound.
#[test]
fn a_reply_is_read_converted_and_projected_once() {
    let shape = Shape::list(Shape::record(vec![
        ("name".into(), Shape::String),
        ("n".into(), Shape::Number),
    ]));
    let pointer = vec!["items".to_owned()];
    for k in [16, 128] {
        let (bytes, numbers) = body(k);
        let bound = Counts {
            bytes: bytes.len() as u64,
            numbers: numbers as u64,
            values: 3 * k as u64 + 1,
            built: 2 * k as u64 + 1,
            // Each record into the list, and each name's bytes into its string.
            copied: (k + (0..k).map(|i| format!("row {i}").len()).sum::<usize>()) as u64,
            converted: numbers as u64,
            #[cfg(debug_assertions)]
            kind_inspections: 0,
            ..Counts::default()
        };
        for repeat in [false, true] {
            let selection = Selection {
                pointer: &pointer,
                shape: &shape,
                errors: false,
                held: None,
                repeat,
            };
            let start = std::time::Instant::now();
            let (value, counts) = select::<Converted>(&bytes, &selection);
            let elapsed = start.elapsed();
            let Some(Value::List(items)) = value else {
                panic!("a projected list")
            };
            assert_eq!(items.len(), k);
            let within = |c: Counts| (c == bound).then_some(()).ok_or(c);
            if repeat {
                assert!(
                    within(counts).is_err(),
                    "the seed exceeds the bound: {counts:?}"
                );
            } else {
                assert_eq!(within(counts), Ok(()));
            }
            println!(
                "{k} records, {} bytes, repeat={repeat}: {counts:?} against {bound:?} in {elapsed:?}",
                bytes.len()
            );
        }
    }
}

/// A reply decoded against the list it replaces builds only what it changes: one changed
/// record's string, the record and the list, at sizes eightfold apart, every other record
/// the held one's allocation; an equal reply is the held list itself. The seed decodes
/// without the held list and builds every record again, which the same bound refuses.
#[test]
fn a_reply_decoded_against_the_held_list_builds_only_what_changed() {
    let shape = Shape::list(Shape::record(vec![
        ("name".into(), Shape::String),
        ("n".into(), Shape::Number),
    ]));
    let pointer = vec!["items".to_owned()];
    let decode = |bytes: &[u8], held: Option<&Value>| {
        let selection = Selection {
            pointer: &pointer,
            shape: &shape,
            errors: false,
            held,
            repeat: false,
        };
        select::<Converted>(bytes, &selection)
    };
    for k in [16, 128] {
        let (bytes, _) = body(k);
        let held = decode(&bytes, None).0.unwrap();
        let changed =
            String::from_utf8(bytes.clone())
                .unwrap()
                .replacen("\"row 0\"", "\"row zero\"", 1);
        for (seed, against) in [(false, Some(&held)), (true, None)] {
            let (value, counts) = decode(changed.as_bytes(), against);
            let (Some(Value::List(items)), Value::List(kept)) = (&value, &held) else {
                panic!("a projected list")
            };
            let Value::Record(first) = &items[0] else {
                panic!("a record")
            };
            assert_eq!(first[0].as_str(), Some("row zero"));
            let shared = (1..k).filter(|&i| identical(&items[i], &kept[i])).count();
            println!("{k} records, seed={seed}: {counts:?}, {shared} shared");
            if seed {
                assert!(counts.built > 3, "the seed exceeds the bound: {counts:?}");
            } else {
                assert!(counts.built <= 3, "{counts:?}");
                assert_eq!(shared, k - 1);
            }
        }
        let (equal, counts) = decode(&bytes, Some(&held));
        assert!(
            identical(equal.as_ref().unwrap(), &held),
            "the held list itself"
        );
        assert_eq!(counts.built, 0);
        // Nothing is copied to find it equal: no list of the held records, no titles.
        assert_eq!(counts.copied, 0, "{counts:?}");
    }
}

#[test]
fn held_strings_keep_only_the_matching_prefix_across_fields() {
    for width in [16, 17] {
        let shape = Shape::record(
            (0..width)
                .map(|i| (format!("k{i}"), Shape::String))
                .collect::<Vec<_>>(),
        );
        let held = Value::record(vec![Value::str("héllo world"); width]);
        let mut body = String::from(r#"{"k0":"h\u00e9llo there","k1":"h\u00e9","k2":"""#);
        for i in (3..width).rev() {
            body.push_str(&format!(r#","k{i}":"héllo world""#));
        }
        body.push('}');
        let selection = Selection {
            pointer: &[],
            shape: &shape,
            errors: false,
            held: Some(&held),
            repeat: false,
        };
        let (Some(Value::Record(fields)), counts) =
            select::<Converted>(body.as_bytes(), &selection)
        else {
            panic!("expected a record with {width} fields");
        };
        assert_eq!(fields[0].as_str(), Some("héllo there"));
        assert_eq!(fields[1].as_str(), Some("hé"));
        assert_eq!(fields[2].as_str(), Some(""));
        assert_eq!(counts.copied, "héllo therehé".len() as u64);
    }
}

/// Whether the equal reply's decode copied anything, with the list built eagerly: the seed
/// the equal-reply check refuses.
#[test]
fn an_equal_reply_copies_nothing() {
    let shape = Shape::list(Shape::record(vec![("name".into(), Shape::String)]));
    let pointer = vec!["items".to_owned()];
    for k in [16, 128] {
        let (bytes, _) = body(k);
        let decode = |held: Option<&Value>| {
            let selection = Selection {
                pointer: &pointer,
                shape: &shape,
                errors: false,
                held,
                repeat: false,
            };
            select::<Converted>(&bytes, &selection)
        };
        let held = decode(None).0.unwrap();
        let (equal, counts) = decode(Some(&held));
        assert!(identical(equal.as_ref().unwrap(), &held));
        assert_eq!((counts.built, counts.copied), (0, 0), "{counts:?}");
    }
}

/// An empty record or list is a value of its shape whatever the held value is: a record
/// with no fields where nothing was held, and an empty list or record where the held value
/// has another shape, are built, not taken from the held value.
#[test]
fn an_empty_record_or_list_is_built_against_a_held_value_of_another_shape() {
    let pointer: Vec<String> = vec![];
    let decode = |bytes: &[u8], shape: &Shape, held: Option<&Value>| {
        let selection = Selection {
            pointer: &pointer,
            shape,
            errors: false,
            held,
            repeat: false,
        };
        select::<Converted>(bytes, &selection).0
    };
    let empty = Shape::record(vec![]);
    let records = Shape::list(empty.clone());
    let held = Value::list(vec![]);
    let Some(Value::List(items)) = decode(b"[{}]", &records, Some(&held)) else {
        panic!("a list of one empty record")
    };
    assert!(matches!(&items[..], [Value::Record(r)] if r.is_empty()));
    let number = Value::Number(1.0);
    let list = decode(b"[]", &records, Some(&number));
    assert!(
        matches!(&list, Some(Value::List(l)) if l.is_empty()),
        "{list:?}"
    );
    let record = decode(b"{}", &empty, Some(&number));
    assert!(
        matches!(&record, Some(Value::Record(r)) if r.is_empty()),
        "{record:?}"
    );
}

#[test]
fn a_page_reserves_missing_fields_before_expanding_its_records() {
    let plan = contract::compile(
        r#"type Row = { first: string?, second: string? }
source rows() -> Row[2]:
  url "https://example.test/rows"
component App:
  resource data = rows()
  view:
    text "ok"
"#,
    )
    .unwrap();
    let ty = plan.resources[0].ty;
    // Each row costs three nodes, even when both optional fields are absent.
    let body = br#"[{},{"first":"\u03c0"}]"#;
    for (nodes, bytes, built) in [(6, 2, 1), (7, 1, 1), (7, 2, 4)] {
        let left = std::cell::Cell::new(Ok((nodes, bytes)));
        let (value, counts) = crate::with_selection(&plan, &plan.fetches[0], ty, None, |sel| {
            select_with(
                body,
                sel,
                Page {
                    plan: &plan,
                    ty,
                    left: &left,
                },
            )
        });
        assert_eq!(counts.built, built, "{nodes} nodes, {bytes} bytes");
        assert_eq!(value.is_some(), built == 4);
        assert_eq!(left.get(), value.map(|_| (0, 0)).ok_or(Limit::Aggregate));
    }
}
