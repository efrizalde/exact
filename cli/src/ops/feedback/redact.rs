//! Shared defense-in-depth secret redactor, high-entropy scanner, and `reproUrl` sanitizer
//! for `exact feedback` (conforms to `feedback_redaction.json`).

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RedactReport {
    pub redacted: String,
    pub secret_matches: usize,
    pub high_entropy_hits: usize,
}

pub fn redact_text(input: &str) -> RedactReport {
    let (mut s, mut secret_matches) = redact_private_pem_blocks(input);

    for pass in [
        redact_auth_headers,
        redact_url_userinfo,
        redact_cli_secret_flags,
        redact_kv_secrets,
        redact_known_tokens,
    ] {
        let (next, n) = pass(&s);
        s = next;
        secret_matches += n;
    }

    let high_entropy_hits = count_high_entropy_tokens(&s);
    RedactReport {
        redacted: s,
        secret_matches,
        high_entropy_hits,
    }
}

pub fn sanitize_repro_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let rest = trimmed.strip_prefix("https://")?;
    if rest.is_empty() || rest.chars().any(char::is_whitespace) {
        return None;
    }
    let without_qf = rest
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim_end_matches('/');
    if without_qf.is_empty() {
        return None;
    }
    let (authority, path) = match without_qf.find('/') {
        Some(idx) => (&without_qf[..idx], &without_qf[idx..]),
        None => (without_qf, ""),
    };
    let host = match authority.rfind('@') {
        Some(idx) => &authority[idx + 1..],
        None => authority,
    };
    if host.is_empty() || !host.contains('.') {
        return None;
    }
    Some(format!("https://{host}{path}"))
}

fn is_private_pem_label(label: &str) -> bool {
    let upper = label.to_ascii_uppercase();
    upper.contains("PRIVATE KEY") || upper.contains("RSA PRIVATE") || upper.contains("EC PRIVATE")
}

fn redact_private_pem_blocks(input: &str) -> (String, usize) {
    const BEGIN: &str = "-----BEGIN ";
    let mut out = String::with_capacity(input.len());
    let mut matches = 0usize;
    let mut cursor = 0usize;

    while let Some(rel) = input[cursor..].find(BEGIN) {
        let start = cursor + rel;
        let after_begin = start + BEGIN.len();
        let line_end = input[after_begin..]
            .find(['\n', '\r'])
            .map(|o| after_begin + o)
            .unwrap_or(input.len());
        let Some(dashes) = input[after_begin..line_end].find("-----") else {
            out.push_str(&input[cursor..after_begin]);
            cursor = after_begin;
            continue;
        };
        let label = &input[after_begin..after_begin + dashes];
        let header_end = after_begin + dashes + 5;
        if !is_private_pem_label(label) {
            out.push_str(&input[cursor..header_end]);
            cursor = header_end;
            continue;
        }
        out.push_str(&input[cursor..start]);
        out.push_str("[redacted]");
        matches += 1;

        let exact_end = format!("-----END {label}-----");
        if let Some(end_rel) = input[header_end..].find(&exact_end) {
            cursor = header_end + end_rel + exact_end.len();
        } else {
            let mut end_search = header_end;
            cursor = input.len();
            while let Some(end_rel) = input[end_search..].find("-----END ") {
                let after_end = end_search + end_rel + 9;
                let end_line = input[after_end..]
                    .find(['\n', '\r'])
                    .map(|o| after_end + o)
                    .unwrap_or(input.len());
                let Some(k) = input[after_end..end_line].find("-----") else {
                    end_search = after_end;
                    continue;
                };
                if is_private_pem_label(&input[after_end..after_end + k]) {
                    cursor = after_end + k + 5;
                    break;
                }
                end_search = after_end + k + 5;
            }
        }
    }

    out.push_str(&input[cursor..]);
    (out, matches)
}

fn redact_auth_headers(input: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut matches = 0usize;
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let rest_lower = &lower[i..];
        if let Some(rest) = rest_lower.strip_prefix("authorization") {
            let mut j = input.len() - rest.len();
            if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                j += 1;
            }
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && (bytes[j] == b':' || bytes[j] == b'=') {
                j += 1;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                let quote = if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                    let q = bytes[j];
                    j += 1;
                    Some(q)
                } else {
                    None
                };
                if let Some(value) = ["bearer ", "basic ", "token "]
                    .iter()
                    .find_map(|scheme| lower[j..].strip_prefix(scheme))
                {
                    let val_start = input.len() - value.trim_start_matches(' ').len();
                    let mut val_end = val_start;
                    while val_end < bytes.len() {
                        let b = bytes[val_end];
                        if let Some(q) = quote {
                            if b == q || b == b'\n' || b == b'\r' {
                                break;
                            }
                        } else if b.is_ascii_whitespace()
                            || matches!(b, b'"' | b'\'' | b',' | b'}' | b')')
                        {
                            break;
                        }
                        val_end += 1;
                    }
                    if val_end > val_start && &input[val_start..val_end] != "[redacted]" {
                        out.push_str(&input[i..val_start]);
                        out.push_str("[redacted]");
                        i = val_end;
                        matches += 1;
                        continue;
                    }
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, matches)
}

