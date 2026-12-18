use exact_static_web::{build, build_with_cold_entries, Build, ColdEntries};
use std::{fs, process::Command};

fn fixture(source: &str) -> (tempfile::TempDir, Build) {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fs::create_dir(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"name":"Test","app":{"id":"dev.exact.test","name":"Test"}}"#,
    )
    .unwrap();
    fs::write(app.join("app.contract"), source).unwrap();
    let request = Build {
        app,
        out: temp.path().join("site"),
        development: false,
        fragment: None,
    };
    (temp, request)
}

fn run_bun(script: &str) {
    let out = Command::new("bun").args(["-e", script]).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn href_refuses_unsafe_urls_across_svg_and_live_publications() {
    let build_app = |source: &str| {
        let (_dir, request) = fixture(source);
        let result = build(&request);
        let html = result
            .exit_code
            .eq(&0)
            .then(|| fs::read_to_string(request.out.join("index.html")).unwrap());
        (result, html)
    };

    let (svg_bad, _) = build_app(
        "component App:\n  view:\n    svg viewBox=\"0 0 10 10\":\n      use href=\"javascript:alert(1)\"\n",
    );
    assert_ne!(
        svg_bad.exit_code, 0,
        "static SVG use href must refuse javascript:"
    );

    let (routed_arm_bad, _) = build_app(
        "routes nav:\n  home \"/\" render=build:\n    other \"/other\" render=request\ncomponent App:\n  view:\n    column:\n      if top(nav).name == \"other\":\n        link href=\"javascript:alert(1)\":\n          text \"Bad\"\n      else:\n        link href=\"/other\":\n          text \"Other\"\n",
    );
    assert_ne!(
        routed_arm_bad.exit_code, 0,
        "live routed literal href must refuse javascript:"
    );

    let (non_routed, non_routed_html) = build_app(
        "type Item = {\n  url: string,\n}\nsource load() -> Item:\n  url \"https://example.invalid/item\"\ncomponent App:\n  resource item = load() as shape Item else empty()\n  view:\n    link href=item.url:\n      text \"Open\"\n",
    );
    assert_eq!(non_routed.exit_code, 0, "{:?}", non_routed.findings);
    let non_routed_html = non_routed_html.unwrap();
    assert!(
        non_routed_html.contains("function $href("),
        "{non_routed_html}"
    );
    assert!(non_routed_html.contains("href:$href("), "{non_routed_html}");

    let (routed_dyn, routed_html) = build_app(
        "routes nav:\n  home \"/\" render=build:\n    other \"/other\" render=request\ncomponent App:\n  state count = 0\n  action inc:\n    count = count + 1\n  view:\n    column:\n      button press=inc:\n        text `${count}`\n      link href=searchParam(top(nav), \"next\"):\n        text \"Next\"\n",
    );
    assert_eq!(routed_dyn.exit_code, 0, "{:?}", routed_dyn.findings);
    let routed_html = routed_html.unwrap();
    assert!(routed_html.contains("function routeHref("), "{routed_html}");

    let (_, href_fn) = non_routed_html.split_once("function $href(").unwrap();
    let href_rt = format!(
        "function $href({}}}",
        href_fn.split_once("return s;}").unwrap().0.to_owned() + "return s;"
    );
    let route_rt = exact_static_web::sanitize::route_href_runtime_js(&[]);
    let frag_rt = exact_static_web::sanitize::fragment_href_runtime_js(&[]);
    run_bun(&format!(
        r#"
        const routeURL = raw => ({{ url: raw }});
        {href_rt}
        {route_rt}
        const plainRouteHref = routeHref;
        const fragRouteHref = (() => {{ {frag_rt} return routeHref; }})();
        const bad = [
          'javascript:alert(1)',
          '  JaVaScRiPt:alert(1)',
          'javascript:alert(1)#x',
          'data:text/html,<script>alert(1)</script>',
          'vbscript:msgbox(1)',
          'https://example.com\n',
          '#frag\nnext',
          '/ok\x00'
        ];
        for (const [name, fn] of [['$href', $href], ['routeHref', plainRouteHref], ['fragmentRouteHref', fragRouteHref]]) {{
          for (const input of bad) {{
            let threw = false;
            try {{ fn(input); }} catch {{ threw = true; }}
            if (!threw) throw Error(`${{name}} accepted unsafe URL: ${{JSON.stringify(input)}}`);
          }}
          for (const input of ['/path', '#frag', 'https://example.com/a#b', 'mailto:user@example.com', 'tel:+15551234567']) {{
            if (fn(input) !== input) throw Error(`${{name}} altered safe URL ${{input}}`);
          }}
        }}
        "#
    ));
}

#[test]
fn inline_script_and_style_escape_raw_text_breakout() {
    let markdown = r#"type Note = { title: string }
source load() -> Note:
  url "https://example.invalid/note"
component App:
  resource note = load() as shape Note else empty()
  view:
    column:
      text note.title
      text markup="markdown" "[read](https://example.com/?q=</script><script>alert(1)</script>)"
"#;
    let (_temp, request) = fixture(markdown);
    let built = build(&request);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(request.out.join("index.html")).unwrap();
    let script = html
        .rsplit_once("<script>")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .map(|(body, _)| body)
        .expect("live markdown emits inline script");
    assert!(script.contains("\\u003c/script>"), "{script}");
    assert!(!html.contains("<script>alert(1)</script>"), "{html}");

    let pointer = r#"type VP = { pointer: string }
component App:
  resource vp = exactViewport() as shape VP
  view:
    text "Hello" font-family=(vp.pointer == "coarse" ? "'</style><script>alert(1)</script>'" : "serif")
"#;
    let (_temp, request) = fixture(pointer);
    let built = build(&request);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(request.out.join("index.html")).unwrap();
    let style = html
        .split_once("<style>")
        .and_then(|(_, rest)| rest.split_once("</style>"))
        .map(|(body, _)| body)
        .expect("viewport.pointer emits inline style");
    assert!(style.contains("\\3c /style>"), "{style}");
    assert!(
        !html.contains("</style><script>alert(1)</script>"),
        "{html}"
    );
}

#[test]
fn cold_split_region_keeps_query_reactivity_and_canonicalizes_route_url() {
    let scalar_with_query = r#"routes nav:
  home "/" render=build:
    detail "/detail" render=request
component App:
  state count = 0
  action inc:
    count = count + 1
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow:
      if top(nav).name == "home":
        button press=inc testId="inc":
          text `${count}`
        text searchParam(top(nav), "q") testId="q"
        text top(nav).url testId="url"
        if searchParam(top(nav), "q") == "hi":
          text "Matched" testId="matched"
        link href="/detail":
          text "Detail"
      else:
        text "Detail"
"#;
    let (_dir, request) = fixture(scalar_with_query);
    let result = build_with_cold_entries(&request, ColdEntries::CompareDeferred);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let html = fs::read_to_string(request.out.join("index.html")).unwrap();
    assert!(
        html.contains("routeURL(location.pathname+location.search,true)"),
        "{html}"
    );
    assert!(
        !html.contains("routeEntry[2]=location.pathname+location.search"),
        "{html}"
    );
    assert!(html.contains("Matched"), "{html}");

    let dynamic_with_query = r#"routes nav:
  home "/" render=build:
    detail "/detail" render=request
component App:
  state open = false
  action toggle:
    open = !open
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow:
      if top(nav).name == "home":
        button press=toggle:
          text "Toggle"
        if open:
          text "Open"
        text searchParam(top(nav), "q") testId="q"
        text top(nav).url testId="url"
        link href="/detail":
          text "Detail"
      else:
        text "Detail"
"#;
    let (_dir2, request2) = fixture(dynamic_with_query);
    let result2 = build_with_cold_entries(&request2, ColdEntries::CompareDeferred);
    assert_eq!(result2.exit_code, 0, "{:?}", result2.findings);
    let html2 = fs::read_to_string(request2.out.join("index.html")).unwrap();
    assert!(
        html2.contains("routeURL(location.pathname+location.search,true)"),
        "{html2}"
    );
    assert!(
        !html2.contains("routeEntry[2]=location.pathname+location.search"),
        "{html2}"
    );

    let script = html2
        .rsplit_once("<script>")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .map(|(body, _)| body)
        .unwrap();
    let (prelude, _) = script.split_once("let d;try{d=routeURL").unwrap();
    let prelude = prelude
        .split_once("const {routeRows,")
        .map(|(_, tail)| format!("const {{routeRows,{tail}"))
        .unwrap();
    run_bun(&format!(
        r#"
        {prelude}
        const readQ = entry => (new Map(entry[2].split('?')[1]?.split('&').map(p=>p.split('=').map(decodeURIComponent))||[]).get('q')||'');
        for (const [input, wantQ, wantUrl] of [
          ['/?q=a=b', 'a=b', '/?q=a%3Db'],
          ['/?q=a?b', 'a?b', '/?q=a%3Fb'],
          ['/?utm=%ZZ&q=hi', 'hi', '/?q=hi'],
          ['/?utm=1&q=hi', 'hi', '/?q=hi'],
        ]) {{
          const d = routeURL(input, true);
          const entry = [0, d.row.name, d.url, '', paramNames.map(n => d.params[n] || ''), ''];
          if (readQ(entry) !== wantQ || entry[2] !== wantUrl) {{
            throw Error(`mismatch for ${{input}}: q=${{readQ(entry)}} url=${{entry[2]}}`);
          }}
        }}
        let refused = false;
        try {{ routeURL('/?q=%ZZ', true); }} catch {{ refused = true; }}
        if (!refused) throw Error('malformed declared query param must refuse');
        "#
    ));
}

#[test]
fn negative_folded_constants_under_sub_and_neg_parse_in_js() {
    let source = r#"type Row = { n: number }
source load() -> Row:
  url "https://expr.example/row"
component App:
  resource r = load() as shape Row else empty()
  view:
    column:
      text (r.n - "abc".indexOf("z")).toString()
      text (-"abc".indexOf("z")).toString()
      text (r.n - cos(3)).toString()
"#;
    let (_dir, request) = fixture(source);
    let built = build(&request);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(request.out.join("index.html")).unwrap();
    let script = html
        .rsplit_once("<script>")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .map(|(body, _)| body)
        .expect("live page emits script");
    assert!(!script.contains("--1"), "{script}");
    assert!(!script.contains("--0."), "{script}");
    assert!(script.contains("-(-1)"), "{script}");
    run_bun(&format!(
        "new Function({});",
        serde_json::to_string(script).unwrap()
    ));
}

#[test]
fn record_decoders_require_plain_objects_and_own_properties() {
    let publish = |source: &str, development: bool| {
        let (_dir, mut request) = fixture(source);
        request.development = development;
        let built = build(&request);
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        fs::read_to_string(request.out.join("index.html")).unwrap()
    };
    let extract_decodes = |html: &str| -> Vec<String> {
        html.split("decode:")
            .skip(1)
            .map(|after| {
                let end = [",request:", ",source:", ",gate:"]
                    .iter()
                    .filter_map(|sep| after.find(sep))
                    .min()
                    .expect("decode terminator");
                after[..end].to_owned()
            })
            .collect()
    };
    let extract_decode = |html: &str| -> String { extract_decodes(html).remove(0) };

    let span = r#"type Span = { length: number }
source load() -> Span:
  url "https://example.invalid/span"
component App:
  resource span = load() as shape Span else empty()
  view:
    text span.length.toString()
"#;
    let span_rel = publish(span, false);
    let span_dev = publish(span, true);
    assert!(span_rel.contains("function record("), "{span_rel}");
    assert!(span_dev.contains("field("), "{span_dev}");

    let empty = r#"type Empty = {}
source load() -> Empty:
  url "https://example.invalid/empty"
component App:
  resource item = load() as shape Empty else empty()
  view:
    text (failed(item) ? "bad" : "ok")
"#;
    let empty_rel = publish(empty, false);
    let empty_dev = publish(empty, true);

    let empty_tx = r#"routes nav:
  home "/" render=build:
    other "/other" render=build
type Empty = {}
source load() -> Empty[]:
  url "https://example.invalid/empties"
component App:
  resource items = load() as shape Empty[] else empty()
  action follow(url: string):
    nav = go(nav, url)
  view:
    column navigationKey=`${top(nav).id}` navigate=follow:
      text items.length.toString()
      link href="/other":
        text "Other"
"#;
    let empty_tx_rel = publish(empty_tx, false);

    let proto = r#"routes nav:
  home "/" render=build:
    other "/other" render=build
type Empty = {}
type Item = { toString: string }
type Wrap = { __proto__: Empty }
source loadItems() -> Item[]:
  url "https://example.invalid/items"
source loadWraps() -> Wrap[]:
  url "https://example.invalid/wraps"
component App:
  resource items = loadItems() as shape Item[] else empty()
  resource wraps = loadWraps() as shape Wrap[] else empty()
  action follow(url: string):
    nav = go(nav, url)
  view:
    column navigationKey=`${top(nav).id}` navigate=follow:
      text items.length.toString()
      text wraps.length.toString()
      link href="/other":
        text "Other"
"#;
    let proto_rel = publish(proto, false);
    let proto_decodes = extract_decodes(&proto_rel);
    assert_eq!(proto_decodes.len(), 2);

    let mutation_helpers = include_str!("../src/mutation.js")
        .lines()
        .filter(|l| {
            l.contains("function scalar(")
                || l.contains("function array(")
                || l.contains("function field(")
        })
        .map(|l| {
            l.replace("/*delivery{*/", "")
                .replace("/*}else{*//*}delivery*/", "")
                .replace("/*}else{*//*finite*//*}delivery*/", "")
                .replace("/*finite*/", "")
        })
        .collect::<Vec<_>>()
        .join("\n");

    run_bun(&format!(
        r#"
        const relEnv = (() => {{
          function scalar(v,t){{if(typeof v!==t||(t==='number'&&!Number.isFinite(v)))throw Error('shape');return v}}
          function array(v){{if(!Array.isArray(v))throw Error('shape');return v}}
          function record(v,f){{if(!v||typeof v!=='object'||Array.isArray(v))throw Error('shape');return f.map(([n,d])=>{{if(!Object.hasOwn(v,n))throw Error('shape');return d(v[n])}})}}
          return {{ span: {span_rel_d}, empty: {empty_rel_d} }};
        }})();
        const txEnv = (() => {{
          {mutation_helpers}
          return {{ span: {span_dev_d}, empty: {empty_dev_d}, emptyTx: {empty_tx_d}, items: {items_d}, wraps: {wraps_d} }};
        }})();
        const mustThrow = (fn, arg, needle) => {{
          try {{ fn(arg); }} catch (e) {{
            if (needle && !e.message.includes(needle)) throw Error(`expected ${{needle}}, got ${{e.message}}`);
            return;
          }}
          throw Error(`expected throw for ${{JSON.stringify(arg)}}`);
        }};
        for (const fn of [relEnv.span, txEnv.span]) {{
          mustThrow(fn, [1, 2, 3]);
          mustThrow(fn, 'error');
          mustThrow(fn, null);
          mustThrow(fn, {{}});
          if (fn({{ length: 4 }})[0] !== 4) throw Error('valid span failed');
        }}
        for (const fn of [relEnv.empty, txEnv.empty]) {{
          for (const bad of [null, [], 'x', 1]) mustThrow(fn, bad);
          if (fn({{}}).length !== 0) throw Error('valid empty failed');
        }}
        for (const bad of [null, [], 'x', 1]) mustThrow(txEnv.emptyTx, [bad]);
        if (txEnv.emptyTx([{{}}]).length !== 1) throw Error('valid emptyTx failed');
        mustThrow(txEnv.items, [{{}}], 'field `toString` is missing');
        mustThrow(txEnv.wraps, [{{}}], 'field `__proto__` is missing');
        "#,
        span_rel_d = extract_decode(&span_rel),
        span_dev_d = extract_decode(&span_dev),
        empty_rel_d = extract_decode(&empty_rel),
        empty_dev_d = extract_decode(&empty_dev),
        empty_tx_d = extract_decode(&empty_tx_rel),
        items_d = proto_decodes[0],
        wraps_d = proto_decodes[1],
    ));
}

#[test]
fn scheme_relative_and_backslash_urls_are_refused_in_emitted_docs_and_runtime_guards() {
    for bad in [
        "//evil.example/phish",
        "/\\evil.example/phish",
        "\\/evil.example/phish",
        "\\\\evil.example/phish",
    ] {
        let escaped = bad.replace('\\', "\\\\");
        let app =
            format!("component App:\n  view:\n    link href=\"{escaped}\":\n      text \"go\"\n");
        let (_dir, request) = fixture(&app);
        let result = build(&request);
        assert_ne!(
            result.exit_code, 0,
            "expected build refusal for {bad}, got exit 0"
        );
    }
    let route_href = include_str!("../src/route-href.js");
    run_bun(&format!(
        r#"
        const routeURL = u => ({{ url: u }});
        {route_href}
        for (const bad of ['//evil.example', '/\\evil.example', '\\/evil.example', '\\\\evil.example', '  //evil.example', 'javascript:alert(1)']) {{
          let threw = false;
          try {{ routeHref(bad); }} catch {{ threw = true; }}
          if (!threw) throw Error('routeHref admitted ' + JSON.stringify(bad));
        }}
        if (routeHref('/ok/path') !== '/ok/path') throw Error('valid relative path failed');
        if (routeHref('https://example.com/ok') !== 'https://example.com/ok') throw Error('valid https failed');
        "#
    ));
}

#[test]
fn inline_script_sinks_escape_comment_close_and_route_through_single_sanitizer() {
    let source = r#"type Note = { title: string }
source load() -> Note:
  url "https://example.invalid/note"
component App:
  resource note = load() as shape Note else empty()
  view:
    column:
      text note.title
      text markup="markdown" "[read](https://example.com/?q=<!--+-->+</script>)"
"#;
    let (_temp, request) = fixture(source);
    let built = build(&request);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(request.out.join("index.html")).unwrap();
    let script = html
        .rsplit_once("<script>")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .map(|(body, _)| body)
        .expect("live markdown emits inline script");
    assert!(
        !script.contains("-->"),
        "raw --> in inline script: {script}"
    );
    assert!(
        !script.contains("<!--"),
        "raw <!-- in inline script: {script}"
    );
    assert!(
        script.contains("--\\u003e"),
        "expected escaped -->: {script}"
    );
    run_bun(&format!(
        "new Function({});",
        serde_json::to_string(script).unwrap()
    ));

    // Also verify `application/json` script data (shapes.rs) round-trips backslashes, multibyte,
    // `-->`, U+2028/U+2029, and standalone `>` through the single sanitizer.
    let raw_payload = "back\\slash 😀 --> </script> a > b \u{2028}\u{2029}";
    let json_encoded = serde_json::to_string(&raw_payload).unwrap();
    let escaped_json = exact_static_web::sanitize::escape_inline_script(&json_encoded);
    assert!(!escaped_json.contains("</script>"));
    assert!(!escaped_json.contains("-->"));
    assert!(!escaped_json.contains('\u{2028}'));
    assert!(!escaped_json.contains('\u{2029}'));
    assert!(escaped_json.contains("a > b"));
    let round_tripped: String = serde_json::from_str(&escaped_json).unwrap();
    assert_eq!(round_tripped, raw_payload);

    // All inline-script emitters under web/src (recursively) must use sanitize::escape_inline_script.
    fn audit_dir(dir: &std::path::Path) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                audit_dir(&path);
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("rs") {
                continue;
            }
            if path.file_name().and_then(|n| n.to_str()) == Some("sanitize.rs") {
                continue;
            }
            let text = fs::read_to_string(&path).unwrap();
            assert!(
                !text.contains(".replace('<', \"\\\\u003c\")")
                    && !text.contains(".replace(\"<\", \"\\\\u003c\")"),
                "{} duplicates inline script escaping instead of calling sanitize::escape_inline_script",
                path.display()
            );
        }
    }
    audit_dir(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"));
}

