//! Top-level ES component factory emission for Format-6 `component_defs`/`component_uses`
//! (`LLP 1243.002` D3).
//!
//! Each compiled-once `component_defs` entry lowers once to a sibling top-level factory
//! `function _c<def_id>(k,$p){...}` inside `ViewFunctions`, and each `component_uses` site
//! emits one compact call `..._c<def_id>(<use_key>,[arg0,arg1,...])` interleaved by `order`.
//!
//! - Uses JSON-array occurrence keys (`JSON.stringify([...JSON.parse(k||'[]'),['u',<use>]])`)
//!   when `scope.qualified_keys` is true, or `k+':u<use>'` otherwise, matching
//!   `web/src/resource.rs` and `web/src/route-instances.js`.
//! - Supports dynamic numeric/length/px/color/text/prop bindings fed by component value props
//!   (`$p[idx]`) and def-local derives.

use crate::{
    census::Census,
    expr::{self, Scope},
    plan::Plan,
    projection::styles::{css_name, disposition, Disposition, Printer},
};
use exact_kernel_style::StyleId;
use exact_plan::{BindingsRow, Code, ComponentDefsId, ComponentUsesId, Opcode, TypeKind};

/// Runtime helper formatting a dynamic numeric style binding inside a compiled-once component.
pub(crate) fn dynamic_numeric_style(
    plan: &Plan,
    b: &BindingsRow,
    scope: &Scope,
    leaf: &mut impl FnMut(&exact_plan::Value) -> Result<String, String>,
) -> Result<Option<String>, String> {
    if scope.component_def.is_none() {
        return Ok(None);
    }
    let Some(style_id) = StyleId::from_bit(u32::from(b.id)) else {
        return Ok(None);
    };
    let Disposition::Print(printer) = disposition(style_id) else {
        return Ok(None);
    };
    match printer {
        // A numeric prop can feed a string like `25%`. Let the checked length
        // printer keep the expression's unit, just as it does for an inline use.
        Printer::Length if crate::bindings::styles::numeric(b).is_some() => return Ok(None),
        Printer::Px | Printer::Length | Printer::Number | Printer::Percent => {}
        _ => return Ok(None),
    }
    let ops = exact_plan::bytecode::instructions(plan.code(b.expr))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{e:?}"))?;
    let reads_numeric_prop = ops.iter().any(|i| {
        i.op == Opcode::LoadDerive
            && plan
                .derives
                .get(i.args[0] as usize)
                .is_some_and(|d| plan.type_(d.ty).kind == TypeKind::Number)
    });
    if !reads_numeric_prop {
        return Ok(None);
    }
    let (value, literal_length_arms) = expr::lower_with_literal_length_arms(plan, b.expr, scope)?;
    if matches!(printer, Printer::Px | Printer::Length) && literal_length_arms {
        return expr::finite(plan, b.expr, scope, leaf).map(|(css, _)| Some(css));
    }
    let prop = css_name(style_id);
    let expr = match printer {
        Printer::Px | Printer::Length => {
            format!("'{prop}:'+(({value})===0?'0':({value})+'px')+';'")
        }
        Printer::Percent => format!("'{prop}:'+({value})+'%;'"),
        Printer::Number => format!("'{prop}:'+({value})+';'"),
        _ => unreachable!(),
    };
    Ok(Some(expr))
}

fn def_has_slot(plan: &Plan, def_id: ComponentDefsId) -> bool {
    plan.component_slots.iter().any(|sl| sl.def == def_id)
}

