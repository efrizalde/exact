//! Expressions: precedence climbing over binary operators, prefix
//! operators, postfix field access, and primaries (literals, templates,
//! calls, `some`, inline `match`), with the depth each node is built at.

use super::*;

/// How deeply expressions may nest in the source (parentheses, prefix
/// operators, arguments, branches), and how deep one expression's tree may
/// be (a long `+` chain is a deep tree). Every later pass recurses over the
/// tree; these bounds keep a compile inside a 2 MB thread's stack even
/// unoptimized (a release build has room for ten times as much), and past
/// them is a refusal, never a stack overflow. No app's deepest expression
/// is a third of either (21 levels, 2026-09-22).
const MAX_NESTING: u32 = 64;
const MAX_TREE_DEPTH: usize = 100;

impl Parser<'_> {
    #[inline(never)]
    pub(super) fn record_expression(&mut self, start: usize, expr: &mut Expr) {
        let range = (self.tokens[start].span, self.tokens[self.pos - 1].span);
        if let Some(id) = expr.expression_id() {
            self.expression_ranges[id.get() as usize - 1] = range;
        } else {
            #[cfg(test)]
            let capacity = self.expression_ranges.capacity();
            self.expression_ranges.push(range);
            #[cfg(test)]
            if self.expression_ranges.capacity() != capacity {
                self.expression_work += self.expression_ranges.len() - 1;
            }
            let id = u32::try_from(self.expression_ranges.len()).expect("source expression limit");
            expr.mark_expression(std::num::NonZeroU32::new(id).unwrap());
        }
        #[cfg(test)]
        {
            self.expression_work += 1;
        }
    }

    pub(super) fn state_literal(&mut self) -> R<Expr> {
        let start = self.pos;
        let span = self.peek().span;
        self.nest()?;
        let mut value = match self.peek_kind() {
            TokenKind::Number(_) | TokenKind::Punct("-") => {
                Expr::Number(self.step_number("a literal number")?, span)
            }
            TokenKind::Ident(word) if word == "some" => {
                self.next();
                self.expect_punct("(")?;
                let inner = self.state_literal()?;
                self.expect_punct(")")?;
                Expr::Some(Box::new(inner), span)
            }
            TokenKind::Punct("[") => {
                self.next();
                let mut items = Vec::new();
                while !self.at_punct("]") {
                    items.push(self.state_literal()?);
                    if !self.eat_punct(",") {
                        break;
                    }
                }
                self.expect_punct("]")?;
                Expr::List(items, span)
            }
            TokenKind::Str(_) => self.primary()?,
            TokenKind::Ident(word) if matches!(word.as_str(), "true" | "false" | "none") => {
                self.primary()?
            }
            _ => {
                return self.err(
                    "syntax-expected-step",
                    "expected a number, string, bool, none, some(literal) or list of literals",
                )
            }
        };
        self.depth -= 1;
        self.record_expression(start, &mut value);
        Ok(value)
    }

    pub(super) fn expr(&mut self) -> R<Expr> {
        self.nest()?;
        let e = self.ternary();
        self.depth -= 1;
        e
    }

    /// Record the depth of a node just built over children `below` deep,
    /// refusing it past the bound before anything deeper exists.
    pub(super) fn built(&mut self, below: usize, span: Span) -> R<()> {
        self.last = below + 1;
        if self.last > MAX_TREE_DEPTH {
            return Err(SyntaxError {
                id: "syntax-expression-depth",
                message: format!(
                    "this expression is more than {MAX_TREE_DEPTH} operations deep: split it into `derive`s"
                ),
                span,
            });
        }
        Ok(())
    }

    pub(super) fn nest(&mut self) -> R<()> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            self.depth -= 1;
            return self.err(
                "syntax-expression-depth",
                format!("expressions nest more than {MAX_NESTING} deep here: name the inner ones with `derive`"),
            );
        }
        Ok(())
    }

    pub(super) fn ternary(&mut self) -> R<Expr> {
        let start = self.pos;
        let m = self.mark();
        let mut cond = self.binary(0)?;
        // vNext: `x ?? d` nullish coalescing over `option<T>` (`LLP 1218.000` D2, `1223.000` D1).
        while self.eat_punct("??") {
            let below = self.last;
            let rhs = self.binary(0)?;
            let span = cond.span();
            self.built(below.max(self.last), span)?;
            cond = self.build_nullish_coalesce(cond, rhs, span);
            self.record_expression(start, &mut cond);
        }
        if self.eat_punct("?") {
            let below = self.last;
            let a = self.expr()?;
            let below = below.max(self.last);
            // A ternary broken over lines outside brackets: the
            // next line starts with its `:`.
            let next = self.tokens[self.pos..]
                .iter()
                .find(|t| !matches!(t.kind, TokenKind::Newline | TokenKind::Indent));
            if matches!(self.peek_kind(), TokenKind::Newline | TokenKind::Indent)
                && matches!(next.map(|t| &t.kind), Some(TokenKind::Punct(":")))
            {
                return self.err(
                    "syntax-expected",
                    "the ternary's `:` is on the next line, and a line ends an expression \
                     outside brackets: wrap the whole ternary in parentheses, as in \
                     `let label = (done\n      ? \"Done\"\n      : \"Open\")`",
                );
            }
            self.expect_punct(":")?;
            let b = self.expr()?;
            let span = cond.span();
            self.built(below.max(self.last), span)?;
            let mut expr = Expr::Ternary(Box::new(cond), Box::new(a), Box::new(b), span);
            self.record_expression(start, &mut expr);
            self.finish(m, crate::cst::SyntaxKind::TernaryExpr);
            return Ok(expr);
        }
        Ok(cond)
    }

    pub(super) fn binary(&mut self, min_prec: u8) -> R<Expr> {
        let start = self.pos;
        let mut left = self.unary()?;
        let mut depth = self.last;
        loop {
            if 3 >= min_prec
                && self.at_ident("is")
                && matches!(
                    self.peek2(),
                    TokenKind::Ident(w) if matches!(w.as_str(), "Ok" | "Failed" | "Pending" | "Idle")
                )
            {
                if let Some(is_expr) = self.try_outcome_is(left)? {
                    let span = is_expr.span();
                    self.built(depth, span)?;
                    depth = self.last;
                    left = is_expr;
                    self.record_expression(start, &mut left);
                    continue;
                }
                unreachable!();
            }
            if self.at_punct("/-") {
                return self.err(
                    "syntax-slashdash-placement",
                    "`/-` disables a whole declaration, member, view node, or list item — not a binary operand",
                );
            }
            if let TokenKind::Punct(strict @ ("===" | "!==")) = self.peek_kind().clone() {
                if strict == "===" && self.stop_before_strict_eq {
                    break;
                }
                if 3 < min_prec {
                    break;
                }
                let loose = if strict == "===" { "==" } else { "!=" };
                return self.err(
                    "syntax-refused-idiom",
                    format!("Contract has no `{strict}`: write `{loose}`, which compares lists and records by value"),
                );
            }
            if let TokenKind::Ident(w) = self.peek_kind() {
                if w == "or" && 1 >= min_prec {
                    return self.err(
                        "syntax-legacy-boolean-op",
                        "`or` was retired in Contract Slate v1 (LLP 1248): write `||`",
                    );
                }
                if w == "and" && 2 >= min_prec {
                    return self.err(
                        "syntax-legacy-boolean-op",
                        "`and` was retired in Contract Slate v1 (LLP 1248): write `&&`",
                    );
                }
            }
            let (op, prec) = match self.peek_kind() {
                TokenKind::Punct("||") => (BinOp::Or, 1),
                TokenKind::Punct("&&") => (BinOp::And, 2),
                TokenKind::Punct("==") => (BinOp::Eq, 3),
                TokenKind::Punct("!=") => (BinOp::Ne, 3),
                TokenKind::Punct("<") => (BinOp::Lt, 4),
                TokenKind::Punct("<=") => (BinOp::Le, 4),
                TokenKind::Punct(">") => (BinOp::Gt, 4),
                TokenKind::Punct(">=") => (BinOp::Ge, 4),
                TokenKind::Punct("+") => (BinOp::Add, 5),
                TokenKind::Punct("-") => (BinOp::Sub, 5),
                TokenKind::Punct("*") => (BinOp::Mul, 6),
                TokenKind::Punct("/") => (BinOp::Div, 6),
                TokenKind::Punct("%") => (BinOp::Rem, 6),
                _ => break,
            };
            if prec < min_prec {
                break;
            }
            if op == BinOp::Div && self.at_slashdash() {
                break;
            }
            if op == BinOp::Rem && self.at_percent_unit(&left) {
                break;
            }
            self.next();
            let right = self.binary(prec + 1)?;
            let span = left.span();
            self.built(depth.max(self.last), span)?;
            depth = self.last;
            left = Expr::Binary(op, Box::new(left), Box::new(right), span);
            self.record_expression(start, &mut left);
        }
        self.last = depth;
        Ok(left)
    }

    pub(super) fn unary(&mut self) -> R<Expr> {
        self.refuse_update_operator()?;
        let op = if self.at_punct("-") {
            UnOp::Neg
        } else if self.at_punct("!") {
            UnOp::Not
        } else if self.at_ident("not") {
            return self.err(
                "syntax-legacy-boolean-op",
                "`not` was retired in Contract Slate v1 (LLP 1248): write `!`",
            );
        } else {
            return self.postfix();
        };
        let start = self.pos;
        let span = self.next().span;
        // Fold `-8px` / `-300ms` directly into a signed physical unit string (`LLP 1223.000` D1).
        if op == UnOp::Neg {
            if let TokenKind::Unit(n, unit) = self.peek_kind().clone() {
                let u_span = self.next().span;
                let full_span = Span {
                    end_col: if u_span.line == span.line {
                        u_span.end_col
                    } else {
                        span.end_col
                    },
                    ..span
                };
                self.last = 1;
                let mut expr = Expr::Str(
                    format!("{}{unit}", super::vnext::format_unit_number(-n)),
                    full_span,
                );
                self.record_expression(start, &mut expr);
                return Ok(expr);
            }
        }
        self.nest()?;
        let e = self.unary();
        self.depth -= 1;
        let e = e?;
        self.built(self.last, span)?;
        let mut expr = Expr::Unary(op, Box::new(e), span);
        self.record_expression(start, &mut expr);
        Ok(expr)
    }

    pub(super) fn postfix(&mut self) -> R<Expr> {
        let start = self.pos;
        let mut e = self.primary()?;
        self.record_expression(start, &mut e);
        loop {
            let (last, next) = (self.tokens[self.pos - 1].span, self.peek().span);
            if next.line == last.line {
                self.refuse_update_operator()?;
            }
            // `xs[i]`, `s[0]`: the web's bracket indexing, directly after its value.
            if self.at_punct("[") && next.line == last.line && next.col == last.end_col {
                return self.err(
                    "syntax-refused-idiom",
                    "Contract has no `xs[i]`: write `xs.at(i)`, an option (`none` past the end; a negative index counts from the end, unlike `xs[i]`), read as `match xs.at(i) { case some(x) => x, case none => 0 }` with what `none` shows; for text, `s.slice(i, i + 1)`",
                );
            }
            if self.eat_punct("?.") {
                let (field, span) = self.field_name()?;
                self.built(self.last, span)?;
                e = self.build_optional_member(e, field, span);
                self.record_expression(start, &mut e);
                continue;
            }
            // Postfix record update: `base with { field: expr, ... }` (LLP 1249 D1).
            // Guarded by strict two-token lookahead (`with` followed immediately by `{`)
            // so `resource ... with ctx`, `style X = Base with:`, and `with style(...):`
            // are unaffected.
            if self.at_ident("with")
                && matches!(
                    self.tokens.get(self.pos + 1).map(|t| &t.kind),
                    Some(TokenKind::Punct("{"))
                )
            {
                let below = self.last;
                let with_span = self.next().span; // consume `with`
                let fields = self.record_update_fields(with_span)?;
                self.built(below.max(self.last), with_span)?;
                e = Expr::RecordUpdate {
                    base: Box::new(e),
                    fields,
                    span: with_span,
                };
                self.record_expression(start, &mut e);
                continue;
            }
            if !self.at_punct(".") {
                break;
            }
            self.next();
            let (field, span) = self.field_name()?;
            // `xs.map(f)`: the web's method call, directly after the name.
            let next = self.peek().span;
            // `Enum.Variant(args…)` or `Enum.Variant` (LLP 1196 D2b).
            if let Expr::Ident(ref enum_name, _) = e {
                if enum_name.starts_with(|c: char| c.is_ascii_uppercase())
                    && field.starts_with(|c: char| c.is_ascii_uppercase())
                {
                    let enum_name = enum_name.clone();
                    if self.at_punct("(")
                        && next.line == span.line
                        && next.col == span.col + field.chars().count() as u32
                    {
                        let below = self.last;
                        self.next();
                        let args = self.call_args()?;
                        self.built(below.max(self.last), span)?;
                        e = Expr::EnumVariant {
                            enum_name,
                            variant: field,
                            args,
                            span,
                        };
                        self.record_expression(start, &mut e);
                        continue;
                    }
                    self.built(self.last, span)?;
                    e = Expr::EnumVariant {
                        enum_name,
                        variant: field,
                        args: Vec::new(),
                        span,
                    };
                    self.record_expression(start, &mut e);
                    continue;
                }
            }
            if self.at_punct("(")
                && next.line == span.line
                && next.col == span.col + field.chars().count() as u32
            {
                if matches!(
                    field.as_str(),
                    "find"
                        | "some"
                        | "every"
                        | "isSome"
                        | "isNone"
                        | "prepend"
                        | "append"
                        | "toggle"
                ) {
                    let below = self.last;
                    if let Some(lowered) = self.try_vnext_collection_method(e, &field, span)? {
                        self.built(below.max(self.last), span)?;
                        e = lowered;
                        self.record_expression(start, &mut e);
                        continue;
                    }
                    unreachable!();
                }
                // @ref LLP 1116.015 D2 — a roster function whose first argument is
                // its subject is called on it: `s.trim()` is `trim(s)`.
                if crate::idioms::is_method(&field) {
                    let below = self.last;
                    self.next();
                    let mut args = vec![e];
                    args.extend(self.call_args()?);
                    self.built(below.max(self.last), span)?;
                    self.methods.push((field.clone(), span, self.in_block));
                    e = Expr::Call(field, args, span);
                    self.record_expression(start, &mut e);
                    continue;
                }
                return Err(SyntaxError {
                    id: "syntax-method-call",
                    message: format!(
                        "`.{field}(…)` is a method call: {}",
                        crate::idioms::method_fix(&field)
                    ),
                    span,
                });
            }
            self.built(self.last, span)?;
            // `xs.length` is `length(xs)`, which the checker resolves by the
            // receiver's type: a record's `length` field is read as one
            // (@ref LLP 1116.015 D2).
            e = if field == "length" {
                self.methods.push((field.clone(), span, self.in_block));
                Expr::Call(field, vec![e], span)
            } else {
                Expr::Member(Box::new(e), field, span)
            };
            self.record_expression(start, &mut e);
        }
        Ok(e)
    }

    // Only expression positions distinguish updates from CSS's dashed names.
    // Keep the signs separate in the lexer for `color-profile --brand`.
    fn refuse_update_operator(&self) -> R<()> {
        let first = self.peek();
        let Some(second) = self.tokens.get(self.pos + 1) else {
            return Ok(());
        };
        if let (TokenKind::Punct(sign @ ("-" | "+")), TokenKind::Punct(other)) =
            (&first.kind, &second.kind)
        {
            if sign == other
                && first.span.line == second.span.line
                && first.span.end_col == second.span.col
            {
                return self.err(
                    "syntax-refused-idiom",
                    format!("Contract has no `{sign}{sign}`: write `n {sign} 1`, or `n = n {sign} 1` in an action; for double negation write `-(-n)` or `- -n`"),
                );
            }
        }
        Ok(())
    }

    pub(super) fn primary(&mut self) -> R<Expr> {
        let t = self.next();
        let span = t.span;
        // A leaf's depth; a composite records its own below.
        self.last = 1;
        match t.kind {
            TokenKind::Number(n) => Ok(Expr::Number(n, span)),
            TokenKind::Unit(n, unit) => Ok(Expr::Str(
                format!("{}{unit}", super::vnext::format_unit_number(n)),
                span,
            )),
            TokenKind::Str(s) => Ok(Expr::Str(s, span)),
            TokenKind::Template(raw) => self.template(&raw, span),
            TokenKind::Punct("(") => {
                let e = self.expr()?;
                self.expect_punct(")")?;
                Ok(e)
            }
            TokenKind::Punct("[") => self.list_expression(span),
            TokenKind::Punct("?") => {
                let m = self.tokens[self.pos - 1].raw_idx.map(super::blocks::CstMark);
                let h = self.parse_typed_hole(span);
                self.finish(m, crate::cst::SyntaxKind::HoleExpr);
                Ok(h)
            }
            TokenKind::Punct("/-") => Err(SyntaxError {
                id: "syntax-slashdash-placement",
                message: "`/-` disables a whole declaration, member, view node, or list item — not a binary operand".into(),
                span,
            }),
            TokenKind::Ident(w) => self.primary_ident(w, span),
            other => Err(expected_expression(&other, span)),
        }
    }

    // Keep the list's temporaries off the stack when parsing other forms.
    // Items may span lines, and a trailing comma is allowed (LLP 1088 §9.1).
    #[inline(never)]
    fn list_expression(&mut self, span: Span) -> R<Expr> {
        let (mut items, mut deepest) = (Vec::new(), 0);
        while !self.at_punct("]") {
            if self.at_slashdash() {
                let sm = self.mark();
                self.next(); // `/-`
                let _ = self.discarding(|p| p.expr())?;
                self.finish(sm, crate::cst::SyntaxKind::SlashdashItem);
                if !self.eat_punct(",") {
                    break;
                }
                continue;
            }
            if self.at_punct(".") || self.at_punct("..") {
                return self.err(
                    "syntax-refused-idiom",
                    "Contract has no spread: write `xs.concat([x])` for `[...xs, x]`",
                );
            }
            items.push(self.expr()?);
            deepest = deepest.max(self.last);
            if !self.eat_punct(",") {
                break;
            }
        }
        if !self.eat_punct("]") {
            return self.err(
                "syntax-expected",
                format!(
                    "expected `,` or `]` in a list, found {}",
                    describe(self.peek_kind())
                ),
            );
        }
        self.built(deepest, span)?;
        Ok(Expr::List(items, span))
    }

    /// Parse `{ field: expr, ... }` for postfix record updates (`LLP 1249` D1).
    /// Skips `Newline` tokens inside braces so both single-line and multi-line
    /// updates with trailing commas parse cleanly.
    #[inline(never)]
    fn record_update_fields(&mut self, with_span: Span) -> R<Vec<Expr>> {
        self.expect_punct("{")?;
        let (mut fields, mut deepest) = (Vec::new(), 0);
        self.skip_newlines();
        if self.eat_punct("}") {
            return Err(SyntaxError {
                id: "syntax-record-empty-update",
                message: "empty record update `with {}`: provide at least one `field: expr` update, or use the base expression directly".into(),
                span: with_span,
            });
        }
        while !self.at_punct("}") {
            if self.at_slashdash() {
                let sm = self.mark();
                self.next(); // `/-`
                let _ = self.discarding(|p| {
                    let _ = p.field_name()?;
                    p.expect_punct(":")?;
                    let _ = p.expr()?;
                    Ok(())
                })?;
                self.finish(sm, crate::cst::SyntaxKind::SlashdashItem);
                self.skip_newlines();
                let _ = self.eat_punct(",");
                self.skip_newlines();
                continue;
            }
            let field_start = self.pos;
            let (name, field_span) = self.field_name()?;
            self.skip_newlines();
            if self.at_punct("=") {
                return self.err(
                    "syntax-record-field-colon",
                    format!("record update fields use `:`, not `=`: write `{name}: <value>`"),
                );
            }
            if matches!(
                self.peek_kind(),
                TokenKind::Punct("," | "}") | TokenKind::Newline
            ) {
                return Err(SyntaxError {
                    id: "syntax-record-field-colon",
                    message: format!(
                        "record update fields require explicit `: value` (no field punning): write `{name}: {name}`"
                    ),
                    span: field_span,
                });
            }
            self.expect_punct(":")?;
            self.skip_newlines();
            let value = self.expr()?;
            deepest = deepest.max(self.last);
            let mut arg = Expr::NamedArg(name, Box::new(value), field_span);
            self.record_expression(field_start, &mut arg);
            fields.push(arg);
            self.skip_newlines();
            if !self.eat_punct(",") {
                break;
            }
            self.skip_newlines();
        }
        if !self.eat_punct("}") {
            return self.err(
                "syntax-expected",
                format!(
                    "expected `,` or `}}` in record update, found {}",
                    describe(self.peek_kind())
                ),
            );
        }
        if fields.is_empty() {
            return Err(SyntaxError {
                id: "syntax-record-empty-update",
                message: "empty record update `with {}`: provide at least one `field: expr` update, or use the base expression directly".into(),
                span: with_span,
            });
        }
        self.last = deepest;
        Ok(fields)
    }

    #[inline(never)]
    fn primary_ident(&mut self, word: String, span: Span) -> R<Expr> {
        // `none(value=1)`: a reserved word names no shape (LLP 1088 D5).
        if matches!(word.as_str(), "true" | "false" | "none") && self.at_punct("(") {
            return Err(SyntaxError {
                id: "syntax-keyword-as-value",
                message: format!(
                    "{}, so it names no shape or function",
                    super::names::reserved_message(&word).replace("; choose another name", "")
                ),
                span,
            });
        }
        match word.as_str() {
            "true" => Ok(Expr::Bool(true, span)),
            "false" => Ok(Expr::Bool(false, span)),
            "none" => Ok(Expr::None(span)),
            "some" => self.some_expression(span),
            "parseId" if self.at_punct("<") => self.parse_id_expr(span),
            "match" => self.match_expression(span),
            // A contextual keyword (`state`, `key`, `refresh`) reads as the
            // name it is here; a reserved one is never a value (LLP 1088 D5).
            _ if super::names::is_reserved(&word) => Err(SyntaxError {
                id: "syntax-keyword-as-value",
                message: format!(
                    "`{word}` is reserved in Contract (it shapes an expression), so it is not a value"
                ),
                span,
            }),
            _ if self.eat_punct("(") => self.call_expression(word, span),
            _ => Ok(Expr::Ident(word, span)),
        }
    }

    #[inline(never)]
    fn some_expression(&mut self, span: Span) -> R<Expr> {
        self.expect_punct("(")?;
        let e = self.expr()?;
        // `some(xs, x => …)`: the web's `Array.prototype.some`.
        if self.at_punct(",") {
            return self.err(
                "syntax-refused-idiom",
                format!(
                    "`some(x)` makes an option; {}",
                    crate::idioms::refusal("some").unwrap_or_else(|| {
                        "use `xs.some(x => ...)` to test whether any element matches".into()
                    })
                ),
            );
        }
        self.expect_punct(")")?;
        self.built(self.last, span)?;
        Ok(Expr::Some(Box::new(e), span))
    }

    #[inline(never)]
    fn match_expression(&mut self, span: Span) -> R<Expr> {
        let subject = self.expr()?;
        let below = self.last;
        if self.at_punct(":") {
            return self.slate_indented_match_expr(subject, below, span);
        }
        self.expect_punct("{")?;
        self.skip_newlines();
        if self.at_ident("else") || self.is_enum_match_ahead() {
            return self.enum_match_expr(subject, below, span);
        }
        self.expect_word("case")?;
        self.case_word("some")?;
        self.expect_punct("(")?;
        let var = self.named_ident(span)?;
        self.expect_punct(")")?;
        self.expect_punct("=>")?;
        self.skip_newlines();
        let some = self.expr()?;
        let below = below.max(self.last);
        self.skip_newlines();
        self.expect_punct(",")?;
        self.skip_newlines();
        self.expect_word("case")?;
        self.case_word("none")?;
        self.expect_punct("=>")?;
        self.skip_newlines();
        let none = self.expr()?;
        self.built(below.max(self.last), span)?;
        self.skip_newlines();
        self.eat_punct(",");
        self.skip_newlines();
        self.expect_punct("}")?;
        Ok(Expr::Match {
            subject: Box::new(subject),
            var,
            some: Box::new(some),
            none: Box::new(none),
            span,
        })
    }

    #[inline(never)]
    fn call_expression(&mut self, name: String, span: Span) -> R<Expr> {
        let start = self.pos - 2;
        let args = self.call_args()?;
        if (crate::idioms::is_method(&name) || name == "length") && !args.is_empty() {
            let message = crate::idioms::method_form(&name, &args);
            let edits = self.method_edits(start, &name, args.len());
            self.free.push((
                name.clone(),
                SyntaxError {
                    id: "syntax-method-form",
                    message,
                    span,
                },
                edits,
                self.in_block,
            ));
        }
        self.built(self.last, span)?;
        Ok(Expr::Call(name, args, span))
    }

    /// Whether an arrow function starts here: `x =>`, `() =>`, `(x) =>` or
    /// `(x, i) =>` (LLP 1017.003 D1).
    pub(super) fn arrow_ahead(&self) -> bool {
        let at = |k: usize| &self.tokens[(self.pos + k).min(self.tokens.len() - 1)].kind;
        let name = |k: usize| matches!(at(k), TokenKind::Ident(_));
        let punct = |k: usize, p: &str| matches!(at(k), TokenKind::Punct(q) if *q == p);
        if name(0) {
            return punct(1, "=>");
        }
        if !punct(0, "(") {
            return false;
        }
        let mut k = 1;
        if name(k) {
            k += 1;
            while punct(k, ",") && name(k + 1) {
                k += 2;
            }
        }
        punct(k, ")") && punct(k + 1, "=>")
    }

    pub(super) fn arrow_params(&mut self) -> R<Vec<(String, Span)>> {
        let mut params = Vec::new();
        if self.eat_punct("(") {
            while !self.at_punct(")") {
                params.push(self.ident()?);
                if !self.eat_punct(",") {
                    break;
                }
            }
            self.expect_punct(")")?;
        } else {
            params.push(self.ident()?);
        }
        self.expect_punct("=>")?;
        Ok(params)
    }

    /// An arrow function: its parameters, `=>`, and one expression.
    pub(super) fn arrow(&mut self) -> R<Expr> {
        let start = self.pos;
        let span = self.peek().span;
        let params = self
            .arrow_params()?
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        let body = self.expr()?;
        // `x => text x.name`: a view node where a value goes.
        if matches!(body, Expr::Ident(..)) && !self.at_punct(",") && !self.at_punct(")") {
            return Err(SyntaxError {
                id: "syntax-callback-view",
                message: "a callback returns one value, not a view node: repeat children with `for x in xs key=x.id` under their parent".into(),
                span: body.span(),
            });
        }
        self.built(self.last, span)?;
        let mut expr = Expr::Arrow {
            params,
            body: Box::new(body),
            span,
        };
        self.record_expression(start, &mut expr);
        Ok(expr)
    }

    pub(super) fn template(&mut self, raw: &str, span: Span) -> R<Expr> {
        let (mut parts, mut deepest) = (Vec::new(), 0);
        let mut text = String::new();
        let mut pos = 0;
        // Text decodes the escapes a `"…"` string does; `\${` is literal text.
        while let Some(c) = raw[pos..].chars().next() {
            if c == '\\' {
                let (decoded, len) = escape(&raw[pos + 1..]).map_err(|message| SyntaxError {
                    id: "syntax-bad-escape",
                    message,
                    span: Span {
                        source_id: span.source_id,
                        ..Span::point(span.line, span.col + 1 + pos as u32)
                    },
                })?;
                text.push(decoded);
                pos += 1 + len;
                continue;
            }
            if !raw[pos..].starts_with("${") {
                text.push(c);
                pos += c.len_utf8();
                continue;
            }
            let after = &raw[pos + 2..];
            let end = template_expr_end(after).ok_or(SyntaxError {
                id: "syntax-unterminated-template-expr",
                message: "`${` never closes`}`".into(),
                span,
            })?;
            if !text.is_empty() {
                parts.push(TemplatePart::Text(std::mem::take(&mut text)));
            }
            let inner = &after[..end];
            // Leading spaces in an expression fragment are not file indentation.
            let leading = inner.len() - inner.trim_start_matches(' ').len();
            let inner = &inner[leading..];
            // `raw` starts after the backtick. Keep byte offsets through Unicode
            // prefixes, repeated interpolations, and recursively nested templates.
            let col = span.col + 1 + (raw.len() - after.len() + leading) as u32;
            let mut tokens = Lexer::tokenize_at(
                inner,
                Span {
                    source_id: span.source_id,
                    ..Span::point(span.line, col)
                },
            )?;
            // A template fragment ends at its closing brace, not the next file
            // line. In particular, `${}` must report that brace's position.
            tokens.last_mut().unwrap().span = Span {
                source_id: span.source_id,
                ..Span::point(span.line, col + inner.len() as u32)
            };
            let mut sub = Parser {
                depth: self.depth,
                view_depth: self.view_depth,
                in_block: self.in_block,
                ..Parser::new(tokens)
            };
            let mark = self.expression_ranges.len();
            std::mem::swap(&mut self.expression_ranges, &mut sub.expression_ranges);
            let result = sub.expr();
            std::mem::swap(&mut self.expression_ranges, &mut sub.expression_ranges);
            if result.is_err() {
                self.expression_ranges.truncate(mark);
            }
            let e = result?;
            self.free.append(&mut sub.free);
            self.retired.append(&mut sub.retired);
            self.edits.append(&mut sub.edits);
            self.methods.append(&mut sub.methods);
            deepest = deepest.max(sub.last);
            if !matches!(sub.peek_kind(), TokenKind::Newline | TokenKind::Eof) {
                self.expression_ranges.truncate(mark);
                return sub.err("syntax-template-expr", "unexpected token in `${…}`");
            }
            #[cfg(test)]
            {
                self.expression_work += sub.expression_work;
            }
            self.names
                .extend(sub.names)
                .expect("interpolations declare no source units");
            parts.push(TemplatePart::Expr(e));
            pos += 2 + end + 1;
        }
        if !text.is_empty() {
            parts.push(TemplatePart::Text(text));
        }
        self.built(deepest, span)?;
        Ok(Expr::Template(parts, span))
    }
}