fn redact_url_userinfo(input: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut matches = 0usize;
    let mut i = 0usize;
    while i < input.len() {
        if let Some(rel) = input[i..].find("://") {
            let scheme_end = i + rel + 3;
            out.push_str(&input[i..scheme_end]);
            let rest = &input[scheme_end..];
            let auth_end = rest
                .find(|c: char| {
                    c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\'' | ')')
                })
                .unwrap_or(rest.len());
            let authority = &rest[..auth_end];
            if let Some(at_pos) = authority.rfind('@') {
                let userinfo = &authority[..at_pos];
                if !userinfo.is_empty() && userinfo != "[redacted]" {
                    out.push_str("[redacted]@");
                    out.push_str(&authority[at_pos + 1..]);
                    i = scheme_end + auth_end;
                    matches += 1;
                    continue;
                }
            }
            i = scheme_end;
        } else {
            out.push_str(&input[i..]);
            break;
        }
    }
    (out, matches)
}

fn redact_cli_secret_flags(input: &str) -> (String, usize) {
    const FLAGS: &[&str] = &[
        "--service-token",
        "--auth-mail-token",
        "--metrics-token",
        "--studio-token",
        "--dev-token",
        "--worker-token",
        "--api-key",
        "--password",
        "--secret",
        "--token",
    ];
    let mut out = String::with_capacity(input.len());
    let mut matches = 0usize;
    let lower = input.to_ascii_lowercase();
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let mut matched_flag = None;
        for f in FLAGS {
            if lower[i..].starts_with(f) {
                let end = i + f.len();
                if end < bytes.len() && (bytes[end] == b'=' || bytes[end].is_ascii_whitespace()) {
                    matched_flag = Some(*f);
                    break;
                }
            }
        }
        if let Some(flag) = matched_flag {
            let mut j = i + flag.len();
            if j < bytes.len() && bytes[j] == b'=' {
                j += 1;
            } else {
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
            }
            let quote = if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                let q = bytes[j];
                j += 1;
                Some(q)
            } else {
                None
            };
            let val_start = j;
            let mut val_end = val_start;
            while val_end < bytes.len() {
                let b = bytes[val_end];
                if let Some(q) = quote {
                    if b == q || b == b'\n' {
                        break;
                    }
                } else if b.is_ascii_whitespace() || matches!(b, b'"' | b'\'' | b')' | b',' | b';')
                {
                    break;
                }
                val_end += 1;
            }
            if val_end > val_start && &input[val_start..val_end] != "[redacted]" {
                out.push_str(&input[i..val_start]);
                out.push_str("[redacted]");
                i = val_end;
                matches += 1;
                continue;
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, matches)
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

fn is_secret_key_name(key_lower: &str) -> bool {
    let mut parts = key_lower.rsplit(['_', '-']);
    match parts.next() {
        Some("apikey" | "secret" | "password" | "passwd" | "pwd" | "token") => true,
        Some("key") => matches!(parts.next(), Some("api" | "private" | "access")),
        _ => false,
    }
}

fn redact_kv_secrets(input: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut matches = 0usize;
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if is_ident_byte(bytes[i]) && (i == 0 || !is_ident_byte(bytes[i - 1])) {
            let key_start = i;
            let mut key_end = i;
            while key_end < bytes.len() && is_ident_byte(bytes[key_end]) {
                key_end += 1;
            }
            let key_lower = input[key_start..key_end].to_ascii_lowercase();
            if is_secret_key_name(&key_lower) {
                let mut j = key_end;
                if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                    j += 1;
                }
                while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                    j += 1;
                }
                if j < bytes.len() && (bytes[j] == b'=' || bytes[j] == b':') {
                    j += 1;
                    while j < bytes.len() && (bytes[j] == b' ' || bytes[j] == b'\t') {
                        j += 1;
                    }
                    let quote = if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                        let q = bytes[j];
                        j += 1;
                        Some(q)
                    } else {
                        None
                    };
                    let val_start = j;
                    let mut val_end = val_start;
                    // Keep the closing bracket of an existing mask inside the value.
                    if input[val_start..].starts_with("[redacted]") {
                        val_end += "[redacted]".len();
                    }
                    while val_end < bytes.len() {
                        let b = bytes[val_end];
                        if let Some(q) = quote {
                            if b == q || b == b'\n' || b == b'\r' {
                                break;
                            }
                        } else if b.is_ascii_whitespace()
                            || matches!(b, b')' | b']' | b'}' | b',' | b';' | b'"' | b'\'')
                        {
                            break;
                        }
                        val_end += 1;
                    }
                    let val = &input[val_start..val_end];
                    if val.len() >= 4
                        && val != "[redacted]"
                        && !matches!(
                            val.to_ascii_lowercase().as_str(),
                            "true"
                                | "false"
                                | "null"
                                | "none"
                                | "redacted"
                                | "required"
                                | "optional"
                                | "string"
                        )
                    {
                        out.push_str(&input[i..val_start]);
                        out.push_str("[redacted]");
                        i = val_end;
                        matches += 1;
                        continue;
                    }
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, matches)
}

