//! Bit-exact parity checks for `Routes` fast-path canonicalization, entity keys,
//! redirects, router decoding, and spelling caches across indexed and linear tables.
use exact_core_route::{canonical_url, open, top, Routes};
use exact_plan::{Plan, Value};

fn parity_plan() -> Plan {
    let src = r#"routes nav
  tab home "/"
    section "/sec/:org/items/:id: uint" window=reuse
      thread "/sec/:org/items/:id: uint/threads/:tid" window=reuse
  tab inbox "/inbox"
    msg "/inbox/bucket/:msgId: uint" window=reuse
  tab settings "/settings" window=single
  redirect "/legacy/:org/:id: uint" -> section status=308
  redirect "/old-msg/:msgId: uint" -> msg status=301
  notfound
component App
  derive q = searchParam(top(nav), "q")
  derive filter = searchParam(top(nav), "filter")
  derive page = searchParam(top(nav), "page")
  view
    text q
"#;
    contract::compile(src).expect("parity plan compiles")
}

#[test]
fn routes_canonical_url_and_entity_key_match_plan_and_linear_table_on_edge_cases() {
    let plan = parity_plan();
    let indexed = Routes::with_index(&plan, true).expect("indexed routes");
    let linear = Routes::with_index(&plan, false).expect("linear routes");

    let urls = [
        "/",
        "/inbox",
        "/settings",
        "/sec/acme/items/42",
        "/sec/acme/items/42?q=hello&filter=open",
        "/sec/acme/items/42?filter=open&q=hello#top",
        "/sec/acme/items/42/threads/th-9?page=2#sec-1",
        "/sec/acme/items/42/threads/hello%20world",
        "/sec/acme/items/42/threads/item%31",
        "/sec/acme/items/42/threads/bad%2fslash",
        "/sec/acme/items/42/threads/bad%2Fslash",
        "/sec/acme/items/42/threads/bad%2edot",
        "/sec/acme/items/42/threads/bad%2Edot",
        "/sec/acme/items/42/threads/bad%5cslash",
        "/sec/acme/items/42/threads/bad%5Cslash",
        "/sec/acme/items/42/threads/trail%",
        "/sec/acme/items/42/threads/trail%2",
        "/sec/acme/items/42/threads/double%%20",
        "/sec/acme/items/42/threads/bad%ZZ",
        "/sec/acme/items/not-a-uint",
        "/sec/acme/items/-5",
        "/sec/acme/items/042",
        "/sec/acme/items/42/",
        "/sec/acme//items/42",
        "//sec/acme/items/42",
        "/sec/./acme/items/42",
        "/sec/../inbox",
        "/sec\\acme/items/42",
        "sec/acme/items/42",
        "/inbox/bucket/9001?q=review",
        "/legacy/acme/55",
        "/legacy/acme/55?q=x#frag",
        "/legacy/acme/not-uint",
        "/legacy/acme/55/",
        "/old-msg/77?filter=new",
        "/sec/acme/items/42?_context=abc",
        "/sec/acme/items/42?_context=%2Finbox",
        "/sec/acme/items/42?%5Fcontext=%2Finbox",
        "/sec/acme/items/42?_outlet.side=foo",
        "/sec/acme/items/42?undeclared=1",
        "/unknown/path/here",
        "/unknown/path/here?q=test",
        "",
    ];

    for raw in urls {
        let from_plan = canonical_url(&plan, Some(raw)).map_err(|e| e.to_string());
        let from_idx = indexed.canonical_url(raw);
        let from_lin = linear.canonical_url(raw);
        assert_eq!(
            from_idx, from_plan,
            "canonical_url indexed mismatch for {raw:?}"
        );
        assert_eq!(
            from_lin, from_plan,
            "canonical_url linear mismatch for {raw:?}"
        );

        let resolved = from_plan.unwrap_or_else(|_| raw.to_owned());
        assert_eq!(indexed.resolve_redirect(raw), resolved, "indexed {raw:?}");
        assert_eq!(linear.resolve_redirect(raw), resolved, "linear {raw:?}");

        for reuse_override in [None, Some(true), Some(false)] {
            for origin in [
                None,
                Some("https://app.example"),
                Some("https://app.example/"),
            ] {
                let k_idx = indexed.entity_key(raw, reuse_override, origin);
                let k_lin = linear.entity_key(raw, reuse_override, origin);
                // The first lookup uses the full location table on either index setting.
                let cold = Routes::with_index(&plan, false).unwrap();
                assert_eq!(
                    k_idx,
                    cold.entity_key(raw, reuse_override, origin),
                    "cold {raw:?}"
                );
                assert_eq!(
                    k_idx, k_lin,
                    "entity_key mismatch for raw={raw:?} override={reuse_override:?} origin={origin:?}"
                );
            }
        }
    }

    // A fresh window needs no identity. Its launch handles URL admission.
    for url in ["/unknown/path", "/sec/acme/items/bad"] {
        assert_eq!(indexed.entity_key(url, Some(false), None), Ok(None));
        assert!(indexed.entity_key(url, Some(true), None).is_err());
        assert!(indexed.entity_key(url, None, None).is_err());
    }
    assert_eq!(
        indexed
            .entity_key("/sec/acme/items/42", Some(false), None)
            .unwrap(),
        None
    );
    assert!(indexed
        .entity_key("/sec/acme/items/42", Some(true), None)
        .unwrap()
        .is_some());
}