#[cold]
#[inline(never)]
fn expected_expression(kind: &TokenKind, span: Span) -> SyntaxError {
    // `press={() => add()}`: a JSX handler.
    let hint = if matches!(kind, TokenKind::Punct("{")) {
        "; Contract has no `{…}`: a handler names an action (`press=add`, `press=add(item)`) and a value is written directly (`width=10`)"
    } else {
        ""
    };
    SyntaxError {
        id: "syntax-expected-expression",
        message: format!("expected an expression, found {}{hint}", describe(kind)),
        span,
    }
}

#[cfg(test)]
mod extent_work {
    use super::*;

    fn within_limit(count: usize, work: usize) -> bool {
        work <= 4 * count + 1
    }

    fn merge_accumulated_ranges(
        names: &NameSpans,
        parts: &[TemplatePart],
        mut work: usize,
    ) -> usize {
        let mut retained = std::collections::BTreeMap::new();
        for part in parts {
            let TemplatePart::Expr(expr) = part else {
                panic!("expected an interpolation");
            };
            let (first, last) = names.expression(expr).unwrap();
            let mut incoming = std::collections::BTreeMap::from([(first, last)]);
            if !retained.is_empty() {
                work += retained.len() + incoming.len();
            }
            retained.append(&mut incoming);
        }
        work
    }

    #[test]
    fn interpolation_extent_work_is_proportional_to_input() {
        let mut over = Vec::new();
        for count in [10, 100, 1_000] {
            let input = format!("fn f() -> string = `{}`\n", "${(0)}".repeat(count));
            let started = std::time::Instant::now();
            let tokens = Lexer::tokenize(&input, 1).unwrap();
            let mut parser = Parser::for_file(tokens, &input);
            let file = parser.file().unwrap();
            let Expr::Template(parts, _) = &file.fns[0].body else {
                panic!("expected a template");
            };
            assert_eq!(parts.len(), count);
            let work = parser.expression_work;
            eprintln!(
                "{count} interpolations, {work} extent operations, {:?}",
                started.elapsed()
            );
            if !within_limit(count, work) {
                over.push((count, work));
            }
            let excess = merge_accumulated_ranges(&file.names, parts, work);
            assert!(
                !within_limit(count, excess),
                "the old merge must exceed the work bound"
            );
            eprintln!("retained merge of {excess} operations refused");
        }
        assert!(over.is_empty(), "extent work exceeds 4N + 1 at {over:?}");
    }
}
