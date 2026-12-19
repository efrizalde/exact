//! Admission helpers for per-node binding checks and repeated box-style summaries.
use super::*;
use exact_core::layout_seam::eligibility::{BoxKind, BoxSummary};

#[derive(Default, PartialEq)]
pub(super) struct CheckedBinding {
    pub(super) rule_idx: u32,
    pub(super) literal: Option<translate::Binding>,
    pub(super) computed: bool,
    pub(super) themed_display: bool,
    pub(super) block_choice: Option<bool>,
    pub(super) check_press_target: bool,
    pub(super) percent_block_offset: bool,
    pub(super) border: u8,
    pub(super) written: bool,
    pub(super) node_check: bool,
    pub(super) refused_layout: bool,
    pub(super) refused_axis: Option<&'static str>,
}

pub(super) struct BindingPage {
    pub(super) indices: Vec<u16>,
    pub(super) rows: Vec<CheckedBinding>,
}

const BOX_SLOTS: usize = 512;

pub(super) struct BoxCache {
    slots: [u16; BOX_SLOTS],
    entries: Vec<(u8, Vec<u32>, BoxSummary, Vec<String>)>,
}

impl BoxCache {
    pub(super) fn new() -> Self {
        Self {
            slots: [0; BOX_SLOTS],
            entries: Vec::new(),
        }
    }

    pub(super) fn inspect_or_cached(
        &mut self,
        cacheable: bool,
        kind: BoxKind,
        direct_child: bool,
        sig: &[u32],
        mut record_gap: impl FnMut(&str),
        build: impl FnOnce(BoxKind, &mut dyn FnMut(String)) -> BoxSummary,
    ) -> BoxSummary {
        if !cacheable {
            return build(kind, &mut |key| record_gap(&key));
        }
        let kind_bits = u8::from(kind.text)
            | (u8::from(kind.button) << 1)
            | (u8::from(kind.button_box) << 2)
            | (u8::from(kind.control) << 3)
            | (u8::from(kind.field) << 4)
            | (u8::from(kind.image) << 5)
            | (u8::from(kind.metadata) << 6)
            | (u8::from(kind.image && direct_child) << 7);
        let h = sig.iter().fold(u64::from(kind_bits), |h, &id| {
            (h ^ u64::from(id)).wrapping_mul(0xbf58_476d_1ce4_e5b9)
        });
        let mut pos = ((h ^ (h >> 31)) as usize) & (BOX_SLOTS - 1);
        while self.slots[pos] != 0 {
            let entry = &self.entries[self.slots[pos] as usize - 1];
            if entry.0 == kind_bits && entry.1 == sig {
                entry.3.iter().for_each(|key| record_gap(key));
                return entry.2;
            }
            pos = (pos + 1) & (BOX_SLOTS - 1);
        }
        let store = self.entries.len() < BOX_SLOTS / 2;
        let mut gaps = Vec::new();
        let summary = build(kind, &mut |key| {
            record_gap(&key);
            if store {
                gaps.push(key);
            }
        });
        if store {
            self.slots[pos] = self.entries.len() as u16 + 1;
            self.entries.push((kind_bits, sig.to_vec(), summary, gaps));
        }
        summary
    }
}

pub(super) fn needs_node_check<const SELECT: u32>(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    rule: Option<Lower>,
    computed: bool,
) -> bool {
    use vocab::StyleId::*;
    if b.kind == BindingKind::Prop {
        return b.id == vocab::PropId::TransformDragFor as u16;
    }
    match vocab::StyleId::from_bit(u32::from(b.id)) {
        #[cfg(any(not(exact_core_product), exact_vectors))]
        Some(Transform) => rule.is_some(),
        Some(
            ControlSize | ClipRule | FieldSizing | Resize | BackgroundImage | TransformOrigin
            | SymbolRendering | SymbolPalette | Rotate | RotateAxis | LayoutTransition,
        ) => true,
        Some(FlexDirection) => sites::reverses_scroll(p, b),
        Some(OverflowX | GridTemplateColumns | Display) => SELECT & BOUND_STYLE != 0 && computed,
        _ => {
            (const { SELECT & support::PLAIN_TEXT_NONE != 0 }
                && rule.is_some()
                && style_selection::opt_out_row(b.id))
                || (SELECT & HIDDEN_TEXT != 0 && visibility::declaration(b))
        }
    }
}
