//! Abstract expression evaluator and NaN-safe 1-level guard narrowing (`LLP 1223.002` D3).

use super::domain::{round_down, round_up, FactEnv, Interval, SeqFact, VarFact};
use super::Checker;
use crate::{infer, Ref, Scope, Ty};
use contract_syntax::ast::vnext::RefinementTarget;
use contract_syntax::{BinOp, Expr, TemplatePart, UnOp};

impl<'a> Checker<'a, '_> {
    pub(super) fn eval_fact(&self, expr: &Expr, env: &FactEnv, scope: &Scope) -> VarFact {
        let expr = strip_typed(expr);
        match expr {
            Expr::Number(n, _) => VarFact {
                num: Interval::point(*n),
                seq: SeqFact::Unknown,
            },
            Expr::Str(s, _) => VarFact {
                num: Interval::top(),
                seq: if s.is_empty() {
                    SeqFact::Empty
                } else {
                    SeqFact::NonEmpty
                },
            },
            Expr::List(items, _) => VarFact {
                num: Interval::top(),
                seq: if items.is_empty() {
                    SeqFact::Empty
                } else {
                    SeqFact::NonEmpty
                },
            },
            Expr::Template(parts, _) => {
                let mut any_non_empty = false;
                let mut all_empty = true;
                for p in parts {
                    match p {
                        TemplatePart::Text(t) => {
                            if !t.is_empty() {
                                any_non_empty = true;
                                all_empty = false;
                            }
                        }
                        TemplatePart::Expr(e) => {
                            let f = self.eval_fact(e, env, scope);
                            let always_non_empty_ty = matches!(
                                infer(e, scope, &self.types.shapes),
                                Ok(Ty::Number | Ty::Bool)
                            );
                            if f.seq == SeqFact::NonEmpty || always_non_empty_ty {
                                any_non_empty = true;
                                all_empty = false;
                            } else if f.seq != SeqFact::Empty {
                                all_empty = false;
                            }
                        }
                    }
                }
                let seq = if any_non_empty {
                    SeqFact::NonEmpty
                } else if all_empty {
                    SeqFact::Empty
                } else {
                    SeqFact::Unknown
                };
                VarFact {
                    num: Interval::top(),
                    seq,
                }
            }
            Expr::Ident(name, _) => {
                if let Some(f) = self.fact(env, name) {
                    return f;
                }
                if let Some((ty, bytes)) = self.types.shapes.static_data.get(name) {
                    if let Ok(val) = exact_plan::Value::from_bytes(bytes) {
                        return match val {
                            exact_plan::Value::Number(n) if n.is_finite() => VarFact {
                                num: Interval::point(n),
                                seq: SeqFact::Unknown,
                            },
                            v if v.as_str().is_some() => VarFact {
                                num: Interval::top(),
                                seq: if v.as_str().unwrap_or("").is_empty() {
                                    SeqFact::Empty
                                } else {
                                    SeqFact::NonEmpty
                                },
                            },
                            exact_plan::Value::List(xs) => VarFact {
                                num: Interval::top(),
                                seq: if xs.is_empty() {
                                    SeqFact::Empty
                                } else {
                                    SeqFact::NonEmpty
                                },
                            },
                            _ => VarFact::from_ty(ty),
                        };
                    }
                    return VarFact::from_ty(ty);
                }
                VarFact::default()
            }
            Expr::Unary(UnOp::Neg, inner, _) => VarFact {
                num: self.eval_fact(inner, env, scope).num.neg(),
                seq: SeqFact::Unknown,
            },
            Expr::Binary(op, a, b, _) => {
                let fa = self.eval_fact(a, env, scope);
                let fb = self.eval_fact(b, env, scope);
                match op {
                    BinOp::Add => {
                        let is_str = matches!(infer(a, scope, &self.types.shapes), Ok(Ty::String))
                            || matches!(strip_typed(a), Expr::Str(..) | Expr::Template(..))
                            || matches!(strip_typed(b), Expr::Str(..) | Expr::Template(..));
                        if is_str {
                            let seq = match (fa.seq, fb.seq) {
                                (SeqFact::NonEmpty, _) | (_, SeqFact::NonEmpty) => {
                                    SeqFact::NonEmpty
                                }
                                (SeqFact::Empty, SeqFact::Empty) => SeqFact::Empty,
                                _ => SeqFact::Unknown,
                            };
                            VarFact {
                                num: Interval::top(),
                                seq,
                            }
                        } else {
                            VarFact {
                                num: fa.num.add(fb.num),
                                seq: SeqFact::Unknown,
                            }
                        }
                    }
                    BinOp::Sub => VarFact {
                        num: fa.num.sub(fb.num),
                        seq: SeqFact::Unknown,
                    },
                    BinOp::Mul => VarFact {
                        num: fa.num.mul(fb.num),
                        seq: SeqFact::Unknown,
                    },
                    BinOp::Div => VarFact {
                        num: fa.num.div(fb.num),
                        seq: SeqFact::Unknown,
                    },
                    BinOp::Rem => VarFact {
                        num: fa.num.rem(fb.num),
                        seq: SeqFact::Unknown,
                    },
                    _ => VarFact::default(),
                }
            }
            Expr::Ternary(cond, then, els, _) => {
                let then_env = self.narrow_true(cond, env, scope);
                let else_env = self.narrow_false(cond, env, scope);
                let ft = self.eval_fact(then, &then_env, scope);
                let fe = self.eval_fact(els, &else_env, scope);
                VarFact {
                    num: ft.num.join(fe.num),
                    seq: ft.seq.join(fe.seq),
                }
            }
            Expr::Let {
                name, value, body, ..
            } => {
                let mut inner = env.clone();
                inner.insert(name.clone(), self.eval_fact(value, env, scope));
                let inner_scope = infer(value, scope, &self.types.shapes)
                    .map(|t| scope_with(scope, name, t))
                    .unwrap_or_else(|_| scope.clone());
                self.eval_fact(body, &inner, &inner_scope)
            }
            Expr::Member(obj, field, _) => {
                if field == "length" {
                    return VarFact {
                        num: self.eval_length_interval(obj, env, scope),
                        seq: SeqFact::Unknown,
                    };
                }
                if let Expr::RecordUpdate { fields, .. } = strip_typed(obj) {
                    for f in fields.iter().rev() {
                        if let Expr::NamedArg(fname, val, _) = f {
                            if fname == field {
                                return self.eval_fact(val, env, scope);
                            }
                        }
                    }
                }
                let shape = match strip_typed(obj) {
                    Expr::RecordUpdate { base, span, .. } => {
                        self.types.shapes.record_update_shape(*span).or_else(|| {
                            match infer(base, scope, &self.types.shapes) {
                                Ok(Ty::Record(s)) => Some(s),
                                _ => None,
                            }
                        })
                    }
                    _ => match infer(obj, scope, &self.types.shapes) {
                        Ok(Ty::Record(s)) => Some(s),
                        _ => None,
                    },
                };
                if let Some(shape) = shape {
                    let key = RefinementTarget::ShapeField {
                        shape: shape.clone(),
                        field: field.clone(),
                    };
                    if let Some(r) = self.by_target.get(&key) {
                        return VarFact::from_kind(&r.kind);
                    }
                    if let Some(fields) = self.types.shapes.map.get(&shape) {
                        if let Some((_, fty)) = fields.iter().find(|(n, _)| n == field) {
                            return VarFact::from_ty(fty);
                        }
                    }
                }
                VarFact::default()
            }
            Expr::Call(name, args, _) => self.eval_call_fact(name, args, env, scope),
            Expr::NamedArg(_, inner, _) | Expr::ParseId { expr: inner, .. } => {
                self.eval_fact(inner, env, scope)
            }
            _ => VarFact::default(),
        }
    }

    fn eval_length_interval(&self, obj: &Expr, env: &FactEnv, scope: &Scope) -> Interval {
        let obj = strip_typed(obj);
        match obj {
            Expr::Str(s, _) => return Interval::point(s.encode_utf16().count() as f64),
            Expr::List(xs, _) => return Interval::point(xs.len() as f64),
            _ => {}
        }
        let max_len = match infer(obj, scope, &self.types.shapes) {
            Ok(Ty::BoundedList(_, max)) => max as f64,
            _ => f64::MAX,
        };
        match self.eval_fact(obj, env, scope).seq {
            SeqFact::Empty => Interval::point(0.0),
            SeqFact::NonEmpty => Interval::from_range(1.0, max_len),
            SeqFact::Unknown => Interval::from_range(0.0, max_len),
        }
    }

    fn eval_call_fact(&self, name: &str, args: &[Expr], env: &FactEnv, scope: &Scope) -> VarFact {
        match (name, args) {
            ("floor", [a]) => VarFact {
                num: self.eval_fact(a, env, scope).num.floor(),
                seq: SeqFact::Unknown,
            },
            ("ceil", [a]) => VarFact {
                num: self.eval_fact(a, env, scope).num.ceil(),
                seq: SeqFact::Unknown,
            },
            ("round", [a]) => VarFact {
                num: self.eval_fact(a, env, scope).num.round(),
                seq: SeqFact::Unknown,
            },
            ("min", [a, b]) => VarFact {
                num: self
                    .eval_fact(a, env, scope)
                    .num
                    .js_min(self.eval_fact(b, env, scope).num),
                seq: SeqFact::Unknown,
            },
            ("max", [a, b]) => {
                let num = if is_negation_pair(a, b) {
                    let base = if matches!(strip_typed(a), Expr::Unary(UnOp::Neg, ..)) {
                        b
                    } else {
                        a
                    };
                    self.eval_fact(base, env, scope).num.abs_of()
                } else {
                    self.eval_fact(a, env, scope)
                        .num
                        .js_max(self.eval_fact(b, env, scope).num)
                };
                VarFact {
                    num,
                    seq: SeqFact::Unknown,
                }
            }
            ("length", [a]) => VarFact {
                num: self.eval_length_interval(a, env, scope),
                seq: SeqFact::Unknown,
            },
            ("concat", [a, b]) => {
                let fa = self.eval_fact(a, env, scope).seq;
                let fb = self.eval_fact(b, env, scope).seq;
                let seq = match (fa, fb) {
                    (SeqFact::NonEmpty, _) | (_, SeqFact::NonEmpty) => SeqFact::NonEmpty,
                    (SeqFact::Empty, SeqFact::Empty) => SeqFact::Empty,
                    _ => SeqFact::Unknown,
                };
                VarFact {
                    num: Interval::top(),
                    seq,
                }
            }
            ("toLowerCase" | "toUpperCase", [a]) => VarFact {
                num: Interval::top(),
                seq: self.eval_fact(a, env, scope).seq,
            },
            ("map", [a, _]) | ("sortBy", [a, ..]) => VarFact {
                num: Interval::top(),
                seq: self.eval_fact(a, env, scope).seq,
            },
            ("trim" | "filter" | "slice" | "replaceAll" | "escapeHtml" | "split", _) => {
                VarFact::default()
            }
            ("toFixed", _) => VarFact {
                num: Interval::top(),
                seq: SeqFact::NonEmpty,
            },
            ("toString", [a]) => {
                let seq = match infer(a, scope, &self.types.shapes) {
                    Ok(Ty::Number | Ty::Bool) => SeqFact::NonEmpty,
                    _ => self.eval_fact(a, env, scope).seq,
                };
                VarFact {
                    num: Interval::top(),
                    seq,
                }
            }
            _ => {
                if let Some(summary) = self.fn_summaries.get(name) {
                    // Soundness guard: fn summaries assume finite numeric parameters.
                    // If a caller passes a potentially-NaN/infinite numeric argument, widen to Top.
                    let param_tys = self
                        .types
                        .shapes
                        .fns
                        .get(name)
                        .map(|(ps, _)| ps.as_slice())
                        .unwrap_or(&[]);
                    let all_num_finite = args.iter().zip(param_tys).all(|(arg, ty)| {
                        !matches!(ty, Ty::Number) || self.eval_fact(arg, env, scope).num.is_finite()
                    });
                    if all_num_finite {
                        return *summary;
                    }
                }
                VarFact::default()
            }
        }
    }

    pub(super) fn narrow_true(&self, cond: &Expr, env: &FactEnv, scope: &Scope) -> FactEnv {
        let mut out = env.clone();
        self.apply_narrow(strip_typed(cond), true, &mut out, scope);
        out
    }

    pub(super) fn narrow_false(&self, cond: &Expr, env: &FactEnv, scope: &Scope) -> FactEnv {
        let mut out = env.clone();
        self.apply_narrow(strip_typed(cond), false, &mut out, scope);
        out
    }

    fn apply_narrow(&self, cond: &Expr, truth: bool, env: &mut FactEnv, scope: &Scope) {
        let cond = strip_typed(cond);
        match cond {
            Expr::Unary(UnOp::Not, inner, _) => {
                self.apply_narrow(inner, !truth, env, scope);
            }
            Expr::Binary(BinOp::And, a, b, _) if truth => {
                self.apply_narrow(a, true, env, scope);
                self.apply_narrow(b, true, env, scope);
            }
            Expr::Binary(BinOp::Or, a, b, _) if !truth => {
                self.apply_narrow(a, false, env, scope);
                self.apply_narrow(b, false, env, scope);
            }
            Expr::Call(name, args, _) if name == "isEmpty" && args.len() == 1 => {
                if let Expr::Ident(var, _) = strip_typed(&args[0]) {
                    self.narrow_seq(env, var, !truth);
                }
            }
            Expr::Binary(op, a, b, _) => {
                self.narrow_comparison(*op, strip_typed(a), strip_typed(b), truth, env, scope);
            }
            _ => {}
        }
    }

    fn narrow_seq(&self, env: &mut FactEnv, name: &str, non_empty: bool) {
        let mut value = self.fact(env, name).unwrap_or_default();
        value.seq = if non_empty {
            SeqFact::NonEmpty
        } else {
            SeqFact::Empty
        };
        env.insert(name.to_owned(), value);
    }

    fn narrow_comparison(
        &self,
        op: BinOp,
        a: &Expr,
        b: &Expr,
        truth: bool,
        env: &mut FactEnv,
        scope: &Scope,
    ) {
        // 1. Sequence emptiness checks (`s != ""`, `s == ""`, `s.length > 0`, `length(s) >= 1`).
        if let Some((var, is_non_empty)) = extract_seq_guard(op, a, b, truth) {
            self.narrow_seq(env, var, is_non_empty);
            return;
        }

        // 2. Numeric ordered comparison: `var <op> bound` or `bound <op> var`.
        let (var, eff_op, bound_expr) = match (a, b) {
            (Expr::Ident(v, _), rhs) => (v.as_str(), op, rhs),
            (lhs, Expr::Ident(v, _)) => match flip_cmp(op) {
                Some(flipped) => (v.as_str(), flipped, lhs),
                None => return,
            },
            _ => return,
        };

        let bound = self.eval_fact(bound_expr, env, scope).num;
        if !bound.is_finite() {
            return;
        }
        let cur = self.fact(env, var).unwrap_or_default();

        if truth {
            let mut iv = cur.num;
            match eff_op {
                BinOp::Ge => {
                    iv.lo = iv.lo.max(bound.lo);
                    iv.not_nan = true;
                }
                BinOp::Gt => {
                    iv.lo = iv.lo.max(round_up(bound.lo));
                    iv.not_nan = true;
                }
                BinOp::Le => {
                    iv.hi = iv.hi.min(bound.hi);
                    iv.not_nan = true;
                }
                BinOp::Lt => {
                    iv.hi = iv.hi.min(round_down(bound.hi));
                    iv.not_nan = true;
                }
                BinOp::Eq => {
                    iv.lo = iv.lo.max(bound.lo);
                    iv.hi = iv.hi.min(bound.hi);
                    iv.not_nan = true;
                }
                _ => return,
            }
            env.insert(
                var.to_string(),
                VarFact {
                    num: iv,
                    seq: cur.seq,
                },
            );
        } else {
            // NaN-safe dual narrowing in `else`: ONLY sound when `cur.num.not_nan` already holds!
            // If `var` could be `NaN`, `!(NaN >= lo)` is true while `var` is STILL `NaN`.
            if !cur.num.not_nan {
                return;
            }
            let mut iv = cur.num;
            match eff_op {
                BinOp::Ge => iv.hi = iv.hi.min(round_down(bound.hi)),
                BinOp::Gt => iv.hi = iv.hi.min(bound.hi),
                BinOp::Le => iv.lo = iv.lo.max(round_up(bound.lo)),
                BinOp::Lt => iv.lo = iv.lo.max(bound.lo),
                _ => return,
            }
            env.insert(
                var.to_string(),
                VarFact {
                    num: iv,
                    seq: cur.seq,
                },
            );
        }
    }
}

