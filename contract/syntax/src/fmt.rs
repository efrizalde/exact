//! Source-preserving formatting. @ref LLP 1035.005 D1.
//!
//! The parser identifies safe attribute/argument breaks. The lexer's exact
//! ranges preserve literal spelling and comments;
//! no second literal scanner or expression printer is involved. Existing
//! physical breaks remain, including comments and blank groups at file edges.

use crate::{
    cst::{CstChild, CstNode, SyntaxKind},
    parser::parse_tokens,
    spans::VisitSpans,
    Attr, File, Lexer, Node, Span, SyntaxError, Token, TokenKind, TypeExpr,
};
use std::collections::{BTreeMap, BTreeSet};

/// The preferred width; indivisible literals and comments may exceed it.
pub const WIDTH: usize = 100;

/// Format valid Contract source without changing literal spelling or order.
/// Formatting is explicit: no compiler or development loop calls this.
pub fn format(src: &str) -> Result<String, SyntaxError> {
    format_checked(src, |_| Ok(()))
}

/// Format and rewrite Contract source into canonical Contract Slate v1 syntax
/// (`type Name = { ... }`, `enum Name = ...`, `fn f(...) -> T`, trailing `:` blocks,
/// `elif`, `T?`, `&&`/`||`/`!`, `source ... -> T`), verified fail-closed by [`semantic_eq`]
/// (`LLP 1248` D1–D3).
pub fn format_canonical(src: &str) -> Result<String, SyntaxError> {
    crate::fmt_slate::format_slate(src)
}

/// Format only after the caller accepts the parsed source.
pub fn format_checked<E: From<SyntaxError>>(
    src: &str,
    check: impl FnOnce(&File) -> Result<(), E>,
) -> Result<String, E> {
    format_checked_in(src, check, true)
}

/// Format a file whose imports are validated by `check`. The callback
/// checks the input and the output with their module scope, while the
/// formatter also compares the file's own AST across the rewrite.
pub fn format_scoped<E: From<SyntaxError>>(
    src: &str,
    canonical: bool,
    mut check: impl FnMut(&str) -> Result<(), E>,
) -> Result<String, E> {
    check(src)?;
    let out = if canonical {
        crate::fmt_slate::format_slate_in(src, false)?
    } else {
        format_checked_in::<SyntaxError>(src, |_| Ok(()), false)?
    };
    check(&out)?;
    Ok(out)
}

pub(crate) fn format_checked_in<E: From<SyntaxError>>(
    src: &str,
    check: impl FnOnce(&File) -> Result<(), E>,
    normalize: bool,
) -> Result<String, E> {
    let (tokens, raw, errors) = Lexer::tokenize_with_raw(src, Span::point(1, 1));
    if let Some(err) = errors.into_iter().next() {
        return Err(SyntaxError::from(err).into());
    }
    let (file, tokens, events) = parse_tokens(src, tokens, normalize, true)?;
    check(&file)?;
    let cst = crate::cst_build::build_cst(src, &raw, events);
    let lines: Vec<&str> = src.lines().collect();
    let mut layout = Layout::new(&tokens, &lines, &cst);
    layout.file(&file);
    let out = layout.render();
    if out == src {
        return Ok(out);
    }
    // Spacing must never turn subtraction into a hyphenated name, join
    // punctuation, or alter a literal. Reparse the newly introduced breaks.
    let after = Lexer::tokenize(&out, 1).map_err(SyntaxError::from)?;
    let after_lines: Vec<&str> = out.lines().collect();
    let original = tokens
        .iter()
        .filter(|t| ordinary(t))
        .map(|t| text(t, &lines));
    let formatted = after
        .iter()
        .filter(|t| ordinary(t))
        .map(|t| text(t, &after_lines));
    if !original.eq(formatted) {
        return Err(SyntaxError {
            id: "fmt-token-change",
            message: "formatting would change a source token; source was not written".into(),
            span: Span::point(1, 1),
        }
        .into());
    }
    // Nor may a break change what a line means: a moved line that does not
    // begin `name=` would become a child. The tree, spans
    // aside, must be the one that was read.
    let (formatted_file, _, _) = parse_tokens(&out, after, normalize, false)?;
    if !semantic_eq(file, formatted_file) {
        return Err(SyntaxError {
            id: "fmt-tree-change",
            message: "formatting would change the parsed program; source was not written".into(),
            span: Span::point(1, 1),
        }
        .into());
    }
    Ok(out)
}

/// Compare two parsed [`File`]s for semantic AST equality, ignoring purely positional
/// span maps (`extents`, `names`, `sources`, `expressions`) and empty `VNextSyntax` bags
/// (`LLP 1223.000` D5).
pub fn semantic_eq(a: File, b: File) -> bool {
    erase_spans(a) == erase_spans(b)
}

fn erase_spans(mut file: File) -> File {
    file.names.extents.clear();
    file.names.names.clear();
    file.names.sources.clear();
    file.names.expressions = Default::default();
    if file
        .names
        .vnext()
        .is_some_and(|v| *v == crate::ast::vnext::VNextSyntax::default())
    {
        file.names.clear_vnext();
    }
    file.visit_spans(&mut |span| *span = Span::default());
    file
}

