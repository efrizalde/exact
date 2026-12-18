//! The document owns metadata; embedded mounts never write it (LLP 1172.011 E14).
use crate::plan::Plan;
use exact_kernel_style::PropId;
use std::collections::BTreeSet;

pub(crate) fn field(id: PropId) -> Option<&'static str> {
    Some(match id {
        PropId::HeadTitle => "title",
        PropId::HeadDescription => "description",
        PropId::HeadStatus => "status",
        _ => return None,
    })
}
pub(crate) fn enabled(plan: &Plan) -> bool {
    plan.nodes
        .iter()
        .any(|n| n.node_type == exact_kernel_style::NodeType::Head as u8)
}
pub(crate) fn helper(plan: &Plan, census: &crate::census::Census) -> String {
    if patch_end(plan, census).is_empty() {
        return String::new();
    }
    format!(
        "const headDefault={};{}",
        crate::resource::quote(&census.title),
        crate::routes::select_template(
            include_str!("head.js"),
            "split-top",
            crate::routes::split::selected(plan),
        )
    )
}

pub(crate) fn patch_end(plan: &Plan, census: &crate::census::Census) -> &'static str {
    if enabled(plan) && census.fragment.is_none() {
        "if(parent===r)documentHead();"
    } else {
        ""
    }
}

pub(crate) fn simple_patch(
    plan: &Plan,
    template: &str,
    census: &crate::census::Census,
) -> Result<String, String> {
    crate::active::events::replace_once(template, "/*head.patch-end*/", patch_end(plan, census))
}
fn query_independent(plan: &Plan) -> bool {
    if !plan.resources.is_empty() || !plan.mutations.is_empty() {
        return false;
    }
    for (i, node) in plan
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.node_type == exact_kernel_style::NodeType::Head as u8)
    {
        let mut codes = node
            .bindings
            .iter()
            .map(|b| plan.binding(b).expr)
            .collect::<Vec<_>>();
        let mut parent = Some(exact_plan::NodesId(i as u32));
        while let Some(id) = parent {
            let node = plan.node(id);
            let mut arm = node.arm;
            while let Some(id) = arm {
                let region = plan.region(plan.arm(id).region);
                codes.extend([region.subject, region.key]);
                arm = region.arm;
            }
            parent = node.parent;
        }
        if codes
            .into_iter()
            .any(|c| crate::url_inputs::reads(plan, c, false).is_some())
        {
            return false;
        }
    }
    true
}

pub(crate) const DEFAULT_LIMIT: usize = 512;
pub(crate) const MAX_LIMIT: usize = 4096;

pub(crate) fn populate_cold_urls(
    plan: &Plan,
    manifest: &serde_json::Value,
    routes: &mut Vec<(String, String)>,
    shells: &BTreeSet<String>,
    table: &mut Vec<u8>,
) -> Result<(), (exact_diag::Id, String, &'static str)> {
    let limit = parse_closure_limit(manifest.get("web_closure_limit")).map_err(|why| {
        (
            crate::diagnostic::INPUT,
            why,
            "Set web_closure_limit to an integer between 1 and 4096",
        )
    })?;
    let mut known = KnownUrls::with_limit(plan, routes, shells, limit);
    cold_documents(plan, routes, table, &mut known).map_err(|why| {
        (
            crate::diagnostic::STATIC,
            why,
            "Provide a finite cold URL closure",
        )
    })?;
    entry_documents(plan, manifest.get("web_entries"), routes, table, &mut known).map_err(|why| {
        (
            crate::diagnostic::INPUT,
            why,
            "Declare canonical web_entries within the cold URL ceiling",
        )
    })
}

pub(crate) fn parse_closure_limit(value: Option<&serde_json::Value>) -> Result<usize, String> {
    let Some(value) = value else {
        return Ok(DEFAULT_LIMIT);
    };
    let n = value
        .as_u64()
        .ok_or_else(|| "web_closure_limit needs a positive integer".to_owned())?;
    let limit = usize::try_from(n).unwrap_or(usize::MAX);
    if (1..=MAX_LIMIT).contains(&limit) {
        Ok(limit)
    } else {
        Err(format!(
            "web_closure_limit must be between 1 and {MAX_LIMIT}"
        ))
    }
}

pub(crate) struct KnownUrls {
    seen: BTreeSet<String>,
    concrete: usize,
    limit: usize,
}