#[test]
fn r2_041_gated_viewport_resizes_back_to_pre_gate_width_and_breakpoint() {
    let source = r#"type Window = { width: number }
component App:
  state showPanel = false
  resource measured = exactViewport() when showPanel as shape Window
  action toggle:
    showPanel = !showPanel
  view:
    column:
      button press=toggle testId="toggle":
        text "Toggle"
      text (measured.width >= 640 ? "Wide" : "Narrow") testId="band"
      text `${measured.width}` testId="width"
"#;
    let (_temp, request) = fixture(source);
    let built = build(&request);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(request.out.join("index.html")).unwrap();
    let script = html
        .rsplit_once("<script>")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .map(|(body, _)| body)
        .expect("viewport page emits activation script");
    run_bun(&format!(
        r#"
        const makeEl = (tag) => {{
          const el = {{
            tagName: tag.toUpperCase(),
            attrs: new Map(),
            dataset: {{}},
            children: [],
            parentElement: null,
            isConnected: true,
            _textContent: '',
            get firstChild() {{ return null; }},
            get firstElementChild() {{ return this.children[0] || null; }},
            get nextElementSibling() {{
              if (!this.parentElement) return null;
              const i = this.parentElement.children.indexOf(this);
              return this.parentElement.children[i + 1] || null;
            }},
            get textContent() {{ return this._textContent; }},
            set textContent(v) {{ this._textContent = String(v); }},
            getAttribute(k) {{ return this.attrs.has(k) ? this.attrs.get(k) : null; }},
            setAttribute(k, v) {{
              this.attrs.set(k, String(v));
              if (k.startsWith('data-')) {{
                const key = k.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase());
                this.dataset[key] = String(v);
              }}
            }},
            removeAttribute(k) {{ this.attrs.delete(k); }},
            insertBefore(node, ref) {{
              if (node.parentElement) {{
                const prev = node.parentElement.children.indexOf(node);
                if (prev >= 0) node.parentElement.children.splice(prev, 1);
              }}
              node.parentElement = this;
              const at = ref ? this.children.indexOf(ref) : -1;
              if (at >= 0) this.children.splice(at, 0, node);
              else this.children.push(node);
              return node;
            }},
            remove() {{
              if (!this.parentElement) return;
              const i = this.parentElement.children.indexOf(this);
              if (i >= 0) this.parentElement.children.splice(i, 1);
              this.parentElement = null;
            }},
            contains(node) {{
              let cur = node;
              while (cur) {{ if (cur === this) return true; cur = cur.parentElement; }}
              return false;
            }},
            addEventListener() {{}},
            removeEventListener() {{}},
          }};
          return el;
        }};
        const root = makeEl('body');
        const scriptEl = {{ parentElement: root, remove() {{}} }};
        const listeners = new Map();
        const rafs = [];
        globalThis.innerWidth = 800;
        globalThis.innerHeight = 600;
        globalThis.document = {{
          currentScript: scriptEl,
          createElement: makeEl,
        }};
        globalThis.addEventListener = (type, fn) => {{
          if (!listeners.has(type)) listeners.set(type, []);
          listeners.get(type).push(fn);
        }};
        globalThis.removeEventListener = () => {{}};
        globalThis.requestAnimationFrame = fn => {{ rafs.push(fn); return rafs.length; }};
        globalThis.cancelAnimationFrame = () => {{}};
        const flushResize = width => {{
          globalThis.innerWidth = width;
          for (const fn of listeners.get('resize') || []) fn();
          while (rafs.length) rafs.shift()();
        }};
        const find = (el, id) => {{
          if (el.dataset?.testid === id) return el;
          for (const c of el.children) {{ const found = find(c, id); if (found) return found; }}
          return null;
        }};
        new Function({code})();
        // Gate starts false at 800px; resize to 480px while disabled.
        flushResize(480);
        // Open gate: renders 480 / Narrow.
        find(root, 'toggle').onclick({{ stopPropagation() {{}} }});
        if (find(root, 'width').textContent !== '480' || find(root, 'band').textContent !== 'Narrow')
          throw Error('expected 480/Narrow on open, got ' + find(root, 'width').textContent + '/' + find(root, 'band').textContent);
        // Resize back to 800px (pre-gate width/class): must deliver!
        flushResize(800);
        if (find(root, 'width').textContent !== '800' || find(root, 'band').textContent !== 'Wide')
          throw Error('expected 800/Wide on return resize, got ' + find(root, 'width').textContent + '/' + find(root, 'band').textContent);
        "#,
        code = serde_json::to_string(script).unwrap()
    ));
}

