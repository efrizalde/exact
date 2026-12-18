use crate::diagnostic::{refusal, IO};
use crate::output_measure::{brotli_bytes, measure_brotli_parallel, Measure};
use crate::plan::Plan;
use crate::projection::{escape, Page};
use exact_diag::Diagnostic;
use exact_op::{Artifact, Outcome};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::OpenOptions,
    io::Write,
    path::Path,
};

// Normal declarations in the first layer yield to authored table collapse.
// Important declarations there keep later layers from delaying the clip.
macro_rules! cover {
    ($panel:literal) => {
        concat!(
            r#"@layer{:where([data-route-pane=""][inert]){visibility:hidden}"#,
            "[data-route-pane]{transition-behavior:normal!important}",
            r#"[data-route-pane=""][inert]{clip-path:polygon(0 0)!important}"#,
            $panel,
            "}"
        )
    };
}
const COVERING_CSS: &str = cover!("");
const TABPANEL_COVERING_CSS: &str = cover!(
    r#"[role=tabpanel]:has(>[data-route-pane=""][inert]):not(:has(>[data-route-pane]:not([data-route-pane=""][inert]))){pointer-events:none!important}"#
);
pub(crate) const DOCUMENT_END: &str = "</body></html>";

pub(crate) fn plan_has_tabpanel(plan: &Plan) -> bool {
    *plan
        .facts
        .has_tabpanel
        .get_or_init(|| (0..plan.nodes.len()).any(|site| is_tabpanel(plan, site)))
}

pub(crate) fn plan_has_inert(plan: &Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == exact_plan::BindingKind::Prop && b.id == exact_kernel_style::PropId::Inert as u16
    })
}

// Cancelling an inherited transition can start another one level down.
// Count descendants only when a second pass is necessary.
const PANE_INPUT: &str = "for(let c=1,k=0,n=1;c&&k<=n;k++){c=0;\
for(const a of node.getAnimations?.({subtree:true})||[])\
if(a.transitionProperty==='interactivity'||a.transitionProperty==='pointer-events'){a.cancel();c++;}\
if(c&&!k)n=node.querySelectorAll?.('*').length||0;}";
const PANEL_INPUT: &str = "if(node.parentElement?.getAttribute?.('role')==='tabpanel')\
for(const a of node.parentElement.getAnimations?.()||[])\
if(a.transitionProperty==='pointer-events'||a.transitionProperty==='interactivity')a.cancel();";

pub(crate) fn split_input_js(plan: &Plan) -> String {
    let tab = plan_has_tabpanel(plan).then_some(PANEL_INPUT).unwrap_or("");
    format!("function routeSettleInput(node){{{tab}{PANE_INPUT}}}")
}

pub(crate) fn inert_patch(plan: &Plan, control_end: bool, split: bool) -> (&'static str, String) {
    let has_tabpanel = plan_has_tabpanel(plan);
    let has_inert = plan_has_inert(plan);
    let (tab, snap) = if split {
        ("", "routeSettleInput(node);")
    } else {
        (if has_tabpanel { PANEL_INPUT } else { "" }, PANE_INPUT)
    };
    let end = control_end
        .then_some("if(node.inert)controlInside(node,controlEnd);")
        .unwrap_or("");
    if has_tabpanel && has_inert && !split {
        let guard = "if(name==='inert'&&row.inert!==undefined)continue;if(name==='data-route-pane'&&node._cov===undefined)node._cov=node.getAttribute(name)==='';";
        let patch = format!(
            "if(row.inert!==undefined){{\
             const cov=!!row.inert,inert=cov||row.attrs.inert==='',\
             flip=node.inert!==inert,cf=node._cov!==undefined&&node._cov!==cov;\
             node._cov=cov;if(flip)node.inert=inert;\
             if(flip||cf){{{tab}}}if(flip){{{snap}{end}}}}}"
        );
        return (guard, patch);
    }
    let (guard, expr) = if has_inert {
        (
            "if(name==='inert'&&row.inert!==undefined)continue;",
            "!!row.inert||row.attrs.inert===''",
        )
    } else {
        ("", "!!row.inert")
    };
    let patch = format!("if(row.inert!==undefined){{const inert={expr};if(node.inert!==inert){{node.inert=inert;{tab}{snap}{end}}}}}");
    (guard, patch)
}

