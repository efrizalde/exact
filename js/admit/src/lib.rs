//! Total `(origin × position × guard)` JS/TS static admission pass
//! (LLP 1192 D3.1, amending LLP 1172.005 E17).
//!
//! Static admission pairs with execution-realm defense in depth (disabling
//! string code generation / CSP without `'unsafe-eval'`).
#![forbid(unsafe_code)]

mod analysis;
mod lex;
mod locals;
use analysis::{
    brace_opens_object_literal, eval_const_string_expr, find_matching_rparen, inspect_bracket_key,
    is_assignment_target, is_computed_member_bracket, is_continuation,
    is_forbidden_builtin_specifier, is_foreign_global, is_nondeterministic_global,
    is_provably_numeric_bracket, is_safe_math_member, static_member_after, ConstStrEval,
};
use lex::{import_meta_at, is_member_op, tokenize, Tok, TokKind};
use std::{borrow::Cow, cell::OnceCell, ops::Range};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleOrigin {
    AppAuthored,
    NodeModules,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GrantedCapabilities {
    pub clock: bool,
    pub timers: bool,
    pub crypto_random: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Disposition {
    AdmittedGuardedProbe,
    AdmittedBridgedE14,
    AdmittedLazyTrap,
    Refused,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub symbol: String,
    pub line: usize,
    pub byte_start: usize,
    pub byte_end: usize,
    pub in_function: bool,
    /// When `true`, the finding is an object-literal shorthand property (`{ window }`)
    /// so trap rewriting emits `window: (()=>{throw ...})()` to preserve valid JS syntax.
    pub shorthand_key: bool,
    pub disposition: Disposition,
    pub reason: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdmissionReport {
    pub findings: Vec<Finding>,
    pub admitted_traps: Vec<Finding>,
    pub bridged_e14: Vec<Finding>,
    pub guarded_probes: Vec<Finding>,
}

impl AdmissionReport {
    /// Strict admission passes ONLY when zero refusals AND zero unwrapped lazy
    /// traps exist (fail-closed when no trap-rewriting pass has run).
    pub fn passed(&self) -> bool {
        self.findings.is_empty() && self.admitted_traps.is_empty()
    }

    /// Passes once the bundler's lazy-trap rewriter wraps every site in `admitted_traps`.
    pub fn passed_after_trap_rewrite(&self) -> bool {
        self.findings.is_empty()
    }
}

/// Origin boundaries in an emitted module can separate a binding from its uses.
pub struct Bundle<'a> {
    src: &'a str,
    locals: OnceCell<locals::Locals>,
}

impl<'a> Bundle<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            src,
            locals: OnceCell::new(),
        }
    }

    fn locals(&self) -> &locals::Locals {
        self.locals
            .get_or_init(|| locals::analyze(self.src, locals::Scope::Module))
    }

    /// Return the bundle manifest flag and the first use that needs a native formatter.
    pub fn intl(&self) -> (bool, Option<&Finding>) {
        let locals = self.locals();
        (locals.uses_intl, locals.native_intl.as_ref())
    }

    /// Findings and trap offsets are relative to the segment.
    pub fn admit_segment(
        &self,
        range: Range<usize>,
        origin: ModuleOrigin,
        grants: GrantedCapabilities,
    ) -> Result<(Cow<'a, str>, AdmissionReport), AdmissionReport> {
        let report = inspect(self, range.clone(), origin, grants);
        if !report.passed_after_trap_rewrite() {
            return Err(report);
        }
        Ok((rewrite(&self.src[range], &report), report))
    }
}

const INTL_UNAVAILABLE: &str = "Native app.ts calls have no Intl provider. Return the raw value \
    and use formatNumber or formatDate in Contract, or format it with an app helper.";

/// Standalone app entries have neither a trap rewriter nor an Intl provider.
pub fn check_standalone(src: &str, grants: GrantedCapabilities) -> Result<(), Finding> {
    let bundle = Bundle::new(src);
    let report = inspect(&bundle, 0..src.len(), ModuleOrigin::AppAuthored, grants);
    match report
        .findings
        .first()
        .or(report.admitted_traps.first())
        .or_else(|| bundle.intl().1)
    {
        Some(finding) => Err(finding.clone()),
        None => Ok(()),
    }
}

/// Inspects JS/TS source under the total `(origin × position × guard)` table.
pub fn admit_source(
    src: &str,
    origin: ModuleOrigin,
    grants: GrantedCapabilities,
) -> AdmissionReport {
    inspect(&Bundle::new(src), 0..src.len(), origin, grants)
}