/// Emit a compiled-once component factory `_c<def_id>(k[,$p][,$a][,$s])` if not yet emitted
/// in `census`, returning its function name.
pub(crate) fn ensure_factory(
    plan: &Plan,
    def_id: ComponentDefsId,
    scope: &Scope,
    census: &mut Census,
    split: bool,
    emit_body: &mut impl FnMut(
        &Plan,
        exact_plan::ArmsId,
        &mut Census,
        &Scope,
        bool,
    ) -> Result<String, String>,
) -> Result<String, String> {
    let idx = def_id.0;
    let name = format!("_c{idx}");
    if census.emitted_component_defs.contains(&idx) {
        return Ok(name);
    }
    census.emitted_component_defs.insert(idx);
    let def = plan.component_def(def_id);
    let df = plan.def_frame(def_id);
    let has_props = def.props.len > 0;
    let has_actions = df.is_some_and(|f| f.action_props.len > 0);
    let has_slot = def_has_slot(plan, def_id);
    let carrier_region = plan.arm(def.arm).region.0;
    let mut def_scope = Scope::default();
    def_scope.turns = scope.turns;
    def_scope.flat = scope.flat;
    def_scope.instances = scope.instances || df.is_some_and(|f| f.slots.len > 0);
    def_scope.qualified_keys = scope.qualified_keys;
    def_scope.guarded_resource = scope.guarded_resource;
    def_scope.component_def = Some((idx, def.props.start, def.props.len, carrier_region));
    def_scope.component_def_has_actions = has_actions;
    def_scope.component_def_has_slot = has_slot;
    // Push the carrier region frame so `owner_frames` / `scope.owner()` finds `def.arm`.
    def_scope = def_scope.with(None, None, false).in_region(carrier_region);

    // Emit def-local derives (if any) as local `const _d<k>=...;` bindings or lazy thunks
    // when read inside the body; expressions evaluate them via `expr::lower` in `def_scope`.
    let body = emit_body(plan, def.arm, census, &def_scope, split)?;
    let mut params = vec!["k"];
    if has_props {
        params.push("$p");
    }
    if has_actions {
        params.push("$f");
    }
    if has_slot {
        params.push("$s");
    }
    let params = params.join(",");
    census
        .view_functions
        .declare_named(&name, &params, &format!("return {body}"));
    Ok(name)
}

/// Emit one curried action-prop callback for a `component_use_actions` row.
///
/// The callback runs inside the caller's existing `turn(...)` started by the child's event
/// handler (so nested turns are never opened) and receives any remaining parameters from
/// the child (`p<k>, ...`).
fn emit_action_prop_arg(
    plan: &Plan,
    act_id: exact_plan::ComponentUseActionsId,
    use_id: ComponentUsesId,
    index: usize,
    scope: &Scope,
    census: &mut Census,
) -> String {
    let ua = plan.component_use_action(act_id);
    let target = plan.action(ua.target);
    let site = format!("use_action:{}:{index}", use_id.0);
    let curried_count = ua.curried.len as usize;
    let total_params = target.params.len as usize;
    let remaining = total_params.saturating_sub(curried_count);
    let rem_params: Vec<String> = (0..remaining)
        .map(|i| format!("p{}", curried_count + i))
        .collect();
    let mut curried_vals = Vec::with_capacity(curried_count);
    for (ci, arg_id) in ua.curried.iter().enumerate() {
        let expr: Code = plan.arg(arg_id).expr;
        let arg_site = format!("{site}:c{ci}");
        let mut expr_scope = scope.clone();
        expr_scope.ordered = true;
        let mut val = census.expression(plan, expr, &expr_scope, &arg_site);
        if let Some(param_id) = target.params.iter().nth(ci) {
            let param = plan.param(param_id);
            let name = plan.str(param.name);
            if !name.starts_with('@')
                && crate::active::numeric(plan, param.ty)
                && crate::resource::guarded(plan, Some(expr))
            {
                plan.facts.expr_finite.set(true);
                val = format!("finite({val},{})", crate::resource::quote(name));
            }
        }
        curried_vals.push(val);
    }
    let call_body =
        if let Some((_caller_def, caller_action_idx)) = plan.component_action_prop(ua.target) {
            let mut passed = Vec::with_capacity(curried_count + remaining);
            for ci in 0..curried_count {
                passed.push(format!("p{ci}"));
            }
            passed.extend(rem_params.iter().cloned());
            format!("$f[{caller_action_idx}]({});", passed.join(","))
        } else {
            let mut action_scope = scope.clone();
            action_scope.ordered = true;
            census.action_expression(plan, ua.target, &action_scope, &site)
        };
    let mut inner = call_body;
    for (ci, val) in curried_vals.into_iter().enumerate().rev() {
        inner = format!("((p{ci})=>{{{inner}}})({val});");
    }
    format!("({})=>{{{inner}}}", rem_params.join(","))
}