#[test]
fn r2_044_cyclic_resource_gates_reject_without_hanging_across_runtimes() {
    let cases = [
        (
            "plain-self-cycle",
            false,
            r#"type Item = { title: string }
source read(id: string) -> Item:
  url "https://example.invalid/{id}"
component App:
  state armed = false
  action start:
    armed = true
  resource a = read("a") when armed && !pending(a) as shape Item else empty()
  view:
    column:
      button press=start testId="start":
        text "Start"
      text (armed ? "armed" : "idle") testId="status"
      text a.title
"#,
            true,
        ),
        (
            "tx-two-resource-cycle",
            false,
            r#"type Item = { title: string }
source read(id: string) -> Item:
  url "https://example.invalid/{id}"
source save() -> Item:
  url "https://example.invalid/save"
  method "POST"
component App:
  state armed = false
  mutation saved as shape Item
  action start:
    armed = true
  action push:
    send saved = save()
  resource a = read("a") when armed && !pending(b) as shape Item else empty()
  resource b = read("b") when armed && pending(a) as shape Item else empty()
  view:
    column:
      button press=start testId="start":
        text "Start"
      button press=push:
        text "Save"
      text (armed ? "armed" : "idle") testId="status"
      text a.title
      text b.title
"#,
            true,
        ),
        (
            "keyed-self-cycle",
            false,
            r#"type Item = { title: string }
source read(id: string) -> Item:
  url "https://example.invalid/{id}"
component App:
  state armed = false
  action start:
    armed = true
  resource items = read(id) for id in (armed && !pending(items) ? ["a"] : []) as shape Item
  view:
    column:
      button press=start testId="start":
        text "Start"
      text (armed ? "armed" : "idle") testId="status"
      text `${items.length}`
"#,
            true,
        ),
        (
            "acyclic-reverse-chain",
            false,
            r#"type Item = { title: string }
source read(id: string) -> Item:
  url "https://example.invalid/{id}"
component App:
  state armed = false
  action start:
    armed = true
  resource first = read("first") when pending(second) as shape Item else empty()
  resource second = read("second") when armed as shape Item else empty()
  view:
    column:
      button press=start testId="start":
        text "Start"
      text (armed ? "armed" : "idle") testId="status"
      text first.title
      text second.title
"#,
            false,
        ),
    ];

    for (name, dev, source, expect_cycle) in cases {
        let (_temp, mut request) = fixture(source);
        request.development = dev;
        let built = build(&request);
        assert_eq!(built.exit_code, 0, "{name}: {:?}", built.findings);
        let html = fs::read_to_string(request.out.join("index.html")).unwrap();
        let script = html
            .rsplit_once("<script>")
            .and_then(|(_, rest)| rest.split_once("</script>"))
            .map(|(body, _)| body)
            .expect("resource page emits script");
        run_bun(&format!(
            r#"
            const makeEl = (tag) => ({{
              tagName: tag.toUpperCase(),
              attrs: new Map(),
              dataset: {{}},
              children: [],
              parentElement: null,
              isConnected: true,
              _textContent: '',
              get firstChild() {{ return null; }},
              get firstElementChild() {{ return this.children[0] || null; }},
              get nextElementSibling() {{
                if (!this.parentElement) return null;
                const i = this.parentElement.children.indexOf(this);
                return this.parentElement.children[i + 1] || null;
              }},
              get textContent() {{ return this._textContent; }},
              set textContent(v) {{ this._textContent = String(v); }},
              getAttribute(k) {{ return this.attrs.has(k) ? this.attrs.get(k) : null; }},
              setAttribute(k, v) {{
                this.attrs.set(k, String(v));
                if (k.startsWith('data-')) this.dataset[k.slice(5)] = String(v);
              }},
              removeAttribute(k) {{ this.attrs.delete(k); }},
              insertBefore(node, ref) {{
                if (node.parentElement) {{
                  const prev = node.parentElement.children.indexOf(node);
                  if (prev >= 0) node.parentElement.children.splice(prev, 1);
                }}
                node.parentElement = this;
                const at = ref ? this.children.indexOf(ref) : -1;
                if (at >= 0) this.children.splice(at, 0, node);
                else this.children.push(node);
                return node;
              }},
              remove() {{
                if (!this.parentElement) return;
                const i = this.parentElement.children.indexOf(this);
                if (i >= 0) this.parentElement.children.splice(i, 1);
                this.parentElement = null;
              }},
              contains(node) {{
                let cur = node;
                while (cur) {{ if (cur === this) return true; cur = cur.parentElement; }}
                return false;
              }},
            }});
            const root = makeEl('body');
            let fetches = 0;
            globalThis.document = {{ currentScript: {{ parentElement: root, remove() {{}} }}, createElement: makeEl }};
            globalThis.addEventListener = () => {{}};
            globalThis.fetch = () => {{ fetches++; return new Promise(() => {{}}); }};
            const find = (el, id) => {{
              if (el.dataset?.testid === id) return el;
              for (const c of el.children) {{ const found = find(c, id); if (found) return found; }}
              return null;
            }};
            new Function({code})();
            find(root, 'start').onclick({{ stopPropagation() {{}} }});
            const status = find(root, 'status').textContent;
            if ({expect_cycle}) {{
              if (status !== 'idle') throw Error({name_json} + ': expected rollback to idle, got ' + status);
              if (fetches !== 0) throw Error({name_json} + ': expected zero fetches on cycle refusal, got ' + fetches);
            }} else {{
              if (status !== 'armed') throw Error({name_json} + ': expected acyclic chain to accept, got ' + status);
              if (fetches !== 2) throw Error({name_json} + ': expected two fetches on acyclic chain, got ' + fetches);
            }}
            "#,
            code = serde_json::to_string(script).unwrap(),
            name_json = serde_json::to_string(name).unwrap(),
            expect_cycle = if expect_cycle { "true" } else { "false" },
        ));
    }
}

