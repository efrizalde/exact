use super::{css_whitespace, parity, Child, Document};
use exact_layout::*;

fn fixed(tracks: &[GridTrackSize]) -> bool {
    !tracks.is_empty()
        && tracks
            .iter()
            .all(|t| matches!(t, GridTrackSize::Length(LengthValue::Px(_))))
}

// With no items or variable tracks the min-content and max-content sizes
// coincide. Moving the static position cannot change the fit between them.
pub(super) fn fixed_empty_grid(doc: &Document<'_>, i: usize, computed: &parity::Computed) -> bool {
    let s = &computed.style;
    s.display == Display::Grid
        && !s.hypothetical_inline
        && s.leaf_sizing == LeafSizing::Intrinsic
        && s.aspect_ratio.is_none()
        && s.overflow == [Overflow::Visible; 2]
        && s.inset == [LengthValue::Auto; 4]
        && s.size == [LengthValue::Auto; 2]
        && s.min_size == [LengthValue::Auto; 2]
        && s.max_size == [LengthValue::Auto; 2]
        && [0, 1].into_iter().all(|axis| {
            matches!(
                abspos_self_alignment(s, axis),
                GridAlignment::Standard(AlignSelf::Auto | AlignSelf::Normal)
            )
        })
        && s.padding
            .into_iter()
            .chain(s.margin)
            .chain(s.gap)
            .all(|v| matches!(v, LengthValue::Px(_)))
        && s.grid_container.auto_repeat.iter().all(Option::is_none)
        && [&s.grid.columns, &s.grid.rows]
            .into_iter()
            .all(|tracks| tracks.is_empty() || fixed(tracks))
        && computed.text.white_space == WhiteSpace::Normal
        && doc.elements[i]
            .children
            .iter()
            .all(|c| matches!(c, Child::Text(t) if css_whitespace(t)))
}

fn stretches(align: GridAlignment) -> bool {
    matches!(
        align,
        GridAlignment::Standard(AlignSelf::Auto | AlignSelf::Normal | AlignSelf::Stretch)
    )
}

fn stretched_block(item: &BoxStyle) -> bool {
    item.display == Display::Block
        && item.position == Position::Static
        && item.writing == Writing::default()
        && item.overflow == [Overflow::Visible; 2]
        && item.leaf_sizing == LeafSizing::Intrinsic
        && item.aspect_ratio.is_none()
        && item.min_size == [LengthValue::Auto; 2]
        && item.max_size == [LengthValue::Auto; 2]
        && matches!(
            item.size,
            [LengthValue::Auto | LengthValue::Px(_), LengthValue::Auto]
        )
        && !item.margin.contains(&LengthValue::Auto)
        && stretches(item.grid_item.align_self)
        && stretches(item.grid_item.justify_self)
}

pub(super) fn independent(doc: &Document<'_>, computed: &[parity::Computed], grid: usize) -> bool {
    let style = &computed[grid].style;
    let container = &style.grid_container;
    if style.display != Display::Grid
        || computed[grid].text.white_space != WhiteSpace::Normal
        || style.position != Position::Relative
        || style.writing != Writing::default()
        || style.overflow != [Overflow::Visible; 2]
        || !stretches(container.align_items)
        || !stretches(container.justify_items)
        || container.auto_repeat.iter().any(Option::is_some)
        || !fixed(&style.grid.columns)
        || !fixed(&style.grid.rows)
    {
        return false;
    }
    let fixed_columns = fixed(&container.auto_tracks[0]);
    let fixed_rows = fixed(&container.auto_tracks[1]);
    let mut preceding = 0;
    for child in &doc.elements[grid].children {
        let id = match child {
            Child::Text(t) if css_whitespace(t) => continue,
            Child::Text(_) => return false,
            Child::Element(id) => *id,
        };
        let item = &computed[id].style;
        if !stretched_block(item)
            || !doc.elements[id]
                .children
                .iter()
                .all(|c| matches!(c, Child::Text(_)))
        {
            return false;
        }
        if !fixed_rows || !fixed_columns {
            // A single cell locked to an explicit row can have at most one
            // occupied column per earlier sibling (CSS Grid 2 §8.5 step 2).
            let [[GridLine::Auto, GridLine::Auto], [GridLine::Line(row), GridLine::Auto]] =
                item.grid_item.placement
            else {
                return false;
            };
            if container.auto_flow.axis != GridFlowAxis::Row
                || item.order != 0
                || row < 1
                || row as usize > style.grid.rows.len()
                || (!fixed_columns
                    && preceding >= style.grid.columns.len()
                    && item.size[0] == LengthValue::Auto)
            {
                return false;
            }
        }
        preceding += 1;
    }
    true
}
