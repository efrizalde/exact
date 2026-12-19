//! Matrix tests covering every cell of the LLP 1192 D3.1 `(origin × position × guard)` table,
//! regex literals, JS line terminators, cooked string escapes, probe termination,
//! computed/aliased capability access, `.constructor` dynamic code, and lazy-trap rewriting.
use exact_js_admit::*;

#[test]
fn seeded_native_intl_distinguishes_type_names_and_runtime_values() {
    let check = |src: &str| check_standalone(src, GrantedCapabilities::default());
    check("export function read(Intl: string): string { return Intl; }").unwrap();
    check("export function read(f: Intl.NumberFormat) { return f.format(1); }").unwrap();
    for expression in [
        "globalThis.Intl.NumberFormat",
        "globalThis['Intl'].DateTimeFormat",
        "Intl.DateTimeFormat",
        "value.toLocaleDateString('en-US')",
        "value.toLocaleTimeString('en-US')",
    ] {
        let source = format!("export function read(value: Date) {{\n  return {expression};\n}}");
        let finding = check(&source).expect_err(expression);
        assert_eq!(finding.line, 2);
        assert!(finding.reason.contains("formatDate"), "{finding:?}");
    }
}

#[test]
fn only_cooked_fetch_grant_lines_reach_the_app_check() {
    let source = r#"
        const example = "net.fetch https:";
        export const grants = `clock
            # net.fetch https:
            secret.keep net.fetch
            net.fetchExtra https:
            net\u002efetch https://api.example.test
            net.fetch http:`;
    "#;
    let export = check_app_grants(source).unwrap().unwrap();
    assert_eq!(
        export.fetch,
        ["net.fetch https://api.example.test", "net.fetch http:"]
    );
    assert!(source[export.range].starts_with("export const grants"));
}

