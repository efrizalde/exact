//! Substitution is capture-free: over generated expressions whose binders
//! and free names share a small pool, substituting then evaluating agrees
//! with evaluating each replacement first and binding its value.

use super::subst::substituted;
use crate::ast::{BinOp, Expr};
use crate::Span;
use std::collections::BTreeMap;

const NAMES: [&str; 4] = ["a", "b", "o", "p"];

#[test]
fn a_repeated_computed_prop_is_evaluated_once_per_binding() {
    let evaluations = range_calls(
        r#"component App
  state n = 3
  view
    Counted(values=range(n))
component Counted
  props
    values: number[]
  view
    text `${values.length}/${values.length > 0}`
"#,
    );
    assert_eq!(evaluations, 1, "the two reads share their computed value");
}

/// Sharing a computed prop's reads is bounded as placing a derive is, and
/// an overrun is refused: left unshared, each of 3,000 reads would copy the
/// caller's `range(n)`.
#[test]
fn sharing_past_the_placement_budget_is_refused_not_dropped() {
    let source = |reads: usize| {
        let list = vec!["values.length"; reads].join(", ");
        format!("component App\n  state n = 3\n  view\n    Counted(values=range(n))\ncomponent Counted\n  props\n    values: number[]\n  view\n    text `${{[{list}].length}}`\n")
    };
    assert_eq!(range_calls(&source(1_000)), 1, "shared under the budget");
    let over = crate::parse(&source(3_000)).unwrap();
    let e = super::inline(&over).unwrap_err();
    assert_eq!(e.id, "syntax-derive-size", "{e:?}");
    assert!(e.message.contains("`Counted`"), "{}", e.message);
    // Refused prop sharing drops the use rather than expanding unshared copies.
    let (expanded, errors) = super::expand_typed(&over);
    assert!(
        errors.iter().any(|err| err.id == "syntax-derive-size"),
        "{errors:?}"
    );
    assert_eq!(
        count_calls(&expanded.root.view, "range"),
        0,
        "a refused prop must not expand into unshared copies"
    );

    // An unrelated large expression that never reads the computed prop is not
    // subject to the prop-sharing placement budget.
    let literals = vec!["1"; 4_096].join(", ");
    let unrelated = format!(
        "component App\n  state n = 3\n  view\n    Counted(values=range(n))\ncomponent Counted\n  props\n    values: number[]\n  view\n    column\n      text `${{values.length + values.length}}`\n      text `${{[{literals}].length}}`\n"
    );
    assert_eq!(
        range_calls(&unrelated),
        1,
        "an unrelated 4,096-literal list must not trip prop-sharing placement"
    );
}

fn range_calls(src: &str) -> usize {
    let view = super::inline(&crate::parse(src).unwrap()).unwrap();
    count_calls(&view, "range")
}

fn count_calls(view: &[crate::Node], name: &str) -> usize {
    crate::Node::walk(view)
        .flat_map(crate::Node::exprs)
        .flat_map(Expr::walk)
        .filter(|e| matches!(e, Expr::Call(f, _, _) if f == name))
        .count()
}

#[test]
fn a_forwarded_argument_shares_its_repeated_prop_reads() {
    let calls = range_calls(
        r#"component App
  state n = 3
  view
    Box(values=range(n))
component Box
  props
    values: number[]
  view
    Counted(count=values.length + values.length)
component Counted
  props
    count: number
  view
    text `${count}/${count}`
"#,
    );
    assert_eq!(calls, 1, "the argument and its reads share one evaluation");
}

#[test]
fn an_inject_read_twice_in_one_binding_is_evaluated_once() {
    // Only the fill sees the range. The next sibling reads the wrapper's list.
    let calls = range_calls(
        r#"component App
  state n = 3
  provide
    values = range(n)
  view
    Wrapper()
      Counted()
component Wrapper
  slot
  provide
    values = []
  view
    column
      children
      Counted()
component Counted
  inject
    values: number[]
  view
    text `${values.length}/${values.length}`
"#,
    );
    assert_eq!(calls, 1);
}