pub(super) fn scope_with(scope: &Scope, name: &str, ty: Ty) -> Scope {
    let mut next = scope.clone();
    next.push(vec![(name.to_string(), Ref::Local(0), ty)]);
    next
}

pub(super) fn strip_typed(mut e: &Expr) -> &Expr {
    while let Expr::Typed(inner, _, _) = e {
        e = inner;
    }
    e
}

fn is_negation_pair(a: &Expr, b: &Expr) -> bool {
    let (a, b) = (strip_typed(a), strip_typed(b));
    matches!(a, Expr::Unary(UnOp::Neg, inner, _) if strip_typed(inner) == b)
        || matches!(b, Expr::Unary(UnOp::Neg, inner, _) if strip_typed(inner) == a)
}

fn flip_cmp(op: BinOp) -> Option<BinOp> {
    Some(match op {
        BinOp::Lt => BinOp::Gt,
        BinOp::Le => BinOp::Ge,
        BinOp::Gt => BinOp::Lt,
        BinOp::Ge => BinOp::Le,
        BinOp::Eq => BinOp::Eq,
        BinOp::Ne => BinOp::Ne,
        _ => return None,
    })
}

fn is_empty_literal(e: &Expr) -> bool {
    matches!(e, Expr::Str(s, _) if s.is_empty()) || matches!(e, Expr::List(xs, _) if xs.is_empty())
}