#[test]
fn seeded_sqlite_open_is_refused_only_as_a_grant() {
    let parse = |text: &str| entry_source("app.ts".as_ref(), text, Default::default());
    let control = r#"
        const example = "sqlite.open app:/data/items.db";
        export const grants = `clock
            # sqlite.open app:/data/items.db
            secret.keep sqlite.open
            crypto.random`;
    "#;
    let (_, granted) = parse(control).unwrap();
    assert!(granted.clock && granted.crypto_random);
    for entry in [
        r#"export const grants = "sqlite.open app:/data/items.db";"#,
        r#"export const grants = `clock
            sqlite.open\tapp:/data/items.db
            crypto.random`;"#,
        r#"export const grants = 'clock\nsqlite\u002eopen app:/data/items.db';"#,
    ] {
        let error = parse(entry).unwrap_err();
        assert!(
            error.contains("sqlite.open") && error.contains("Remove"),
            "{error}"
        );
    }
}

#[test]
fn guarded_probes_safe_math_and_granted_e14_globals_admitted_across_origins() {
    let src = r#"
        export const hasWindow = typeof window !== "undefined";
        export const hasCrypto = "crypto" in globalThis;
        export const hasFetch = typeof globalThis.fetch === "function";
        export const safeMath = Math.floor(10 / 2) + Math.max(1, 2) + .5;
        export const objKey = { window: 1, document: 2, with: 3 };
        export const member = ({ import: { meta: "import.meta" } }).import.meta;
        export const tern = (ok, item) => [ok ? [item] : [], ok ? "constructor" : ""];
        export const arrAndDestruct = (xs, i) => {
            if (!xs) { return []; }
            [xs[0]].forEach(() => {});
            const [first] = xs;
            for (const x of [first, xs[0]]) {
                void x;
            }
            return [first, xs[0], xs[i | 0], xs[i >>> 0]];
        };
        export function* gen(item) { yield [item]; }
        export async function load(item) { return await [item]; }
        export function factory(item) { return async () => await [item]; }
        export function parenAsync(item) { return (async function () { return await [item]; }); }
        export const Cls = (class { x = 1
            constructor(v) { this.v = v; }
            static constructor() { return 1; }
        });
        export class Outer extends (class Inner { constructor() { this.x = 1; } }) {
            constructor() { super(); }
        }
        export function id() {
            const now = Date.now();
            const uuid = crypto.randomUUID();
            setTimeout(() => {}, 10);
            return `${now}-${uuid}`;
        }
    "#;
    let grants = GrantedCapabilities {
        clock: true,
        timers: true,
        crypto_random: true,
    };
    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        let rep = admit_source(src, origin, grants);
        assert!(rep.passed(), "expected pass for {origin:?}: {rep:?}");
        assert_eq!(rep.guarded_probes.len(), 3);
        assert_eq!(rep.bridged_e14.len(), 3);
    }
}

#[test]
fn seeded_stateless_entry_refuses_timer_grants() {
    let path = std::path::Path::new("app.ts");
    let delay = r#"export const grants = "clock\ntimers\ncrypto.random";
        export async function delay() {
            return new Promise(done => setTimeout(() => done("ready"), 10));
        }"#;
    let error = check_app_grants(delay).unwrap_err();
    assert_eq!(&delay[error.range], delay.lines().next().unwrap());
    assert!(error.message.contains("timers") && error.message.contains("stateless"));
    assert!(error.message.contains("after("));

    let supplied = GrantedCapabilities {
        timers: true,
        ..Default::default()
    };
    for (source, grants) in [
        (delay, Default::default()),
        ("export const grants = `timers`;", Default::default()),
        ("export function run() {}", supplied),
    ] {
        assert_eq!(
            entry_source(path, source, grants).unwrap_err(),
            error.message
        );
    }
}

#[test]
fn seeded_ungranted_globals_and_lazy_trap_rewrite() {
    let top_level = "export const host = window.location;";
    assert!(!admit_source(top_level, ModuleOrigin::AppAuthored, Default::default()).passed());
    assert!(!admit_source(top_level, ModuleOrigin::NodeModules, Default::default()).passed());

    let in_fn = "export function maybeDom() { const cfg = { window: 1 }; return window.innerWidth + cfg.window; }";
    let app_rep = admit_source(in_fn, ModuleOrigin::AppAuthored, Default::default());
    assert!(!app_rep.passed());
    assert!(!app_rep.passed_after_trap_rewrite());
    assert_eq!(app_rep.findings[0].disposition, Disposition::Refused);

    // node_modules in-function site: strict passed() is FALSE until trap-rewritten!
    // Object-literal key `{ window: 1 }` MUST remain untouched valid JS!
    let dep_rep = admit_source(in_fn, ModuleOrigin::NodeModules, Default::default());
    assert!(
        !dep_rep.passed(),
        "unrewritten trap must fail strict passed()"
    );
    assert!(dep_rep.passed_after_trap_rewrite());
    assert_eq!(dep_rep.admitted_traps.len(), 1);

    let (rewritten, rep) =
        admit_and_rewrite_traps(in_fn, ModuleOrigin::NodeModules, Default::default()).unwrap();
    assert_eq!(rep.admitted_traps.len(), 1);
    assert!(rewritten.contains("{ window: 1 }"));
    assert!(rewritten.contains("ExactForbiddenGlobalError(\"window\")"));

    // Shorthand object property `{ window }` in node_modules rewrites to valid `window: <trap>`.
    let shorthand_fn = "export function snap() { return { window, ok: 1 }; }";
    let (sh_rewritten, sh_rep) =
        admit_and_rewrite_traps(shorthand_fn, ModuleOrigin::NodeModules, Default::default())
            .unwrap();
    assert_eq!(sh_rep.admitted_traps.len(), 1);
    assert!(sh_rep.admitted_traps[0].shorthand_key);
    assert!(
        sh_rewritten.contains("window: (()=>{throw new ExactForbiddenGlobalError(\"window\");})()"),
        "expected valid shorthand rewrite, got: {sh_rewritten}"
    );

    // Assignment/update/destructuring LHS targets are refused rather than emitting invalid JS.
    for lhs_fn in [
        "export function mutate() { window = 1; }",
        "export function mutate() { window ||= 1; }",
        "export function mutate() { window ??= 1; }",
        "export function mutate() { ++window; }",
        "export function mutate() { Math.random = 1; }",
        "export function mutate(x) { ({ window } = x); }",
        "export function mutate(x) { ({ a: { window } } = x); }",
        "export function mutate(x) { ({ a: { window }, b = function(){;} } = x); }",
        "export function mutate(x) { [window] = x; }",
    ] {
        assert!(
            admit_and_rewrite_traps(lhs_fn, ModuleOrigin::NodeModules, Default::default()).is_err(),
            "LHS target must be refused: {lhs_fn}"
        );
    }
}

#[test]
fn seeded_residual_dynamic_regex_terminator_escape_probe_and_constructor_bypasses_refused() {
    let cr_eval = "// comment\reval(\"1\");";
    let ls_eval = "// comment\u{2028}eval(\"1\");";
    let ps_eval = "// comment\u{2029}eval(\"1\");";
    let cases: &[(&str, &str)] = &[
        ("regex quote before eval", "let x = /\"/; eval(\"code\");"),
        (
            "regex char class quote before eval",
            "let x = /[/\"]/g; eval(\"code\");",
        ),
        (
            "postfix ++ division before eval",
            "let n = 1; n++ / eval(\"2\") / 1;",
        ),
        (
            "postfix -- division before eval",
            "let n = 1; n-- / eval(\"2\") / 1;",
        ),
        (
            "if-header regex quote before eval",
            "if (ok) /\"/; eval(\"1\");",
        ),
        (
            "while-header regex quote before eval",
            "while (ok) /\"/; eval(\"1\");",
        ),
        ("CR line comment terminator before eval", cr_eval),
        ("U+2028 line terminator before eval", ls_eval),
        ("U+2029 line terminator before eval", ps_eval),
        (
            "unicode escaped builtin import",
            "import \"n\\u006fde:fs\";",
        ),
        (
            "hex escaped computed eval",
            "export function f() { return this[\"\\x65val\"](\"1\"); }",
        ),
        (
            "in globalThis.eval probe spoof",
            "export const x = \"k\" in globalThis.eval(\"({})\");",
        ),
        (
            "typeof globalThis.eval.call probe spoof",
            "export const x = typeof globalThis.eval.call(null, \"1\");",
        ),
        (
            "array constructor.constructor dynamic code",
            "export function f() { return [].constructor.constructor(\"return process\")(); }",
        ),
        (
            "arrow function constructor dynamic code",
            "export function f() { return (() => {}).constructor(\"return 1\")(); }",
        ),
        (
            "optional chain constructor dynamic code",
            "export function f(x) { return x?.constructor(\"return 1\")(); }",
        ),
        (
            "this['eval'] computed dynamic code",
            "export function f() { return this[\"eval\"](\"code\"); }",
        ),
        (
            "this['Function'] computed dynamic code",
            "export function f() { return this[\"Function\"](\"return 1\")(); }",
        ),
        (
            "template literal computed eval",
            "export function f() { return this[`eval`](\"code\"); }",
        ),
        (
            "parenthesized computed Function",
            "export function f() { return this[(\"Function\")](\"return 1\")(); }",
        ),
        (
            "template literal constructor chain",
            "export function f() { return [][`constructor`][`constructor`](\"return 1\")(); }",
        ),
        (
            "optional chain template constructor",
            "export function f(x) { return x?.[`constructor`](\"return 1\")(); }",
        ),
        (
            "arrow fn concat computed constructor",
            "export function f() { return (() => {})[\"con\" + \"structor\"](\"return 1\")(); }",
        ),
        (
            "arrow fn interpolated template constructor",
            "export function f() { return (() => {})[`${\"con\"}structor`](\"return 1\")(); }",
        ),
        (
            "arrow fn dynamic variable bracket",
            "export function f(k) { return (() => {})[k](\"return 1\")(); }",
        ),
        (
            "function expr dynamic variable bracket",
            "export function f(k) { return (function() {})[k](\"return 1\")(); }",
        ),
        (
            "template Math.random",
            "export const x = `${Math.random()}`;",
        ),
        ("template eval", "export const x = `${eval('1')}`;"),
        (
            "nested template import",
            "export const x = `${`a${import('node:fs')}`}`;",
        ),
        ("typeof call", "export const x = typeof Math.random();"),
        (
            "bare Function",
            "export function f(s) { return Function('return ' + s)(); }",
        ),
        (
            "new Function",
            "export function f() { return new Function('return 1')(); }",
        ),
        (
            "globalThis.eval",
            "export function f() { return globalThis.eval('1'); }",
        ),
        (
            "globalThis.Function",
            "export function f() { return globalThis.Function('1'); }",
        ),
        (
            "globalThis.document",
            "export function f() { return globalThis.document; }",
        ),
        (
            "globalThis[k]",
            "export function f(k) { return globalThis[k]; }",
        ),
        (
            "dynamic import",
            "export async function f() { return import('node:fs'); }",
        ),
        (
            "import.meta",
            "export const here = () => import /* comment */ . meta.url;",
        ),
        (
            "static vm import",
            "import vm from 'vm'; export const v = vm;",
        ),
        (
            "worker_threads",
            "import wt from 'worker_threads'; export const w = wt;",
        ),
        (
            "unicode escaped eval",
            "export function f() { return \\u0065val('1'); }",
        ),
        (
            "unicode escaped Function",
            "export function f() { return \\u{46}unction('1')(); }",
        ),
        (
            "contextual keyword of division before eval",
            "const of = 1; of / eval(\"2\") / 1;",
        ),
        (
            "contextual keyword await division before eval",
            "export function f() { const await = 1; return await / eval(\"2\") / 1; }",
        ),
        (
            "property-call .if() division before eval",
            "({if:()=>1}).if() / eval(\"2\") / 1;",
        ),
        (
            "property access .return division before eval",
            "export function f(obj) { return obj.return / eval(\"2\") / 1; }",
        ),
        (
            "dynamic bracket on allowed Math.abs",
            "export function f() { const k = \"con\" + \"structor\"; return Math.abs[k](\"return 1\")(); }",
        ),
        (
            "dynamic bracket on aliased Math.abs",
            "export function f(k) { const g = Math.abs; return g[k](\"return 1\")(); }",
        ),
        (
            "dotted top.Function",
            "export function pwn() { return top.Function(\"return 1\")(); }",
        ),
        (
            "dotted this.Function",
            "export function pwn() { return this.Function(\"return 1\")(); }",
        ),
        (
            "parenthesized require builtin",
            "export const fs = require((\"node:fs\"));",
        ),
        (
            "template require builtin",
            "export const cp = require(`child_process`);",
        ),
        (
            "concatenated require builtin",
            "export const cp = require(\"child\" + \"_process\");",
        ),
        (
            "dynamic require variable",
            "export function load(m) { return require(m); }",
        ),
        (
            "aliased require",
            "export function load() { const r = require; return r(\"node:fs\"); }",
        ),
        (
            "parenthesized require",
            "export const fs = (require)(\"node:fs\");",
        ),
        (
            "numeric literal double-dot constructor",
            "export function f() { return 0..constructor.constructor(\"return 1\")(); }",
        ),
        (
            "statement block slash regex before eval",
            "{} /\"/; eval(\"2\"); /\"/;",
        ),
        (
            "ternary numeric suffix bypass",
            "export function f() { return Math.abs[true ? \"constructor\" : 0 | 0](\"return 1\")(); }",
        ),
        (
            "nullish numeric suffix bypass",
            "export function f() { return Math.abs[\"constructor\" ?? 0 | 0](\"return 1\")(); }",
        ),
        (
            "logical-or numeric suffix bypass",
            "export function f() { return Math.abs[\"constructor\" || 0 >>> 0](\"return 1\")(); }",
        ),
        (
            "contextual of variable dynamic bracket",
            "export function f() { const of = Math.abs; const k = \"constructor\"; return of[k](\"return 1\")(); }",
        ),
        (
            "destructured constructor from Math.abs",
            "export function f() { const { constructor: make } = Math.abs; return make(\"return 1\")(); }",
        ),
        (
            "shorthand destructured constructor",
            "export function f() { const { constructor } = Math.abs; return constructor(\"return 1\")(); }",
        ),
        (
            "quoted destructured constructor",
            "export function f() { const { \"constructor\": make } = Math.abs; return make(\"return 1\")(); }",
        ),
        (
            "computed destructured dynamic key",
            "export function f(k) { const { [k]: make } = Math.abs; return make(\"return 1\")(); }",
        ),
        (
            "function-expression RBrace dynamic bracket",
            "export function f() { const k = \"constructor\"; return function(){}[k](\"return 1\")(); }",
        ),
        (
            "unicode identifier division before eval",
            "const \u{03C0} = 1; \u{03C0} / eval(\"2\") / 1;",
        ),
        (
            "member module.require builtin",
            "export const fs = module.require(\"node:fs\");",
        ),
        (
            "computed module['require'] builtin",
            "export const cp = module[\"require\"](\"child_process\");",
        ),
        (
            "class field initializer calling constructor",
            "export class C { x = constructor(\"return 1\")(); }",
        ),
        (
            "with-scoped class default constructor call",
            "with (Math.abs) { class C { constructor(a = constructor(\"return 1\")()) { this.a = a; } } new C(); }",
        ),
        (
            "malformed numeric separator 0x_",
            "export const x = 0x_1;",
        ),
        (
            "malformed numeric separator 1__2",
            "export const x = 1__2;",
        ),
        (
            "malformed binary digit 0b12",
            "export const x = 0b12;",
        ),
        (
            "malformed decimal BigInt 1.0n",
            "export const x = 1.0n;",
        ),
        (
            "malformed numeric separator before multibyte unicode",
            "const x = 1_\u{03C0};",
        ),
        (
            "strict-mode leading zero separator 0_1",
            "export const x = 0_1;",
        ),
        (
            "strict-mode leading zero BigInt 01n",
            "export const x = 01n;",
        ),
        (
            "non-ident unicode escape in identifier",
            "const a\\u002Eb = 1;",
        ),
        (
            "for header condition typeof of[k] bypass",
            "const of = Math.abs, k = \"constructor\"; for (; typeof of[k](\"return 1\")(); ) break;",
        ),
    ];
    for &(label, src) in cases {
        for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
            let rep = admit_source(src, origin, GrantedCapabilities::default());
            assert!(
                !rep.passed_after_trap_rewrite(),
                "case `{label}` must be build-refused for {origin:?}: {rep:?}"
            );
        }
    }

    // Pathologically deep parenthesized key folding must refuse cleanly without stack overflow.
    let deep = format!(
        "export const x = obj[{}\"constructor\"{}];",
        "(".repeat(20_000),
        ")".repeat(20_000)
    );
    assert!(!admit_source(&deep, ModuleOrigin::NodeModules, Default::default()).passed());
}