pub(crate) fn is_tabpanel(plan: &Plan, site: usize) -> bool {
    crate::projection::props::literal(plan, site, exact_kernel_style::PropId::AccessibilityRole)
        .is_some_and(|role| role == "tabpanel")
}

pub(crate) fn covering_css(tabpanel: bool) -> &'static str {
    if tabpanel {
        TABPANEL_COVERING_CSS
    } else {
        COVERING_CSS
    }
}

pub(crate) fn covering_script_if(needed: bool, tabpanel: bool) -> String {
    match (needed, tabpanel) {
        (false, _) => String::new(),
        (true, true) => format!("document.head.insertAdjacentHTML('afterbegin','<style>{TABPANEL_COVERING_CSS}</style>');"),
        (true, false) => format!("document.head.insertAdjacentHTML('afterbegin','<style>{COVERING_CSS}</style>');"),
    }
}

pub(crate) fn append_scheme(css: &mut String, scheme: &str) {
    use std::fmt::Write;
    write!(css, "html{{color-scheme:{scheme}}}").expect("writing CSS into a string");
}

const DOCUMENT_BASE_CSS: &str = "body{margin:0;font:1rem system-ui,sans-serif}";

pub(crate) fn document_sheet(css: &str) -> String {
    format!("{css}{DOCUMENT_BASE_CSS}")
}

