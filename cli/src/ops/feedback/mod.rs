//! `exact feedback` records and submits Authoring Diaries v2 entries (LLP 1172.025 A10).
//!
//! Runs strictly in developer tooling (`exact-cli`), zero app-runtime overhead (P9), zero
//! process-wide mutable state (P12).

pub mod identity;
pub mod redact;
pub mod session;
pub mod surface;

use std::env;
use std::fs::{self, OpenOptions};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use exact_diag::{ids, Applicability, Diagnostic, Fix};
use exact_op::{Envelope, Outcome, Request};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use identity::{
    canonical_project_key, compute_workspace_id, effective_consent, is_agent_sandbox_env,
    is_ephemeral_env, is_globally_disabled, load_config, reset_machine_salt, save_config,
    sha256_hex, ConsentMode,
};
use redact::{redact_text, sanitize_repro_url};
use session::{
    append_ack, append_cli_telemetry, append_note, begin_session, evaluate_session_audit,
    feedback_root, format_utc_rfc3339, is_safe_session_id, now_epoch_secs, now_rfc3339,
    resolve_or_create_active_session, seal_session, with_file_lock, write_atomic, AuditEvaluation,
    CliTelemetryLine, FeedbackNote, NoteDetail, ReceiptAck,
};
use surface::{compute_exact3_surface_summary, Exact3SurfaceSummary};

const DEFAULT_ENDPOINT: &str = "https://expo-authoring-diaries-v2.ccheever-0f6.workers.dev";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StagedEnvelope {
    payload: Value,
    secret_matches: usize,
    high_entropy_hits: usize,
    payload_sha256: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SentReceipt {
    id: String,
    delete_token: String,
    session_id: String,
    sent_at: String,
    endpoint: String,
}

/// Phase 0 thin exit-telemetry hook called from `exact_cli::run` for non-feedback commands.
pub(crate) fn record_cli_exit(cwd: &Path, verb: &str, host: Option<&str>, envelope: &Envelope) {
    if matches!(verb, "feedback" | "help" | "version" | "ops" | "explain") {
        return;
    }
    let consent = effective_consent(cwd);
    if consent.mode == ConsentMode::Never || is_globally_disabled() {
        return;
    }
    let looks_like_project =
        cwd.join(".exact3").is_dir() || env::var("EXACT3_FEEDBACK_SESSION").is_ok();
    if !looks_like_project {
        return;
    }
    let Ok(meta) = resolve_or_create_active_session(cwd, consent.cohort_project_id) else {
        return;
    };
    let mut error_codes: Vec<String> = envelope
        .findings
        .iter()
        .map(|f| f.id.to_ascii_uppercase().replace('.', "_"))
        .collect();
    error_codes.dedup();
    if envelope.exit_code != 0 && error_codes.is_empty() {
        error_codes.push("UNCODED".to_owned());
    }
    let _ = append_cli_telemetry(
        cwd,
        &meta.session_id,
        CliTelemetryLine {
            id: String::new(),
            ts: now_rfc3339(),
            epoch: now_epoch_secs(),
            source: "cli".to_owned(),
            component: "exact3".to_owned(),
            exact_revision: option_env!("EXACT_SOURCE_REVISION").map(str::to_owned),
            verb: verb.to_owned(),
            target: host.map(str::to_owned),
            exit: envelope.exit_code,
            ms: envelope.receipt.elapsed_ms,
            error_codes,
        },
    );
}

fn malformed(message: impl Into<String>) -> Outcome {
    Outcome::refused(vec![Diagnostic::new(
        ids::CLI_ARGUMENT_MALFORMED,
        message.into(),
    )])
}

pub fn run(request: &Request) -> Outcome {
    let action = request.target.as_deref().unwrap_or("status");
    let cwd = &request.cwd;
    match action {
        "status" => act_status(cwd),
        "begin" => act_begin(cwd, request),
        "note" => act_note(cwd, request),
        "need" => act_need(cwd, request),
        "checkpoint" => act_checkpoint(cwd, request),
        "ack" => act_ack(cwd, request),
        "audit" => act_audit(cwd),
        "preview" => act_preview(cwd, request),
        "stage" => act_stage(cwd, request),
        "send" => act_send(cwd, request),
        "delete" => act_delete(cwd, request),
        "ask" => act_set_mode(cwd, ConsentMode::Ask, false),
        "local" => act_set_mode(cwd, ConsentMode::Local, false),
        "never" => act_set_mode(cwd, ConsentMode::Never, false),
        "always" => act_set_mode(cwd, ConsentMode::Always, request.flag("include-surface")),
        "allow-source-disclosure" => act_source_disclosure(true),
        "disallow-source-disclosure" => act_source_disclosure(false),
        "cohort" => act_cohort(cwd, request),
        "reset-id" => act_reset_id(),
        "clear" => act_clear(cwd),
        other => malformed(format!(
            "unknown feedback action `{other}` (expected: status | begin | note | need | checkpoint | ack | audit | preview | stage | send | delete | ask | local | always | never | cohort | reset-id | clear)"
        )),
    }
}

fn act_status(cwd: &Path) -> Outcome {
    let consent = effective_consent(cwd);
    let cfg = load_config();
    let wid = compute_workspace_id(cwd);
    let data = json!({
        "product": "exact3",
        "mode": consent.mode,
        "includeSurface": consent.include_surface,
        "allowSourceDisclosure": cfg.allow_source_disclosure,
        "cohortProjectId": consent.cohort_project_id,
        "workspaceId": wid,
        "ephemeral": is_ephemeral_env(),
        "agentSandbox": is_agent_sandbox_env(),
        "hasIngestToken": ingest_token().is_some(),
        "endpoint": collector_endpoint(None),
    });
    let text = format!(
        "exact3 feedback: mode={:?} workspace={} endpoint={}",
        consent.mode,
        wid,
        collector_endpoint(None)
    );
    Outcome::new(
        json!({ "action": "status", "ok": true, "data": data }),
        text,
    )
}

fn act_set_mode(cwd: &Path, mode: ConsentMode, include_surface: bool) -> Outcome {
    let mut cfg = load_config();
    let entry = cfg.projects.entry(canonical_project_key(cwd)).or_default();
    entry.mode = mode.clone();
    entry.include_surface = include_surface && mode == ConsentMode::Always;
    if let Err(e) = save_config(&cfg) {
        return malformed(e);
    }
    let text =
        format!("Updated exact3 feedback mode to `{mode:?}` (include_surface={include_surface}).");
    Outcome::new(
        json!({ "action": "consent", "ok": true, "data": { "mode": mode, "includeSurface": include_surface } }),
        text,
    )
}

fn act_source_disclosure(allow: bool) -> Outcome {
    let mut cfg = load_config();
    cfg.allow_source_disclosure = allow;
    if let Err(e) = save_config(&cfg) {
        return malformed(e);
    }
    Outcome::new(
        json!({ "action": "source-disclosure", "ok": true, "data": { "allowSourceDisclosure": allow } }),
        format!("Updated per-user Source Disclosure opt-in to `{allow}`."),
    )
}

fn act_cohort(cwd: &Path, request: &Request) -> Outcome {
    let Some(label) = request
        .string("label")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return malformed("`exact feedback cohort` requires `--label <name>`");
    };
    let mut cfg = load_config();
    cfg.projects
        .entry(canonical_project_key(cwd))
        .or_default()
        .cohort_project_id = Some(label.to_owned());
    if let Err(e) = save_config(&cfg) {
        return malformed(e);
    }
    Outcome::new(
        json!({ "action": "cohort", "ok": true, "data": { "cohortProjectId": label } }),
        format!("Saved local cohortProjectId `{label}`."),
    )
}