#[test]
fn seeded_computed_and_aliased_capability_access_refused_in_app_authored() {
    let cases = [
        ("Date.now", "export function t() { return Date.now(); }"),
        (
            "Date['now']",
            "export function t() { return Date['now'](); }",
        ),
        (
            "Math['random']",
            "export function r() { return Math['random'](); }",
        ),
        (
            "Math[`random`] template",
            "export function r() { return Math[`random`](); }",
        ),
        (
            "Math['ran'+'dom'] concat",
            "export function r() { return Math['ran' + 'dom'](); }",
        ),
        (
            "Math.valueOf non-allowlisted property",
            "export function r() { return Math.valueOf(); }",
        ),
        (
            "Math['valueOf'] non-allowlisted property",
            "export function r() { return Math['valueOf'](); }",
        ),
        (
            "Math.__proto__ non-allowlisted property",
            "export function r() { return Math.__proto__; }",
        ),
        (
            "Math alias",
            "export function r() { const m = Math; return m.random(); }",
        ),
        (
            "crypto['randomUUID']",
            "export function u() { return crypto['randomUUID'](); }",
        ),
        (
            "crypto alias",
            "export function u() { const c = crypto; return c.randomUUID(); }",
        ),
    ];
    for (label, src) in cases {
        let rep = admit_source(
            src,
            ModuleOrigin::AppAuthored,
            GrantedCapabilities::default(),
        );
        assert!(
            !rep.passed(),
            "app-authored `{label}` without grants must be refused: {rep:?}"
        );
        assert!(
            !rep.findings.is_empty(),
            "app-authored `{label}` must emit a Refused finding: {rep:?}"
        );
    }
}