const PANE_CLIP: &str = r#"[data-route-pane=""][inert]{clip-path:polygon(0 0)!important}"#;

#[test]
fn r2_056_routed_apps_preserve_authored_inert_and_scope_covering_css() {
    let source = r#"routes nav:
  tab home "/" render=build:
    detail "/detail" render=build
  tab other "/other" render=build
  notfound render=build
component App:
  state count = 0
  state locked = true
  action add:
    count = count + 1
  action toggleLock:
    locked = !locked
  action follow(url: string):
    nav = go(nav, url)
  action openDetail:
    nav = push(nav, "/detail")
  action goBack:
    nav = back(nav)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow:
      for entry in stack(nav) key=entry.id:
        column navigationKey=`${entry.id}` testId=`pane-${entry.name}`:
          text entry.name
          button press=add inert=true testId=`static-inert-${entry.name}`:
            text "Locked"
          button press=add inert=locked testId=`dyn-inert-${entry.name}`:
            text "Dynamic"
          button press=toggleLock testId=`toggle-${entry.name}`:
            text "Unlock"
          button press=openDetail testId=`open-${entry.name}`:
            text "Open"
          button press=goBack testId=`back-${entry.name}`:
            text "Back"
      text `${count}` testId="count"
"#;
    let (_temp, request) = fixture(source);
    let built = build(&request);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let detail = fs::read_to_string(request.out.join("detail/index.html")).unwrap();
    assert!(
        detail.contains(PANE_CLIP),
        "covered route document must scope hiding and clip-path to inert route panes: {detail}"
    );
    assert!(
        !detail.contains("<style>[inert]") && !detail.contains("}[inert]"),
        "covered route document must not inject unscoped [inert] hiding"
    );
    let covered_tag = detail
        .split('<')
        .find(|tag| tag.contains(r#"data-testid="pane-home""#))
        .expect("covered pane tag");
    assert!(
        covered_tag.contains(" data-route-pane") && covered_tag.contains(" inert"),
        "covered pane needs data-route-pane and inert: {covered_tag}"
    );
    let authored_tag = detail
        .split('<')
        .find(|tag| tag.contains(r#"data-testid="static-inert-detail""#))
        .expect("authored inert button tag");
    assert!(
        authored_tag.contains(" inert") && !authored_tag.contains("data-route-pane"),
        "authored inert button must have inert without data-route-pane: {authored_tag}"
    );
    let script = detail
        .rsplit_once("<script>")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .map(|(body, _)| body)
        .expect("joined routed page emits script");
    assert!(
        script.contains("if(row.inert!==undefined)"),
        "patch must guard route inert updates so authored inert is not stripped"
    );
    assert!(
        script.contains("row.attrs.inert===''"),
        "patch must preserve authored inert on route panes"
    );
}

#[test]
fn r2_063_transactional_set_tokens_leaves_no_wedged_offer_on_throw() {
    let source = r##"component App:
  view:
    column:
      button color="#123456" testId="primary":
        text "Go"
"##;
    let (_temp, mut request) = fixture(source);
    request.development = true;
    let built = build(&request);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let edit_js = include_str!("../src/host-edit.js");
    let ranges_js = include_str!("../src/host-edit-ranges.js");
    run_bun(&format!(
        r#"
        let hidden = false, hostStamp = 's0', hostApplied = 0, hostPresented = 0;
        let hostAdvance = () => {{ hostApplied++; }};
        const hostStyles = {{ '0': 'color:#123456;' }};
        let hostSites = [{{ site: {{ tokens: [] }}, origins: {{ bindings: {{}}, tokens: {{}}, omitted: {{}} }} }}];
        const node = {{
          nodeType: 1,
          dataset: {{ site: '0' }},
          attrs: new Map([['style', 'color:#123456;']]),
          getAttribute(k) {{ return this.attrs.get(k) ?? null; }},
          setAttribute(k, v) {{ this.attrs.set(k, String(v)); }},
        }};
        let throwOnSheet = false;
        const sheet = {{
          isConnected: true,
          _text: 'a{{}}',
          get textContent() {{ return this._text; }},
          set textContent(v) {{ if (throwOnSheet) throw Error('sheet failure'); this._text = v; }},
        }};
        const r = {{
          isConnected: true,
          ownerDocument: {{ head: {{ querySelector: () => sheet }} }},
          contains: n => n === node,
          querySelectorAll: () => [node],
          sessionHost: {{ inspect: () => ({{ file: 'app.contract', site: {{ source: {{}} }} }}), styleTrace: () => [] }},
        }};
        const listeners = new Map();
        const restored = [];
        globalThis.self = {{ exactSessionRestore: id => restored.push(id) }};
        globalThis.addEventListener = (t, fn) => {{
          if (!listeners.has(t)) listeners.set(t, []);
          listeners.get(t).push(fn);
        }};
        globalThis.removeEventListener = () => {{}};
        {edit_js}
        hostBindStyle(node, '0', '');
        r.sessionHost.setTokens = hostSetTokens;
        {ranges_js}
        // Case 1: invalid style table throws without arming hostOffer/hostEditReceipt.
        let err1 = null;
        try {{ r.sessionHost.setTokens({{ '0': 'color:#654321;', bad: false }}, hostSites, 1); }}
        catch (e) {{ err1 = e.message; }}
        if (!err1?.includes('Invalid development style table')) throw Error('expected invalid table error: ' + err1);
        if (r.sessionHost.finishEdit(1, false) !== 'ignored') throw Error('failed offer must not remain active');
        for (const fn of listeners.get('pageshow') || []) fn({{ persisted: true }});
        if (restored.length !== 0) throw Error('unapplied edit must not trigger restore: ' + JSON.stringify(restored));
        // Subsequent transactional offer succeeds.
        r.sessionHost.setTokens({{ '0': 'color:#654321;' }}, hostSites, 2);
        if (r.sessionHost.finishEdit(2, true) !== 'settled') throw Error('second offer did not settle');
        if (node.getAttribute('style') !== 'color:#654321;') throw Error('second offer did not apply');
        // Case 2: apply() throwing after hostSetEdit rolls back style and clears offer state.
        throwOnSheet = true;
        let err2 = null;
        try {{ r.sessionHost.setTokens({{ '0': 'color:#abcdef;' }}, hostSites, 3, 'b{{}}'); }}
        catch (e) {{ err2 = e.message; }}
        if (err2 !== 'sheet failure') throw Error('expected sheet failure, got ' + err2);
        if (node.getAttribute('style') !== 'color:#654321;' || hostStyles['0'] !== 'color:#654321;')
          throw Error('style was not rolled back after apply throw: ' + node.getAttribute('style'));
        throwOnSheet = false;
        r.sessionHost.setTokens({{ '0': 'color:#112233;' }}, hostSites, 4, 'c{{}}');
        if (r.sessionHost.finishEdit(4, true) !== 'settled') throw Error('recovery offer did not settle');
        if (node.getAttribute('style') !== 'color:#112233;' || sheet.textContent !== 'c{{}}')
          throw Error('recovery offer did not apply');
        "#
    ));
}

#[test]
fn r2_066_style_trace_skips_cleared_declarations_on_self_and_ancestors() {
    let dev_js = include_str!("../src/host-dev.js");
    // The following inspect method contains mutually exclusive template branches.
    let (style_js, _) = include_str!("../src/host-dev-style.js")
        .split_once("  inspect(id){")
        .expect("styleTrace precedes inspect");
    run_bun(&format!(
        r#"
        const makeNode = (site, testid, inlineStyle, computed, parent) => ({{
          dataset: {{ site: String(site), ...(testid ? {{ testid }} : {{}}) }},
          parentElement: parent,
          style: {{ getPropertyValue: p => inlineStyle[p] ?? '' }},
          _computed: computed,
        }});
        const r = {{
          querySelectorAll: sel => sel === '[data-site]' ? nodes : nodes.filter(n => n.dataset.testid),
        }};
        const outer = makeNode(0, 'outer', {{ color: 'rgb(17, 34, 51)' }}, {{ color: 'rgb(17, 34, 51)' }}, r);
        const midUnset = makeNode(1, 'mid-unset', {{ color: 'unset' }}, {{ color: 'rgb(17, 34, 51)' }}, outer);
        const leafUnset = makeNode(2, 'leaf-unset', {{}}, {{ color: 'rgb(17, 34, 51)' }}, midUnset);
        const midMode = makeNode(3, 'mid-mode', {{ color: 'var(--exact-mode-c-0, inherit)' }}, {{ color: 'rgb(17, 34, 51)' }}, outer);
        const leafMode = makeNode(4, 'leaf-mode', {{}}, {{ color: 'rgb(17, 34, 51)' }}, midMode);
        const midInherit = makeNode(5, 'mid-inherit', {{ color: 'inherit' }}, {{ color: 'rgb(17, 34, 51)' }}, outer);
        const leafInherit = makeNode(6, 'leaf-inherit', {{}}, {{ color: 'rgb(17, 34, 51)' }}, midInherit);
        const bare = makeNode(7, 'bare', {{ color: 'unset' }}, {{ color: 'rgb(0, 0, 0)' }}, r);
        const nodes = [outer, midUnset, leafUnset, midMode, leafMode, midInherit, leafInherit, bare];
        const hostStyleSchema = {{ text_color: ['#000000ff', 'color', true] }};
        const authored = line => ({{ kind: 'authored', range: {{ file: 'app.contract', line }} }});
        const entry = (line) => ({{
          site: {{ tokens: [] }},
          origins: {{ bindings: line ? {{ text_color: authored(line) }} : {{}}, tokens: {{}} }},
        }});
        const hostSites = [entry(3), entry(4), entry(0), entry(6), entry(0), entry(8), entry(0), entry(10)];
        let hostReading = false, hostStamp = 's0', hostAdoptionAgrees = true;
        const hostSetTokens = () => {{}};
        globalThis.getComputedStyle = n => ({{ getPropertyValue: p => n._computed[p] ?? '' }});
        {dev_js}
              const entry=hostSites[n.dataset.site],selection=undefined;
        {style_js}
        }};
        for (const id of ['mid-unset', 'leaf-unset', 'mid-mode', 'leaf-mode', 'mid-inherit', 'leaf-inherit']) {{
          const trace = r.sessionHost.styleTrace(id, 'text_color');
          if (trace.length !== 2) throw Error(id + ': expected 2-entry trace, got ' + JSON.stringify(trace));
          if (trace[0].origin.kind !== 'inherited' || trace[0].origin.node !== 0)
            throw Error(id + ': expected inherited from outer(0), got ' + JSON.stringify(trace));
          if (trace[1].origin.kind !== 'authored' || trace[1].origin.range.line !== 3)
            throw Error(id + ': expected outer authored(line 3), got ' + JSON.stringify(trace));
        }}
        const bareTrace = r.sessionHost.styleTrace('bare', 'text_color');
        if (bareTrace.length !== 1 || bareTrace[0].origin.kind !== 'default' || bareTrace[0].origin.owner !== 'css')
          throw Error('bare: expected default css, got ' + JSON.stringify(bareTrace));
        "#
    ));
}

#[test]
fn release_web_builds_carry_zero_development_or_agent_symbols() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let forbidden = [
        "EXACT_AGENT",
        "agent_seed",
        "page_seed",
        "data-exact-edit-sheet",
        "__exactDev",
        "host-dev",
        "hostStyleSchema",
        "hostStateSchema",
    ];
    for app_rel in ["../apps/hello", "../apps/notes"] {
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("site");
        let res = exact_static_web::build(&Build {
            app: manifest_dir.join(app_rel),
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(res.exit_code, 0, "{app_rel}: {:?}", res.findings);
        fn scan(dir: &std::path::Path, forbidden: &[&str], app: &str) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    scan(&path, forbidden, app);
                    continue;
                }
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if !matches!(ext, "html" | "js" | "mjs" | "css" | "json") {
                    continue;
                }
                let text = fs::read_to_string(&path).unwrap();
                for needle in forbidden {
                    assert!(
                        !text.contains(needle),
                        "release web output for {app} ({}) leaked development symbol `{needle}`",
                        path.display()
                    );
                }
            }
        }
        scan(&out, &forbidden, app_rel);
    }
}

