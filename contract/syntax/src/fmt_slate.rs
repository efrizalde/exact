//! Canonical Contract Slate v1 converter & formatter (`LLP 1248` D1–D3).
//!
//! Deterministically rewrites Contract source (Option A′ indented or Option B braced) into
//! canonical Contract Slate v1 syntax (`type Name = { ... }`, `enum Name = A | B`,
//! `fn f(x: T) -> R = ...`, trailing `:` on indented block headers, `elif`, `&&`/`||`/`!`,
//! `T?`, `source ... -> T`, `Pattern:` match arms) while preserving comments and blank lines,
//! gated fail-closed by [`crate::fmt::semantic_eq`] (`P11`, `P13`, `P17`).

mod origin;
pub(crate) use origin::{authored_errors, Boundaries};

use crate::fmt::{format_checked_in, semantic_eq};
use crate::lex_raw::{scan_raw, RawKind, RawToken};
use crate::lexer::template_expr_end;
use crate::{parse_source_partial_raw, Span, SyntaxError};

/// Rewrite valid Contract source into canonical Contract Slate v1 syntax and verify
/// semantic AST equivalence before returning (`P13`, `P17`, `LLP 1248` D3).
pub fn format_slate(src: &str) -> Result<String, SyntaxError> {
    format_slate_in(src, true)
}

pub(crate) fn format_slate_in(src: &str, normalize: bool) -> Result<String, SyntaxError> {
    let before = parse_source_partial_raw(src, 0).map_err(|mut p| p.errors.swap_remove(0))?;
    let canonical = crate::parser::shorten_optional_types(rewrite_legacy(src));
    let out = format_checked_in::<SyntaxError>(&canonical, |_| Ok(()), normalize)?;
    if out == src {
        return Ok(out);
    }
    let after = parse_source_partial_raw(&out, 0).map_err(|mut p| p.errors.swap_remove(0))?;
    if !semantic_eq(before, after) {
        return Err(SyntaxError {
            id: "fmt-slate-tree-change",
            message: "Slate formatting would change the parsed program; source was not written"
                .into(),
            span: Span::point(1, 1),
        });
    }
    Ok(out)
}

/// Rewrite legacy tokens and block headers before applying the parser's source edits.
pub(crate) fn rewrite_legacy(src: &str) -> String {
    let tokens = rewrite_tokens_slate(src, |_, _| {});
    rewrite_declarations_and_blocks_slate(&tokens, |_, _, _| {})
}

enum TokenContext {
    File,
    TemplateExpression,
}

/// Phase 1: token-level Slate canonicalizations preserving comments, strings, templates,
/// and exact whitespace:
/// - `as shape T` on `source` headers -> `-> T`
/// - `and` / `or` / `not` -> `&&` / `||` / `!` (including inside `${...}` template interpolations,
///   outside string/comment/property/test lines)
/// - `fn name(...): Ret` -> `fn name(...) -> Ret`
fn rewrite_tokens_slate(src: &str, mut boundary: impl FnMut(usize, usize)) -> String {
    let mut out = String::with_capacity(src.len());
    write_tokens(src, TokenContext::File, 0, &mut out, &mut boundary);
    out
}