fn act_reset_id() -> Outcome {
    match reset_machine_salt() {
        Ok(pref) => Outcome::new(
            json!({ "action": "reset-id", "ok": true, "data": { "saltPrefix": pref } }),
            format!("Rotated machine feedback salt (prefix: {pref}...)."),
        ),
        Err(e) => malformed(e),
    }
}

fn act_clear(cwd: &Path) -> Outcome {
    let root = feedback_root(cwd);
    if root.exists() {
        if let Err(e) = fs::remove_dir_all(&root) {
            return malformed(format!("clear feedback dir: {e}"));
        }
    }
    Outcome::new(
        json!({ "action": "clear", "ok": true, "data": { "cleared": true } }),
        format!("Cleared local feedback state under {}", root.display()),
    )
}

fn act_begin(cwd: &Path, request: &Request) -> Outcome {
    let consent = effective_consent(cwd);
    if consent.mode == ConsentMode::Never {
        return Outcome::new(
            json!({ "action": "begin", "ok": true, "data": { "disabled": true } }),
            "feedback is disabled (`never`).",
        );
    }
    let label = request
        .string("label")
        .map(str::to_owned)
        .or(consent.cohort_project_id);
    match begin_session(cwd, label) {
        Ok(meta) => Outcome::new(
            json!({ "action": "begin", "ok": true, "data": { "sessionId": meta.session_id } }),
            format!("Started feedback session {}", meta.session_id),
        ),
        Err(e) => malformed(e),
    }
}