#[test]
fn s1_modal_over_split_keeps_list_inert_and_visible_without_covering_css() {
    let source = r#"routes nav:
  home "/" render=build:
    first "/first" render=build
    sheet "/sheet" render=build
  notfound render=build
component App:
  action openSheet:
    nav = push(nav, "/sheet")
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%":
      for visit in stack(nav) key=visit.id:
        if visit.name == "home":
          column navigationKey=`${visit.id}` navigationSplit=280 position="absolute" inset=0 testId="list":
            text "List"
            button press=openSheet testId="open-sheet":
              text "Sheet"
        if visit.name == "first":
          column navigationKey=`${visit.id}` position="absolute" inset=0 testId="detail":
            text "Detail"
        if visit.name == "sheet":
          column navigationKey=`${visit.id}` navigationPresentation="modal" position="absolute" inset=0 testId="modal":
            text "Modal"
"#;
    let (_dir, request) = fixture(source);
    let built = build(&request);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(request.out.join("sheet/index.html")).unwrap();
    assert!(
        !html.contains(PANE_CLIP)
            && !html.contains("[data-route-pane][inert]{visibility:hidden}"),
        "split publication must rely on route_split paint sheet alone, never [data-route-pane][inert]: {html}"
    );
    assert!(
        html.contains("[data-route-top=false]{visibility:hidden}")
            && html.contains("[data-route-list=\"280\"][data-route-top=false]{visibility:visible"),
        "split paint sheet must preserve wide list visibility under modals: {html}"
    );
    let list_tag = html
        .split('<')
        .find(|tag| tag.contains(r#"data-testid="list""#))
        .expect("list pane tag");
    assert!(
        list_tag.contains(r#"data-route-list="280""#)
            && list_tag.contains(r#"data-route-top="false""#)
            && list_tag.contains(" inert")
            && !list_tag.contains("data-route-pane"),
        "modal-covered split list must be inert without data-route-pane: {list_tag}"
    );

    // Fragment publications disable split rendering: split properties refuse fail-closed,
    // while ordinary stacked routes in --fragment retain COVERING_CSS and data-route-pane.
    let (_frag_split_dir, mut frag_split_req) = fixture(source);
    frag_split_req.fragment = Some("host".into());
    assert_ne!(
        build(&frag_split_req).exit_code,
        0,
        "split properties in --fragment must refuse fail-closed rather than dropping visibility rules"
    );
    let stacked = source
        .replace("  home \"/\"", "  tab home \"/\"")
        .replace(
            "  notfound render=build",
            "  tab other \"/other\" render=build\n  notfound render=build",
        )
        .replace("component App:\n", "component App:\n  state count = 0\n")
        .replace(" navigationSplit=280", "")
        .replace(" navigationPresentation=\"modal\"", "");
    let (_frag_dir, mut frag_req) = fixture(&stacked);
    frag_req.fragment = Some("host".into());
    let frag_built = build(&frag_req);
    assert_eq!(frag_built.exit_code, 0, "{:?}", frag_built.findings);
    let frag_html = fs::read_to_string(frag_req.out.join("index.html")).unwrap();
    assert!(
        frag_html.contains(PANE_CLIP) && frag_html.contains("data-route-pane"),
        "stacked fragment publication must retain covering CSS and data-route-pane: {frag_html}"
    );
}

#[test]
fn s1_cold_handlerless_split_and_fragment_style_escape() {
    // 1. Handler-less cold split document reading non-href query params must still emit routeURL.
    let source = r#"routes nav:
  home "/" render=build:
    detail "/detail" render=request
component App:
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow:
      if top(nav).name == "home":
        text searchParam(top(nav), "q") testId="q"
        text top(nav).url testId="url"
        link href="/detail":
          text "Detail"
      else:
        text "Detail"
"#;
    let (_dir, request) = fixture(source);
    let result = build_with_cold_entries(&request, ColdEntries::CompareDeferred);
    assert_eq!(result.exit_code, 0, "{:?}", result.findings);
    let routes_json = fs::read_to_string(request.out.join("routes.json")).unwrap();
    assert!(
        routes_json.contains("\"routes/0.html\""),
        "handler-less query-param cold split route must emit dynamic query shell routes/0.html: {routes_json}"
    );
    let html = fs::read_to_string(request.out.join("routes/0.html")).unwrap();
    assert!(
        html.contains("routeURL(location.pathname+location.search,true)"),
        "handler-less cold split query shell must run routeURL: {html}"
    );
    // Handler-less cold split document reading top(nav).url without query_params emits routeURL in index.html.
    let (_url_dir, url_req) = fixture(
        r#"routes nav:
  home "/" render=build:
    detail "/detail" render=request
component App:
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow:
      if top(nav).name == "home":
        text top(nav).url testId="url"
        link href="/detail":
          text "Detail"
      else:
        text "Detail"
"#,
    );
    let url_res = build_with_cold_entries(&url_req, ColdEntries::CompareDeferred);
    assert_eq!(url_res.exit_code, 0, "{:?}", url_res.findings);
    let url_html = fs::read_to_string(url_req.out.join("index.html")).unwrap();
    assert!(
        url_html.contains("routeURL(location.pathname+location.search,true)"),
        "handler-less cold split document reading top(nav).url must run routeURL: {url_html}"
    );

    // 2. Cold vs. monolithic query differential for /?q=hi, /?q=a=b, and /?utm=%ZZ.
    let (_dir_mono, mono_req) = fixture(source);
    let mono = build_with_cold_entries(&mono_req, ColdEntries::Full);
    assert_eq!(mono.exit_code, 0, "{:?}", mono.findings);
    let mono_html = fs::read_to_string(mono_req.out.join("index.html")).unwrap();
    let extract_prelude = |doc: &str| {
        let script = doc
            .rsplit_once("<script>")
            .and_then(|(_, rest)| rest.split_once("</script>"))
            .map(|(body, _)| body)
            .expect("script");
        let (before, _) = script.split_once("routeURL(").unwrap();
        let (_, tail) = before.split_once("const {routeRows,").unwrap();
        let prelude = format!("const {{routeRows,{tail}");
        // Include everything up to and including `function routeURL(...){...}`.
        let (_, after_rows) = script.split_once("const {routeRows,").unwrap();
        let (fn_head, fn_rest) = after_rows.split_once("function routeURL(").unwrap();
        let mut depth = 0usize;
        let mut end = 0usize;
        for (idx, ch) in fn_rest.char_indices() {
            if ch == '{' {
                depth += 1;
            } else if ch == '}' {
                depth -= 1;
                if depth == 0 {
                    end = idx + 1;
                    break;
                }
            }
        }
        let _ = prelude;
        format!(
            "const {{routeRows,{fn_head}function routeURL({}",
            &fn_rest[..end]
        )
    };
    let cold_prelude = extract_prelude(&html);
    let mono_prelude = extract_prelude(&mono_html);
    run_bun(&format!(
        r#"
        const evalRoute = (prelude, input) => new Function(prelude + `
          const d = routeURL(${{JSON.stringify(input)}}, true);
          const entry = [0, d.row.name, d.url, '', paramNames.map(n => d.params[n] || ''), ''];
          const q = new Map(entry[2].split('?')[1]?.split('&').map(p => p.split('=').map(decodeURIComponent)) || []).get('q') || '';
          return {{ url: d.url, q }};
        `)();
        for (const [input, wantQ, wantUrl] of [
          ['/?q=hi', 'hi', '/?q=hi'],
          ['/?q=a=b', 'a=b', '/?q=a%3Db'],
          ['/?utm=%ZZ', '', '/'],
          ['/?utm=%ZZ&q=hi', 'hi', '/?q=hi'],
        ]) {{
          const c = evalRoute({cold}, input);
          const m = evalRoute({mono}, input);
          if (c.url !== m.url || c.q !== m.q || c.q !== wantQ || c.url !== wantUrl) {{
            throw Error(`cold/mono mismatch on ${{input}}: cold=${{JSON.stringify(c)}} mono=${{JSON.stringify(m)}}`);
          }}
        }}
        "#,
        cold = serde_json::to_string(&cold_prelude).unwrap(),
        mono = serde_json::to_string(&mono_prelude).unwrap(),
    ));

    // 3. SVG <use href=" JAVASCRIPT:..."> refused via SvgHref sink.
    let (_svg_dir, svg_req) = fixture(
        "component App:\n  view:\n    svg viewBox=\"0 0 10 10\":\n      use href=\" JAVASCRIPT:alert(1)\"\n",
    );
    assert_ne!(build(&svg_req).exit_code, 0);

    // 4. Scoped fragment <style> escapes </style> breakout (and apps/hello stays byte-identical).
    let (_frag_dir, mut frag_req) = fixture(
        "component App:\n  view:\n    text \"Hello\" font-family=\"'</style><script>alert(1)</script>'\"\n",
    );
    frag_req.fragment = Some("guest".into());
    let frag_res = build(&frag_req);
    assert_eq!(frag_res.exit_code, 0, "{:?}", frag_res.findings);
    let frag_html = fs::read_to_string(frag_req.out.join("index.html")).unwrap();
    assert!(
        !frag_html.contains("</style><script>alert(1)</script>"),
        "{frag_html}"
    );
    assert!(
        exact_static_web::sanitize::escape_inline_style(
            "@scope (#guest){body{content:'</style><script>alert(1)</script>'}}"
        )
        .contains("<\\2f style"),
        "fragment style escaper must neutralize </style"
    );
}

#[test]
fn s1_custom_scheme_regex_escaping_and_raster_image_data_urls() {
    use exact_static_web::sanitize::{
        admit_url_scheme, fragment_href_runtime_js, href_runtime_js, image_runtime_js,
        route_href_runtime_js, runtime_safe_href_js, UrlSink,
    };
    let custom = &[
        "k",
        "java+script",
        "vb+script",
        "a.b",
        "my.app",
        "svn+ssh",
        "a++",
        "a_b",
        "javascript",
        "vbscript",
    ];
    for bad in [
        "a_b:open",
        "\u{00a0}https://example.com",
        "\u{00a0}javascript:alert(1)",
        "\u{212a}:open",
    ] {
        assert!(
            admit_url_scheme(bad, UrlSink::Href, custom).is_err(),
            "refuse {bad:?}"
        );
    }
    for ok in ["k:open:detail", " /notes", "\\notes", " \\notes", "", "   "] {
        assert!(
            admit_url_scheme(ok, UrlSink::Href, custom).is_ok(),
            "admit {ok:?}"
        );
    }
    let (href_fn, route_fn, frag_fn, safe_fn, image_fn) = (
        href_runtime_js(custom),
        route_href_runtime_js(custom),
        fragment_href_runtime_js(custom),
        runtime_safe_href_js(custom),
        image_runtime_js(),
    );
    run_bun(&format!(
        r#"
        let routed = [];
        const routeURL = u => {{ routed.push(u); return {{ url: u }}; }};
        {href_fn}
        {route_fn}
        {safe_fn}
        {image_fn}
        const fragRoute = (() => {{ {frag_fn}; return routeHref; }})();
        const mustThrow = (fn, v) => {{
          try {{ fn(v); }} catch {{ return; }}
          throw Error(`expected ${{fn.name}} to throw on ${{JSON.stringify(v)}}`);
        }};
        for (const bad of ['javascript:alert(1)', 'JAVASCRIPT:alert(1)', 'vbscript:msgbox(1)', 'axb:open', 'myXapp:open', 'svnssh:open', 'aaa:open', 'a_b:open', '\u00a0https://example.com', '\u212a:open', 'data:text/html,x', 'data:image/svg+xml,x']) {{
          mustThrow($href, bad);
          mustThrow(routeHref, bad);
          if (safeHref(bad) !== null) throw Error(`safeHref admitted ${{bad}}`);
        }}
        for (const ok of ['k:open:detail', 'java+script:open', 'vb+script:open', 'a.b:open', 'my.app:open', 'svn+ssh:open', 'a++:open', 'https://example.com/a', '  https://example.com/a  ', '/local', ' /notes', '', '   ']) {{
          if ($href(ok) !== ok || routeHref(ok) !== ok.replace(/^ +| +$/g,'') || safeHref(ok) !== ok.replace(/^ +| +$/g,'')) {{
            throw Error(`guard mismatch on valid URL ${{JSON.stringify(ok)}}`);
          }}
        }}
        for (const [raw, want] of [['\\notes', '/notes'], [' \\notes', '/notes'], ['\\notes\\sub?a=\\b', '/notes/sub?a=\\b']]) {{
          if (routeHref(raw) !== want) throw Error(`backslash routeHref mismatch: ${{raw}} -> ${{routeHref(raw)}}`);
        }}
        if (fragRoute('\\notes#x') !== '/notes#x') throw Error(`fragment backslash mismatch`);
        if (!routed.includes('/notes') || !routed.includes('/notes/sub?a=\\b')) throw Error(`routed missing backslash paths: ${{JSON.stringify(routed)}}`);
        for (const ok of ['data:image/png;base64,iVBORw0KGgo=', 'DATA:IMAGE/WEBP;BASE64,UklGRg==', 'https://img.example/a.png', '/a.png']) {{
          if ($image(ok) !== ok) throw Error(`$image rejected valid URL ${{ok}}`);
        }}
        for (const bad of ['data:image/svg+xml;base64,PHN2Zz4=', 'data:text/html;base64,PHNjcmlwdD4=', 'data:image/png,raw', '\u00a0https://img.example/a.png', 'javascript:alert(1)']) {{
          mustThrow($image, bad);
        }}
        "#
    ));

    // 2. Static image publication honors the same raster data URL allow-list and rejects SVG/HTML.
    let png = "data:image/png;base64,iVBORw0KGgo=";
    let (_ok_dir, ok_req) = fixture(&format!(
        "component App:\n  view:\n    image \"{png}\" alt=\"dot\"\n"
    ));
    let ok_res = build(&ok_req);
    assert_eq!(ok_res.exit_code, 0, "{:?}", ok_res.findings);
    let ok_html = fs::read_to_string(ok_req.out.join("index.html")).unwrap();
    assert!(ok_html.contains(png), "{ok_html}");

    for bad in [
        "data:image/svg+xml;base64,PHN2Zz4=",
        "data:text/html;base64,PHNjcmlwdD4=",
        "data:image/png,raw",
    ] {
        let (_bad_dir, bad_req) = fixture(&format!(
            "component App:\n  view:\n    image \"{bad}\" alt=\"bad\"\n"
        ));
        assert_ne!(build(&bad_req).exit_code, 0, "must refuse {bad}");
    }

    // 3. Dynamic image live update admits raster data URLs and refuses SVG data URLs.
    let (_dyn_dir, dyn_req) = fixture(
        "component App:\n  state src = \"/a.png\"\n  action setSrc(v: string):\n    src = v\n  view:\n    column:\n      image src alt=\"live\"\n      input value=src input=setSrc aria-label=\"src\"\n",
    );
    let dyn_res = build(&dyn_req);
    assert_eq!(dyn_res.exit_code, 0, "{:?}", dyn_res.findings);
    let dyn_html = fs::read_to_string(dyn_req.out.join("index.html")).unwrap();
    assert!(
        dyn_html.contains("data:image\\/"),
        "live $image must emit raster data allow-list: {dyn_html}"
    );
}
