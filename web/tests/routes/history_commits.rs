#[test]
#[ignore = "hourly: publishes the history commit browser matrix"]
fn publish_history_commit_matrix() {
    use std::{fs, path::PathBuf};

    let out = PathBuf::from(std::env::var_os("EXACT_HISTORY_COMMIT_CASES").expect("matrix output"));
    let temporary = tempfile::tempdir().unwrap();
    let app = temporary.path().join("app");
    fs::create_dir(&app).unwrap();
    let contract_path = app.join("app.contract");
    let manifest = include_str!("history-app.json");
    fs::write(app.join("app.json"), manifest).unwrap();
    let ready = include_str!("history-commits.contract");
    let small = "range(24)";
    assert_eq!(ready.matches(small).count(), 1, "one retained row fixture");
    let many = ready.replace(small, "range(192)");
    let scroller = "scroll width=320 height=150 overflow=\"auto\"";
    assert_eq!(ready.matches(scroller).count(), 1, "one declared scroller");
    let disabled = r#"button disabled=true overflow="auto" height=80 testId="disabled-scroll":
              text "Long label" min-height=700"#;
    let optional = r#"        if draft == "":
          scroll width=80 height=40 overflow="auto" testId="optional-list":
            text "Pick" width=300 min-height=200
"#;
    let input = "        input focus=dialogFocus";
    let closed = ready
        .replace("dialog id", "dialog overflow=\"auto\" id")
        .replace(input, &format!("{optional}{input}"))
        .replace(scroller, &format!("{disabled}\n            {scroller}"));
    let window = ready.replace(scroller, "column width=320 height=150");
    let window_many = window.replace(small, "range(192)");
    let retained =
        "      for i in range(24) key=i:\n        text `${i}:${count}` testId=\"retained\"\n";
    assert_eq!(ready.matches(retained).count(), 1, "one retained row loop");
    let visit_heading =
        "\n            else:\n              text e.name role=\"heading\" testId=\"heading\"\n";
    assert_eq!(
        ready.matches(visit_heading).count(),
        1,
        "one ordinary visit heading"
    );
    let mounted = ready.replace(retained, "").replace(
        visit_heading,
        &format!("{visit_heading}            if e.name == \"list\":\n              for i in range(24) key=i:\n                text `${{i}}:${{count}}` testId=\"retained\"\n"),
    );
    let mounted_many = mounted.replace(small, "range(192)");
    let (shell, _) = ready
        .split_once("      for t in nav.tabs key=t.name:\n")
        .unwrap();
    let pane = format!(
        "        {scroller} testId=\"scroll\":\n          text \"Pane\" height=2000 width=1200 min-height=2000\n"
    );
    let recreated = format!(
        "{shell}      if top(nav).name == \"list\":\n{pane}      else:\n{pane}      text \"Document\" width=1800 height=2200 min-height=2200 flex-shrink=0\n"
    );
    let linked = format!(
        "{ready}      link href=\"/\" testId=\"home-link\":\n        text \"Home link\"\n      text \"for(const node of routeScrollers()){{\" testId=\"scroll-hook-marker\"\n"
    );
    let shared = ready
        .replace("testId=\"scroll\"", "testId=\"scroll-owned\"")
        .replace(
            "    main navigationKey=",
            &format!("    {scroller} testId=\"scroll\" navigationKey="),
        );
    let fragment = format!(
        "{}      link href=\"/other#other-details\" testId=\"cross-fragment\":\n        text \"Details\"\n",
        window.replace(
            "min-height=2200 flex-shrink=0\n",
            "min-height=2200 flex-shrink=0\n            text \"Details\" id=`${e.name}-details` height=100\n"
        )
    );
    let shorten = ready.replace(
        "min-height=2200 flex-shrink=0",
        "min-height=2200 flex-shrink=0 testId=\"document-extent\"",
    );
    let coverage = ready
        .replace("    detail \"/detail\"", "    detail \"/detail/:id\"")
        .replace("push(nav, \"/detail\")", "push(nav, \"/detail/a\")")
        .replace("  state count = 0", "  state count = 0\n  state panes = true")
        .replace(
            "  action edit",
            "  action toggle:\n    panes = !panes\n  action popCovered:\n    nav = back(select(nav, \"list\"))\n  action replaceCovered:\n    nav = replace(select(nav, \"list\"), \"/detail/b\")\n  action edit",
        )
        .replace(
            "      button press=pick(\"list\")",
            "      button press=toggle testId=\"toggle-pane\":\n        text \"Toggle pane\"\n      button press=popCovered testId=\"pop-covered\":\n        text \"Pop covered\"\n      button press=replaceCovered testId=\"replace-covered\":\n        text \"Replace covered\"\n      button press=pick(\"list\")",
        )
        .replace(
            &format!("            {scroller} testId=\"scroll\":\n              text \"Element content\" height=2000 width=1200 min-height=2000"),
            &format!("            if panes || e.name == \"other\":\n              {scroller} testId=\"scroll\":\n                text \"Element content\" height=2000 width=1200 min-height=2000"),
        );
    let split = include_str!("history-commits-split.contract");
    let popover = format!(
        r#"{split}      {scroller} testId="scroll":
        text "Content" min-height=1200
      column popover="manual":
{optional}"#
    );
    let split_sensitive = split.replace("input input=edit", "input type=\"password\" input=edit");
    let split_marker = split.replace("state draft = \"\"", "state draft = \"const view=\"");
    let extent = "text \"Other content\" height=";
    assert_eq!(split.matches(extent).count(), 1, "one cold extent");
    let cold = split.replace(extent, "text \"Other content\" width=1800 height=");
    let cold = format!(
        "{cold}        scroll width=320 height=100 overflow=\"auto\":\n          text \"Element content\" height=200\n"
    );
    let scalar = include_str!("history-commits-scalar.contract");
    let password = include_str!("history-commits-scalar-password.contract");
    let ordinary_password = [
        "section-login ONE-TIME-CODE",
        "section-checkout billing cc-number",
        "new-password",
        "current-password webauthn",
        "off",
    ]
    .into_iter()
    .fold(
        password.replace("type=\"password\"", "type=\"text\""),
        |source, token| {
            source.replace(
                &format!("autocomplete=\"{token}\""),
                "autocomplete=\"name\"",
            )
        },
    );
    let computed_type = password
        .replace(
            "type=\"password\" value=draft",
            "type=(divisor == 0 ? \"text\" : \"password\") value=draft",
        )
        .replace("divisor = 1 / divisor", "divisor = 1 - divisor");
    let unsafe_resource = include_str!("visit-resource.contract");
    let resource_url = "  url \"https://routes.example/__visit-argument/{id}\"";
    assert_eq!(unsafe_resource.matches(resource_url).count(), 1);
    let resource_body = unsafe_resource.replacen(
        resource_url,
        "  url \"https://routes.example/__visit-argument\"\n  method \"POST\"\n  body json",
        1,
    );
    let expanded = include_str!("history-commits-expanded-password.contract");
    let keyed = expanded.replace(
        "      scroll width=320 height=150 overflow=\"auto\" testId=\"scroll\":\n        text \"Element content\" height=2000 width=1200",
        "      for key in [draft] key=key:\n        scroll width=320 height=150 overflow=\"auto\" testId=\"scroll\":\n          button press=next testId=\"row-open\":\n            text \"Open\"\n          text \"Element content\" height=2000 width=1200",
    );
    let paths = include_str!("private-paths.contract");
    let paths_focus = paths
        .replace("/*private-paths{*/", "/*private-rows{*/")
        .replace(
            "scroll height=68 width=150 overflow-y=\"auto\"",
            "column height=68 width=150",
        )
        .replace(
            "scroll height=44 width=100 overflow-x=\"auto\"",
            "column height=44 width=100",
        )
        .replace(
            "              list listStyle=\"none\"",
            "              column",
        );
    let paths_ordinary = paths.replace("type=\"password\"", "type=\"text\"");
    let initial = r#"state draft = "initial""#;
    let earlier = r#"state draft = "RowKeyProbe-N7q4""#;
    let paths_earlier = paths.replace(initial, earlier);
    let sensitive_ready = ready.replace("input input=edit", "input type=\"password\" input=edit");
    let sensitive_many = sensitive_ready.replace(small, "range(192)");
    let tabs = paths.replacen(
        "  notfound render=build",
        "  tab other \"/other\"\n  notfound render=build",
        1,
    );
    let stack_loop = "        for visit in stack(nav) key=visit.id:";
    let paths_standalone_tabs = tabs.replace(
        stack_loop,
        concat!(
            "        for tab in nav.tabs key=tab.name:\n",
            "          if tab.name == \"home\":\n",
            "            scroll height=68 width=150 overflow-y=\"auto\" testId=\"tab-scroll\":\n",
            "              view height=600 min-height=600\n",
            "            button press=depart testId=\"tab-opener\":\n",
            "              text tab.name\n",
            "        for visit in stack(nav) key=visit.id:",
        ),
    );
    let (before_stack, stack_body) = tabs.split_once(stack_loop).unwrap();
    let paths_tabbed = format!(
        "{before_stack}        for tab in nav.tabs key=tab.name:\n          for visit in tab.stack key=visit.id:\n{}",
        stack_body
            .lines()
            .skip(1)
            .map(|line| format!("  {line}\n"))
            .collect::<String>(),
    );
    let paths_replacement = paths.replace(
        "  action previous:",
        "  derive query = searchParam(top(nav), \"q\")\n  action replaceHome:\n    nav = replace(nav, \"/?q=next\")\n  action previous:",
    ).replace(
        "              button press=depart testId=\"public\":",
        "              button press=replaceHome testId=\"replace\":\n                text query\n              button press=depart testId=\"public\":",
    );
    let paths_changed_visit = paths_replacement
        .replace("  state draft", "  state saved = nav\n  state draft")
        .replace(
            "  action replaceHome:",
            "  action remember:\n    saved = nav\n  action replaceSaved:\n    nav = replace(saved, \"/?q=next\")\n  action replaceHome:",
        )
        .replace(
            "              button press=replaceHome",
            concat!(
                "              button press=remember testId=\"remember\":\n",
                "                text \"Remember visit\"\n",
                "              button press=replaceSaved testId=\"replace-saved\":\n",
                "                text \"Replace visit\"\n",
                "              button press=replaceHome",
            ),
        );
    let paths_windowed = paths.replace(
        "list listStyle=\"none\"",
        "list virtualized=true estimated-item-height=96 listStyle=\"none\" display=\"block\" height=130 overflow-y=\"auto\"",
    );
    let paths_legacy = paths_windowed.replace(initial, earlier);
    let paths_fetched = paths
        .replace(
            "component RecordedPaths:",
            concat!(
                "type RowKey = { id: string }\nsource row() -> RowKey:\n",
                "  url \"https://routes.example/__private-row-data\"\ncomponent RecordedPaths:"
            ),
        )
        .replace(
            "  action edit",
            concat!(
            "  resource fetched = row() when draft != \"initial\" as shape RowKey else empty()\n",
            "  derive rowKey = fetched.id == \"\" ? \"initial\" : fetched.id\n  action edit"
        ),
        )
        .replace("[draft] key=key", "[rowKey] key=key");
    let (declarations, view) = password.split_once("  view:\n").unwrap();
    let padding = 8..64;
    let slots = padding
        .clone()
        .map(|i| format!("  state extra{i} = {i}\n"))
        .collect::<String>();
    let readers = padding
        .map(|i| format!("      text `${{extra{i}}}`\n"))
        .collect::<String>();
    let password_many = format!("{declarations}{slots}  view:\n{view}{readers}");
    let stack = r#"routes nav:
  home "/":
    item "/items/:id"
component Stack:
  state count = 0
  action next:
    count = count + 1
    nav = push(nav, "/items/b")
  view:
    column:
      text top(nav).url testId="route"
      button press=next testId="next":
        text "Next"
      scroll width=320 height=150 overflow="auto" testId="scroll":
        text `${count}` height=1600 min-height=1600
"#;
    let double = ready
        .replace("  action previousEffect:", "  action twice:\n    nav = back(back(nav))\n  action previousEffect:")
        .replace("      button press=previousEffect",
            "      button press=twice testId=\"back-twice\":\n        text \"Back twice\"\n      button press=previousEffect");
    let marker = scalar.replace("plain string", "routeCommit();");
    let object = scalar
        .replace("state count = 0", "state count = [0]")
        .replace("count = count + 1", "count = count")
        .replace(
            "`${count}`",
            "`${match count.at(0) { case some(x) => x, case none => 0 }}`",
        );
    let whole = include_str!("history-commits-whole.contract");
    let saved_move = |verb| {
        let source = whole
            .replace("  home", "  tab home")
            .replace("component Whole", "  tab other \"/other\"\ncomponent Whole");
        let assignment = "nav = saved";
        assert_eq!(source.matches(assignment).count(), 1);
        source.replace(assignment, &format!("nav = {verb}(saved, \"/\")"))
    };
    let saved_push = saved_move("push");
    let saved_replace = saved_move("replace");
    let cold_visit = include_str!("cold-visit.contract");
    let cold_visit_graph = cold_visit
        .replace(
            "  action edit",
            "  state copied = \"declared copy\"\n  derive model = draft\n  action copy:\n    copied = model\n  action edit",
        )
        .replace(
            "        link href=",
            "        button press=copy testId=\"copy\":\n          text \"Copy\"\n        link href=",
        )
        .replace(
            "        text draft testId=\"live\"",
            "        text draft testId=\"live\"\n        text copied testId=\"copy-model\"",
        );
    let cold_computed_route = cold_visit.replace(
        "      if top(nav).name",
        "      text top(push(nav, \"/detail\")).name testId=\"computed\"\n      if top(nav).name",
    );
    let cold_validation = include_str!("cold-validation.contract");
    let router_validation = include_str!("cold-router-validation.contract");
    let detail_router = include_str!("cold-detail-router.contract");
    let unsplit_detail_router = detail_router.replace("render=request", "render=build");
    let detail_back = include_str!("cold-detail-back.contract");
    let detail_push = detail_back
        .replace("component ColdDetailBack:", "    other \"/other\" render=request\ncomponent ColdDetailBack:")
        .replace("  view:\n", "  action visitOther:\n    nav = push(nav, \"/other\")\n  view:\n")
        .replace("      else:\n", "      elif top(nav).name == \"other\":\n        text \"Other\" testId=\"other\"\n      else:\n        button press=visitOther testId=\"visit-other\":\n          text \"Visit other\"\n");
    let refusing_router_validation =
        router_validation.replace("divisor / stack(nav).length", "1 / (2 - divisor)");
    let mut variants = Vec::new();
    for (kind, derive, shown) in [
        ("fixed", "divisor.toFixed(2)", "ratio"),
        ("range", "range(divisor)", "`${ratio.length}`"),
    ] {
        let button = "        button press=accept";
        let source = router_validation
            .replace("divisor / stack(nav).length", derive)
            .replace(
                button,
                &format!("        text {shown} testId=\"result\"\n{button}"),
            );
        let with_rows = |size| {
            let retained = "        text \"Retained\" testId=\"retained\"\n".repeat(size);
            source.replace(button, &format!("{retained}{button}"))
        };
        for size in [8, 64] {
            variants.push((format!("entry-format-{kind}-{size}"), with_rows(size)));
        }
        let (seed, changed) = if kind == "range" {
            (
                "invalid-range",
                source.replace("divisor = 2", "divisor = -1"),
            )
        } else {
            (
                "overwork-seed",
                with_rows(64).replace("render=request", "render=build"),
            )
        };
        variants.push((format!("entry-format-{seed}"), changed));
    }
    let whole_validation = cold_validation.replace("render=request", "render=build");
    let cold_fragment = include_str!("cold-fragment.contract");
    let encoded_fragment = cold_fragment.replace(
        "href=destination",
        r#"href=("/docs?q=" + encodeURIComponent(searchParam(top(nav), "q")))"#,
    );
    let raw_fragment = cold_fragment.replace(
        r#"destination = "/docs""#,
        r#"destination = "/docs#heading""#,
    );
    let local_fragment = cold_fragment.replace(
        r#"    destination = "/docs""#,
        "    let path = \"/docs\"\n    destination = label == \"Ready\" ? path : \"/docs\"",
    );
    let field = |property: &str| cold_visit.replace(r#"type="password""#, property);
    for (name, token) in [
        ("off", "off"),
        ("off-case", "oFF"),
        ("off-padded", " off "),
        ("off-mixed", " OfF "),
        ("off-token", "section-login OFF name"),
        ("off-last", "name off"),
        ("username", "username webauthn"),
        ("code", "section-login ONE-TIME-CODE"),
        ("current", "current-password webauthn"),
        ("new", "new-password"),
        ("card", "section-checkout billing cc-number"),
        ("currency", "transaction-currency"),
        ("amount", "transaction-amount"),
    ] {
        let source = field(&format!(r#"autocomplete="{token}""#));
        variants.push((format!("split-visit-{name}"), source));
    }
    let kind = field(r#"type=(draft == "declared private" ? "text" : "password")"#);
    let fill = field(r#"autocomplete=(draft == "declared private" ? "name" : "off")"#);
    let cold_timer = include_str!("cold-timer.contract");
    let timer_gates = include_str!("cold-timer-gates.contract");
    let timer_cycle = include_str!("cold-timer-cycle.contract");
    let mut extra_timers = (1..8)
        .map(|i| format!("  task pending{i} when armed:\n    after(40, tick)\n"))
        .collect::<String>();
    extra_timers.push_str("  action follow");
    let many_timer_gates = timer_gates.replace("  action follow", &extra_timers);
    let timer_cascade = timer_cycle.replace(
        "    presses = presses + 1",
        "    presses = presses + 1\n    armed = true",
    );
    let query_timer = timer_gates.replace(
        "when armed",
        r#"when searchParam(top(nav), "run") == "yes""#,
    );
    let query_timer_seed = query_timer.replace(r#"== "yes""#, r#"== "no""#);
    let publish = |name: &str, development: bool, expected: Option<bool>| {
        let mode = if development { "dev" } else { "release" };
        let publication = out.join(mode).join(name);
        let built = exact_static_web::build_with_cold_entries(
            &super::publication(&app, &publication, development),
            exact_static_web::ColdEntries::CompareDeferred,
        );
        assert_eq!(built.exit_code, 0, "{publication:?}: {:?}", built.findings);
        assert!(publication.join("index.html").is_file(), "{publication:?}");
        if development && name == "stack-pane" {
            // Only the two files, plan and mode contribute here. This app has no
            // assets, Wasm, session selection, delivery, agent manifest or fragment.
            let mut inputs = b"exact-static-web-v1\0".to_vec();
            for part in ["app.contract", stack, "app.json", manifest] {
                inputs.extend((part.len() as u64).to_le_bytes());
                inputs.extend(part.as_bytes());
            }
            let plan = contract::compile_path(&contract_path).unwrap();
            inputs.extend(plan.encode());
            inputs.push(u8::from(development));
            let digest = contract::plan_digest(&inputs);
            assert_eq!(
                built.receipt.input["inputs_sha256"], digest,
                "check the stack fixture inputs against the digest layout in web/src/lib.rs"
            );
            fs::write(publication.with_extension("sha256"), digest).unwrap();
        }
        let regions = &built.result["regions"];
        let split = regions["continuation"].is_string();
        if let Some(expected) = expected {
            assert_eq!(
                split, expected,
                "{publication:?}: unexpected region selection"
            );
        }
        if split {
            fs::write(
                publication.join("matrix-regions.json"),
                serde_json::to_vec(regions).unwrap(),
            )
            .unwrap();
            if name.starts_with("split") && !development {
                for path in [&regions["continuation"], &regions["templates"]["other"]] {
                    let path = path.as_str().unwrap().strip_prefix('/').unwrap();
                    assert!(publication.join(path).is_file(), "missing region {path}");
                }
            }
        }
    };
    macro_rules! fixture {
        ($name:literal) => {
            ($name, include_str!(concat!($name, ".contract")))
        };
    }
    for (name, source) in [
        ("ready", ready),
        ("closed", &closed),
        ("ready-sensitive", &sensitive_ready),
        ("many-sensitive", &sensitive_many),
        ("ready-double", &double),
        ("many", &many),
        ("mounted-ready", &mounted),
        ("mounted-many", &mounted_many),
        ("split", split),
        ("split-popover", &popover),
        ("split-sensitive", &split_sensitive),
        ("split-scroll", &cold),
        ("split-marker", &split_marker),
        ("split-visit-derived", &cold_visit_graph),
        ("split-visit-password", cold_visit),
        ("split-visit-computed-type", &kind),
        ("split-visit-computed-autocomplete", &fill),
        (
            "entry-visit-reload",
            include_str!("cold-visit-reload.contract"),
        ),
        ("cold-computed-route", &cold_computed_route),
        ("cold-fragment-unrelated", cold_fragment),
        ("cold-fragment-encoded", &encoded_fragment),
        ("cold-fragment-raw", &raw_fragment),
        ("cold-fragment-local", &local_fragment),
        ("split-cold-validation", cold_validation),
        ("entry-router-validation", router_validation),
        ("entry-detail-router", detail_router),
        ("entry-detail-router-seed", &unsplit_detail_router),
        ("entry-detail-back", detail_back),
        ("entry-detail-push", &detail_push),
        ("entry-router-validation-seed", &refusing_router_validation),
        ("split-cold-timer", cold_timer),
        (
            "split-cold-timer-many",
            &cold_timer.replace("range(8)", "range(64)"),
        ),
        ("entry-timer-self", timer_gates),
        ("entry-timer-many", &many_timer_gates),
        ("entry-timer-cycle", timer_cycle),
        ("entry-timer-cascade", &timer_cascade),
        ("entry-timer-query", &query_timer),
        ("entry-timer-query-seed", &query_timer_seed),
        ("cold-whole-validation", &whole_validation),
        ("window", &window),
        ("window-many", &window_many),
        ("recreated", &recreated),
        ("linked", &linked),
        ("shared-pane", &shared),
        ("fragment-tabs", &fragment),
        ("short-document", &shorten),
        ("covered-changes", &coverage),
        ("stack-pane", stack),
        ("plain", "component Plain:\n  view:\n    text \"Hello\"\n"),
        (
            "scalar",
            include_str!("../../../apps/web-fixture/routes/gates/app.contract"),
        ),
        ("scalar-pop", scalar),
        ("whole", whole),
        ("saved-push", &saved_push),
        ("saved-replace", &saved_replace),
        ("private", include_str!("history-commits-private.contract")),
        ("scalar-object", &object),
        ("scalar-marker", &marker),
        ("scalar-password", password),
        ("scalar-password-ordinary", &ordinary_password),
        ("scalar-password-many", &password_many),
        fixture!("visit-write-graph"),
        ("visit-computed-type", &computed_type),
        ("visit-keyed-records", &keyed),
        ("private-paths-stack", paths),
        ("private-paths-focus", &paths_focus),
        ("private-paths-ordinary", &paths_ordinary),
        ("private-paths-earlier", &paths_earlier),
        ("private-paths-tabs", &paths_tabbed),
        ("private-paths-standalone-tabs", &paths_standalone_tabs),
        ("private-paths-replacement", &paths_replacement),
        ("private-paths-changed-visit", &paths_changed_visit),
        ("private-paths-windowed", &paths_windowed),
        ("private-paths-legacy", &paths_legacy),
        ("private-paths-fetched", &paths_fetched),
        fixture!("private-windowed-row"),
        fixture!("private-ordinary-row"),
        fixture!("private-scroll-key-row"),
        fixture!("private-change-value-row"),
        ("scalar-password-resource-body", &resource_body),
        ("expanded-password", expanded),
    ]
    .into_iter()
    .chain(
        variants
            .iter()
            .map(|(name, source)| (name.as_str(), source.as_str())),
    ) {
        fs::write(&contract_path, source).unwrap();
        for development in [true, false] {
            let expected =
                (!name.starts_with("entry-")).then_some(name.starts_with("split") && !development);
            publish(name, development, expected);
        }
    }
    let restore = include_str!("history-restore.contract");
    let start = "        if panes:\n";
    let end = "        if rows:\n          for";
    let (head, rest) = restore.split_once(start).unwrap();
    let (pane, tail) = rest.split_once(end).unwrap();
    let second = pane.replace("testId=\"scroll\"", "testId=\"scroll-2\"");
    let layouts = [
        String::new(),
        format!("{start}{pane}"),
        format!("{start}{pane}{second}"),
    ];
    let mut accepted = 0;
    for (panes, body) in layouts.iter().enumerate() {
        for size in [24, 192] {
            let source =
                format!("{head}{body}{end}{tail}").replace(small, &format!("range({size})"));
            let whole = source.replace(" render=request", " render=build");
            for (development, split) in [(true, false), (false, false), (false, true)] {
                fs::write(&contract_path, if split { &source } else { &whole }).unwrap();
                let name = format!("restore-{}-{panes}-{size}", u8::from(split));
                publish(&name, development, Some(split));
                accepted += 1;
            }
        }
    }
    assert_eq!(accepted, 18);
    let restore = restore.replace(" render=request", " render=build");
    let pane = second.replace(
        "height=2400 min-height=2400",
        "height=2400 min-height=2400 width=1200",
    );
    let recovery = restore
        .replace("  state panes = true", "  state panes = true\n  state first = true")
        .replace(
            "  action follow",
            "  action toggleFirst:\n    first = !first\n  action follow",
        )
        .replace(
            "      if top(nav).name == \"home\":",
            "      button press=toggleFirst testId=\"first\":\n        text \"First pane\"\n      link href=\"#anchor\" testId=\"fragment\":\n        text \"Fragment\"\n      text \"Anchor\" id=\"anchor\"\n      text \"if(!published||traversing||publishing)return;const focus= /*restore-scroll*/\" testId=\"scroll-marker\"\n      if top(nav).name == \"home\":",
        )
        .replace(start, &format!("{start}{pane}        if first:\n"))
        .replace("height=2400 min-height=2400 testId=", "height=2400 min-height=2400 width=1200 testId=");
    fs::write(&contract_path, recovery).unwrap();
    for (mode, development) in [("dev", true), ("release", false)] {
        let publication = out.join(mode).join("scroll-recovery");
        super::publish(&app, &publication, development);
        assert!(publication.join("index.html").is_file());
    }
}