/// Emit one `component_uses` call site (`<= 96 B` for typical pure-display uses) with
/// JSON-structured occurrence keys when `scope.qualified_keys` is active.
pub(crate) fn emit_use_call(
    plan: &Plan,
    use_id: ComponentUsesId,
    scope: &Scope,
    census: &mut Census,
    split: bool,
    mut emit_body: impl FnMut(
        &Plan,
        exact_plan::ArmsId,
        &mut Census,
        &Scope,
        bool,
    ) -> Result<String, String>,
) -> Result<String, String> {
    let u = plan.component_use(use_id);
    let def = plan.component_def(u.def);
    let df = plan.def_frame(u.def);
    let uf = plan.use_frame(use_id);
    let factory = ensure_factory(plan, u.def, scope, census, split, &mut emit_body)?;
    let key_expr = if scope.qualified_keys {
        format!(
            "JSON.stringify([...JSON.parse(k||'[]'),['u',{}]])",
            use_id.0
        )
    } else {
        format!("k+':u{}'", use_id.0)
    };
    let has_props = def.props.len > 0;
    let has_actions = df.is_some_and(|f| f.action_props.len > 0);
    let has_slot = def_has_slot(plan, u.def);

    let mut call_args = vec![key_expr];
    if has_props {
        let mut args = Vec::with_capacity(u.args.len as usize);
        for (i, arg_id) in u.args.iter().enumerate() {
            let expr: Code = plan.arg(arg_id).expr;
            let site = format!("use:{}:{i}", use_id.0);
            let js = census.expression(plan, expr, scope, &site);
            args.push(js);
        }
        call_args.push(format!("[{}]", args.join(",")));
    }
    if has_actions {
        let mut actions = Vec::new();
        if let Some(uf) = uf {
            for (i, act_id) in uf.action_args.iter().enumerate() {
                actions.push(emit_action_prop_arg(plan, act_id, use_id, i, scope, census));
            }
        }
        call_args.push(format!("[{}]", actions.join(",")));
    }
    if has_slot {
        let slot_expr = match uf.and_then(|f| f.slot_arm) {
            Some(slot_arm) => {
                // Evaluate slot fill in the caller's lexical scope (preserving caller `$p`/`$a`/`$s`
                // and item bindings) and hoist to a top-level view function when `scope.flat` is
                // active so nested closures never accumulate across deep slot-wrapper chains.
                let slot_body = emit_body(plan, slot_arm, census, scope, split)?;
                if scope.flat {
                    let env = crate::shapes::environment(plan, scope);
                    let mut params = vec!["k".to_owned()];
                    params.extend(env.clone());
                    let helper = census
                        .view_functions
                        .declare(&params.join(","), &format!("return {slot_body}"));
                    let mut pass = vec!["k".to_owned()];
                    pass.extend(env);
                    format!("()=>{helper}({})", pass.join(","))
                } else {
                    format!("()=>{slot_body}")
                }
            }
            None => "null".into(),
        };
        call_args.push(slot_expr);
    }
    Ok(format!("...{factory}({})", call_args.join(",")))
}

#[cfg(test)]
#[path = "component_factories_tests.rs"]
mod length_tests;

#[cfg(test)]
pub(crate) mod tests {
    use crate::chunk_api::{check_chunk_ratchets, FunctionSpan};
    use crate::{build, build_unmeasured, Build};
    use std::path::Path;

