//! Differential equivalence and cache-hit tests for width-invariant text measurement
//! across container width toggles (`LeafMemo.max_w`, `CoreLeaf::width_invariant_floor`).
use exact_core::{
    layout_seam::{Constraints, LayoutKind, MeasurePoints, SessionInputs, TextRequest},
    style_ir::{
        Display, FlexDirection, Selector, StyleIr, StyleOperand, StylePropId, StyleRule, StyleSite,
        StyleValue,
    },
    CoreSession, SlotId,
};
use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

fn site(pairs: &[(StylePropId, StyleValue)]) -> StyleSite {
    let rules: Vec<_> = pairs
        .iter()
        .map(|&(property, value)| StyleRule {
            selector: Selector::default(),
            specificity: 0,
            order: 0,
            property,
            operand: StyleOperand::Value(value),
        })
        .collect();
    StyleSite::new(StyleIr::compile(&rules).unwrap())
}

/// Deterministic point-space measurer. AppKit preserves pre lines at all
/// widths. Other builds exercise Android's soft wrapping of pre text.
/// - `pre`/`pre-wrap`/`pre-line` honor explicit `\n`
/// - `line-clamp` caps height to `clamp` lines
/// - `clamp == 1` + non-ASCII + finite width adds a 1pt fallback height delta (matching
///   macOS `mayNeedFallback`) so any false cache reuse from `MaxContent` is caught immediately!
fn counting_measurer(counts: Rc<RefCell<BTreeMap<String, usize>>>) -> MeasurePoints {
    Rc::new(move |req: &TextRequest<'_>| {
        *counts.borrow_mut().entry(req.text.to_owned()).or_default() += 1;
        let char_w = req.size * 0.5;
        let line_h = req.size * 1.25;
        let ws = req.typography.whitespace;
        let no_wrap = ws == 2
            || req.white_space == 1
            || (cfg!(exact_host_appkit) && (ws == 4 || req.white_space == 2));
        let keep_newlines =
            matches!(ws, 1 | 3 | 4) || (ws == 0 && matches!(req.white_space, 2 | 3 | 4));
        let clamp = if ws == 2 || req.white_space == 1 {
            1
        } else {
            req.typography.clamp as usize
        };
        let segments: Vec<&str> = if keep_newlines {
            req.text.split('\n').collect()
        } else {
            vec![req.text]
        };
        let offer = if no_wrap || !req.width.is_finite() {
            f32::INFINITY
        } else if req.min_content {
            1.0
        } else {
            req.width.max(1.0)
        };
        let mut max_w = 0.0f32;
        let mut lines = 0usize;
        for seg in segments {
            let chars = seg.chars().count();
            if chars == 0 {
                lines += 1;
                continue;
            }
            let seg_w = chars as f32 * char_w;
            if !offer.is_finite() || seg_w <= offer {
                max_w = max_w.max(seg_w);
                lines += 1;
            } else {
                let per_line = ((offer / char_w).floor() as usize).max(1);
                let seg_lines = chars.div_ceil(per_line);
                max_w = max_w.max((per_line as f32 * char_w).min(offer));
                lines += seg_lines;
            }
        }
        let shown = if clamp > 0 { lines.min(clamp) } else { lines }.max(1);
        let fallback_bump =
            if clamp == 1 && !no_wrap && req.width.is_finite() && !req.text.is_ascii() {
                1.0
            } else {
                0.0
            };
        let h = shown as f32 * line_h + fallback_bump;
        let w = if !no_wrap && req.width.is_finite() {
            max_w.min(req.width)
        } else {
            max_w
        };
        [w, h, (req.size * 0.9).min(h)]
    })
}