/// The shell runs the same classic script at the same position for every visit.
pub(crate) fn cache_session(page: &mut Page, files: &mut BTreeMap<String, Vec<u8>>) {
    let Some(script) = page
        .activation
        .strip_prefix("<script>")
        .and_then(|s| s.strip_suffix("</script>"))
        .filter(|s| !s.contains("</script>"))
    else {
        return;
    };
    let digest = format!("{:x}", Sha256::digest(script.as_bytes()));
    let file = format!("assets/session.{}.js", &digest[..12]);
    files.insert(file.clone(), script.as_bytes().to_vec());
    page.html.truncate(page.html.len() - page.activation.len());
    page.activation = format!(r#"<script src="/{file}"></script>"#);
    page.html.push_str(&page.activation);
}

pub(crate) fn open_document(
    title: &str,
    lang: &str,
    page: &Page,
    styles: (&str, &str, &str),
    viewport: &str,
    editable_sheet: bool,
) -> String {
    let (order, css, sizes) = styles;
    let editable = if editable_sheet {
        " data-exact-edit-sheet"
    } else {
        ""
    };
    let mode = crate::window_mode::attribute(&page.root_mode);
    let title = page.head.title.as_deref().unwrap_or(title);
    let description = if let Some(text) = &page.head.description {
        let text = escape(text);
        format!(r#"<meta name="description" content="{text}">"#)
    } else {
        String::new()
    };
    let launch = &page.request_head.html;
    let (markup, scripts) = if launch.is_empty() {
        (page.html.as_str(), "")
    } else {
        // Projection appends these two fields after the rendered markup.
        page.html
            .split_at(page.html.len() - page.shape_data.len() - page.activation.len())
    };
    let css = crate::sanitize::escape_inline_style(css);
    let preconnect = &page.request_head.preconnect;
    let preloads: String = page
        .hero_preloads
        .iter()
        .map(|href| {
            format!(
                r#"<link rel="preload" as="image" href="{}" fetchpriority="high">"#,
                escape(href)
            )
        })
        .collect();
    // Preserve comparison operators in the media prelude. Only raw-text
    // terminators need escaping in the generated size sheet.
    let sizes = if sizes.is_empty() {
        String::new()
    } else {
        format!(
            "<style>{}</style>",
            crate::sanitize::escape_inline_style(sizes)
        )
    };
    let app_head = &page.app_head;
    let root = if !app_head.is_empty() && !markup.contains(r#" id="exact-root""#) {
        r#" id="exact-root""#
    } else {
        ""
    };
    let icon = if app_head.contains(r#"<link rel="icon""#) {
        ""
    } else {
        r#"<link rel="icon" href="data:,">"#
    };
    format!("<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><title>{}</title><meta name=\"viewport\" content=\"width=device-width,initial-scale=1{viewport}\">{icon}{preconnect}{preloads}{order}<style{editable}>{css}{DOCUMENT_BASE_CSS}</style>{sizes}{description}{}{app_head}</head><body{mode}{root}>{markup}{launch}{scripts}", escape(lang), escape(title), page.host_head)
}

#[cfg(test)]
pub(crate) fn publish(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
) -> Result<Outcome, Box<Diagnostic>> {
    publish_with_measure(out, files, Measure::ExactBrotli)
}

#[cfg(test)]
pub(crate) fn publish_with_measure(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
    measure: Measure,
) -> Result<Outcome, Box<Diagnostic>> {
    publish_recorded(out, files, None, &mut Default::default(), measure)
}

/// The name a case-insensitive filesystem that ignores canonical Unicode equivalence
/// compares: the canonical caseless key, NFD(case fold(NFD(name))).
pub(crate) fn folded(name: &str) -> String {
    if name.is_ascii() {
        return name.to_ascii_lowercase();
    }
    let nfd = icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let fold = icu_casemap::CaseMapper::new();
    nfd.normalize(&fold.fold_string(&nfd.normalize(name)))
        .into_owned()
}

fn overlap(previous: &str, name: &str) -> Box<Diagnostic> {
    Box::new(refusal(
        crate::diagnostic::INPUT,
        format!("Publication paths overlap: {previous} and {name}"),
        "Choose output paths that differ on a case-insensitive filesystem",
    ))
}

/// Check before generated documents enter the file map or reach staging.
pub(crate) fn check_document_assets(
    documents: &[(String, String)],
    assets: &crate::assets::Cache,
) -> Result<(), Box<Diagnostic>> {
    let mut keys: BTreeMap<_, _> = BTreeMap::new();
    for (authored, fp) in assets {
        keys.insert(folded(authored), authored.as_str());
        keys.insert(folded(&fp.published_path), fp.published_path.as_str());
    }
    for (_, doc) in documents {
        let fdoc = folded(doc);
        if let Some(file) = keys.get(&fdoc) {
            return Err(refusal(
                crate::diagnostic::INPUT,
                format!("Generated document overlaps referenced asset {file}"),
                "Move the asset or choose a route with a different output path",
            )
            .into());
        }
        // Also refuse routes whose directory prefix collides with any authored asset file name.
        for (end, _) in fdoc.match_indices('/') {
            if let Some(previous) = keys.get(&fdoc[..end]) {
                return Err(overlap(previous, doc));
            }
        }
    }
    Ok(())
}

pub(crate) fn publish_recorded(
    out: &Path,
    files: BTreeMap<String, Vec<u8>>,
    receipt: Option<crate::build_record::Receipt>,
    assets: &mut crate::assets::Cache,
    measure: Measure,
) -> Result<Outcome, Box<Diagnostic>> {
    let mut assets: BTreeMap<_, _> = assets
        .values_mut()
        .map(|fp| (fp.published_path.clone(), fp))
        .collect();
    let names: BTreeSet<_> = files.keys().chain(assets.keys()).cloned().collect();
    let mut keys = BTreeMap::new();

    for name in &names {
        if let Some(previous) = keys.insert(folded(name), name) {
            return Err(overlap(previous, name));
        }
    }
    for (path, name) in &keys {
        for (end, _) in path.match_indices('/') {
            if let Some(previous) = keys.get(&path[..end]) {
                return Err(overlap(previous, name));
            }
        }
    }
    if out.exists() {
        return Err(refusal(
            IO,
            "Output already exists; a build cannot erase unrelated files",
            "Choose a new output destination",
        )
        .into());
    }
    let parent = out
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).map_err(|e| {
        refusal(
            IO,
            format!("Cannot create output parent: {e}"),
            "Choose a writable output parent directory",
        )
    })?;
    let mut stage = tempfile::Builder::new()
        .prefix(".exact-site-")
        .tempdir_in(parent)
        .map_err(|e| {
            refusal(
                IO,
                format!("Cannot create staging directory: {e}"),
                "Choose a writable output parent",
            )
        })?;
    // Pre-hash all in-memory artifacts and deduplicate distinct blobs so
    // ExactBrotli runs in parallel across distinct digests while RawOnly
    // skips Brotli compression altogether (`LLP 1243.001` D1).
    let mut revisions: BTreeMap<&str, String> = BTreeMap::new();
    let mut distinct_blobs: BTreeMap<String, &[u8]> = BTreeMap::new();
    for (name, bytes) in &files {
        let revision = assets.get(name).map_or_else(
            || format!("{:x}", Sha256::digest(bytes)),
            |asset| asset.digest.clone(),
        );
        if measure == Measure::ExactBrotli {
            distinct_blobs.entry(revision.clone()).or_insert(bytes);
        }
        revisions.insert(name, revision);
    }
    let (compressed, compression_bytes) = match measure {
        Measure::ExactBrotli => measure_brotli_parallel(distinct_blobs.into_iter().collect())?,
        Measure::RawOnly => (BTreeMap::new(), 0),
    };
    #[cfg(not(test))]
    let _ = compression_bytes;
    let mut artifacts = Vec::new();
    let mut measured = Vec::new();
    for name in &names {
        let path = stage.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).map_err(|e| {
            refusal(
                IO,
                format!("Cannot create artifact directory: {e}"),
                "Restore write access to the output parent and retry",
            )
        })?;
        let write_refusal = |e| {
            refusal(
                IO,
                format!("Cannot write artifact {name}: {e}"),
                "Restore output write access and free disk space, then retry",
            )
        };
        let published = out.join(name);
        let asset = assets.get_mut(name);
        let (raw, brotli, revision) = if let Some(bytes) = files.get(name) {
            let revision = revisions
                .remove(name.as_str())
                .expect("precomputed revision for in-memory file");
            let brotli = (measure == Measure::ExactBrotli).then(|| compressed[&revision]);
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .and_then(|mut file| file.write_all(bytes))
                .map_err(write_refusal)?;
            (bytes.len() as u64, brotli, revision)
        } else {
            let asset = asset
                .as_ref()
                .expect("only a retained asset can lack file bytes");
            let (raw, cached_brotli) = asset.reuse(&path).map_err(write_refusal)?;
            let brotli = match (measure, cached_brotli) {
                (Measure::RawOnly, _) => None,
                (_, Some(size)) => Some(size),
                (_, None) => Some(brotli_bytes(&std::fs::read(&path).map_err(write_refusal)?)?),
            };
            (raw, brotli, asset.digest.clone())
        };
        if let Some(asset) = asset {
            asset
                .installed(&path, published.clone(), brotli)
                .map_err(write_refusal)?;
        }
        artifacts.push(Artifact {
            path: published.to_string_lossy().into_owned(),
            revision,
            bytes: raw,
        });
        let entry = match brotli {
            Some(b) => json!({"file": name, "raw": raw, "brotli": b}),
            None => json!({"file": name, "raw": raw}),
        };
        measured.push(entry);
    }
    let mut receipt = receipt.map(|r| r.stage(out, stage.path())).transpose()?;
    std::fs::rename(stage.path(), out).map_err(|e| {
        refusal(
            IO,
            format!("Cannot publish staging directory: {e}"),
            "Choose a new output destination in a writable parent and retry",
        )
    })?;
    stage.disable_cleanup(true);
    if let Some(receipt) = &mut receipt {
        receipt.disable_cleanup(true);
    }
    let mut outcome = Outcome::new(
        json!({"files":measured}),
        format!("Built {} files", names.len()),
    );
    outcome.artifacts = artifacts;
    #[cfg(test)]
    {
        outcome.result["compression_work"] = json!({
            "artifacts": compressed.len(), "bytes": compression_bytes
        });
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    #[test]
    fn identical_artifacts_share_brotli_measurement() {
        use super::{brotli_bytes, publish};
        let output = tempfile::tempdir().unwrap();
        let out = output.path().join("site");
        let one = b"home and the other route render the same HTML".to_vec();
        let two = b"different route bytes".to_vec();
        let files = [
            ("a.html".into(), one.clone()),
            ("b.html".into(), one.clone()),
            ("c.html".into(), two.clone()),
        ];
        let result = publish(&out, files.clone().into()).unwrap();
        assert_eq!(result.result["compression_work"]["artifacts"], 2);
        assert_eq!(
            result.result["compression_work"]["bytes"],
            one.len() + two.len()
        );
        for ((file, bytes), measured) in
            files.iter().zip(result.result["files"].as_array().unwrap())
        {
            assert_eq!(std::fs::read(out.join(file)).unwrap(), *bytes);
            assert_eq!(measured["brotli"], brotli_bytes(bytes).unwrap());
        }
        assert_eq!(result.artifacts[0].revision, result.artifacts[1].revision);
        assert_ne!(result.artifacts[0].revision, result.artifacts[2].revision);
    }

    #[test]
    fn unmeasured_publication_compresses_nothing() {
        use super::{publish_with_measure, Measure};
        let output = tempfile::tempdir().unwrap();
        let out = output.path().join("site");
        let a = b"<html><body>dev page A</body></html>".to_vec();
        let b = b"<html><body>dev page B</body></html>".to_vec();
        let files = [("a.html".into(), a.clone()), ("b.html".into(), b.clone())];
        let result = publish_with_measure(&out, files.into(), Measure::RawOnly).unwrap();
        assert_eq!(result.result["compression_work"]["artifacts"], 0);
        assert_eq!(result.result["compression_work"]["bytes"], 0);
        for row in result.result["files"].as_array().unwrap() {
            assert!(
                row.get("brotli").is_none(),
                "RawOnly must omit `brotli` instead of fabricating 0: {row}"
            );
            assert!(row["raw"].as_u64().unwrap() > 0);
        }
        assert_eq!(std::fs::read(out.join("a.html")).unwrap(), a);
        assert_eq!(std::fs::read(out.join("b.html")).unwrap(), b);
    }

    #[test]
    fn parallel_measure_matches_sequential() {
        use super::{brotli_bytes, measure_brotli_parallel};
        let payloads: Vec<(String, Vec<u8>)> = (0..12)
            .map(|i| {
                let text = format!(
                    "route-{i}: {}",
                    "exact3 static web payload ".repeat(100 + i * 73)
                );
                (format!("rev-{i:02}"), text.into_bytes())
            })
            .collect();
        let seq: std::collections::BTreeMap<String, usize> = payloads
            .iter()
            .map(|(rev, bytes)| (rev.clone(), brotli_bytes(bytes).unwrap()))
            .collect();
        let (par, total) = measure_brotli_parallel(
            payloads
                .iter()
                .map(|(rev, bytes)| (rev.clone(), bytes.as_slice()))
                .collect(),
        )
        .unwrap();
        assert_eq!(
            par, seq,
            "parallel Brotli-11 must match sequential byte-for-byte"
        );
        assert_eq!(total, payloads.iter().map(|(_, b)| b.len()).sum::<usize>());
    }

    #[test]
    fn hello_and_notes_build_without_a_runtime_on_path() {
        const CHILD: &str = "EXACT_BROTLI_NO_RUNTIME_CHILD";
        if std::env::var_os(CHILD).is_none() {
            let empty = tempfile::tempdir().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "output::tests::hello_and_notes_build_without_a_runtime_on_path",
                    "--nocapture",
                ])
                .env("PATH", empty.path())
                .env(CHILD, "1")
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        assert_eq!(
            std::process::Command::new("bun")
                .status()
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::NotFound
        );
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap();
        for app in ["hello", "notes"] {
            let temp = tempfile::tempdir().unwrap();
            let result = crate::build(&crate::Build {
                app: root.join("apps").join(app),
                out: temp.path().join("site"),
                development: false,
                fragment: None,
            });
            assert_eq!(result.exit_code, 0, "{app}: {:?}", result.findings);
            let files = result.result["files"].as_array().unwrap();
            // Notes publishes three documents, its route table and four shared modules.
            assert_eq!(files.len(), if app == "hello" { 2 } else { 8 });
            for file in files {
                assert!(file["brotli"].as_u64().unwrap() > 0, "{app}: {file}");
            }
        }
    }
}

#[cfg(test)]
#[path = "output_tests.rs"]
mod list_maximum_tests;