fn length_target_ident(e: &Expr) -> Option<&str> {
    match strip_typed(e) {
        Expr::Member(obj, field, _) if field == "length" => {
            if let Expr::Ident(v, _) = strip_typed(obj) {
                Some(v.as_str())
            } else {
                None
            }
        }
        Expr::Call(name, args, _) if name == "length" && args.len() == 1 => {
            if let Expr::Ident(v, _) = strip_typed(&args[0]) {
                Some(v.as_str())
            } else {
                None
            }
        }
        _ => None,
    }
}

fn literal_number(e: &Expr) -> Option<f64> {
    match strip_typed(e) {
        Expr::Number(n, _) => Some(*n),
        _ => None,
    }
}

fn extract_seq_guard<'a>(
    op: BinOp,
    a: &'a Expr,
    b: &'a Expr,
    truth: bool,
) -> Option<(&'a str, bool)> {
    // `s != ""` / `s == ""` / `xs != []` / `xs == []`
    match (op, a, b) {
        (BinOp::Ne, Expr::Ident(v, _), rhs) | (BinOp::Ne, rhs, Expr::Ident(v, _))
            if is_empty_literal(rhs) =>
        {
            return Some((v.as_str(), truth));
        }
        (BinOp::Eq, Expr::Ident(v, _), rhs) | (BinOp::Eq, rhs, Expr::Ident(v, _))
            if is_empty_literal(rhs) =>
        {
            return Some((v.as_str(), !truth));
        }
        _ => {}
    }

    // `s.length > 0`, `s.length >= 1`, `s.length != 0`, `s.length == 0`, `s.length <= 0`
    let (var, eff_op, n) = if let (Some(v), Some(n)) = (length_target_ident(a), literal_number(b)) {
        (v, op, n)
    } else if let (Some(n), Some(v), Some(flipped)) =
        (literal_number(a), length_target_ident(b), flip_cmp(op))
    {
        (v, flipped, n)
    } else {
        return None;
    };

    match eff_op {
        BinOp::Gt if n >= 0.0 => {
            if truth {
                Some((var, true))
            } else if n == 0.0 {
                Some((var, false))
            } else {
                None
            }
        }
        BinOp::Ge if n >= 1.0 => {
            if truth {
                Some((var, true))
            } else if n == 1.0 {
                Some((var, false))
            } else {
                None
            }
        }
        BinOp::Ne if n == 0.0 => Some((var, truth)),
        BinOp::Eq if n == 0.0 => Some((var, !truth)),
        BinOp::Le if n <= 0.0 => Some((var, !truth)),
        _ => None,
    }
}