fn write_tokens(
    src: &str,
    context: TokenContext,
    start: usize,
    out: &mut String,
    boundary: &mut impl FnMut(usize, usize),
) {
    let raw = scan_raw(src);
    let mut paren_depth = 0usize;
    let mut i = 0usize;

    while i < raw.len() {
        let rt = raw[i];
        boundary(out.len(), start + rt.start as usize);
        let text = rt.text(src);

        // A continuation inside a call can start with an operand named like a test step.
        match text {
            "(" => paren_depth += 1,
            ")" => paren_depth = paren_depth.saturating_sub(1),
            _ => {}
        }

        // `source ... as shape T` -> `source ... -> T`
        if matches!(context, TokenContext::File)
            && rt.kind == RawKind::Ident
            && text == "as"
            && is_source_header_line(&raw, i, src)
        {
            if let Some(shape_idx) = next_non_ws(&raw, i + 1) {
                if raw[shape_idx].kind == RawKind::Ident && raw[shape_idx].text(src) == "shape" {
                    out.push_str("->");
                    i = shape_idx + 1;
                    continue;
                }
            }
        }

        // `fn name(...): Ret` -> `fn name(...) -> Ret`
        if matches!(context, TokenContext::File)
            && rt.kind == RawKind::Punct
            && text == ":"
            && is_fn_return_colon(&raw, i, src)
        {
            out.push_str(" ->");
            i += 1;
            continue;
        }

        // `and` / `or` / `not` -> `&&` / `||` / `!`
        if rt.kind == RawKind::Ident && matches!(text, "and" | "or" | "not") {
            let prev_is_dot = prev_non_ws(&raw, i).is_some_and(|p| {
                raw[p].kind == RawKind::Punct && matches!(raw[p].text(src), "." | "?.")
            });
            let next_is_eq = next_non_ws(&raw, i + 1)
                .is_some_and(|n| raw[n].kind == RawKind::Punct && raw[n].text(src) == "=");
            let next_is_colon = next_non_ws(&raw, i + 1)
                .is_some_and(|n| raw[n].kind == RawKind::Punct && raw[n].text(src) == ":");
            let opaque_line = paren_depth == 0
                && matches!(context, TokenContext::File)
                && is_opaque_word_line(&raw, i, src);
            if !prev_is_dot && !next_is_eq && !next_is_colon && !opaque_line {
                match text {
                    "and" => {
                        out.push_str("&&");
                        i += 1;
                        continue;
                    }
                    "or" => {
                        out.push_str("||");
                        i += 1;
                        continue;
                    }
                    "not" => {
                        if let Some(nxt) = next_non_ws(&raw, i + 1) {
                            if raw[nxt].line == rt.line {
                                out.push('!');
                                i = nxt;
                                continue;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // Rewrite `${...}` interpolations inside backtick template literals.
        if rt.kind == RawKind::Template && text.contains("${") {
            write_template(text, start + rt.start as usize, out, boundary);
            i += 1;
            continue;
        }

        out.push_str(text);
        i += 1;
    }
}

/// Apply token-level Slate rewrites inside `${...}` interpolations of a backtick template literal.
fn write_template(
    tpl: &str,
    start: usize,
    out: &mut String,
    boundary: &mut impl FnMut(usize, usize),
) {
    let bytes = tpl.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            let next = tpl[i + 1..].chars().next().map_or(1, char::len_utf8);
            out.push_str(&tpl[i..i + 1 + next]);
            i += 1 + next;
            continue;
        }
        if bytes[i] == b'$' && i + 1 < bytes.len() && bytes[i + 1] == b'{' {
            let expr_start = i + 2;
            let Some(length) = template_expr_end(&tpl[expr_start..]) else {
                out.push_str(&tpl[i..]);
                break;
            };
            let end = expr_start + length;
            out.push_str("${");
            write_tokens(
                &tpl[expr_start..end],
                TokenContext::TemplateExpression,
                start + expr_start,
                out,
                boundary,
            );
            boundary(out.len(), start + end);
            out.push('}');
            i = end + 1;
            continue;
        }
        let ch = tpl[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BraceKind {
    /// A braced block (`component X { ... }`, `view { ... }`, `if c { ... }`) being lowered to Slate `:`.
    SlateBlock,
    /// A `{ ... }` that must remain braced (`type Name = { ... }`, `use { ... }`, inline `match x { ... }`).
    KeepBraced,
}

/// Phase 2: rewrite declarations and blocks into canonical Slate v1:
/// - `shape Name` / `shape Name { ... }` -> `type Name = { ... }`
/// - `enum Name` / `enum Name { ... }` (payload/unit) -> `enum Name = ...`
/// - Option B `{ ... }` blocks -> indented `:` blocks
/// - Option A′ un-coloned block headers -> trailing `:` block headers
/// - `else if` -> `elif`
/// - block `case some(x)` / `case none` / `case Variant(...)` -> `some(x):` / `none:` / `Variant(...):`
/// - `@media (prefers-reduced-motion: reduce)` in styles -> `when env.reducedMotion:`
fn rewrite_declarations_and_blocks_slate(
    src: &str,
    mut boundary: impl FnMut(usize, usize, usize),
) -> String {
    let lines: Vec<&str> = src.lines().collect();
    if lines.is_empty() {
        return src.to_string();
    }

    let mut out = String::with_capacity(src.len() + 128);
    let mut i = 0usize;
    // Track open `{` blocks on lines so we know which closing `}` lines to drop vs keep.
    let mut brace_stack: Vec<(usize, BraceKind)> = Vec::new();
    let mut paren_depth: i32 = 0;
    let mut bracket_depth: i32 = 0;
    let mut multiline_start = 0;

    while i < lines.len() {
        boundary(out.len(), i, 0);
        let raw_line = lines[i];
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with("//") {
            out.push_str(raw_line);
            out.push('\n');
            i += 1;
            continue;
        }

        let (code_part, comment_part) = split_line_comment(raw_line);
        let code_trimmed = code_part.trim();
        let indent = raw_line.len() - raw_line.trim_start().len();

        // Inside multi-line `(...)` or `[...]`: preserve verbatim, tracking delimiter depth.
        let in_expression = matches!(brace_stack.last(), Some((_, BraceKind::KeepBraced)));
        if (paren_depth > 0 || bracket_depth > 0) && !in_expression {
            let (dp, db) = line_paren_bracket_delta(code_part);
            paren_depth = (paren_depth + dp).max(0);
            bracket_depth = (bracket_depth + db).max(0);
            if paren_depth == 0 && bracket_depth == 0 {
                // Closing line of multi-line `tag(...) {` or `tag(...)` with children!
                if let Some(before_brace) = strip_trailing_open_brace_unbalanced(code_trimmed) {
                    if ends_with_record_update_open_brace(code_trimmed) {
                        brace_stack.push((indent, BraceKind::KeepBraced));
                    } else {
                        let lead = &raw_line[..indent];
                        out.push_str(lead);
                        out.push_str(before_brace);
                        out.push(':');
                        push_comment(&mut out, comment_part);
                        out.push('\n');
                        brace_stack.push((indent, BraceKind::SlateBlock));
                        i += 1;
                        continue;
                    }
                } else {
                    let next_ind = next_non_blank_indent(&lines, i + 1);
                    if next_ind > indent
                        && !code_trimmed.ends_with(':')
                        && !code_trimmed.ends_with('=')
                        && !code_trimmed.ends_with('}')
                        && !has_indented_clauses(&lines[multiline_start..=i])
                        && !next_is_continued_attr_only(&lines, i + 1, indent)
                    {
                        let lead = &raw_line[..indent];
                        out.push_str(lead);
                        out.push_str(code_trimmed);
                        out.push(':');
                        push_comment(&mut out, comment_part);
                        out.push('\n');
                        i += 1;
                        continue;
                    }
                }
            }
            out.push_str(raw_line);
            out.push('\n');
            i += 1;
            continue;
        }
        multiline_start = i;

        // Top-level `shape Name` (indented or braced) -> `type Name = { ... }`
        if indent == 0 && code_trimmed.starts_with("shape ") {
            if let Some((converted, next_i)) =
                convert_shape_block(&lines, i, |at, row, col| boundary(out.len() + at, row, col))
            {
                out.push_str(&converted);
                i = next_i;
                continue;
            }
        }

        // Top-level `enum Name` (non-`=` payload/unit enum) -> `enum Name = ...`
        if indent == 0 && code_trimmed.starts_with("enum ") && !code_trimmed.contains('=') {
            if let Some((converted, next_i)) =
                convert_enum_block(&lines, i, |at, row, col| boundary(out.len() + at, row, col))
            {
                out.push_str(&converted);
                i = next_i;
                continue;
            }
        }

        // Standalone closing `}` of a lowered Option B block -> drop it.
        if code_trimmed == "}" || code_trimmed == "}," {
            if let Some(&(_, BraceKind::SlateBlock)) = brace_stack.last() {
                brace_stack.pop();
                if !comment_part.is_empty() {
                    out.push_str(&raw_line[..indent]);
                    out.push_str(comment_part);
                    out.push('\n');
                }
                i += 1;
                continue;
            } else if brace_stack.last().is_some() {
                brace_stack.pop();
            }
            out.push_str(raw_line);
            out.push('\n');
            i += 1;
            continue;
        }

        // Handle `} else if ... {`, `} else {`, `} empty {` from Option B braced syntax!
        if let Some(rest) = code_trimmed.strip_prefix('}') {
            let rest_trimmed = rest.trim();
            if !rest_trimmed.is_empty() {
                if let Some(&(_, BraceKind::SlateBlock)) = brace_stack.last() {
                    brace_stack.pop();
                    // Check if the current line is inside an element's continued attribute block
                    // (e.g. a previous line had `k=v` attributes, and THIS line is also `k=v` followed by children).
                    if is_attr_assignment_line(code_trimmed)
                        && !code_trimmed.ends_with('{')
                        && next_non_blank_indent(&lines, i + 1) > indent
                    {
                        // Never put `:` on a continued attribute line!
                        out.push_str(raw_line);
                        out.push('\n');
                        i += 1;
                        continue;
                    }
                    // Also check lines inside a `view` element's continued attribute block: if the
                    // line starts with `attr=value` and is NOT inside a style/theme/provide/chrome block,
                    // never rewrite it as a block header even when followed by deeper children!
                    let _ = code_trimmed;

                    let rewritten = rewrite_single_line_header(
                        rest_trimmed,
                        indent,
                        &lines,
                        i,
                        &mut brace_stack,
                        comment_part,
                    );
                    let (dp, db) = line_paren_bracket_delta(rest_trimmed);
                    paren_depth = (paren_depth + dp).max(0);
                    bracket_depth = (bracket_depth + db).max(0);
                    out.push_str(&raw_line[..indent]);
                    out.push_str(&rewritten);
                    out.push('\n');
                    i += 1;
                    continue;
                }
            }
        }

        // Keep inline `use { ... }`, `type X = { ... }`, test JSON lines (`expect request ... { ... }`),
        // and inline `match x { ... }` (single-line or multi-line expression `match`) braced!
        let is_inline_match_expr = code_trimmed.ends_with('{')
            && next_line_has_fat_arrow(&lines, i + 1, indent)
            && scan_raw(code_trimmed)
                .iter()
                .any(|t| t.text(code_trimmed) == "match");
        if code_trimmed.starts_with("use ")
            || code_trimmed.starts_with("type ")
            || code_trimmed.starts_with("expect ")
            || code_trimmed.starts_with("respond ")
            || (code_trimmed.contains("match ")
                && !code_trimmed.starts_with("else if ")
                && code_trimmed.contains('{')
                && code_trimmed.contains('}'))
            || (code_trimmed.contains("= match ") && code_trimmed.ends_with('{'))
            || (code_trimmed.contains("=> match ") && code_trimmed.ends_with('{'))
            || ends_with_record_update_open_brace(code_trimmed)
            || is_inline_match_expr
            || in_expression
        {
            // A case can end with several closing braces. The lexer keeps
            // braces in string and template literals inside their tokens.
            for token in scan_raw(code_part) {
                match token.text(code_part) {
                    "{" => brace_stack.push((indent, BraceKind::KeepBraced)),
                    "}" if matches!(brace_stack.last(), Some((_, BraceKind::KeepBraced))) => {
                        brace_stack.pop();
                    }
                    "(" => paren_depth += 1,
                    ")" => paren_depth = (paren_depth - 1).max(0),
                    "[" => bracket_depth += 1,
                    "]" => bracket_depth = (bracket_depth - 1).max(0),
                    _ => {}
                }
            }
            out.push_str(raw_line);
            out.push('\n');
            i += 1;
            continue;
        }

        if let Some(rest) = code_trimmed.strip_prefix("svg(") {
            let _ = rest;
        }
        // Handle `component X(...) {` when multi-line `(` closed with `) {` OR single-line `svg(...) {`:
        // Note: `let (dp, db) = line_paren_bracket_delta(code_part)` above only triggers when dp > 0 || db > 0.
        let (dp, db) = line_paren_bracket_delta(code_part);
        if dp > 0 || db > 0 {
            paren_depth = (paren_depth + dp).max(0);
            bracket_depth = (bracket_depth + db).max(0);
            let lead = &raw_line[..indent];
            let rewritten_head = rewrite_leading_keyword(code_trimmed);
            out.push_str(lead);
            out.push_str(&rewritten_head);
            push_comment(&mut out, comment_part);
            out.push('\n');
            i += 1;
            continue;
        }

        // Check if the current line is inside an element's continued attribute block
        // (e.g. a previous line had `k=v` attributes, and THIS line is also `k=v` followed by children).
        if is_attr_assignment_line(code_trimmed)
            && !code_trimmed.ends_with('{')
            && next_non_blank_indent(&lines, i + 1) > indent
        {
            // Never put `:` on a continued attribute line!
            out.push_str(raw_line);
            out.push('\n');
            i += 1;
            continue;
        }
        // Also check lines inside a `view` element's continued attribute block: if the
        // line starts with `attr=value` and is NOT inside a style/theme/provide/chrome block,
        // never rewrite it as a block header even when followed by deeper children!
        let _ = code_trimmed;

        let rewritten = rewrite_single_line_header(
            code_trimmed,
            indent,
            &lines,
            i,
            &mut brace_stack,
            comment_part,
        );
        out.push_str(&raw_line[..indent]);
        out.push_str(&rewritten);
        out.push('\n');
        i += 1;
    }

    out
}

fn rewrite_leading_keyword(code: &str) -> String {
    if let Some(rest) = code.strip_prefix("else if ") {
        format!("elif {rest}")
    } else {
        code.to_string()
    }
}

fn rewrite_single_line_header(
    code_trimmed: &str,
    indent: usize,
    lines: &[&str],
    line_idx: usize,
    brace_stack: &mut Vec<(usize, BraceKind)>,
    comment_part: &str,
) -> String {
    let mut work = code_trimmed.to_string();

    // 1. `else if cond` -> `elif cond`
    if let Some(rest) = work.strip_prefix("else if ") {
        work = format!("elif {rest}");
    }

    // 2. `@media (prefers-reduced-motion: reduce)` inside style -> `when env.reducedMotion:`
    if let Some(rest) = work.strip_prefix("@media") {
        let rest_t = rest.trim();
        if let Some(inner_and_tail) = rest_t.strip_prefix('(') {
            if let Some((cond, tail)) = inner_and_tail.split_once(')') {
                let cond_norm: String = cond.chars().filter(|c| !c.is_whitespace()).collect();
                if cond_norm == "prefers-reduced-motion:reduce" {
                    let tail_t = tail.trim();
                    if let Some(inner_brace) =
                        tail_t.strip_prefix('{').and_then(|s| s.strip_suffix('}'))
                    {
                        let inner_rows = inner_brace.trim();
                        if !inner_rows.is_empty() {
                            let child_indent = " ".repeat(indent + 2);
                            let mut s = String::from("when env.reducedMotion:");
                            push_comment(&mut s, comment_part);
                            s.push('\n');
                            s.push_str(&child_indent);
                            s.push_str(inner_rows);
                            return s;
                        }
                    } else if tail_t == "{" {
                        brace_stack.push((indent, BraceKind::SlateBlock));
                        let mut s = String::from("when env.reducedMotion:");
                        push_comment(&mut s, comment_part);
                        return s;
                    }
                }
            }
        }
    }

    // 3. Single-line Option B braced block `{ inner }` on a statement/view/style header
    // (NOT inline `match x { ... }`, NOT `use { ... }`, NOT `type ... = { ... }`, NOT template `${...}`).
    if let Some((head, inner)) = split_single_line_brace_block(&work) {
        let head_t = head.trim();
        let inner_t = inner.trim();
        if !inner_t.is_empty()
            && !head_t.contains("match ")
            && !head_t.starts_with("fn ")
            && !head_t.ends_with(" with")
            && head_t != "with"
        {
            let child_indent = " ".repeat(indent + 2);
            let mut s = rewrite_block_head_text(head_t);
            s.push(':');
            push_comment(&mut s, comment_part);
            for stmt in split_semicolon_items(inner_t) {
                s.push('\n');
                s.push_str(&child_indent);
                s.push_str(stmt.trim());
            }
            return s;
        }
    }

    // 4. Trailing `{` opening an Option B multi-line block -> `:`
    if let Some(before_brace) = strip_trailing_open_brace(&work) {
        let head_t = before_brace.trim();
        // `fn name(...) -> T {` stays braced OR converts to `:` — convert to `:`!
        if head_t.starts_with("fn ") {
            brace_stack.push((indent, BraceKind::SlateBlock));
            let mut s = head_t.to_string();
            s.push(':');
            push_comment(&mut s, comment_part);
            return s;
        }
        if head_t.starts_with("use ") || head_t.starts_with("type ") {
            brace_stack.push((indent, BraceKind::KeepBraced));
            let mut s = work;
            push_comment(&mut s, comment_part);
            return s;
        }
        brace_stack.push((indent, BraceKind::SlateBlock));
        let mut s = rewrite_block_head_text(head_t);
        s.push(':');
        push_comment(&mut s, comment_part);
        return s;
    }

    // 5. Block `case ...` arm in indented match -> strip `case ` and add `:`
    if let Some(arm_head) = strip_block_case_prefix(&work) {
        let next_ind = next_non_blank_indent(lines, line_idx + 1);
        if next_ind > indent {
            let mut s = arm_head.trim_end_matches(':').to_string();
            s.push(':');
            push_comment(&mut s, comment_part);
            return s;
        }
    }

    // 6. Indented block header (Option A′): next non-blank line is more indented!
    let next_ind = next_non_blank_indent(lines, line_idx + 1);
    if next_ind > indent && should_add_block_colon(&work, lines, line_idx, indent) {
        let mut s = rewrite_block_head_text(&work);
        s.push(':');
        push_comment(&mut s, comment_part);
        return s;
    }

    // Strip trailing `;` on ordinary lines from Option B blocks.
    if let Some(stripped) = work.strip_suffix(';') {
        work = stripped.trim_end().to_string();
    }
    push_comment(&mut work, comment_part);
    work
}

fn rewrite_block_head_text(head: &str) -> String {
    let h = head.trim_end();
    if let Some(arm) = strip_block_case_prefix(h) {
        return arm.trim_end_matches(':').to_string();
    }
    if let Some(rest) = h.strip_prefix("else if ") {
        return format!("elif {rest}");
    }
    h.to_string()
}

fn strip_block_case_prefix(line: &str) -> Option<&str> {
    let rest = line.strip_prefix("case ")?;
    if rest.contains("=>") {
        return None;
    }
    Some(rest.trim())
}

fn should_add_block_colon(code: &str, lines: &[&str], line_idx: usize, indent: usize) -> bool {
    if code.is_empty()
        || code.ends_with(':')
        || code.ends_with('=')
        || code.ends_with('{')
        || code.ends_with('(')
        || code.ends_with('[')
        || code.starts_with("/-")
        || crate::grammar_table::CONTINUATION_OPERATORS
            .iter()
            .any(|op| code.ends_with(op))
    {
        return false;
    }
    !has_indented_clauses(&[code]) && !next_is_continued_attr_only(lines, line_idx + 1, indent)
}

// The opening line distinguishes a resource call followed by `pages` from a
// view element followed by children, even when both end on a line with `)`.
fn has_indented_clauses(lines: &[&str]) -> bool {
    let code = lines[0].trim_start();
    let first = code
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .next()
        .unwrap_or("");
    let rest = code[first.len()..].trim_start();
    match first {
        "mutation" | "resource" | "tool" | "query" | "state" | "derive" | "atom" => {
            rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        }
        "next" => {
            !rest.starts_with('"')
                && lines
                    .iter()
                    .any(|line| split_line_comment(line).0.contains("=>"))
        }
        _ => false,
    }
}

/// Returns true if the immediately following indented line is a continued `attr=value` line
/// (which cannot follow a view `:` unless it's a style/theme/provide/chrome/route block).
fn next_is_continued_attr_only(lines: &[&str], start: usize, parent_indent: usize) -> bool {
    let parent_code = lines[start.saturating_sub(1)].trim();
    let parent_head = parent_code
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
        .next()
        .unwrap_or("");
    // In these blocks, `k=v` lines ARE the block's body, so `:` IS wanted!
    if matches!(
        parent_head,
        "style"
            | "theme"
            | "provide"
            | "chrome"
            | "decoration"
            | "keyframes"
            | "routes"
            | "when"
            | "if"
            | "elif"
            | "else"
            | "action"
            | "match"
            | "case"
            | "for"
            | "empty"
            | "component"
            | "source"
            | "api"
            | "test"
            | "always"
            | "after"
            | "never"
            | "task"
            | "sequence"
            | "collection"
            | "preview"
            | "assert"
    ) || parent_code == "view"
        || parent_code == "view:"
        || parent_code == "view {"
        || parent_code.starts_with(':')
        || parent_code.starts_with("&:")
        || parent_code.starts_with("::")
    {
        return false;
    }
    // Look at the first non-blank, non-comment line inside the child block.
    for &l in &lines[start..] {
        let t = l.trim();
        if t.is_empty() || t.starts_with("//") {
            continue;
        }
        let ind = l.len() - l.trim_start().len();
        if ind <= parent_indent {
            return false;
        }
        let (code, _) = split_line_comment(t);
        let ct = code.trim();
        return is_attr_assignment_line(ct);
    }
    false
}

fn strip_trailing_open_brace_unbalanced(s: &str) -> Option<&str> {
    let trimmed = s.trim_end();
    let before = trimmed.strip_suffix('{')?;
    Some(before.trim_end())
}

fn is_attr_assignment_line(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0usize;
    if s.starts_with('-') {
        return crate::lex_raw::vendor_attr_dashes(s, 0).is_some();
    }
    if bytes
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
    {
        while i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'-' | b'_' | b'.'))
        {
            i += 1;
        }
    } else {
        return false;
    }
    let word = &s[..i];
    if matches!(
        word,
        "let" | "state" | "derive" | "resource" | "send" | "write"
    ) {
        return false;
    }
    let rest = s[i..].trim_start();
    rest.starts_with('=') && !rest.starts_with("==")
}

fn convert_shape_block(
    lines: &[&str],
    start: usize,
    mut boundary: impl FnMut(usize, usize, usize),
) -> Option<(String, usize)> {
    let (head_code, head_comment) = split_line_comment(lines[start]);
    let head = head_code.trim();
    let rest = head.strip_prefix("shape ")?.trim();
    let (name, is_braced, inline_body) = if let Some((n, after)) = rest.split_once('{') {
        let n = n.trim();
        if let Some(inner) = after.trim().strip_suffix('}') {
            (n, true, Some(inner.trim()))
        } else {
            (n, true, None)
        }
    } else {
        (rest.trim_end_matches(':').trim(), false, None)
    };
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    if let Some(inner) = inline_body {
        let mut s = format!("type {name} = {{ {inner} }}");
        push_comment(&mut s, head_comment);
        s.push('\n');
        return Some((s, start + 1));
    }

    let mut out = format!("type {name} = {{");
    push_comment(&mut out, head_comment);
    out.push('\n');

    let mut i = start + 1;
    while i < lines.len() {
        let raw = lines[i];
        if (is_braced && raw.trim() == "}")
            || (!is_braced && !raw.trim().is_empty() && !raw.starts_with(char::is_whitespace))
        {
            break;
        }
        i += 1;
    }
    let fields = &lines[start + 1..i];
    let trailing_blanks = fields
        .iter()
        .rev()
        .take_while(|raw| raw.trim().is_empty())
        .count();
    for (offset, &raw) in fields[..fields.len() - trailing_blanks].iter().enumerate() {
        let row = start + 1 + offset;
        boundary(out.len(), row, 0);
        if raw.trim().starts_with("//") {
            out.push_str(raw);
        } else if !raw.trim().is_empty() {
            let (code, comment) = split_line_comment(raw);
            let field = code.trim().trim_end_matches(';').trim();
            out.push_str("  ");
            let col = raw.len() - raw.trim_start().len();
            boundary(out.len(), row, col);
            out.push_str(field);
            boundary(out.len(), row, col + field.len());
            if !field.ends_with(',') && !field.is_empty() {
                out.push(',');
            }
            push_comment(&mut out, comment);
        }
        out.push('\n');
    }
    if is_braced && i < lines.len() {
        i += 1;
    }
    out.push_str("}\n");
    for _ in 0..trailing_blanks {
        out.push('\n');
    }
    Some((out, i))
}

fn convert_enum_block(
    lines: &[&str],
    start: usize,
    mut boundary: impl FnMut(usize, usize, usize),
) -> Option<(String, usize)> {
    let (head_code, head_comment) = split_line_comment(lines[start]);
    let head = head_code.trim();
    let rest = head.strip_prefix("enum ")?.trim();
    let (name, is_braced) = if let Some(n) = rest.strip_suffix('{') {
        (n.trim(), true)
    } else {
        (rest.trim_end_matches(':').trim(), false)
    };
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }

    let mut i = start + 1;
    let mut variants = Vec::new();
    let mut has_comments = false;
    let mut trailing_blanks = 0usize;
    while i < lines.len() {
        let raw = lines[i];
        let t = raw.trim();
        if t.is_empty() {
            trailing_blanks += 1;
            i += 1;
            continue;
        }
        if t.starts_with("//") {
            let ind = raw.len() - raw.trim_start().len();
            if !is_braced && ind == 0 {
                break;
            }
            has_comments = true;
            variants.push((i, "", raw.trim()));
            trailing_blanks = 0;
            i += 1;
            continue;
        }
        if is_braced && t == "}" {
            i += 1;
            break;
        }
        let ind = raw.len() - raw.trim_start().len();
        if !is_braced && ind == 0 {
            break;
        }
        let (vc, vcmt) = split_line_comment(raw);
        let vt = vc.trim().trim_end_matches(';').trim();
        if !vcmt.is_empty() {
            has_comments = true;
        }
        variants.push((i, vt, vcmt));
        trailing_blanks = 0;
        i += 1;
    }
    if variants.is_empty() {
        return None;
    }

    let mut out = format!("enum {name} =");
    let count = variants.iter().filter(|(_, v, _)| !v.is_empty()).count();
    let width = out.len()
        + 1
        + variants.iter().map(|(_, v, _)| v.len()).sum::<usize>()
        + count.saturating_sub(1) * 3;
    let inline = !has_comments && head_comment.is_empty() && width <= 100;
    if !inline {
        push_comment(&mut out, head_comment);
        out.push('\n');
    }
    let mut first = true;
    for (row, variant, comment) in variants {
        if variant.is_empty() {
            if !inline {
                out.push_str("  ");
                out.push_str(comment);
                out.push('\n');
            }
            continue;
        }
        out.push_str(if !inline {
            "  | "
        } else if first {
            " "
        } else {
            " | "
        });
        let col = lines[row].len() - lines[row].trim_start().len();
        boundary(out.len(), row, col);
        out.push_str(variant);
        boundary(out.len(), row, col + variant.len());
        if !inline {
            push_comment(&mut out, comment);
            out.push('\n');
        }
        first = false;
    }
    if inline {
        if first {
            out.push(' ');
        }
        out.push('\n');
    }
    for _ in 0..trailing_blanks {
        out.push('\n');
    }
    Some((out, i))
}

fn ends_with_record_update_open_brace(s: &str) -> bool {
    let Some(before) = s.trim_end().strip_suffix('{') else {
        return false;
    };
    let head = before.trim_end();
    if head == "with" {
        return true;
    }
    head.strip_suffix("with").is_some_and(|prefix| {
        prefix
            .as_bytes()
            .last()
            .is_some_and(|b| !(b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-'))
    })
}

fn split_single_line_brace_block(s: &str) -> Option<(&str, &str)> {
    if !s.ends_with('}') {
        return None;
    }
    let bytes = s.as_bytes();
    let mut in_str = false;
    let mut dp = 0i32;
    let mut db = 0i32;
    let mut brace_depth = 0i32;
    let mut first_open: Option<usize> = None;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if in_str => i += 2,
            b'"' => {
                in_str = !in_str;
                i += 1;
            }
            b'`' if !in_str => {
                i = crate::lexer::template_literal_end(s, i).map_or(bytes.len(), |end| end + 1);
            }
            b'(' if !in_str => {
                dp += 1;
                i += 1;
            }
            b')' if !in_str => {
                dp -= 1;
                i += 1;
            }
            b'[' if !in_str => {
                db += 1;
                i += 1;
            }
            b']' if !in_str => {
                db -= 1;
                i += 1;
            }
            b'{' if !in_str && dp == 0 && db == 0 => {
                if brace_depth == 0 {
                    first_open = Some(i);
                }
                brace_depth += 1;
                i += 1;
            }
            b'}' if !in_str && dp == 0 && db == 0 => {
                brace_depth -= 1;
                if brace_depth == 0 && i == bytes.len() - 1 {
                    let open = first_open?;
                    let head = &s[..open];
                    let inner = &s[open + 1..i];
                    if !head.trim().is_empty() {
                        return Some((head, inner));
                    }
                }
                i += 1;
            }
            _ => i += 1,
        }
    }
    None
}

fn split_semicolon_items(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = s.as_bytes();
    let mut in_str = false;
    let mut depth = 0i32;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if in_str => i += 2,
            b'"' => {
                in_str = !in_str;
                i += 1;
            }
            b'`' if !in_str => {
                i = crate::lexer::template_literal_end(s, i).map_or(bytes.len(), |end| end + 1);
            }
            b'(' | b'[' | b'{' if !in_str => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' if !in_str => {
                depth -= 1;
                i += 1;
            }
            b';' if !in_str && depth == 0 => {
                let piece = s[start..i].trim();
                if !piece.is_empty() {
                    out.push(piece);
                }
                start = i + 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        out.push(tail);
    }
    out
}

fn strip_trailing_open_brace(s: &str) -> Option<&str> {
    let trimmed = s.trim_end();
    let before = trimmed.strip_suffix('{')?;
    // Ensure `{` is at depth 0 outside strings/templates.
    let (dp, db) = line_paren_bracket_delta(before);
    if dp != 0 || db != 0 {
        return None;
    }
    Some(before.trim_end())
}

fn next_non_blank_indent(lines: &[&str], start: usize) -> usize {
    for &l in &lines[start..] {
        let t = l.trim();
        if !t.is_empty() && !t.starts_with("//") {
            return l.len() - l.trim_start().len();
        }
    }
    0
}

fn next_line_has_fat_arrow(lines: &[&str], start: usize, parent_indent: usize) -> bool {
    for &l in &lines[start..] {
        let t = l.trim();
        if t.is_empty() || t.starts_with("//") {
            continue;
        }
        let ind = l.len() - l.trim_start().len();
        if ind <= parent_indent {
            return false;
        }
        let (code, _) = split_line_comment(t);
        return code.contains("=>");
    }
    false
}

fn push_comment(out: &mut String, comment: &str) {
    if !comment.is_empty() {
        out.push(' ');
        out.push_str(comment);
    }
}

fn split_line_comment(line: &str) -> (&str, &str) {
    let bytes = line.as_bytes();
    let mut in_str = false;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if in_str => i += 2,
            b'"' => {
                in_str = !in_str;
                i += 1;
            }
            b'`' if !in_str => {
                i = crate::lexer::template_literal_end(line, i).map_or(bytes.len(), |end| end + 1);
            }
            b'/' if !in_str && bytes.get(i + 1) == Some(&b'/') => {
                return (&line[..i], &line[i..]);
            }
            _ => i += 1,
        }
    }
    (line, "")
}

fn line_paren_bracket_delta(code: &str) -> (i32, i32) {
    let bytes = code.as_bytes();
    let mut in_str = false;
    let mut dp = 0i32;
    let mut db = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if in_str => i += 2,
            b'"' => {
                in_str = !in_str;
                i += 1;
            }
            b'`' if !in_str => {
                i = crate::lexer::template_literal_end(code, i).map_or(bytes.len(), |end| end + 1);
            }
            b'(' if !in_str => {
                dp += 1;
                i += 1;
            }
            b')' if !in_str => {
                dp -= 1;
                i += 1;
            }
            b'[' if !in_str => {
                db += 1;
                i += 1;
            }
            b']' if !in_str => {
                db -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    (dp, db)
}

fn next_non_ws(raw: &[RawToken], mut i: usize) -> Option<usize> {
    while i < raw.len() {
        if !matches!(raw[i].kind, RawKind::Whitespace | RawKind::Bom) {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn prev_non_ws(raw: &[RawToken], i: usize) -> Option<usize> {
    let mut j = i;
    while j > 0 {
        j -= 1;
        if !matches!(raw[j].kind, RawKind::Whitespace | RawKind::Bom) {
            return Some(j);
        }
    }
    None
}

fn line_head(raw: &[RawToken], i: usize) -> usize {
    let mut j = i;
    while j > 0 && raw[j - 1].line == raw[i].line {
        j -= 1;
    }
    while j < i && matches!(raw[j].kind, RawKind::Whitespace | RawKind::Bom) {
        j += 1;
    }
    j
}

fn is_source_header_line(raw: &[RawToken], i: usize, src: &str) -> bool {
    raw[line_head(raw, i)].text(src) == "source"
}

fn is_fn_return_colon(raw: &[RawToken], i: usize, src: &str) -> bool {
    if raw[line_head(raw, i)].text(src) != "fn" {
        return false;
    }
    // Only the `:` directly after the parameter list's `)` BEFORE `=` (never a ternary `:` after `=`)!
    let line = raw[i].line;
    let mut j = i;
    while j > 0 && raw[j - 1].line == line {
        j -= 1;
        if raw[j].kind == RawKind::Punct && raw[j].text(src) == "=" {
            return false;
        }
    }
    prev_non_ws(raw, i).is_some_and(|p| raw[p].kind == RawKind::Punct && raw[p].text(src) == ")")
}

fn is_opaque_word_line(raw: &[RawToken], i: usize, src: &str) -> bool {
    let head = line_head(raw, i);
    // Calls, assignments and HTML header attributes take expressions even on a step name.
    let next = |i| next_non_ws(raw, i).filter(|&n| raw[n].line == raw[head].line);
    if next(head + 1).is_some_and(|n| {
        matches!(raw[n].text(src), "=" | "(")
            || (raw[head].text(src) == "header"
                && next(n + 1).is_some_and(|m| raw[m].text(src) == "="))
    }) {
        return false;
    }
    matches!(
        raw[head].text(src),
        "url"
            | "method"
            | "header"
            | "body"
            | "pointer"
            | "keep"
            | "expect"
            | "tap"
            | "type"
            | "press"
            | "clock"
            | "fail"
            | "drag"
            | "swipe"
            | "viewport"
            | "scheme"
            | "prefers"
            | "locale"
            | "zone"
            | "date"
            | "seed"
            | "open"
            | "back"
            | "reload"
    )
}
