use std::path::Path;

/// Whether a tracked path contributes to its piece's source count.
pub fn is_counted(file: &str) -> bool {
    let (parent, name) = file.rsplit_once('/').unwrap_or(("", file));
    let extension = Path::new(name).extension().and_then(|ext| ext.to_str());
    matches!(
        extension,
        Some("rs" | "swift" | "c" | "h" | "js" | "mjs" | "ts" | "java")
    ) && !parent.split('/').any(|part| part == "tests")
        && name != "tests.rs"
        && !name.ends_with("_tests.rs")
        && !name.contains(".test.")
}

/// Count physical source lines, excluding blank and comment-only Rust lines.
pub fn source_lines(file: &str, text: &str) -> usize {
    if !file.ends_with(".rs") {
        return text.lines().count();
    }
    let mut scanner = RustLines::default();
    text.lines()
        .filter(|line| scanner.has_code(line.as_bytes()))
        .count()
}

#[derive(Default)]
struct RustLines {
    comment_depth: usize,
    string: Option<StringLiteral>,
}

#[derive(Clone, Copy)]
enum StringLiteral {
    Quoted,
    Raw(usize),
}

impl RustLines {
    fn has_code(&mut self, mut line: &[u8]) -> bool {
        // Only slashes and double quotes can change state across lines.
        if !line.contains(&b'/') && !line.contains(&b'"') {
            return self.comment_depth == 0 && !line.trim_ascii_start().is_empty();
        }
        let mut code = false;
        while let Some(&byte) = line.first() {
            let consumed = match (self.string, line) {
                (None, [b'/', b'*', ..]) => {
                    self.comment_depth += 1;
                    2
                }
                (None, [b'*', b'/', ..]) if self.comment_depth > 0 => {
                    self.comment_depth -= 1;
                    2
                }
                _ if self.comment_depth > 0 => 1,
                (None, [b'/', b'/', ..]) => break,
                (string, _) => {
                    code |= !byte.is_ascii_whitespace();
                    match string {
                        Some(s) => self.string_byte(s, line),
                        None => self.code_byte(line),
                    }
                }
            };
            line = &line[consumed..];
        }
        code
    }

    fn code_byte(&mut self, line: &[u8]) -> usize {
        match line {
            [b'\'', body @ ..] => char_literal(body).unwrap_or(1),
            [b'"', ..] => {
                self.string = Some(StringLiteral::Quoted);
                1
            }
            [b'r', ..] | [b'b' | b'c', b'r', ..] => {
                let prefix = if line[0] == b'r' { 1 } else { 2 };
                let body = &line[prefix..];
                let hashes = body.iter().take_while(|&&byte| byte == b'#').count();
                if body.get(hashes) == Some(&b'"') {
                    self.string = Some(StringLiteral::Raw(hashes));
                    prefix + hashes + 1
                } else if prefix == 1 && hashes == 1 {
                    // A raw identifier ends before the next token, even with no space.
                    2 + word_len(&body[1..])
                } else {
                    word_len(line)
                }
            }
            _ => word_len(line).max(1),
        }
    }

    fn string_byte(&mut self, string: StringLiteral, line: &[u8]) -> usize {
        match (string, line) {
            (StringLiteral::Quoted, [b'\\', _, ..]) => 2,
            (StringLiteral::Quoted, [b'"', ..]) => {
                self.string = None;
                1
            }
            (StringLiteral::Raw(hashes), [b'"', rest @ ..])
                if rest
                    .get(..hashes)
                    .is_some_and(|end| end.iter().all(|&b| b == b'#')) =>
            {
                self.string = None;
                1 + hashes
            }
            _ => 1,
        }
    }
}

fn word_len(line: &[u8]) -> usize {
    line.iter()
        .take_while(|&&byte| byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii())
        .count()
}

// A lifetime also starts with an apostrophe. A character literal closes
// after exactly one scalar value or escape sequence.
fn char_literal(body: &[u8]) -> Option<usize> {
    let width = match body {
        [b'\\', b'x', ..] => 4,
        [b'\\', b'u', b'{', rest @ ..] => 4 + rest.iter().position(|&byte| byte == b'}')?,
        [b'\\', ..] => 2,
        [b'\'', ..] | [] => return None,
        [byte, ..] => byte.leading_ones().max(1) as usize,
    };
    (body.get(width) == Some(&b'\'')).then_some(width + 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_java_counts_and_java_fixtures_do_not() {
        assert!(is_counted("shell/java/Activity.java"));
        assert_eq!(
            source_lines("shell/java/Activity.java", "class Activity {\n}\n"),
            2
        );
        assert!(!is_counted("shell/tests/jvm/Activity.java"));
        assert!(!is_counted("shell/java/tests/Activity.java"));
    }
}