#[test]
fn prop_sharing_keeps_handlers_and_clock_readers_inline() {
    let file = crate::parse(
        r#"fn stamp() -> number = performanceNow()
component App:
  state n = 3
  derive stamp = n
  derive time = later
  derive later = stamp()
  action save(value: number):
    n = value
  view:
    Cell(value=stamp * 2, direct=performanceNow() + 0, indirect=stamp() + 0, derived=time + 0, go=save)
component Cell:
  props:
    value: number
    direct: number
    indirect: number
    derived: number
    go: action
  derive twice = value + value
  view:
    column:
      text `${twice}`
      text `${direct}/${direct}/${indirect}/${indirect}/${derived}/${derived}`
      button press=go(value + value):
        text "save"
"#,
    )
    .unwrap();
    let view = super::inline(&file).unwrap();
    assert_eq!(count_calls(&view, "performanceNow"), 2);
    assert_eq!(count_calls(&view, "stamp"), 2);
    let handler = crate::Node::walk(&view)
        .find_map(|node| match node {
            crate::Node::Element { tag, attrs, .. } if tag == "button" => {
                attrs.iter().find(|a| a.name == "press").map(|a| &a.value)
            }
            _ => None,
        })
        .unwrap();
    let Expr::Call(_, args, _) = handler else {
        panic!("handler: {handler:?}")
    };
    assert!(matches!(&args[0], Expr::Binary(BinOp::Add, a, b, _)
        if matches!(**a, Expr::Binary(BinOp::Mul, ..)) && matches!(**b, Expr::Binary(BinOp::Mul, ..))));
    let expressions = || crate::Node::walk(&view).flat_map(crate::Node::exprs);
    assert!(expressions().any(|e| matches!(e, Expr::Let { .. })));
    let clock = expressions()
        .find(|e| {
            e.walk()
                .any(|e| matches!(e, Expr::Ident(n, _) if n == "time"))
        })
        .unwrap();
    assert!(!clock.walk().any(|e| matches!(e, Expr::Let { .. })));
}

#[test]
fn expansion_refuses_a_file_without_a_component() {
    for src in [
        "",
        "type Data = {\n  n: number,\n}\nfn one() -> number = 1\n",
        "always \"a is one\"\n  expect state a == 1\n",
    ] {
        let file = crate::parse(src).unwrap();
        let expected = crate::SyntaxError {
            id: "analyze-no-component",
            message: "a file needs a component".into(),
            span: Span::point(1, 1),
        };
        assert_eq!(super::expand(&file).unwrap_err(), expected);
        assert_eq!(super::expand_mapped(&file).unwrap_err(), expected);
        assert_eq!(super::inline(&file).unwrap_err(), expected);
        for errors in [
            super::expand_all(&file, false).1,
            super::expand_all(&file, true).1,
            super::expand_checked(&file, false).1,
            super::expand_checked(&file, true).1,
            super::expand_typed(&file).1,
        ] {
            assert_eq!(errors, vec![expected.clone()]);
        }
    }
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn name(&mut self) -> String {
        NAMES[self.below(NAMES.len() as u64) as usize].to_owned()
    }
}

fn expr(rng: &mut Rng, depth: u32) -> Expr {
    let s = Span::default();
    let pick = if depth == 0 {
        rng.below(3)
    } else {
        rng.below(8)
    };
    match pick {
        0 => Expr::Number(rng.below(4) as f64, s),
        1 | 2 => Expr::Ident(rng.name(), s),
        3 => Expr::Some(Box::new(expr(rng, depth - 1)), s),
        4 => Expr::None(s),
        5 => Expr::Binary(
            BinOp::Add,
            Box::new(expr(rng, depth - 1)),
            Box::new(expr(rng, depth - 1)),
            s,
        ),
        6 => Expr::Ternary(
            Box::new(Expr::Binary(
                BinOp::Eq,
                Box::new(expr(rng, depth - 1)),
                Box::new(expr(rng, depth - 1)),
                s,
            )),
            Box::new(expr(rng, depth - 1)),
            Box::new(expr(rng, depth - 1)),
            s,
        ),
        _ => Expr::Match {
            subject: Box::new(expr(rng, depth - 1)),
            var: rng.name(),
            some: Box::new(expr(rng, depth - 1)),
            none: Box::new(expr(rng, depth - 1)),
            span: s,
        },
    }
}

#[derive(Debug, Clone, PartialEq)]
enum V {
    Num(f64),
    Opt(Option<Box<V>>),
    /// A type error or an unbound name: poisons whatever reads it.
    Wrong,
}

fn eval(e: &Expr, env: &BTreeMap<String, V>) -> V {
    match e {
        Expr::Number(n, _) => V::Num(*n),
        Expr::Ident(n, _) => env.get(n).cloned().unwrap_or(V::Wrong),
        Expr::Some(x, _) => match eval(x, env) {
            V::Wrong => V::Wrong,
            v => V::Opt(Some(Box::new(v))),
        },
        Expr::None(_) => V::Opt(None),
        Expr::Binary(BinOp::Add, a, b, _) => match (eval(a, env), eval(b, env)) {
            (V::Num(a), V::Num(b)) => V::Num(a + b),
            _ => V::Wrong,
        },
        Expr::Ternary(c, a, b, _) => {
            let Expr::Binary(BinOp::Eq, l, r, _) = &**c else {
                unreachable!()
            };
            match (eval(l, env), eval(r, env)) {
                (V::Wrong, _) | (_, V::Wrong) => V::Wrong,
                (l, r) if l == r => eval(a, env),
                _ => eval(b, env),
            }
        }
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => match eval(subject, env) {
            V::Opt(Some(v)) => {
                let mut inner = env.clone();
                inner.insert(var.clone(), *v);
                eval(some, &inner)
            }
            V::Opt(None) => eval(none, env),
            _ => V::Wrong,
        },
        other => unreachable!("not generated: {other:?}"),
    }
}

