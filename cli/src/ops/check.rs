//! `exact check`: multi-file Contract compiler diagnostics with `exact fix`-compatible
//! structured edits and P15 editor grammar generation (`LLP 1209.009` D3, `LLP 1223.003` D2).

use exact_core_plan::{AdmissionHost, AdmissionSite};
use exact_diag::{ids, Applicability, Diagnostic, FileEdit, Fix, Id, Range, Replacement};
use exact_op::{Outcome, Request};
use serde_json::{json, Value};
use std::path::Path;

use super::check_admit::{self as admit, rel_display};
#[path = "check_overlays.rs"]
mod overlays;

const CANVAS_ROTATION: &str =
    "Use a literal angle around the z axis on a view, text, image or button with no children.";

fn diag_id_for(error: &contract::CompileError) -> Id {
    if error.is_warning() {
        return match error.id.as_str() {
            "lower-termination-bound" => ids::LOWER_TERMINATION_BOUND,
            _ => ids::CHECK_WARNING,
        };
    }
    match error.id.as_str() {
        "analyze-read-after-assign" => ids::ANALYZE_READ_AFTER_ASSIGN,
        "lower-control-unnamed" => ids::LOWER_CONTROL_UNNAMED,
        "lower-control-image-unnamed" => ids::LOWER_CONTROL_IMAGE_UNNAMED,
        "lower-press-not-control" => ids::LOWER_PRESS_NOT_CONTROL,
        _ => ids::CHECK_FINDING,
    }
}

fn to_diag_fix(cwd: &Path, fix: &contract::DiagnosticFix) -> Fix {
    let applicability = match fix.applicability {
        contract::FixApplicability::MachineApplicable => Applicability::MachineApplicable,
        contract::FixApplicability::PossiblyWrong => Applicability::PossiblyWrong,
        contract::FixApplicability::None => Applicability::None,
    };
    let files = fix
        .files
        .iter()
        .map(|f| FileEdit {
            file: rel_display(cwd, &f.file),
            revision: f.revision.clone(),
            replacements: f
                .replacements
                .iter()
                .map(|r| Replacement {
                    start: r.start,
                    end: r.end,
                    text: r.text.clone(),
                })
                .collect(),
        })
        .collect();
    Fix::edit(fix.title.clone(), applicability, files)
}

pub fn run(request: &Request) -> Outcome {
    let mut session = contract::CompileSession::new();
    if request.flag("overlays-stdin") {
        if request.host.as_deref() != Some("web")
            || ["stdin", "grammar-textmate", "grammar-treesitter"]
                .iter()
                .any(|name| request.flag(name))
            || request.string("stdin-as").is_some()
        {
            return Outcome::refused(vec![Diagnostic::new(ids::CLI_ARGUMENT_MALFORMED,
                "Use exact check web <entry> --overlays-stdin with a JSON buffer set as its only input mode.")]);
        }
        session = match overlays::read(&request.cwd, std::io::stdin()) {
            Ok(session) => session,
            Err(message) => {
                return Outcome::refused(vec![Diagnostic::new(
                    ids::CLI_ARGUMENT_MALFORMED,
                    message,
                )])
            }
        };
    }
    if request.flag("grammar-textmate") {
        let grammar = contract_lower::editor_grammar::generate_textmate_grammar();
        let text = serde_json::to_string_pretty(&grammar).unwrap_or_default();
        return Outcome::new(
            json!({ "file": null, "ok": true, "errors": 0, "holes": [], "grammar": grammar }),
            text,
        );
    }
    if request.flag("grammar-treesitter") {
        let grammar = contract_lower::editor_grammar::generate_treesitter_grammar();
        return Outcome::new(
            json!({ "file": null, "ok": true, "errors": 0, "holes": [], "grammar": Value::String(grammar.clone()) }),
            grammar,
        );
    }

    let target = request
        .string("stdin-as")
        .or(request.target.as_deref())
        .unwrap_or("app.contract");
    check_source(
        request,
        target,
        request.flag("stdin"),
        request.flag("overlays-stdin").then_some(session),
    )
}