fn act_note(cwd: &Path, request: &Request) -> Outcome {
    let consent = effective_consent(cwd);
    if consent.mode == ConsentMode::Never {
        return Outcome::new(
            json!({ "action": "note", "ok": true, "data": {} }),
            "disabled",
        );
    }
    let Some(kind) = request.string("kind") else {
        return malformed("`exact feedback note` requires `--kind workaround|rough|win`");
    };
    if !matches!(kind, "workaround" | "rough" | "win") {
        return malformed(format!(
            "invalid --kind `{kind}` (expected: workaround | rough | win)"
        ));
    }
    let Some(summary_raw) = request
        .string("summary")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return malformed("`exact feedback note` requires `--summary \"<factual line>\"`");
    };
    let meta = match resolve_or_create_active_session(cwd, consent.cohort_project_id) {
        Ok(m) => m,
        Err(e) => return malformed(e),
    };
    let sr = redact_text(summary_raw);
    let mut secret_matches = sr.secret_matches;
    let mut high_entropy_hits = sr.high_entropy_hits;
    let mut detail = NoteDetail::default();
    if let Some(id) = request.string("receipt") {
        let command = session::command_receipts(cwd, &meta.session_id)
            .into_iter()
            .find(|command| command.id == id);
        let Some(command) = command else {
            return malformed("Unknown command receipt in this session. Run `exact feedback audit --json` to list commands.");
        };
        detail.command = Some(command);
    }
    if let Some(url) = request.string("repro-url") {
        let Some(url) = sanitize_repro_url(url) else {
            return malformed("--repro-url requires an HTTPS fixture URL");
        };
        let report = redact_text(&url);
        secret_matches += report.secret_matches;
        high_entropy_hits += report.high_entropy_hits;
        detail.repro_url = Some(report.redacted);
    }
    if request
        .string("repro-input")
        .is_some_and(|input| input.len() > 4096)
    {
        return malformed(
            "--repro-input accepts up to 4096 bytes. Use --repro-url for a larger fixture.",
        );
    }
    for (arg_name, slot) in [
        ("expected", &mut detail.expected),
        ("observed", &mut detail.observed),
        ("workaround", &mut detail.workaround),
        ("detail", &mut detail.detail),
        ("repro-input", &mut detail.repro_input),
    ] {
        if let Some(v) = request.string(arg_name) {
            let r = redact_text(v);
            secret_matches += r.secret_matches;
            high_entropy_hits += r.high_entropy_hits;
            *slot = Some(r.redacted);
        }
    }
    let note = FeedbackNote {
        id: String::new(),
        ts: now_rfc3339(),
        component: "exact3".to_owned(),
        kind: kind.to_owned(),
        area: request.string("area").map(str::to_owned),
        capability: None,
        status: None,
        error_code: request.string("code").map(str::to_owned),
        seam: request.string("seam").map(str::to_owned),
        receipt_ref: request
            .string("for")
            .or(request.string("receipt"))
            .map(str::to_owned),
        cost_min: request
            .integer("cost-min")
            .and_then(|v| u32::try_from(v).ok()),
        summary: sr.redacted,
        detail: (!detail.is_empty()).then(|| {
            detail.exact_revision = option_env!("EXACT_SOURCE_REVISION").map(str::to_owned);
            detail
        }),
        secret_matches,
        high_entropy_hits,
    };
    match append_note(cwd, &meta.session_id, note) {
        Ok(saved) => Outcome::new(
            json!({ "action": "note", "ok": true, "data": { "id": saved.id, "sessionId": meta.session_id } }),
            format!(
                "Recorded {} [{}] in session {}",
                saved.kind, saved.id, meta.session_id
            ),
        ),
        Err(e) => malformed(e),
    }
}

fn act_need(cwd: &Path, request: &Request) -> Outcome {
    let consent = effective_consent(cwd);
    if consent.mode == ConsentMode::Never {
        return Outcome::new(
            json!({ "action": "need", "ok": true, "data": {} }),
            "disabled",
        );
    }
    let Some(cap) = request.string("capability") else {
        return malformed("`exact feedback need` requires `--capability <name>`");
    };
    let Some(status) = request.string("status") else {
        return malformed("`exact feedback need` requires `--status provided|by-hand|missing`");
    };
    if !matches!(status, "provided" | "by-hand" | "missing") {
        return malformed(format!("invalid --status `{status}`"));
    }
    let meta = match resolve_or_create_active_session(cwd, consent.cohort_project_id) {
        Ok(m) => m,
        Err(e) => return malformed(e),
    };
    let raw = request
        .string("summary")
        .map(str::to_owned)
        .unwrap_or_else(|| format!("capability `{cap}` ({status})"));
    let r = redact_text(&raw);
    let note = FeedbackNote {
        id: String::new(),
        ts: now_rfc3339(),
        component: "exact3".to_owned(),
        kind: "need".to_owned(),
        area: request.string("area").map(str::to_owned),
        capability: Some(cap.to_owned()),
        status: Some(status.to_owned()),
        error_code: None,
        seam: request.string("seam").map(str::to_owned),
        receipt_ref: request.string("for").map(str::to_owned),
        cost_min: request
            .integer("cost-min")
            .and_then(|v| u32::try_from(v).ok()),
        summary: r.redacted,
        detail: None,
        secret_matches: r.secret_matches,
        high_entropy_hits: r.high_entropy_hits,
    };
    match append_note(cwd, &meta.session_id, note) {
        Ok(saved) => Outcome::new(
            json!({ "action": "need", "ok": true, "data": { "id": saved.id, "sessionId": meta.session_id } }),
            format!(
                "Recorded need [{}] in session {}",
                saved.id, meta.session_id
            ),
        ),
        Err(e) => malformed(e),
    }
}