#[test]
fn routes_spelled_and_router_cache_match_fresh_reads_and_reject_malformed_values() {
    let plan = parity_plan();
    let routes = Routes::new(&plan).expect("routes");
    let fresh = Routes::with_index(&plan, false).expect("linear routes");

    let mut r = routes.table.launch("/", false).0;
    for path in [
        "/sec/acme/items/10",
        "/sec/acme/items/10/threads/t1",
        "/inbox/bucket/7",
    ] {
        let (next, err) = open(&routes.table, r, path);
        assert!(err.is_none(), "open {path}: {err:?}");
        r = next;
    }
    let val = routes.value(&r);
    assert_eq!(routes.router(&val), Some(r.clone()));
    assert_eq!(routes.router(&val), fresh.router(&val));

    // Verify `spelled` hits cache without re-invoking closure after first call.
    let mut calls = 0usize;
    let first = routes.spelled(&val, |router| {
        calls += 1;
        let t = top(router)?;
        routes.canonical_url(&t.location()).ok()
    });
    let second = routes.spelled(&val, |_| {
        calls += 1;
        Some("should-not-run".into())
    });
    assert_eq!(calls, 1);
    assert_eq!(first, second);
    assert_eq!(
        first,
        fresh.spelled(&val, |router| {
            let t = top(router)?;
            fresh.canonical_url(&t.location()).ok()
        })
    );

    // Invalid record caches None and never calls closure on repeat.
    let bogus = Value::record(vec![
        Value::str("home"),
        Value::list(vec![]),
        Value::Number(1.0),
    ]);
    let mut bogus_calls = 0usize;
    assert_eq!(
        routes.spelled(&bogus, |_| {
            bogus_calls += 1;
            None
        }),
        None
    );
    assert_eq!(
        routes.spelled(&bogus, |_| {
            bogus_calls += 1;
            None
        }),
        None
    );
    assert_eq!(bogus_calls, 0);

    // Entry round-trip keeps sorted parameter order.
    let t = top(&r).expect("top entry");
    let ev = routes.entry_value(t);
    assert_eq!(routes.entry(&ev), Some(t.clone()));
    assert_eq!(routes.entry(&ev), fresh.entry(&ev));
}

#[test]
fn escaped_page_slug_keeps_the_declared_window_policy() {
    let plan = contract::compile(
        r#"routes nav:
  home "/"
  guide "/docs/:slug" render=build pages=["intro"] window=single
  other "/docs/:id" window=reuse
  notfound
component App:
  view:
    text(top(nav).url)
"#,
    )
    .unwrap();
    for indexed in [true, false] {
        let routes = Routes::with_index(&plan, indexed).unwrap();
        for slug in ["intro", "%69ntro"] {
            let url = format!("/docs/{slug}");
            assert_eq!(
                routes.entity_key(&url, None, None),
                Ok(Some("exact:route:guide".into())),
                "{url}"
            );
        }
    }
}