#[derive(Default)]
struct CstHints {
    ternary_colons: BTreeSet<Span>,
    optional_qs: BTreeSet<Span>,
    paren_args_opens: BTreeSet<Span>,
    attrs: BTreeSet<Span>,
}

fn collect_cst_hints(cst: &CstNode) -> CstHints {
    let mut hints = CstHints::default();
    fn span(t: &crate::cst::CstToken) -> Span {
        Span::at(t.line, t.col, t.col + (t.end - t.start) as u32, 0)
    }
    fn walk(node: &CstNode, hints: &mut CstHints) {
        match node.kind {
            SyntaxKind::TernaryExpr => {
                // Find the direct `:` token at this ternary's own nesting level.
                for child in &node.children {
                    if let CstChild::Token(t) = child {
                        if t.kind == SyntaxKind::Punct && t.text == ":" {
                            hints.ternary_colons.insert(span(t));
                        }
                    }
                }
            }
            SyntaxKind::OptionalType => {
                if let Some(CstChild::Token(t)) = node.children.iter().rev().find(|c| {
                    matches!(c, CstChild::Token(t) if t.kind == SyntaxKind::Punct && t.text == "?")
                }) {
                    hints.optional_qs.insert(span(t));
                }
            }
            SyntaxKind::ParenArgs => {
                if let Some(CstChild::Token(t)) = node.children.first() {
                    if t.kind == SyntaxKind::Punct && t.text == "(" {
                        hints.paren_args_opens.insert(span(t));
                    }
                }
            }
            SyntaxKind::Attr | SyntaxKind::StyleRow => {
                // Record the identifier immediately preceding `=` inside an attr or style row.
                let mut prev_ident: Option<Span> = None;
                for child in &node.children {
                    if let CstChild::Token(t) = child {
                        match t.kind {
                            SyntaxKind::Ident => {
                                prev_ident = Some(span(t));
                            }
                            SyntaxKind::Punct if t.text == "=" => {
                                if let Some(sp) = prev_ident.take() {
                                    hints.attrs.insert(sp);
                                }
                                break;
                            }
                            SyntaxKind::Whitespace | SyntaxKind::Punct if t.text == "." => {}
                            SyntaxKind::Whitespace => {}
                            _ => break,
                        }
                    }
                }
            }
            _ => {}
        }
        for child in &node.children {
            if let CstChild::Node(n) = child {
                walk(n, hints);
            }
        }
    }
    walk(cst, &mut hints);
    hints
}

/// Prefix `-` / `!` operators read from the token stream (ternary `:`s come from the
/// grammar-aware CST so `T?`, `??`, `?.`, and `?` holes never collide with ternaries).
fn prefix_operators(tokens: &[Token]) -> BTreeSet<Span> {
    let mut prefixes = BTreeSet::new();
    let mut previous: Option<&Token> = None;
    for t in tokens.iter().filter(|t| ordinary(t)) {
        match &t.kind {
            TokenKind::Punct("!") => {
                prefixes.insert(t.span);
            }
            TokenKind::Punct("-") => {
                let operand_ends = previous.is_some_and(|p| match &p.kind {
                    TokenKind::Number(_)
                    | TokenKind::Unit(..)
                    | TokenKind::Str(_)
                    | TokenKind::Template(_) => true,
                    TokenKind::Punct(p) => matches!(*p, ")" | "]" | "}"),
                    TokenKind::Ident(w) => !matches!(
                        w.as_str(),
                        "and"
                            | "or"
                            | "not"
                            | "in"
                            | "when"
                            | "if"
                            | "for"
                            | "match"
                            | "with"
                            | "return"
                            | "expect"
                            | "where"
                    ),
                    _ => false,
                });
                if !operand_ends {
                    prefixes.insert(t.span);
                }
            }
            _ => {}
        }
        previous = Some(t);
    }
    prefixes
}

fn ordinary(t: &Token) -> bool {
    !matches!(
        t.kind,
        TokenKind::Indent | TokenKind::Dedent | TokenKind::Newline | TokenKind::Eof
    )
}

fn text<'a>(t: &Token, lines: &[&'a str]) -> &'a str {
    &lines[t.span.line as usize - 1][t.span.col as usize - 1..t.span.end_col as usize - 1]
}

fn line_content(line: usize, raw: &str) -> &str {
    if line == 0 {
        raw.strip_prefix('\u{feff}').unwrap_or(raw)
    } else {
        raw
    }
}

struct Layout<'a> {
    tokens: &'a [Token],
    lines: &'a [&'a str],
    by_line: Vec<Vec<usize>>,
    indents: Vec<usize>,
    levels: Vec<usize>,
    attributes: BTreeSet<Span>,
    type_angles: BTreeSet<Span>,
    /// A token that stays against the one before it: a keyframe selector's
    /// `%` (`50%`), a test's viewport height (`1200x800`).
    attached: BTreeSet<Span>,
    /// A conditional's `:`, spaced as its `?` is: `a ? b : c`.
    ternary_colons: BTreeSet<Span>,
    /// A head that keeps a space before an opening parenthesis, as in
    /// `text (n > 0 ? a : b)` and `order (id)`.
    space_before_paren: BTreeSet<Span>,
    /// A prefix `-` or `!`, which stays against its operand: `-0.4`, `!done`.
    prefixes: BTreeSet<Span>,
    /// Opening `(` spans that belong to touching `tag(...)` `ParenArgs` nodes.
    paren_args_opens: BTreeSet<Span>,
    breaks: BTreeMap<Span, usize>,
}