fn act_checkpoint(cwd: &Path, request: &Request) -> Outcome {
    let consent = effective_consent(cwd);
    if consent.mode == ConsentMode::Never {
        return Outcome::new(
            json!({ "action": "checkpoint", "ok": true, "data": {} }),
            "disabled",
        );
    }
    let stage = request.string("area").unwrap_or("milestone");
    let Some(status) = request.string("status") else {
        return malformed("`exact feedback checkpoint` requires `--status smooth|rough`");
    };
    if !matches!(status, "smooth" | "rough") {
        return malformed(format!("invalid --status `{status}`"));
    }
    let meta = match resolve_or_create_active_session(cwd, consent.cohort_project_id) {
        Ok(m) => m,
        Err(e) => return malformed(e),
    };
    let raw = request
        .string("summary")
        .map(str::to_owned)
        .unwrap_or_else(|| format!("checkpoint `{stage}` ({status})"));
    let r = redact_text(&raw);
    let note = FeedbackNote {
        id: String::new(),
        ts: now_rfc3339(),
        component: "exact3".to_owned(),
        kind: "checkpoint".to_owned(),
        area: Some(stage.to_owned()),
        capability: None,
        status: Some(status.to_owned()),
        error_code: None,
        seam: None,
        receipt_ref: None,
        cost_min: None,
        summary: r.redacted,
        detail: None,
        secret_matches: r.secret_matches,
        high_entropy_hits: r.high_entropy_hits,
    };
    match append_note(cwd, &meta.session_id, note) {
        Ok(saved) => Outcome::new(
            json!({ "action": "checkpoint", "ok": true, "data": { "id": saved.id } }),
            format!(
                "Recorded checkpoint [{}] in session {}",
                saved.id, meta.session_id
            ),
        ),
        Err(e) => malformed(e),
    }
}

fn act_ack(cwd: &Path, request: &Request) -> Outcome {
    let consent = effective_consent(cwd);
    if consent.mode == ConsentMode::Never {
        return Outcome::new(
            json!({ "action": "ack", "ok": true, "data": {} }),
            "disabled",
        );
    }
    let Some(receipt_id) = request.string("receipt") else {
        return malformed("`exact feedback ack` requires `--receipt <id>`");
    };
    let Some(reason_raw) = request
        .string("reason")
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return malformed("`exact feedback ack` requires `--reason \"<text>\"`");
    };
    let meta = match resolve_or_create_active_session(cwd, consent.cohort_project_id) {
        Ok(m) => m,
        Err(e) => return malformed(e),
    };
    let r = redact_text(reason_raw);
    let ack = ReceiptAck {
        ts: now_rfc3339(),
        receipt_id: receipt_id.to_owned(),
        reason: r.redacted,
        secret_matches: r.secret_matches,
        high_entropy_hits: r.high_entropy_hits,
    };
    match append_ack(cwd, &meta.session_id, &ack) {
        Ok(()) => Outcome::new(
            json!({ "action": "ack", "ok": true, "data": { "receiptId": receipt_id } }),
            format!("Acknowledged receipt `{receipt_id}`."),
        ),
        Err(e) => malformed(e),
    }
}

fn act_audit(cwd: &Path) -> Outcome {
    let consent = effective_consent(cwd);
    if consent.mode == ConsentMode::Never {
        return Outcome::new(
            json!({ "action": "audit", "ok": true, "data": { "disabled": true } }),
            "feedback is disabled (`never`).",
        );
    }
    let meta = match resolve_or_create_active_session(cwd, consent.cohort_project_id) {
        Ok(m) => m,
        Err(e) => return malformed(e),
    };
    let eval = evaluate_session_audit(cwd, &meta);
    let data = json!({
        "sessionId": eval.meta.session_id,
        "summary": eval.summary,
        "receipts": eval.receipts,
        "commands": eval.commands,
    });
    let mut lines = vec![format!(
        "Session feedback audit (session {}, exact3 {}):",
        eval.meta.session_id,
        crate::VERSION
    )];
    if let Some(command) = eval.commands.last() {
        lines.push(format!(
            "Latest command [{}] exact {} (exit {}). Attach it with feedback note --receipt {}.",
            command.id, command.verb, command.exit, command.id
        ));
    }
    for (idx, r) in eval
        .receipts
        .iter()
        .filter(|r| !r.explained && !r.acked)
        .enumerate()
    {
        lines.push(format!("  {}. [{}] {}", idx + 1, r.id, r.description));
    }
    lines.push(format!(
        "Notes: {} workaround, {} need, {} win. Receipts: {} explained, {} acked, {} unexplained.",
        eval.summary.workaround_count,
        eval.summary.need_count,
        eval.summary.win_count,
        eval.summary.explained_receipts,
        eval.summary.acked_receipts,
        eval.summary.unexplained_receipts,
    ));
    let mut out = Outcome::new(
        json!({
            "action": "audit",
            "ok": eval.summary.unexplained_receipts == 0,
            "data": data,
        }),
        lines.join("\n"),
    );
    if eval.summary.unexplained_receipts > 0 {
        let diag = Diagnostic::new(
            ids::FEEDBACK_AUDIT_INCOMPLETE,
            format!(
                "{} blocking feedback receipt(s) still unexplained",
                eval.summary.unexplained_receipts
            ),
        )
        .fix(Fix::command(
            "Record a workaround note or acknowledge each receipt",
            Applicability::None,
            ["exact", "feedback", "audit"],
        ));
        out.findings.push(diag);
    }
    out
}

