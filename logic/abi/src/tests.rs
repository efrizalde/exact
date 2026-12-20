use super::*;

#[test]
fn a_module_store_obeys_the_hosts_scope_in_answers_and_parses() {
    struct Scoped;
    impl DataSource for Scoped {
        fn grants(&self) -> &str {
            "secret.keep token"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(&mut self, store: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            let set = store.set("token", "private");
            let seen = store.get("token").unwrap_or("empty").to_string();
            let forget = store.forget("token");
            Ok(Answer::Now(Value::record(vec![
                Value::Bool(set.is_err()),
                Value::str(&seen),
                Value::Bool(forget.is_err()),
                Value::str(store.get("token").unwrap_or("empty")),
            ])))
        }
        fn parse(
            &mut self,
            store: &mut Store,
            source: &str,
            args: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            self.answer(store, source, args)
        }
    }
    let mut module = Session::new(Scoped);
    for granted in [false, true, false] {
        let mut store = Store::new(
            if granted {
                "secret.keep token"
            } else {
                "secret.keep other"
            },
            [],
        );
        for outcome in [None, Some(Outcome::Storage(vec![]))] {
            module
                .dispatch(&call_request(None, &store, "scope", &[], outcome.as_ref()).unwrap())
                .unwrap();
            assert_eq!(
                call_reply(module.output(), &mut store).unwrap(),
                Answer::Now(Value::record(vec![
                    Value::Bool(!granted),
                    Value::str(if granted { "private" } else { "empty" }),
                    Value::Bool(!granted),
                    Value::str("empty"),
                ]))
            );
            assert_eq!(store.take_writes().len(), if granted { 2 } else { 0 });
        }
    }
}

/// A draw of randomness is no read of what the store holds (LLP 1069.005
/// D2): across the seam, an answer that only drew reads as one in process
/// does, so a store write asks it nothing again.
#[test]
fn a_draw_crosses_the_seam_as_a_draw_not_a_read_of_the_store() {
    struct Reads;
    impl DataSource for Reads {
        fn grants(&self) -> &str {
            "secret.keep token"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(
            &mut self,
            store: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            match source {
                "draw" => store.observe_entropy(),
                "readAndDraw" => {
                    let _ = store.get("token");
                    store.observe_entropy();
                }
                _ => store.observe_topic("contacts"),
            }
            Ok(Answer::Now(Value::Unit))
        }
    }
    // Whether it read beyond its draws (what a store write asks again), and its draws
    let read = |store: &Store| (store.reads() > store.entropy_draws(), store.entropy_draws());
    let store = || Store::new("secret.keep token", [("token".into(), b"t".to_vec())]);
    for source in ["draw", "readAndDraw", "watch"] {
        let mut embedded = store();
        Reads.answer(&mut embedded, source, &[]).unwrap();
        let (mut module, mut host) = (Session::new(Reads), store());
        module
            .dispatch(&call_request(None, &host, source, &[], None).unwrap())
            .unwrap();
        call_reply(module.output(), &mut host).unwrap();
        assert_eq!((source, read(&host)), (source, read(&embedded)));
    }
}

/// What an answer watched, drew and persisted under a lease crosses the
/// seam to the host's store, as an embedded source's store records it: its
/// topics, its draws of randomness, and each write's `durable`.
#[test]
fn topics_entropy_and_durable_writes_reach_the_host_store() {
    struct Effects;
    impl DataSource for Effects {
        fn grants(&self) -> &str {
            "secret.keep token\nsecret.keep lease"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(&mut self, store: &mut Store, _: &str, _: &[Value]) -> Result<Answer, DataError> {
            store.observe_topic("contacts");
            store.observe_topic("calendar");
            store.observe_entropy();
            store.set_durable("lease", "held")?;
            store.forget_durable("token")?;
            store.set("token", "plain")?;
            Ok(Answer::Now(Value::Unit))
        }
    }
    let mut module = Session::new(Effects);
    let mut store = Store::new(
        "secret.keep token\nsecret.keep lease",
        [("token".into(), b"old".to_vec())],
    );
    module
        .dispatch(&call_request(None, &store, "effects", &[], None).unwrap())
        .unwrap();
    assert_eq!(
        call_reply(module.output(), &mut store).unwrap(),
        Answer::Now(Value::Unit)
    );
    assert_eq!(store.take_topics(), ["contacts", "calendar"]);
    assert_eq!(store.entropy_draws(), 1);
    let writes: Vec<_> = (store.take_writes().into_iter())
        .map(|w| {
            (
                w.name,
                w.value.map(|v| String::from_utf8(v).unwrap()),
                w.durable,
            )
        })
        .collect();
    assert_eq!(
        writes,
        [
            ("lease".into(), Some("held".into()), true),
            ("token".into(), None, true),
            ("token".into(), Some("plain".into()), false),
        ]
    );
}

struct Fixture(u32);
impl DataSource for Fixture {
    fn app_id(&self) -> &str {
        "test.logic"
    }
    fn grants(&self) -> &str {
        "secret.keep token\nsurface.read world\nsurface.write world"
    }
    fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
        Ok(Value::Number(self.0.into()))
    }
    fn answer(
        &mut self,
        store: &mut Store,
        source: &str,
        _: &[Value],
    ) -> Result<Answer, DataError> {
        self.0 += 1;
        let old = store.get("token").unwrap_or("absent").to_string();
        store.set("token", "first")?;
        store.forget("token")?;
        store.set("token", "last")?;
        match source {
            "network" => Ok(Answer::Later(Request::post_json(
                "https://example.com/",
                &old,
            ))),
            "continuation" => Ok(Answer::Later(Request::continuation(1))),
            "storage" | "storage-empty-scope" | "storage-scoped" => {
                let mut request = Request::storage(
                    br#"{"version":1,"op":"fs.readFile","args":{"path":"app:/data/note"}}"#
                        .to_vec(),
                );
                request.grants = match source {
                    "storage-empty-scope" => Some(String::new()),
                    "storage-scoped" => Some("fs.read app:/data/note".into()),
                    _ => None,
                };
                Ok(Answer::Later(request))
            }
            "surface-capture" => Ok(Answer::Later(Request::capture_surface("world"))),
            "canvas-capture" => Ok(Answer::Later(Request::capture_canvas(
                "sketch",
                "app:/tmp/sketch.png",
            ))),
            "canvas-capture-jpeg" => Ok(Answer::Later(Request::capture_canvas_as(
                "sketch",
                "app:/tmp/sketch.jpg",
                "image/jpeg",
                Some(0.5),
            ))),
            "surface-restore" => Ok(Answer::Later(Request::restore_surface(
                "world",
                vec![0, 128, 255],
            ))),
            _ => Ok(Answer::Now(Value::record(vec![
                Value::str(&old),
                Value::Number(self.0.into()),
            ]))),
        }
    }
    fn parse(
        &mut self,
        store: &mut Store,
        _: &str,
        _: &[Value],
        outcome: Outcome,
    ) -> Result<Answer, DataError> {
        store.observe_external_read();
        match outcome {
            Outcome::Message(_) | Outcome::Messages(_) | Outcome::Closed { .. } => {
                unreachable!("no stream in this fixture")
            }
            Outcome::Response(r) => Ok(Answer::Now(Value::Number(r.status.into()))),
            Outcome::Storage(bytes) => Ok(Answer::Now(Value::list(
                bytes
                    .into_iter()
                    .map(|byte| Value::Number(byte.into()))
                    .collect(),
            ))),
            Outcome::Surface(SurfaceOutcome::Captured(bytes)) => Ok(Answer::Now(Value::list(
                bytes
                    .into_iter()
                    .map(|byte| Value::Number(byte.into()))
                    .collect(),
            ))),
            Outcome::Surface(SurfaceOutcome::Restored) => Ok(Answer::Now(Value::Unit)),
            Outcome::Failed { message, .. } => Err(DataError::Unavailable(message)),
        }
    }
}

#[test]
fn surface_requests_and_outcomes_round_trip_without_becoming_storage_or_http() {
    let mut module = Session::new(Fixture(0));
    let mut store = Store::new(
        "secret.keep token\nsurface.read world\nsurface.write world",
        [],
    );
    for (source, expected) in [
        ("surface-capture", Request::capture_surface("world")),
        (
            "canvas-capture",
            Request::capture_canvas("sketch", "app:/tmp/sketch.png"),
        ),
        (
            "canvas-capture-jpeg",
            Request::capture_canvas_as("sketch", "app:/tmp/sketch.jpg", "image/jpeg", Some(0.5)),
        ),
        (
            "surface-restore",
            Request::restore_surface("world", vec![0, 128, 255]),
        ),
    ] {
        module
            .dispatch(&call_request(None, &store, source, &[], None).unwrap())
            .unwrap();
        let Answer::Later(request) = call_reply(module.output(), &mut store).unwrap() else {
            panic!("expected surface request")
        };
        assert_eq!(request, expected);
        assert!(request.storage.is_none() && request.url.is_empty());
    }

    for (outcome, expected) in [
        (
            Outcome::Surface(SurfaceOutcome::Captured(vec![0, 128, 255])),
            Value::list(vec![
                Value::Number(0.),
                Value::Number(128.),
                Value::Number(255.),
            ]),
        ),
        (Outcome::Surface(SurfaceOutcome::Restored), Value::Unit),
    ] {
        module
            .dispatch(&call_request(None, &store, "surface-capture", &[], Some(&outcome)).unwrap())
            .unwrap();
        assert_eq!(
            call_reply(module.output(), &mut store).unwrap(),
            Answer::Now(expected)
        );
    }
}

#[test]
fn portable_storage_and_empty_scopes_round_trip_without_becoming_http() {
    let mut module = Session::new(Fixture(0));
    let mut store = Store::new("secret.keep token", []);
    for (source, scope) in [
        ("storage", None),
        ("storage-empty-scope", Some("")),
        ("storage-scoped", Some("fs.read app:/data/note")),
    ] {
        module
            .dispatch(&call_request(None, &store, source, &[], None).unwrap())
            .unwrap();
        let Answer::Later(request) = call_reply(module.output(), &mut store).unwrap() else {
            panic!("expected storage request")
        };
        assert_eq!(
            request.storage,
            Some(br#"{"version":1,"op":"fs.readFile","args":{"path":"app:/data/note"}}"#.to_vec())
        );
        assert_eq!(request.grants.as_deref(), scope);
        assert!(request.url.is_empty() && request.continuation.is_none());
    }
    let outcome = Outcome::Storage(vec![0, 128, 255]);
    module
        .dispatch(&call_request(None, &store, "storage", &[], Some(&outcome)).unwrap())
        .unwrap();
    assert_eq!(
        call_reply(module.output(), &mut store).unwrap(),
        Answer::Now(Value::list(vec![
            Value::Number(0.),
            Value::Number(128.),
            Value::Number(255.)
        ]))
    );
}

#[test]
fn network_request_preserves_absent_empty_and_restricted_grants() {
    for scope in [None, Some(""), Some("net.fetch https://example.com/")] {
        let mut request = Request::get("https://example.com/");
        request.grants = scope.map(str::to_string);
        let mut encoded = Writer::default();
        encode_result(&mut encoded, Ok(Answer::Later(request.clone())));
        let bytes = encoded.into_vec();
        let mut decoded = Reader::new(&bytes);
        assert_eq!(
            read_result(&mut decoded).unwrap(),
            Ok(Answer::Later(request))
        );
        end(&decoded).unwrap();
    }
}

/// A long poll's terms cross the seam (tag 10, LLP 1016.000 D8); bad ones
/// are refused.
#[test]
fn a_long_poll_round_trips_and_bad_terms_are_refused() {
    let Answer::Later(mut request) = Answer::stream(
        Request::get("https://example.com/changes?since=0")
            .independent_http(4096)
            .long_poll("since", "meta.seq"),
    ) else {
        unreachable!()
    };
    for same in [false, true] {
        request.long_poll.as_mut().unwrap().same_cursor_event = same;
        let mut encoded = Writer::default();
        encode_result(&mut encoded, Ok(Answer::Later(request.clone())));
        let bytes = encoded.into_vec();
        assert_eq!(bytes[0], 10);
        let mut decoded = Reader::new(&bytes);
        assert_eq!(
            read_result(&mut decoded).unwrap(),
            Ok(Answer::Later(request.clone()))
        );
        end(&decoded).unwrap();
    }
    // A module's bad terms are its own refusal, never sent; an ordered stream's too.
    let mut bad = request.clone();
    bad.long_poll.as_mut().unwrap().cursor = String::new();
    let mut ordered = request.clone();
    ordered.http = HttpScheduling::Ordered;
    for r in [bad, ordered] {
        let mut encoded = Writer::default();
        encode_result(&mut encoded, Ok(Answer::Later(r)));
        assert!(matches!(
            read_result(&mut Reader::new(&encoded.into_vec())),
            Ok(Err(DataError::Unavailable(why))) if why.starts_with("exactLongPoll")
        ));
    }
    // A tag 10 with bad terms, however it was written, is refused as it is read.
    let mut w = Writer::default();
    w.u8(10);
    w.u32(4096);
    w.u8(0);
    w.string("");
    w.string("GET");
    w.string("https://example.com/changes");
    pairs(&mut w, &[]);
    bytes(&mut w, &[]);
    w.u32(0); // no WebSocket protocols
    w.string("since");
    w.string("a.b.c");
    w.u8(0);
    assert!(read_result(&mut Reader::new(&w.into_vec())).is_err());
}

#[test]
fn storage_unknown_tags_truncation_and_oversize_are_refused_before_effects() {
    for tag in [8, 255] {
        assert!(read_outcome(&mut Reader::new(&[tag])).is_err());
        assert!(read_result(&mut Reader::new(&[tag])).is_err());
    }
    let mut invalid = Writer::default();
    invalid.u8(5);
    bytes(&mut invalid, b"{}");
    invalid.u8(2);
    invalid.string("");
    assert!(read_result(&mut Reader::new(&invalid.into_vec())).is_err());
    let mut truncated = Writer::default();
    truncated.u8(5);
    truncated.u32(4);
    truncated.bytes(&[0]);
    assert!(read_outcome(&mut Reader::new(&truncated.into_vec())).is_err());
    let mut module = Session::new(Fixture(0));
    let oversized = vec![0; MAX_MESSAGE + 1];
    assert!(module.dispatch(&oversized).is_err());
    assert!(call_request(
        None,
        &Store::default(),
        "storage",
        &[],
        Some(&Outcome::Storage(oversized.clone()))
    )
    .is_err());
    let mut encoded = header(2);
    encoded.u8(0);
    encoded.u32(0);
    encode_result(&mut encoded, Ok(Answer::Later(Request::storage(oversized))));
    assert!(finish(encoded).is_err());
    let mut legacy = metadata_request();
    legacy[..4].copy_from_slice(&1u32.to_le_bytes());
    assert!(module.dispatch(&legacy).is_err());
}

#[test]
fn reserved_store_writes_are_refused_before_any_other_write_is_applied() {
    let mut encoded = header(2);
    encoded.u8(1);
    encoded.u32(0);
    encoded.u32(0);
    encoded.u32(2);
    for (name, value) in [("token", "first"), ("exact.kept.hidden", "not allowed")] {
        encoded.string(name);
        encoded.u8(1);
        encoded.string(value);
    }
    encode_result(&mut encoded, Ok(Answer::Now(Value::Unit)));
    let mut store = Store::new("secret.keep token\nsecret.keep exact.kept.hidden", []);
    assert!(call_reply(&encoded.into_vec(), &mut store).is_err());
    assert!(store.take_writes().is_empty());
    assert_eq!(store.reads(), 0);
}

#[test]
fn preserves_session_store_read_marker_and_write_order() {
    let mut module = Session::new(Fixture(0));
    let mut store = Store::new(
        "secret.keep token",
        [
            ("token".into(), "old".into()),
            ("exact.kept.hidden".into(), "private".into()),
        ],
    );
    let input = call_request(None, &store, "answer", &[], None).unwrap();
    assert!(!input.windows(7).any(|x| x == b"private"));
    module.dispatch(&input).unwrap();
    assert_eq!(
        call_reply(module.output(), &mut store).unwrap(),
        Answer::Now(Value::record(vec![Value::str("old"), Value::Number(1.)]))
    );
    assert_eq!(store.reads(), 1);
    let writes = store.take_writes();
    assert_eq!(
        writes
            .iter()
            .map(|x| x.value.as_deref())
            .collect::<Vec<_>>(),
        [Some(&b"first"[..]), None, Some(&b"last"[..])]
    );
    module
        .dispatch(&call_request(None, &store, "answer", &[], None).unwrap())
        .unwrap();
    assert_eq!(
        call_reply(module.output(), &mut store).unwrap(),
        Answer::Now(Value::record(vec![Value::str("last"), Value::Number(2.)]))
    );
}

#[test]
fn request_outcome_and_continuation_refusal_cross_the_seam() {
    let mut module = Session::new(Fixture(0));
    let mut store = Store::new("secret.keep token", []);
    module
        .dispatch(&call_request(None, &store, "network", &[], None).unwrap())
        .unwrap();
    assert_eq!(
        call_reply(module.output(), &mut store).unwrap(),
        Answer::Later(Request::post_json("https://example.com/", "absent"))
    );
    for outcome in [
        Outcome::Response(Response {
            status: 201,
            headers: vec![("x".into(), "y".into())],
            body: vec![0, 128, 255],
        }),
        Outcome::Failed {
            kind: FailureKind::Refused,
            message: "refused".into(),
        },
    ] {
        let expected = if matches!(outcome, Outcome::Response(_)) {
            Ok(Answer::Now(Value::Number(201.)))
        } else {
            Err(DataError::Unavailable("refused".into()))
        };
        module
            .dispatch(&call_request(None, &store, "network", &[], Some(&outcome)).unwrap())
            .unwrap();
        assert_eq!(call_reply(module.output(), &mut store), expected);
    }
    module
        .dispatch(&call_request(None, &store, "continuation", &[], None).unwrap())
        .unwrap();
    assert!(
        matches!(call_reply(module.output(),&mut store),Err(DataError::Unavailable(s)) if s.contains("continuations"))
    );
}

#[test]
fn malformed_reply_cannot_partially_write_the_host_store() {
    let mut module = Session::new(Fixture(0));
    let mut store = Store::new("secret.keep token", []);
    module
        .dispatch(&call_request(None, &store, "answer", &[], None).unwrap())
        .unwrap();
    let mut reply = module.output().to_vec();
    reply.push(0);
    assert!(call_reply(&reply, &mut store).is_err());
    assert!(store.take_writes().is_empty());
    assert_eq!(store.reads(), 0);
    let mut ungranted = Store::default();
    assert!(call_reply(module.output(), &mut ungranted).is_err());
    assert!(ungranted.take_writes().is_empty());
}

mod exports {
    crate::export!(super::Fixture, super::Fixture(0));
}
#[test]
fn exported_buffers_belong_to_module_and_sessions_are_distinct() {
    assert_eq!(exports::exact_logic_abi(), ABI);
    let input = metadata_request();
    let a = exports::exact_logic_create();
    let b = exports::exact_logic_create();
    assert_ne!(a, b);
    let ptr = exports::exact_logic_alloc(input.len() as u32);
    unsafe {
        std::ptr::copy_nonoverlapping(input.as_ptr(), ptr as *mut u8, input.len());
        assert_eq!(exports::exact_logic_call(a, ptr, input.len() as u32), 0);
        exports::exact_logic_dealloc(ptr, input.len() as u32);
        let output = std::slice::from_raw_parts(
            exports::exact_logic_output(a) as *const u8,
            exports::exact_logic_output_len(a) as usize,
        )
        .to_vec();
        assert_eq!(
            metadata_reply(&output).unwrap(),
            (
                "test.logic".into(),
                "secret.keep token\nsurface.read world\nsurface.write world".into()
            )
        );
        exports::exact_logic_destroy(a);
        exports::exact_logic_destroy(b);
    }
    assert_eq!(exports::exact_logic_alloc((MAX_MESSAGE + 1) as u32), 0);
}

#[test]
fn explicit_independent_http_survives_the_module_codec() {
    let request = Request::get("https://example.test/").independent_http(4096);
    let mut encoded = Writer::default();
    encode_result(&mut encoded, Ok(Answer::Later(request.clone())));
    let bytes = encoded.into_vec();
    let mut reader = Reader::new(&bytes);
    assert_eq!(
        read_result(&mut reader).unwrap(),
        Ok(Answer::Later(request))
    );
    end(&reader).unwrap();
}

/// A file body (LLP 1108 D6 R2) crosses the seam by its `app:/`
/// path, with the request's deadline, in an additive wrapper an
/// older host rejects before effects; the bytes stay host-side.
#[test]
fn a_body_from_a_file_crosses_the_module_seam_by_path() {
    let upload = Request::post_json("https://example.test/assets", "")
        .body_from("app:/data/attachments/1-a.jpg")
        .timeout(120_000);
    let mut encoded = Writer::default();
    encode_result(&mut encoded, Ok(Answer::Later(upload.clone())));
    let bytes = encoded.into_vec();
    assert_eq!(bytes[0], 18);
    let mut reader = Reader::new(&bytes);
    assert_eq!(read_result(&mut reader).unwrap(), Ok(Answer::Later(upload)));
    end(&reader).unwrap();
    // A deadline alone crosses the same way.
    let timed = Request::get("https://example.test/").timeout(5_000);
    let mut encoded = Writer::default();
    encode_result(&mut encoded, Ok(Answer::Later(timed.clone())));
    let bytes = encoded.into_vec();
    assert_eq!(bytes[0], 18);
    assert_eq!(
        read_result(&mut Reader::new(&bytes)).unwrap(),
        Ok(Answer::Later(timed))
    );
    // What the seam refuses stays refused, by name: a path outside
    // app storage, a body beside the file, and a deadline on a
    // stream or a held request.
    for request in [
        Request::post_json("https://example.test/", "").body_from("/tmp/a.jpg"),
        Request::post_json("https://example.test/", "x").body_from("app:/tmp/a.jpg"),
        Request::get("https://example.test/").body_from("app:/tmp/a.jpg"),
        Request::get("https://example.test/").held().timeout(1_000),
        Request {
            stream: true,
            ..Request::get("https://example.test/").timeout(1_000)
        },
    ] {
        let mut encoded = Writer::default();
        encode_result(&mut encoded, Ok(Answer::Later(request)));
        assert!(matches!(
            read_result(&mut Reader::new(&encoded.into_vec())),
            Ok(Err(DataError::Unavailable(_)))
        ));
    }
}

/// A body written to a file has no encoding at the seam either: refused,
/// never read into memory instead.
#[test]
fn a_body_to_a_file_is_refused_at_the_module_seam() {
    let download = Request::get("https://example.test/").body_to("app:/cache/a.jpg");
    let mut encoded = Writer::default();
    encode_result(&mut encoded, Ok(Answer::Later(download)));
    let bytes = encoded.into_vec();
    assert!(matches!(
        read_result(&mut Reader::new(&bytes)).unwrap(),
        Err(DataError::Unavailable(s)) if s == "exactBodyTo cannot cross the Rust module seam"
    ));
}

#[test]
fn a_held_request_crosses_the_module_seam() {
    let url = "https://example.test/changes";
    for mut request in [
        Request::get(url),
        Request::post_json(url, "body"),
        Request::get(url).independent_http(4096),
        Request {
            stream: true,
            ..Request::get(url).independent_http(4096)
        },
        Request {
            stream: true,
            ..Request::get(url)
                .independent_http(4096)
                .long_poll("since", "seq")
        },
        Request::socket("wss://example.test/changes")
            .protocols(["chat.v1"])
            .unwrap(),
    ] {
        request.grants = Some("net.fetch https://example.test".into());
        request
            .headers
            .push(("Authorization".into(), "Bearer token".into()));
        for held in [false, true] {
            request.held = held;
            for cache in [CacheMode::Unspecified, CacheMode::Reload] {
                if request.socket && cache != CacheMode::Unspecified {
                    continue;
                }
                request.cache = cache;
                let mut encoded = Writer::default();
                encode_result(&mut encoded, Ok(Answer::Later(request.clone())));
                let bytes = encoded.into_vec();
                assert_eq!(bytes[0] == 15, held);
                let mut reader = Reader::new(&bytes);
                let Ok(Answer::Later(decoded)) = read_result(&mut reader).unwrap() else {
                    panic!("an HTTP request");
                };
                assert_eq!(decoded, request);
                assert_eq!(decoded.is_held(), held && !request.stream);
                assert_eq!(decoded.has_effects(), request.method == "POST" && !held);
                end(&reader).unwrap();
            }
        }
    }
    // The held mark wraps prefetch and preload, which wrap the cache mode.
    for prefetch in [false, true] {
        for named in [false, true] {
            let mut request = Request::get(url).held().cache(CacheMode::ForceCache);
            if prefetch {
                request = request.prefetch();
            }
            if named {
                request = request.preload("feed").unwrap();
            }
            let mut encoded = Writer::default();
            encode_result(&mut encoded, Ok(Answer::Later(request.clone())));
            let bytes = encoded.into_vec();
            assert_eq!(bytes[0], 15);
            let mut reader = Reader::new(&bytes);
            assert_eq!(
                read_result(&mut reader).unwrap(),
                Ok(Answer::Later(request))
            );
            end(&reader).unwrap();
        }
    }
}

#[test]
fn invalid_held_results_are_refused_before_effects() {
    let prefix = || {
        let mut w = header(2);
        w.u8(1);
        w.u32(0); // topics
        w.u32(0); // draws of randomness
        w.u32(1);
        w.string("token");
        w.u8(1);
        w.string("private");
        w.u32(0); // socket operations
        w.u8(0);
        w.string("");
        w
    };
    let check = |data: &[u8]| {
        let mut store = Store::new("secret.keep token", []);
        assert!(call_reply(data, &mut store).is_err());
        assert!(store.take_writes().is_empty());
        assert_eq!(store.reads(), 0);
    };
    let mut w = prefix();
    let offset = w.len();
    encode_result(
        &mut w,
        Ok(Answer::Later(
            Request::get("https://example.test")
                .held()
                .cache(CacheMode::Reload),
        )),
    );
    let mut data = w.into_vec();
    for len in 0..data.len() {
        check(&data[..len]);
    }
    let mut store = Store::new("secret.keep token", []);
    assert!(matches!(call_reply(&data, &mut store), Ok(Answer::Later(r)) if r.is_held()));
    assert_eq!(store.get("token"), Some("private"));
    data[offset] = 255;
    check(&data);
    for tag in [0, 2, 3, 4, 5, 7, 8, 15, 255] {
        let mut w = prefix();
        w.u8(15);
        w.u8(tag);
        check(&w.into_vec());
    }
    for request in [
        Request::get("https://example.test").held().timeout(1000),
        Request::get("https://example.test")
            .held()
            .idle_timeout(1000),
        Request::storage(vec![]).held(),
    ] {
        let mut w = Writer::default();
        encode_result(&mut w, Ok(Answer::Later(request)));
        assert!(matches!(
            read_result(&mut Reader::new(&w.into_vec())),
            Ok(Err(DataError::Unavailable(_)))
        ));
    }
}

/// A source that draws one surface, `dot`, translating once per draw: the
/// transform persists within a generation, as a canvas's state does.
struct Painter;
impl DataSource for Painter {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        Err(DataError::UnknownSource(source.into()))
    }
    fn draw_2d(
        &mut self,
        surface: &str,
        args: &[Value],
        ctx: &exact_data_seam::exact_canvas::Context2d,
        frame: &exact_data_seam::exact_canvas::Frame,
    ) -> Result<bool, exact_data_seam::exact_canvas::DrawError> {
        if surface != "dot" {
            return Err("no such surface".into());
        }
        ctx.translate(1.0, 0.0)?;
        ctx.set_fill_style_str("#2980e6");
        ctx.fill_rect(0.0, 0.0, frame.width, args.len() as f64);
        Ok(true)
    }
}

#[test]
fn a_draw_crosses_the_seam_and_its_recorder_lives_for_its_generation() {
    use exact_data_seam::exact_canvas::{list, Causes, Frame};
    use exact_data_seam::{DrawReply, DrawRequest};
    let mut session = Session::new(Painter);
    let mut recorders = draw::Recorders::default();
    let args = [Value::Number(1.0), Value::str("a")];
    let mut draw = |session: &mut Session<Painter>, generation: u32, surface: &str| {
        let request = DrawRequest {
            canvas: 7,
            generation,
            seq: 1,
            surface,
            args: &args,
            names: &[],
            frame: Frame {
                time: 0.0,
                mounted: 0.0,
                cause: Causes::MOUNT,
                width: 40.0,
                height: 20.0,
                pixel_width: 80,
                pixel_height: 40,
                scale: 2.0,
            },
            current_color: None,
            rtl: false,
            p3: false,
        };
        session
            .draw(&mut recorders, &draw::draw_request(&request).unwrap())
            .unwrap();
        draw::read_draw_reply(session.output()).unwrap()
    };
    let first = draw(&mut session, 0, "dot");
    assert!(first.wants_frame && first.error.is_none());
    let transforms = |reply: &DrawReply| {
        reply
            .lists
            .iter()
            .flat_map(|l| list::records(l).unwrap())
            .filter(|r| r.op == list::Op::SetTransform)
            .map(|r| r.at(4))
            .collect::<Vec<_>>()
    };
    assert_eq!(transforms(&first), [1.0]);
    // The same generation keeps the context's transform; a new one starts afresh.
    assert_eq!(transforms(&draw(&mut session, 0, "dot")), [2.0]);
    assert_eq!(transforms(&draw(&mut session, 1, "dot")), [1.0]);
    let thrown = draw(&mut session, 1, "square");
    assert_eq!(thrown.error.as_deref(), Some("no such surface"));
    assert!(!thrown.wants_frame);
}

/// A presence secret across the module seam (LLP 1133.010 D5): the per-call
/// snapshot carries its occupancy and never its bytes, an answer that reads
/// it with `get` fails as it would in process, and a locked write goes back
/// to the host's store, which keeps nothing of it either.
#[test]
fn a_locked_name_crosses_the_seam_as_occupancy_alone() {
    struct Locked;
    impl DataSource for Locked {
        fn grants(&self) -> &str {
            "secret.keep token user-presence\ndevice.local-auth purpose.lock"
        }
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn answer(
            &mut self,
            store: &mut Store,
            source: &str,
            _: &[Value],
        ) -> Result<Answer, DataError> {
            if source == "write" {
                store.set("token", "secret-2")?;
                return Ok(Answer::Now(Value::Bool(store.locked("token"))));
            }
            Ok(Answer::Now(Value::str(
                store.get("token").unwrap_or("none"),
            )))
        }
        fn parse(
            &mut self,
            _: &mut Store,
            _: &str,
            _: &[Value],
            _: Outcome,
        ) -> Result<Answer, DataError> {
            unreachable!()
        }
    }
    let grants = "secret.keep token user-presence\ndevice.local-auth purpose.lock";
    let mut store = Store::new(
        grants,
        [
            ("token".into(), b"secret-1".to_vec()),
            ("exact.presence.token".into(), b"locked".to_vec()),
            ("exact.presence.".into(), b"1".to_vec()),
        ],
    );
    let mut module = Session::new(Locked);
    let input = call_request(None, &store, "read", &[], None).unwrap();
    assert!(!input.windows(6).any(|x| x == b"secret"));
    assert!(input.windows(6).any(|x| x == b"locked"));
    module.dispatch(&input).unwrap();
    let refused = call_reply(module.output(), &mut store).unwrap_err();
    assert!(
        refused.to_string().contains("InvalidAccessError"),
        "{refused}"
    );
    module
        .dispatch(&call_request(None, &store, "write", &[], None).unwrap())
        .unwrap();
    assert_eq!(
        call_reply(module.output(), &mut store).unwrap(),
        Answer::Now(Value::Bool(true))
    );
    assert!(!store
        .snapshot()
        .iter()
        .any(|(_, v)| v.windows(6).any(|x| x == b"secret")));
    let writes = store.take_writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        writes[0].value.as_deref(),
        Some(&b"secret-2"[..]),
        "for the host's backend"
    );
}

#[test]
fn cache_modes_cross_the_rust_module_seam() {
    assert_eq!(ABI, 12);
    let mut old = header(0).into_vec();
    old[..4].copy_from_slice(&(ABI - 1).to_le_bytes());
    assert!(matches!(reader(&old), Err(e) if e == "logic ABI version differs"));
    for word in [
        "unspecified",
        "default",
        "no-store",
        "reload",
        "no-cache",
        "force-cache",
        "only-if-cached",
    ] {
        let mode = CacheMode::parse((word != "unspecified").then_some(word)).unwrap();
        for mut request in [
            Request::get("https://example.test"),
            Request::get("https://example.test").independent_http(4096),
            Request {
                stream: true,
                ..Request::get("https://example.test").independent_http(4096)
            },
            Request {
                stream: true,
                ..Request::get("https://example.test")
                    .independent_http(4096)
                    .long_poll("cursor", "next")
            },
        ] {
            request.cache = mode;
            let mut encoded = Writer::default();
            encode_result(&mut encoded, Ok(Answer::Later(request.clone())));
            let bytes = encoded.into_vec();
            assert_eq!(
                bytes[0],
                if mode == CacheMode::Unspecified {
                    if request.long_poll.is_some() {
                        10
                    } else if request.stream {
                        9
                    } else if request.http == HttpScheduling::Ordered {
                        1
                    } else {
                        6
                    }
                } else {
                    12
                }
            );
            let mut reader = Reader::new(&bytes);
            assert_eq!(
                read_result(&mut reader).unwrap(),
                Ok(Answer::Later(request))
            );
            end(&reader).unwrap();
        }
    }
}

#[test]
fn invalid_call_targets_are_refused_before_dispatch() {
    struct Uncalled;
    impl DataSource for Uncalled {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            panic!("invalid targets must not reach the source")
        }
    }
    let mut module = Session::new(Uncalled);
    let prefix = || {
        let mut w = header(3);
        w.string("read");
        Value::list(vec![]).encode(&mut w);
        w
    };
    for tag in [1, 2, 3, 255] {
        let mut w = prefix();
        w.u8(tag);
        let bytes = w.into_vec();
        assert!(module.dispatch(&bytes).is_err());
    }
    let mut w = prefix();
    w.u8(255);
    w.u32(0);
    w.u32(0);
    w.u8(0);
    w.u32(0);
    assert_eq!(
        module.dispatch(&w.into_vec()),
        Err("invalid call target tag".into())
    );
    if usize::BITS > 32 {
        for target in [
            Target::Resource(usize::MAX),
            Target::Mutation(usize::MAX),
            Target::Sent(usize::MAX, 1),
        ] {
            assert!(call_request(Some(target), &Store::default(), "read", &[], None).is_err());
        }
    }
}