fn inspect(
    bundle: &Bundle<'_>,
    range: Range<usize>,
    origin: ModuleOrigin,
    grants: GrantedCapabilities,
) -> AdmissionReport {
    let base = range.start;
    let src = &bundle.src[range];
    let segment = OnceCell::new();
    let locals = || {
        if src.len() == bundle.src.len() {
            bundle.locals()
        } else {
            segment.get_or_init(|| locals::analyze(src, locals::Scope::Segment))
        }
    };
    let mut report = AdmissionReport {
        findings: Vec::new(),
        admitted_traps: Vec::new(),
        bridged_e14: Vec::new(),
        guarded_probes: Vec::new(),
    };
    let mut tokens = match tokenize(src) {
        Ok(t) => t,
        Err(err) => {
            report.findings.push(err);
            return report;
        }
    };

    if src.len() == bundle.src.len() && src.contains(':') {
        let annotations = &locals().annotations;
        if !annotations.is_empty() {
            let mut end = 0;
            tokens.retain(|tok| {
                if let Some(&next) = annotations.get(&tok.start) {
                    end = end.max(next);
                }
                tok.start >= end
            });
        }
    }

    let mut brace_is_fn: Vec<bool> = Vec::new();
    let mut brace_is_async: Vec<bool> = Vec::new();
    let mut brace_is_obj: Vec<bool> = Vec::new();
    let mut brace_is_expr: Vec<bool> = Vec::new();
    let mut brace_is_class: Vec<bool> = Vec::new();
    let mut paren_for_state: Vec<Option<bool>> = Vec::new(); // Some(saw_semi) when `for (...)`
    let mut fn_depth = 0usize;
    let mut pending_fn_paren_depth: Option<usize> = None;
    let mut pending_fn_is_expr = false;
    let mut pending_async = false;
    let mut pending_class_braces: Vec<(bool, usize)> = Vec::new();
    let mut paren_depth = 0usize;
    let mut last_rbrace_was_expr = false;

    let mut i = 0usize;
    while i < tokens.len() {
        let tok = &tokens[i];
        let is_expr_pos = i > 0
            && !matches!(
                &tokens[i - 1].kind,
                TokKind::Other(';') | TokKind::LBrace | TokKind::RBrace | TokKind::ControlRParen
            )
            && !matches!(
                &tokens[i - 1].kind,
                TokKind::Ident(id) if matches!(id.as_str(), "export" | "default" | "async")
            );
        match &tok.kind {
            TokKind::Ident(id) if id == "async" => {
                pending_async = true;
            }
            TokKind::Ident(id) if id == "function" => {
                pending_fn_paren_depth = Some(paren_depth);
                let prev_async_expr = i >= 2
                    && matches!(&tokens[i - 1].kind, TokKind::Ident(a) if a == "async")
                    && !matches!(
                        &tokens[i - 2].kind,
                        TokKind::Other(';')
                            | TokKind::LBrace
                            | TokKind::RBrace
                            | TokKind::ControlRParen
                    )
                    && !matches!(
                        &tokens[i - 2].kind,
                        TokKind::Ident(id) if matches!(id.as_str(), "export" | "default")
                    );
                pending_fn_is_expr = is_expr_pos || prev_async_expr;
            }
            TokKind::Ident(id) if id == "class" => {
                pending_class_braces.push((is_expr_pos, paren_depth));
                pending_async = false;
            }
            TokKind::Other('=')
                if matches!(
                    tokens.get(i + 1).map(|t| &t.kind),
                    Some(TokKind::Other('>'))
                ) =>
            {
                if matches!(tokens.get(i + 2).map(|t| &t.kind), Some(TokKind::LBrace)) {
                    pending_fn_paren_depth = Some(paren_depth);
                    pending_fn_is_expr = true;
                }
            }
            TokKind::LParen => {
                let is_for = i > 0
                    && ((matches!(&tokens[i - 1].kind, TokKind::Ident(id) if id == "for")
                        && (i < 2 || !is_member_op(&tokens[i - 2].kind)))
                        || (i >= 2
                            && matches!(&tokens[i - 1].kind, TokKind::Ident(id) if id == "await")
                            && matches!(&tokens[i - 2].kind, TokKind::Ident(id) if id == "for")
                            && (i < 3 || !is_member_op(&tokens[i - 3].kind))));
                paren_for_state.push(is_for.then_some(false));
                paren_depth += 1;
            }
            TokKind::RParen | TokKind::ControlRParen => {
                let _ = paren_for_state.pop();
                paren_depth = paren_depth.saturating_sub(1);
            }
            TokKind::LBrace => {
                let class_expr = if pending_class_braces
                    .last()
                    .is_some_and(|&(_, pd)| pd == paren_depth)
                {
                    pending_class_braces.pop().map(|(is_e, _)| is_e)
                } else {
                    None
                };
                let is_class = class_expr.is_some();
                let is_fn = !is_class && pending_fn_paren_depth == Some(paren_depth);
                let is_async = is_fn && pending_async;
                let is_obj = !is_class
                    && brace_opens_object_literal(&tokens, i, pending_fn_paren_depth.is_some());
                let is_expr = is_obj || class_expr == Some(true) || (is_fn && pending_fn_is_expr);
                if is_fn {
                    pending_fn_paren_depth = None;
                    pending_fn_is_expr = false;
                    pending_async = false;
                    fn_depth += 1;
                }
                brace_is_class.push(is_class);
                brace_is_fn.push(is_fn);
                brace_is_async.push(is_async);
                brace_is_obj.push(is_obj);
                brace_is_expr.push(is_expr);
            }
            TokKind::RBrace => {
                if let Some(was_fn) = brace_is_fn.pop() {
                    if was_fn {
                        fn_depth = fn_depth.saturating_sub(1);
                    }
                }
                let _ = brace_is_async.pop();
                let _ = brace_is_obj.pop();
                let _ = brace_is_class.pop();
                last_rbrace_was_expr = brace_is_expr.pop().unwrap_or(false);
            }
            TokKind::Other(';') => {
                pending_async = false;
                if let Some(Some(saw_semi)) = paren_for_state.last_mut() {
                    *saw_semi = true;
                }
            }
            _ => {}
        }

        let in_fn = fn_depth > 0;
        let in_async_context = !in_fn
            || pending_async
            || brace_is_fn
                .iter()
                .zip(&brace_is_async)
                .rev()
                .find(|(is_f, _)| **is_f)
                .is_some_and(|(_, is_a)| *is_a);
        let in_for_of_lhs = paren_for_state.last().copied().flatten() == Some(false);
        let in_obj_literal = brace_is_obj.last().copied().unwrap_or(false);
        let in_class_body = brace_is_class.last().copied().unwrap_or(false);
        let prev_is_member = i > 0 && is_member_op(&tokens[i - 1].kind);
        let prev_is_typeof =
            i > 0 && matches!(&tokens[i - 1].kind, TokKind::Ident(id) if id == "typeof");
        let in_prop_key_pos =
            i > 0 && matches!(tokens[i - 1].kind, TokKind::LBrace | TokKind::Other(','));

        // Dynamic code / require via computed property `[<const-str>]`, overly nested
        // constant expressions, or unresolved non-numeric computed member/property keys
        // (`Math.abs[k]`, `f[k]`, `function(){}[k]`, `/a/[k]`, `{[k]: make}`) — build-refused!
        if matches!(tok.kind, TokKind::LBracket) {
            if let Some((eval, close)) = inspect_bracket_key(&tokens, i) {
                let is_computed_prop_key = in_prop_key_pos
                    && matches!(
                        tokens.get(close + 1).map(|t| &t.kind),
                        Some(TokKind::Other(':'))
                    );
                match eval {
                    ConstStrEval::TooDeep => {
                        report.findings.push(Finding {
                            symbol: "[<deep>]".into(),
                            line: tok.line,
                            byte_start: tok.start,
                            byte_end: tokens[close].end,
                            in_function: in_fn,
                            shorthand_key: false,
                            disposition: Disposition::Refused,
                            reason: "computed property expression nesting exceeds limit",
                        });
                        i = close + 1;
                        continue;
                    }
                    ConstStrEval::Value(key) => {
                        if matches!(
                            key.as_str(),
                            "eval" | "Function" | "constructor" | "require"
                        ) {
                            report.findings.push(Finding {
                                symbol: format!("[\"{key}\"]"),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason: "computed dynamic code/require property access is build-refused",
                            });
                            i = close + 1;
                            continue;
                        }
                    }
                    ConstStrEval::Dynamic => {
                        if (is_computed_member_bracket(
                            &tokens,
                            i,
                            in_for_of_lhs,
                            in_async_context,
                            last_rbrace_was_expr,
                        ) || is_computed_prop_key)
                            && !is_provably_numeric_bracket(&tokens, i, close)
                            && !locals().numeric_members.contains(&tokens[close].end)
                        {
                            report.findings.push(Finding {
                                symbol: "[<dynamic>]".into(),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason:
                                    "unresolved dynamic computed member/property key is build-refused",
                            });
                        }
                    }
                }
            }
        }

        // Quoted destructuring / object property key naming dynamic code or require
        // (e.g. `const {"constructor": make} = Math.abs`) — ALWAYS build-refused!
        if let TokKind::Str(key) = &tok.kind {
            if in_prop_key_pos
                && matches!(
                    key.as_str(),
                    "constructor" | "eval" | "Function" | "require"
                )
                && matches!(
                    tokens.get(i + 1).map(|t| &t.kind),
                    Some(TokKind::Other(':'))
                )
            {
                report.findings.push(Finding {
                    symbol: format!("\"{key}\":"),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tokens[i + 1].end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "quoted dynamic code/require property key is build-refused",
                });
                i += 2;
                continue;
            }
        }

        // Member `.constructor` / `.eval` / `.Function` / `.require` (and optional `?.`)
        // — ALWAYS build-refused across all origins!
        if prev_is_member {
            if let TokKind::Ident(prop) = &tok.kind {
                if matches!(
                    prop.as_str(),
                    "constructor" | "eval" | "Function" | "require"
                ) {
                    report.findings.push(Finding {
                        symbol: format!(".{prop}"),
                        line: tok.line,
                        byte_start: tokens[i - 1].start,
                        byte_end: tok.end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::Refused,
                        reason: "member dynamic code/require access (.constructor/.eval/.Function/.require) is build-refused",
                    });
                }
            }
            i += 1;
            continue;
        }

        // Guarded probe 1: ONLY exact non-evaluating `"prop" in globalThis`
        // (must NOT be followed by `.`, `?.`, `[`, `(`, or `` ` ``).
        if let TokKind::Str(prop) = &tok.kind {
            if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::Ident(id)) if id == "in")
                && matches!(tokens.get(i + 2).map(|t| &t.kind), Some(TokKind::Ident(id)) if id == "globalThis")
                && tokens.get(i + 3).is_none_or(|t| !is_continuation(&t.kind))
            {
                report.guarded_probes.push(Finding {
                    symbol: format!("\"{prop}\" in globalThis"),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tokens[i + 2].end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::AdmittedGuardedProbe,
                    reason: "recognized feature-detection probe",
                });
                i += 3;
                continue;
            }
        }

        // Dynamic code identifiers — ALWAYS build-refused across all origins!
        if matches!(&tok.kind, TokKind::Ident(id) if id == "eval") {
            report.findings.push(Finding {
                symbol: "eval".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tok.end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "eval is build-refused across all origins",
            });
            i += 1;
            continue;
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "new")
            && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::Ident(f)) if f == "Function")
        {
            report.findings.push(Finding {
                symbol: "new Function".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tokens[i + 1].end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "dynamic Function constructor is build-refused",
            });
            i += 2;
            continue;
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "Function") {
            report.findings.push(Finding {
                symbol: "Function".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tok.end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "dynamic Function invocation is build-refused",
            });
            i += 1;
            continue;
        }
        let import_refusal = if import_meta_at(&tokens, i) {
            let reason = "App logic has no module URL. Pass the URL as an argument or use an explicit configured URL.";
            Some(("import.meta", i + 2, reason))
        } else if matches!(&tok.kind, TokKind::Ident(id) if id == "import")
            && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen))
        {
            Some(("import(...)", i + 1, "dynamic import() is build-refused"))
        } else {
            None
        };
        if let Some((symbol, last, reason)) = import_refusal {
            report.findings.push(Finding {
                symbol: symbol.into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tokens[last].end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason,
            });
            i = last + 1;
            continue;
        }
        // `with (...)` creates dynamic object environments and is forbidden in ES modules.
        if matches!(&tok.kind, TokKind::Ident(id) if id == "with")
            && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen))
        {
            report.findings.push(Finding {
                symbol: "with".into(),
                line: tok.line,
                byte_start: tok.start,
                byte_end: tok.end,
                in_function: in_fn,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason: "with statement creates dynamic object scope and is build-refused",
            });
            i += 1;
            continue;
        }
        // Destructured or bare `constructor` identifier is build-refused everywhere except
        // a class-element `constructor(...)` method definition (including ASI-separated elements
        // and `static`/`async`, while refusing `=`, `(`, `,`, `:`, `.`, `?.` expression positions).
        if matches!(&tok.kind, TokKind::Ident(id) if id == "constructor") {
            let prev_is_expr_op = i > 0
                && matches!(
                    &tokens[i - 1].kind,
                    TokKind::LParen
                        | TokKind::LBracket
                        | TokKind::Dot
                        | TokKind::OptDot
                        | TokKind::Other(
                            '=' | ',' | ':' | '?' | '!' | '+' | '-' | '*' | '/' | '&' | '|' | '^'
                        )
                );
            let is_class_ctor = in_class_body
                && !prev_is_expr_op
                && matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen));
            if !is_class_ctor {
                report.findings.push(Finding {
                    symbol: "constructor".into(),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tok.end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "constructor identifier/destructuring access is build-refused",
                });
                i += 1;
                continue;
            }
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "require") {
            if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::LParen)) {
                if let Some(close) = find_matching_rparen(&tokens, i + 1) {
                    let mut at = i + 2;
                    match eval_const_string_expr(&tokens, &mut at, 0) {
                        ConstStrEval::TooDeep => {
                            report.findings.push(Finding {
                                symbol: "require(<deep>)".into(),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason: "require() specifier nesting exceeds limit",
                            });
                            i = close + 1;
                            continue;
                        }
                        ConstStrEval::Value(spec) if at == close => {
                            if is_forbidden_builtin_specifier(&spec) {
                                report.findings.push(Finding {
                                    symbol: spec,
                                    line: tok.line,
                                    byte_start: tok.start,
                                    byte_end: tokens[close].end,
                                    in_function: in_fn,
                                    shorthand_key: false,
                                    disposition: Disposition::Refused,
                                    reason: "builtin host module require() is build-refused",
                                });
                            }
                            i = close + 1;
                            continue;
                        }
                        _ => {
                            report.findings.push(Finding {
                                symbol: "require(<dynamic>)".into(),
                                line: tok.line,
                                byte_start: tok.start,
                                byte_end: tokens[close].end,
                                in_function: in_fn,
                                shorthand_key: false,
                                disposition: Disposition::Refused,
                                reason: "dynamic require() specifier is build-refused",
                            });
                        }
                    }
                }
            } else {
                // Any non-direct `require` reference (`const load = require`, `(require)(...)`,
                // `require?.(...)`) escapes static specifier validation and is build-refused.
                report.findings.push(Finding {
                    symbol: "require".into(),
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: tok.end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason: "aliased or indirect require reference is build-refused",
                });
                i += 1;
                continue;
            }
        }
        if matches!(&tok.kind, TokKind::Ident(id) if id == "from" || id == "import") {
            if let Some(TokKind::Str(spec)) = tokens.get(i + 1).map(|t| &t.kind) {
                if is_forbidden_builtin_specifier(spec) {
                    report.findings.push(Finding {
                        symbol: spec.clone(),
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: tokens[i + 1].end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::Refused,
                        reason: "builtin host module import is build-refused",
                    });
                    i += 2;
                    continue;
                }
            }
        }

        if let TokKind::Ident(name) = &tok.kind {
            // Skip explicit object-literal property keys (`{ window: 1 }`).
            let is_object_key = matches!(
                tokens.get(i + 1).map(|t| &t.kind),
                Some(TokKind::Other(':'))
            ) && (i == 0
                || matches!(tokens[i - 1].kind, TokKind::LBrace | TokKind::Other(',')));
            if is_object_key {
                i += 1;
                continue;
            }

            // Detect object-literal shorthand property (`{ window }` or `{ a: 1, window }`)
            // so lazy-trap rewriting preserves the property key as `window: <trap>`.
            let is_shorthand = in_obj_literal
                && i > 0
                && matches!(tokens[i - 1].kind, TokKind::LBrace | TokKind::Other(','))
                && matches!(
                    tokens.get(i + 1).map(|t| &t.kind),
                    Some(TokKind::RBrace | TokKind::Other(','))
                );

            let dot_member = if matches!(tokens.get(i + 1).map(|t| &t.kind), Some(TokKind::Dot)) {
                match tokens.get(i + 2) {
                    Some(Tok {
                        kind: TokKind::Ident(m),
                        end,
                        ..
                    }) => Some((m.as_str(), i + 3, *end)),
                    _ => None,
                }
            } else {
                None
            };

            // Guarded probe 2: ONLY non-evaluating `typeof <ident>` or `typeof <ident>.<prop>`
            // (must NOT be followed by `.`, `?.`, `(`, `[`, or `` ` ``).
            if prev_is_typeof {
                let (sym, after_idx, end) = match dot_member {
                    Some((m, next_i, e)) if !matches!(m, "constructor" | "eval" | "Function") => {
                        (format!("typeof {name}.{m}"), next_i, e)
                    }
                    Some(_) => (String::new(), 0, 0),
                    None => (format!("typeof {name}"), i + 1, tok.end),
                };
                if !sym.is_empty()
                    && tokens
                        .get(after_idx)
                        .is_none_or(|t| !is_continuation(&t.kind))
                {
                    report.guarded_probes.push(Finding {
                        symbol: sym,
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedGuardedProbe,
                        reason: "recognized non-evaluating typeof feature-detection probe",
                    });
                    i = after_idx;
                    continue;
                }
            }

            if name == "globalThis" {
                let (sym, end) = match static_member_after(&tokens, i) {
                    Some((m, _, e)) => (format!("globalThis.{m}"), e),
                    None => ("globalThis".into(), tok.end),
                };
                let reason = if sym == "globalThis.Intl" {
                    INTL_UNAVAILABLE
                } else {
                    "unguarded globalThis access is build-refused"
                };
                report.findings.push(Finding {
                    symbol: sym,
                    line: tok.line,
                    byte_start: tok.start,
                    byte_end: end,
                    in_function: in_fn,
                    shorthand_key: false,
                    disposition: Disposition::Refused,
                    reason,
                });
                i += 1;
                continue;
            }

            let static_mem = static_member_after(&tokens, i);
            let bare_assign_lhs = is_assignment_target(&tokens, i, i + 1);

            if name == "crypto"
                && !bundle
                    .locals()
                    .names
                    .contains(&(base + tok.start, base + tok.end))
            {
                let digest = static_mem
                    .as_ref()
                    .filter(|(m, _, _)| m == "subtle")
                    .and_then(|(_, ni, _)| static_member_after(&tokens, ni - 1))
                    .filter(|(m, ni, _)| {
                        m == "digest"
                            && matches!(
                                (
                                    tokens.get(*ni).map(|t| &t.kind),
                                    tokens.get(ni + 1).map(|t| &t.kind),
                                ),
                                (Some(TokKind::LParen), _)
                                    | (Some(TokKind::OptDot), Some(TokKind::LParen))
                            )
                    });
                let (sym, next_i, end) = match (&digest, &static_mem) {
                    (Some((_, ni, e)), _) => ("crypto.subtle.digest".into(), *ni, *e),
                    (None, Some((m, ni, e))) => (format!("crypto.{m}"), *ni, *e),
                    (None, None) => ("crypto".into(), i + 1, tok.end),
                };
                let assign_lhs = is_assignment_target(&tokens, i, next_i);
                if !assign_lhs
                    && grants.crypto_random
                    && (digest.is_some()
                        || matches!(sym.as_str(), "crypto.getRandomValues" | "crypto.randomUUID"))
                {
                    report.bridged_e14.push(Finding {
                        symbol: sym,
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedBridgedE14,
                        reason: "bridged E14 deterministic crypto under grant",
                    });
                } else {
                    record_ungranted(
                        &mut report,
                        sym,
                        tok.line,
                        tok.start,
                        end,
                        origin,
                        in_fn && !assign_lhs,
                        is_shorthand,
                        "crypto grant missing or unresolved crypto alias/access",
                    );
                }
                i = next_i;
                continue;
            }

            if name == "Date" {
                if let Some((ref prop, ni, _)) = static_mem {
                    if !is_assignment_target(&tokens, i, ni)
                        && matches!(prop.as_str(), "UTC" | "parse")
                    {
                        i = ni;
                        continue;
                    }
                }
                let (sym, next_i, end) = match &static_mem {
                    Some((m, ni, e)) if m == "now" => ("Date.now".into(), *ni, *e),
                    _ => ("Date".into(), i + 1, tok.end),
                };
                let assign_lhs = is_assignment_target(&tokens, i, next_i);
                if !assign_lhs && grants.clock {
                    report.bridged_e14.push(Finding {
                        symbol: sym,
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedBridgedE14,
                        reason: "bridged E14 deterministic clock under grant",
                    });
                } else {
                    record_ungranted(
                        &mut report,
                        sym,
                        tok.line,
                        tok.start,
                        end,
                        origin,
                        in_fn && !assign_lhs,
                        is_shorthand,
                        "ungranted Date clock access or alias",
                    );
                }
                i = next_i;
                continue;
            }

            // `Math`: ONLY explicit deterministic ECMA-262 members are allowed;
            // `Math.random`, `Math.valueOf`, `Math.toString`, dynamic `Math[k]`, and bare `Math`
            // are refused (or trapped in `node_modules` functions, never `.constructor`).
            if name == "Math" {
                match static_mem {
                    Some((ref prop, ni, _))
                        if !is_assignment_target(&tokens, i, ni) && is_safe_math_member(prop) =>
                    {
                        i = ni;
                        continue;
                    }
                    Some((ref prop, ni, e)) if prop == "constructor" => {
                        report.findings.push(Finding {
                            symbol: "Math.constructor".into(),
                            line: tok.line,
                            byte_start: tok.start,
                            byte_end: e,
                            in_function: in_fn,
                            shorthand_key: false,
                            disposition: Disposition::Refused,
                            reason: "member dynamic code access (.constructor) is build-refused",
                        });
                        i = ni;
                        continue;
                    }
                    Some((prop, ni, e)) => {
                        let assign_lhs = is_assignment_target(&tokens, i, ni);
                        record_ungranted(
                            &mut report,
                            format!("Math.{prop}"),
                            tok.line,
                            tok.start,
                            e,
                            origin,
                            in_fn && !assign_lhs,
                            false,
                            "non-allowlisted Math member (random or alias-exposing inherited method)",
                        );
                        i = ni;
                        continue;
                    }
                    None => {
                        record_ungranted(
                            &mut report,
                            "Math".into(),
                            tok.line,
                            tok.start,
                            tok.end,
                            origin,
                            in_fn && !bare_assign_lhs,
                            is_shorthand,
                            "unresolved Math alias or dynamic computed access",
                        );
                        i += 1;
                        continue;
                    }
                }
            }

            if name == "setTimeout" {
                if !bare_assign_lhs && grants.timers {
                    report.bridged_e14.push(Finding {
                        symbol: "setTimeout".into(),
                        line: tok.line,
                        byte_start: tok.start,
                        byte_end: tok.end,
                        in_function: in_fn,
                        shorthand_key: false,
                        disposition: Disposition::AdmittedBridgedE14,
                        reason: "bridged E14 deterministic timer under grant",
                    });
                } else {
                    record_ungranted(
                        &mut report,
                        "setTimeout".into(),
                        tok.line,
                        tok.start,
                        tok.end,
                        origin,
                        in_fn && !bare_assign_lhs,
                        is_shorthand,
                        "ungranted setTimeout",
                    );
                }
                i += 1;
                continue;
            }

            if (is_foreign_global(name) && !locals().names.contains(&(tok.start, tok.end)))
                || is_nondeterministic_global(name)
            {
                record_ungranted(
                    &mut report,
                    name.clone(),
                    tok.line,
                    tok.start,
                    tok.end,
                    origin,
                    in_fn && !bare_assign_lhs,
                    is_shorthand,
                    "foreign host or nondeterministic global",
                );
                i += 1;
                continue;
            }
        }
        i += 1;
    }
    report
}