fn detect_coexisting(cwd: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    if cwd.join("schema.ts").exists() || cwd.join("manifest.json").exists() {
        out.push(json!({ "product": "snapback6" }));
    }
    if cwd.join(".ibex").is_dir() || cwd.join(".ibex3").is_dir() {
        out.push(json!({ "product": "ibex3" }));
    }
    out
}

fn build_staged(
    cwd: &Path,
    eval: &AuditEvaluation,
    include_surface: bool,
    repro_url_raw: Option<&str>,
    explicit_agent: Option<&str>,
) -> Result<StagedEnvelope, String> {
    let repro_url = match repro_url_raw {
        Some(raw) => Some(sanitize_repro_url(raw).ok_or("invalid --repro-url (must be https://)")?),
        None => None,
    };
    let surface: Option<Exact3SurfaceSummary> = if include_surface {
        Some(compute_exact3_surface_summary(cwd)?)
    } else {
        None
    };
    let mut secret_matches = 0usize;
    let mut high_entropy_hits = 0usize;
    for n in &eval.notes {
        secret_matches += n.secret_matches;
        high_entropy_hits += n.high_entropy_hits;
        let r = redact_text(&n.summary);
        secret_matches += r.secret_matches;
        high_entropy_hits += r.high_entropy_hits;
    }
    for a in &eval.acks {
        secret_matches += a.secret_matches;
        high_entropy_hits += a.high_entropy_hits;
    }
    let agent = explicit_agent
        .map(|s| s.to_ascii_lowercase())
        .or_else(|| {
            env::var("EXACT3_FEEDBACK_AGENT")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.to_ascii_lowercase())
        })
        .unwrap_or_else(|| {
            if std::io::stdin().is_terminal() {
                "human".to_owned()
            } else {
                "unknown".to_owned()
            }
        });
    let consent = effective_consent(cwd);
    let mut payload = json!({
        "schemaVersion": 2,
        "product": "exact3",
        "version": crate::VERSION,
        "runId": eval.meta.run_id,
        "sessionId": eval.meta.session_id,
        "startedAt": eval.meta.started_at,
        "endedAt": eval.meta.ended_at.clone().unwrap_or_else(|| format_utc_rfc3339(now_epoch_secs())),
        "cohortProjectId": eval.meta.cohort_project_id.clone().or(consent.cohort_project_id),
        "workspaceId": compute_workspace_id(cwd),
        "ephemeral": is_ephemeral_env(),
        "agent": agent,
        "platform": format!("{} {}", env::consts::OS, env::consts::ARCH),
        "tier": if surface.is_some() { 2 } else { 1 },
        "components": [{
            "product": "exact3",
            "version": crate::VERSION,
            "mode": "cli",
            "features": []
        }],
        "coexisting": detect_coexisting(cwd),
        "auditSummary": eval.summary,
        "items": eval.notes,
        "acks": eval.acks,
        "telemetry": {
            "cliCommands": eval.commands.len(),
            "cliFailures": eval.cli_failures,
            "uncodedCliFailures": eval.uncoded_cli_failures,
            "events": eval.telemetry_events,
        },
    });
    if let Some(revision) = option_env!("EXACT_SOURCE_REVISION") {
        payload["commit"] = json!(revision);
        payload["components"][0]["commit"] = json!(revision);
    }
    if let Some(u) = repro_url {
        payload["reproUrl"] = Value::String(u);
    }
    if let Some(s) = surface {
        payload["surfaceSummary"] = serde_json::to_value(s).map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    Ok(StagedEnvelope {
        payload,
        secret_matches,
        high_entropy_hits,
        payload_sha256: sha256_hex(&bytes),
    })
}

fn act_preview(cwd: &Path, request: &Request) -> Outcome {
    let consent = effective_consent(cwd);
    let meta = match resolve_or_create_active_session(cwd, consent.cohort_project_id) {
        Ok(m) => m,
        Err(e) => return malformed(e),
    };
    let eval = evaluate_session_audit(cwd, &meta);
    let staged = match build_staged(
        cwd,
        &eval,
        request.flag("surface"),
        request.string("repro-url"),
        request.string("agent"),
    ) {
        Ok(s) => s,
        Err(e) => return malformed(e),
    };
    let text = serde_json::to_string_pretty(&staged.payload).unwrap_or_default();
    Outcome::new(
        json!({ "action": "preview", "ok": true, "data": staged.payload }),
        text,
    )
}

fn write_staged_in(cwd: &Path, subdir: &str, staged: &StagedEnvelope) -> Result<PathBuf, String> {
    let dir = feedback_root(cwd).join(subdir);
    let sid = staged.payload["sessionId"].as_str().unwrap_or("session");
    if !is_safe_session_id(sid) {
        return Err(format!("invalid sessionId `{sid}` in feedback payload"));
    }
    let path = dir.join(format!("{sid}.json"));
    let bytes = serde_json::to_vec_pretty(staged).map_err(|e| e.to_string())?;
    write_atomic(&path, &bytes)?;
    Ok(path)
}