    pub(super) fn extract_scripts(html: &str) -> String {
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

    pub(crate) fn collect_function_spans(js: &str) -> Vec<FunctionSpan> {
        use oxc_ast::AstKind;
        use oxc_span::GetSpan;
        let allocator = oxc_allocator::Allocator::default();
        let parsed = oxc_parser::Parser::new(&allocator, js, oxc_span::SourceType::mjs()).parse();
        assert!(
            parsed.diagnostics.is_empty(),
            "emitted web JS must parse cleanly: {:?}",
            parsed.diagnostics
        );
        let built = oxc_semantic::SemanticBuilder::new()
            .with_build_nodes(true)
            .build(&parsed.program);
        let nodes = built.semantic.nodes();
        let mut spans = Vec::new();
        for node in nodes.iter() {
            let bytes = match node.kind() {
                AstKind::Function(f) => f
                    .body
                    .as_ref()
                    .map(|b| (b.span.end - b.span.start) as usize),
                AstKind::ArrowFunctionExpression(a) => {
                    let s = a.body.span();
                    Some((s.end - s.start) as usize)
                }
                _ => None,
            };
            let Some(bytes) = bytes else { continue };
            let enclosing_fns = nodes
                .ancestors(node.id())
                .skip(1)
                .filter(|anc| {
                    matches!(
                        anc.kind(),
                        AstKind::Function(_) | AstKind::ArrowFunctionExpression(_)
                    )
                })
                .count();
            // Depth 0 is module top-level or outer IIFE/export wrapper; depth >= 2 is a
            // nested closure inside a helper/view function.
            spans.push(FunctionSpan {
                nested: enclosing_fns >= 2,
                bytes,
            });
        }
        spans
    }

    fn repeated_component_app(uses: usize) -> String {
        let variants = [
            "neutral", "info", "success", "warning", "danger", "accent", "muted",
        ];
        let mut s = String::from(
            "component App\n  state flipped = false\n  action toggle\n    flipped = !flipped\n  view\n    column\n      button \"Toggle\" press=toggle\n",
        );
        for i in 0..uses {
            let v = variants[i % variants.len()];
            s.push_str(&format!(
                "      Badge(variant=\"{v}\", label=\"Item {i}\", active=flipped)\n"
            ));
        }
        s.push_str(
            r##"
component Badge
  props
    variant: string
    label: string
    active: bool
  derive bg = variant == "danger" ? "#dc2626" : variant == "warning" ? "#d97706" : variant == "success" ? "#16a34a" : variant == "info" ? "#2563eb" : variant == "accent" ? "#7c3aed" : variant == "muted" ? "#6b7280" : "#374151"
  derive fg = variant == "warning" ? "#111827" : "#ffffff"
  derive caption = active ? `${label} (on)` : label
  view
    row gap=6 padding="4px 8px" border-radius=6 background-color=bg
      text caption color=fg font-size=12 font-weight=600
      if active
        text "live" color=fg font-size=10
"##,
        );
        s
    }

    /// W10 scaling law + structural hoisting ratchets (`LLP 1243.002` D3):
    /// 50 vs. 400 uses of a compiled-once component emits one top-level `_c0(k,$p)` factory,
    /// `<= 96 B/use` JS growth, `0` nested closures >= 4,096 B, and body-span ratio <= 2.25x.
    #[test]
    fn web_component_factories_obey_w10_linear_js_and_hoisting_ratchets() {
        let dir50 = tempfile::tempdir().unwrap();
        let dir400 = tempfile::tempdir().unwrap();
        let app_json = r#"{"name":"badge-w10","id":"com.example.badgew10","app":{"id":"com.example.badgew10","name":"badge-w10"}}"#;
        std::fs::write(dir50.path().join("app.json"), app_json).unwrap();
        std::fs::write(dir400.path().join("app.json"), app_json).unwrap();
        std::fs::write(
            dir50.path().join("app.contract"),
            repeated_component_app(50),
        )
        .unwrap();
        std::fs::write(
            dir400.path().join("app.contract"),
            repeated_component_app(400),
        )
        .unwrap();
        let out50 = dir50.path().join("dist");
        let out400 = dir400.path().join("dist");
        let env50 = build_unmeasured(&Build {
            app: dir50.path().to_path_buf(),
            out: out50.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(env50.exit_code, 0, "{env50:?}");
        let env400 = build_unmeasured(&Build {
            app: dir400.path().to_path_buf(),
            out: out400.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(env400.exit_code, 0, "{env400:?}");

        let js50 = extract_scripts(&std::fs::read_to_string(out50.join("index.html")).unwrap());
        let js400 = extract_scripts(&std::fs::read_to_string(out400.join("index.html")).unwrap());
        assert!(
            js50.contains("function _c0(") && js400.contains("function _c0("),
            "expected top-level _c0 component factory in emitted JS"
        );
        assert_eq!(
            js400.matches("function _c0(").count(),
            1,
            "component factory must be emitted exactly once"
        );
        let delta = js400.len().saturating_sub(js50.len());
        let per_use = delta as f64 / 350.0;
        eprintln!(
            "web component factories W10: 50 uses JS={} B, 400 uses JS={} B, delta={} B ({per_use:.2} B/use)",
            js50.len(),
            js400.len(),
            delta
        );
        assert!(
            delta <= 350 * 96,
            "web JS growth per component use exceeded 96 B/use: {per_use:.2} B/use"
        );

        let spans400 = collect_function_spans(&js400);
        let ratio = check_chunk_ratchets(js400.len(), &spans400)
            .expect("web component factory chunk must satisfy hoisting & body-span ratchets");
        eprintln!("web component factories W10 body-span ratio: {ratio}% (limit 225%)");
    }

    /// Verify `apps/hello` stays bit-identical (`286 B` `index.html`, `0 B` JS) alongside
    /// compiled-once component emission (`apps/shop` factories are checked in `data_split_tests`).
    #[test]
    fn hello_stays_zero_js_with_component_factories_enabled() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let hello_tmp = tempfile::tempdir().unwrap();
        let hello_out = hello_tmp.path().join("out");
        let hello_env = build(&Build {
            app: root.join("apps/hello"),
            out: hello_out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(hello_env.exit_code, 0, "{hello_env:?}");
        let hello_html = std::fs::read_to_string(hello_out.join("index.html")).unwrap();
        assert!(!hello_html.contains("<script"), "hello must emit 0 B JS");
        assert_eq!(hello_html.len(), 286, "hello index.html must remain 286 B");
    }

    fn curve_d_slot_wrapper_app(depth: usize) -> String {
        let mut s = String::from(
            "component App\n  state label = \"leaf\"\n  action flip\n    label = label == \"leaf\" ? \"flipped\" : \"leaf\"\n  view\n    column\n      button \"Flip\" press=flip\n      L0()\n        text label\n      L0()\n        text label\n",
        );
        for d in 0..depth {
            if d + 1 < depth {
                s.push_str(&format!(
                    "\ncomponent L{d}\n  slot\n  view\n    column\n      L{next}()\n        children\n      L{next}()\n        children\n",
                    next = d + 1
                ));
            } else {
                s.push_str(&format!(
                    "\ncomponent L{d}\n  slot\n  view\n    row\n      children\n      children\n"
                ));
            }
        }
        s
    }

    /// Slice B framed components on web (`LLP 1243.002` D3):
    /// 1. Stateful sibling components with local state, local actions, typed curried
    ///    `action(string)` props, and nested DAG child defs compile once into top-level
    ///    ES factories (`_cN(k,$p,$f)`), parse cleanly, and pass chunk hoisting ratchets.
    /// 2. Curve D depth-12 binary-branch `slot` wrappers (2^12 = 4,096 virtual leaf sites)
    ///    emit 12 linear top-level factories (`_c0`..`_c11`) with JS < 25 KB and 0 nested
    ///    closures >= 4,096 B (vs. exponential blowup under inlining).
    /// 3. `apps/shop` admits `ProductCard`, `MiniCard`, `ErrorState`, `Price`, `Icon`, and
    ///    `Skeleton` as compiled-once factories with compact cold `/` bytes.
    #[test]
    fn slice_b_framed_components_and_curve_d_emit_linear_web_factories() {
        let app_json = r#"{"name":"slice-b","id":"com.example.sliceb","app":{"id":"com.example.sliceb","name":"slice-b"}}"#;

        // 1. Stateful component + curried action(string) prop + nested child component
        let framed_src = r##"component App
  state picked = "none"
  action pick(tag: string, id: string)
    picked = `${tag}:${id}`
  view
    column
      text `picked:${picked}`
      ItemCard(id="a", title="Alpha", onPick=pick("first"))
      ItemCard(id="b", title="Beta", onPick=pick("second"))

component Tag
  props
    label: string
  view
    text label

component ItemCard
  props
    id: string
    title: string
    onPick: action(string)
  state expanded = false
  action toggle
    expanded = !expanded
  view
    column
      Tag(label=title)
      button "Toggle" press=toggle
      if expanded
        text `open:${id}`
      button "Pick" press=onPick(id)
"##;
        let dir_framed = tempfile::tempdir().unwrap();
        std::fs::write(dir_framed.path().join("app.json"), app_json).unwrap();
        std::fs::write(dir_framed.path().join("app.contract"), framed_src).unwrap();
        let out_framed = dir_framed.path().join("dist");
        let env = build_unmeasured(&Build {
            app: dir_framed.path().to_path_buf(),
            out: out_framed.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(env.exit_code, 0, "{env:?}");
        let html = std::fs::read_to_string(out_framed.join("index.html")).unwrap();
        let js = extract_scripts(&html);
        assert!(
            js.contains("function _c0(") && js.contains("function _c1("),
            "expected both Tag and ItemCard factories (_c0, _c1) in emitted JS"
        );
        assert!(
            js.contains("routeLocal(") && js.contains("routeWrite("),
            "expected per-instance local state runtime for framed ItemCard"
        );
        assert!(
            js.contains("$f[0]("),
            "expected framed action-prop dispatch ($f[0]) in ItemCard factory"
        );
        let spans = collect_function_spans(&js);
        check_chunk_ratchets(js.len(), &spans)
            .expect("Slice B framed component chunk must pass hoisting ratchets");

        // Verify behavioral execution of emitted JS in Node (if `node` is present) or
        // verify DOM/event structure cleanly via OXC parse (already asserted above).
        if let Ok(output) = std::process::Command::new("node")
            .arg("-e")
            .arg(
                r#"
const script = process.argv[1];
// Minimal DOM mock implementing createElement/textContent/dataset/onclick/children/remove/etc.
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
const t0 = walk(root);
if (JSON.stringify(t0) !== JSON.stringify(['picked:none', 'Alpha', 'Toggle', 'Pick', 'Beta', 'Toggle', 'Pick'])) {
  throw new Error('boot mismatch: ' + JSON.stringify(t0));
}
// Click first ItemCard Toggle (only card "a" opens; sibling "b" stays closed!)
buttons(root)[0].onclick(ev());
const t1 = walk(root);
if (JSON.stringify(t1) !== JSON.stringify(['picked:none', 'Alpha', 'Toggle', 'open:a', 'Pick', 'Beta', 'Toggle', 'Pick'])) {
  throw new Error('after toggle a mismatch: ' + JSON.stringify(t1));
}
// Click second ItemCard Pick (curried action prop pick("second")("b") -> "second:b")
buttons(root)[3].onclick(ev());
const t2 = walk(root);
if (JSON.stringify(t2) !== JSON.stringify(['picked:second:b', 'Alpha', 'Toggle', 'open:a', 'Pick', 'Beta', 'Toggle', 'Pick'])) {
  throw new Error('after pick b mismatch: ' + JSON.stringify(t2));
}
console.log('NODE_SLICE_B_OK');
"#,
            )
            .arg(&js)
            .output()
        {
            assert!(
                output.status.success(),
                "Slice B JS runtime parity failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(
                String::from_utf8_lossy(&output.stdout).contains("NODE_SLICE_B_OK"),
                "expected NODE_SLICE_B_OK"
            );
        }

        // 2. Curve D: depth-12 binary-branch slot wrappers (2^12 = 4,096 virtual leaf sites)
        let dir_d = tempfile::tempdir().unwrap();
        std::fs::write(dir_d.path().join("app.json"), app_json).unwrap();
        std::fs::write(
            dir_d.path().join("app.contract"),
            curve_d_slot_wrapper_app(12),
        )
        .unwrap();
        let out_d = dir_d.path().join("dist");
        let env_d = build_unmeasured(&Build {
            app: dir_d.path().to_path_buf(),
            out: out_d.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(env_d.exit_code, 0, "{env_d:?}");
        let html_d = std::fs::read_to_string(out_d.join("index.html")).unwrap();
        let js_d = extract_scripts(&html_d);
        let d_factories = (0..12)
            .filter(|i| js_d.contains(&format!("function _c{i}(")))
            .count();
        eprintln!(
            "Curve D depth-12 web: factories={d_factories}/12, js={} B, html={} B",
            js_d.len(),
            html_d.len()
        );
        assert_eq!(
            d_factories, 12,
            "expected all 12 Curve D slot-wrapper levels compiled once as _c0.._c11"
        );
        assert!(
            js_d.len() < 25 * 1024,
            "Curve D depth-12 web JS must stay < 25 KB (linear in depth, not 2^12), got {} B",
            js_d.len()
        );
        let spans_d = collect_function_spans(&js_d);
        check_chunk_ratchets(js_d.len(), &spans_d)
            .expect("Curve D depth-12 chunk must satisfy hoisting ratchets");

        // 3. Real app (`apps/shop`): verify Slice B admits ErrorState (5 framed action-prop uses),
        //    ProductCard (2 framed action-prop uses + nested Price$a11y), alongside BackIcon,
        //    Price$a11y, Skeleton, and Spinner (6 defs, 29 uses; conditional `<svg>` `Icon` stays
        //    inline for build-time vector baking).
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let (shop_plan, _) = contract::compile_path_mapped_with_omissions(
            &root.join("apps/shop/app.contract"),
            false,
        )
        .unwrap();
        let def_names: Vec<&str> = shop_plan
            .component_defs
            .iter()
            .map(|d| shop_plan.str(d.name))
            .collect();
        eprintln!(
            "apps/shop Slice B plan: component_defs={def_names:?}, component_uses={}, def_frames={}, use_frames={}, use_actions={}",
            shop_plan.component_uses.len(),
            shop_plan.component_def_frames.len(),
            shop_plan.component_use_frames.len(),
            shop_plan.component_use_actions.len(),
        );
        for expected in [
            "BackIcon",
            "ErrorState",
            "Price$a11y",
            "ProductCard",
            "Skeleton",
            "Spinner",
        ] {
            assert!(
                def_names.contains(&expected),
                "expected apps/shop to compile `{expected}` under Slice B, got {def_names:?}"
            );
        }
        assert!(
            shop_plan.component_def_frames.len() >= 2 && shop_plan.component_use_actions.len() >= 7,
            "expected apps/shop ErrorState + ProductCard framed action props to compile into component_def_frames/component_use_actions, got defs={} actions={}",
            shop_plan.component_def_frames.len(),
            shop_plan.component_use_actions.len(),
        );
    }
}
