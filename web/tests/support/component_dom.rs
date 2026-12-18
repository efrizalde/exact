//! Exercise component factories against a fresh DOM in Node. Replace cold adoption
//! with an initial patch so the test can start with an empty document.

pub fn extract_scripts(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(start) = rest.find("<script") {
        let after_open = &rest[start..];
        let Some(gt) = after_open.find('>') else {
            break;
        };
        let body = &after_open[gt + 1..];
        let Some(end) = body.find("</script>") else {
            break;
        };
        out.push_str(&body[..end]);
        rest = &body[end + "</script>".len()..];
    }
    out
}

pub fn run(js: &str, checks: &str) {
    let setup = r#"
const script = process.argv[1];
class Elem {
  constructor(tag) {
    this.tagName = tag.toUpperCase();
    this.localName = tag.toLowerCase();
    this.children = [];
    this.attributes = new Map();
    this.dataset = {};
    this.style = {};
    this._text = '';
    this.parentElement = null;
    this.onclick = null;
  }
  get firstElementChild() { return this.children[0] || null; }
  get parentNode() { return this.parentElement; }
  replaceWith() { this.remove(); }
  get nextElementSibling() {
    if (!this.parentElement) return null;
    const i = this.parentElement.children.indexOf(this);
    return this.parentElement.children[i + 1] || null;
  }
  get firstChild() { return this._textNode || this.children[0] || null; }
  get textContent() { return this._textNode ? this._textNode.data : ''; }
  set textContent(v) { this._textNode = { data: String(v) }; }
  getAttribute(k) { return this.attributes.has(k) ? this.attributes.get(k) : null; }
  setAttribute(k, v) { this.attributes.set(k, String(v)); }
  removeAttribute(k) { this.attributes.delete(k); }
  appendChild(c) { c.parentElement = this; this.children.push(c); return c; }
  insertBefore(c, ref) {
    if (c.parentElement) c.parentElement.removeChild(c);
    c.parentElement = this;
    const i = ref ? this.children.indexOf(ref) : -1;
    if (i < 0) this.children.push(c); else this.children.splice(i, 0, c);
    return c;
  }
  removeChild(c) {
    const i = this.children.indexOf(c);
    if (i >= 0) this.children.splice(i, 1);
    c.parentElement = null;
    return c;
  }
  remove() { if (this.parentElement) this.parentElement.removeChild(this); }
  contains(n) {
    if (n === this) return true;
    return this.children.some(c => c.contains(n));
  }
  closest() { return null; }
  replaceChildren(...nodes) { this.children = []; for (const n of nodes) this.appendChild(n); }
}
const root = new Elem('div');
const cur = new Elem('script');
root.appendChild(cur);
globalThis.document = {
  currentScript: cur,
  createElement: t => new Elem(t),
  createElementNS: (_, t) => new Elem(t),
  querySelectorAll: () => [],
};
globalThis.addEventListener = () => {};
globalThis.window = globalThis;
globalThis.structuredClone = globalThis.structuredClone || (v => new Map([...v].map(([k, val]) => [k, { ...val }])));
// Run activation script with cold-adopt turned into a full initial patch onto `root`.
const parts = script.split('(()=>{');
let main = parts.length > 1 ? '(()=>{' + parts.slice(1).join('(()=>{') : script;
main = main.replace('if(r._log?.length)adopt(r,view());', 'patch(r,view());');
main = main.replace('adopt(r,view());', 'patch(r,view());');
new Function(main)();
function walk(n, out = []) {
  if (n.textContent) out.push(n.textContent);
  for (const c of n.children) walk(c, out);
  return out;
}
function buttons(n, out = []) {
  if (n.localName === 'button') out.push(n);
  for (const c of n.children) buttons(c, out);
  return out;
}
const ev = () => ({ stopPropagation() {}, preventDefault() {} });
"#;
    let output = std::process::Command::new("node")
        .arg("-e")
        .arg(format!("{setup}\n{checks}\nconsole.log('DOM_OK');"))
        .arg(js)
        .output()
        .expect("run the component factory in Node");
    assert!(
        output.status.success() && output.stdout.ends_with(b"DOM_OK\n"),
        "component factory failed in Node:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