#[test]
fn socket_protocols_and_selection_cross_the_module_seam() {
    let request = Request::get("wss://example.test")
        .protocols(["chat.v2", "chat.v1"])
        .unwrap();
    let answer = Answer::stream(request);
    let mut encoded = Writer::default();
    encode_result(&mut encoded, Ok(answer.clone()));
    assert_eq!(
        read_result(&mut Reader::new(&encoded.into_vec())).unwrap(),
        Ok(answer)
    );
    let message = Outcome::Message(exact_data_seam::Message {
        event: "open".into(),
        protocol: "chat.v1".into(),
        ..Default::default()
    });
    let mut encoded = Writer::default();
    encode_outcome(&mut encoded, &message);
    assert_eq!(
        read_outcome(&mut Reader::new(&encoded.into_vec())).unwrap(),
        message
    );
}

#[test]
fn preload_names_cross_the_rust_module_seam_with_or_without_cache() {
    for cache in [CacheMode::Unspecified, CacheMode::ForceCache] {
        let request = Request::post_json("https://example.test/feed", "query")
            .cache(cache)
            .preload("feed-2")
            .unwrap();
        let mut encoded = Writer::default();
        encode_result(&mut encoded, Ok(Answer::Later(request.clone())));
        let bytes = encoded.into_vec();
        assert_eq!(bytes[0], 13);
        let mut reader = Reader::new(&bytes);
        assert_eq!(
            read_result(&mut reader).unwrap(),
            Ok(Answer::Later(request))
        );
        end(&reader).unwrap();
    }
    let mut request = Request::get("https://example.test");
    request.preload = Some("Bad".into());
    let mut encoded = Writer::default();
    encode_result(&mut encoded, Ok(Answer::Later(request)));
    assert!(
        matches!(read_result(&mut Reader::new(&encoded.into_vec())).unwrap(), Err(DataError::Unavailable(why)) if why.contains("exactPreload"))
    );
    for tag in [0, 1, 5, 12, 13] {
        let mut encoded = Writer::default();
        encoded.u8(13);
        encoded.string("Bad");
        encoded.u8(tag);
        if tag == 12 {
            encoded.string("default");
            encoded.u8(1);
        }
        if matches!(tag, 1 | 12) {
            encoded.u8(0);
            encoded.string("");
            encoded.string("GET");
            encoded.string("https://example.test");
            encoded.u32(0);
            encoded.u32(0);
        }
        assert!(read_result(&mut Reader::new(&encoded.into_vec())).is_err());
    }
}

