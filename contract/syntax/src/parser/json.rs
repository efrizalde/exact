//! A test step's JSON value, read from its tokens.

use super::*;

/// The deepest a step's JSON value may nest. Deeper input is refused before
/// it is read, so neither its parse nor a later walk of its text recurses
/// without bound.
const MAX_JSON_DEPTH: usize = 128;

impl Parser<'_> {
    fn fetch_filter(&mut self, word: &str) -> R<(String, Option<String>)> {
        let prefix = self.launch_str(word, "the URL prefix a fetch starts with")?;
        let method = if self.at_ident("method") {
            self.next();
            Some(self.request_method()?)
        } else {
            None
        };
        Ok((prefix, method))
    }

    fn header_name(&mut self) -> R<String> {
        self.expect_word("header")?;
        let name = self.str_lit("an HTTP header name")?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c))
        {
            return self.err("syntax-expected-step", "expected a valid HTTP header name");
        }
        Ok(name)
    }

    pub(super) fn expect_fetch(&mut self, span: Span) -> R<Step> {
        let (prefix, method) = self.fetch_filter("expect fetch")?;
        let check = if self.at_ident("has") {
            self.next();
            FetchCheck::HasHeader(self.header_name()?)
        } else if self.at_ident("times") {
            self.next();
            self.expect_punct("==")?;
            let token = self.next();
            let times = match token.kind {
                TokenKind::Number(_) => self.number_spelling(token.span).parse().ok(),
                _ => None,
            }
            .ok_or_else(|| SyntaxError {
                id: "syntax-expected-step",
                message: "a request count must be a whole number from 0 to 4294967295".into(),
                span: token.span,
            })?;
            FetchCheck::Times(times)
        } else {
            return self.err(
                "syntax-expected-step",
                "expected `times == N` or `has header \"name\"`",
            );
        };
        Ok(Step::ExpectFetch {
            assertion: FetchAssertion {
                prefix,
                method,
                check,
            },
            span,
        })
    }

    pub(super) fn answer_fetch(&mut self, span: Span) -> R<Step> {
        if self.at_ident("stream") {
            return self.err(
                "syntax-expected-step",
                "The Exact 2 `answer stream` fixture prevents this file from running. \
                 Hostless tests cannot script streams. \
                 Use `answer fetch` to answer separate requests one at a time. \
                 Run an independent test in its own file with `exact test FILE`. \
                 Declared event streams run on the web.",
            );
        }
        self.expect_word("fetch")?;
        let (prefix, method) = self.fetch_filter("answer fetch")?;
        self.expect_word("with")?;
        let status = self.step_number("a final HTTP response status")?;
        if status.fract() != 0.0
            || !(200.0..=599.0).contains(&status)
            || matches!(status as u16, 301 | 302 | 303 | 307 | 308)
        {
            return self.err(
                "syntax-expected-step",
                "answer fetch needs a final status from 200 to 599 excluding redirects",
            );
        }
        let status = status as u16;
        let mut headers = Vec::new();
        while self.at_ident("header") {
            let name = self.header_name()?.to_ascii_lowercase();
            let value = self.str_lit("an HTTP header value")?;
            if value.bytes().any(|c| (c < 32 && c != b'\t') || c == 127) {
                return self.err(
                    "syntax-expected-step",
                    "answer fetch needs a valid HTTP header value",
                );
            }
            headers.push((name, value));
        }
        let (body, content_type) = match self.peek_kind() {
            TokenKind::Newline | TokenKind::Eof => (String::new(), "text/plain; charset=utf-8"),
            TokenKind::Str(_) => (
                self.str_lit("a response body")?,
                "text/plain; charset=utf-8",
            ),
            _ => (self.json_value(true)?, "application/json"),
        };
        if body.len() > 65536 || (matches!(status, 204 | 205 | 304) && !body.is_empty()) {
            return self.err("syntax-expected-step", "answer fetch takes a body of at most 64 KiB and an empty body for status 204, 205 or 304");
        }
        if !headers.iter().any(|(name, _)| name == "content-type") {
            headers.push(("content-type".into(), content_type.into()));
        }
        Ok(Step::AnswerFetch {
            prefix,
            method,
            status,
            headers,
            body,
            span,
        })
    }

    /// A JSON value from its tokens, as JSON text. Its
    /// brackets may span lines. `expected` keeps a number as written.
    pub(super) fn json_value(&mut self, expected: bool) -> R<String> {
        let mut out = String::new();
        self.json_value_into(&mut out, expected, 0)?;
        Ok(out)
    }

    /// Append one JSON value to `out`, `depth` brackets inside the outermost.
    fn json_value_into(&mut self, out: &mut String, expected: bool, depth: usize) -> R<()> {
        let token = self.next();
        match token.kind {
            TokenKind::Punct(open @ ("{" | "[")) => {
                if depth >= MAX_JSON_DEPTH {
                    return Err(SyntaxError {
                        id: "syntax-json-depth",
                        message: format!(
                            "a JSON value nests more than {MAX_JSON_DEPTH} levels deep"
                        ),
                        span: token.span,
                    });
                }
                let close = if open == "{" { "}" } else { "]" };
                out.push_str(open);
                let mut first = true;
                self.skip_newlines();
                while !self.eat_punct(close) {
                    if !first {
                        self.expect_punct(",")?;
                        out.push(',');
                        self.skip_newlines();
                    }
                    first = false;
                    if open == "{" {
                        out.push_str(&json_string(&self.str_lit("a key")?));
                        self.expect_punct(":")?;
                        out.push(':');
                        self.skip_newlines();
                    }
                    self.json_value_into(out, expected, depth + 1)?;
                    self.skip_newlines();
                }
                out.push_str(close);
            }
            TokenKind::Str(s) => out.push_str(&json_string(&s)),
            TokenKind::Number(_) if expected => out.push_str(self.number_spelling(token.span)),
            TokenKind::Number(n) => out.push_str(&format!("{n}")),
            TokenKind::Punct("-") if matches!(self.peek_kind(), TokenKind::Number(_)) => {
                out.push('-');
                self.json_value_into(out, expected, depth)?;
            }
            TokenKind::Ident(w) if w == "true" || w == "false" || w == "null" => out.push_str(&w),
            other => {
                return Err(SyntaxError {
                    id: "syntax-expected-step",
                    message: format!(
                        "expected a JSON value (an object, a list, a string, a number, true, false or null), found {}",
                        describe(&other)
                    ),
                    span: token.span,
                })
            }
        }
        Ok(())
    }
}

/// A string as JSON writes it.
pub(super) fn json_string(s: &str) -> String {
    let mut out = String::from('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
