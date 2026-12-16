//! Diagnostics from the manifest schema shared with the web packager.

use crate::preflight::{segment, Issues};
use serde_json::{Number, Value};
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::{LazyLock, OnceLock};

const SOURCE: &str = include_str!("../../../../tools/browser/app.schema.json");
static SCHEMA: LazyLock<Schema<'static>> =
    LazyLock::new(|| serde_json::from_str(SOURCE).expect("app schema"));

/// Keep every name for spelling suggestions, but parse each rule only on first use.
#[derive(serde::Deserialize)]
struct Schema<'a> {
    #[serde(borrow)]
    properties: BTreeMap<String, Rule<'a>>,
    #[serde(borrow, rename = "$defs")]
    definitions: BTreeMap<String, Rule<'a>>,
    #[serde(flatten)]
    root: Value,
}

#[derive(serde::Deserialize)]
#[serde(transparent)]
struct Rule<'a> {
    #[serde(borrow)]
    raw: &'a serde_json::value::RawValue,
    #[serde(skip)]
    parsed: OnceLock<Value>,
}

impl Rule<'_> {
    fn get(&self) -> &Value {
        self.parsed
            .get_or_init(|| serde_json::from_str(self.raw.get()).expect("app schema rule"))
    }
}

fn resolve(pointer: &str) -> Option<&'static Value> {
    let (rules, path) = if let Some(path) = pointer.strip_prefix("/properties/") {
        (&SCHEMA.properties, path)
    } else if let Some(path) = pointer.strip_prefix("/$defs/") {
        (&SCHEMA.definitions, path)
    } else {
        return SCHEMA.root.pointer(pointer);
    };
    let key = path.split('/').next()?;
    let name = key.replace("~1", "/").replace("~0", "~");
    rules.get(&name)?.get().pointer(&path[key.len()..])
}

pub(super) fn check(value: &Value, issues: &mut Issues<'_>) {
    validate(value, &SCHEMA.root, "", issues);
}

