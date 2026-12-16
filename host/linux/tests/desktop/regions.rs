//! Use the independently authored entry points with their distinct feed registries.
use exact_core_plan::remote::{resolve, Binding, Declaration, Kind};
use exact_plan::Plan;
const NOTES: &str = include_str!("../../../../apps/notes/assistant.contract");
const DEMO: &str = include_str!("../../../../apps/sdui-demo/app.contract");

fn assistant() -> [Declaration<'static>; 2] {
    [
        Declaration {
            anchor: "assistant-feed",
            kind: Kind::Screen {
                resource: "feed",
                source: "assistantFeed",
                url: "https://notes.example/screens/assistant?tab={tab}",
            },
        },
        Declaration {
            anchor: "conversation",
            kind: Kind::RepeatedWidget {
                rows: "messages",
                key: "id",
            },
        },
    ]
}

#[test]
fn seeded_region_binding_uses_the_screen_and_the_enclosing_keyed_rows() {
    let plan = contract::compile(NOTES).unwrap();
    let decls = assistant();
    let sites = resolve(&plan, &decls).unwrap();
    let Binding::Screen { resource, source } = sites[0].binding else {
        panic!()
    };
    assert_eq!(plan.str(plan.resource(resource).name), "feed");
    assert_eq!(
        plan.str(plan.sources[source.0 as usize].name),
        "assistantFeed"
    );
    let Binding::RepeatedWidget { rows, repetition } = sites[1].binding else {
        panic!()
    };
    assert_eq!(plan.str(plan.resource(rows).name), "messages");
    assert_ne!(plan.region(repetition).key.len, 0);
    assert!(resolve(&plan, &decls[..1]).is_err());
    assert!(resolve(&plan, &[decls[0], decls[0]]).is_err());
    for (rows, key) in [("messages", "role"), ("feed", "id")] {
        let mut wrong = assistant();
        wrong[1].kind = Kind::RepeatedWidget { rows, key };
        assert!(resolve(&plan, &wrong).is_err());
    }
    let renamed =
        contract::compile(&NOTES.replace("notes-remote-feed", "other-test-label")).unwrap();
    assert_eq!(resolve(&renamed, &decls).unwrap(), sites);
    for changed in [
        NOTES.replace("notes.example/screens", "other.example/screens"),
        NOTES.replace("id=\"assistant-feed\" ", ""),
        NOTES.replace("id=\"conversation\"", "id=\"assistant-feed\""),
        NOTES.replace("key=m.id", "key=m.role"),
        NOTES.replace("remote-surface", "widget-surface"),
    ] {
        let plan = contract::compile(&changed).unwrap();
        assert!(resolve(&plan, &decls).is_err());
    }
}

#[test]
fn seeded_region_binding_cannot_swap_another_app_or_a_sandboxed_slot() {
    let plan: Plan = contract::compile(DEMO).unwrap();
    let mut expected = vec![Declaration {
        anchor: "showcase-feed",
        kind: Kind::Screen {
            resource: "feed",
            source: "showcaseScreen",
            url: "https://sdui-demo.example/api/screen?section={section}",
        },
    }];
    for anchor in ["visuals", "mortgage", "pendulum", "quiz"] {
        expected.push(Declaration {
            anchor,
            kind: Kind::Widget,
        });
    }
    let sites = resolve(&plan, &expected).unwrap();
    assert_eq!(sites.len(), 5);
    assert!(sites[1..].iter().all(|s| s.binding == Binding::Widget));
    assert!(resolve(&plan, &assistant()).is_err());
    expected[0].kind = Kind::Widget;
    assert!(resolve(&plan, &expected).is_err());
}