/// Runs admission and rewrites any admitted `node_modules` lazy-trap sites to
/// explicit `ExactForbiddenGlobalError` throws so emitted bundles never retain
/// unrewritten forbidden globals, preserving valid syntax for shorthand object properties.
pub fn admit_and_rewrite_traps(
    src: &str,
    origin: ModuleOrigin,
    grants: GrantedCapabilities,
) -> Result<(String, AdmissionReport), AdmissionReport> {
    Bundle::new(src)
        .admit_segment(0..src.len(), origin, grants)
        .map(|(text, report)| (text.into_owned(), report))
}

fn rewrite<'a>(src: &'a str, report: &AdmissionReport) -> Cow<'a, str> {
    if report.admitted_traps.is_empty() {
        return Cow::Borrowed(src);
    }
    let mut rewritten = src.to_string();
    let mut traps = report.admitted_traps.clone();
    traps.sort_by_key(|b| std::cmp::Reverse(b.byte_start));
    for trap in traps {
        let escaped = trap.symbol.replace('\\', "\\\\").replace('"', "\\\"");
        let trap_expr = format!("(()=>{{throw new ExactForbiddenGlobalError(\"{escaped}\");}})()");
        let replacement = if trap.shorthand_key {
            let key = &src[trap.byte_start..trap.byte_end];
            format!("{key}: {trap_expr}")
        } else {
            trap_expr
        };
        rewritten.replace_range(trap.byte_start..trap.byte_end, &replacement);
    }
    Cow::Owned(rewritten)
}