fn validate(value: &Value, node: &Value, at: &str, issues: &mut Issues<'_>) {
    if let Some(reference) = node["$ref"].as_str() {
        let target = resolve(reference.strip_prefix('#').expect("local schema reference"))
            .expect("schema reference resolves");
        return validate(value, target, at, issues);
    }
    for (keyword, exactly_one) in [("oneOf", true), ("anyOf", false)] {
        if let Some(forms) = node[keyword].as_array() {
            let matching: Vec<_> = forms.iter().filter(|form| fits_type(value, form)).collect();
            let matching = if let Some(kind) = value.get("kind") {
                let by_kind: Vec<_> = matching
                    .iter()
                    .copied()
                    .filter(|form| {
                        form.pointer("/properties/kind/enum")
                            .and_then(Value::as_array)
                            .is_some_and(|choices| choices.contains(kind))
                            || form.pointer("/properties/kind/const") == Some(kind)
                    })
                    .collect();
                if by_kind.is_empty() {
                    matching
                } else {
                    by_kind
                }
            } else {
                matching
            };
            let alternatives = matching
                .iter()
                .map(|form| {
                    let mut diagnostics = Vec::new();
                    validate(
                        value,
                        form,
                        at,
                        &mut Issues::new(issues.path, &mut diagnostics),
                    );
                    diagnostics
                })
                .collect::<Vec<_>>();
            if alternatives.iter().flatten().any(is_invalid_pattern) {
                issues.diagnostics.extend(
                    alternatives
                        .into_iter()
                        .flatten()
                        .filter(is_invalid_pattern),
                );
                return;
            }
            let accepted = alternatives
                .iter()
                .filter(|errors| errors.is_empty())
                .count();
            if accepted == 0 && alternatives.len() == 1 {
                issues
                    .diagnostics
                    .extend(alternatives.into_iter().flatten());
            } else if accepted == 0 || (exactly_one && accepted != 1) {
                issues.add(
                    "manifest-type",
                    at,
                    "Use a value allowed by the manifest schema.",
                );
            }
            return;
        }
    }
    if !fits_type(value, node) {
        let code = if node["x-manifest-value"] == true {
            "manifest-value"
        } else {
            "manifest-type"
        };
        issues.add(code, at, format!("Write a value of type {}.", node["type"]));
        return;
    }
    if let Some(allowed) = node.get("enum") {
        if !allowed
            .as_array()
            .is_some_and(|choices| choices.contains(value))
        {
            issues.add(
                "manifest-value",
                at,
                format!("Choose one of {allowed} instead of {value}."),
            );
        }
    }
    if let Some(required) = node.get("const") {
        if value != required {
            issues.add("manifest-value", at, format!("Use {required}."));
        }
    }
    if let Some(banned) = node.get("not") {
        let mut diagnostics = Vec::new();
        validate(
            value,
            banned,
            at,
            &mut Issues::new(issues.path, &mut diagnostics),
        );
        if diagnostics.is_empty() {
            issues.add(
                "manifest-value",
                at,
                "Use a value allowed by the manifest schema.",
            );
        } else {
            issues
                .diagnostics
                .extend(diagnostics.into_iter().filter(is_invalid_pattern));
        }
    }
    if let Some(text) = value.as_str() {
        let len = text.chars().count() as u64;
        if node["minLength"].as_u64().is_some_and(|min| len < min) {
            issues.add("manifest-value", at, "Write a longer string.");
        }
        if let Some(pattern) = node["pattern"].as_str() {
            match pattern_regex(pattern) {
                Ok(regex) if !regex.is_match(text) => {
                    let hint = node["x-hint"].as_str().unwrap_or("");
                    issues.add(
                        "manifest-value",
                        at,
                        format!("Write a string matching {pattern}. {hint}"),
                    );
                }
                Ok(_) => {}
                Err(error) => {
                    issues.add(
                        "manifest-value",
                        at,
                        format!("{PATTERN_REMEDY} {pattern}: {error}"),
                    );
                }
            }
        }
    }
    if let Value::Number(number) = value {
        let past = |bound: &str, side: Ordering| match &node[bound] {
            Value::Number(bound) => exact_cmp(number, bound) == Some(side),
            _ => false,
        };
        if past("minimum", Ordering::Less) || past("maximum", Ordering::Greater) {
            issues.add(
                "manifest-value",
                at,
                "Use a number within the manifest schema's range.",
            );
        }
    }
    if let Some(items) = value.as_array() {
        if node["minItems"]
            .as_u64()
            .is_some_and(|min| (items.len() as u64) < min)
        {
            issues.add("manifest-value", at, "Add the required array entries.");
        }
        if let Some(max) = node["maxItems"]
            .as_u64()
            .filter(|&max| items.len() as u64 > max)
        {
            issues.add(
                "manifest-value",
                at,
                format!("Use at most {max} array entries."),
            );
        }
        for (index, item) in items.iter().enumerate() {
            let at = format!("{at}/{index}");
            if node["uniqueItems"] == true && items[..index].contains(item) {
                issues.add(
                    "manifest-duplicate",
                    &at,
                    format!("Remove duplicate {item}."),
                );
            }
            if let Some(schema) = node.get("items") {
                validate(item, schema, &at, issues);
            }
        }
    }
    if let Some(object) = value.as_object() {
        let known = node["properties"].as_object();
        let top = at.is_empty().then(|| &SCHEMA.properties);
        if node["maxProperties"]
            .as_u64()
            .is_some_and(|max| object.len() as u64 > max)
        {
            issues.add("manifest-value", at, "Remove the excess object members.");
        }
        for key in node["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            if !object.contains_key(key) {
                issues.named(
                    "manifest-required",
                    format!("{at}/{}", segment(key)),
                    key,
                    format!("Add the required member `{key}`."),
                );
            }
        }
        for (key, member) in object {
            let pointer = format!("{at}/{}", segment(key));
            if let Some(names) = node.get("propertyNames") {
                validate(&Value::String(key.clone()), names, &pointer, issues);
            }
            if let Some(property) = top
                .and_then(|rules| rules.get(key))
                .map(Rule::get)
                .or_else(|| known?.get(key))
            {
                validate(member, property, &pointer, issues);
            } else if node["additionalProperties"] == false {
                issues.unknown(
                    key,
                    known
                        .into_iter()
                        .flat_map(|m| m.keys())
                        .chain(top.into_iter().flat_map(|m| m.keys()))
                        .map(String::as_str),
                    at,
                );
            } else if node["additionalProperties"].is_object() {
                validate(member, &node["additionalProperties"], &pointer, issues);
            }
        }
    }
}