#[test]
fn seeded_region_mounts_use_live_keys_even_with_identical_widget_labels() {
    use exact_core_plan::remote::Content::{Screen, Widget};
    use exact_engine_api::Reply;
    use exact_linux::{Host, Http};
    struct Messages;
    impl Http for Messages {
        fn fetch(&mut self, _: &str, url: &str, _: &[u8]) -> Reply {
            let body = if url.contains("/assistant/messages?") {
                r#"[{"id":"aa:1","role":"bot","body":"One","hasWidget":true},{"id":"removed","role":"bot","body":"Two","hasWidget":false},{"id":"猫","role":"bot","body":"Three","hasWidget":true}]"#
            } else {
                r#""ticket-4""#
            };
            Reply::Response {
                status: 200,
                headers: vec![],
                body: body.as_bytes().to_vec(),
            }
        }
    }
    let plan = contract::compile(&NOTES.replace("`widget-${formatId(m.id)}`", "\"same\"")).unwrap();
    let sites = resolve(&plan, &assistant()).unwrap();
    let mut h: Host<(), Messages> = Host::boot_product(
        plan,
        "/",
        (),
        Messages,
        (530, 800),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    h.frame().unwrap();
    let mut mounted: Vec<_> = h
        .companion()
        .nodes
        .keys()
        .filter_map(|&n| h.region(n, &sites))
        .collect();
    mounted.sort();
    assert_eq!(
        mounted,
        [
            (
                0,
                Screen {
                    handle: Some("ticket-4")
                }
            ),
            (1, Widget { row: Some("aa:1") }),
            (1, Widget { row: Some("猫") })
        ]
    );
    assert_eq!(h.region(u32::MAX, &sites), None);
    let scene = h.snapshot();
    let mut node = h.find("assistant-send").unwrap();
    let send = scene.item(node).unwrap().node;
    let (mut right, mut bottom) = (send.width, send.height);
    loop {
        let bounds = scene.item(node).unwrap().node;
        right += bounds.x;
        bottom += bounds.y;
        let Some(parent) = scene.parent(node) else {
            break;
        };
        node = parent;
    }
    assert!(
        right <= 530. && bottom <= 800.,
        "Send extends to {right}, {bottom}"
    );
    for (name, minimum) in [("notes-remote-feed", 130.), ("same", 335.)] {
        let item = h.snapshot().item(h.find(name).unwrap()).unwrap();
        assert!(
            item.node.height >= minimum,
            "{name} reserves only {}",
            item.node.height
        );
    }
}

#[test]
fn seeded_region_retired_reply_cannot_win_and_send_refreshes_only_the_feed() {
    use exact_core_plan::remote::Content;
    use exact_engine_api::{Reply, Work};
    use exact_linux::{Host, Http, HttpAnswer};
    use std::{cell::RefCell, rc::Rc};

    type Pending = (String, Vec<u8>, HttpAnswer);
    #[derive(Clone, Default)]
    struct Requests(Rc<RefCell<Vec<Pending>>>);
    impl Http for Requests {
        fn submit(&mut self, work: &Work<exact_core_engine::Capability>, answer: HttpAnswer) {
            self.0
                .borrow_mut()
                .push((work.url.clone(), work.body.clone(), answer));
        }
    }
    let requests = Requests::default();
    let take = |part: &str| {
        let mut queue = requests.0.borrow_mut();
        let at = queue
            .iter()
            .position(|(url, _, _)| url.ends_with(part))
            .unwrap_or_else(|| panic!("missing {part}"));
        queue.remove(at)
    };
    let give = |answer: HttpAnswer, body: &str| {
        answer.give(Reply::Response {
            status: 200,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        });
    };
    let plan = contract::compile(NOTES).unwrap();
    let sites = resolve(&plan, &assistant()).unwrap();
    let mut h: Host<(), Requests> = Host::boot_product(
        plan,
        "/",
        (),
        requests.clone(),
        (520, 780),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    let screen = |host: &Host<(), Requests>| {
        let (0, Content::Screen { handle }) = host
            .region(host.find("notes-remote-feed").unwrap(), &sites)
            .unwrap()
        else {
            panic!()
        };
        handle.map(str::to_owned)
    };
    h.frame().unwrap();
    assert_eq!(screen(&h), None);
    let stale = take("/screens/assistant?tab=recent").2;
    let rows = take("/assistant/messages?tab=recent").2;
    h.press(h.find("tab-pinned").unwrap()).unwrap();
    h.frame().unwrap();
    give(take("/screens/assistant?tab=pinned").2, r#""fresh""#);
    give(take("/assistant/messages?tab=pinned").2, "[]");
    h.settle().unwrap();
    h.frame().unwrap();
    assert_eq!(screen(&h).as_deref(), Some("fresh"));
    give(stale, r#""stale""#);
    give(
        rows,
        r#"[{"id":"old","role":"bot","body":"late","hasWidget":true}]"#,
    );
    h.settle().unwrap();
    h.frame().unwrap();
    assert_eq!(screen(&h).as_deref(), Some("fresh"));
    assert!(h.find("widget-old").is_none());

    h.enter(h.find("assistant-prompt").unwrap(), "hello".into())
        .unwrap();
    h.frame().unwrap();
    h.press(h.find("assistant-send").unwrap()).unwrap();
    let (_, body, answer) = take("/assistant/prompt");
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({"prompt":"hello"})
    );
    assert!(requests.0.borrow().is_empty());
    give(answer, r#"{"id":"ok","status":"sent"}"#);
    h.settle().unwrap();
    give(take("/screens/assistant?tab=pinned").2, r#""updated""#);
    h.settle().unwrap();
    h.frame().unwrap();
    assert_eq!(screen(&h).as_deref(), Some("updated"));
    assert!(requests.0.borrow().is_empty());
}

const ASSISTANT_MANIFEST: &str = include_str!("../../../../apps/notes/assistant.json");
const SHOWCASE_MANIFEST: &str = include_str!("../../../../apps/sdui-demo/app.json");

#[test]
fn seeded_region_package_checks_the_linked_policy_after_layout_edits() {
    use exact_linux_api::{describe, encode, regions};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for (manifest, entry, label) in [
        (SHOWCASE_MANIFEST, DEMO, "Explore server-driven"),
        (ASSISTANT_MANIFEST, NOTES, "Ask Notes Assistant"),
    ] {
        std::fs::write(root.join("app.json"), manifest).unwrap();
        let mut schema = None;
        for source in [
            entry.to_string(),
            entry
                .replacen(label, "Edited text", 1)
                .replacen("gap=8", "gap=10", 1),
        ] {
            let plan = contract::compile(&source).unwrap();
            let app = describe(root, &plan, false).unwrap();
            assert_eq!(app.provider(&plan).runner(), "exact-linux-regions");
            let bytes = encode(&app, &plan).unwrap();
            let (copy, _) = regions::decode(&bytes).unwrap();
            assert_eq!(copy.name, app.name);
            assert!(exact_linux_api::decode(&bytes).is_err());
            let header = bytes[32..].split(|&b| b == b'\n').next().unwrap();
            let header: serde_json::Value = serde_json::from_slice(header).unwrap();
            assert!(header["schema"].as_str().unwrap().len() >= 64);
            assert_eq!(
                *schema.get_or_insert(header["schema"].clone()),
                header["schema"]
            );

            use sha2::{Digest, Sha256};
            for field in ["schema", "protocol", "regions", "controller"] {
                let mut wrong = header.clone();
                match field {
                    "schema" => wrong[field] = regions::Profile::Assistant.digest().into(),
                    "protocol" => wrong[field] = "other-version".into(),
                    "regions" => wrong["app"][field] = "unknown".into(),
                    _ => wrong[field] = "external".into(),
                }
                if header == wrong {
                    continue;
                }
                let mut body = serde_json::to_vec(&wrong).unwrap();
                body.extend_from_slice(
                    &bytes[bytes.iter().skip(32).position(|&b| b == b'\n').unwrap() + 32..],
                );
                let mut replaced = Sha256::digest(&body).to_vec();
                replaced.extend(body);
                assert!(regions::decode(&replaced).is_err(), "{field}");
            }

            // Recompute the outer checksum as an ordinary packager could.
            let other = contract::compile(if entry == NOTES { DEMO } else { NOTES }).unwrap();
            let swapped = encode(&app, &other);
            if let Ok(swapped) = swapped {
                assert!(regions::decode(&swapped).is_err())
            }
        }
    }
}

#[test]
fn seeded_region_policy_refuses_surplus_authority_and_mismatched_packages() {
    use exact_linux_api::{describe, encode, regions};
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let manifest = root.join("app.json");
    let plan = contract::compile(NOTES).unwrap();
    for text in [
        SHOWCASE_MANIFEST.to_owned(),
        ASSISTANT_MANIFEST.replace("private-sample", "https"),
        ASSISTANT_MANIFEST.replace("messages.id", "messages.role"),
        ASSISTANT_MANIFEST.replace("\"none\"", "\"interactive\""),
        ASSISTANT_MANIFEST.replace("\"version\": 1", "\"version\": 2"),
        ASSISTANT_MANIFEST.replace("\"version\": 1", "\"version\": 1, \"service\": \"other\""),
    ] {
        std::fs::write(&manifest, text).unwrap();
        assert!(describe(root, &plan, false).is_err());
    }
    std::fs::write(&manifest, ASSISTANT_MANIFEST).unwrap();
    let app = describe(root, &plan, false).unwrap();
    let extra =
        "source extra() -> number:\n  url \"https://example.invalid/spare\"\n\ntype PromptReply";
    for other in [
        NOTES.replace("assistant/messages?", "messages?"),
        NOTES.replace("assistant/prompt", "assistant/delete"),
        NOTES.replace("id=\"assistant-feed\"", "id=\"different\""),
        NOTES.replace("key=m.id", "key=m.role"),
        NOTES.replace("type PromptReply", extra).replace(
            "  resource feed =",
            "  resource spare = extra() as shape number else empty()\n  resource feed =",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let (index, source) = other;
        let other = contract::compile(&source).unwrap();
        assert!(describe(root, &other, false).is_err(), "case {index}");
        if let Ok(bytes) = encode(&app, &other) {
            assert!(regions::decode(&bytes).is_err())
        }
    }
}

#[cfg(all(target_os = "linux", feature = "showcase"))]
#[test]
fn seeded_screen_refuses_widget_arena_and_retains_its_island() {
    use exact_core::sub_arena::{SubArenaId, SubArenaQuota};
    use exact_sdui_host::{RemoteRegion, WidgetHost, WidgetRegion};
    use exact_sdui_server::demo;
    use exact_sdui_wire::ScalarValue;

    let mut host = WidgetHost::new(1);
    let manifest = demo::demo_manifest();
    let mut screen = RemoteRegion::new(
        SubArenaId(1),
        manifest.envelope_digest(),
        manifest.components.iter().map(|c| c.name.clone()),
        manifest.server_actions,
    );
    let stream = |version, section| {
        demo::build_screen_x3rs_stream(section, version, version, false, None, version.into())
    };
    let first = stream(1, "overview");
    host.feed_screen(&mut screen, 1, &first).unwrap();
    assert!(screen
        .projected
        .visible_texts()
        .iter()
        .any(|s| s.contains("Overview Feed")));
    host.acknowledge_committed_revision().unwrap();
    let island = ("NoteScratchpad".to_owned(), "scratch".to_owned());
    let number = ScalarValue::Number(7.0);
    screen
        .set_island_local_state(&island.0, &island.1, "clicks", number.clone())
        .unwrap();
    let mut widget = WidgetRegion::new(SubArenaId(1), 2, 3, "Unavailable");
    assert!(widget
        .mount_skeleton_frame(
            &mut host,
            &demo::build_quiz_x3wd(),
            SubArenaQuota::SANDBOXED_DEFAULT
        )
        .is_err());
    host.feed_screen(&mut screen, 2, &stream(2, "finance"))
        .unwrap();
    host.acknowledge_committed_revision().unwrap();
    assert_eq!(screen.islands[&island].local_state["clicks"], number);
    let kept = screen.projected.clone();
    screen.cancel_stream(3);
    let unchanged = host.feed_screen(&mut screen, 3, &first).unwrap();
    assert_eq!(unchanged, screen.visible_texts());
    assert_eq!(screen.projected, kept);
    assert!(host
        .feed_screen(&mut screen, 4, &first[..first.len() / 2])
        .is_err());
    assert_eq!(screen.projected, kept);
}
