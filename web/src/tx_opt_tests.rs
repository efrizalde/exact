fn build_app(
    manifest: &str,
    source: &str,
    development: bool,
) -> (tempfile::TempDir, exact_op::Envelope) {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    std::fs::write(dir.path().join("app.json"), manifest).unwrap();
    std::fs::write(dir.path().join("app.contract"), source).unwrap();
    let res = crate::build_unmeasured(&crate::Build {
        app: dir.path().into(),
        out,
        development,
        fragment: None,
    });
    (dir, res)
}

fn doc_script(dir: &std::path::Path, rel_html: &str) -> (String, String) {
    let html = std::fs::read_to_string(dir.join("out").join(rel_html)).unwrap();
    let mut js = html.clone();
    if let Some(rel) = html
        .split("src=\"/")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .filter(|s| s.starts_with("regions/"))
    {
        js.push_str(&std::fs::read_to_string(dir.join("out").join(rel)).unwrap());
    }
    (html, js)
}

#[test]
fn seeded_tx_single_session_fact_unblocks_workspace_pruning() {
    let items: String = (0..40)
        .map(|i| {
            format!(
                "Task(id=\"t{i}\", title=\"Task number {i} for workspace board\", done={})",
                i % 3 == 0
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let pad: String = (0..45)
        .map(|i| format!("      text \"Stat {i}\"\n"))
        .collect();
    let src = format!(
        concat!(
            "type Task = {{\n",
            "  id: string,\n",
            "  title: string,\n",
            "  done: bool,\n}}\n\n",
            "fn seedTasks() -> Task[] = [{items}]\n\n",
            "component App\n",
            "  state query: string = \"\"\n",
            "  state onlyOpen: bool = false\n",
            "  derive catalog = seedTasks()\n",
            "  derive shown = catalog.filter(t => !onlyOpen || !t.done)\n",
            "  action toggleOpen\n",
            "    onlyOpen = !onlyOpen\n",
            "  action setQuery(v: string)\n",
            "    query = v\n",
            "  view\n",
            "    column\n",
            "{pad}",
            "      input type=\"text\" value=query input=setQuery aria-label=\"Filter\"\n",
            "      button press=toggleOpen\n",
            "        text (onlyOpen ? \"Open\" : \"All\")\n",
            "      for t in shown key=t.id\n",
            "        text t.title\n",
        ),
        items = items,
        pad = pad,
    );
    let manifest = r#"{"name":"Board","app":{"id":"test.board","name":"Board"}}"#;
    let (dir, built) = build_app(manifest, &src, false);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let (_, rel_js) = doc_script(dir.path(), "index.html");
    for dead in [
        "function deliver(",
        "function land(",
        "function decodeReply(",
        "function send(",
        "function carry(",
    ] {
        assert!(
            !rel_js.contains(dead),
            "single-route release build must prune {dead} via release_single_session"
        );
    }
    assert!(
        rel_js.contains("empty=!parent.firstElementChild;")
            && rel_js.contains("for(const name in row.attrs)")
            && !rel_js.contains("JSON.parse(parentKey"),
        "single-route release build must specialize patch() and each keys via release_single_session"
    );
    // Seeded check: development build disables release_single_session and keeps unspecialized patch.
    let (dev_dir, dev_built) = build_app(manifest, &src, true);
    assert_eq!(dev_built.exit_code, 0, "{:?}", dev_built.findings);
    let (_, dev_js) = doc_script(dev_dir.path(), "index.html");
    assert!(
        !dev_js.contains("empty=!parent.firstElementChild;"),
        "development build must NOT enable release_single_session specialization"
    );
}

#[test]
fn seeded_tx_zero_request_routed_prunes_delivery_and_each() {
    let base_src = concat!(
        "routes nav\n",
        "  home \"/\" render=build\n",
        "  pricing \"/pricing\" render=build\n",
        "  notfound render=build\n\n",
        "component App\n",
        "  state annual: bool = false\n",
        "  action toggle\n",
        "    annual = !annual\n",
        "  action follow(url: string)\n",
        "    nav = replace(nav, url)\n",
        "  view\n",
        "    column navigationKey=`${top(nav).id}` navigate=follow\n",
        "      link href=\"/\"\n",
        "        text \"Home\"\n",
        "      link href=\"/pricing\"\n",
        "        text \"Pricing\"\n",
        "      if top(nav).name == \"home\"\n",
        "        h1 \"Landing\"\n",
        "      elif top(nav).name == \"pricing\":\n",
        "        column\n",
        "          h1 \"Pricing\"\n",
        "          button press=toggle testId=\"bill-btn\"\n",
        "            text (annual ? \"$19/mo\" : \"$24/mo\")\n",
        "      else\n",
        "        text \"404\"\n",
    );
    let manifest = r#"{"name":"Site","app":{"id":"test.site","name":"Site"}}"#;
    let (dir, built) = build_app(manifest, base_src, false);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let (_, pricing_js) = doc_script(dir.path(), "pricing/index.html");
    for dead in [
        "resources:resources.map",
        "mutations:mutations.map",
        "ended=new Set()",
        "sequence=saved.sequence",
        "function deliver(",
        "function land(",
        "function decodeReply(",
        "function send(",
        "function carry(",
        "function scan(",
        "function schedule(",
        "function each(",
    ] {
        assert!(
            !pricing_js.contains(dead),
            "zero-request routed pricing page without `for` must prune {dead}"
        );
    }
    // Seeded mutation: adding a `for` loop restores `function each(`.
    let with_for = base_src.replace(
        "          h1 \"Pricing\"\n",
        "          h1 \"Pricing\"\n          for label in [\"Pro\", \"Team\"] key=label\n            text label\n",
    );
    let (for_dir, for_built) = build_app(manifest, &with_for, false);
    assert_eq!(for_built.exit_code, 0, "{:?}", for_built.findings);
    let (_, for_js) = doc_script(for_dir.path(), "pricing/index.html");
    assert!(
        for_js.contains("function each("),
        "seeded `for` loop must retain `function each(`"
    );
}

#[test]
fn seeded_tx_tx_wake_floor_interactive_vs_content() {
    let home_pad: String = (0..35)
        .map(|i| format!("          text \"Feature {i} description block for storefront route\"\n"))
        .collect();
    let about_pad: String = (0..35)
        .map(|i| format!("          text \"Story paragraph {i} about our team and craft\"\n"))
        .collect();
    let src = format!(
        concat!(
            "routes nav\n",
            "  home \"/\" render=build\n",
            "  about \"/about\" render=build\n",
            "  pricing \"/pricing\" render=build\n",
            "  notfound render=build\n\n",
            "component App\n",
            "  state count: number = 0\n",
            "  state annual: bool = false\n",
            "  action add\n",
            "    count = count + 1\n",
            "  action toggle\n",
            "    annual = !annual\n",
            "  action follow(url: string)\n",
            "    nav = go(nav, url)\n",
            "  view\n",
            "    column navigationKey=`${{top(nav).id}}` navigate=follow\n",
            "      header\n",
            "        link href=\"/\"\n",
            "          text \"Home\"\n",
            "        link href=\"/about\"\n",
            "          text \"About\"\n",
            "        link href=\"/pricing\"\n",
            "          text \"Pricing\"\n",
            "        text `Cart (${{count}})`\n",
            "      if top(nav).name == \"home\"\n",
            "        column\n",
            "{home_pad}",
            "          button press=add\n",
            "            text \"Add Item\"\n",
            "      if top(nav).name == \"about\"\n",
            "        column\n",
            "          h1 \"About Story\"\n",
            "{about_pad}",
            "      if top(nav).name == \"pricing\"\n",
            "        column\n",
            "          h1 \"Pricing\"\n",
            "          button press=toggle\n",
            "            text (annual ? \"Annual\" : \"Monthly\")\n",
            "      if top(nav).name == \"notfound\"\n",
            "        text \"404\"\n",
        ),
        home_pad = home_pad,
        about_pad = about_pad,
    );
    let manifest = r#"{"name":"Wake","app":{"id":"test.wake","name":"Wake"}}"#;
    let (dir, built) = build_app(manifest, &src, false);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    assert!(
        built.result.get("regions").is_some(),
        "fixture must activate tx_split"
    );
    const WAKE_DOOR: &str = "verifiedRegion(e[0].slice(1),e[1])";
    let (pricing_html, _) = doc_script(dir.path(), "pricing/index.html");
    assert!(
        !pricing_html.contains(WAKE_DOOR),
        "interactive `/pricing` below 16 KB floor must stay 0-RTT inline"
    );
    // Directly exercise the tx_wake 16 KB interactive floor vs handler-free content route:
    // on the exact same < 16 KB cold document, `has_cold_handlers = true` stays 0-RTT inline
    // while `has_cold_handlers = false` stays dormant on tx_wake, and padding >= 16 KB wakes.
    let compiled = contract::compile(&src).unwrap();
    let plan = crate::plan::Plan::new(&compiled);
    let integrity = std::collections::BTreeMap::from([(
        "/regions/nav.js".to_owned(),
        "sha256-test".to_owned(),
    )]);
    let mut files = std::collections::BTreeMap::new();
    let doc_interactive = crate::region_tx::TxDoc {
        url: "/pricing".into(),
        file: "pricing/index.html".into(),
        route_name: "pricing".into(),
        has_inline_tabs: false,
        has_reactive_each: false,
        has_cold_handlers: true,
    };
    assert!(
        crate::tx_wake::maybe_defer_boot(
            &plan,
            true,
            &doc_interactive,
            &pricing_html,
            &integrity,
            &mut files,
        )
        .unwrap()
        .is_none(),
        "interactive route < 16 KB must stay 0-RTT inline"
    );
    let doc_content = crate::region_tx::TxDoc {
        has_cold_handlers: false,
        ..doc_interactive.clone()
    };
    assert!(
        crate::tx_wake::maybe_defer_boot(
            &plan,
            true,
            &doc_content,
            &pricing_html,
            &integrity,
            &mut files,
        )
        .unwrap()
        .is_some(),
        "handler-free content route must stay dormant on tx_wake even below 16 KB"
    );
    // Seeded mutation: growing the interactive route's boot script >= 16 KB enables tx_wake.
    let pad_js = " ".repeat(16_500);
    let large_html =
        pricing_html.replacen("coldPatch=true", &format!("coldPatch=true;{pad_js}"), 1);
    assert!(
        crate::tx_wake::maybe_defer_boot(
            &plan,
            true,
            &doc_interactive,
            &large_html,
            &integrity,
            &mut files,
        )
        .unwrap()
        .is_some(),
        "interactive route >= 16 KB must still extract to tx_wake"
    );
}

#[test]
fn defer_nav_and_tx_wake_admit_static_pages_param_routes() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("dist");
    let menu_json: String = (0..24)
        .map(|i| {
            format!(
                r#"{{"id":"d{i}","name":"Wood-Fired Dish Number {i} with Fresh Basil and Sea Salt"}}"#
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    std::fs::write(
        dir.path().join("items.json"),
        format!(r#"{{"slugs":["downtown","mission"],"menu":[{menu_json}]}}"#),
    )
    .unwrap();
    let src = r#"type Dish = {
  id: string,
  name: string,
}

type Data = {
  slugs: string[],
  menu: Dish[],
}

data d: Data from "./items.json"

routes nav:
  home "/" render=build
  order "/order" render=build
  location "/locations/:slug" render=build pages=d.slugs
  notfound render=build

component App:
  state email = ""
  state filter = ""

  action follow(url: string):
    nav = go(nav, url)

  action editEmail(v: string):
    email = v

  action editFilter(v: string):
    filter = v

  derive current = top(nav)
  derive filtered = d.menu.filter(x => filter == "" || x.name.includes(filter))

  view:
    view navigationKey=`${current.id}` navigate=follow:
      if current.name == "home":
        column:
          text "HOME"
          input type="email" aria-label="Email" value=email input=editEmail
          for s in d.slugs key=s:
            link href=path("location", s):
              text s
      elif current.name == "order":
        column:
          text "ORDER"
          input type="text" aria-label="Filter" value=filter input=editFilter
          for m in filtered key=m.id:
            text m.name
      elif current.name == "location":
        column:
          text current.params.slug
      else:
        text "404"
"#;
    std::fs::write(
        dir.path().join("app.json"),
        r#"{"name":"PagesTest","app":{"id":"com.example.pages","name":"PagesTest"}}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("app.contract"), src).unwrap();
    let built = crate::build_unmeasured(&crate::Build {
        app: dir.path().into(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let loc_html = std::fs::read_to_string(out.join("locations/downtown/index.html")).unwrap();
    assert!(
        !loc_html.contains("<script"),
        "static pages= route must ship 0 B JS"
    );
    let home_html = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        home_html.contains("<script type=\"importmap\">")
            && !home_html.contains("function routeMove("),
        "cold / must defer router nav and activate tx_wake alongside static pages= route; regions={:?} has_im={} has_rm={}",
        built.result.get("regions"),
        home_html.contains("<script type=\"importmap\">"),
        home_html.contains("function routeMove(")
    );
    let order_html = std::fs::read_to_string(out.join("order/index.html")).unwrap();
    assert!(
        order_html.contains("urlEncode") && order_html.contains("/locations/downtown"),
        "cold /order must include urlEncode and static pages in regionUrlMap"
    );
}

#[test]
fn tx_split_prunes_unused_data_record_fields_per_route_while_preserving_sibling_templates() {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("dist");
    let menu_json: String = (0..24)
        .map(|i| {
            format!(
                r#"{{"id":"m{i}","name":"Wood-Fired Dish {i} with Fresh Herbs and Olive Oil"}}"#
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let faq_json: String = (0..6)
        .map(|i| {
            format!(
                r#"{{"q":"CATERING_FAQ_SENTINEL_{i}","a":"Full catering details for group {i}."}}"#
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    std::fs::write(
        dir.path().join("store.json"),
        format!(r#"{{"menu":[{menu_json}],"faqs":[{faq_json}]}}"#),
    )
    .unwrap();
    let src = r#"type Dish = {
  id: string,
  name: string,
}

type Faq = {
  q: string,
  a: string,
}

type Store = {
  menu: Dish[],
  faqs: Faq[],
}

data store: Store from "./store.json"

routes nav:
  order "/" render=build
  catering "/catering" render=build
  notfound render=build

component App:
  state filter = ""
  state openIdx = 0

  action follow(url: string):
    nav = go(nav, url)

  action editFilter(v: string):
    filter = v

  action pickFaq(i: number):
    openIdx = i

  derive current = top(nav)
  derive filtered = store.menu.filter(x => filter == "" || x.name.includes(filter))

  view:
    view navigationKey=`${current.id}` navigate=follow:
      if current.name == "order":
        column:
          text "ORDER_PAGE"
          input type="text" aria-label="Filter" value=filter input=editFilter
          for m in filtered key=m.id:
            text m.name
          link href=path("catering"):
            text "Catering"
      elif current.name == "catering":
        column:
          text "CATERING_PAGE"
          for f, i in store.faqs key=f.q:
            button press=pickFaq(i):
              text f.q
            if openIdx == i:
              text f.a
      else:
        text "404"
"#;
    std::fs::write(
        dir.path().join("app.json"),
        r#"{"name":"PruneTest","app":{"id":"com.example.prune","name":"PruneTest"}}"#,
    )
    .unwrap();
    std::fs::write(dir.path().join("app.contract"), src).unwrap();
    let built = crate::build_unmeasured(&crate::Build {
        app: dir.path().into(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let order_html = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(
        order_html.contains("Wood-Fired Dish 0") && !order_html.contains("CATERING_FAQ_SENTINEL_0"),
        "cold /order must keep menu and prune unused faqs field from data constant"
    );
    let regions = built.result.get("regions").expect("tx_split regions");
    let cat_tpl_path = regions["templates"]["catering"]
        .as_str()
        .unwrap()
        .trim_start_matches('/');
    let cat_tpl = std::fs::read_to_string(out.join(cat_tpl_path)).unwrap();
    assert!(
        cat_tpl.contains("CATERING_FAQ_SENTINEL_0") && !cat_tpl.contains("Wood-Fired Dish 0"),
        "lazy /catering template must retain faqs locally and prune unused menu field"
    );
}

const DIALOG_COPIES: &str = include_str!("../tests/fixtures/dialog-copy.contract");

#[test]
fn cold_patch_skips_plans_with_scoped_ids() {
    let manifest =
        r#"{"name":"DialogCopy","app":{"id":"com.example.dialogcopy","name":"DialogCopy"}}"#;
    let (dir, built) = build_app(manifest, DIALOG_COPIES, false);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let (html, _) = doc_script(dir.path(), "index.html");
    assert!(
        !html.contains("coldPatch=true"),
        "scoped_ids plans must not enable coldPatch attribute skipping"
    );
    assert!(
        html.contains("adopt(r,view())"),
        "scoped_ids plans must adopt and stamp runtime instance_id attributes at boot"
    );
}

#[test]
fn cold_dialog_copies_read_their_own_enclosing_frame() {
    let source = DIALOG_COPIES
        .replace(
            "state cleared = false",
            r#"state cleared = prefix == "panes-workspace""#,
        )
        .replace(
            "state count = 0",
            r#"state count = prefix == "panes-workspace" ? 3 : 0"#,
        );
    let plan = contract::compile(&source).unwrap();
    let snapshot = crate::projection::boot(plan, "/").unwrap();
    for (id, expected) in [
        ("panes-workspace-count", "3"),
        ("panes-workspace-draft", "cleared"),
        ("panes-activity-count", "0"),
        ("panes-activity-draft", "draft"),
    ] {
        let views = snapshot.find_views_by_test_id(id);
        assert_eq!(views.len(), 1, "{id}");
        let view = snapshot.view_node(views[0]).unwrap();
        assert_eq!(
            view.props.str(exact_kernel_style::PropId::Text),
            Some(expected),
            "{id}"
        );
    }
}

#[test]
fn published_component_arms_use_their_lexical_option_and_row_bindings() {
    let source = r#"
type Entry = { name: string }
source loadList() -> Entry[]:
  url "http://127.0.0.1:9991/rows"
source loadRecord() -> Entry:
  url "http://127.0.0.1:9991/row"
source saveRecord() -> Entry:
  url "http://127.0.0.1:9991/save"
  method "POST"

component App:
  resource loaded = loadList() as shape Entry[] else empty()
  resource record = loadRecord() as shape Entry else empty(name="")
  mutation saved as shape Entry
  state compare = false
  state rows = [Entry(name="Current")]
  action save:
    send saved = saveRecord()
  action change:
    compare = true
  view:
    column:
      text loaded.length
      text record.name
      button "Save" press=save
      button "Compare" press=change
      Detail(line=Entry(name="Baseline"), previous=none)
      for line in rows key=line.name:
        Detail(line=line, previous=(compare ? some(Entry(name="Prior")) : none))

component Detail(line: Entry, previous: Entry?):
  view:
    column:
      match previous:
        some(old):
          if old.name != line.name:
            text `${old.name} → ${line.name}`
          for entry, index in [old, line] key=entry.name:
            text `${index + 1} ${entry.name}`
        none:
          text "No earlier value"
"#;
    let manifest = r#"{"name":"Compare","app":{"id":"test.compare","name":"Compare"}}"#;
    let (dir, built) = build_app(manifest, source, false);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let (_, js) = doc_script(dir.path(), "index.html");
    assert!(js.contains("function _c0(k,$p)"));
    assert!(js.contains("equal(v1[0],$p[0][0])"));
    assert_eq!(js.matches(crate::derive::equality()).count(), 1);
    assert!(js.contains("const $p=env.at(-2);const v1=env.at(-1);"));
    // Only the inner item and index are read. Keep their offsets in the full frame.
    assert!(js.contains("{const v2=env.at(-2);const x2=env.at(-1);"));
    assert!(
        js.contains("String((x2+1))") || js.contains("String((x2 + 1))"),
        "the keyed child must read its named index frame"
    );
}

#[test]
fn fixed_height_button_can_own_a_static_range_label() {
    let base = include_str!("../tests/workloads/routes.contract");
    let source = base.replace(
        "      button press=open testId=\"open\"\n        text \"Open\"",
        "      scroll height=120\n        for i in range(48) key=i\n          button press=open height=30 flex-shrink=0 testId=`row-${i}` aria-label=\"Open & read\"\n            text `Item ${i}`",
    );
    let label = "`Item ${i}`";
    for (from, to, plain) in [
        (label, label, true),
        (label, "\"\"", false),
        (label, "\"   \"", false),
        (label, "`日本語 & café مرحبا 123 אבג ${i}`", false),
        (label, "`Item ${i} (${count})`", false),
        (label, "`Item ${i}` font-weight=700", false),
        (label, "`Item ${i}` testId=`label-${i}`", false),
        ("height=30", "", false),
        ("height=30", "height=0", false),
        ("height=30", "height=30 width=60", false),
        ("height=30", "height=(i + 30)", false),
    ] {
        let page = crate::expr_tests::build(&source.replace(from, to)).unwrap();
        let (html, script) = page.split_once("<script>").unwrap();
        assert!(html.contains("aria-label=\"Open &amp; read\""));
        assert!(html.contains("data-testid=\"row-47\""));
        assert_eq!(html.contains("<button data-k=\"n4\" "), !plain);
        assert_eq!(
            html.contains("data-testid=\"row-47\">Item 47</button>"),
            plain
        );
        assert_eq!(script.contains("key:'n5'+k"), !plain);
    }
}

#[test]
fn seeded_large_range_shares_the_parent_binding_cache() {
    let manifest = r#"{"name":"Rows","app":{"id":"test.rows","name":"Rows"}}"#;
    let base = include_str!("../tests/workloads/routes.contract");
    for (count, development, live) in [
        (48, false, false),
        (47, false, false),
        (48, true, false),
        (48, false, true),
        (47, false, true),
        (48, true, true),
    ] {
        let source = base.replace(
            "      button press=open testId=\"open\"\n        text \"Open\"",
            &format!(
                "      scroll testId=\"master\" height=120\n        for i in range({count}) key=i\n          button press=open testId=`open-${{i}}`\n            text `Item ${{i}}`"
            ),
        );
        let source = if live {
            source.replace("Item ${i}", "Item ${i}, count ${count}")
        } else {
            source
        };
        let (dir, result) = build_app(manifest, &source, development);
        assert_eq!(result.exit_code, 0, "{:?}", result.findings);
        let (html, script) = doc_script(dir.path(), "index.html");
        assert!(html.contains("open-46"));
        // A route list without an outlet cannot cover a pane.
        for step in ["[data-route-pane", "if(row.inert!==undefined)"] {
            assert!(!script.contains(step), "unused pane code: {step}");
        }
        assert!(script.contains("kept('n3'"), "the outer list owns its rows");
        let fixed = !development && count >= 48;
        assert_eq!(script.contains("kept('n4'"), !fixed);
        assert!(script.contains("key:'n4'+k,attrs:{"));
        assert_eq!(
            script.matches("Object.freeze({})").count(),
            usize::from(fixed)
        );
        for step in [
            "parent.localName==='button'&&parent.childElementCount===1?[parent.firstElementChild]:parent.children",
            "if(row.key.includes('['))node.setAttribute('data-k',row.key);",
            "node._k=row.key;node.setAttribute('data-k',row.key);",
            "node._door=pressDoor.bind(node);",
            "if(fresh)node.textContent=value;else{node._text??=node.firstChild;",
            "function pressDoor(e){return r.contains(this)&&this._press?this._press(e):'Dropped'}",
            "key:'n5'+k,attrs:j",
        ] {
            assert_eq!(
                script.contains(step),
                fixed,
                "{count} rows, development={development}, {step}"
            );
        }
        for step in [
            "rows.length===1&&!(cursor=parent.firstElementChild).nextElementSibling&&cursor._k===rows[0].key",
            "const press=rows[0].press;if(!press)return;",
            "if(!node||node._k!==row.key||row.press!==press)return;",
            "nodes.push(node);node=node.nextElementSibling;}if(!node)return nodes;",
            "rows.length>1&&(ordered=buttonOrder(cursor=parent.firstElementChild,rows))",
            "node=old?old.get(row.key):ordered?ordered[coldIdx++]:cursor;fresh=!node;old?.delete(row.key);",
            "if(!old)node._k=row.key;",
        ] {
            assert_eq!(
                script.contains(step),
                fixed && live,
                "{count} rows, development={development}, live={live}, {step}"
            );
        }
    }
}
