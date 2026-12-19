//! The declarations whose clauses follow a call or a shape: `resource` (its
//! source, list, context, placeholder and whether its answer is kept),
//! `mutation` (its reply, what it refreshes, its `then`, and whether its sends
//! wait their turn) and `task` (its schedule).

use super::*;

impl Parser<'_> {
    /// `mutation NAME as shape T [queue | parallel] [refreshes a, b] [then action] [on failed(e)]`. The
    /// clauses after the shape may continue on deeper-indented lines, in the same order
    /// (`then` on the next line was `syntax-expected-section`).
    pub(super) fn mutation(&mut self, actions: &mut Vec<Action>) -> R<MutationDecl> {
        let span = self.expect_word("mutation")?;
        let name = self.named_ident(span)?;
        let shape = if self.at_ident("as") {
            self.next();
            if self.at_ident("remote") {
                self.next();
                let pspan = self.peek().span;
                match self.peek_kind() {
                    TokenKind::Ident(w) if w == "X3RS" => {
                        self.next();
                        TypeExpr::Named("string".into(), pspan)
                    }
                    TokenKind::Ident(w) => {
                        let bad = w.clone();
                        return self.err(
                            "syntax-remote-profile",
                            format!(
                                "`as remote {bad}` is not allowed: a remote resource must declare `as remote X3RS`"
                            ),
                        );
                    }
                    _ => {
                        return self
                            .err("syntax-remote-profile", "expected `X3RS` after `as remote`");
                    }
                }
            } else {
                self.expect_word("shape")?;
                self.type_expr()?
            }
        } else {
            TypeExpr::Infer(span)
        };
        let mut continued = false;
        // @ref LLP 1092 D1, LLP 1161.000 D1 — keywords only here: every
        // send of the mutation waits for the one before it, or none waits.
        let mode = if self.clause_ahead("queue", &mut continued) {
            MutationMode::Queue
        } else if self.clause_ahead("parallel", &mut continued) {
            MutationMode::Parallel
        } else {
            MutationMode::Newest
        };
        if mode != MutationMode::Newest {
            self.next();
        }
        let mut refreshes = Vec::new();
        if self.clause_ahead("refreshes", &mut continued) {
            self.next();
            loop {
                refreshes.push(self.ident()?);
                if !self.eat_punct(",") {
                    break;
                }
            }
        }
        if !refreshes.is_empty()
            && matches!(self.peek_kind(), TokenKind::Ident(word)
                if !matches!(word.as_str(), "queue" | "parallel" | "refreshes" | "then" | "on"))
        {
            return self.err(
                "syntax-expected-newline",
                "separate refreshed resources with commas: `refreshes board, feed`",
            );
        }
        let then = if self.clause_ahead("then", &mut continued) {
            let then_span = self.next().span;
            Some(self.named_ident(then_span).map(|name| (name, then_span))?)
        } else {
            None
        };
        if self.at_ident("else") {
            return self.err(
                "syntax-expected-newline",
                "mutations do not take an `else` fallback: only `resource` declares `else <placeholder>`; check `pending(m)` or `failure(m)` in the view instead",
            );
        }
        // A clause out of order (such as `refreshes cards queue`), or
        // both modes.
        if let Some(word) = ["queue", "parallel", "refreshes", "then"]
            .into_iter()
            .find(|w| self.at_ident(w))
        {
            return self.err(
                "syntax-expected-newline",
                format!(
                    "`{word}` is out of place: a mutation's clauses go `as shape T`, then \
                     `queue` or `parallel`, then `refreshes a, b`, then `then action`, each at most once"
                ),
            );
        }
        let failed = if self.clause_ahead("on", &mut continued) {
            let at = self.next().span;
            self.expect_word("failed")?;
            self.expect_punct("(")?;
            let (param, binder) = self.ident()?;
            self.expect_punct(")")?;
            let (requires, body) = self.action_body(at)?;
            let handler = format!("@failed:{name}");
            actions.push(Action {
                name: handler.clone(),
                params: vec![Param {
                    name: param,
                    ty: Some(TypeExpr::Named("Failure".into(), binder)),
                    span: binder,
                }],
                requires,
                body,
                span: at,
            });
            Some((handler, at))
        } else {
            self.newline()?;
            None
        };
        if continued && !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            return self.err(
                "syntax-expected",
                format!(
                    "a mutation's continued lines hold `queue` or `parallel`, `refreshes …`, `then …` and `on failed(e)`, in that order; found {}",
                    describe(self.peek_kind())
                ),
            );
        }
        if continued && matches!(self.peek_kind(), TokenKind::Dedent) {
            self.next();
        }
        Ok(MutationDecl {
            name,
            shape,
            mode,
            refreshes,
            then,
            failed,
            span,
        })
    }

    pub(super) fn resource(&mut self) -> R<ResourceDecl> {
        let span = self.expect_word("resource")?;
        let name = self.named_ident(span)?;
        self.expect_punct("=")?;
        let source = self.parse_source_target(span)?;
        self.expect_punct("(")?;
        let mut args = self.call_args()?;
        // @ref LLP 1017.000 P4c — one request for each
        // element of a list, keyed as a `for` row is.
        let each = if self.at_ident("for") {
            let at = self.next().span;
            let item = self.named_ident(at)?;
            self.expect_word("in")?;
            let list = self.expr()?;
            let key = if self.at_ident("key") {
                self.next();
                self.expect_punct("=")?;
                Some(self.expr()?)
            } else {
                None
            };
            if self.at_ident("with") {
                return self.err(
                    "syntax-resource-for-with",
                    "a resource over a list takes no `with`: write the context among the call's arguments",
                );
            }
            Some(ResourceEach {
                item,
                list,
                key,
                span: at,
            })
        } else {
            None
        };
        // @ref LLP 1027.005 D1/D6 — context remains ordinary source arguments.
        let identity = if self.at_ident("with") {
            self.next();
            let identity = args.len();
            loop {
                args.push(self.expr()?);
                if !self.eat_punct(",") {
                    break;
                }
            }
            Some(identity)
        } else {
            None
        };
        let mut continued = false;
        let pages = if self.clause_ahead("pages", &mut continued) {
            if each.is_some() {
                return self.pages_for_error();
            }
            if identity.is_some() {
                return self.err(
                    "syntax-resource-pages-with",
                    "remove `with` from a paginated resource. Put query inputs in the source call",
                );
            }
            Some(self.resource_pages(&mut continued)?)
        } else {
            None
        };
        let mut clause = |p: &mut Self, word: &str| {
            if pages.is_some() {
                p.clause_ahead(word, &mut continued)
            } else {
                p.at_ident(word)
            }
        };
        // @ref LLP 1161.002 D1 — asked only while the condition holds.
        let gate = if clause(self, "when") {
            if each.is_some() {
                return self.err(
                    "syntax-resource-for-when",
                    "a resource over a list takes no `when`: its list already leaves out what it should not ask",
                );
            }
            self.next();
            Some(self.expr()?)
        } else {
            None
        };
        let shape = if clause(self, "as") {
            self.next();
            if self.at_ident("remote") {
                self.next();
                let pspan = self.peek().span;
                match self.peek_kind() {
                    TokenKind::Ident(w) if w == "X3RS" => {
                        self.next();
                        TypeExpr::Named("string".into(), pspan)
                    }
                    TokenKind::Ident(w) => {
                        let bad = w.clone();
                        return self.err(
                            "syntax-remote-profile",
                            format!(
                                "`as remote {bad}` is not allowed: a remote resource must declare `as remote X3RS`"
                            ),
                        );
                    }
                    _ => {
                        return self
                            .err("syntax-remote-profile", "expected `X3RS` after `as remote`");
                    }
                }
            } else {
                self.expect_word("shape")?;
                self.type_expr()?
            }
        } else {
            TypeExpr::Infer(span)
        };
        // @ref LLP 1048.003 D6 — what shows until the source answers.
        let placeholder = if clause(self, "else") {
            if pages.is_some() {
                return self.err(
                    "syntax-resource-pages-else",
                    "remove `else` from a paginated resource. Its unloaded value is an empty list",
                );
            }
            if each.is_some() {
                return self.err(
                    "syntax-resource-for-else",
                    "a resource over a list takes no `else`: each element shows its shape's zero until its answer",
                );
            }
            self.next();
            let at = self.peek().span;
            if !matches!(self.peek_kind(), TokenKind::Ident(_)) {
                // `else []`, `else ""`: a value, where a call goes.
                return self.err(
                    "syntax-placeholder-call",
                    "a resource's `else` is a call: `else empty()` is its shape's zero (`[]` for a list, `\"\"` for text), with `field=constant` overrides for a record, or `else source(values…)`",
                );
            }
            let source = self.source_ident(at)?;
            self.expect_punct("(")?;
            let args = self.call_args()?;
            Some(Placeholder {
                source,
                args,
                span: at,
            })
        } else {
            None
        };
        // @ref LLP 1156.005 D4 — an answer the device's store never keeps.
        let transient = clause(self, "transient");
        if transient {
            self.next();
        }
        let mut gate = gate;
        let mut keep = clause(self, "keep");
        if keep {
            self.resource_keep(pages.is_some())?;
        }
        if gate.is_none() && clause(self, "when") {
            if each.is_some() {
                return self.err(
                    "syntax-resource-for-when",
                    "a resource over a list takes no `when`: its list already leaves out what it should not ask",
                );
            }
            self.next();
            gate = Some(self.expr()?);
            if !keep && clause(self, "keep") {
                self.resource_keep(pages.is_some())?;
                keep = true;
            }
        }
        if pages.is_some() && clause(self, "for") {
            return self.pages_for_error();
        }
        self.newline()?;
        if continued {
            if !matches!(self.peek_kind(), TokenKind::Dedent) {
                return self.err(
                    "syntax-expected",
                    "expected the end of the resource declaration. Place each clause once in declaration order",
                );
            }
            self.next();
        }
        Ok(ResourceDecl {
            name,
            source,
            args,
            identity,
            shape,
            placeholder,
            each,
            pages,
            transient,
            keep,
            gate,
            span,
        })
    }

    fn resource_keep(&mut self, paginated: bool) -> R<()> {
        if paginated {
            return self.err(
                "syntax-resource-pages-keep",
                "remove `keep` from a paginated resource. Pages live only in the current session",
            );
        }
        self.next();
        Ok(())
    }

    fn pages_for_error<T>(&self) -> R<T> {
        self.err(
            "syntax-resource-pages-for",
            "choose `pages` for sequential requests or `for` for requests over a known list",
        )
    }

    fn resource_pages(&mut self, continued: &mut bool) -> R<ResourcePages> {
        let span = self.next().span;
        let cursor = self.named_ident(span)?;
        self.expect_punct(":")?;
        let cursor_ty = self.type_expr()?;
        if !self.clause_ahead("next", continued) {
            return self.err(
                "syntax-resource-pages-next",
                "supply `next page => …` or `next (page, prev) => …` after the cursor type",
            );
        }
        self.next();
        let params = self.arrow_params()?;
        let (page, prev) = match params.as_slice() {
            [(page, _)] => (page.clone(), None),
            [(page, _), (prev, _)] if page != prev => (page.clone(), Some(prev.clone())),
            _ => return self.err(
                "syntax-resource-pages-next",
                "write `next page => …` or `next (page, prev) => …` with distinct parameter names",
            ),
        };
        let next = self.next_page_expr()?;
        let limit = "supply a positive integer literal for the page bound, as in `limit 16`";
        if !self.clause_ahead("limit", continued) {
            return self.err("syntax-resource-pages-limit", limit);
        }
        self.next();
        let Some(max_pages) = self.positive_literal() else {
            return self.err("syntax-resource-pages-limit", limit);
        };
        self.next();
        if matches!(self.peek_kind(), TokenKind::Punct(_)) {
            return self.err("syntax-resource-pages-limit", limit);
        }
        Ok(ResourcePages {
            cursor,
            cursor_ty,
            page,
            params: params.into_iter().map(|(_, span)| span).collect(),
            prev,
            next,
            max_pages: max_pages.get(),
            span,
        })
    }

    // LLP 1262 allows the two arms of `next` to occupy an indented pair of lines.
    fn next_page_expr(&mut self) -> R<Expr> {
        let start = self.pos;
        let mark = self.mark();
        let condition = self.expr()?;
        if !matches!(self.peek_kind(), TokenKind::Newline)
            || !matches!(self.peek2(), TokenKind::Indent)
            || !matches!(
                self.tokens.get(self.pos + 2).map(|t| &t.kind),
                Some(TokenKind::Punct("?"))
            )
        {
            return Ok(condition);
        }
        self.next();
        self.next();
        self.next();
        let depth = self.last;
        let yes = self.expr()?;
        let depth = depth.max(self.last);
        self.newline()?;
        self.expect_punct(":")?;
        let no = self.expr()?;
        let span = condition.span();
        self.built(depth.max(self.last), span)?;
        let mut next = Expr::Ternary(Box::new(condition), Box::new(yes), Box::new(no), span);
        self.record_expression(start, &mut next);
        self.finish(mark, crate::cst::SyntaxKind::TernaryExpr);
        self.newline()?;
        if !matches!(self.peek_kind(), TokenKind::Dedent) {
            return self.err("syntax-expected", "dedent `limit` to align with `next`");
        }
        self.next();
        Ok(next)
    }

    /// Whether the next clause is `word`, on this line or on a continued
    /// one: the first continued line opens an indented block (`continued`
    /// records it), each later one is a line of that block.
    pub(super) fn clause_ahead(&mut self, word: &str, continued: &mut bool) -> bool {
        if self.at_ident(word) {
            return true;
        }
        let ahead = |n: usize| &self.tokens[(self.pos + n).min(self.tokens.len() - 1)].kind;
        let is_word = |k: &TokenKind| matches!(k, TokenKind::Ident(w) if w == word);
        let opens = !*continued
            && matches!(ahead(0), TokenKind::Newline)
            && matches!(ahead(1), TokenKind::Indent)
            && is_word(ahead(2));
        let goes_on = *continued && matches!(ahead(0), TokenKind::Newline) && is_word(ahead(1));
        if opens {
            self.next();
            self.next();
            *continued = true;
        } else if goes_on {
            self.next();
        }
        opens || goes_on
    }

    pub(super) fn task(&mut self) -> R<Task> {
        let span = self.expect_word("task")?;
        let name = self.named_ident(span)?;
        // @ref LLP 1092 D7 — `mount`, or a gate: `when cond [key=expr]`, or
        // `key=expr` alone (`when true`), spelled as `for` spells its key.
        let Some((gate, key)) = self.gate()? else {
            return self.err(
                "syntax-task-start",
                format!("`task {name}` starts at `mount`, or while a condition holds: `when cond`, `when cond key=expr` or `key=expr`"),
            );
        };
        let mut timer = None;
        let mut options = Vec::new();
        self.block_or_brace(|p| {
            let (f, fspan) = p.ident()?;
            let mut kind = match f.as_str() {
                "every" => TaskKind::Every,
                "after" => TaskKind::After,
                "change" => TaskKind::Change,
                _ => {
                    return p.err(
                        "contract-task-body",
                        "a task body is `every(ms, action)`, `every(frame, action)`, `after(ms, action)` or `change(action)` with `key=`",
                    )
                }
            };
            p.expect_punct("(")?;
            // `every(frame, a)`: `frame` there is a word, not an expression (LLP 1073 D1).
            let frame = p.at_ident("frame") && matches!(p.peek2(), TokenKind::Punct(","));
            let ms = if kind == TaskKind::Change {
                Expr::Number(0.0, fspan)
            } else if frame {
                if kind == TaskKind::After {
                    return p.err(
                        "contract-task-body",
                        "`after` takes milliseconds; `every(frame, action)` fires each frame",
                    );
                }
                kind = TaskKind::Frame;
                let at = p.next().span;
                Expr::Number(0.0, at)
            } else {
                p.parse_duration_expr()?
            };
            if kind != TaskKind::Change {
                p.expect_punct(",")?;
            }
            let action = p.named_ident(fspan)?;
            while p.eat_punct(",") {
                let (name, at) = p.ident()?;
                p.expect_punct("=")?;
                options.push((name, p.expr()?, at));
            }
            p.expect_punct(")")?;
            p.item_end()?;
            if timer.is_some() {
                return duplicate("task entry", &f, fspan, span);
            }
            timer = Some((kind, (ms, action, fspan)));
            Ok(())
        })?;
        let (kind, timer) = timer.ok_or(SyntaxError {
            id: "contract-task-body",
            message:
                "a task needs `every(ms, action)`, `every(frame, action)` or `after(ms, action)`"
                    .into(),
            span,
        })?;
        Ok(Task {
            name,
            kind,
            gate,
            key,
            timer,
            options,
            span,
        })
    }

    fn positive_literal(&mut self) -> Option<std::num::NonZeroU32> {
        if !matches!(self.peek_kind(), TokenKind::Number(_)) {
            return None;
        }
        self.number_spelling(self.peek().span).parse().ok()
    }

    /// A written type. Its nesting is bounded so a deep one is refused
    /// before it builds a tree every later pass would walk.
    pub(super) fn type_expr(&mut self) -> R<TypeExpr> {
        if self.type_depth > MAX_TYPE_NESTING {
            return Err(too_deep(self.peek().span));
        }
        self.type_depth += 1;
        let result = self.type_expr_inner();
        self.type_depth -= 1;
        result
    }

    fn type_expr_inner(&mut self) -> R<TypeExpr> {
        // `action` is a keyword everywhere else; as a prop type it names an
        // action reference (LLP 1004 D3: children are views over their props).
        if self.at_ident("action") {
            let span = self.next().span;
            let ty = self.parse_action_type(span)?;
            if type_nesting(&ty) > MAX_TYPE_NESTING {
                return Err(too_deep(span));
            }
            return Ok(ty);
        }
        let (name, span) = self.ident()?;
        let mut ty = match name.as_str() {
            "Id" if self.at_punct("<") => self.id_type(span)?,
            "enum" => {
                self.expect_punct("<")?;
                let mut values = Vec::new();
                loop {
                    let token = self.next();
                    let TokenKind::Str(value) = token.kind else {
                        return self.err("syntax-enum", "enum members are quoted strings");
                    };
                    if values.contains(&value) {
                        return self.err("syntax-enum", "enum members must be distinct");
                    }
                    values.push(value);
                    if self.at_punct(">") {
                        break;
                    }
                    self.expect_punct(",")?;
                }
                self.expect_punct(">")?;
                TypeExpr::Enum(values, span)
            }
            "option" => {
                let open = self.expect_punct("<")?;
                let inner = self.type_expr()?;
                let close = self.expect_punct(">")?;
                // A suffix cannot follow an action or another option, or precede a list bound.
                if !matches!(inner, TypeExpr::Option(..) | TypeExpr::Action(..))
                    && !self.at_punct("[")
                {
                    if let Some(edits) = &mut self.canonical_option_edits {
                        use crate::migrate::Edit;
                        edits.extend([
                            Edit::new(span, span, ""),
                            Edit::new(open, open, ""),
                            Edit::new(close, close, "?"),
                        ]);
                    }
                }
                TypeExpr::Option(Box::new(inner), span)
            }
            // @ref LLP 1116.015 D2 — a list type is `T[]`.
            "list" if self.at_punct("<") => {
                let open = self.next().span;
                let inner = self.type_expr()?;
                let close = self.expect_punct(">")?;
                self.edits.push(crate::migrate::Edit::new(span, span, ""));
                self.edits.push(crate::migrate::Edit::new(open, open, ""));
                self.edits
                    .push(crate::migrate::Edit::new(close, close, "[]"));
                self.retired.push(SyntaxError {
                    id: "syntax-list-type",
                    message: format!("write `{inner}[]`: a list type is `T[]`, as in TypeScript"),
                    span,
                });
                TypeExpr::List(Box::new(inner), span)
            }
            _ => TypeExpr::Named(name, span),
        };
        let mut depth = type_nesting(&ty);
        while self.at_punct("[") {
            let open = self.next().span;
            depth += 1;
            if depth > MAX_TYPE_NESTING {
                return Err(too_deep(open));
            }
            ty = if self.eat_punct("]") {
                TypeExpr::List(Box::new(ty), span)
            } else {
                let at = self.peek().span;
                let maximum = self.positive_literal();
                let refusal = || {
                    SyntaxError {
                    id: "syntax-list-maximum",
                    message: "a list maximum is a positive integer literal up to 4294967295, as in `number[64]`".into(),
                    span: at,
                }
                };
                let maximum = maximum.ok_or_else(refusal)?;
                self.next();
                if !self.eat_punct("]") {
                    return Err(refusal());
                }
                TypeExpr::BoundedList(Box::new(ty), maximum, span)
            };
        }
        let ty = self.apply_optional_suffix(ty, span)?;
        if type_nesting(&ty) > MAX_TYPE_NESTING {
            return Err(too_deep(span));
        }
        Ok(ty)
    }
}

/// The deepest a written type may nest. Above the type pass's
/// `MAX_TYPE_DEPTH` (64), so a moderately deep type still reaches that
/// pass's `type-too-deep`, while every walk of a parsed type stays shallow.
const MAX_TYPE_NESTING: usize = 128;

fn too_deep(span: Span) -> SyntaxError {
    SyntaxError {
        id: "syntax-type-depth",
        message: format!("types nest more than {MAX_TYPE_NESTING} levels deep"),
        span,
    }
}

/// How deeply `ty` nests: one for each option, list or action around a
/// type. Iterative, so it takes no frame for each level.
fn type_nesting(ty: &TypeExpr) -> usize {
    let mut deepest = 0;
    let mut open = vec![(ty, 0)];
    while let Some((ty, depth)) = open.pop() {
        deepest = deepest.max(depth);
        match ty {
            TypeExpr::Option(inner, _)
            | TypeExpr::List(inner, _)
            | TypeExpr::BoundedList(inner, _, _) => open.push((inner, depth + 1)),
            TypeExpr::Action(Some(params), _) => {
                open.extend(params.iter().map(|p| (p, depth + 1)));
            }
            _ => {}
        }
    }
    deepest
}