struct TreeHandles {
    root: SlotId,
    sidebar: SlotId,
    leaves: Vec<(&'static str, SlotId)>,
}

fn build_workspace(
    width_px: i32,
    sidebar_open: bool,
    font_size_px: i32,
    counts: Rc<RefCell<BTreeMap<String, usize>>>,
) -> (CoreSession, TreeHandles) {
    let mut s = SessionInputs {
        measure: Some(counting_measurer(counts)),
        driver: Some(|| {
            exact_core_layout::with_typography(exact_core_layout::driver_flex_without_inline())
                .unwrap()
        }),
        ..SessionInputs::from(1)
    }
    .session();
    use StylePropId as P;
    use StyleValue as V;
    let root_style = site(&[
        (P::DISPLAY, V::Display(Display::Flex)),
        (P::FLEX_DIRECTION, V::FlexDirection(FlexDirection::Row)),
        (P::WIDTH, V::Length(width_px * 64)),
        (P::HEIGHT, V::Length(832 * 64)),
    ]);
    let sidebar_style = site(&[
        (
            P::DISPLAY,
            V::Display(if sidebar_open {
                Display::Flex
            } else {
                Display::None
            }),
        ),
        (P::WIDTH, V::Length(256 * 64)),
        (P::SHRINK, V::Factor(0.0f32.to_bits())),
    ]);
    let main_style = site(&[
        (P::DISPLAY, V::Display(Display::Flex)),
        (P::FLEX_DIRECTION, V::FlexDirection(FlexDirection::Column)),
        (P::FLEX_GROW, V::Factor(1.0f32.to_bits())),
        (P::FLEX_BASIS, V::Length(0)),
        (P::MIN_WIDTH, V::Length(0)),
    ]);
    let row_style = site(&[
        (P::DISPLAY, V::Display(Display::Flex)),
        (P::FLEX_DIRECTION, V::FlexDirection(FlexDirection::Row)),
    ]);
    let fs = V::Length(font_size_px * 64);
    let plain = site(&[(P::FONT_SIZE, fs)]);
    let nowrap_ellipsis = site(&[
        (P::FONT_SIZE, fs),
        (P::WHITE_SPACE, V::Keyword(2)),
        (P::TEXT_OVERFLOW, V::Keyword(1)),
        (P::LINE_CLAMP, V::Integer(1)),
    ]);
    let pre_code = site(&[(P::FONT_SIZE, fs), (P::WHITE_SPACE, V::Keyword(4))]);
    let pre_wrap = site(&[(P::FONT_SIZE, fs), (P::WHITE_SPACE, V::Keyword(1))]);
    let clamp1 = site(&[
        (P::FONT_SIZE, fs),
        (P::LINE_CLAMP, V::Integer(1)),
        (P::TEXT_OVERFLOW, V::Keyword(1)),
    ]);
    let clamp2 = site(&[(P::FONT_SIZE, fs), (P::LINE_CLAMP, V::Integer(2))]);

    let handles = s
        .turn(|t| {
            let c0 = Constraints::default();
            let root = t.layout_node("", None, LayoutKind::Container, Constraints::new(1280 * 64, 832 * 64), root_style)?;
            let sidebar = t.layout_node("", Some(root), LayoutKind::Container, c0, sidebar_style)?;
            let main = t.layout_node("", Some(root), LayoutKind::Container, c0, main_style)?;
            let header_row = t.layout_node("", Some(main), LayoutKind::Container, c0, row_style)?;
            let mut leaves = Vec::new();
            let items: [(&'static str, SlotId, &'static str, StyleSite); 12] = [
                ("row_badge", header_row, "Ready", plain.clone()),
                ("row_title", header_row, "Row Intrinsic Title", plain.clone()),
                ("col_short", main, "Short column heading", plain.clone()),
                ("col_boundary", main, "0123456789012345678901234567890123456789", plain.clone()),
                ("col_wrap", main, "A longer wrapping paragraph that spans multiple lines at narrow widths and fewer lines when the adjacent sidebar collapses and widens the main container pane.", plain.clone()),
                ("col_nowrap", main, NOWRAP_TEXT, nowrap_ellipsis),
                ("col_pre", main, PRE_TEXT, pre_code),
                ("col_prewrap", main, "line one with explicit break\nsecond line that can wrap cleanly when the container narrows", pre_wrap),
                ("col_clamp1_ascii", main, "ASCII single line clamped title", clamp1.clone()),
                ("col_clamp1_unicode", main, "🚀 مرحبا بالعالم Unicode clamped title", clamp1),
                ("col_clamp2", main, "Clamped two-line body note with enough text to wrap onto three or four lines when narrow and two lines when wide so clamp transitions are verified.", clamp2),
                ("col_rtl", main, "مرحبا بكم في اختبار قياس النص العربي مع كلمات إنجليزية mixed words 12345", plain),
            ];
            for (name, parent, text, st) in items {
                leaves.push((name, t.layout_node(text, Some(parent), LayoutKind::Text, c0, st)?));
            }
            Ok(TreeHandles { root, sidebar, leaves })
        })
        .unwrap();
    (s, handles)
}

const NOWRAP_TEXT: &str = "Single-line nowrap preview with ellipsis that stays one line even when wider than narrow pane widths";
const PRE_TEXT: &str = "fn check(w: i32) -> bool {\n    w >= 0\n}";

fn snapshot_rects(s: &CoreSession, h: &TreeHandles) -> Vec<(&'static str, [i32; 4], i32)> {
    let reader = s.reader();
    h.leaves
        .iter()
        .map(|&(name, id)| {
            let l = reader.get(id).unwrap().layout.unwrap();
            (
                name,
                [l.rect.x, l.rect.y, l.rect.width, l.rect.height],
                l.baseline,
            )
        })
        .collect()
}

#[test]
fn width_toggles_match_fresh_layout_bit_for_bit_and_skip_invariant_remeasure() {
    let counts = Rc::new(RefCell::new(BTreeMap::new()));
    let (mut inc, h) = build_workspace(1280, true, 16, counts.clone());
    let count = |key: &str| counts.borrow().get(key).copied().unwrap_or(0);
    let height_of = |s: &CoreSession, id| s.reader().get(id).unwrap().layout.unwrap().rect.height;
    // Note: "col_boundary" is 40 chars * 8pt = 320pt intrinsic width.
    // Test sidebar open/closed + exact boundary widths (320, 319, 321, 160, 1280).
    let steps = [
        (1280, false),
        (1280, true),
        (1280, false),
        (320, false),
        (319, false),
        (321, false),
        (160, false),
        (1280, false),
        (1280, true),
    ];

    let boot_nowrap = count(NOWRAP_TEXT);
    let (_, pre_id) = h.leaves.iter().find(|&&(n, _)| n == "col_pre").unwrap();
    let boot_pre = count(PRE_TEXT);
    assert!(boot_nowrap > 0 && boot_pre > 0);

    for (w, open) in steps {
        inc.turn(|t| {
            let disp = if open { Display::Flex } else { Display::None };
            t.set_style_value(
                h.root,
                StylePropId::WIDTH,
                Some(StyleOperand::Value(StyleValue::Length(w * 64))),
            )?;
            t.set_style_value(
                h.sidebar,
                StylePropId::DISPLAY,
                Some(StyleOperand::Value(StyleValue::Display(disp))),
            )
        })
        .unwrap();

        if w == 160 {
            let lines = if cfg!(exact_host_appkit) { 3 } else { 4 };
            assert_eq!(height_of(&inc, *pre_id), lines * 20 * 64);
        }
        let (fresh, fh) = build_workspace(w, open, 16, Rc::new(RefCell::new(BTreeMap::new())));
        assert_eq!(
            snapshot_rects(&inc, &h),
            snapshot_rects(&fresh, &fh),
            "rect mismatch at width={w} open={open}"
        );
    }

    assert_eq!(
        count(NOWRAP_TEXT),
        boot_nowrap,
        "white-space: nowrap re-measured on width toggle"
    );
    if cfg!(exact_host_appkit) {
        assert_eq!(
            count(PRE_TEXT),
            boot_pre,
            "AppKit should reuse pre across widths"
        );
    } else {
        assert!(
            count(PRE_TEXT) > boot_pre,
            "a wrapping host needs a new pre measurement"
        );
    }

    // Font-size & text edits must invalidate cached nowrap/pre metrics cleanly!
    let (_, nowrap_id) = h.leaves.iter().find(|&&(n, _)| n == "col_nowrap").unwrap();
    inc.turn(|t| {
        t.set_style_value(
            *nowrap_id,
            StylePropId::FONT_SIZE,
            Some(StyleOperand::Value(StyleValue::Length(24 * 64))),
        )?;
        t.set_text(*pre_id, "line 1\nline 2\nline 3\nline 4")
    })
    .unwrap();
    assert_eq!(height_of(&inc, *nowrap_id), 30 * 64);
    assert_eq!(height_of(&inc, *pre_id), 80 * 64);
}