#[test]
fn prefetch_crosses_the_rust_module_seam_beside_cache_and_preload() {
    for cached in [false, true] {
        for named in [false, true] {
            let mut request = Request::post_json("https://example.test/feed", "query").prefetch();
            if cached {
                request.cache = CacheMode::ForceCache;
            }
            if named {
                request = request.preload("feed").unwrap();
            }
            let mut encoded = Writer::default();
            encode_result(&mut encoded, Ok(Answer::Later(request.clone())));
            let bytes = encoded.into_vec();
            assert_eq!(bytes[0], 14);
            let mut reader = Reader::new(&bytes);
            assert_eq!(
                read_result(&mut reader).unwrap(),
                Ok(Answer::Later(request))
            );
            end(&reader).unwrap();
        }
    }
    let mut stream = Request::get("https://example.test").prefetch();
    stream.stream = true;
    let mut independent = Request::get("https://example.test").prefetch();
    independent.http = HttpScheduling::Independent {
        max_response_bytes: 1024,
    };
    for request in [stream, independent] {
        let mut encoded = Writer::default();
        encode_result(&mut encoded, Ok(Answer::Later(request)));
        assert!(
            matches!(read_result(&mut Reader::new(&encoded.into_vec())).unwrap(),
            Err(DataError::Unavailable(why)) if why.contains("exactPrefetch"))
        );
    }
    for tag in [0, 5, 6, 9, 10, 11, 14] {
        let bytes = [14, tag];
        assert!(read_result(&mut Reader::new(&bytes)).is_err());
    }
}