impl KnownUrls {
    #[cfg(test)]
    pub(crate) fn new(
        plan: &Plan,
        documents: &[(String, String)],
        shells: &BTreeSet<String>,
    ) -> Self {
        Self::with_limit(plan, documents, shells, DEFAULT_LIMIT)
    }

    pub(crate) fn with_limit(
        plan: &Plan,
        documents: &[(String, String)],
        shells: &BTreeSet<String>,
        limit: usize,
    ) -> Self {
        let static_enumerated = crate::static_pages::enumerated_urls(plan)
            .unwrap_or_default()
            .into_iter()
            .collect::<BTreeSet<_>>();
        let literal_count = documents
            .iter()
            .filter(|(url, file)| {
                file != "404.html" && !shells.contains(file) && !static_enumerated.contains(url)
            })
            .count();
        Self {
            seen: documents.iter().map(|(url, _)| url.clone()).collect(),
            concrete: literal_count,
            limit,
        }
    }

    fn check(&self, count: usize) -> Result<(), String> {
        let limit = self.limit;
        (count <= limit).then_some(()).ok_or_else(|| {
            format!("Cold document URL closure exceeds {limit} URLs; reduce its build-time closure")
        })
    }

    fn insert(&mut self, url: &str) -> Result<bool, String> {
        if self.seen.contains(url) {
            return Ok(false);
        }
        self.check(self.concrete + 1)?;
        self.concrete += 1;
        self.seen.insert(url.into());
        Ok(true)
    }
}

/// Explicit cold entries complement URLs discovered from visible links.
pub(crate) fn entry_documents(
    plan: &Plan,
    entries: Option<&serde_json::Value>,
    documents: &mut Vec<(String, String)>,
    table: &mut Vec<u8>,
    known: &mut KnownUrls,
) -> Result<(), String> {
    let Some(entries) = entries else {
        return Ok(());
    };
    let entries = entries
        .as_array()
        .ok_or("web_entries needs an array of URLs")?;
    let mut rows: Vec<serde_json::Value> =
        serde_json::from_slice(table).map_err(|e| e.to_string())?;
    for value in entries {
        let url = value.as_str().ok_or("web_entries needs URL strings")?;
        if crate::routes::address(plan, url)? != url {
            return Err(format!("Noncanonical web entry {url}"));
        }
        if !known.insert(url)? {
            continue;
        }
        let file = format!("head/{}.html", documents.len());
        rows.insert(
            0,
            serde_json::json!({"url":url,"document":file,"head_path":false}),
        );
        documents.push((url.into(), file));
    }
    *table = serde_json::to_vec(&rows).unwrap();
    Ok(())
}

/// Known links are cold entries too; a parameter shell cannot supply their head.
pub(crate) fn cold_documents(
    plan: &Plan,
    documents: &mut Vec<(String, String)>,
    table: &mut Vec<u8>,
    known: &mut KnownUrls,
) -> Result<(), String> {
    if !enabled(plan) {
        return Ok(());
    }
    known.check(known.concrete)?;
    let mut rows: Vec<serde_json::Value> = serde_json::from_slice(table)
        .map_err(|e| format!("Read the route table before publishing heads: {e}"))?;
    let path_heads = query_independent(plan);
    let mut at = 0;
    while at < documents.len() {
        let runner = plan.boot(&documents[at].0).map_err(|d| d.message)?;
        let mut targets = std::collections::BTreeSet::new();
        for id in runner.visible_views(|_, _| false) {
            let node = runner
                .view_node(id)
                .ok_or("A cold document lost its node")?;
            if let Some(raw) = node.props.str(PropId::Href) {
                let target = raw.split('#').next().unwrap();
                if target.starts_with('/') && !target.starts_with("//") {
                    targets.insert(crate::routes::href(plan, target)?);
                }
            }
        }
        drop(runner);
        for url in targets {
            if known.insert(&url)? {
                let file = format!("head/{}.html", documents.len());
                rows.insert(0, serde_json::json!({"url":url,"document":file,"head_path":path_heads&&!url.contains('?')}));
                documents.push((url, file));
            }
        }
        at += 1;
    }
    *table = serde_json::to_vec(&rows)
        .map_err(|e| format!("Write the cold document route table: {e}"))?;
    Ok(())
}

