use crate::root;
use exact_plan::{BindingKind, NodesId, Plan};
use exact_schema::{PropId, StyleId};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

pub(crate) const UNSUPPORTED: &str =
    "-exact-control-size requires a standalone UIKit product. Omit it or build the app with the per-app Core archive.";

pub(crate) fn sized(plan: &Plan) -> bool {
    plan.bindings
        .iter()
        .any(|b| b.kind == BindingKind::Style && b.id == StyleId::ControlSize as u16)
}

/// Capture the sizes and styles each button can select.
fn configurations_for(plan: &Plan, node: &exact_plan::NodesRow) -> Vec<(u32, u32)> {
    let mut sizes = BTreeSet::new();
    let mut styles = Vec::new();
    for binding in node.bindings.iter().map(|id| plan.binding(id)) {
        if binding.kind == BindingKind::Style
            && binding.id == StyleId::ControlSize as u16
            && !exact_core_plan::button_sizes(plan, &binding, |size| {
                sizes.insert(size);
            })
        {
            return Vec::new();
        }
        if binding.kind == BindingKind::Prop && binding.id == PropId::ButtonStyle as u16 {
            exact_core_plan::closed_string_words(plan, &binding, |word| {
                if let Some(style) = exact_core_plan::measured_button_style(word) {
                    styles.push(style);
                }
            });
        }
    }
    if styles.is_empty() {
        styles.push(1);
    }
    styles
        .into_iter()
        .flat_map(|style| sizes.iter().map(move |&size| (style, size)))
        .collect()
}

#[derive(Default)]
pub(super) struct Content {
    glass: Option<NodesId>,
    symbols: BTreeSet<(String, String)>,
    pub(super) titles: BTreeMap<(u32, u32), BTreeSet<String>>,
}

/// Qualify the face before generating its preparation set. Only images inside
/// sized native buttons need a symbol measurement before the first layout.
pub(super) fn content(plan: &Plan) -> Result<Content, (NodesId, &'static str)> {
    let mut content = Content::default();
    let by_node: Vec<_> = plan
        .nodes
        .iter()
        .map(|n| configurations_for(plan, &n))
        .collect();
    for (index, faces) in by_node.iter().enumerate() {
        for &face in faces {
            // All four glass configurations use a different factory before iOS 26.
            if (9..=12).contains(&face.0) {
                content.glass.get_or_insert(NodesId(index as u32));
            }
            content.titles.entry(face).or_default();
        }
    }
    for (index, node) in plan.nodes.iter().enumerate() {
        let image = node.node_type == exact_schema::NodeType::Image as u8;
        let text = node.node_type == exact_schema::NodeType::Text as u8;
        let custom_face = node.bindings.iter().map(|id| plan.binding(id)).any(|b| {
            b.written
                && b.kind == BindingKind::Style
                && match StyleId::from_bit(b.id.into()) {
                    Some(
                        StyleId::FontSize
                        | StyleId::FontWeight
                        | StyleId::FontFamily
                        | StyleId::FontStyle
                        | StyleId::LetterSpacing
                        | StyleId::LineHeight
                        | StyleId::WhiteSpace
                        | StyleId::LineClamp,
                    ) => true,
                    Some(StyleId::FlexDirection) => {
                        !exact_core_plan::binding_literal_value(plan, &b)
                            .is_some_and(|v| v.as_str() == Some("row"))
                    }
                    _ => false,
                }
        });
        if !text && !image && !custom_face {
            continue;
        }
        let owners = exact_core_plan::ancestor_nodes(plan, Some(NodesId(index as u32)), None);
        let Some(&owner) = owners.iter().find(|id| !by_node[id.0 as usize].is_empty()) else {
            continue;
        };
        let faces: Vec<_> = owners
            .into_iter()
            .flat_map(|id| &by_node[id.0 as usize])
            .collect();
        if custom_face {
            return Err((owner, "A sized button uses the platform title font, word wrapping and a leading symbol. Omit the face override or omit -exact-control-size."));
        }
        for binding in node
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .filter(|b| b.kind == BindingKind::Prop)
        {
            if text && binding.id == PropId::Text as u16 {
                // Core Text metrics alone do not identify UIKit's caption insets.
                // Prepare every reachable spelling, including both arms of a choice.
                if !exact_core_plan::closed_string_words(plan, &binding, |title| {
                    for &face in &faces {
                        let parts = content.titles.get_mut(face).unwrap();
                        parts.extend(
                            title
                                .trim()
                                .split(' ')
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned),
                        );
                    }
                }) {
                    return Err((owner, "A sized button needs a literal title or a choice between known titles. Omit -exact-control-size for a runtime title."));
                }
            }
            if !image || binding.id != PropId::ImageSource as u16 {
                continue;
            }
            let mut valid = true;
            let closed = exact_core_plan::closed_string_words(plan, &binding, |source| {
                let Some(role) = source.strip_prefix("symbol:") else {
                    valid = false;
                    return;
                };
                let key = exact_schema::apple_symbol_name(role);
                if key.is_empty()
                    || [role, key]
                        .iter()
                        .any(|name| name.chars().any(char::is_control))
                {
                    valid = false;
                    return;
                }
                content.symbols.insert((role.to_owned(), key.to_owned()));
            });
            if !closed || !valid {
                return Err((owner, "A sized button needs a literal system symbol or a choice between known symbols. Use a custom button for a runtime image."));
            }
        }
    }
    Ok(content)
}