fn read_sent_receipts(path: &Path) -> Result<Vec<SentReceipt>, String> {
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str(&raw).map_err(|e| format!("parse {}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("read {}: {e}", path.display())),
    }
}

fn update_sent_receipts<T>(
    cwd: &Path,
    update: impl FnOnce(&mut Vec<SentReceipt>) -> Result<T, String>,
) -> Result<T, String> {
    let root = feedback_root(cwd);
    let sent_path = root.join("sent.json");
    with_file_lock(&root.join(".sent.lock"), || {
        let mut all = read_sent_receipts(&sent_path)?;
        let res = update(&mut all)?;
        let bytes = serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?;
        write_atomic(&sent_path, &bytes)?;
        Ok(res)
    })
}

fn act_stage(cwd: &Path, request: &Request) -> Outcome {
    let consent = effective_consent(cwd);
    if consent.mode == ConsentMode::Never {
        return Outcome::new(
            json!({ "action": "stage", "ok": true, "data": {} }),
            "disabled",
        );
    }
    let meta = match resolve_or_create_active_session(cwd, consent.cohort_project_id) {
        Ok(m) => m,
        Err(e) => return malformed(e),
    };
    let eval = evaluate_session_audit(cwd, &meta);
    let staged = match build_staged(
        cwd,
        &eval,
        request.flag("surface"),
        request.string("repro-url"),
        request.string("agent"),
    ) {
        Ok(s) => s,
        Err(e) => return malformed(e),
    };
    let path = match write_staged_in(cwd, "staged", &staged) {
        Ok(p) => p,
        Err(e) => return malformed(e),
    };
    let mut m = eval.meta.clone();
    let _ = seal_session(cwd, &mut m);
    Outcome::new(
        json!({
            "action": "stage",
            "ok": true,
            "data": { "sessionId": m.session_id, "path": path.display().to_string(), "sha256": staged.payload_sha256 }
        }),
        format!("Staged session {} at {}", m.session_id, path.display()),
    )
}

fn collector_endpoint(explicit: Option<&str>) -> String {
    explicit
        .map(str::to_owned)
        .or_else(|| env::var("EXACT3_FEEDBACK_ENDPOINT").ok())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_ENDPOINT.to_owned())
}

/// Validates the feedback collector endpoint URL: `https://` everywhere, plus literal
/// loopback `http://127.0.0.1[:port]` / `http://[::1][:port]` for local testing (no
/// userinfo, control/whitespace characters, backslashes, queries, fragments, or flag
/// prefixes).
fn validate_collector_endpoint(endpoint: &str) -> Result<(), String> {
    if endpoint
        .chars()
        .any(|c| c.is_control() || c.is_whitespace())
        || endpoint.contains(['?', '#', '\\'])
    {
        return Err("feedback endpoint contains invalid URL characters".into());
    }
    let Some((scheme, rest)) = endpoint.split_once("://") else {
        return Err("feedback endpoint must be an https:// URL".into());
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') {
        return Err("feedback endpoint must have a host and no userinfo".into());
    }
    match scheme {
        "https" => Ok(()),
        "http" => {
            let is_loopback = authority
                .parse::<std::net::SocketAddr>()
                .is_ok_and(|a| a.ip().is_loopback())
                || authority
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .and_then(|s| s.parse::<std::net::Ipv6Addr>().ok())
                    .is_some_and(|ip| ip.is_loopback())
                || authority
                    .parse::<std::net::Ipv4Addr>()
                    .is_ok_and(|ip| ip.is_loopback());
            if is_loopback {
                Ok(())
            } else {
                Err("feedback endpoint requires https:// (plain http:// is allowed only for literal loopback IPs)".into())
            }
        }
        _ => Err("feedback endpoint must use https://".into()),
    }
}

fn ingest_token() -> Option<String> {
    env::var("EXACT3_FEEDBACK_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty())
}

fn create_private_temp_body(bytes: &[u8]) -> Result<PathBuf, String> {
    #[cfg(unix)]
    use std::os::unix::fs::OpenOptionsExt;

    let path = env::temp_dir().join(format!("exact3-fb-{}.json", identity::mint_uuid_v4()));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut file = opts
        .open(&path)
        .map_err(|e| format!("create temp feedback body: {e}"))?;
    file.write_all(bytes)
        .map_err(|e| format!("write temp feedback body: {e}"))?;
    file.flush()
        .map_err(|e| format!("flush temp feedback body: {e}"))?;
    Ok(path)
}

fn escape_curl_config_value(value: &str) -> Result<String, String> {
    if value.chars().any(|c| c.is_control()) {
        return Err("header value contains control characters".into());
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c => out.push(c),
        }
    }
    out.push('"');
    Ok(out)
}