/// Android and iOS release builds already run the full target check.
/// Other packagers need a Contract check only for a candidate grant.
pub(super) fn build_grant_warning(request: &Request) -> Option<Diagnostic> {
    if matches!(request.host, Some("android" | "windows"))
        || (request.host == Some("ios") && request.flag("release"))
        || request.string("store-input").is_some()
        || request.string("expect").is_some()
    {
        return None;
    }
    let source = admit::read_entry(&request.cwd).ok()?;
    let export = exact_js_ts_build::check_app_grants(&source).ok()??;
    if export.fetch.is_empty() {
        return None;
    }
    let report = contract::check_path(&request.cwd.join("app.contract"));
    let warning = report
        .diagnostics
        .iter()
        .find(|d| d.error.id == "grant-stateless-fetch")?;
    let range = Range::in_text("app.ts", &source, export.range.start, export.range.end);
    Some(compiler_diagnostic(ids::CHECK_WARNING, &warning.error).range(range))
}

fn compiler_diagnostic(id: Id, err: &contract::CompileError) -> Diagnostic {
    if id == ids::CHECK_FINDING || id == ids::CHECK_WARNING {
        Diagnostic::new(id, format!("[{}] {}", err.id, err.message)).actual(format!("[{}]", err.id))
    } else {
        Diagnostic::new(id, err.message.clone())
    }
}