fn value(rng: &mut Rng) -> V {
    match rng.below(3) {
        0 => V::Num(rng.below(4) as f64),
        1 => V::Opt(None),
        _ => V::Opt(Some(Box::new(V::Num(rng.below(4) as f64)))),
    }
}

#[test]
fn substitution_never_captures_a_replacements_free_name() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut renamed = 0;
    for _ in 0..20_000 {
        let e = expr(&mut rng, 4);
        let mut subst = BTreeMap::new();
        for name in NAMES {
            if rng.below(2) == 0 {
                subst.insert(name.to_owned(), expr(&mut rng, 2));
            }
        }
        let env: BTreeMap<String, V> = NAMES
            .iter()
            .map(|n| (n.to_string(), value(&mut rng)))
            .collect();
        let mut bound = env.clone();
        for (name, replacement) in &subst {
            bound.insert(name.clone(), eval(replacement, &env));
        }
        let result = substituted(&e, &subst, &Default::default());
        renamed += format!("{result:?}").contains('@') as u32;
        assert_eq!(
            eval(&result, &env),
            eval(&e, &bound),
            "\n{e:?}\nunder {subst:?}\nbecame {result:?}"
        );
    }
    // The generator does produce captures for the renaming to avoid.
    assert!(renamed > 1_000, "{renamed} renamed binders");
}

/// A derive DAG in source form: each derive reads props, earlier derives,
/// branches, `and`, `match`, and `fail()` (which traps where evaluated).
fn derive_source(rng: &mut Rng, derives: usize) -> String {
    fn expr(rng: &mut Rng, depth: u32, earlier: usize) -> String {
        let pick = if depth == 0 {
            rng.below(4)
        } else {
            rng.below(10)
        };
        let sub = |rng: &mut Rng| expr(rng, depth.saturating_sub(1), earlier);
        match pick {
            0 => rng.below(3).to_string(),
            1 => "p".into(),
            2 if earlier > 0 => format!("d{}", rng.below(earlier as u64)),
            2 | 3 => "fail()".into(),
            4 | 5 => format!("({} + {})", sub(rng), sub(rng)),
            6 => format!(
                "({} == {} ? {} : {})",
                sub(rng),
                sub(rng),
                sub(rng),
                sub(rng)
            ),
            7 => format!("({} == {} && {} == 0)", sub(rng), sub(rng), sub(rng)),
            8 => format!(
                "match o {{ case some(v) => (v + {}), case none => {} }}",
                sub(rng),
                sub(rng)
            ),
            _ => format!(
                "(d{} + d{})",
                rng.below(earlier.max(1) as u64),
                rng.below(earlier.max(1) as u64)
            )
            .replace("d0", if earlier == 0 { "p" } else { "d0" }),
        }
    }
    let mut src = String::from("component C\n  props\n    p: number\n    o: option<number>\n");
    for i in 0..derives {
        src.push_str(&format!("  derive d{i} = {}\n", expr(rng, 3, i)));
    }
    let reads: Vec<String> = (0..derives).map(|i| format!("${{d{i}}}")).collect();
    src + &format!("  view\n    text `{}`\n", reads.join(" "))
}

/// Evaluate with a trap for `fail()` and for any operand a trap produced,
/// reading a derive by evaluating its authored body where it is read (the
/// meaning resolution must keep), or by what a `let` bound.
fn run(e: &Expr, env: &BTreeMap<String, V>, bodies: &BTreeMap<String, Expr>) -> Result<V, ()> {
    let num = |v: V| match v {
        V::Num(n) => Ok(n),
        _ => Err(()),
    };
    Ok(match e {
        Expr::Number(n, _) => V::Num(*n),
        Expr::Some(x, _) => V::Opt(Some(Box::new(run(x, env, bodies)?))),
        Expr::None(_) => V::Opt(None),
        Expr::Ident(n, _) => match env.get(n) {
            Some(v) => v.clone(),
            None => run(bodies.get(n).ok_or(())?, env, bodies)?,
        },
        Expr::Call(..) => return Err(()),
        Expr::Binary(BinOp::Add, a, b, _) => {
            V::Num(num(run(a, env, bodies)?)? + num(run(b, env, bodies)?)?)
        }
        Expr::Binary(BinOp::Eq, a, b, _) => {
            V::Num((run(a, env, bodies)? == run(b, env, bodies)?) as u8 as f64)
        }
        Expr::Binary(BinOp::And, a, b, _) => match run(a, env, bodies)? {
            V::Num(n) if n != 0.0 => run(b, env, bodies)?,
            other => other,
        },
        Expr::Ternary(c, a, b, _) => match run(c, env, bodies)? {
            V::Num(n) if n != 0.0 => run(a, env, bodies)?,
            _ => run(b, env, bodies)?,
        },
        Expr::Match {
            subject,
            var,
            some,
            none,
            ..
        } => match run(subject, env, bodies)? {
            V::Opt(Some(v)) => {
                let mut inner = env.clone();
                inner.insert(var.clone(), *v);
                run(some, &inner, bodies)?
            }
            _ => run(none, env, bodies)?,
        },
        Expr::Let {
            name, value, body, ..
        } => {
            let mut inner = env.clone();
            inner.insert(name.clone(), run(value, env, bodies)?);
            run(body, &inner, bodies)?
        }
        other => unreachable!("not generated: {other:?}"),
    })
}