fn curl_request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Result<(u16, String), String> {
    // Pass headers over stdin (`-K -`) so tokens never appear in process argv (`ps`).
    let mut config = String::new();
    for (k, v) in headers {
        let escaped = escape_curl_config_value(&format!("{k}: {v}"))?;
        config.push_str("header = ");
        config.push_str(&escaped);
        config.push('\n');
    }

    let mut cmd = Command::new("curl");
    cmd.args([
        "-sS",
        "--max-time",
        "15",
        "-X",
        method,
        "-w",
        "\n%{http_code}",
        "-K",
        "-",
    ]);
    let tmp_body = if let Some(b) = body {
        let p = create_private_temp_body(b)?;
        cmd.args(["--data-binary", &format!("@{}", p.display())]);
        Some(p)
    } else {
        None
    };
    cmd.arg("--").arg(url);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let run = (|| -> Result<std::process::Output, String> {
        let mut child = cmd.spawn().map_err(|e| format!("curl failed: {e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin
                .write_all(config.as_bytes())
                .map_err(|e| format!("write curl config: {e}"))?;
        }
        child
            .wait_with_output()
            .map_err(|e| format!("curl failed: {e}"))
    })();
    if let Some(p) = tmp_body {
        let _ = fs::remove_file(p);
    }
    let out = run?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (resp_body, code_str) = text.rsplit_once('\n').unwrap_or(("", text.trim()));
    let status = code_str.trim().parse::<u16>().unwrap_or(0);
    Ok((status, resp_body.to_owned()))
}

fn prompt_dev_tty(prompt: &str) -> Result<bool, String> {
    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader};
        let mut tty = OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .map_err(|_| "no interactive /dev/tty available".to_owned())?;
        write!(tty, "{prompt}").map_err(|e| e.to_string())?;
        tty.flush().map_err(|e| e.to_string())?;
        let mut line = String::new();
        BufReader::new(tty)
            .read_line(&mut line)
            .map_err(|e| e.to_string())?;
        Ok(matches!(
            line.trim().to_ascii_lowercase().as_str(),
            "y" | "yes"
        ))
    }
    #[cfg(not(unix))]
    {
        let _ = prompt;
        Err("interactive confirmation requires Unix /dev/tty".into())
    }
}