#[test]
fn digest_requires_a_direct_call_and_crypto_grant() {
    let grants = GrantedCapabilities {
        crypto_random: true,
        ..Default::default()
    };
    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        for (call, span_text) in [
            ("crypto.subtle.digest('SHA-256', bytes)", "crypto.subtle.digest"),
            (
                "export async function h(b) { return await crypto.subtle?.digest('SHA-256', b); }",
                "crypto.subtle?.digest",
            ),
            (
                "export async function h(b) { return await crypto?.subtle?.digest?.('SHA-256', b); }",
                "crypto?.subtle?.digest",
            ),
            (
                "export async function h(b) { return await crypto.subtle['digest']('SHA-256', b); }",
                "crypto.subtle['digest']",
            ),
        ] {
            let report = admit_source(call, origin, grants);
            assert!(report.passed(), "{origin:?}: {call}: {report:?}");
            let mark = &report.bridged_e14[0];
            assert_eq!(&call[mark.byte_start..mark.byte_end], span_text);
            assert!(!admit_source(call, origin, Default::default()).passed());
        }
        for value in [
            "crypto.subtle",
            "crypto.subtle.digest",
            "crypto.subtle.sign()",
            "crypto.subtle.digest = other",
            "crypto.subtle.digest(crypto)",
            "crypto.subtle.digest.call(null, 'SHA-256', bytes)",
            "crypto.subtle.digest?.call(null, 'SHA-256', bytes)",
            "crypto.subtle[method]('SHA-256', bytes)",
            "crypto.subtle.constructor",
        ] {
            let report = admit_source(value, origin, grants);
            assert!(!report.passed(), "{origin:?}: {value}");
            if origin == ModuleOrigin::AppAuthored {
                let in_fn = format!("export function f() {{ return {value}; }}");
                assert!(
                    !admit_source(&in_fn, origin, grants).passed_after_trap_rewrite(),
                    "AppAuthored in-fn must refuse: {value}"
                );
            }
        }
    }
    let ungranted_dep =
        "export async function h(b) { return await crypto?.subtle?.digest?.('SHA-256', b); }";
    let (rewritten, report) =
        admit_and_rewrite_traps(ungranted_dep, ModuleOrigin::NodeModules, Default::default())
            .unwrap();
    assert!(report.passed_after_trap_rewrite(), "{report:?}");
    assert!(
        rewritten.contains("ExactForbiddenGlobalError(\"crypto.subtle.digest\")"),
        "{rewritten}"
    );
}