/// Apply authored document HTTP statuses onto `routes.json` (or return standalone statuses).
pub(crate) fn apply_statuses(
    files: &mut std::collections::BTreeMap<String, Vec<u8>>,
    mut statuses: std::collections::BTreeMap<String, u16>,
) -> Result<std::collections::BTreeMap<String, u16>, String> {
    if !files.contains_key("routes.json") {
        return Ok(statuses);
    }
    if !statuses.is_empty() {
        if let Some(bytes) = files.get_mut("routes.json") {
            let mut rows: serde_json::Value =
                serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
            if let Some(rows) = rows.as_array_mut() {
                if let Some(status) = statuses.get("404.html") {
                    rows.push(
                        serde_json::json!({"notfound":true,"document":"404.html","status":status}),
                    );
                }
                for row in rows {
                    if row.get("redirect").is_none() {
                        if let Some(status) = row["document"].as_str().and_then(|f| statuses.get(f))
                        {
                            row["status"] = serde_json::json!(status);
                        }
                    }
                }
            }
            *bytes = serde_json::to_vec(&rows).unwrap();
        }
        statuses.clear();
    }
    Ok(statuses)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn declared_samples_leave_room_for_explicit_cold_entries() {
        use std::{fmt::Write, fs};
        let dir = tempfile::tempdir().unwrap();
        let mut source = String::from("routes nav\n  home \"/\" render=build\n");
        for i in 0..63 {
            writeln!(source, "  item{i} \"/items{i}/:id\" render=request").unwrap();
        }
        source.push_str("component App\n  view\n    column\n      head title=\"Catalog\"\n      text top(nav).url\n");
        let app = dir.path().join("app");
        fs::create_dir(&app).unwrap();
        fs::write(app.join("app.contract"), source).unwrap();
        fs::write(app.join("app.json"), r#"{"name":"Catalog","app":{"id":"dev.exact.catalog","name":"Catalog"},"web_entries":["/items0/concrete"]}"#).unwrap();
        let out = dir.path().join("out");
        let built = crate::build_unmeasured(&crate::Build {
            app,
            out: out.clone(),
            development: false,
            fragment: None,
        });
        assert_eq!(built.exit_code, 0, "{:?}", built.findings);
        let rows: Vec<serde_json::Value> =
            serde_json::from_slice(&fs::read(out.join("routes.json")).unwrap()).unwrap();
        let entry = rows
            .iter()
            .find(|row| row["url"] == "/items0/concrete")
            .unwrap();
        let html = fs::read_to_string(out.join(entry["document"].as_str().unwrap())).unwrap();
        assert!(html.contains(">/items0/concrete<"));
    }

    #[test]
    fn seeded_head_hooks_refuse_missing_and_duplicate_anchors() {
        let plan = contract::compile_path(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/root-head.contract")
                .as_path(),
        )
        .unwrap();
        let plan = crate::plan::Plan::new(&plan);
        let census = crate::census::Census::default();
        let anchor = "/*head.patch-end*/";
        let template = crate::resource::RUNTIME;
        assert!(simple_patch(&plan, template, &census)
            .unwrap()
            .contains("if(parent===r)documentHead();"));
        for replacement in [String::new(), anchor.repeat(2)] {
            assert!(
                simple_patch(&plan, &template.replace(anchor, &replacement), &census)
                    .unwrap_err()
                    .contains(anchor)
            );
        }
    }
}

#[test]
fn authored_notfound_does_not_spend_a_concrete_url() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir(&app).unwrap();
    std::fs::write(
        app.join("app.contract"),
        "routes nav\n  home \"/\" render=build\n  item \"/items/:id\" render=request\n  notfound render=build\ncomponent App\n  view\n    text top(nav).name\n",
    )
    .unwrap();
    for (count, development) in [(63, false), (64, false), (63, true)] {
        let entries = (0..count)
            .map(|i| format!("/items/{i}"))
            .collect::<Vec<_>>();
        std::fs::write(
            app.join("app.json"),
            serde_json::json!({
                "name": "Entry budget",
                "app": {"id": "dev.exact.entry-budget", "name": "Entry budget"},
                "web_closure_limit": 64,
                "web_entries": entries,
            })
            .to_string(),
        )
        .unwrap();
        let out = dir.path().join(format!("{count}-{development}"));
        let result = crate::build_unmeasured(&crate::Build {
            app: app.clone(),
            out: out.clone(),
            development,
            fragment: None,
        });
        if count == 64 {
            assert_ne!(result.exit_code, 0);
            assert!(result
                .findings
                .iter()
                .any(|d| d.message.contains("exceeds 64 URLs")));
            assert!(!out.exists());
        } else {
            assert_eq!(result.exit_code, 0, "{:?}", result.findings);
            let rows: Vec<serde_json::Value> =
                serde_json::from_slice(&std::fs::read(out.join("routes.json")).unwrap()).unwrap();
            assert_eq!(
                rows.iter().filter(|row| row["url"].is_string()).count(),
                count
            );
            assert!(out.join("404.html").is_file());
        }
    }
}