fn act_send(cwd: &Path, request: &Request) -> Outcome {
    let consent = effective_consent(cwd);
    if consent.mode == ConsentMode::Never {
        return malformed("feedback is disabled (`never`)");
    }
    if consent.mode == ConsentMode::Local {
        return malformed("project consent is `local`");
    }
    let (staged, maybe_meta) = if let Some(sid) = request.string("staged") {
        if !is_safe_session_id(sid) {
            return malformed(format!("invalid staged session id `{sid}`"));
        }
        let p = feedback_root(cwd)
            .join("staged")
            .join(format!("{sid}.json"));
        let raw = match fs::read_to_string(&p) {
            Ok(r) => r,
            Err(e) => return malformed(format!("read staged `{sid}`: {e}")),
        };
        match serde_json::from_str::<StagedEnvelope>(&raw) {
            Ok(s) => {
                if let Some(payload_sid) = s.payload["sessionId"].as_str() {
                    if !is_safe_session_id(payload_sid) {
                        return malformed(format!(
                            "invalid sessionId `{payload_sid}` in staged `{sid}`"
                        ));
                    }
                }
                (s, None)
            }
            Err(e) => return malformed(e.to_string()),
        }
    } else {
        let meta = match resolve_or_create_active_session(cwd, consent.cohort_project_id.clone()) {
            Ok(m) => m,
            Err(e) => return malformed(e),
        };
        let eval = evaluate_session_audit(cwd, &meta);
        match build_staged(
            cwd,
            &eval,
            request.flag("surface"),
            request.string("repro-url"),
            request.string("agent"),
        ) {
            Ok(s) => (s, Some(eval.meta)),
            Err(e) => return malformed(e),
        }
    };

    let token = ingest_token();
    let auto_send = token.is_some()
        && env::var("EXACT3_FEEDBACK_AUTO_SEND")
            .is_ok_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"));
    let in_sandbox = is_agent_sandbox_env();
    let is_tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    let wants_tier2 = staged.payload["tier"].as_u64().unwrap_or(1) >= 2;

    let hold_reason = if staged.secret_matches > 0 || staged.high_entropy_hits > 0 {
        Some("the secret scan flagged this diary")
    } else if auto_send {
        None
    } else if in_sandbox {
        Some("EXACT3_SANDBOX or EXACT3_AGENT_SANDBOX is set")
    } else if consent.mode == ConsentMode::Ask {
        Some("this project is set to `ask`")
    } else if wants_tier2 && !consent.include_surface {
        Some("`--surface` needs `exact feedback always --include-surface`")
    } else {
        None
    };
    let can_prompt = is_tty && !auto_send && !in_sandbox;

    if let Some(reason) = hold_reason.filter(|_| !can_prompt) {
        let p = match write_staged_in(cwd, "staged", &staged) {
            Ok(p) => p,
            Err(e) => return malformed(e),
        };
        if let Some(mut m) = maybe_meta {
            let _ = seal_session(cwd, &mut m);
        }
        return Outcome::new(
            json!({ "action": "send", "ok": true, "data": { "staged": true, "path": p.display().to_string(), "reason": reason } }),
            format!("Not sent: {reason}.\nStaged at {}", p.display()),
        );
    }

    if let Some(reason) = hold_reason {
        match prompt_dev_tty(&format!(
            "Confirming because {reason}. Send this exact3 feedback payload to collector? [y/N] "
        )) {
            Ok(true) => {}
            Ok(false) => {
                let p = match write_staged_in(cwd, "staged", &staged) {
                    Ok(p) => p,
                    Err(e) => return malformed(e),
                };
                return Outcome::new(
                    json!({ "action": "send", "ok": true, "data": { "staged": true, "cancelled": true, "path": p.display().to_string() } }),
                    format!("Cancelled; staged at {}", p.display()),
                );
            }
            Err(e) => return malformed(e),
        }
    }

    let endpoint = collector_endpoint(request.string("endpoint"));
    if let Err(e) = validate_collector_endpoint(&endpoint) {
        return malformed(e);
    }
    let url = format!("{}/v2/diary", endpoint.trim_end_matches('/'));
    let body = serde_json::to_vec(&staged.payload).unwrap_or_default();
    let mut hdrs = vec![("Content-Type", "application/json")];
    if let Some(ref t) = token {
        hdrs.push(("X-Feedback-Token", t.as_str()));
    }
    let resp_body = match curl_request("POST", &url, &hdrs, Some(&body)) {
        Ok((200 | 201, b)) => b,
        Ok((s, _)) if s == 429 || s >= 500 => {
            let p = match write_staged_in(cwd, "outbox", &staged) {
                Ok(p) => p,
                Err(e) => return malformed(format!("queue outbox after HTTP {s}: {e}")),
            };
            if let Some(mut m) = maybe_meta {
                let _ = seal_session(cwd, &mut m);
            }
            return Outcome::new(
                json!({ "action": "send", "ok": true, "data": { "queued": true, "path": p.display().to_string() } }),
                format!(
                    "Collector rate-limited/unavailable; queued in outbox at {}",
                    p.display()
                ),
            );
        }
        Ok((s, b)) => return malformed(format!("collector rejected (HTTP {s}): {b}")),
        Err(e) => return malformed(e),
    };
    let parsed: Value = match serde_json::from_str(&resp_body) {
        Ok(v) => v,
        Err(e) => return malformed(e.to_string()),
    };
    let Some(id) = parsed["id"].as_str().map(str::to_owned) else {
        return malformed("collector response missing id");
    };
    let Some(delete_token) = parsed["deleteToken"].as_str().map(str::to_owned) else {
        return malformed("collector response missing deleteToken");
    };
    if let Some(mut m) = maybe_meta {
        let _ = seal_session(cwd, &mut m);
    }
    let receipt = SentReceipt {
        id: id.clone(),
        delete_token,
        session_id: staged.payload["sessionId"]
            .as_str()
            .unwrap_or("")
            .to_owned(),
        sent_at: now_rfc3339(),
        endpoint,
    };
    if let Err(e) = update_sent_receipts(cwd, |all| {
        all.push(receipt);
        Ok(())
    }) {
        return malformed(format!("record sent receipt `{id}`: {e}"));
    }
    Outcome::new(
        json!({ "action": "send", "ok": true, "data": { "id": id, "sent": true } }),
        format!("Sent feedback diary {id} (delete anytime: exact feedback delete --id {id})"),
    )
}

fn act_delete(cwd: &Path, request: &Request) -> Outcome {
    let Some(id) = request.string("id") else {
        return malformed("`exact feedback delete` requires `--id <diary-id>`");
    };
    let root = feedback_root(cwd);
    let sent_path = root.join("sent.json");
    let rec = match with_file_lock(&root.join(".sent.lock"), || read_sent_receipts(&sent_path)) {
        Ok(all) => match all.into_iter().find(|r| r.id == id) {
            Some(r) => r,
            None => return malformed(format!("no stored receipt for `{id}`")),
        },
        Err(e) => return malformed(e),
    };
    if !is_safe_session_id(id) {
        return malformed(format!("invalid diary id `{id}`"));
    }
    let ep = request
        .string("endpoint")
        .map(str::to_owned)
        .unwrap_or_else(|| rec.endpoint.clone());
    if let Err(e) = validate_collector_endpoint(&ep) {
        return malformed(e);
    }
    let url = format!("{}/v2/diary/{id}", ep.trim_end_matches('/'));
    match curl_request(
        "DELETE",
        &url,
        &[("X-Delete-Token", rec.delete_token.as_str())],
        None,
    ) {
        Ok((200 | 204, _)) => {
            if let Err(e) = update_sent_receipts(cwd, |all| {
                all.retain(|r| r.id != id);
                Ok(())
            }) {
                return malformed(format!("update sent receipts after deleting `{id}`: {e}"));
            }
            Outcome::new(
                json!({ "action": "delete", "ok": true, "data": { "deleted": true, "id": id } }),
                format!("Deleted feedback diary `{id}`."),
            )
        }
        Ok((s, b)) => malformed(format!("delete rejected (HTTP {s}): {b}")),
        Err(e) => malformed(e),
    }
}