pub(super) fn check_source(
    request: &Request,
    target: &str,
    stdin: bool,
    overlays: Option<contract::CompileSession>,
) -> Outcome {
    let has_overlays = overlays.is_some();
    let mut session = overlays.unwrap_or_else(contract::CompileSession::new);
    let path = request.cwd.join(target);

    let mut report = if has_overlays {
        let source = session
            .contract_overlay(&path)
            .map(str::to_owned)
            .or_else(|| std::fs::read_to_string(&path).ok());
        match source {
            Some(text) => session.check_path_source(&path, &text),
            None => contract::check_path(&path),
        }
    } else if stdin {
        let buf = match read_bounded_stdin(std::io::stdin(), MAX_CHECK_STDIN_BYTES) {
            Ok(s) => s,
            Err(e) => {
                return Outcome::refused(vec![Diagnostic::new(
                    ids::CLI_INTERNAL,
                    format!("cannot read stdin: {e}"),
                )]);
            }
        };
        contract::check_path_source(&path, &buf)
    } else {
        contract::check_path(&path)
    };

    // Admission needs the same entry the editor checked, even before the first save.
    let mut target_findings = Vec::new();
    let preview = request.host.is_none() && request.flag("strict");
    let admission_plan = match request.host.or(preview.then_some("preview")) {
        Some(host @ ("ios" | "macos" | "android" | "linux" | "preview")) if report.ok => {
            let mut session = contract::CompileSession::new();
            session.set_contract_overlay(&path, report.files[&report.file].as_str());
            let platform = (host != "preview").then_some(host);
            let compiled = session.check_target(&path, platform, &mut report.files);
            match compiled {
                Ok(ported) => match ported {
                    contract::PortCompiled::Ordinary(plan, map) if host == "ios" => {
                        match exact_apple_tool::build::fixed_answers(map.compiled_app_root(), plan)
                        {
                            Ok(plan) => Some((host, plan, map, false)),
                            Err(why) => {
                                target_findings.push(Diagnostic::new(ids::CHECK_FINDING, why));
                                None
                            }
                        }
                    }
                    contract::PortCompiled::Ordinary(plan, map) => Some((host, plan, map, false)),
                    contract::PortCompiled::Collection(coll) if host == "ios" => {
                        match exact_apple_tool::build::admit_ios_collection(&path, coll) {
                            Ok((plan, map)) => Some((host, plan, map, true)),
                            Err(failure) => {
                                target_findings = failure.outcome().findings;
                                None
                            }
                        }
                    }
                    contract::PortCompiled::Collection(coll)
                        if matches!(host, "macos" | "linux") =>
                    {
                        let admission = if host == "linux" {
                            super::linux::collection(
                                coll.map.compiled_app_root(),
                                coll.envelope,
                                &coll.plan,
                                false,
                                false,
                            )
                            .map(|_| ())
                        } else {
                            exact_macos::admit::admit_collection(&coll)
                        };
                        match admission {
                            Ok(()) => Some((host, coll.plan.into_plan(), coll.map, true)),
                            Err(message) => {
                                let mut finding = Diagnostic::new(ids::CHECK_FINDING, message);
                                if let Some(range) =
                                    exact_apple_tool::build::collection_declaration_range(&coll.map)
                                {
                                    finding = finding.range(range);
                                }
                                target_findings.push(finding);
                                None
                            }
                        }
                    }
                    contract::PortCompiled::Collection(coll) => {
                        Some((host, coll.plan.into_plan(), coll.map, true))
                    }
                },
                Err(errors) => {
                    report.ok = false;
                    report.diagnostics.extend(errors.into_iter().map(|error| {
                        contract::CheckDiagnostic {
                            error,
                            hole: None,
                            fixes: Vec::new(),
                        }
                    }));
                    None
                }
            }
        }
        _ => None,
    };
    let mut error_count = report.error_count();
    let mut findings = Vec::with_capacity(report.diagnostics.len());
    let mut holes = Vec::new();
    let mut unmapped = Vec::new();
    let mut overall_ok = report.ok;
    let mut activities = None;
    let mut regions = None;

    let mut ranges = std::collections::BTreeMap::new();
    for item in &report.diagnostics {
        let err = &item.error;
        let id = diag_id_for(err);
        let is_generic = id == ids::CHECK_FINDING || id == ids::CHECK_WARNING;
        let mut diag = compiler_diagnostic(id, err);
        let file = err.file.as_deref().unwrap_or(Path::new(&report.file));
        let key = file.to_string_lossy();
        let rel_file = rel_display(&request.cwd, &key);
        if let Some(info) = &item.hole {
            diag = diag.expected(info.expected.clone()).actual("?");
            let mut h = contract::edits::hole_info_json(info);
            h["file"] = json!(rel_file);
            h["line"] = json!(err.span.line);
            h["col"] = json!(err.span.col);
            h["end_col"] = json!(err.span.end_col);
            holes.push(h);
        }
        if let Some(src_text) = report.files.get(key.as_ref()) {
            let index = || contract::edits::span_ranges(src_text);
            if let Some((start, end)) = ranges.entry(key).or_insert_with(index)(err.span) {
                let prefix = src_text[..start].rsplit('\n').next().unwrap();
                diag = diag.range(Range {
                    file: rel_file.clone(),
                    start,
                    end,
                    line: err.span.line as usize,
                    column: prefix.chars().count() + 1,
                });
            }
        }

        if item.fixes.is_empty() && !is_generic {
            diag = diag.fix(Fix::command(
                format!("Explain `{}`", id.name),
                Applicability::None,
                ["exact", "explain", id.name],
            ));
        }
        diag.fixes
            .extend(item.fixes.iter().map(|fix| to_diag_fix(&request.cwd, fix)));
        if diag.range.is_none() {
            unmapped.push(format!("{rel_file}:{}: {}", err.span.line, id.name));
        }
        findings.push(diag);
    }

    if overall_ok && request.host.as_deref() == Some("web") {
        session.set_contract_overlay(&path, report.files[&report.file].as_str());
        target_findings = exact_static_web::check_session(&path, &mut session);
    }
    for mut diagnostic in target_findings {
        if diagnostic.severity == exact_diag::Severity::Error {
            error_count += 1;
            overall_ok = false;
        }
        if let Some(range) = &mut diagnostic.range {
            if !range.file.starts_with("exact:") {
                let file = path.parent().unwrap_or(&request.cwd).join(&range.file);
                range.file = rel_display(&request.cwd, &file.to_string_lossy());
            }
        }
        findings.push(diagnostic);
    }
    if let Some((host, plan, map, is_origin)) = admission_plan {
        let app_dir = map.compiled_app_root();
        let ctx = admit::AdmissionContext {
            plan: &plan,
            map: &map,
            cwd: &request.cwd,
            host,
        };
        let android_url = (host == "android")
            .then(|| exact_core_link::android_open_url(&plan, app_dir, is_origin))
            .and_then(Result::err);
        let mut gaps = None;
        if host != "linux" && (preview || !is_origin) {
            let mut admission_sites = admit::Sites::new();
            let column = if host == "ios" {
                exact_core_plan::StyleColumn::Ios
            } else {
                exact_core_plan::StyleColumn::Web
            };
            let links = if preview {
                exact_core_link::development(
                    &plan,
                    column,
                    is_origin && plan.needs_account_classification(),
                )
            } else {
                exact_core_link::dynamic_images(column)
                    .with_clipboard_writer(exact_core_plan::clipboard_writer_required(&plan))
                    .with_wakelock(matches!(host, "ios" | "macos" | "android"))
                    .with_orientationlock(host == "ios")
            };
            let admission_host = match host {
                "macos" => AdmissionHost::AppKit,
                "ios" => AdmissionHost::UIKit,
                "android" => AdmissionHost::AndroidHybrid,
                _ => AdmissionHost::CURRENT,
            };
            let admission = links.admit_on(admission_host, &plan, |id, key| {
                admission_sites
                    .entry(key.to_owned())
                    .or_default()
                    .insert(id);
            });
            match admission {
                Ok(adm) if !adm.missing.is_empty() => gaps = Some((adm.missing, admission_sites)),
                Err(err) => {
                    error_count += 1;
                    findings.push(Diagnostic::new(ids::CHECK_FINDING, err.to_string()));
                }
                _ => {}
            }
        }
        let engine_admitted = error_count == 0 && gaps.is_none();
        let ios_refusals = if host == "ios" {
            exact_apple_tool::admit::check_ios_plan(&plan, app_dir, is_origin, engine_admitted)
                .err()
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if let Some((mut missing, mut sites)) = gaps {
            admit::prefer_style_refusals(&mut missing, &mut sites, &ios_refusals);
            admit::push_admission_missing(
                &ctx,
                &missing,
                &sites,
                |k| match (preview, host, k) {
                    (true, _, _) => None,
                    (_, "android", "command.openURL.reply") => {
                        android_url.as_ref().map(|(_, message)| message.clone())
                    }
                    (_, "android", "value.style.rotate" | "value.style.rotate_axis") => {
                        Some(CANVAS_ROTATION.into())
                    }
                    _ => exact_macos::format_refusal_guidance(k).1,
                },
                &mut findings,
                &mut error_count,
            );
        }
        if !is_origin {
            if let Some(diagnostic) = admit::app_grants(&ctx) {
                findings.push(diagnostic);
                error_count += 1;
            }
        }
        let previous = findings.len();
        let mut refuse = |message: String, key: Option<String>, hint: Option<String>, sites| {
            let ranges = admit::refusal_ranges(&ctx, key.as_deref(), &sites);
            if admit::reported_host_style(&findings[..previous], key.as_deref(), &ranges) {
                return;
            }
            error_count += 1;
            findings.push(admit::host_finding(message, key, hint, ranges));
        };
        if host == "linux" {
            if !is_origin {
                match super::linux::check(app_dir, &plan) {
                    Ok(app) => {
                        if app.provider(&plan).has_activities() {
                            use exact_linux_api::activity;
                            activities = Some((activity::summary(&app), activity::report(&app)));
                        }
                        regions = app.regions;
                    }
                    Err(message) => refuse(message, None, None, Default::default()),
                }
            }
        } else if host == "android" {
            for issue in exact_core_link::android_style_refusals(&plan) {
                refuse(
                    issue.message,
                    Some(issue.key),
                    Some(issue.repair),
                    issue.sites,
                );
            }
            if exact_core_plan::any_command(&plan, admit::element_reveal) {
                refuse(
                    "Android does not support `scrollIntoView(id)` for elements.".into(),
                    Some("command.scrollIntoView".into()),
                    None,
                    Default::default(),
                );
            }
            if exact_core_link::plan_uses_vectors(&plan) {
                let (_, issues) = exact_vector::lower::lower_catalogue(
                    &plan,
                    None,
                    exact_vector::Catalogue::Android,
                );
                for issue in issues {
                    let node = exact_plan::NodesId(issue.site);
                    let site = issue.binding.map_or(AdmissionSite::Node(node), |id| {
                        AdmissionSite::NodeBinding(node, id)
                    });
                    refuse(
                        format!(
                            "Android cannot draw this SVG ({}). {}",
                            issue.what, issue.fix
                        ),
                        Some("host.android.vector".into()),
                        Some(issue.fix),
                        [site].into(),
                    );
                }
            }
            let files: std::collections::BTreeSet<_> = exact_core_plan::file_inputs(&plan)
                .map(AdmissionSite::Node)
                .collect();
            if !files.is_empty() {
                refuse(
                    "Android has no document picker for `input type=\"file\"`.".into(),
                    Some("input.file".into()),
                    None,
                    files,
                );
            }
            if let Some((key, message)) = android_url {
                if is_origin || key != "command.openURL.reply" {
                    refuse(message, Some(key.into()), None, Default::default());
                }
            }
            if let Err(message) =
                exact_core_link::app_clipboard_writer(&plan, &app_dir.join("app.json"))
            {
                refuse(
                    message,
                    Some("command.copyText".into()),
                    None,
                    Default::default(),
                );
            }
        } else if host == "macos" {
            if let Err(refusals) =
                exact_macos::admit::check_macos_plan(&plan, app_dir, is_origin, engine_admitted)
            {
                for r in refusals {
                    refuse(r.message, r.key, r.guidance, r.sites);
                }
            }
        }
        for r in ios_refusals {
            let sites = r.sites();
            refuse(r.message, r.key, r.guidance, sites);
        }
        overall_ok = error_count == 0;
    }

    let mut text = if overall_ok && findings.is_empty() {
        match request.host.as_deref() {
            Some(host) => format!("{target} ({host}): ok"),
            None => format!("{target}: ok"),
        }
    } else {
        unmapped.join("\n")
    };
    if let Some((message, _)) = &activities {
        text.push_str(&format!("\n{message}"));
    }
    if let Some(profile) = regions {
        text.push_str(&format!("\n{}", profile.summary()));
    }
    let mut out = Outcome::new(
        json!({ "file": target, "ok": overall_ok, "errors": error_count, "holes": holes, "grammar": null }),
        text,
    );
    if let Some((_, report)) = activities {
        out.result["activities"] = report;
    }
    if let Some(profile) = regions {
        out.result["regions"] = profile.report();
    }
    out.findings = findings;
    out
}

/// Maximum bytes accepted from `stdin` for `exact check --stdin` (16 MiB).
const MAX_CHECK_STDIN_BYTES: usize = 16 * 1024 * 1024;

fn read_bounded_stdin<R: std::io::Read>(reader: R, limit: usize) -> std::io::Result<String> {
    use std::io::Read as _;
    let mut raw = Vec::new();
    reader
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut raw)?;
    if raw.len() > limit {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("stdin exceeds {limit} byte limit"),
        ));
    }
    String::from_utf8(raw).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod stdin_bound_tests {
    use super::*;

    #[test]
    fn read_bounded_stdin_enforces_limit() {
        assert_eq!(read_bounded_stdin(&b"ok"[..], 2).unwrap(), "ok");
        let err = read_bounded_stdin(&b"too"[..], 2).expect_err("must reject oversized stdin");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
    }
}
