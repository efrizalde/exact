use exact_static_web::{build, Build};
use std::{collections::BTreeMap, fs, path::Path, process::Command};

fn write(dir: &Path, rel: &str, body: &str) {
    let p = dir.join(rel);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(p, body).unwrap();
}

fn fixture(source: &str) -> (tempfile::TempDir, Build) {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path().join("app");
    fs::create_dir(&app).unwrap();
    write(
        &app,
        "app.json",
        r#"{"name":"Test","app":{"id":"dev.exact.test","name":"Test"}}"#,
    );
    write(&app, "app.contract", source);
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
        "bun failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn p0_inline_script_and_style_sinks_escape_html_breakout() {
    // 1. Dynamic image_runtime asset map containing `</script><img src=x>`.
    let tmp = tempfile::tempdir().unwrap();
    let app = tmp.path().join("img-app");
    let out = tmp.path().join("img-dist");
    write(
        &app,
        "app.json",
        r#"{"name":"Img","app":{"id":"dev.exact.img","name":"Img"}}"#,
    );
    let png_1x1: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    fs::create_dir_all(app.join("assets/a")).unwrap();
    // Directory name `a` with file containing `<!--<script>--><img src=x>.png` (valid POSIX filename).
    let nasty_rel = "assets/a/x<!--<script>--><img src=x>.png";
    fs::write(app.join(nasty_rel), png_1x1).unwrap();
    write(
        &app,
        "app.contract",
        &format!(
            r#"component App:
  state img = "{nasty_rel}"
  action swap:
    img = "{nasty_rel}"
  view:
    column:
      image img aria-label="pic" width=20 height=20
      button("Swap", press=swap)
"#
        ),
    );
    let env = build(&Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(env.exit_code, 0, "{:?}", env.findings);
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    let script = html
        .rsplit_once("<script>")
        .and_then(|(_, rest)| rest.split_once("</script>"))
        .map(|(body, _)| body)
        .expect("dynamic image emits inline script");
    assert!(
        !script.contains("<!--<script>") && !script.contains("-->") && !script.contains("<img"),
        "image_runtime emitted unescaped inline script HTML: {script}"
    );
    assert!(script.contains("\\u003c"), "{script}");

    // 2. `tx_split` cold_visit_params with `a<!--<script>b` in pages=slugs.
    let pages_app = tmp.path().join("pages-app");
    let pages_out = tmp.path().join("pages-dist");
    write(
        &pages_app,
        "app.json",
        r#"{"name":"Pages","app":{"id":"dev.exact.pages","name":"Pages"}}"#,
    );
    write(
        &pages_app,
        "data/slugs.json",
        r#"["safe","a<!--<script>-->b"]"#,
    );
    write(
        &pages_app,
        "app.contract",
        r#"data slugs: string[] from "./data/slugs.json"
routes nav:
  home "/" render=build:
    post "/p/:slug" render=build pages=slugs
    other "/other" render=build
component App:
  state count = 0
  action inc:
    count = count + 1
  action go_to(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=go_to:
      if top(nav).name == "post":
        text top(nav).url
        text `${count}`
        button("Inc", press=inc)
        link href="/other":
          text "Other"
      elif top(nav).name == "other":
        text "Other"
        link href="/":
          text "Home"
      else:
        text "Home"
        link href="/p/safe":
          text "Safe"
"#,
    );
    let env = build(&Build {
        app: pages_app,
        out: pages_out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(env.exit_code, 0, "{:?}", env.findings);
    let mut found_breakout_page = false;
    for entry in fs::read_dir(pages_out.join("p")).unwrap().flatten() {
        let idx = entry.path().join("index.html");
        if !idx.is_file() {
            continue;
        }
        let html = fs::read_to_string(&idx).unwrap();
        if entry.file_name().to_string_lossy().contains("script") {
            found_breakout_page = true;
        }
        for seg in html.split("<script").skip(1) {
            let body = seg
                .split_once('>')
                .and_then(|(_, r)| r.split_once("</script>"))
                .map(|(b, _)| b)
                .unwrap_or("");
            assert!(
                !body.contains("<!--<script>") && !body.contains("-->"),
                "unescaped breakout sequence in {}: {body}",
                idx.display()
            );
        }
    }
    assert!(
        found_breakout_page,
        "expected prerendered breakout slug page"
    );

    // 3. `sdui::stream::emit_streaming_document_head` escapes importmap and inline_css while keeping CSP hashes exact.
    let mut import_map = BTreeMap::new();
    import_map.insert(
        "mod</script><img src=x>".into(),
        ("/regions/x<!--<script>-->.mjs".into(), "AAAA".into()),
    );
    let head = exact_static_web::sdui::stream::emit_streaming_document_head(
        &exact_static_web::sdui::stream::StreamingHeadConfig {
            import_map,
            stream_script_src: "/regions/exact-stream.mjs".into(),
            inline_css: Some("body{content:'</style><script>alert(1)</script><!--'}".into()),
            frame_origins: Vec::new(),
        },
    )
    .unwrap();
    assert!(
        !head.head_html.contains("<img src=x>"),
        "{}",
        head.head_html
    );
    assert!(
        !head.head_html.contains("</style><script>alert(1)"),
        "{}",
        head.head_html
    );
    let style_body = head
        .head_html
        .split_once("<style>")
        .and_then(|(_, r)| r.split_once("</style>"))
        .map(|(b, _)| b)
        .unwrap();
    let expected_style_hash = exact_static_web::sdui::stream::sha256_b64(style_body.as_bytes());
    assert!(
        head.csp_header
            .contains(&format!("'sha256-{expected_style_hash}'")),
        "CSP style hash must match escaped inline <style> bytes: {}",
        head.csp_header
    );

    // 4. `route_window::runtime` escapes `app.origin` / query defaults containing `</script>` or `-->`.
    let win_app = tmp.path().join("win-app");
    let win_out = tmp.path().join("win-dist");
    write(
        &win_app,
        "app.json",
        r#"{"name":"Win","app":{"id":"dev.exact.win","name":"Win","origin":"https://win.example/</script><!--"}}"#,
    );
    write(
        &win_app,
        "app.contract",
        r#"routes nav
  home "/" Home
    detail "/d" ?tab: string = "a</script>-->b" identity Detail window=reuse
  notfound NotFound

component App
  action openD
    openWindow("/d")
  provide
    openD = openD
  view
    main navigationKey=`${top(nav).id}`
      outlet

component Home
  inject
    openD: action
  view
    column
      button press=openD
        text "Open"
      link href="/d" window="reuse"
        text "Go"

component Detail
  props
    tab: string
  view
    text tab

component NotFound
  props
    url: string
  view
    text url
"#,
    );
    let env = build(&Build {
        app: win_app,
        out: win_out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(env.exit_code, 0, "{:?}", env.findings);
    let win_html = fs::read_to_string(win_out.join("index.html")).unwrap();
    let win_script = win_html
        .rsplit_once("<script>")
        .and_then(|(_, r)| r.split_once("</script>"))
        .map(|(b, _)| b)
        .unwrap();
    assert!(
        !win_script.contains("</script>") && !win_script.contains("-->"),
        "route_window emitted raw breakout in inline script: {win_script}"
    );
    assert!(win_script.contains("\\u003c/script>"), "{win_script}");

    // 5. `css_sheet::fold_js_style_parts` preserves inline-script escaping across folded literals
    // (exercise via live dynamic style expression with `</script><!--` in font-family alongside another literal).
    let (_css_dir, css_req) = fixture(
        r#"component App:
  state wide = false
  action toggle:
    wide = !wide
  view:
    column:
      text "Hi" font-family="'a</script><!--b-->c'" width=(wide ? 200 : 100)
      button("Toggle", press=toggle)
"#,
    );
    let css_env = build(&css_req);
    assert_eq!(css_env.exit_code, 0, "{:?}", css_env.findings);
    let css_html = fs::read_to_string(css_req.out.join("index.html")).unwrap();
    let css_script = css_html
        .rsplit_once("<script>")
        .and_then(|(_, r)| r.split_once("</script>"))
        .map(|(b, _)| b)
        .unwrap();
    assert!(
        !css_script.contains("</script>")
            && !css_script.contains("<!--")
            && !css_script.contains("-->"),
        "css_sheet folded literal leaked unescaped breakout: {css_script}"
    );
}

#[test]
fn p1_app_data_esm_purity_keyed_wiring_hash_retry_and_rollback_seq() {
    let tmp = tempfile::tempdir().unwrap();
    let contract_src = r#"routes nav:
  home "/" render=build
type Out = { score: number, label: string }
component App:
  state draft = "hello"
  resource result = score(draft) as shape Out else empty()
  view:
    main:
      text result.label
      text `${result.score}`
"#;

    // 1. Purity sandbox refuses computed member access, destructuring, and top-level mutable collections.
    for (name, bad_ts) in [
        (
            "computed-ctor",
            r#"export function score(pw: string) { const F = ({})["constructor"]["constructor"]; return { score: F("return 1")(), label: pw }; }"#,
        ),
        (
            "computed-math-random",
            r#"export function score(pw: string) { return { score: Math["random"](), label: pw }; }"#,
        ),
        (
            "destructure-math-random",
            r#"export function score(pw: string) { const { random } = Math; return { score: random(), label: pw }; }"#,
        ),
        (
            "destructure-ctor",
            r#"export function score(pw: string) { const { constructor: C } = pw as any; return { score: C ? 1 : 0, label: pw }; }"#,
        ),
        (
            "top-level-mutable-array",
            r#"const log: string[] = []; export function score(pw: string) { log.push(pw); return { score: log.length, label: pw }; }"#,
        ),
        (
            "top-level-mutable-object",
            r#"const cache: Record<string, number> = {}; export function score(pw: string) { cache[pw] = 1; return { score: 1, label: pw }; }"#,
        ),
        (
            "top-level-exec",
            r#"const x = 1; console.log(x); export function score(pw: string) { return { score: 1, label: pw }; }"#,
        ),
        (
            "math-alias",
            r#"export function score(pw: string) { const m = Math; return { score: m.abs(-1), label: pw }; }"#,
        ),
        (
            "object-get-proto",
            r#"export function score(pw: string) { const p = Object.getPrototypeOf({}); return { score: p ? 1 : 0, label: pw }; }"#,
        ),
    ] {
        let app = tmp.path().join(format!("bad-{name}"));
        let out = tmp.path().join(format!("bad-out-{name}"));
        write(
            &app,
            "app.json",
            r#"{"name":"Bad","app":{"id":"dev.exact.bad","name":"Bad"}}"#,
        );
        write(&app, "app.ts", bad_ts);
        write(&app, "app.contract", contract_src);
        let res = build(&Build {
            app,
            out,
            development: false,
            fragment: None,
        });
        assert_ne!(res.exit_code, 0, "purity bypass `{name}` must be refused");
    }

    // Pure top-level `Object.freeze([...])` literal MUST still be admitted!
    let good_app = tmp.path().join("good-frozen");
    let good_out = tmp.path().join("good-frozen-out");
    write(
        &good_app,
        "app.json",
        r#"{"name":"Good","app":{"id":"dev.exact.good","name":"Good"}}"#,
    );
    write(
        &good_app,
        "app.ts",
        r#"const LABELS = Object.freeze(["Weak", "Strong"]);
export function score(pw: string): { score: number; label: string } {
  const i = pw.length >= 4 ? 1 : 0;
  return { score: pw.length, label: LABELS[i] };
}
"#,
    );
    write(&good_app, "app.contract", contract_src);
    let res = build(&Build {
        app: good_app,
        out: good_out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        res.exit_code, 0,
        "frozen literal refused: {:?}",
        res.findings
    );

    // 2. Hash parity with `web/serve/serve.mjs` (`webCacheControl` returns immutable).
    let mjs_path = fs::read_dir(good_out.join("assets"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().and_then(|e| e.to_str()) == Some("mjs"))
        .expect("emitted assets/app.<hash12>.mjs");
    let route = format!(
        "/assets/{}",
        mjs_path.file_name().unwrap().to_str().unwrap()
    );
    let serve_mjs = Path::new(env!("CARGO_MANIFEST_DIR")).join("serve/serve.mjs");
    run_bun(&format!(
        r#"
        import {{ readFileSync }} from 'node:fs';
        import {{ pathToFileURL }} from 'node:url';
        const {{ webCacheControl }} = await import(pathToFileURL({serve:?}).href);
        const body = readFileSync({mjs:?});
        const cc = webCacheControl({{ route: {route:?}, body, immutable: false }}, body);
        if (!cc.includes('immutable')) throw Error('expected immutable cache-control, got: ' + cc);
        "#,
        serve = serve_mjs.to_str().unwrap(),
        mjs = mjs_path.to_str().unwrap(),
    ));

    // 3. Keyed HTTP resource paired with `app.ts` wires `appEsmSync()` and `appEsmRelease()` cleanly.
    let keyed_app = tmp.path().join("keyed-app");
    let keyed_out = tmp.path().join("keyed-out");
    write(
        &keyed_app,
        "app.json",
        r#"{"name":"Keyed","app":{"id":"dev.exact.keyed","name":"Keyed"}}"#,
    );
    write(
        &keyed_app,
        "app.ts",
        r#"export function score(pw: string): { score: number; label: string } { return { score: pw.length, label: pw }; }"#,
    );
    write(
        &keyed_app,
        "app.contract",
        r#"type Item = { title: string }
type Out = { score: number, label: string }
source fetchItem(id: string) -> Item:
  url "https://example.invalid/item/{id}"
component App:
  state ids: string[] = ["a"]
  state draft = "hello"
  resource items = fetchItem(id) for id in ids as shape Item
  resource result = score(draft) as shape Out else empty()
  view:
    column:
      text `${items.length}`
      text result.label
"#,
    );
    let res = build(&Build {
        app: keyed_app,
        out: keyed_out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(res.exit_code, 0, "{:?}", res.findings);
    let keyed_html = fs::read_to_string(keyed_out.join("index.html")).unwrap();
    assert!(
        keyed_html.contains("if(appEsmSync(false))changed=true;"),
        "keyed-resource build must invoke appEsmSync inside gates(): {keyed_html}"
    );
    assert!(
        keyed_html.contains("function release(){appEsmRelease();"),
        "build must invoke appEsmRelease inside release(): {keyed_html}"
    );

    // 4 & 5. `$appLoad()` clears `$appModP` on rejection, and `CommitRefused` rolls back without
    // launching refused loads or reusing `seq` on the next committed turn!
    let good_html = fs::read_to_string(good_out.join("index.html")).unwrap();
    assert!(
        good_html.contains(".catch(e=>{$appModP=null;throw e;})"),
        "$appLoad must clear $appModP on rejection: {good_html}"
    );
    assert!(
        good_html.contains("appEsmRelease();")
            && good_html.contains("$appPending=[];putBack(saved);"),
        "app.ts loads must defer to release() and clear pending on rollback: {good_html}"
    );
    // Execute the emitted `$appLoad` / `appEsmSync` / `appEsmRelease` logic directly in Bun
    // simulating (a) transient failure followed by retry and (b) CommitRefused rollback + monotonic `$appSeq`.
    let start = good_html.find("let $appMod=null,$appModP=null").unwrap();
    let end = good_html[start..].find("const session=").unwrap() + start;
    let esm_rt = &good_html[start..end];
    run_bun(&format!(
        r#"
        let hidden = false, forced = new Set(), loads = 0, turns = 0;
        const resources = [{{
          appEsm: 'score',
          value: [0, ''],
          pending: false,
          failed: false,
          failure: null,
          active: null,
          args: () => [argVal],
          lastKey: null,
          seq: 0,
          gate: () => true,
          decode: v => [v.score, v.label],
          source: 'score',
        }}];
        let argVal = 'first';
        const turn = fn => {{ turns++; fn(); }};
        const resolvers = [];
        {esm_rt_patched}
        // A. Transient failure clears $appModP so retry succeeds.
        let failFirst = true;
        const origLoad = $appLoad;
        let p1Failed = false;
        try {{ await $appLoad(); }} catch {{ p1Failed = true; }}
        if (!p1Failed || $appModP !== null) throw Error('expected cleared $appModP after rejection');
        failFirst = false;
        const m = await $appLoad();
        if (typeof m.score !== 'function') throw Error('retry did not resolve module');

        // B. CommitRefused rollback clears $appPending and next turn gets strictly greater $appSeq.
        $appMod = null; $appModP = null;
        const saved = resources.map(r => ({{ ...r }}));
        appEsmSync();
        if ($appPending.length !== 1 || resources[0].seq !== 1) throw Error('expected queued job seq=1');
        // Simulate CommitRefused rollback (putBack restores resources[0].seq=0, clears $appPending).
        $appPending = [];
        resources.splice(0, resources.length, ...saved);
        // Refused turn never called appEsmRelease(); next committed turn must mint seq=2, not 1!
        argVal = 'second';
        appEsmSync();
        if (resources[0].seq !== 2) throw Error('expected monotonic seq=2 after rollback, got ' + resources[0].seq);
        if ($appPending.length !== 1) throw Error('expected 1 queued job for committed turn');
        appEsmRelease();
        await new Promise(r => setTimeout(r, 10));
        if (resources[0].value[1] !== 'second' || resources[0].pending) throw Error('committed turn did not settle: ' + JSON.stringify(resources[0]));
        "#,
        esm_rt_patched = esm_rt.replacen(
            &format!("import(\"{route}\")"),
            "Promise.resolve().then(() => { loads++; if (failFirst) throw Error('offline'); return { score: s => ({ score: s.length, label: s }) }; })",
            1
        )
    ));
}

#[test]
fn p1_modal_routes_and_list_window_reuse_remove_null_attributes() {
    // 1. Non-split conditional modal route emits `if(value===null)node.removeAttribute(name)` in patch().
    let (_dir, req) = fixture(
        r#"routes nav:
  home "/":
    composer "/new"
component App:
  action openModal:
    nav = push(nav, path("composer"))
  action closeModal:
    nav = back(nav)
  view:
    column position="relative" height=300:
      for entry in stack(nav) key=entry.id:
        column navigationKey=`${entry.id}` navigationPresentation=(entry.name == "composer" ? "modal" : "") position="absolute" inset=0:
          if entry.name == "home":
            button("Open", press=openModal)
          else:
            text("Composer Sheet")
            button("Close", press=closeModal)
"#,
    );
    let built = build(&req);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(
        html.contains("if(value===null)node.removeAttribute(name);"),
        "conditional modal route must link null attribute removal: {html}"
    );

    // A recycled button loses both explicitly cleared and omitted attributes.
    let reuse_js = include_str!("../src/list-window-reuse.js");
    run_bun(&format!(
        r#"
        const r = {{ contains: () => true }};
        {reuse_js}
        const attrs = new Map([['disabled', ''], ['aria-pressed', 'true'], ['data-k', 'row-1']]);
        const node = {{
          dataset: {{ set k(value) {{ attrs.set('data-k', value); }} }},
          firstElementChild: null,
          firstChild: null,
          textContent: '',
          onclick: null,
          getAttributeNames() {{ return [...attrs.keys()]; }},
          getAttribute(k) {{ return attrs.has(k) ? attrs.get(k) : null; }},
          setAttribute(k, v) {{ attrs.set(k, String(v)); }},
          removeAttribute(k) {{ attrs.delete(k); }},
        }};
        windowReuse(node, {{ key: 'row-2', tag: 'button', attrs: {{ disabled: null, 'aria-label': 'Go' }}, text: 'Go' }});
        if (attrs.has('disabled')) throw Error('windowReuse wrote literal disabled=' + JSON.stringify(attrs.get('disabled')));
        if (attrs.has('aria-pressed')) throw Error('kept stale aria-pressed');
        if (attrs.get('data-k') !== 'row-2') throw Error('lost the new row key');
        if (attrs.get('aria-label') !== 'Go') throw Error('expected aria-label=Go');
        "#
    ));
}

#[test]
fn p1_tx_lazy_pins_route_open_without_corrupting_stamp() {
    let mut big = String::from(
        r#"routes nav:
  home "/" render=build:
    detail "/detail" render=request
component App:
  state count = 0
  state open = true
  action inc:
    count = count + 1
    open = !open
  action goDetail:
    nav = go(nav, "/detail")
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow:
      if top(nav).name == "home":
        button("Inc", press=inc)
        button("GoDetail", press=goDetail)
        if open:
          text `${count}`
        link href="/detail":
          text "Detail"
"#,
    );
    // Pad the view with conditional rows (disabling leaf_updates while keeping >= 48 nodes & >24 KiB script)
    // so `coldPatch=true` and `tx_lazy` wrap this routed single-session app without `defer_nav`.
    for i in 0..320 {
        big.push_str(&format!(
            "        if open:\n          text `Padding row {i} count=${{count}} to exceed the 24 KiB tx_lazy inline threshold cleanly with plenty of bytes`\n"
        ));
    }
    big.push_str("      else:\n        text \"Detail page\"\n");

    let (_dir, req) = fixture(&big);
    let built = build(&req);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(req.out.join("index.html")).unwrap();
    let script = html
        .rsplit_once("<script>")
        .and_then(|(_, r)| r.split_once("</script>"))
        .map(|(b, _)| b)
        .unwrap_or("");
    let regions: Vec<_> = fs::read_dir(req.out.join("regions"))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        html.contains("function _boot(_s,initUrl){"),
        "expected tx_lazy wrapper on >24 KiB routed app (html_len={}, script_len={}, regions={regions:?}, has currentScript={}, head={:?})",
        html.len(),
        script.len(),
        script.contains("const r=document.currentScript.parentElement;"),
        &script[..script.len().min(200)],
    );
    assert!(
        html.contains("else if(routeTop()[2]!==routeAddress())return;"),
        "stamp() must still compare against live routeAddress(), not initUrl"
    );
    assert!(
        html.contains("routeURL(initUrl,true)"),
        "routeOpen() must be pinned to initUrl"
    );
}

#[test]
fn p1_sdui_security_boundaries_and_csp_publish_rewrites() {
    // 1, 2, 3. Test webview-bridge, chart createSafeSvg, and host-core patchRemoteDom in Bun.
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    run_bun(&format!(
        r#"
        import {{ pathToFileURL }} from 'node:url';
        const {{ mountBridge }} = await import(pathToFileURL({wb:?}).href);
        const {{ createSafeSvg }} = await import(pathToFileURL({ch:?}).href);
        const {{ patchRemoteDom }} = await import(pathToFileURL({hc:?}).href);

        // 1. mountBridge origin canonicalization, UTF-8 byte cap, non-JSON refusal, and destroy().
        const dummyDoc = {{ createElement: (tag) => ({{ tag, style: {{}}, contentWindow: {{ id: 'cw' }}, appendChild() {{}} }}) }};
        const listeners = [];
        const win = {{
          innerHeight: 1000,
          addEventListener(ev, fn) {{ listeners.push([ev, fn]); }},
          removeEventListener(ev, fn) {{
            const i = listeners.findIndex(([e, f]) => e === ev && f === fn);
            if (i >= 0) listeners.splice(i, 1);
          }},
        }};
        for (const bad of [
          'https://app.example:443',
          'https://APP.EXAMPLE',
          'https://app.example/',
          'https://app.example@evil.example',
          'https://:pw@evil.example',
          'https://evil.example@evil.example',
          'blob:https://sandbox.app.example/1',
          'http://sandbox.app.example',
        ]) {{
          let threw = false;
          try {{ mountBridge(dummyDoc, win, dummyDoc.createElement('div'), {{ parent: 'https://app.example', origin: bad, id: 'x' }}); }}
          catch (e) {{ threw = e.message === 'origin'; }}
          if (!threw) throw Error('mountBridge admitted spoofed/same origin: ' + bad);
        }}
        const got = [];
        const f = mountBridge(dummyDoc, win, dummyDoc.createElement('div'), {{
          parent: 'https://APP.EXAMPLE:443/',
          origin: 'https://SANDBOX.APP.EXAMPLE:443/',
          id: 'ok',
          actions: ['go'],
          on: (a, p) => got.push([a, p]),
        }});
        if (f.src !== 'https://sandbox.app.example/ok') throw Error('origin not canonicalized: ' + f.src);
        const onMsg = listeners.at(-1)[1];
        // Multi-byte UTF-8 > 4096 bytes (< 4096 UTF-16 chars) must be dropped.
        onMsg({{ source: f.contentWindow, data: {{ t: 'e', a: 'go', g: true, p: {{ s: '€'.repeat(1500) }} }} }});
        // Non-JSON payloads (BigInt / cyclic / Symbol) must not throw uncaught or fire callback.
        const cyc = {{}}; cyc.self = cyc;
        onMsg({{ source: f.contentWindow, data: {{ t: 'e', a: 'go', g: true, p: cyc }} }});
        onMsg({{ source: f.contentWindow, data: {{ t: 'e', a: 'go', g: true, p: {{ n: 1n }} }} }});
        onMsg({{ source: f.contentWindow, data: {{ t: 'e', a: 'go', g: true, p: Symbol('x') }} }});
        if (got.length !== 0) throw Error('unsafe payloads leaked: ' + JSON.stringify(got));
        // Valid UTF-8 payload <= 4096 bytes succeeds, and destroy() removes listener.
        onMsg({{ source: f.contentWindow, data: {{ t: 'e', a: 'go', g: true, p: {{ s: 'ok' }} }} }});
        if (got.length !== 1) throw Error('valid event dropped');
        if (typeof f.destroy !== 'function') throw Error('missing destroy teardown handle');
        f.destroy();
        if (listeners.length !== 0) throw Error('destroy did not remove window message listener');

        // 2. createSafeSvg refuses padded, uppercase, CSS-escaped, and image-set SVG refs.
        const svgDoc = {{ createElementNS: (ns, tag) => ({{ ns, tag, attrs: {{}}, setAttribute(k, v) {{ this.attrs[k] = v; }} }}) }};
        for (const bad of [
          ' url(https://evil.example/leak)',
          'URL(https://evil.example/leak)',
          'u\\72 l(https://evil.example/leak)',
          'url  (https://evil.example/leak)',
          'image-set(url(https://evil.example/leak) 1x)',
          'url(#x3a-1-ok)\n',
        ]) {{
          let threw = false;
          try {{ createSafeSvg(svgDoc, 'path', {{ fill: bad }}); }}
          catch (e) {{ threw = e.message === 'UnsafeSvgRef'; }}
          if (!threw) throw Error('createSafeSvg admitted unsafe ref: ' + JSON.stringify(bad));
        }}
        createSafeSvg(svgDoc, 'path', {{ fill: 'url(#x3a-1-area)' }});

        // 3. patchRemoteDom ignores inherited Object.prototype island names and keeps fallback subtree.
        function mk(tag) {{
          return {{
            tag, textContent: '', children: [], attrs: {{}},
            style: {{ props: {{}}, setProperty(k, v) {{ this.props[k] = v; }} }},
            setAttribute(k, v) {{ this.attrs[k] = v; }},
            appendChild(c) {{ this.children.push(c); return c; }},
            replaceChildren(...xs) {{ this.children = [...xs]; }},
            addEventListener() {{}},
            querySelector() {{ return null; }},
          }};
        }}
        const rDoc = {{ createElement: mk, createDocumentFragment: () => mk('#frag') }};
        const host = mk('div'); host.ownerDocument = rDoc;
        for (const protoCid of ['toString', 'constructor', 'valueOf']) {{
          patchRemoteDom(host, {{
            tag: 2, skeletonId: 1n, version: 1, stylePresets: [],
            nodes: [
              {{ parent: 0xffff, kind: 128, styleRule: 0, attrs: [{{ at: 7, cid: protoCid, slot: 's', fb: 1 }}], action: null }},
              {{ parent: 0, kind: 4, styleRule: 0, attrs: [{{ at: 0, sink: 0, expr: {{ t: 0, v: {{ k: 2, v: 'Fallback' }} }} }}], action: null }},
            ],
          }}, {{}}, null, {{ envelopeDigest: 1n, allowedActions: [] }});
          const islandEl = host._x3state.nodes.get(0).el;
          const fbEl = host._x3state.nodes.get(1).el;
          if (islandEl.attrs['data-exact-island-host']) throw Error('prototype island mounted for ' + protoCid);
          if (!fbEl || fbEl.textContent !== 'Fallback') throw Error('fallback suppressed for ' + protoCid);
        }}
        "#,
        wb = root
            .join("web/src/sdui/webview-bridge.mjs")
            .to_str()
            .unwrap(),
        ch = root.join("web/src/sdui/chart.mjs").to_str().unwrap(),
        hc = root.join("web/src/sdui/host-core.mjs").to_str().unwrap(),
    ));

    // 4. SDUI publish: CSSOM rewrite covers `fresh||` coldPatch sinks, externalized regions/*.js
    // boots, and hoisted inline styles unescape entities and respect `>` inside quoted attrs.
    let (_dir, req) = fixture(
        r#"routes nav:
  home "/" render=build
component App:
  state wide = false
  action toggle:
    wide = !wide
  view:
    main:
      column title="a > b" font-family="'Inter', sans-serif" width=(wide ? 200 : 100):
        text "Body"
      button("Toggle", press=toggle)
      remote-surface testId="slot":
        text "Slot"
"#,
    );
    let built = build(&req);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(
        !html.contains("style=\""),
        "SDUI document must hoist all static inline style attributes: {html}"
    );
    let style_block = html
        .split_once("<style>")
        .and_then(|(_, r)| r.split_once("</style>"))
        .map(|(b, _)| b)
        .expect("hoisted style block");
    assert!(
        !style_block.contains("&quot;") && !style_block.contains("&#39;"),
        "hoisted CSS must unescape HTML entities: {style_block}"
    );
    assert!(
        html.contains("node.style.setProperty("),
        "SDUI document must rewrite dynamic style setAttribute to CSSOM: {html}"
    );
    assert!(
        html.contains("title=\"a &gt; b\"") || html.contains("title=\"a > b\""),
        "quoted attribute with > must stay intact"
    );

    // 4b. Multi-route SDUI app with `coldPatch` / `regions/*.js` must also rewrite `fresh||`
    // dynamic style sinks to CSSOM in both HTML and every emitted `regions/*.js` chunk!
    let (_dir2, req2) = fixture(
        r#"routes nav:
  home "/" render=build:
    other "/other" render=build
component App:
  state wide = false
  action toggle:
    wide = !wide
  action follow(url: string):
    nav = go(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow:
      if top(nav).name == "home":
        column width=(wide ? 240 : 120):
          text "Home"
        button("Toggle", press=toggle)
        remote-surface testId="slot":
          text "Slot"
        link href="/other":
          text "Other"
      else:
        text "Other"
        link href="/":
          text "Home"
"#,
    );
    let built2 = build(&req2);
    assert_eq!(built2.exit_code, 0, "{:?}", built2.findings);
    let mut saw_cssom = false;
    let check_js_or_html = |label: &str, text: &str, saw: &mut bool| {
        if text.contains("node.style.setProperty(") {
            *saw = true;
        }
        for raw_sink in [
            "if(fresh||node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
            "if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
        ] {
            for (idx, _) in text.match_indices(raw_sink) {
                let prefix = &text[idx.saturating_sub(24)..idx];
                assert!(
                    prefix.ends_with("}else "),
                    "unrewritten dynamic style setAttribute in {label}: ...{prefix}{raw_sink}"
                );
            }
        }
    };
    let html2 = fs::read_to_string(req2.out.join("index.html")).unwrap();
    check_js_or_html("index.html", &html2, &mut saw_cssom);
    if let Ok(entries) = fs::read_dir(req2.out.join("regions")) {
        for entry in entries.flatten() {
            if entry.path().extension().and_then(|e| e.to_str()) == Some("js") {
                let js = fs::read_to_string(entry.path()).unwrap();
                check_js_or_html(&entry.path().display().to_string(), &js, &mut saw_cssom);
            }
        }
    }
    assert!(
        saw_cssom,
        "expected CSSOM dynamic style rewrite in multi-route SDUI publication"
    );
}

#[test]
fn p1_markdown_links_use_admit_url_scheme_and_block_scheme_relative_backslashes() {
    let (_dir, req) = fixture(
        r#"component App:
  view:
    column:
      text markup="markdown" "[b1](/\\evil.example) [b2](\\/evil.example) [b3](\\\\evil.example) [b4](//evil.example) [ok](https://safe.example/doc) [rel](/local/page)"
"#,
    );
    let built = build(&req);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(
        !html.contains("href=\"/\\evil.example\"")
            && !html.contains("href=\"\\/evil.example\"")
            && !html.contains("href=\"\\\\evil.example\"")
            && !html.contains("href=\"//evil.example\""),
        "Markdown admitted scheme-relative or backslash URL: {html}"
    );
    assert!(
        html.contains("href=\"https://safe.example/doc\"")
            && html.contains("rel=\"external noopener\""),
        "Valid external https Markdown link must emit anchor with rel=external noopener: {html}"
    );
    assert!(
        html.contains("href=\"/local/page\""),
        "Valid relative Markdown link must still emit anchor: {html}"
    );
}

#[test]
fn p1_motion_dynamic_style_sanitizes_css_injection() {
    let (_dir, req) = fixture(
        r#"component App:
  state pos = "0px 0px"
  action inject:
    pos = "0px 0px; background: url(https://evil.example/leak)"
  action valid:
    pos = "12px -4px"
  view:
    column:
      column gesture="pan(any)" translate=pos:
        text "Card"
      button("Inject", press=inject)
      button("Valid", press=valid)
"#,
    );
    let built = build(&req);
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = fs::read_to_string(req.out.join("index.html")).unwrap();
    assert!(
        html.contains("function $mcss(") && html.contains("$mcss('translate',"),
        "motion dynamic_style must route through $mcss sanitizer: {html}"
    );
    let (_, after) = html.split_once("function $mcss(").unwrap();
    let helper = format!(
        "function $mcss({}}}",
        after
            .split_once("return p+':'+s+';';}")
            .unwrap()
            .0
            .to_owned()
            + "return p+':'+s+';';"
    );
    run_bun(&format!(
        r#"
        {helper}
        for (const bad of [
          '0px 0px; background: url(https://evil.example/leak)',
          'url(https://evil.example/leak)',
          'URL (https://evil.example/leak)',
          '0px {{ color: red }}',
          '0px\\3b background:red',
          '0px\nbackground:red',
          'image-set(url(x) 1x)',
          'expression(alert(1))',
          '/* comment */ 0px',
        ]) {{
          const out = $mcss('translate', bad);
          if (out !== '') throw Error('$mcss admitted unsafe CSS value: ' + JSON.stringify(bad) + ' -> ' + out);
        }}
        if ($mcss('translate', '12px -4px') !== 'translate:12px -4px;') throw Error('valid translate altered');
        if ($mcss('height', 120, 'px') !== 'height:120px;') throw Error('valid numeric height altered');
        if ($mcss('opacity', 0.5) !== 'opacity:0.5;') throw Error('valid opacity altered');
        if ($mcss('translate', '') !== '' || $mcss('translate', null) !== '') throw Error('empty/null must return empty');
        "#
    ));
}