impl<'a> Layout<'a> {
    fn new(tokens: &'a [Token], lines: &'a [&'a str], cst: &CstNode) -> Self {
        let mut by_line = vec![Vec::new(); lines.len()];
        let mut indents = vec![0; lines.len()];
        let mut levels = vec![0; lines.len()];
        let mut depth: usize = 0;
        let mut brackets: usize = 0;
        let mut widths: BTreeMap<usize, Vec<(usize, usize)>> = BTreeMap::new();
        let hints = collect_cst_hints(cst);
        let prefixes = prefix_operators(tokens);
        let ternary_colons = hints.ternary_colons;
        let mut attached = hints.optional_qs;
        let paren_args_opens = hints.paren_args_opens;
        let attributes = hints.attrs;
        // Keep touching `100%` attached (never splitting into `100 %`, while `50 % 3` keeps spaces).
        for pair in tokens.windows(2) {
            if matches!(pair[0].kind, TokenKind::Number(_))
                && pair[1].kind == TokenKind::Punct("%")
                && pair[0].span.line == pair[1].span.line
                && pair[0].span.end_col == pair[1].span.col
            {
                attached.insert(pair[1].span);
            }
        }
        // Keep `parseId<Note, string>(...)` angles and `(` tight (never `parseId < Note, string > (`).
        for (i, tok) in tokens.iter().enumerate() {
            if matches!(&tok.kind, TokenKind::Ident(w) if w == "parseId")
                && tokens
                    .get(i + 1)
                    .is_some_and(|n| n.kind == TokenKind::Punct("<"))
            {
                let open = tokens[i + 1].span;
                attached.insert(open);
                if let Some(close_rel) = tokens[i + 2..]
                    .iter()
                    .position(|t| t.kind == TokenKind::Punct(">"))
                {
                    let close_idx = i + 2 + close_rel;
                    attached.insert(tokens[close_idx].span);
                    if let Some(after_open) = tokens.get(i + 2) {
                        attached.insert(after_open.span);
                    }
                    if let Some(paren) = tokens.get(close_idx + 1) {
                        if paren.kind == TokenKind::Punct("(") {
                            attached.insert(paren.span);
                        }
                    }
                }
            }
        }
        for (i, t) in tokens.iter().enumerate() {
            match &t.kind {
                TokenKind::Indent => depth += 1,
                TokenKind::Dedent => depth = depth.saturating_sub(1),
                _ if ordinary(t) => {
                    let line = t.span.line as usize - 1;
                    let closing = matches!(t.kind, TokenKind::Punct(")" | "]" | "}"));
                    if by_line[line].is_empty() {
                        let leading_closes = tokens[i..]
                            .iter()
                            .take_while(|next| {
                                next.span.line == t.span.line
                                    && matches!(next.kind, TokenKind::Punct(")" | "]" | "}"))
                            })
                            .count();
                        levels[line] = depth;
                        indents[line] = depth + brackets.saturating_sub(leading_closes);
                        let content = line_content(line, lines[line]);
                        let width = content.len() - content.trim_start().len();
                        widths.entry(width).or_default().push((line, indents[line]));
                    }
                    by_line[line].push(i);
                    if matches!(t.kind, TokenKind::Punct("(" | "[" | "{")) {
                        brackets += 1;
                    } else if closing {
                        brackets = brackets.saturating_sub(1);
                    }
                }
                _ => {}
            }
        }
        // Comments do not participate in indentation grammar. Keep them at
        // the level of the nearest code line with their original indentation.
        for (line, raw) in lines.iter().enumerate() {
            let content = line_content(line, raw);
            if by_line[line].is_empty() && !content.trim().is_empty() {
                let width = content.len() - content.trim_start().len();
                indents[line] = width / 2;
                if let Some(nearby) = widths.get(&width) {
                    let at = nearby.partition_point(|(l, _)| *l < line);
                    let candidates =
                        nearby[at.saturating_sub(1)..(at + 1).min(nearby.len())].iter();
                    if let Some((_, indent)) = candidates.min_by_key(|(l, _)| l.abs_diff(line)) {
                        indents[line] = *indent;
                    }
                }
            }
        }
        Self {
            tokens,
            lines,
            by_line,
            indents,
            levels,
            attributes,
            type_angles: BTreeSet::new(),
            attached,
            ternary_colons,
            space_before_paren: BTreeSet::new(),
            prefixes,
            paren_args_opens,
            breaks: BTreeMap::new(),
        }
    }

    // Ordinary tokens are already grouped in source order for rendering.
    fn position(&self, span: Span) -> Option<usize> {
        let line = self.by_line.get(span.line.checked_sub(1)? as usize)?;
        line.binary_search_by_key(&span.col, |&i| self.tokens[i].span.col)
            .ok()
            .map(|at| line[at])
    }

    // A platform attribute spans three tokens. The first owns the line
    // break and the last owns the spacing next to the equals sign.
    fn attribute_end(&self, span: Span) -> Option<usize> {
        let first = self.position(span)?;
        let mut end = first;
        while self.tokens[end].span.end_col < span.end_col {
            end += 1;
            if self.tokens.get(end)?.span.line != span.line {
                return None;
            }
        }
        Some(end)
    }

    fn mark_attributes(&mut self, attrs: &[Attr]) {
        for attr in attrs {
            if let Some(end) = self.attribute_end(attr.span) {
                self.attributes.insert(self.tokens[end].span);
            }
        }
    }

    fn file(&mut self, file: &File) {
        self.space_before_paren.extend(
            file.collections()
                .iter()
                .flat_map(|decl| [decl.order_span, decl.key_kw_span]),
        );
        // A named argument's `=` stays against its name, as an attribute's
        // does: `Fields(base, title=value)`, `empty(field=value)`. Only a
        // call's arguments put a name and `=` after `(` or `,`.
        // A platform's word on a module call is a dotted name, `apple.word=`.
        let ordinary: Vec<&Token> = self.tokens.iter().filter(|t| ordinary(t)).collect();
        for (i, t) in ordinary.iter().enumerate() {
            if !matches!(t.kind, TokenKind::Punct("(" | ",")) {
                continue;
            }
            let mut at = i + 1;
            while matches!(ordinary.get(at).map(|t| &t.kind), Some(TokenKind::Ident(_)))
                && ordinary.get(at + 1).map(|t| &t.kind) == Some(&TokenKind::Punct("."))
            {
                at += 2;
            }
            if matches!(ordinary.get(at).map(|t| &t.kind), Some(TokenKind::Ident(_)))
                && ordinary.get(at + 1).map(|t| &t.kind) == Some(&TokenKind::Punct("="))
            {
                self.attributes.insert(ordinary[at].span);
            }
        }
        if let Some(routes) = &file.routes {
            self.attributes.extend(routes.fields.iter().map(|a| a.span));
            for route in &routes.rows {
                self.attributes.extend(route.fields.iter().map(|a| a.span));
                // Route query params `?edit: bool = false` are not ternary expressions
                // (`LLP 1212.002` D1): keep `?` attached to its param name and remove the
                // param's type `:` from `ternary_colons`.
                for qp in &route.query_params {
                    if let Some(pos) = self.position(qp.span) {
                        if let Some(prev) = self.tokens[..pos].iter().rfind(|t| self::ordinary(t)) {
                            if prev.kind == TokenKind::Punct("?") && prev.span.line == qp.span.line
                            {
                                self.attached.insert(qp.span);
                            }
                        }
                        if let Some(next) =
                            self.tokens[pos + 1..].iter().find(|t| self::ordinary(t))
                        {
                            if next.kind == TokenKind::Punct(":") && next.span.line == qp.span.line
                            {
                                self.ternary_colons.remove(&next.span);
                            }
                        }
                    }
                }
                // Break-only wrapping of long single-line route headers (> WIDTH):
                // break trailing `field=value` attributes on the route header line onto
                // indented continuation lines without reordering any tokens (`LLP 1212.002` D1).
                let header_line = route.span.line;
                let header_fields: Vec<&Attr> = route
                    .fields
                    .iter()
                    .filter(|f| f.span.line == header_line)
                    .collect();
                if !header_fields.is_empty() {
                    let line_idx = header_line as usize - 1;
                    let indent = self.indents[line_idx];
                    let mut one = String::new();
                    let mut previous = None;
                    for &i in &self.by_line[line_idx] {
                        let t = &self.tokens[i];
                        self.append(&mut one, previous, t);
                        previous = Some(t);
                    }
                    if indent * 2 + one.chars().count() > WIDTH {
                        for field in header_fields {
                            self.breaks.insert(field.span, indent + 1);
                        }
                    }
                }
            }
        }
        for field in file.shapes.iter().flat_map(|s| &s.fields) {
            self.ty(&field.ty);
        }
        for field in file
            .enums
            .iter()
            .flat_map(|e| &e.variants)
            .flat_map(|v| &v.fields)
        {
            self.ty(&field.ty);
        }
        for function in &file.fns {
            self.ty(&function.ret);
            for ty in function.params.iter().filter_map(|p| p.ty.as_ref()) {
                self.ty(ty);
            }
        }
        for source in &file.sources {
            self.ty(&source.shape);
            for ty in source.params.iter().filter_map(|p| p.ty.as_ref()) {
                self.ty(ty);
            }
        }
        for data in file.data_decls() {
            self.ty(&data.ty);
        }
        for style in file
            .styles
            .iter()
            .chain(&file.decorations)
            .chain(&file.atoms)
        {
            self.attributes.extend(style.attrs.iter().map(|a| a.span));
        }
        if let Some(theme) = &file.theme {
            self.attributes.extend(theme.entries.iter().map(|a| a.span));
        }
        for rule in &file.keyframes {
            for frame in &rule.frames {
                self.attributes.extend(frame.attrs.iter().map(|a| a.span));
                // A selector's `%` stays against its number: `50%`.
                let Some(start) = self.position(frame.span) else {
                    continue;
                };
                let first = frame.attrs.first().map(|a| a.span);
                let selector = self.tokens[start..].iter().take_while(|t| {
                    !matches!(t.kind, TokenKind::Newline | TokenKind::Eof) && Some(t.span) != first
                });
                self.attached.extend(
                    selector
                        .filter(|t| t.kind == TokenKind::Punct("%"))
                        .map(|t| t.span),
                );
            }
        }
        // A test step's numbers are signed literals, not arithmetic:
        // `drag 10 -4`, and `size 1200x800` is one word.
        for step in file
            .launch
            .iter()
            .chain(file.tests.iter().flat_map(|t| &t.steps).flat_map(|s| {
                let inner: &[crate::Step] = match s {
                    crate::Step::Perf { steps, .. } => steps,
                    _ => &[],
                };
                std::iter::once(s).chain(inner)
            }))
        {
            let Some(start) = self.position(step.span()) else {
                continue;
            };
            if matches!(step, crate::Step::Clock { .. }) {
                if let Some(sign) = self
                    .tokens
                    .get(start + 1)
                    .filter(|t| t.kind == TokenKind::Punct("+"))
                {
                    self.prefixes.insert(sign.span);
                }
            }
            let line = self.tokens[start..]
                .iter()
                .take_while(|t| !matches!(t.kind, TokenKind::Newline | TokenKind::Eof));
            for (t, next) in line.clone().zip(line.skip(1)) {
                if t.kind == TokenKind::Punct("-") {
                    self.prefixes.insert(t.span);
                }
                if matches!(step, crate::Step::Size { .. } | crate::Step::Resize { .. })
                    && matches!(t.kind, TokenKind::Number(_))
                {
                    self.attached.insert(next.span);
                }
                // The MIDI parser joins touching tokens into one hex byte (`3c`).
                if matches!(
                    step,
                    crate::Step::Midi {
                        step: crate::MidiStep::Tap { .. } | crate::MidiStep::Expect { .. },
                        ..
                    }
                ) && t.span.line == next.span.line
                    && t.span.end_col == next.span.col
                    && matches!(t.kind, TokenKind::Number(_) | TokenKind::Ident(_))
                    && matches!(next.kind, TokenKind::Number(_) | TokenKind::Ident(_))
                {
                    self.attached.insert(next.span);
                }
            }
        }
        for component in file.components.iter().chain(&file.members) {
            // A part's name, lifted from its node by the parser, keeps its
            // `=` tight as any attribute's (LLP 1139 D2).
            self.attributes
                .extend(component.anatomy.marks.iter().map(|m| m.span));
            for ty in component
                .props
                .iter()
                .chain(&component.injects)
                .chain(component.actions.iter().flat_map(|a| &a.params))
                .filter_map(|p| p.ty.as_ref())
            {
                self.ty(ty);
            }
            for state in &component.states {
                if let crate::Expr::Typed(_, ty, _) = &state.expr {
                    self.ty(ty);
                }
            }
            for resource in &component.resources {
                self.ty(&resource.shape);
                if let Some(each) = &resource.each {
                    self.keys(each.span);
                }
            }
            for mutation in &component.mutations {
                self.ty(&mutation.shape);
            }
            for span in component
                .tasks
                .iter()
                .map(|t| t.span)
                .chain(component.sequences.iter().map(|s| s.span))
            {
                self.keys(span);
            }
            self.nodes(&component.view);
        }
    }

    fn keys(&mut self, span: Span) {
        let Some(start) = self.position(span) else {
            return;
        };
        // A header can also contain named `key=` arguments; all stay tight.
        // Stop at its logical newline so a body's `key = value` stays an assignment.
        self.attributes.extend(
            self.tokens[start..]
                .windows(2)
                .take_while(|pair| !matches!(pair[0].kind, TokenKind::Newline | TokenKind::Eof))
                .filter(|pair| {
                    matches!(&pair[0].kind, TokenKind::Ident(name) if name == "key")
                        && pair[1].kind == TokenKind::Punct("=")
                })
                .map(|pair| pair[0].span),
        );
    }

    fn ty(&mut self, ty: &TypeExpr) -> usize {
        let Some(start) = self.position(ty.span()) else {
            return 0;
        };
        match ty {
            TypeExpr::Named(..) => start + 1,
            TypeExpr::Enum(..) | TypeExpr::Id(..) => {
                if let Some(open) = self.tokens.get(start + 1) {
                    self.type_angles.insert(open.span);
                }
                let Some(end) = (start + 2..self.tokens.len())
                    .find(|&i| self.tokens[i].kind == TokenKind::Punct(">"))
                else {
                    return start + 1;
                };
                self.type_angles.insert(self.tokens[end].span);
                end + 1
            }
            TypeExpr::List(inner, _) | TypeExpr::BoundedList(inner, _, _) => {
                let end = self.ty(inner);
                if let Some(tok) = self.tokens.get(end) {
                    self.type_angles.insert(tok.span);
                }
                end + if matches!(ty, TypeExpr::List(..)) {
                    2
                } else {
                    3
                }
            }
            TypeExpr::Option(inner, _) => {
                let end = self.ty(inner);
                if matches!(&self.tokens[start].kind, TokenKind::Ident(w) if w == "option") {
                    if let Some(tok) = self.tokens.get(start + 1) {
                        self.type_angles.insert(tok.span);
                    }
                    if let Some(tok) = self.tokens.get(end) {
                        self.type_angles.insert(tok.span);
                    }
                } else if let Some(tok) = self.tokens.get(end) {
                    if tok.kind == TokenKind::Punct("?") {
                        self.attached.insert(tok.span);
                    }
                }
                end + 1
            }
            TypeExpr::Action(params, _) => {
                let mut end = start + 1;
                if let Some(params) = params {
                    if matches!(
                        self.tokens.get(end).map(|t| &t.kind),
                        Some(TokenKind::Punct("("))
                    ) {
                        end += 1;
                        for p in params {
                            end = self.ty(p);
                            if matches!(
                                self.tokens.get(end).map(|t| &t.kind),
                                Some(TokenKind::Punct(","))
                            ) {
                                end += 1;
                            }
                        }
                        if matches!(
                            self.tokens.get(end).map(|t| &t.kind),
                            Some(TokenKind::Punct(")"))
                        ) {
                            end += 1;
                        }
                    }
                }
                end
            }
            TypeExpr::Infer(_) => start + 1,
        }
    }

    fn nodes(&mut self, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Element {
                    tag,
                    positional,
                    attrs,
                    children,
                    span,
                    ..
                } => {
                    // The button's normalized text child has its parent's
                    // span, but no corresponding source tag of its own.
                    if let Some(i) = self.position(*span).filter(|&i| {
                        let authored = text(&self.tokens[i], self.lines);
                        authored == tag
                            || (tag == "text"
                                && matches!(authored, "h1" | "h2" | "h3" | "h4" | "h5" | "h6"))
                    }) {
                        let next_is_paren_args = self
                            .tokens
                            .get(i + 1)
                            .is_some_and(|next| self.paren_args_opens.contains(&next.span));
                        if !next_is_paren_args {
                            self.space_before_paren.insert(self.tokens[i].span);
                        }
                        let mut last_positional = positional.iter().map(|e| e.span()).max();
                        if tag == "button" {
                            if let Some(Node::Element {
                                positional,
                                span: child_span,
                                ..
                            }) = children.first()
                            {
                                if child_span == span {
                                    last_positional = positional.iter().map(|e| e.span()).max();
                                }
                            }
                        }
                        // A part's declarations (`::placeholder` and its
                        // block) and a state part's (`:disabled`) are not on
                        // the element's head.
                        // A continuation after such a block keeps its own
                        // line: the head ends at the block.
                        let block = attrs
                            .iter()
                            .filter(|a| a.name.starts_with(':'))
                            .map(|a| a.span.line)
                            .min();
                        let (parts, head): (Vec<Attr>, Vec<Attr>) = attrs
                            .iter()
                            .filter(|a| a.span != *span)
                            .cloned()
                            .partition(|a| {
                                a.name.starts_with(':') || block.is_some_and(|b| a.span.line >= b)
                            });
                        self.attributes.extend(parts.iter().map(|a| a.span));
                        if next_is_paren_args {
                            self.paren_header(*span, &head);
                        } else {
                            self.header(*span, &head, false, last_positional);
                        }
                    }
                    self.nodes(children);
                }
                Node::Use {
                    args,
                    children,
                    span,
                    ..
                } => {
                    self.header(*span, args, true, None);
                    self.nodes(children);
                }
                Node::Each { body, span, .. } => {
                    self.keys(*span);
                    self.nodes(body);
                }
                Node::When {
                    then, otherwise, ..
                } => {
                    self.nodes(then);
                    self.nodes(otherwise);
                }
                Node::Match { some, none, .. } => {
                    self.nodes(&some.1);
                    self.nodes(none);
                }
                Node::MatchArms { arms, .. } => {
                    for arm in arms {
                        self.nodes(&arm.body);
                    }
                }
                Node::Let { body, .. }
                | Node::WithStyle { body, .. }
                | Node::Section { body, .. } => {
                    self.nodes(body);
                }
                Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
            }
        }
    }

    /// Wrap Option B `tag(arg1, arg2, ...)` headers cleanly when their single-line form
    /// exceeds [`WIDTH`]: breaks after `(`, packs arguments greedily up to [`WIDTH`] at
    /// `indent + 1`, and aligns the closing `)` at `indent` so `) {` stays neat.
    fn paren_header(&mut self, span: Span, attrs: &[Attr]) {
        self.mark_attributes(attrs);
        let Some(start) = self.position(span) else {
            return;
        };
        let open_idx = start + 1;
        if self.tokens.get(open_idx).map(|t| &t.kind) != Some(&TokenKind::Punct("(")) {
            return;
        }
        let mut depth = 0usize;
        let mut close_idx = None;
        for (i, t) in self.tokens.iter().enumerate().skip(open_idx) {
            match t.kind {
                TokenKind::Punct("(") => depth += 1,
                TokenKind::Punct(")") => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        close_idx = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        let Some(close_idx) = close_idx else {
            return;
        };
        let indent = self.indents[span.line as usize - 1];
        // Measure the whole header up through `)` plus trailing ` {` if present on the same line.
        let mut measure_end = close_idx + 1;
        if let Some(after) = self
            .tokens
            .get(close_idx + 1..)
            .and_then(|s| s.iter().position(ordinary))
        {
            let next_tok = &self.tokens[close_idx + 1 + after];
            if matches!(next_tok.kind, TokenKind::Punct("{" | ":"))
                && next_tok.span.line == self.tokens[close_idx].span.line
            {
                measure_end = close_idx + 1 + after + 1;
            }
        }
        let mut one = String::new();
        let mut previous = None;
        for t in self.tokens[start..measure_end]
            .iter()
            .filter(|t| ordinary(t))
        {
            self.append(&mut one, previous, t);
            previous = Some(t);
        }
        if indent * 2 + one.chars().count() <= WIDTH {
            return;
        }
        // Split top-level comma-separated argument slices inside `(` .. `)`.
        let mut slices: Vec<(usize, usize)> = Vec::new();
        let mut d_paren = 0usize;
        let mut d_brack = 0usize;
        let mut d_brace = 0usize;
        let mut seg_start: Option<usize> = None;
        for i in open_idx + 1..close_idx {
            let t = &self.tokens[i];
            if !ordinary(t) {
                continue;
            }
            if seg_start.is_none() {
                seg_start = Some(i);
            }
            match t.kind {
                TokenKind::Punct("(") => d_paren += 1,
                TokenKind::Punct(")") => d_paren = d_paren.saturating_sub(1),
                TokenKind::Punct("[") => d_brack += 1,
                TokenKind::Punct("]") => d_brack = d_brack.saturating_sub(1),
                TokenKind::Punct("{") => d_brace += 1,
                TokenKind::Punct("}") => d_brace = d_brace.saturating_sub(1),
                TokenKind::Punct(",") if d_paren == 0 && d_brack == 0 && d_brace == 0 => {
                    if let Some(s) = seg_start.take() {
                        slices.push((s, i + 1));
                    }
                }
                _ => {}
            }
        }
        if let Some(s) = seg_start {
            slices.push((s, close_idx));
        }
        if slices.is_empty() {
            return;
        }
        // Always break after `(` onto `indent + 1`, then greedily pack subsequent arguments
        // up to `WIDTH`, respecting any existing physical newlines between arguments.
        let inner_indent = indent + 1;
        let mut cur_col = inner_indent * 2;
        let mut prev_line: Option<u32> = None;
        for (idx, &(s, e)) in slices.iter().enumerate() {
            let first_tok = &self.tokens[s];
            let last_tok = self.tokens[s..e]
                .iter()
                .rev()
                .find(|t| ordinary(t))
                .unwrap_or(first_tok);
            let mut seg = String::new();
            let mut prev = None;
            for t in self.tokens[s..e].iter().filter(|t| ordinary(t)) {
                self.append(&mut seg, prev, t);
                prev = Some(t);
            }
            let seg_width = seg.chars().count();
            if idx == 0 {
                self.breaks.insert(first_tok.span, inner_indent);
                cur_col = inner_indent * 2 + seg_width;
            } else if prev_line.is_some_and(|pl| first_tok.span.line > pl) {
                // Already starts a new physical line; keep its indentation at `inner_indent`.
                self.breaks.insert(first_tok.span, inner_indent);
                cur_col = inner_indent * 2 + seg_width;
            } else if cur_col + 1 + seg_width > WIDTH {
                self.breaks.insert(first_tok.span, inner_indent);
                cur_col = inner_indent * 2 + seg_width;
            } else {
                cur_col += 1 + seg_width;
            }
            prev_line = Some(last_tok.span.line);
        }
        self.breaks.insert(self.tokens[close_idx].span, indent);
    }

    fn header(
        &mut self,
        span: Span,
        attrs: &[Attr],
        component: bool,
        last_positional: Option<Span>,
    ) {
        self.mark_attributes(attrs);
        let Some(last) = attrs.last() else { return };
        let start = self.position(span).unwrap();
        let mut end = start;
        let mut brackets = 0usize;
        for (i, t) in self.tokens.iter().enumerate().skip(start) {
            if matches!(t.kind, TokenKind::Newline | TokenKind::Eof) {
                // Continued attributes can follow the block colon. Wrapping
                // the head would move that colon onto an attribute line.
                if !component
                    && self.tokens[start..i]
                        .iter()
                        .rev()
                        .find(|t| ordinary(t))
                        .is_some_and(|t| t.kind == TokenKind::Punct(":"))
                {
                    return;
                }
                if t.span.line >= last.span.line {
                    end = i;
                    break;
                }
            }
            if matches!(t.kind, TokenKind::Punct("(" | "[" | "{")) {
                brackets += 1;
            } else if matches!(t.kind, TokenKind::Punct(")" | "]" | "}")) {
                brackets = brackets.saturating_sub(1);
                if component && brackets == 0 {
                    end = i + 1;
                    break;
                }
            }
        }
        let indent = self.indents[span.line as usize - 1];
        let mut one = String::new();
        let mut previous = None;
        for t in self.tokens[start..end].iter().filter(|t| ordinary(t)) {
            self.append(&mut one, previous, t);
            previous = Some(t);
        }
        if indent * 2 + one.chars().count() > WIDTH {
            for (at, a) in attrs.iter().enumerate().skip(usize::from(!component)) {
                // Positional expressions are legal anywhere on the element's
                // head, but not on an attribute-only continuation. Keep that
                // prefix intact, including the normalized button label.
                if last_positional.is_some_and(|last| a.span < last) {
                    continue;
                }
                // A bare flag (`autofocus`) cannot begin a continued line:
                // one that does not begin `name=` is a child.
                // It stays on the line of the attribute before it.
                if !component
                    && self.attribute_end(a.span).is_some_and(|i| {
                        self.tokens.get(i + 1).map(|t| &t.kind) != Some(&TokenKind::Punct("="))
                    })
                {
                    continue;
                }
                let Some(start) = self.position(a.span) else {
                    continue;
                };
                self.breaks.insert(self.tokens[start].span, indent + 1);
                if !component {
                    // Moving an attribute off the element's head creates a
                    // structural continuation level. Its existing multiline
                    // expression (and comments inside it) moves with it.
                    let line = a.span.line as usize - 1;
                    let delta = (indent + 1).saturating_sub(self.levels[line]);
                    let until = attrs
                        .get(at + 1)
                        .map_or(end, |next| self.position(next.span).unwrap());
                    let last_line = self.tokens[..until]
                        .iter()
                        .rev()
                        .find(|t| ordinary(t))
                        .unwrap()
                        .span
                        .line as usize
                        - 1;
                    for following in line + 1..=last_line {
                        self.indents[following] += delta;
                    }
                }
            }
            if component {
                self.breaks.insert(self.tokens[end - 1].span, indent);
            }
        }
    }

    fn append(&self, out: &mut String, previous: Option<&Token>, token: &Token) {
        if let Some(previous) = previous {
            let a = text(previous, self.lines);
            let b = text(token, self.lines);
            let attr_equals = b == "=" && self.attributes.contains(&previous.span);
            let after_attr_equals = a == "="
                && self
                    .position(previous.span)
                    .and_then(|i| self.tokens[..i].iter().rfind(|t| ordinary(t)))
                    .is_some_and(|t| self.attributes.contains(&t.span));
            let after_at_media = a == "media"
                && self
                    .position(previous.span)
                    .and_then(|i| i.checked_sub(1))
                    .is_some_and(|i| self.tokens[i].kind == TokenKind::Punct("@"));
            // Keep `.` tight after a numeric path index (`tabs.0.stack`, `rows.1.0`): a number
            // after `.` is digits only (`lex_raw.rs`), so the next index stays its own.
            let indexed_dot = b == "."
                && matches!(previous.kind, TokenKind::Number(_))
                && self
                    .position(previous.span)
                    .and_then(|i| self.tokens[..i].iter().rfind(|t| ordinary(t)))
                    .is_some_and(|t| t.kind == TokenKind::Punct("."));
            let tight = attr_equals
                || after_attr_equals
                || self.type_angles.contains(&token.span)
                || self.attached.contains(&token.span)
                || (a == "<" && self.type_angles.contains(&previous.span))
                || matches!(b, ")" | "]" | "," | ";")
                || matches!(a, "(" | "[" | "::" | "@" | "?." | "..")
                || matches!(b, "?." | "..")
                || (a == "#" || b == "#")
                || (a == "&" && b == ":")
                || (self.prefixes.contains(&previous.span) && !(a == "-" && b == "-"))
                || a == "."
                || (b == "." && !matches!(previous.kind, TokenKind::Number(_)))
                || indexed_dot
                || (b == "("
                    && !after_at_media
                    && (self.paren_args_opens.contains(&token.span)
                        || (matches!(previous.kind, TokenKind::Ident(_))
                            && !self.space_before_paren.contains(&previous.span)
                            && !matches!(
                                a,
                                "when" | "if" | "elif" | "for" | "match" | "not" | "and" | "or"
                                    | "in" | "with" | "else" | "return"
                            ))))
                || (b == ":" && !self.ternary_colons.contains(&token.span))
                // A state part's name against its `:` at the start of its line (`:disabled`,
                // states.rs) or after `&` (`&:hover`).
                || (a == ":"
                    && !self.ternary_colons.contains(&previous.span)
                    && (self
                        .position(previous.span)
                        .and_then(|i| i.checked_sub(1))
                        .is_some_and(|i| self.tokens[i].kind == TokenKind::Punct("&"))
                        || self
                            .lines
                            .get(previous.span.line as usize - 1)
                            .is_some_and(|l| {
                                let content = line_content(previous.span.line as usize - 1, l);
                                l.len() - content.trim_start().len() + 1
                                    == previous.span.col as usize
                            })));
            if !tight {
                out.push(' ');
            }
        }
        out.push_str(text(token, self.lines));
    }

    fn render(&self) -> String {
        let mut out = String::new();
        for (line, raw) in self.lines.iter().enumerate() {
            let content = line_content(line, raw);
            if content.len() != raw.len() {
                out.push('\u{feff}');
            }
            if content.trim().is_empty() {
                out.push('\n');
                continue;
            }
            let mut printed = String::new();
            let mut previous = None;
            let mut indent = self.indents[line];
            for &i in &self.by_line[line] {
                let t = &self.tokens[i];
                if let Some(&level) = self.breaks.get(&t.span) {
                    if !printed.is_empty() {
                        out.push_str(&"  ".repeat(indent));
                        out.push_str(&printed);
                        out.push('\n');
                        printed.clear();
                    }
                    indent = level;
                    previous = None;
                }
                self.append(&mut printed, previous, t);
                previous = Some(t);
            }
            let suffix = if let Some(last) = previous {
                &raw[last.span.end_col as usize - 1..]
            } else {
                content
            };
            let comment = suffix.trim_start();
            if !comment.is_empty() {
                if !printed.is_empty() {
                    printed.push(' ');
                }
                printed.push_str(comment);
            }
            out.push_str(&"  ".repeat(indent));
            out.push_str(&printed);
            out.push('\n');
        }
        out
    }
}