#[test]
fn shared_prop_reads_preserve_substitution_under_branches_and_binders() {
    let mut rng = Rng(0x6a09_e667_f3bc_c909);
    let names = NAMES.iter().map(|n| n.to_string()).collect();
    let empty = BTreeMap::new();
    let records = Default::default();
    let mut shared = 0;
    for _ in 0..3_000 {
        let e = expr(&mut rng, 4);
        let replacements = NAMES
            .iter()
            .map(|n| {
                let value = if rng.below(4) == 0 {
                    Expr::Call("fail".into(), Vec::new(), Span::default())
                } else {
                    expr(&mut rng, 2)
                };
                (n.to_string(), value)
            })
            .collect();
        let bound = super::derives::share_props(&e, &names, "C").unwrap();
        shared += bound
            .walk()
            .filter(|e| matches!(e, Expr::Let { .. }))
            .count();
        let expected = substituted(&e, &replacements, &records);
        let actual = substituted(&bound, &replacements, &records);
        let env = NAMES
            .iter()
            .map(|n| (n.to_string(), value(&mut rng)))
            .collect();
        assert_eq!(
            run(&actual, &env, &empty),
            run(&expected, &env, &empty),
            "{e:?} under {replacements:?} became {actual:?}"
        );
    }
    assert!(shared > 100, "{shared} repeated prop reads were bound");
}

#[test]
fn a_shared_derive_is_evaluated_exactly_where_its_readers_evaluated_it() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let (mut shared, mut traps) = (0, 0);
    for _ in 0..3_000 {
        let derives = 1 + rng.below(5) as usize;
        let src = derive_source(&mut rng, derives);
        let file = crate::parse(&src).unwrap_or_else(|e| panic!("{e}\n{src}"));
        let c = &file.components[0];
        let resolved = super::resolved_derives(c).unwrap();
        let authored: BTreeMap<String, Expr> = c
            .derives
            .iter()
            .map(|d| (d.name.clone(), d.expr.clone()))
            .collect();
        for p in [0.0, 1.0, 2.0] {
            for o in [V::Opt(None), V::Opt(Some(Box::new(V::Num(1.0))))] {
                let env = BTreeMap::from([("p".to_owned(), V::Num(p)), ("o".to_owned(), o)]);
                for (derive, expr) in &resolved {
                    let lazily = run(&derive.expr, &env, &authored);
                    // Every derive a resolved form reads is bound by a `let`.
                    let now = run(expr, &env, &BTreeMap::new());
                    assert_eq!(
                        now, lazily,
                        "\n{src}\n`{}` resolved to {expr:?}",
                        derive.name
                    );
                    traps += lazily.is_err() as u32;
                }
            }
        }
        shared += resolved
            .iter()
            .filter(|(_, e)| format!("{e:?}").contains("Let {"))
            .count() as u32;
    }
    // The generator does share values, and does skip traps.
    assert!(
        shared > 500 && traps > 500,
        "{shared} shared, {traps} traps"
    );
}

