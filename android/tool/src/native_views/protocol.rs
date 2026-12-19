//! App navigation receives a separate VIEW filter for every validated custom scheme.
use crate::Result;
use std::collections::BTreeMap;
use std::path::Path;

pub(super) fn literal(s: &str) -> Result<String> {
    serde_json::to_string(s)
        .map(|quoted| quoted.replace('$', "\\$"))
        .map_err(|e| e.to_string())
}

pub(crate) fn validate(plan: &exact_plan::Plan, routes: &BTreeMap<String, String>) -> Result<()> {
    for (scheme, template) in routes {
        // The activity percent-encodes the complete external URI before opening the app URL.
        let url = template.replace("%s", &format!("{scheme}%3A%2F%2Fexample%2Fitem%3Fx%3D1"));
        exact_core_route::canonical_url(plan, Some(&url)).map_err(|e| {
            format!("app.json protocol_handlers: {scheme} cannot open {template}: {e}. Declare the destination route and its query parameters in the app.")
        })?;
    }
    Ok(())
}

pub(super) fn stage(
    dir: &Path,
    manifest: String,
    routes: &BTreeMap<String, String>,
) -> Result<String> {
    if routes.is_empty() {
        return Ok(manifest);
    }
    let mut kotlin = String::from("package exact.android\n\ninternal fun exactProtocolTemplate(scheme: String): String? = when (scheme) {\n");
    let mut filters = String::new();
    for (scheme, url) in routes {
        kotlin.push_str(&format!("    {} -> {}\n", literal(scheme)?, literal(url)?));
        filters.push_str(&format!(
            r#"            <intent-filter>
                <action android:name="android.intent.action.VIEW" />
                <category android:name="android.intent.category.DEFAULT" />
                <category android:name="android.intent.category.BROWSABLE" />
                <data android:scheme="{scheme}" />
            </intent-filter>
"#
        ));
    }
    kotlin.push_str("    else -> null\n}\n");
    super::write(dir, "ExactProtocol.kt", &kotlin)?;
    let close = "        </activity>";
    if manifest.matches(close).count() != 1 {
        return Err("Android protocol handlers require one launch activity".into());
    }
    Ok(manifest.replace(close, &format!("{filters}{close}")))
}

fn quoted(value: &str) -> Option<&str> {
    value.strip_prefix('"')?.split_once('"').map(|(v, _)| v)
}

// The pinned aapt2 emits direct filter children indented by four spaces and
// platform attributes by another two. Each child must have just one attribute.
fn child<'a>(row: &[&'a str]) -> Option<(&'a str, &'a str)> {
    let tag = row
        .first()?
        .strip_prefix("                  E: ")?
        .split_once(' ')?
        .0;
    let attr = row
        .get(1)?
        .strip_prefix("                    A: http://schemas.android.com/apk/res/android:")?;
    let field = if tag == "data" {
        "scheme(0x01010027)="
    } else {
        "name(0x01010003)="
    };
    Some((tag, quoted(attr.strip_prefix(field)?)?))
}

pub(crate) fn verify(
    tree: &str,
    activity: &str,
    mut routes: BTreeMap<String, String>,
) -> Result<()> {
    const ACTIVITY: &str = "          E: activity ";
    let invalid = "unexpected Android protocol intent filter in packaged manifest";
    if !routes.is_empty() {
        let name = crate::verify::attribute(tree, ACTIVITY, "name(0x01010003)");
        let exported = crate::verify::attribute(tree, ACTIVITY, "exported(0x01010010)");
        if !matches!(name.as_deref(),Some([value]) if quoted(value)==Some(activity))
            || exported != Some(vec!["true"])
        {
            return Err("Android protocol filters require the exported launch activity".into());
        }
    }

    let mut lines = tree.lines().peekable();
    let mut in_activity = false;
    while let Some(line) = lines.next() {
        let element = line.trim_start();
        if element.starts_with("E: ") && line.len() - element.len() <= 10 {
            in_activity = line.starts_with(ACTIVITY);
        }
        if !element.starts_with("E: intent-filter ") {
            continue;
        }
        if !in_activity || !line.starts_with("              E: intent-filter ") {
            return Err(invalid.into());
        }
        let mut body = Vec::new();
        while lines
            .peek()
            .is_some_and(|row| row.starts_with("               "))
        {
            body.push(lines.next().unwrap());
        }
        let tags = body
            .chunks(2)
            .map(child)
            .collect::<Option<Vec<_>>>()
            .ok_or(invalid)?;
        match tags.as_slice() {
            [("action", "android.intent.action.MAIN"), ("category", "android.intent.category.LAUNCHER")] => {
                ()
            }
            [("action", "android.intent.action.VIEW"), ("category", "android.intent.category.DEFAULT"), ("category", "android.intent.category.BROWSABLE"), ("data", scheme)]
                if routes.remove(*scheme).is_some() =>
            {
                ()
            }
            _ => return Err(invalid.into()),
        }
    }
    if let Some(scheme) = routes.keys().next() {
        return Err(format!("packaged Android manifest lacks protocol {scheme}"));
    }
    Ok(())
}

#[test]
fn seeded_kotlin_template_literal_escapes_quoted_interpolation() {
    assert_eq!(
        literal(r#"/next?label="$value"&path=\x&url=%s"#).unwrap(),
        r#""/next?label=\"\$value\"&path=\\x&url=%s""#
    );
}
