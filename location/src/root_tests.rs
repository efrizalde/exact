use crate::*;

fn root() -> Route<'static> {
    Route {
        name: "root",
        pattern: "/",
        params: &[],
        places: &[Place::Main],
        contexts: &[],
        default_context: None,
        outlets: &[],
        parent: None,
        presentation: Presentation::Column,
    }
}

#[test]
fn root_and_parameterized_routes_round_trip() {
    let mut detail = root();
    detail.name = "detail";
    detail.pattern = "/notes/:id";
    detail.params = &[Param {
        name: "id",
        kind: Kind::Text,
        required: true,
    }];
    let rows = [root(), detail];
    let table = Routes::new(&rows).unwrap();
    for url in ["/", "/?", "/notes/1", "/notes/%31", "/notes/%c3%a9"] {
        let value = table.open(url).unwrap();
        let canonical = table.url(&value).unwrap();
        assert_eq!(table.open(&canonical).unwrap(), value);
        assert_eq!(
            table.url(&table.open(&canonical).unwrap()).unwrap(),
            canonical
        );
    }
    assert_eq!(table.url(&table.open("/?").unwrap()).unwrap(), "/");
    assert_eq!(
        table.open("/?q=1").unwrap_err().reason,
        Reason::UnknownParameter
    );
}

#[test]
fn duplicate_root_rows_are_refused() {
    let mut other = root();
    other.name = "other";
    assert_eq!(
        Routes::new(Box::leak(Box::new([root(), other])))
            .unwrap_err()
            .reason,
        Reason::Table
    );
}

fn rejects_two_roots(result: Result<Routes<'_>, Refusal>) -> bool {
    result.is_err_and(|r| r.reason == Reason::Table && r.detail == "other")
}

#[test]
fn seeded_duplicate_root_admission_is_refused() {
    let mut other = root();
    other.name = "other";
    let rows = [root(), other];
    assert!(rejects_two_roots(Routes::new(&rows)));
    // Admit only the first row during validation, silently accepting the duplicate.
    assert!(!rejects_two_roots(Routes::new(&rows[..1])));
}

fn canonical_spelling(table: &Routes<'_>, url: &str, encode: impl Fn(&Location) -> String) -> bool {
    let value = table.open(url).unwrap();
    encode(&value) == "/?q=%C3%A9%2B"
}

#[test]
fn seeded_lowercase_escape_is_refused() {
    let mut row = root();
    row.params = &[Param {
        name: "q",
        kind: Kind::Text,
        required: false,
    }];
    let rows = [row];
    let table = Routes::new(&rows).unwrap();
    assert!(canonical_spelling(&table, "/?q=%c3%a9+", |v| table
        .url(v)
        .unwrap()));
    assert!(!canonical_spelling(&table, "/?q=%c3%a9+", |v| table
        .url(v)
        .unwrap()
        .to_ascii_lowercase()));
}

#[test]
fn owned_tables_generate_root_and_detail_round_trips() {
    let name = String::from("home");
    let pattern = String::from("/");
    let parameter = String::from("q");
    let params = vec![Param {
        name: &parameter,
        kind: Kind::Text,
        required: false,
    }];
    let mut row = root();
    row.name = &name;
    row.pattern = &pattern;
    row.params = &params;
    let rows = [row];
    let table = Routes::new(&rows).unwrap();
    let mut checked = 0;
    for text in ["", "0", "é", "+", "a b", "/", "?", "&", "'", "%"] {
        let destination = table
            .destination(
                &name,
                [(parameter.clone(), Parameter::Text(text.into()))].into(),
            )
            .unwrap();
        let value = table
            .location(destination, None, Default::default())
            .unwrap();
        let url = table.url(&value).unwrap();
        assert!(url.starts_with("/?q="));
        assert_eq!(table.open(&url).unwrap(), value);
        assert_eq!(table.url(&table.open(&url).unwrap()).unwrap(), url);
        assert_eq!(
            table.restore(&value.serialize(&table).unwrap()).unwrap(),
            value
        );
        checked += 1;
    }
    assert_eq!(checked, 10);
}

#[test]
fn parameter_names_and_unbounded_text_round_trip() {
    for name in ["MixedCase", "snake_case", "a b", "é", "\u{feff}key", "\0"] {
        let params = [Param {
            name,
            kind: Kind::Text,
            required: false,
        }];
        let rows = [Route {
            params: &params,
            ..root()
        }];
        let table = Routes::new(&rows).unwrap();
        for text in [
            "\0\u{1}\n\t\u{7f}\u{85}".to_owned(),
            "x".repeat(257),
            "é".repeat(32768),
        ] {
            let destination = table
                .destination("root", [(name.into(), Parameter::Text(text))].into())
                .unwrap();
            let value = table
                .location(destination, None, Default::default())
                .unwrap();
            let url = table.url(&value).unwrap();
            assert_eq!(table.open(&url).unwrap(), value);
            assert_eq!(
                table.restore(&value.serialize(&table).unwrap()).unwrap(),
                value
            );
        }
    }
    for name in ["", "_reserved"] {
        let params = [Param {
            name,
            kind: Kind::Text,
            required: false,
        }];
        let rows = [Route {
            params: &params,
            ..root()
        }];
        assert_eq!(Routes::new(&rows).unwrap_err().reason, Reason::Table);
    }
}

#[test]
fn internal_link_literals_round_trip() {
    let mut link = root();
    link.name = "incomingOrderLink";
    link.pattern = "/_order-link";
    let rows = [root(), link];
    let table = Routes::new(&rows).unwrap();
    assert_eq!(
        table.url(&table.open("/_order-link").unwrap()).unwrap(),
        "/_order-link"
    );
}