/// Orders two JSON numbers by their values. An integer is compared as an integer, so a
/// bound such as `u64::MAX` and the integer after it, which share an `f64`, stay apart.
fn exact_cmp(a: &Number, b: &Number) -> Option<Ordering> {
    let integer = |n: &Number| n.as_i64().map(i128::from).or(n.as_u64().map(i128::from));
    // `as` saturates; a float beyond `i128` is beyond every integer a JSON number holds.
    let mixed = |float: f64, integer: i128| {
        let whole = float as i128;
        Some(
            whole
                .cmp(&integer)
                .then(float.partial_cmp(&(whole as f64))?),
        )
    };
    match (integer(a), integer(b)) {
        (Some(a), Some(b)) => Some(a.cmp(&b)),
        (None, Some(b)) => mixed(a.as_f64()?, b),
        (Some(a), None) => mixed(b.as_f64()?, a).map(Ordering::reverse),
        (None, None) => a.as_f64()?.partial_cmp(&b.as_f64()?),
    }
}

const PATTERN_REMEDY: &str = "Repair the manifest schema pattern";

fn is_invalid_pattern(issue: &crate::PreflightDiagnostic) -> bool {
    issue.remedy.starts_with(PATTERN_REMEDY)
}

struct Pattern {
    positive: regex::Regex,
    forbidden: Vec<regex::Regex>,
}

impl Pattern {
    fn is_match(&self, text: &str) -> bool {
        self.positive.is_match(text) && !self.forbidden.iter().any(|re| re.is_match(text))
    }
}

fn split_leading_negative_lookahead(rest: &str) -> Option<(&str, &str)> {
    let body = rest.strip_prefix("(?!")?;
    let mut depth = 1usize;
    let mut escaped = false;
    let mut in_class = false;
    for (index, byte) in body.bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if byte == b'\\' {
            escaped = true;
            continue;
        }
        if in_class {
            if byte == b']' {
                in_class = false;
            }
            continue;
        }
        match byte {
            b'[' => in_class = true,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&body[..index], &body[index + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

fn pattern_regex(pattern: &str) -> Result<Pattern, regex::Error> {
    let mut translated = String::new();
    let mut rest = pattern;
    while let Some((literal, escape)) = rest.split_once('\\') {
        translated.push_str(literal);
        translated.push('\\');
        if let Some(hex) = escape.strip_prefix('u').and_then(|tail| tail.get(..4)) {
            if hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                translated.push_str("u{");
                translated.push_str(hex);
                translated.push('}');
                rest = &escape[5..];
                continue;
            }
        }
        let Some(next) = escape.chars().next() else {
            rest = "";
            break;
        };
        translated.push(next);
        rest = &escape[next.len_utf8()..];
    }
    translated.push_str(rest);
    let translated = translated.replace(r"(?![\s\S])", r"\z");
    if let Some(mut anchored) = translated.strip_prefix('^') {
        let mut forbidden = Vec::new();
        while let Some((inner, tail)) = split_leading_negative_lookahead(anchored) {
            forbidden.push(regex::Regex::new(&format!("^(?:{inner})"))?);
            anchored = tail;
        }
        if !forbidden.is_empty() {
            return Ok(Pattern {
                positive: regex::Regex::new(&format!("^{anchored}"))?,
                forbidden,
            });
        }
    }
    Ok(Pattern {
        positive: regex::Regex::new(&translated)?,
        forbidden: Vec::new(),
    })
}

#[cfg(test)]
#[test]
fn lazy_rules_restore_the_complete_shared_schema() {
    let mut full = SCHEMA.root.clone();
    for (section, rules) in [
        ("properties", &SCHEMA.properties),
        ("$defs", &SCHEMA.definitions),
    ] {
        for key in rules.keys() {
            let path = format!("/{section}/{}", segment(key));
            full[section][key] = resolve(&path).unwrap().clone();
        }
    }
    assert_eq!(full, serde_json::from_str::<Value>(SOURCE).unwrap());
    let nested = "/properties/app/properties/id";
    assert_eq!(resolve(nested).unwrap(), full.pointer(nested).unwrap());
}

#[cfg(test)]
#[test]
fn an_invalid_negated_pattern_refuses_without_panicking() {
    let schema = serde_json::json!({"not":{"pattern":"["}});
    let mut errors = Vec::new();
    validate(
        &Value::String("value".into()),
        &schema,
        "/label",
        &mut Issues::new(std::path::Path::new("app.json"), &mut errors),
    );
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].code, "manifest-value");
    assert_eq!(errors[0].pointer, "/label");
    assert!(is_invalid_pattern(&errors[0]));
    assert!(pattern_regex(r"^\\u0041$").unwrap().is_match(r"\u0041"));
}

