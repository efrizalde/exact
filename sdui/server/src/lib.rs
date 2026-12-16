//! Server-only Exact SDUI authoring SDK: flat JSONL + infix-formula lowering into
//! parserless binary `X3WD` streams, bounded TeX math & diagram lowering, and
//! `FirstParty` `X3RS` `ScreenBuilder` + TypeScript SDK codegen (`LLP 1210.000` D3–D6).
//!
//! Client apps never link this crate (`P9`); they link only `exact-sdui-wire` + `exact-sdui-host`.
#![forbid(unsafe_code)]

pub mod assistant;
pub mod contract_screen;
pub mod demo;
pub mod diagnostics;
pub mod diagram;
pub mod expr_parser;
pub mod jsonl;
pub mod math;
pub mod push;
pub mod sdk;
pub mod template;

pub use contract_screen::{compile_plan_to_screen, ContractScreenBundle};
pub use diagnostics::{
    dry_run_widget, is_within_one_edit, suggest_closest, widget_schema_card, DryRunReport,
    JsonlDiagnostic,
};
pub use diagram::{
    layout_diagram, DiagramEdge, DiagramKind, DiagramLowering, DiagramNode, DiagramSpec,
    DiagramTextLabel, MAX_DIAGRAM_EDGES, MAX_DIAGRAM_NODES,
};
pub use expr_parser::{parse_formula, ParseCtx, ParseError};
pub use jsonl::{JsonlCompiler, StreamFrame};
pub use math::{
    compile_tex_to_wire, lower_math_rules_to_vector, parse_tex_to_math_ast, MAX_TEX_INPUT_BYTES,
};
pub use push::{PushHub, PushSubscription, MAX_HISTORY, MAX_SUBSCRIBER_QUEUE};
pub use sdk::{validate_first_party_url, ComponentSignature, EnvelopeManifest, ScreenBuilder};
pub use template::{
    CompiledScreen, NamedSlotMap, NodeScope, ScreenNode, ScreenSession, ScreenTemplate, StyleSpec,
    TemplateError,
};