/// A statement `let` (LLP 1035.005.000 D2) binds for the rest of its block:
/// a replacement that mentions its name renames it apart there, and the
/// statements before it and after its block keep the outer name.
#[test]
fn a_statement_let_is_renamed_apart_from_a_replacement_for_the_rest_of_its_block() {
    use super::subst::{subst_stmts, Subst};
    use crate::ast::Stmt;
    let s = Span::default();
    let id = |n: &str| Expr::Ident(n.into(), s);
    let assign = |target: &str, expr: Expr| Stmt::Assign {
        target: target.into(),
        expr,
        span: s,
    };
    let add = |a: Expr, b: Expr| Expr::Binary(BinOp::Add, Box::new(a), Box::new(b), s);
    // `x = b; if c { let a = 1; x = a + b }; x = a`, with `b` replaced by the
    // parent's `a`.
    let body = vec![
        assign("x", id("b")),
        Stmt::If {
            cond: id("c"),
            then: vec![
                Stmt::Let {
                    name: "a".into(),
                    expr: Expr::Number(1.0, s),
                    span: s,
                },
                assign("x", add(id("a"), id("b"))),
            ],
            otherwise: Vec::new(),
            span: s,
        },
        assign("x", id("a")),
    ];
    let map = BTreeMap::from([("b".to_owned(), id("a"))]);
    let out = subst_stmts(
        &body,
        &mut Subst::new(&map, &Default::default()),
        &BTreeMap::new(),
    );
    let Stmt::If { then, .. } = &out[1] else {
        panic!("{out:?}")
    };
    assert_eq!(
        then,
        &vec![
            Stmt::Let {
                name: "a@1".into(),
                expr: Expr::Number(1.0, s),
                span: s,
            },
            assign("x", add(id("a@1"), id("a"))),
        ]
    );
    assert_eq!(out[0], assign("x", id("a")));
    assert_eq!(out[2], assign("x", id("a")));
}