pub(crate) fn target_error(
    plan: &Plan,
    manifest: &contract::Manifest,
) -> Option<(NodesId, &'static str)> {
    if !sized(plan) {
        return None;
    }
    let content = match content(plan) {
        Ok(content) => content,
        Err(message) => return Some(message),
    };
    if let Some(owner) = content.glass {
        let Ok(version) = exact_apple_stamp::plist::minimum_os(manifest, Some("16.0")) else {
            return Some((owner, "Set host.ios.minimumOS to a valid version of 26.0 or later for sized glass buttons."));
        };
        if version
            .split('.')
            .next()
            .and_then(|v| v.parse::<u32>().ok())
            .is_none_or(|major| major < 26)
        {
            return Some((owner, "A sized glass button needs host.ios.minimumOS of 26.0 or later. Use bordered on earlier systems."));
        }
    }
    None
}

pub(super) fn emit(
    plan: &Plan,
    worker: bool,
    sources: &mut Vec<PathBuf>,
    header: &mut String,
    registry: &mut String,
) {
    sources.push(root().join("apple/glass/ButtonMetrics.swift"));
    sources.push(root().join("apple/glass/ButtonEnvironment.swift"));
    let prefix = if worker {
        "exact_worker"
    } else {
        "exact_session"
    };
    *header += &format!(
        "typedef void (*ExactButtonMeasure)(void *, uint32_t, uint32_t, const uint8_t *, size_t, int32_t, int32_t, int32_t, ExactSceneMetrics *);\n\
         typedef void (*ExactButtonSymbol)(void *, const uint8_t *, size_t, ExactSceneMetrics *);\n\
         bool {prefix}_button_metrics(void *, uint64_t, void *, ExactButtonMeasure, ExactButtonSymbol, void (*)(void *));\n"
    );
    let content = content(plan).expect("button content passed target admission");
    let faces = content
        .titles
        .into_iter()
        .map(|((style, size), titles)| {
            let titles: Vec<_> = titles.into_iter().collect();
            format!("ButtonFace(style: {style}, size: {size}): {titles:?}")
        })
        .collect::<Vec<_>>()
        .join(", ");
    let symbols = content
        .symbols
        .into_iter()
        .map(|(role, key)| format!("({role:?}, {key:?})"))
        .collect::<Vec<_>>()
        .join(", ");
    *registry += &format!(
        "let publishButtonMetrics = {prefix}_button_metrics\n\
         let admittedButtonSymbols: [(String, String)] = [{symbols}]\n\
         let admittedButtons: [ButtonFace: [String]] = [{faces}]\n\
         @MainActor func buttonOpening(_ view: SessionView, _ open: Bool) -> Bool {{ false }}\n\
         @MainActor func prepareButtonMetrics(_ view: SessionView, _ raw: UnsafeMutableRawPointer, _ open: Bool) throws {{ try ButtonEnvironment.install(view, raw, open) }}\n\
         @MainActor func refreshButtonMetrics(_ view: SessionView) {{ ButtonEnvironment.refresh(view) }}\n\
         @MainActor func measuredButton(_ view: SessionView, _ style: UInt32, _ size: UInt32) -> Bool {{ admittedButtons.keys.contains(ButtonFace(style: style, size: size)) }}\n"
    );
}