#[allow(clippy::too_many_arguments)]
fn record_ungranted(
    report: &mut AdmissionReport,
    symbol: String,
    line: usize,
    byte_start: usize,
    byte_end: usize,
    origin: ModuleOrigin,
    trappable: bool,
    shorthand_key: bool,
    reason: &'static str,
) {
    match (origin, trappable) {
        (ModuleOrigin::NodeModules, true) => {
            report.admitted_traps.push(Finding {
                symbol,
                line,
                byte_start,
                byte_end,
                in_function: true,
                shorthand_key,
                disposition: Disposition::AdmittedLazyTrap,
                reason: "wrapped as ExactForbiddenGlobalError runtime trap",
            });
        }
        _ => {
            report.findings.push(Finding {
                symbol,
                line,
                byte_start,
                byte_end,
                in_function: trappable,
                shorthand_key: false,
                disposition: Disposition::Refused,
                reason,
            });
        }
    }
}

const STATELESS_TIMER_ERROR: &str = "The `timers` grant is unavailable in stateless app calls. \
    Remove `timers` and replace `setTimeout` with `after(ms, action)` in a Contract task.";

/// Check grants for a stateless app entry. Keep the grant record available
/// to app code while removing it from the named source exports.
pub fn entry_source(
    path: &std::path::Path,
    text: &str,
    mut grants: GrantedCapabilities,
) -> Result<(String, GrantedCapabilities), &'static str> {
    if grants.timers {
        return Err(STATELESS_TIMER_ERROR);
    }
    let export = grant_export(path, text, &mut grants).map_err(|e| e.message)?;
    let mut source = text.to_owned();
    if let Some(start) = export.map(|e| e.range.start) {
        source.replace_range(start..start + "export".len(), "      ");
    }
    Ok((source, grants))
}

