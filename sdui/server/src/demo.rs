//! Shared cross-platform SDUI showcase payload builders (`LLP 1210.000`, `LLP 1020`).
//!
//! Used identically by the runnable `sdui_demo_server` example (serving Web, iOS, and Android
//! clients) and by `sdui/server/tests/sdui_demo_e2e.rs`.

use crate::{
    compile_tex_to_wire, layout_diagram, lower_math_rules_to_vector, parse_tex_to_math_ast,
    CompiledScreen, ComponentSignature, DiagramEdge, DiagramKind, DiagramNode, DiagramSpec,
    EnvelopeManifest, JsonlCompiler, ScreenNode, ScreenSession, ScreenTemplate, StyleSpec,
};
use exact_sdui_wire::math_layout::{layout_math, GlyphMetrics, MathBox, MathTextMeasurer};
use exact_sdui_wire::{ScalarValue, StylePreset};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Mandatory Tier 2b zero-egress sandbox CSP (`LLP 1020` §2; strict CSP3 scheme grammar,
/// omitting `data:image/svg+xml` and all network origins).
pub const ARTIFACT_CSP: &str = "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src 'none'; font-src data:; connect-src 'none'; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";

/// Capability manifest shared between `apps/sdui-demo` clients and `sdui_demo_server`.
pub fn demo_manifest() -> EnvelopeManifest {
    EnvelopeManifest {
        linked_primitives: vec![
            "column".into(),
            "row".into(),
            "text".into(),
            "button".into(),
            "slider".into(),
            "kpi".into(),
            "chart".into(),
            "math".into(),
            "diagram".into(),
        ],
        forma_tokens: vec![
            "surface.primary".into(),
            "surface.elevated".into(),
            "accent.primary".into(),
        ],
        components: vec![ComponentSignature {
            name: "NoteScratchpad".into(),
            props: vec![("title".into(), "string".into())],
            slots: vec!["scratch".into()],
            schema_hash: 0x5344_5549_0001,
        }],
        server_actions: vec![
            "bump_counter".into(),
            "refresh_feed".into(),
            "toggle_unknown".into(),
        ],
        server_action_params: BTreeMap::new(),
    }
}

pub fn demo_envelope_digest() -> u64 {
    demo_manifest().envelope_digest()
}

fn spt(surface: &str, tone: &str, emphasis: &str, padding: &str, gap: &str) -> StylePreset {
    StylePreset {
        surface: StylePreset::surface_from_name(surface).unwrap_or(0),
        tone: StylePreset::tone_from_name(tone).unwrap_or(0),
        emphasis: StylePreset::emphasis_from_name(emphasis).unwrap_or(0),
        padding: StylePreset::spacing_from_name(padding).unwrap_or(0),
        gap: StylePreset::spacing_from_name(gap).unwrap_or(0),
        align: 0,
    }
}

/// Compile the declarative `FirstParty` (`X3RS`) demo screen template using `ScreenTemplate`
/// and closed `SPT1` Forma presets (`LLP 1219.000` D1, D2).
pub fn compile_demo_screen(
    section: &str,
    revision: u32,
    server_clicks: u32,
    include_unknown: bool,
) -> CompiledScreen {
    let clean_section = match section {
        "finance" => "finance",
        "study" => "study",
        _ => "overview",
    };
    let digest = demo_envelope_digest();
    let headline = match clean_section {
        "finance" => "Finance Feed — Server-driven amortization & scenario stream",
        "study" => "Study Feed — Adaptive flashcard & formula coaching stream",
        _ => "Overview Feed — Live FirstParty X3RS screen from Rust server",
    };
    let summary_text = format!(
        "Section: {clean_section} | Server revision: v{revision} | Server action clicks: {server_clicks}"
    );
    let island_note =
        format!("Server slot updated -> rev v{revision} ({clean_section}, clicks={server_clicks})");
    let toggle_label = if include_unknown {
        "Hide Unknown Component"
    } else {
        "Test Unknown Component Fallback"
    };

    let mut tpl = ScreenTemplate::new(
        format!("sdui-demo-{clean_section}"),
        format!("SDUI Showcase — {clean_section}"),
        digest,
    );
    tpl.column(spt("none", "default", "body", "none", "md"), |root| {
        root.card(spt("card", "default", "body", "md", "sm"), |header| {
            header.slot_text(
                "headline",
                spt("none", "default", "title", "none", "none"),
                headline,
            );
            header.slot_text(
                "summary",
                spt("none", "muted", "caption", "none", "none"),
                summary_text,
            );
        });
        root.island("NoteScratchpad", "scratch", None, |isl| {
            isl.slot_text(
                "island_status",
                spt("accent-soft", "accent", "body", "sm", "none"),
                island_note,
            );
        });
        root.row(spt("none", "default", "body", "none", "sm"), |actions| {
            actions.button(
                spt("accent-soft", "accent", "strong", "sm", "none"),
                "Server Action (+1)",
                "bump_counter",
            );
            actions.button(
                spt("subtle", "default", "strong", "sm", "none"),
                "Refresh X3RS Screen",
                "refresh_feed",
            );
            actions.slot_button(
                "toggle_btn",
                spt("bordered", "default", "body", "sm", "none"),
                toggle_label,
                "toggle_unknown",
            );
        });
        if include_unknown {
            let fallback = ScreenNode::Text {
                slot: None,
                style: StyleSpec::from(spt("danger-soft", "warning", "caption", "sm", "none")),
                text: "Fallback: FutureChartV9 is unknown on this binary and degraded safely to primitive text."
                    .into(),
            };
            root.island("FutureChartV9", "experimental", Some(fallback), |_| {});
        }
    });
    tpl.compile(revision).expect("demo ScreenTemplate compiles")
}

/// Encode a single-frame `FirstParty` `X3RS` skeleton (`application/vnd.exact.x3rs+bin`).
pub fn build_screen_x3rs(
    section: &str,
    revision: u32,
    server_clicks: u32,
    include_unknown: bool,
) -> Vec<u8> {
    compile_demo_screen(section, revision, server_clicks, include_unknown).skeleton_bytes
}

/// Encode a bounded length-prefixed `FirstParty` `X3RS` stream (`application/vnd.exact.x3rs+stream`)
/// containing `[Init, Skeleton, Done]` (or `[Init, SlotDelta, Done]` when `client_skeleton_id`
/// matches the live skeleton structure for zero-teardown in-place patching).
pub fn build_screen_x3rs_stream(
    section: &str,
    revision: u32,
    server_clicks: u32,
    include_unknown: bool,
    client_skeleton_id: Option<u64>,
    seq: u64,
) -> Vec<u8> {
    let clean_section = match section {
        "finance" => "finance",
        "study" => "study",
        _ => "overview",
    };
    // Build a stable skeleton baseline (version 1) for matching in-place SlotDelta updates.
    let base = compile_demo_screen(clean_section, 1, 0, include_unknown);
    let summary_text = format!(
        "Section: {clean_section} | Server revision: v{revision} | Server action clicks: {server_clicks}"
    );
    let island_note =
        format!("Server slot updated -> rev v{revision} ({clean_section}, clicks={server_clicks})");
    if client_skeleton_id == Some(base.skeleton_id) {
        let mut session = ScreenSession::new(base.clone());
        // Advance seq to caller's monotonic counter so re-sent deltas are never dropped as stale.
        let patches: Vec<(u16, ScalarValue)> = [
            ("summary", ScalarValue::Str(summary_text)),
            ("island_status", ScalarValue::Str(island_note)),
        ]
        .into_iter()
        .filter_map(|(k, v)| base.slots.get(k).map(|&idx| (idx, v)))
        .collect();
        let _ = &mut session;
        let delta = crate::ScreenBuilder::encode_slot_delta(base.skeleton_id, seq.max(1), patches);
        return base.encode_delta_stream(&delta);
    }
    if revision == 1 && server_clicks == 0 {
        return base.stream_bytes;
    }
    let mut session = ScreenSession::new(base.clone());
    let delta = session
        .diff(&[
            ("summary", ScalarValue::Str(summary_text)),
            ("island_status", ScalarValue::Str(island_note)),
        ])
        .expect("demo slot diff");
    base.encode_stream_with_delta(delta.as_deref())
}

/// Build a fresh [`ScreenSession`] for `section` suitable for single-owner channel management
/// inside [`crate::PushHub`] (`LLP 1222.001` D2, D4).
pub fn compile_demo_screen_session(section: &str, include_unknown: bool) -> ScreenSession {
    let clean_section = match section {
        "finance" => "finance",
        "study" => "study",
        _ => "overview",
    };
    ScreenSession::new(compile_demo_screen(clean_section, 1, 0, include_unknown))
}

/// Build the exact `(summary, island_status)` slot update values for a demo feed revision.
pub fn demo_screen_slot_updates(
    section: &str,
    revision: u32,
    server_clicks: u32,
) -> (String, String) {
    let clean_section = match section {
        "finance" => "finance",
        "study" => "study",
        _ => "overview",
    };
    let summary_text = format!(
        "Section: {clean_section} | Server revision: v{revision} | Server action clicks: {server_clicks}"
    );
    let island_note =
        format!("Server slot updated -> rev v{revision} ({clean_section}, clicks={server_clicks})");
    (summary_text, island_note)
}

/// Build the raw `(skeleton_id, init_frame, skeleton_frame, delta_frame)` components for
/// persistent binary `X3RS` push distribution via [`crate::PushHub`] (`LLP 1220.000` D2).
pub fn build_screen_x3rs_push_frames(
    section: &str,
    revision: u32,
    server_clicks: u32,
    include_unknown: bool,
    seq: u64,
) -> (u64, Vec<u8>, Vec<u8>, Vec<u8>) {
    let clean_section = match section {
        "finance" => "finance",
        "study" => "study",
        _ => "overview",
    };
    let base = compile_demo_screen(clean_section, 1, 0, include_unknown);
    let summary_text = format!(
        "Section: {clean_section} | Server revision: v{revision} | Server action clicks: {server_clicks}"
    );
    let island_note =
        format!("Server slot updated -> rev v{revision} ({clean_section}, clicks={server_clicks})");
    let patches: Vec<(u16, ScalarValue)> = [
        ("summary", ScalarValue::Str(summary_text)),
        ("island_status", ScalarValue::Str(island_note)),
    ]
    .into_iter()
    .filter_map(|(k, v)| base.slots.get(k).map(|&idx| (idx, v)))
    .collect();
    let delta = crate::ScreenBuilder::encode_slot_delta(base.skeleton_id, seq.max(1), patches);
    (
        base.skeleton_id,
        base.init_bytes,
        base.skeleton_bytes,
        delta,
    )
}

/// Encode a Sandboxed `X3WD` interactive mortgage calculator + 30-year amortization `<chart>`
/// styled with closed `SPT1` Forma presets (`LLP 1219.000` D1).
pub fn build_mortgage_x3wd() -> Vec<u8> {
    let jsonl = concat!(
        "{\"op\":\"init\",\"id\":\"demo-mortgage\",\"title\":\"Mortgage Calculator\"}\n",
        "{\"op\":\"cell\",\"id\":\"loan\",\"kind\":\"number\",\"value\":400000}\n",
        "{\"op\":\"cell\",\"id\":\"apr\",\"kind\":\"number\",\"value\":6.5}\n",
        "{\"op\":\"cell\",\"id\":\"years\",\"kind\":\"number\",\"value\":30}\n",
        "{\"op\":\"calc\",\"id\":\"r\",\"expr\":\"(apr / 100) / 12\"}\n",
        "{\"op\":\"calc\",\"id\":\"n\",\"expr\":\"years * 12\"}\n",
        "{\"op\":\"calc\",\"id\":\"pmt\",\"expr\":\"loan * r * pow(1 + r, n) / (pow(1 + r, n) - 1)\"}\n",
        "{\"op\":\"calc\",\"id\":\"total_interest\",\"expr\":\"pmt * n - loan\"}\n",
        "{\"op\":\"series\",\"id\":\"amort\",\"var\":\"y\",\"from\":1,\"to\":\"years\",\"max\":60,\"x\":\"y\",\"y\":\"loan * (1 - y / years)\"}\n",
        "{\"op\":\"node\",\"id\":\"l_loan\",\"parent\":\"root\",\"kind\":\"text\",\"text\":\"Loan amount: ${loan}\",\"style\":{\"emphasis\":\"strong\"}}\n",
        "{\"op\":\"node\",\"id\":\"s_loan\",\"parent\":\"root\",\"kind\":\"slider\",\"cell\":\"loan\",\"min\":50000,\"max\":1000000,\"step\":10000,\"fmt\":\"USD\"}\n",
        "{\"op\":\"node\",\"id\":\"l_apr\",\"parent\":\"root\",\"kind\":\"text\",\"text\":\"Interest rate: {apr}% APR\",\"style\":{\"emphasis\":\"strong\"}}\n",
        "{\"op\":\"node\",\"id\":\"s_apr\",\"parent\":\"root\",\"kind\":\"slider\",\"cell\":\"apr\",\"min\":3,\"max\":10,\"step\":0.25}\n",
        "{\"op\":\"node\",\"id\":\"l_years\",\"parent\":\"root\",\"kind\":\"text\",\"text\":\"Loan term: {years} years\",\"style\":{\"emphasis\":\"strong\"}}\n",
        "{\"op\":\"node\",\"id\":\"s_years\",\"parent\":\"root\",\"kind\":\"slider\",\"cell\":\"years\",\"min\":10,\"max\":30,\"step\":5}\n",
        "{\"op\":\"node\",\"id\":\"l_pmt\",\"parent\":\"root\",\"kind\":\"text\",\"text\":\"Monthly payment\",\"style\":{\"tone\":\"muted\",\"emphasis\":\"caption\"}}\n",
        "{\"op\":\"node\",\"id\":\"k_pmt\",\"parent\":\"root\",\"kind\":\"kpi\",\"ref\":\"pmt\",\"fmt\":\"USD\",\"style\":{\"surface\":\"accent-soft\",\"tone\":\"accent\",\"emphasis\":\"metric\",\"padding\":\"sm\"}}\n",
        "{\"op\":\"node\",\"id\":\"l_int\",\"parent\":\"root\",\"kind\":\"text\",\"text\":\"Total interest\",\"style\":{\"tone\":\"muted\",\"emphasis\":\"caption\"}}\n",
        "{\"op\":\"node\",\"id\":\"k_int\",\"parent\":\"root\",\"kind\":\"kpi\",\"ref\":\"total_interest\",\"fmt\":\"USD\",\"style\":{\"surface\":\"subtle\",\"emphasis\":\"metric\",\"padding\":\"sm\"}}\n",
        "{\"op\":\"node\",\"id\":\"c_amort\",\"parent\":\"root\",\"kind\":\"chart\",\"mark\":\"area\",\"series\":\"amort\",\"fmt\":\"USD\"}\n",
        "{\"op\":\"done\"}\n"
    );
    let (frames, degraded) =
        JsonlCompiler::compile_document(jsonl).expect("demo mortgage JSONL compiles");
    assert_eq!(
        degraded, 0,
        "demo mortgage JSONL must have 0 degraded calcs"
    );
    frames[frames.len() - 2].bytes.clone()
}

/// Encode a Sandboxed `X3WD` interactive 3-question SDUI architecture quiz with gesture-gated emit
/// and closed `SPT1` Forma styling (`LLP 1219.000` D1).
pub fn build_quiz_x3wd() -> Vec<u8> {
    let jsonl = concat!(
        "{\"op\":\"init\",\"id\":\"demo-quiz\",\"title\":\"SDUI Architecture Quiz\"}\n",
        "{\"op\":\"cell\",\"id\":\"step\",\"kind\":\"number\",\"value\":0}\n",
        "{\"op\":\"cell\",\"id\":\"score\",\"kind\":\"number\",\"value\":0}\n",
        "{\"op\":\"table\",\"id\":\"qs\",\"cols\":[\"q\",\"a\",\"b\",\"ans\"]}\n",
        "{\"op\":\"row\",\"table\":\"qs\",\"vals\":[\"1. Which binary wire profile isolates untrusted AI widgets?\",\"X3WD (Sandboxed)\",\"X3RS (FirstParty)\",\"a\"]}\n",
        "{\"op\":\"row\",\"table\":\"qs\",\"vals\":[\"2. How many live WebViews mount inside a recycled chat list?\",\"One per visible row\",\"Zero (ephemeral detent sheet only)\",\"b\"]}\n",
        "{\"op\":\"row\",\"table\":\"qs\",\"vals\":[\"3. What executes slider formulas inside X3WD widgets?\",\"Bounded acyclic State Cell DAG\",\"Arbitrary eval() JavaScript\",\"a\"]}\n",
        "{\"op\":\"calc\",\"id\":\"cur_q\",\"expr\":\"qs[step].q\"}\n",
        "{\"op\":\"calc\",\"id\":\"cur_a\",\"expr\":\"qs[step].a\"}\n",
        "{\"op\":\"calc\",\"id\":\"cur_b\",\"expr\":\"qs[step].b\"}\n",
        "{\"op\":\"calc\",\"id\":\"cur_ans\",\"expr\":\"qs[step].ans\"}\n",
        "{\"op\":\"node\",\"id\":\"status\",\"parent\":\"root\",\"kind\":\"text\",\"text\":\"Question {step + 1} of 3 | Score: {score}\",\"when\":\"step < 3\",\"style\":{\"tone\":\"muted\",\"emphasis\":\"caption\"}}\n",
        "{\"op\":\"node\",\"id\":\"qtext\",\"parent\":\"root\",\"kind\":\"text\",\"ref\":\"cur_q\",\"when\":\"step < 3\",\"style\":{\"emphasis\":\"strong\"}}\n",
        "{\"op\":\"node\",\"id\":\"btn_a\",\"parent\":\"root\",\"kind\":\"button\",\"label\":\"A: {cur_a}\",\"when\":\"step < 3\",\"style\":{\"surface\":\"subtle\",\"padding\":\"sm\"},\"onPress\":{\"set\":{\"score\":\"cur_ans == \\\"a\\\" ? score + 1 : score\",\"step\":\"step + 1\"}}}\n",
        "{\"op\":\"node\",\"id\":\"btn_b\",\"parent\":\"root\",\"kind\":\"button\",\"label\":\"B: {cur_b}\",\"when\":\"step < 3\",\"style\":{\"surface\":\"subtle\",\"padding\":\"sm\"},\"onPress\":{\"set\":{\"score\":\"cur_ans == \\\"b\\\" ? score + 1 : score\",\"step\":\"step + 1\"}}}\n",
        "{\"op\":\"node\",\"id\":\"done_txt\",\"parent\":\"root\",\"kind\":\"text\",\"text\":\"Quiz complete! Final score: {score}/3\",\"when\":\"step == 3\",\"style\":{\"surface\":\"success-soft\",\"tone\":\"success\",\"emphasis\":\"strong\",\"padding\":\"sm\"}}\n",
        "{\"op\":\"node\",\"id\":\"btn_emit\",\"parent\":\"root\",\"kind\":\"button\",\"label\":\"Emit Score WidgetEvent\",\"when\":\"step == 3\",\"style\":{\"surface\":\"accent-soft\",\"tone\":\"accent\",\"emphasis\":\"strong\",\"padding\":\"sm\"},\"onPress\":{\"emit\":{\"action\":\"submit_quiz_score\",\"payload\":{\"score\":\"score\"}}}}\n",
        "{\"op\":\"node\",\"id\":\"btn_reset\",\"parent\":\"root\",\"kind\":\"button\",\"label\":\"Restart Quiz\",\"when\":\"step == 3\",\"style\":{\"surface\":\"bordered\",\"padding\":\"sm\"},\"onPress\":{\"set\":{\"step\":0,\"score\":0}}}\n",
        "{\"op\":\"done\"}\n"
    );
    let (frames, degraded) =
        JsonlCompiler::compile_document(jsonl).expect("demo quiz JSONL compiles");
    assert_eq!(degraded, 0, "demo quiz JSONL must have 0 degraded calcs");
    frames[frames.len() - 2].bytes.clone()
}

struct DemoMeasurer;

impl MathTextMeasurer for DemoMeasurer {
    fn measure(&self, text: &str, font_size_pt: f32, bold: bool) -> GlyphMetrics {
        let scale = if bold { 1.12 } else { 1.0 };
        GlyphMetrics {
            width: text.chars().count().max(1) as f32 * font_size_pt * 0.62 * scale,
            ascent: font_size_pt * 0.82,
            descent: font_size_pt * 0.22,
        }
    }
}

fn math_box_to_json(box_node: &MathBox) -> Value {
    match box_node {
        MathBox::Row(items) => json!({
            "t": "row",
            "items": items.iter().map(math_box_to_json).collect::<Vec<_>>(),
        }),
        MathBox::Ident(v) => json!({ "t": "mi", "v": v }),
        MathBox::Number(v) => json!({ "t": "mn", "v": v }),
        MathBox::Op(v) => json!({ "t": "mo", "v": v }),
        MathBox::Text(v) => json!({ "t": "mtext", "v": v }),
        MathBox::Frac { num, den } => json!({
            "t": "frac",
            "num": math_box_to_json(num),
            "den": math_box_to_json(den),
        }),
        MathBox::Sqrt { body, index } => {
            if let Some(idx) = index {
                json!({ "t": "sqrt", "body": math_box_to_json(body), "index": math_box_to_json(idx) })
            } else {
                json!({ "t": "sqrt", "body": math_box_to_json(body) })
            }
        }
        MathBox::Sup { base, sup } => json!({
            "t": "sup",
            "base": math_box_to_json(base),
            "sup": math_box_to_json(sup),
        }),
        MathBox::Sub { base, sub } => json!({
            "t": "sub",
            "base": math_box_to_json(base),
            "sub": math_box_to_json(sub),
        }),
        MathBox::SubSup { base, sub, sup } => json!({
            "t": "subsup",
            "base": math_box_to_json(base),
            "sub": math_box_to_json(sub),
            "sup": math_box_to_json(sup),
        }),
        MathBox::Delimited { open, body, close } => json!({
            "t": "delim",
            "open": open,
            "body": math_box_to_json(body),
            "close": close,
        }),
        MathBox::Matrix { rows } => json!({
            "t": "matrix",
            "rows": rows.iter().map(|r| r.iter().map(math_box_to_json).collect::<Vec<_>>()).collect::<Vec<_>>(),
        }),
    }
}

pub const MORTGAGE_TEX: &str = r"M = P \frac{r (1 + r)^n}{(1 + r)^n - 1}";

/// Shared flowchart geometry and positioned labels for native and web hosts.
pub fn demo_diagram() -> crate::DiagramLowering {
    let spec = DiagramSpec {
        kind: DiagramKind::Flowchart,
        nodes: vec![
            DiagramNode {
                id: "server".into(),
                label: "Rust SDUI Server".into(),
            },
            DiagramNode {
                id: "wire".into(),
                label: "X3RS / X3WD Wire".into(),
            },
            DiagramNode {
                id: "arena".into(),
                label: "CoreSession SubArena".into(),
            },
            DiagramNode {
                id: "native".into(),
                label: "iOS UIKit + Android HWUI".into(),
            },
            DiagramNode {
                id: "web".into(),
                label: "Web Strict-CSP DOM".into(),
            },
        ],
        edges: vec![
            DiagramEdge {
                from: "server".into(),
                to: "wire".into(),
                label: Some("binary".into()),
            },
            DiagramEdge {
                from: "wire".into(),
                to: "arena".into(),
                label: Some("validated".into()),
            },
            DiagramEdge {
                from: "arena".into(),
                to: "native".into(),
                label: Some("FFI / JNI".into()),
            },
            DiagramEdge {
                from: "arena".into(),
                to: "web".into(),
                label: Some("ESM + SRI".into()),
            },
        ],
    };
    layout_diagram(&spec).expect("demo diagram lays out")
}

/// Build the server-lowered `<math>` (TeX -> MathBox AST + binary wire + native VectorScene rules)
/// and `<diagram>` (auto-laid-out SDUI architecture flowchart) payload for Web and native clients.
pub fn build_math_diagram_payload() -> Value {
    let tex = MORTGAGE_TEX;
    let ast = parse_tex_to_math_ast(tex).expect("demo TeX parses");
    let math_wire = compile_tex_to_wire(tex).expect("demo TeX encodes");
    let math_layout = layout_math(&ast, 18.0, false, &DemoMeasurer);
    let math_rules_wire = lower_math_rules_to_vector(&math_layout).expect("math rules vector");

    let lowered = demo_diagram();

    // Deterministic node/edge coordinates matching the flowchart tiers for `mountDiagram`.
    let web_nodes = json!([
        { "x": 16,  "y": 16,  "w": 168, "h": 42, "r": 8 },
        { "x": 224, "y": 16,  "w": 168, "h": 42, "r": 8 },
        { "x": 432, "y": 16,  "w": 176, "h": 42, "r": 8 },
        { "x": 224, "y": 116, "w": 184, "h": 42, "r": 8 },
        { "x": 432, "y": 116, "w": 176, "h": 42, "r": 8 },
    ]);
    let web_edges = json!([
        { "d": "M 184 37 L 224 37" },
        { "d": "M 392 37 L 432 37" },
        { "d": "M 520 58 L 316 116" },
        { "d": "M 520 58 L 520 116" },
    ]);
    let web_labels: Vec<Value> = lowered
        .labels
        .iter()
        .map(|l| json!({ "text": l.text }))
        .collect();

    json!({
        "tex": tex,
        "mathAst": math_box_to_json(&ast),
        "mathWireBytes": math_wire.len(),
        "mathRuleVectorBytes": math_rules_wire.len(),
        "diagram": {
            "arenaId": 300,
            "width": 624,
            "height": 178,
            "nodes": web_nodes,
            "edges": web_edges,
            "labels": web_labels,
            "nativeVectorBytes": lowered.wire.len(),
            "nativeLayoutSize": [lowered.width, lowered.height],
        }
    })
}

/// Self-contained interactive HTML5 canvas artifact document executed inside the Tier 2b jail
/// across Web (`<iframe sandbox="allow-scripts">`), iOS (`WKWebView`), and Android (`WebView`).
pub fn build_pendulum_artifact_html() -> String {
    r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>Orbital Pendulum Artifact</title>
<style>
  * { box-sizing: border-box; }
  body { margin: 0; padding: 14px; font-family: system-ui, -apple-system, sans-serif; background: #0f172a; color: #e2e8f0; }
  .bar { display: flex; flex-wrap: wrap; gap: 8px; align-items: center; margin-bottom: 10px; }
  button { background: #2563eb; color: #fff; border: 0; border-radius: 6px; padding: 7px 12px; font-weight: 600; cursor: pointer; font-size: 13px; }
  button.warn { background: #b45309; }
  canvas { width: 100%; height: 220px; display: block; border-radius: 10px; background: #020617; border: 1px solid #1e293b; }
  #hud { margin-top: 8px; font-size: 12px; color: #94a3b8; font-family: ui-monospace, monospace; }
</style>
</head>
<body>
  <div class="bar">
    <button id="btn-boost" type="button">Boost Orbit</button>
    <button id="btn-event" type="button">Send Typed WidgetEvent</button>
    <button id="btn-jail" class="warn" type="button">Test Exfiltration Jail</button>
  </div>
  <canvas id="sim" width="560" height="220"></canvas>
  <div id="hud">Tier 2b isolated canvas ready (origin: null / sandbox).</div>
<script>
const canvas = document.getElementById("sim");
const ctx = canvas.getContext("2d");
const hud = document.getElementById("hud");
let a1 = 1.25, a2 = 2.1, w1 = 0.035, w2 = -0.055, ticks = 0;
const trail = [];

function emitToHost(action, payload) {
  const msg = { t: "e", a: action, g: true, p: payload };
  const raw = JSON.stringify({ action, payload });
  try {
    if (window.parent && window.parent !== window) window.parent.postMessage(msg, "*");
  } catch (_) {}
  try {
    window.webkit?.messageHandlers?.exactArtifactBridge?.postMessage(raw);
  } catch (_) {}
  try {
    window.exactArtifactBridge?.postMessage(raw);
  } catch (_) {}
}

function step() {
  ticks += 1;
  a1 += w1;
  a2 += w2;
  const cx = canvas.width / 2, cy = 42, l1 = 68, l2 = 64;
  const x1 = cx + Math.sin(a1) * l1, y1 = cy + Math.cos(a1) * l1;
  const x2 = x1 + Math.sin(a2) * l2, y2 = y1 + Math.cos(a2) * l2;
  trail.push([x2, y2]);
  if (trail.length > 80) trail.shift();

  ctx.fillStyle = "rgba(2,6,23,0.35)";
  ctx.fillRect(0, 0, canvas.width, canvas.height);

  ctx.beginPath();
  for (let i = 0; i < trail.length; i++) {
    if (i === 0) ctx.moveTo(trail[i][0], trail[i][1]);
    else ctx.lineTo(trail[i][0], trail[i][1]);
  }
  ctx.strokeStyle = "#38bdf8";
  ctx.lineWidth = 2;
  ctx.stroke();

  ctx.beginPath();
  ctx.moveTo(cx, cy); ctx.lineTo(x1, y1); ctx.lineTo(x2, y2);
  ctx.strokeStyle = "#e2e8f0";
  ctx.lineWidth = 2;
  ctx.stroke();

  for (const [x, y, c] of [[x1, y1, "#60a5fa"], [x2, y2, "#f472b6"]]) {
    ctx.beginPath();
    ctx.arc(x, y, 6, 0, Math.PI * 2);
    ctx.fillStyle = c;
    ctx.fill();
  }
  requestAnimationFrame(step);
}
requestAnimationFrame(step);

try {
  if (window.parent && window.parent !== window) {
    window.parent.postMessage({ t: "r", h: 330 }, "*");
  }
} catch (_) {}

document.getElementById("btn-boost").addEventListener("click", () => {
  w1 = w1 > 0 ? 0.075 : -0.075;
  w2 = -w2 * 1.15;
  hud.textContent = `Orbit boosted (ticks=${ticks})`;
});

document.getElementById("btn-event").addEventListener("click", () => {
  const payload = { ticks, angularVelocity: Number(Math.abs(w1).toFixed(3)) };
  emitToHost("artifact_checkpoint", payload);
  hud.textContent = `Sent <= 4 KiB WidgetEvent: ${JSON.stringify(payload)}`;
});

document.getElementById("btn-jail").addEventListener("click", async () => {
  let storageBlocked = false;
  let fetchBlocked = false;
  try {
    window.localStorage.setItem("exfil", "secret");
  } catch (_) {
    storageBlocked = true;
  }
  try {
    const res = await fetch("https://example.com/exfil");
    if (!res.ok) fetchBlocked = true;
  } catch (_) {
    fetchBlocked = true;
  }
  const summary = `JAIL CHECK -> localStorage blocked: ${storageBlocked}, fetch blocked: ${fetchBlocked}`;
  hud.textContent = summary;
  emitToHost("artifact_jail_probe", { storageBlocked, fetchBlocked });
});
</script>
</body>
</html>"##.to_owned()
}
