//! Substitute CSS component values before writing them back to a Contract string.
use cssparser::{ParseError, Parser, ParserInput, Token, TokenSerializationType as Kind};
use exact_kernel_style::style::env;
use std::collections::{BTreeMap, BTreeSet};

// A chain of declarations can double the preceding token list at every step.
pub(super) const MAX_SUBSTITUTION_BYTES: usize = 16 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Value {
    pub text: String,
    pub changed: bool,
    pub reads: BTreeSet<String>,
    first: Kind,
    last: Kind,
}

impl Value {
    fn append(&mut self, text: &str, first: Kind, last: Kind) {
        if text.is_empty() {
            return;
        }
        if self.last.needs_separator_when_before(first) {
            self.text.push(' ');
        }
        if self.text.is_empty() {
            self.first = first;
        }
        self.text.push_str(text);
        self.last = last;
    }
}

pub(super) type Scope<'a> = BTreeMap<&'a str, Value>;

pub(super) fn resolve(
    text: &str,
    scopes: &[Scope<'_>],
    declaration: bool,
    remaining: &mut usize,
) -> Result<Value, String> {
    let mut input = ParserInput::new(text);
    let mut parser = Parser::new(&mut input);
    if declaration {
        let start = parser.state();
        if let Ok(keyword) = parser.expect_ident_cloned() {
            if parser.is_exhausted()
                && ["initial", "inherit", "unset", "revert", "revert-layer"]
                    .iter()
                    .any(|kw| kw.eq_ignore_ascii_case(&keyword))
            {
                return Err("resolve the cascade keyword on its declaring element".into());
            }
        }
        parser.reset(&start);
    }
    let mut out = Value::default();
    tokens(&mut parser, scopes, declaration, &mut out, remaining, 0).map_err(|e| match e.kind {
        cssparser::ParseErrorKind::Custom(reason) => reason,
        _ => "use a complete CSS value".to_owned(),
    })?;
    Ok(out)
}

fn unresolved_property(name: &str) -> String {
    let Some(edge) = name
        .strip_prefix(env::LOCAL_PREFIX)
        .and_then(env::Edge::from_name)
    else {
        return format!("resolve {name} at the declaring box before moving its value");
    };
    let edge = edge.name();
    format!(
        "A child can read a different inset. For local clearance, replace the alias and its use \
         with `padding-{edge}=\"var({name})\"` on the declaring box. `env(safe-area-inset-{edge})` \
         reads the window inset. `-exact-safe-area` applies only to routes and tab panels."
    )
}

fn tokens<'i>(
    parser: &mut Parser<'i, '_>,
    scopes: &[Scope<'_>],
    declaration: bool,
    out: &mut Value,
    remaining: &mut usize,
    depth: usize,
) -> Result<(), ParseError<'i, String>> {
    if depth > 64 {
        return Err(parser.new_custom_error("split the nested CSS value".to_owned()));
    }
    loop {
        let start = parser.position();
        let Ok(token) = parser.next_including_whitespace_and_comments().cloned() else {
            break;
        };
        let kind = token.serialization_type();
        let end = parser.position();
        let close = match &token {
            Token::Function(_) | Token::ParenthesisBlock => ")",
            Token::SquareBracketBlock => "]",
            Token::CurlyBracketBlock => "}",
            token if token.is_parse_error() => {
                return Err(parser.new_custom_error("use a complete CSS value".to_owned()))
            }
            _ => {
                out.append(parser.slice(start..end), kind, kind);
                continue;
            }
        };
        let opening = parser.slice(start..end);
        let is_var = matches!(&token, Token::Function(f) if f.eq_ignore_ascii_case("var"));
        if declaration
            && matches!(&token, Token::Function(f) if f.eq_ignore_ascii_case("env") || f.eq_ignore_ascii_case("attr"))
        {
            return Err(parser.new_custom_error(
                "read the host or attribute value at the declaring box and pass it explicitly"
                    .to_owned(),
            ));
        }
        let closing = parser.parse_nested_block(|args| {
            if is_var {
                let save = args.state();
                let name = args.expect_ident_cloned()?;
                if !name.starts_with("--") || (!args.is_exhausted() && args.expect_comma().is_err())
                {
                    return Err(
                        args.new_custom_error("write var(--name) or var(--name, fallback)".to_owned())
                    );
                }
                if let Some(value) = scopes
                    .iter()
                    .rev()
                    .find_map(|scope| scope.get(name.as_ref()))
                {
                    *remaining = remaining.checked_sub(value.text.len() + 1).ok_or_else(|| args.new_custom_error("inlining these properties exceeds 16 MiB; keep the repeated value in the app design".to_owned()))?;
                    out.changed = true;
                    out.append(&value.text, value.first, value.last);
                    // A discarded fallback must still be a complete CSS value.
                    tokens(args, &[], false, &mut Value::default(), remaining, depth + 1)?;
                    return Ok(args.position());
                }
                out.reads.insert(name.to_string());
                if declaration {
                    return Err(args.new_custom_error(unresolved_property(&name)));
                }
                args.reset(&save);
            }
            out.append(opening, kind, kind);
            tokens(args, scopes, declaration, out, remaining, depth + 1)?;
            out.append(close, Kind::Other, Kind::Other);
            Ok(args.position())
        })?;
        if parser.slice_from(closing) != close {
            return Err(parser.new_custom_error(format!("close the CSS value with {close}")));
        }
    }
    Ok(())
}