#[derive(Debug)]
pub struct GrantError {
    pub range: Range<usize>,
    pub message: &'static str,
}

/// Check the same declaration without rewriting the entry or invoking the TypeScript tools.
pub fn check_app_grants(text: &str) -> Result<Option<GrantExport>, GrantError> {
    grant_export("app.ts".as_ref(), text, &mut GrantedCapabilities::default())
}

fn grant_export(
    path: &std::path::Path,
    text: &str,
    grants: &mut GrantedCapabilities,
) -> Result<Option<GrantExport>, GrantError> {
    use oxc_allocator::Allocator;
    use oxc_parser::Parser;
    use oxc_span::SourceType;

    let arena = Allocator::default();
    let ty = SourceType::from_path(path).unwrap_or_else(|_| SourceType::ts());
    let parsed = Parser::new(&arena, text, ty).parse();
    app_grant_export(&parsed.program, grants)
}

#[derive(Debug)]
pub struct GrantExport {
    pub range: Range<usize>,
    /// Only the app plan can say whether another consumer needs these lines.
    pub fetch: Vec<String>,
}

/// Read the same grant declaration when the compiler already parsed the entry for imports.
pub fn app_grant_export(
    program: &oxc_ast::ast::Program<'_>,
    grants: &mut GrantedCapabilities,
) -> Result<Option<GrantExport>, GrantError> {
    use oxc_ast::ast::{Declaration, Expression, Statement};

    for stmt in &program.body {
        let Statement::ExportDeclaration(export) = stmt else {
            continue;
        };
        let Declaration::VariableDeclaration(var) = &export.declaration else {
            continue;
        };
        if !var
            .declarations
            .iter()
            .any(|d| d.id.get_identifier_name().is_some_and(|id| id == "grants"))
        {
            continue;
        }
        let error = |message| GrantError {
            range: export.span.start as usize..export.span.end as usize,
            message,
        };
        let literal = match var.declarations.as_slice() {
            [d] if var.kind.is_const() => match &d.init {
                Some(Expression::StringLiteral(s)) => s.value.as_str(),
                Some(Expression::TemplateLiteral(t)) if t.expressions.is_empty() => t
                    .quasis
                    .first()
                    .and_then(|q| q.value.cooked.as_ref())
                    .and_then(|s| s.as_str()),
                _ => None,
            },
            _ => None,
        }
        .ok_or_else(|| error("declare grants as a standalone export const grants = '…'"))?;
        let mut fetch = Vec::new();
        for line in literal.lines().map(str::trim) {
            match line {
                "clock" => grants.clock = true,
                "timers" => return Err(error(STATELESS_TIMER_ERROR)),
                "crypto.random" => grants.crypto_random = true,
                _ if line.split_whitespace().next() == Some("net.fetch") => {
                    fetch.push(line.to_owned())
                }
                _ if line.split_whitespace().next() == Some("sqlite.open") => {
                    return Err(error(
                        "Named TypeScript sources receive only their Contract arguments and have no SQLite provider. Remove `sqlite.open` from `grants`.",
                    ));
                }
                _ => {}
            }
        }
        return Ok(Some(GrantExport {
            range: export.span.start as usize..export.span.end as usize,
            fetch,
        }));
    }
    Ok(None)
}