#[cfg(test)]
#[test]
fn every_app_schema_pattern_compiles_including_auth_secret_lookaheads() {
    fn visit(node: &Value) {
        if let Some(pattern) = node["pattern"].as_str() {
            pattern_regex(pattern).unwrap_or_else(|e| panic!("pattern {pattern} failed: {e}"));
        }
        if let Some(obj) = node.as_object() {
            for value in obj.values() {
                visit(value);
            }
        } else if let Some(arr) = node.as_array() {
            for value in arr {
                visit(value);
            }
        }
    }
    visit(&serde_json::from_str(SOURCE).unwrap());
    let secret =
        pattern_regex(r"^(?!exact\.presence\.)(?!\.+(?![\s\S]))[a-z0-9._-]{1,64}(?![\s\S])")
            .unwrap();
    assert!(secret.is_match("oauth-token"));
    assert!(secret.is_match("my.secret_1"));
    assert!(!secret.is_match("exact.presence.foo"));
    assert!(!secret.is_match("."));
    assert!(!secret.is_match(".."));
    assert!(!secret.is_match("oauth-token\n"));
}

/// `Manifest::read` applies the schema's `auth.callback` pattern and the manifest's own rules
/// together, so one could admit more than another unseen. Each answers the corpus alone: a
/// `callback` case by its shape, which the pattern and the rule both read, and a
/// `callback-query` case by the names in its query, which no pattern can decode and count.
#[cfg(test)]
#[test]
fn the_callback_pattern_and_the_manifest_rules_each_answer_the_corpus() {
    let pattern = resolve("/properties/auth/oneOf")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find_map(|kind| kind.pointer("/properties/callback/pattern")?.as_str())
        .expect("the PKCE callback pattern");
    let pattern = pattern_regex(pattern).unwrap();
    let cases: Vec<(String, bool, Value)> = serde_json::from_str(include_str!(
        "../../../tests/fixtures/account/pkce-cases.json"
    ))
    .unwrap();
    let (mut hosts, mut queries) = (0, 0);
    for (field, valid, callback) in &cases {
        let shape = match field.as_str() {
            "callback" => *valid,
            "callback-query" => true,
            _ => continue,
        };
        let callback = callback.as_str().unwrap();
        assert_eq!(pattern.is_match(callback), shape, "pattern: {callback:?}");
        assert_eq!(
            super::auth::callback_ok(callback),
            shape,
            "rule: {callback:?}"
        );
        if shape {
            let named = super::auth::callback_query(callback);
            assert_eq!(named.is_ok(), *valid, "query: {callback:?}: {named:?}");
        }
        hosts += usize::from(*valid && callback.contains("://"));
        queries += usize::from(!valid && field == "callback-query");
    }
    assert!(hosts > 0, "the corpus admits no callback with a host");
    assert!(queries > 0, "the corpus refuses no callback for its query");
}

#[cfg(test)]
#[test]
fn one_of_narrows_by_kind_for_field_level_auth_diagnostics() {
    let manifest = serde_json::json!({
        "name": "Account",
        "app": { "id": "test.account", "name": "Account" },
        "auth": {
            "kind": "oauth2-pkce",
            "issuer": "http://example.com",
            "authorizationEndpoint": "https://example.com/authorize",
            "tokenEndpoint": "https://example.com/token",
            "clientId": "client",
            "scopes": ["openid"],
            "callback": "com.example.app:/oauth",
            "secret": "auth.access_token",
            "extra": true
        }
    });
    let mut errors = Vec::new();
    check(
        &manifest,
        &mut Issues::new(std::path::Path::new("app.json"), &mut errors),
    );
    assert!(
        errors.iter().any(|e| e.pointer == "/auth/issuer"),
        "{errors:?}"
    );
    assert!(
        errors
            .iter()
            .any(|e| e.pointer == "/auth/extra" || e.code == "manifest-unknown"),
        "{errors:?}"
    );
    assert!(
        !errors
            .iter()
            .any(|e| e.pointer == "/auth" && e.code == "manifest-type"),
        "{errors:?}"
    );
}

fn fits_type(value: &Value, node: &Value) -> bool {
    let fits = |expected: &str| match expected {
        "array" => value.is_array(),
        "object" => value.is_object(),
        "boolean" => value.is_boolean(),
        "string" => value.is_string(),
        "integer" => value.as_f64().is_some_and(|n| n.fract() == 0.0),
        "number" => value.is_number(),
        "null" => value.is_null(),
        _ => unreachable!("unknown manifest schema type"),
    };
    match &node["type"] {
        Value::String(expected) => fits(expected),
        Value::Array(types) => types.iter().filter_map(Value::as_str).any(fits),
        _ => true,
    }
}