/// A tab panel's contents are one arm (LLP 1075.003 §9.14) in typed
/// expansion as in ordinary: a role passed as a typed prop reaches the
/// element ascribed, and is still the literal `"tabpanel"`.
#[test]
fn a_tab_panel_is_one_arm_in_both_expansions() {
    use crate::Node;
    let src = "routes nav
  tab a \"/\"
  tab b \"/b\"

component App
  view
    main navigationKey=`${top(nav).id}` navigationBack=\"back\"
      for t in nav.tabs key=t.name
        Panel(kind=\"tabpanel\", name=t.name)

component Panel
  props
    kind: string
    name: string
  view
    column role=kind id=`panel-${name}`
      Editor()

component Editor
  state draft = \"\"
  view
    text draft
    Label()

component Label
  view
    text \"edit\"
";
    for role in [
        r#""tabpanel""#,
        r#"`tab${"panel"}`"#,
        r#"`${"tab"}pa${"nel"}`"#,
    ] {
        let source = src.replace(r#""tabpanel""#, role);
        let file = crate::parse(&source).unwrap();
        let plain = super::expand(&file).unwrap();
        let (typed, errors) = super::expand_typed(&file);
        assert!(errors.is_empty(), "{errors:?}");
        let (app, bodies, errors) =
            super::expand_selective(&file, &["Editor".into()].into(), false);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(app.root.name, "App");
        assert_eq!(app.root.states[0].name, "nav");
        assert!(
            matches!(&bodies[2].view[1], Node::Element { tag, instance: 1, .. } if tag == "text")
        );

        fn whens(nodes: &[Node]) -> usize {
            Node::walk(nodes)
                .filter(|n| matches!(n, Node::When { .. }))
                .count()
        }
        assert_eq!(whens(&plain.root.view), 1);
        assert_eq!(whens(&typed.root.view), 1);
        let implicit = source.replace(r#" navigationBack="back""#, "");
        let implicit = crate::parse(&implicit).unwrap();
        let (implicit, errors) = super::expand_typed(&implicit);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(whens(&implicit.root.view), 1);
        assert_eq!(implicit.owners, plain.owners);
        assert_eq!(plain.owners, typed.owners);
        assert!(matches!(
            plain.owners.last(),
            Some(super::Owner::Arm { arm: 0, .. })
        ));
    }
    let dynamic = src.replace(r#""tabpanel""#, "`tab${t.name}`");
    let expanded = super::expand(&crate::parse(&dynamic).unwrap()).unwrap();
    assert!(!Node::walk(&expanded.root.view).any(|n| matches!(n, Node::When { .. })));
}

#[test]
fn only_the_outlet_panel_owns_a_lazy_arm() {
    use crate::Node;
    let file = crate::parse(
        r#"routes nav:
  tab home "/" Screen
  tab saved "/saved" Screen
component App:
  view:
    main:
      outlet
component Screen:
  view:
    column:
      column role="tabpanel":
        text "Local"
"#,
    )
    .unwrap();
    let app = super::expand(&file).unwrap();
    let panels: Vec<_> = Node::walk(&app.root.view)
        .filter_map(|node| match node {
            Node::Element {
                attrs, children, ..
            } if attrs.iter().any(|a| a.name == "role") => Some(matches!(
                children.as_slice(),
                [Node::When {
                    cond: Expr::Bool(true, _),
                    ..
                }]
            )),
            _ => None,
        })
        .collect();
    assert_eq!(panels, [true, false, false]);
}

#[test]
fn a_renamed_expression_let_preserves_call_heads_and_renames_value_references() {
    let span = Span::default();
    let id = |name: &str| Expr::Ident(name.into(), span);
    let call = |name: &str, args| Expr::Call(name.into(), args, span);
    let expr = Expr::Let {
        name: "pick".into(),
        value: Box::new(Expr::Number(7.0, span)),
        body: Box::new(call("pick", vec![id("pick"), id("extra")])),
        span,
    };
    let map = BTreeMap::from([
        ("pick".into(), call("choose", vec![Expr::Number(3.0, span)])),
        ("extra".into(), id("pick")),
    ]);
    let records = Default::default();
    let got = substituted(&expr, &map, &records);
    let Expr::Let { name, body, .. } = got else {
        panic!("{got:?}")
    };
    assert_ne!(name, "pick");
    assert_eq!(*body, call("pick", vec![id(&name), id("pick")]));
    assert_eq!(
        substituted(&call("pick", vec![id("extra")]), &map, &records),
        call("choose", vec![Expr::Number(3.0, span), id("pick")])
    );
}

/// The gate arms production inlining actually builds (`expand_all`) for a view
/// `match` of `k` arms, `used` of which mount a `Card`: each built gate is a
/// `match` of all `k` arms.
fn gate_arms(k: usize, used: usize, force_all: bool) -> usize {
    let variants: String = (0..k).map(|i| format!("  | V{i}\n")).collect();
    let case = |i: usize| match i < used {
        true => format!("        V{i}:\n          Card(id=\"c{i}\")\n"),
        false => format!("        V{i}:\n          text(\"v{i}\")\n"),
    };
    let cases: String = (0..k).map(case).collect();
    let src = format!("enum Mode =\n{variants}component App:\n  state m: Mode = Mode.V0\n  view:\n    column:\n      match m:\n{cases}component Card(id: string):\n  view:\n    text(id)\n");
    let file = crate::parse(&src).unwrap();
    super::vnext::ARM_GATE_ARMS.with(|c| c.set(0));
    super::vnext::FORCE_ALL_ARM_GATES.with(|f| f.set(force_all));
    let _expanded = crate::expand_all(&file, false);
    super::vnext::FORCE_ALL_ARM_GATES.with(|f| f.set(false));
    super::vnext::ARM_GATE_ARMS.with(|c| c.get())
}

/// The cost law (W10) of a view `match`'s arm gates measured through production
/// `expand_all`: `u` arms that can mount an instance build `u·k` gate arms, and
/// a `match` with none builds none, at two and sixteen arms.
fn arm_gate_law(force_all: bool) -> Vec<String> {
    let mut found = Vec::new();
    for k in [2, 16] {
        for used in [0, 1] {
            let (got, bound) = (gate_arms(k, used, force_all), used * k);
            if got != bound {
                found.push(format!(
                    "k = {k}, {used} used: {got} gate arms, bound {bound}"
                ));
            }
        }
    }
    found
}

#[test]
fn seeded_a_match_builds_gates_only_for_arms_that_can_mount_an_instance() {
    assert_eq!(arm_gate_law(false), Vec::<String>::new());
    // Seed: every arm's gate built inside inline_match_arms, used or not.
    let every = arm_gate_law(true);
    let want = "k = 16, 0 used: 256 gate arms, bound 0";
    assert!(every.iter().any(|f| f == want), "{every:#?}");
}

#[test]
fn gated_device_fact_is_lifted_per_instance_and_hoisted_refreshes_rewrite() {
    let gated = crate::parse(
        "type VP = {\n  width: number,\n}\ncomponent App:\n  state flag = true\n  view:\n    Child(active=flag)\ncomponent Child:\n  props:\n    active: bool\n  resource vp = exactViewport() when active as shape VP\n  view:\n    text `${vp.width}`\n",
    )
    .unwrap();
    let expanded = super::expand(&gated).unwrap();
    assert!(!expanded.root.resources.iter().any(|r| r.name == "vp@Child"));
    assert_eq!(expanded.root.resources.len(), 1);
    // The instance's own row, not the root's one shared row.
    assert_eq!(expanded.owned.len(), 1);
    assert_eq!(expanded.owned[0].name, expanded.root.resources[0].name);
    assert_eq!(expanded.owned[0].component, "Child");
    assert!(matches!(
        expanded.root.resources[0].gate.as_ref(),
        Some(Expr::Ident(name, _)) if name == "flag"
    ));

    let refreshed = crate::parse(
        "type VP = {\n  width: number,\n}\ncomponent App:\n  view:\n    Child()\ncomponent Child:\n  resource vp = exactViewport() as shape VP\n  mutation save as shape number refreshes vp\n  view:\n    text `${vp.width}`\n",
    )
    .unwrap();
    let expanded = super::expand(&refreshed).unwrap();
    assert!(expanded.root.resources.iter().any(|r| r.name == "vp@Child"));
    assert_eq!(expanded.root.mutations.len(), 1);
    assert_eq!(expanded.root.mutations[0].refreshes[0].0, "vp@Child");
}

#[test]
fn an_oversized_dispatcher_is_explained_before_any_body_is_copied() {
    let mut src = String::from("component App\n  state n = 0\n  action move(by: number)\n");
    src += &"    n = by\n".repeat(61);
    src += "  action run(k: string)\n";
    for i in 1..=20 {
        src += &format!("    if k == \"c{i}\"\n      move({i})\n");
    }
    src += "  view\n    column keydown=run\n      text `${n}`\n";
    let overlapping = src.replace("\"c20\"", "\"c1\"");
    for (source, dispatcher) in [(&src, true), (&overlapping, false)] {
        let file = crate::parse(source).unwrap();
        let (out, errors) = super::calls::expand_file(&file);
        assert!(matches!(out, std::borrow::Cow::Borrowed(_)));
        let [error] = errors.as_slice() else {
            panic!("{errors:?}");
        };
        assert_eq!(error.id, "syntax-call-size");
        assert_eq!(
            source.lines().nth(error.span.line as usize - 1),
            Some("      move(17)")
        );
        assert!(error.message.contains("1260 statements"), "{error:?}");
        assert!(error.message.contains("20 calls to `move`"), "{error:?}");
        assert_eq!(error.message.contains("`match`"), dispatcher, "{error:?}");
    }
}

#[test]
fn calls_without_locals_keep_later_parameters_and_bindings_numbered() {
    let file = crate::parse(
        r#"component App:
  state n = 0
  action start:
    relay()
  action relay:
    store(1)
  action store(value: number):
    let local = value
    n = local
  action later(value: number):
    let copy = value
    store(copy)
  view:
    button "Start" press=start
"#,
    )
    .unwrap();
    let (mut expanded, errors) = super::calls::expand_file(&file);
    assert!(errors.is_empty(), "{errors:?}");
    let actions = &mut expanded.to_mut().components[0].actions;
    super::calls::hygiene(actions, &super::record_constructors(&file));
    // The first two callers draw four and three names, including store's local.
    let later = &actions[3];
    assert_eq!(later.params[0].name, "value@c8");
    assert!(matches!(&later.body[0], crate::ast::Stmt::Let { name, .. } if name == "copy@b9"));
}

#[test]
fn route_screens_and_their_subsections_refuse_visit_owned_pages() {
    for screen in ["Screen", "Feed"] {
        let file = crate::parse(&format!(
            r#"routes nav:
  home "/" {screen}
component App:
  view:
    outlet
component Screen:
  view:
    Feed()
component Feed:
  resource rows = fetch(cursor)
    pages cursor: string
    next page => some(page)
    limit 3
    as shape string
  view:
    text rows.length.toString()
"#
        ))
        .unwrap();
        let error = super::expand(&file).unwrap_err();
        assert_eq!(error.id, "syntax-resource-pages-for", "{screen}: {error}");
        assert_eq!(
            error.span,
            file.components.last().unwrap().resources[0].span
        );
    }
}

#[test]
fn paginated_child_binders_cannot_capture_parent_arguments() {
    let file = crate::parse(
        r#"component App:
  state cursor = "a"
  state page = 2
  view:
    Feed(keyName=cursor, step=page)
component Feed(keyName: string, step: number):
  derive jump = step + 1
  resource rows = fetch(cursor, keyName)
    pages cursor: number
    next (page, prior) => page.more ? some((prior ?? 0) + jump) : none
    limit 3
    as shape Page
  action fetchNext:
    more rows
    retry rows
  view:
    text "rows"
"#,
    )
    .unwrap();
    let expanded = super::expand(&file).unwrap();
    let r = &expanded.root.resources[0];
    let pages = r.pages.as_ref().unwrap();
    assert_ne!(pages.cursor, "cursor");
    assert_ne!(pages.page, "page");
    assert_eq!(
        r.request_reads(),
        ["cursor".to_owned(), "page".to_owned()].into()
    );
    let action = &expanded.root.actions[0];
    assert!(matches!(&action.body[0], crate::Stmt::More { target, .. } if *target == r.name));
    assert!(matches!(&action.body[1], crate::Stmt::Retry { target, .. } if *target == r.name));
}

/// A lifted action that took every capture of its component would still
/// work, but each use would carry props its handlers never read.
#[test]
fn a_lifted_action_takes_only_the_captures_it_reads() {
    let file = crate::parse(
        r#"component App:
  state n = 3
  state m = 4
  view:
    Pair(first=n, second=m)
component Pair:
  props:
    first: number
    second: number
  state last = 0
  derive next = first + 1
  action keep:
    last = next
  action save:
    keep()
  action clear:
    last = 0
  action set(second: number):
    last = second
  action both:
    keep()
    set(second)
  view:
    column:
      text `${second}`
      button press=save():
        text "save"
      button press=clear():
        text "clear"
"#,
    )
    .unwrap();
    let expanded = super::expand(&file).unwrap();
    let action = |name: &str| {
        expanded
            .root
            .actions
            .iter()
            .find(|a| a.name == name)
            .unwrap()
    };
    let params = |name: &str| action(name).params.len();
    assert_eq!(params("keep#1"), 1, "`keep` reads `first` through `next`");
    assert_eq!(params("save#1"), 1, "`save` calls `keep`");
    assert_eq!(params("clear#1"), 0, "`clear` reads no prop");
    assert_eq!(params("set#1"), 1, "the parameter hides the prop");
    let both = action("both#1");
    assert_eq!(both.params.len(), 2);
    assert!(matches!(&both.body[..], [
        crate::Stmt::Call { args: keep, .. }, crate::Stmt::Call { args: set, .. }
    ] if matches!(keep.as_slice(), [Expr::Ident(n, _)] if *n == both.params[0].name)
        && matches!(set.as_slice(), [Expr::Ident(n, _)] if *n == both.params[1].name)));
    let presses: Vec<&Expr> = crate::Node::walk(&expanded.root.view)
        .filter_map(|node| match node {
            crate::Node::Element { tag, attrs, .. } if tag == "button" => {
                attrs.iter().find(|a| a.name == "press").map(|a| &a.value)
            }
            _ => None,
        })
        .collect();
    assert!(
        matches!(presses[..], [Expr::Call(save, ref held, _), Expr::Call(clear, ref none, _)]
            if save == "save#1" && matches!(held[..], [Expr::Ident(ref n, _)] if n == "n")
                && clear == "clear#1" && none.is_empty()),
        "{presses:?}"
    );
}

#[test]
fn nested_calls_explain_the_exhausted_action_budget() {
    fn refusal(pad: usize, calls: &str, helper: &str) -> String {
        let padding = "    n = 0\n".repeat(pad);
        let source = format!(
            r#"component App
  state n = 0
  action listen
{padding}    route()
  action route
    dispatch()
  action dispatch
{calls}{helper}  view
    button press=listen
      text "go"
"#
        );
        let file = crate::parse(&source).unwrap();
        let (out, errors) = super::calls::expand_file(&file);
        assert!(matches!(out, std::borrow::Cow::Borrowed(_)));
        let [error] = errors.as_slice() else {
            panic!("{errors:?}");
        };
        assert_eq!(error.id, "syntax-call-size");
        assert_eq!(
            source.lines().nth(error.span.line as usize - 1),
            Some("    route()")
        );
        error.message.clone()
    }
    let helper = format!("  action writeValue\n{}", "    n = 1\n".repeat(10));
    let sites = "    writeValue()\n".repeat(3);
    let at = refusal(1009, &sites, &helper);
    assert!(at.contains("1044 statements"), "{at}");
    assert!(at.contains("`listen` → `route` → `dispatch`"), "{at}");
    assert!(
        at.contains("3 calls to `writeValue` add 10 statements each"),
        "{at}"
    );
    let over = refusal(1010, &sites, &helper);
    assert!(
        over.contains("1045 statements") && !over.contains("writeValue"),
        "{over}"
    );
    // Two paths reach one dispatcher. Its three sites still count only once.
    let shared = format!(
        "  action leftArm\n    common()\n  action rightArm\n    common()\n  action common\n{sites}{helper}"
    );
    let diamond = "    leftArm()\n    rightArm()\n";
    let once = refusal(972, diamond, &shared);
    assert!(
        once.contains("1044 statements") && once.contains("3 calls to `writeValue`"),
        "{once}"
    );
    let twice = refusal(973, diamond, &shared);
    assert!(
        twice.contains("1045 statements") && !twice.contains("writeValue"),
        "{twice}"
    );

    let mut chain = String::from("  action step0\n    n = 1\n");
    for i in 0..usize::BITS {
        let next = i + 1;
        chain += &format!("  action step{next}\n    step{i}()\n    step{i}()\n");
    }
    let saturated = refusal(0, &format!("    step{}()\n", usize::BITS), &chain);
    assert!(
        saturated.contains("past the limit") && !saturated.contains("step"),
        "{saturated}"
    );

    let bindings = refusal(
        0,
        &"    put(1, 2, 3, 4)\n".repeat(257),
        "  action put(a: number, b: number, c: number, d: number)\n    n = a + b + c + d\n",
    );
    assert!(
        bindings.contains("257 calls to `put` add 4 argument bindings each"),
        "{bindings}"
    );
}
