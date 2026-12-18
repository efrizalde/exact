//! Web static-build and Node runtime parity check for direct SVG string-prop tint
//! compiled-once component factories (`LLP 1191` S4a, `LLP 1243.002` D3/D4).

use exact_static_web::{build, Build};

#[path = "support/component_dom.rs"]
mod component_dom;

#[test]
fn svg_tint_compiled_component_matches_web_styles_in_node() {
    let app_json = r#"{"name":"svg-tint-fixture","id":"com.example.svgtint","app":{"id":"com.example.svgtint","name":"svg-tint-fixture"}}"#;
    let forma = "forma svg-tint-fixture\n\ntheme\n  brand = #2563eb\n";
    let contract_src = r##"component App:
  state active = false
  action flip:
    active = !active
  view:
    column:
      button "Flip" press=flip
      ShellIcon(size=16, color="#ef4444")
      ShellIcon(size=16, color="brand")
      ShellIcon(size=16, color="light-dark(#111111, #eeeeee)")
      ShellIcon(size=16, color="currentColor")
      ShellIcon(size=16, color=(active ? "#16a34a" : "#64748b"))
      for n, i in [1, 2] key=n:
        Box():
          ShellIcon(size=16, color=(n == 1 && i == 0 ? "brand" : "#ef4444"))
      Box():
        text "End"

component Box:
  slot
  view:
    row:
      children

component ShellIcon(size: number, color: string):
  view:
    svg width=size height=size viewBox="0 0 24 24" color=color:
      path d="M2 2h20v20H2z" fill="currentColor"
"##;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("app.json"), app_json).unwrap();
    std::fs::write(dir.path().join("app.forma"), forma).unwrap();
    std::fs::write(dir.path().join("app.contract"), contract_src).unwrap();
    let out = dir.path().join("dist");
    let env = build(&Build {
        app: dir.path().to_path_buf(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(env.exit_code, 0, "{env:?}");
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    let js = component_dom::extract_scripts(&html);
    assert!(
        js.contains("function _c1(") && js.contains("function _c0("),
        "Box and ShellIcon must each emit a factory"
    );

    component_dom::run(
        &js,
        r#"
function svgs(n, out = []) {
  if (n.localName === 'svg') out.push(n.getAttribute('style') || '');
  for (const c of n.children) svgs(c, out);
  return out;
}
const s0 = svgs(root);
if (s0.length !== 7) throw new Error('expected 7 svgs, got ' + s0.length);
if (!s0[0].includes('#ef4444')) throw new Error('hex tint missing: ' + s0[0]);
if (!s0[1].includes('#2563eb')) throw new Error('token tint missing: ' + s0[1]);
if (!s0[2].includes('light-dark(')) throw new Error('light-dark tint missing: ' + s0[2]);
if (!s0[3].includes('color:unset;')) throw new Error('currentColor did not inherit: ' + s0[3]);
if (!s0[5].includes('#2563eb') || !s0[6].includes('#ef4444')) throw new Error('wrong row tints: ' + s0);
if (!s0[4].includes('#64748b')) throw new Error('initial toggle tint missing: ' + s0[4]);
buttons(root)[0].onclick(ev());
const s1 = svgs(root);
if (!s1[4].includes('#16a34a')) throw new Error('toggled tint missing: ' + s1[4]);
"#,
    );
}