/// The keys the toolchain updater and trust enrollment write into a pinned app's `app.json`
/// (LLP 1172.025.001) pass the build's manifest check, and malformed ones are refused at their key.
#[cfg(test)]
#[test]
fn toolchain_receipts_written_by_the_updater_pass_and_malformed_ones_are_refused() {
    let receipt = |sequence: i64, signed_at: Value| {
        serde_json::json!({
            "sequence": sequence,
            "head_sha256": "b".repeat(64),
            "signed_at": signed_at,
        })
    };
    let manifest = |release: Value, verified: Value, migrated: Value| {
        serde_json::json!({
            "name": "Hello",
            "app": { "id": "com.exact.hello", "name": "Hello" },
            "toolchain": format!("sha256:{}", "a".repeat(64)),
            "toolchainRelease": release,
            "toolchainVerifiedRelease": verified,
            "toolchainTrustMigrated": migrated,
        })
    };
    let errors = |value: &Value| {
        let mut errors = Vec::new();
        check(
            value,
            &mut Issues::new(std::path::Path::new("app.json"), &mut errors),
        );
        errors
    };
    let written = manifest(
        receipt(1, 1_765_000_000.into()),
        receipt(2, 1_765_003_600.into()),
        true.into(),
    );
    assert!(errors(&written).is_empty(), "{:?}", errors(&written));
    let mut earlier = receipt(1, Value::Null);
    earlier.as_object_mut().unwrap().remove("signed_at");
    let earlier = manifest(earlier, receipt(2, 0.into()), false.into());
    assert!(errors(&earlier).is_empty(), "{:?}", errors(&earlier));
    let null = manifest(
        receipt(1, Value::Null),
        receipt(2, Value::Null),
        true.into(),
    );
    assert!(errors(&null).is_empty(), "{:?}", errors(&null));
    let mut extra = receipt(2, 1.into());
    extra["signature"] = "c".repeat(128).into();
    for (seed, pointer) in [
        (
            manifest(receipt(1, (-1).into()), receipt(2, 1.into()), true.into()),
            "/toolchainRelease/signed_at",
        ),
        (
            manifest(receipt(1, 1.into()), receipt(2, "1".into()), true.into()),
            "/toolchainVerifiedRelease/signed_at",
        ),
        (
            manifest(receipt(1, 1.5.into()), receipt(2, 1.into()), true.into()),
            "/toolchainRelease/signed_at",
        ),
        (
            manifest(receipt(1, 1.into()), receipt(0, 1.into()), true.into()),
            "/toolchainVerifiedRelease/sequence",
        ),
        (
            manifest(receipt(1, 1.into()), extra, true.into()),
            "/toolchainVerifiedRelease/signature",
        ),
        (
            manifest(receipt(1, 1.into()), receipt(2, 1.into()), "true".into()),
            "/toolchainTrustMigrated",
        ),
    ] {
        let found = errors(&seed);
        assert!(
            found.iter().any(|error| error.pointer == pointer),
            "{pointer} was not refused: {found:?}"
        );
    }
    // Read from the text, as a build reads it: u64's maximum and the next integer share an f64.
    let text = |sequence: &str, signed_at: &str| -> Value {
        let receipt = format!(
            r#"{{"sequence":{sequence},"head_sha256":"{}","signed_at":{signed_at}}}"#,
            "b".repeat(64)
        );
        serde_json::from_str(&format!(
            r#"{{"name":"Hello","app":{{"id":"com.exact.hello","name":"Hello"}},"toolchain":"sha256:{}","toolchainRelease":{receipt},"toolchainVerifiedRelease":{receipt}}}"#,
            "a".repeat(64)
        ))
        .unwrap()
    };
    let (max, over) = ("18446744073709551615", "18446744073709551616");
    assert!(
        errors(&text(max, max)).is_empty(),
        "{:?}",
        errors(&text(max, max))
    );
    for (sequence, signed_at, key) in [(over, max, "sequence"), (max, over, "signed_at")] {
        let found = errors(&text(sequence, signed_at));
        for receipt in ["toolchainRelease", "toolchainVerifiedRelease"] {
            let pointer = format!("/{receipt}/{key}");
            assert!(
                found
                    .iter()
                    .any(|error| error.pointer == pointer && error.code == "manifest-value"),
                "{pointer} {over} was not refused: {found:?}"
            );
        }
    }
}