fn is_token_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')
}

fn looks_like_known_secret_token(tok: &str) -> bool {
    if tok.starts_with("eyJ") {
        let parts: Vec<&str> = tok.split('.').collect();
        if parts.len() == 3 && parts[0].len() >= 10 && parts[1].len() >= 10 && parts[2].len() >= 8 {
            return true;
        }
    }
    if (tok.starts_with("AKIA") || tok.starts_with("ASIA"))
        && tok.len() == 20
        && tok[4..]
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return true;
    }
    const PREFIXES: &[(&str, usize)] = &[
        ("ghp_", 20),
        ("gho_", 20),
        ("ghu_", 20),
        ("ghs_", 20),
        ("ghr_", 20),
        ("github_pat_", 24),
        ("sk-proj-", 20),
        ("sk-ant-", 20),
        ("sk_live_", 16),
        ("sk_test_", 16),
        ("pk_live_", 16),
        ("pk_test_", 16),
        ("sk-", 24),
        ("xoxb-", 20),
        ("xoxp-", 20),
        ("xoxa-", 20),
        ("xoxr-", 20),
        ("npm_", 20),
        ("expo_", 20),
        ("sb6_live_", 16),
        ("sb6_svc_", 16),
    ];
    PREFIXES
        .iter()
        .any(|(pref, min_len)| tok.starts_with(pref) && tok.len() >= *min_len)
}

fn redact_known_tokens(input: &str) -> (String, usize) {
    let mut out = String::with_capacity(input.len());
    let mut matches = 0usize;
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if is_token_char(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_token_char(bytes[i]) {
                i += 1;
            }
            let tok = &input[start..i];
            if looks_like_known_secret_token(tok) {
                out.push_str("[redacted]");
                matches += 1;
            } else {
                out.push_str(tok);
            }
        } else {
            let ch = input[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    (out, matches)
}

fn count_high_entropy_tokens(input: &str) -> usize {
    let mut count = 0usize;
    let bytes = input.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'-' | b'+' | b'/') {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_alphanumeric()
                    || matches!(bytes[i], b'_' | b'-' | b'+' | b'/'))
            {
                i += 1;
            }
            let tok = &input[start..i];
            if tok.len() >= 32
                && !tok.contains('/')
                && !tok.starts_with("SB6-")
                && !tok.chars().all(|c| c.is_ascii_hexdigit())
            {
                let has_upper = tok.bytes().any(|b| b.is_ascii_uppercase());
                let has_lower = tok.bytes().any(|b| b.is_ascii_lowercase());
                let has_digit = tok.bytes().any(|b| b.is_ascii_digit());
                if has_upper && has_lower && has_digit {
                    let mut seen = [false; 128];
                    let mut uniq = 0usize;
                    let mut transitions = 0usize;
                    let tb = tok.as_bytes();
                    for (idx, &b) in tb.iter().enumerate() {
                        if (b as usize) < 128 && !seen[b as usize] {
                            seen[b as usize] = true;
                            uniq += 1;
                        }
                        if idx > 0 && char_class(tb[idx - 1]) != char_class(b) {
                            transitions += 1;
                        }
                    }
                    if uniq >= 16 && transitions >= 6 {
                        count += 1;
                    }
                }
            }
        } else {
            let ch = input[i..].chars().next().unwrap();
            i += ch.len_utf8();
        }
    }
    count
}

fn char_class(b: u8) -> u8 {
    if b.is_ascii_uppercase() {
        1
    } else if b.is_ascii_lowercase() {
        2
    } else if b.is_ascii_digit() {
        3
    } else {
        4
    }
}

#[test]
fn masks_short_header_credentials() {
    let report = redact_text(
        "X-API-Key: demo\nAuthorization: Bearer  test\nProxy-Authorization: Basic   YTpi ok",
    );
    assert_eq!(report.redacted, "X-API-Key: [redacted]\nAuthorization: Bearer  [redacted]\nProxy-Authorization: Basic   [redacted] ok");
    assert_eq!(report.secret_matches, 3);
    assert_eq!(redact_text(&report.redacted).secret_matches, 0);
    assert_eq!(
        redact_text("--api-key=demo").redacted,
        "--api-key=[redacted]"
    );
}
