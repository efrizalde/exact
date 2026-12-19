//! Sound (incomplete) binary64 certifying linear & frame checker (`LLP 1196` D3b).
#![forbid(unsafe_code)]

mod farkas;
mod vc;

use contract_analyze::{check_only_writes, compute_footprints, FrameVerdict};
use contract_certify_validator::{CertNode, Certificate};
use contract_syntax::{
    Action, Component, Expanded, Expr, File, Node, PropertyDecl, PropertyForm, PropertyKind,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use vc::{check_supported, pre_state_for_action, BranchState, Budget, Meta, Res, SymVal};

pub const MAX_CERT_STEPS: usize = 50_000;
pub const CHECKER_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CacheKey {
    pub ir_digest: String,
    pub claim_digest: String,
    pub step_limit: usize,
    pub checker_version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertVerdict {
    Checked {
        certificates: Vec<Certificate>,
        vc_nodes_visited: usize,
        steps_used: usize,
        cached: bool,
    },
    Unknown {
        reason: String,
        vc_nodes_visited: usize,
        steps_used: usize,
    },
}

#[derive(Default)]
pub struct CertifySession {
    cache: BTreeMap<CacheKey, CertVerdict>,
    pub step_limit: usize,
}

impl CertifySession {
    pub fn new() -> Self {
        Self::with_step_limit(MAX_CERT_STEPS)
    }
    pub fn with_step_limit(step_limit: usize) -> Self {
        Self {
            cache: BTreeMap::new(),
            step_limit,
        }
    }
    pub fn certify_component_property(
        &mut self,
        file: &File,
        exp: &Expanded,
        comp: &Component,
        prop: &PropertyDecl,
        caps: &BTreeSet<String>,
    ) -> CertVerdict {
        let hex = |s: String| {
            Sha256::digest(s.as_bytes())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        let (ir, claim) = (hex(format!("{comp:?}")), hex(format!("{prop:?}")));
        let key = CacheKey {
            ir_digest: ir.clone(),
            claim_digest: claim.clone(),
            step_limit: self.step_limit,
            checker_version: CHECKER_VERSION,
        };
        if let Some(hit) = self.cache.get(&key) {
            return match hit.clone() {
                CertVerdict::Checked { certificates, .. } => CertVerdict::Checked {
                    certificates,
                    vc_nodes_visited: 0,
                    steps_used: 0,
                    cached: true,
                },
                CertVerdict::Unknown { reason, .. } => CertVerdict::Unknown {
                    reason,
                    vc_nodes_visited: 0,
                    steps_used: 0,
                },
            };
        }
        let v = run_certify(
            file,
            exp,
            comp,
            prop,
            caps,
            Meta(&ir, &claim, self.step_limit),
        );
        self.cache.insert(key, v.clone());
        v
    }
}

pub fn certify_property(
    file: &File,
    exp: &Expanded,
    comp: &Component,
    prop: &PropertyDecl,
    caps: &BTreeSet<String>,
) -> CertVerdict {
    CertifySession::new().certify_component_property(file, exp, comp, prop, caps)
}

struct Ctx<'a> {
    comp: &'a Component,
    caps: &'a BTreeSet<String>,
    m: Meta<'a>,
    bg: Budget,
    certs: Vec<Certificate>,
}

impl Ctx<'_> {
    fn run_act(&mut self, a: &Action, inv: Option<&Expr>, goal: &Expr, pre: &str) -> Res<()> {
        let mut st = pre_state_for_action(self.comp, a, self.caps);
        let old = st.slots.clone();
        let reqs = requires_discharged(self.comp, a).then_some(&a.requires);
        for e in inv
            .into_iter()
            .chain(reqs.into_iter().flatten().map(|r| &r.expr))
        {
            st.assume_expr(e, &old, false, &mut self.bg.0)?;
        }
        let posts = st.exec(&a.body, &old, &mut self.bg, |_, _, _, _| true)?;
        for (i, post) in posts.iter().enumerate() {
            post.prove_all(
                goal,
                (&old, &format!("{pre}::b{i}"), self.m),
                &mut self.bg,
                &mut self.certs,
            )?;
        }
        Ok(())
    }

    fn always(&mut self, inv: &Expr, name: &str) -> Res<()> {
        let reads = contract_analyze::expr_read_slots(self.comp, inv);
        if let Some(p) = self.comp.persist.iter().find(|p| reads.contains(&p.name)) {
            return Err(format!("persisted `{}` needs restoration proof", p.name));
        }
        if let Some(mu) = self.comp.mutations.iter().find(|x| reads.contains(&x.name)) {
            return Err(format!("mutation `{}` receives external replies", mu.name));
        }
        let mut boot = BranchState::default();
        for s in &self.comp.states {
            let v = boot
                .eval_expr(&s.expr, &BTreeMap::new(), &mut self.bg.0)
                .unwrap_or_else(|_| SymVal::Sym(format!("boot_{}", s.name)));
            boot.slots.insert(s.name.clone(), v);
        }
        let old = boot.slots.clone();
        boot.prove_all(
            inv,
            (&old, &format!("{name}::boot"), self.m),
            &mut self.bg,
            &mut self.certs,
        )?;
        for a in &self.comp.actions {
            self.run_act(a, Some(inv), inv, &format!("{name}::{}", a.name))?;
        }
        Ok(())
    }
}

fn run_certify(
    file: &File,
    exp: &Expanded,
    comp: &Component,
    prop: &PropertyDecl,
    caps: &BTreeSet<String>,
    m: Meta<'_>,
) -> CertVerdict {
    let fp = compute_footprints(file, exp);
    let mut cx = Ctx {
        comp,
        caps,
        m,
        bg: Budget(0, m.2),
        certs: Vec::new(),
    };
    for line in &prop.lines {
        let res: Res<()> = match &line.form {
            PropertyForm::OnlyWrites(allowed) => {
                match check_only_writes(&fp, &prop.kind, allowed) {
                    FrameVerdict::Checked { writes, visited } => {
                        cx.bg.0 += visited;
                        let root = CertNode::FrameOnlyWrites {
                            allowed: allowed.clone(),
                            writes: writes.into_iter().collect(),
                        };
                        let cert = BranchState::default().into_cert(
                            &format!("frame {}", prop.name),
                            m,
                            root,
                        );
                        contract_certify_validator::validate(&cert)
                            .map_err(|e| e.0)
                            .map(|_| cx.certs.push(cert))
                    }
                    FrameVerdict::Unknown { reason, .. } => Err(reason),
                }
            }
            PropertyForm::Expr(expr) => {
                check_supported(expr, &mut cx.bg.0).and_then(|()| match &prop.kind {
                    PropertyKind::Always => cx.always(expr, &prop.name),
                    PropertyKind::After(act) => comp
                        .actions
                        .iter()
                        .find(|a| a.name == *act)
                        .ok_or_else(|| format!("unknown action `{act}`"))
                        .and_then(|a| cx.run_act(a, None, expr, &format!("{}::{act}", prop.name))),
                    _ => Err("property kind requires walk or frame".into()),
                })
            }
            _ => Err("legacy form checked via obsEq walk".into()),
        };
        if let Err(reason) = res {
            return CertVerdict::Unknown {
                reason,
                vc_nodes_visited: cx.bg.0,
                steps_used: m.2 - cx.bg.1,
            };
        }
    }
    CertVerdict::Checked {
        certificates: cx.certs,
        vc_nodes_visited: cx.bg.0,
        steps_used: m.2 - cx.bg.1,
        cached: false,
    }
}

pub fn requires_discharged(comp: &Component, action: &Action) -> bool {
    if action.requires.is_empty() {
        return true;
    }
    let n = &action.name;
    let bound = Node::walk(&comp.view).any(|x| matches!(x, Node::Element { attrs, .. } if attrs.iter().any(|a| expr_calls(&a.value, n))))
        || comp.tasks.iter().any(|t| &t.timer.1 == n)
        || comp.tools.iter().any(|t| &t.action.0 == n)
        || comp.mutations.iter().flat_map(|m| m.continuations()).any(|(x, _)| x == n);
    if bound {
        return false;
    }
    let (caps, mut found, mut bg) = (BTreeSet::new(), false, Budget(0, MAX_CERT_STEPS));
    let rm = Meta("req", "req", MAX_CERT_STEPS);
    for caller in comp.actions.iter().filter(|c| stmts_call(&c.body, n)) {
        let st = pre_state_for_action(comp, caller, &caps);
        let (old, called) = (st.slots.clone(), std::cell::Cell::new(false));
        let ok = st.exec(&caller.body, &old, &mut bg, |cur, name, args, bg| {
            if name != *n {
                return true;
            }
            called.set(true);
            let mut ce = cur.clone();
            for (p, arg) in action.params.iter().zip(args) {
                let Ok(v) = ce.eval_expr(arg, &old, &mut bg.0) else {
                    return false;
                };
                ce.slots.insert(p.name.clone(), v);
            }
            let mut cs = Vec::new();
            action.requires.iter().all(|r| {
                ce.prove_all(&r.expr, (&old, "req", rm), bg, &mut cs)
                    .is_ok()
            })
        });
        if ok.is_err() {
            return false;
        }
        found |= called.get();
    }
    found
}

fn stmts_call(stmts: &[contract_syntax::Stmt], n: &str) -> bool {
    use contract_syntax::Stmt::*;
    stmts.iter().any(|s| match s {
        Call { action, body, .. } => action == n || stmts_call(body, n),
        Command { name, .. } => name == n,
        If {
            then, otherwise, ..
        } => stmts_call(then, n) || stmts_call(otherwise, n),
        Match { some, none, .. } => stmts_call(&some.1, n) || stmts_call(none, n),
        MatchArms { arms, .. } => arms.iter().any(|a| stmts_call(&a.body, n)),
        Let { .. } | Assign { .. } | Send { .. } | Refresh { .. } | More { .. } | Retry { .. } => {
            false
        }
    })
}

fn expr_calls(expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::Ident(n, _) => n == name,
        Expr::Call(n, args, _) => n == name || args.iter().any(|a| expr_calls(a, name)),
        _ => expr.operands().any(|c| expr_calls(c, name)),
    }
}