/// A listener (LLP 1133.005) and a byte stream have no encoding at the seam:
/// each is refused, never sent as a stream to its URL.
#[test]
fn a_listener_and_a_byte_stream_are_refused_at_the_module_seam() {
    let listener = || Request::listen("unix:/tmp/probe.sock", Default::default());
    let refused = |request: Request| {
        let mut encoded = Writer::default();
        encode_result(&mut encoded, Ok(Answer::stream(request)));
        match read_result(&mut Reader::new(&encoded.into_vec())).unwrap() {
            Err(DataError::Unavailable(why)) => why,
            other => panic!("crossed: {other:?}"),
        }
    };
    let listening = "a listener's or a child's socket cannot cross the Rust module seam";
    assert_eq!(refused(listener()), listening);
    let unmarked = Request {
        socket: false,
        ..listener()
    };
    assert_eq!(refused(unmarked), listening);
    let bytes = Request {
        bytes: true,
        ..Request::get("https://example.test/screen.avcc").independent_http(4096)
    };
    assert_eq!(
        refused(bytes),
        "a byte stream cannot cross the Rust module seam yet"
    );
}

/// A topic announced through `native.changed` during a call
/// crosses the seam: the host store records it as announced, so
/// the host can re-ask the resources watching it (LLP 1016.002).
#[test]
fn an_announced_topic_reaches_the_host_store() {
    #[derive(Default)]
    struct Announcer {
        native: exact_data_seam::Native,
    }
    impl DataSource for Announcer {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            unreachable!()
        }
        fn native(&self) -> Option<exact_data_seam::Native> {
            Some(self.native.clone())
        }
        fn answer(
            &mut self,
            _store: &mut Store,
            _source: &str,
            _args: &[Value],
        ) -> Result<Answer, DataError> {
            self.native.changed("daemon");
            self.native.changed("daemon");
            Ok(Answer::Now(Value::Unit))
        }
    }
    let mut module = Session::new(Announcer::default());
    let mut store = Store::new("", []);
    module
        .dispatch(&call_request(None, &store, "fold", &[], None).unwrap())
        .unwrap();
    call_reply(module.output(), &mut store).unwrap();
    assert_eq!(store.take_announced(), ["daemon"]);
    assert!(store.take_announced().is_empty());
}