#[test]
fn seeded_cold_entry_declarations_refuse_invalid_urls_and_growth() {
    let compiled=contract::compile("routes nav\n  home \"/\" render=build\n  away \"/away\" render=build\ncomponent App\n  view\n    text top(nav).name\n").unwrap();
    let plan = Plan::new(&compiled);
    let entries = serde_json::json!(["/away"]);
    let mut docs = vec![("/".into(), "index.html".into())];
    let mut table = b"[]".to_vec();
    let mut known = KnownUrls::new(&plan, &docs, &BTreeSet::new());
    entry_documents(&plan, Some(&entries), &mut docs, &mut table, &mut known).unwrap();
    assert_eq!(docs.len(), 2);
    for value in [
        serde_json::json!({}),
        serde_json::json!([false]),
        serde_json::json!(["/%61way"]),
    ] {
        assert!(entry_documents(
            &plan,
            Some(&value),
            &mut docs.clone(),
            &mut table.clone(),
            &mut known
        )
        .is_err());
    }
    let mut full = (0..DEFAULT_LIMIT)
        .map(|i| (format!("/entry-{i}"), format!("entry-{i}.html")))
        .collect::<Vec<_>>();
    let mut known = KnownUrls::new(&plan, &full, &BTreeSet::new());
    assert!(entry_documents(&plan, Some(&entries), &mut full, &mut table, &mut known).is_err());
}

#[test]
fn seeded_closure_limit_default_512_and_override() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    std::fs::create_dir(&app).unwrap();
    let mut links = String::new();
    for i in 0..70 {
        links.push_str(&format!(
            "        link href=\"/items/{i}\"\n          text \"Item {i}\"\n"
        ));
    }
    let src = format!(
        "routes nav\n  home \"/\" render=build\n  item \"/items/:id\" render=request\ncomponent App\n  view\n    column\n      head title=`Catalog ${{top(nav).url}}`\n      if top(nav).name == \"home\"\n{links}      if top(nav).name == \"item\"\n        text top(nav).params.id\n"
    );
    std::fs::write(app.join("app.contract"), src).unwrap();

    // 1. 70-link static catalog builds under the default 512 ceiling.
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Catalog","app":{"id":"dev.exact.catalog70","name":"Catalog"}}"#,
    )
    .unwrap();
    let out_ok = dir.path().join("ok");
    let ok = crate::build_unmeasured(&crate::Build {
        app: app.clone(),
        out: out_ok,
        development: false,
        fragment: None,
    });
    assert_eq!(ok.exit_code, 0, "{:?}", ok.findings);

    // 2. Explicit web_closure_limit: 5 refuses the 70-link catalog loudly.
    std::fs::write(
        app.join("app.json"),
        r#"{"name":"Catalog","app":{"id":"dev.exact.catalog70","name":"Catalog"},"web_closure_limit":5}"#,
    )
    .unwrap();
    let low = crate::build_unmeasured(&crate::Build {
        app: app.clone(),
        out: dir.path().join("low"),
        development: false,
        fragment: None,
    });
    assert_ne!(low.exit_code, 0);
    assert!(
        low.findings
            .iter()
            .any(|d| d.message.contains("exceeds 5 URLs")),
        "{:?}",
        low.findings
    );

    // 3. Out-of-range or non-integer web_closure_limit refuses with INPUT diagnostic.
    for bad in [
        serde_json::json!(0),
        serde_json::json!(4097),
        serde_json::json!("bad"),
    ] {
        assert!(parse_closure_limit(Some(&bad)).is_err(), "{bad}");
    }
    assert_eq!(
        parse_closure_limit(Some(&serde_json::json!(4096))).unwrap(),
        4096
    );
}