#[test]
fn seeded_array_annotations_leave_runtime_keys_checked() {
    let src = r#"
        export function collect(key: number, first: string[], ...args: unknown[]): unknown[] {
            const result: unknown[] = [first, ...args];
            return result;
        }
    "#;
    let check = |source| admit_source(source, ModuleOrigin::AppAuthored, Default::default());
    let report = check(src);
    assert!(report.passed(), "{report:?}");

    let indexed = src.replace("return result", "return [result[key]]");
    let report = check(&indexed);
    let [key] = report.findings.as_slice() else {
        panic!("{report:?}");
    };
    assert_eq!(key.symbol, "[<dynamic>]");
    assert_eq!(&indexed[key.byte_start..key.byte_end], "[key]");
    assert!(!check("function f(args) { return args[]; }").passed());
}

#[test]
fn seeded_numeric_indices() {
    let numeric = [
        "for (let i = 0; i < 2; i++) a[i] = i;",
        "function f(a) { const start = 1, offset = 2; return a[start + offset]; }",
        "function f(a) { const i = -1; return a[i]; }",
        "function f(a) { for (var b = a, i = 0; i < 3; i++) a[i] = b[i]; }",
        "function f(a) { for (let i = 2; i >= 0; --i) a[i]++; }",
        "function f(a) { for (var i = -1, n = a.length; ++i < n;) a[i] = i; }",
        "function f(a) { let i = 0; i += 1; return a?.[i]; }",
        "function f(a) { const i = 1; return () => a[i]; }",
        "function f(a) { var i = 1; i = 3; i -= 2; return a[i + 1]; }",
        "function f(a) { let i = 0; a[i++] = a[++i]; }",
        "function f(a) { for (let i = a.length - 1; i >= 0; i--) a[i]; }",
        "function f(a, flag) { return a[flag ? a.length - 1 : 0]; }",
        "function f(a, flag) { if (flag) for (var i = 1; i > 0; i--) a[i]; }",
        "function f(a) { let i = 0; { let i = 'word'; i = 'other'; } return a[i]; }",
    ];
    let unknown = [
        "function f(a, i) { return a[i]; }",
        "function f(a) { let i = 0; return i => a[i]; }",
        "function f(a) { let i = 0; a[i]; i = 'word'; }",
        "function f(a) { let i = 0; function set(x) { i = x; } return a[i]; }",
        "function f(a) { let i = 0; i += 's'; return a[i]; }",
        "function f(a) { let i = 0; [i] = a; return a[i]; }",
        "function f(a) { let i = 0; for (i of a) a[i]; }",
        "function f(a) { const [i] = [0]; return a[i]; }",
        "function f(a) { const i = 0; return i[a]; }",
        "function f(a) { const i = 0; return { [i]: a }; }",
        "function f(a) { var i = 'word'; for (var i = 0; i < 3; i++) a[i]; }",
        "function f(a) { a[i]; for (var i = 0; i < 3; i++) {} }",
        "function f(a) { var i = 0; return () => a[i]; }",
        "function f(a, flag) { if (flag) var i = 0; return a[i]; }",
        "function f(a, flag) { if (flag) for (var i = 0; i < 3; i++) {} return a[i]; }",
        "function f(a, i) { var i = 0; return a[i]; }",
        "function f(a, i) { return a[i + 1]; }",
        "function f(a, i) { return a[i++]; }",
        "function f(a) { let i = 0; ({ i } = a); return a[i]; }",
        "function f(a) { let i = 0; for (i in a) a[i]; }",
        "function f(a) { const i = 0; return a[i + '0']; }",
        "function f(a, i) { return a[i ? 0 : 'word']; }",
        "function f(a, i) { return a[a[i] - 1]; }",
        "let i = 0; function f(a) { return a[i]; }",
        "function f(a) { let i = 0; return a[i];",
    ];

    for origin in [ModuleOrigin::AppAuthored, ModuleOrigin::NodeModules] {
        for src in unknown {
            let report = admit_source(src, origin, Default::default());
            assert!(
                report.findings.iter().any(|f| f.symbol == "[<dynamic>]"),
                "{origin:?} {src} {report:?}"
            );
        }
        for src in numeric {
            let (out, report) = admit_and_rewrite_traps(src, origin, Default::default())
                .unwrap_or_else(|e| panic!("{origin:?} {src} {e:?}"));
            assert!(report.passed());
            assert_eq!(out, src);
        }
    }
}
