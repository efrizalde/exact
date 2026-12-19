use super::{
    grid, values, BoxStyle, CalcTable, ConstraintSpace, Display, Document, GridTrackSize,
    LengthValue, QuestionKind, Resolved,
};
use crate::mutations::{ElementRef, ScriptAction};
use exact_layout_grid::{auto_repeat_count, GridLineNames};

pub(super) fn validate_placement_edits(
    doc: &Document<'_>,
    styles: &[Resolved],
) -> Result<(), String> {
    for action in &doc.actions {
        let ScriptAction::SetStyle {
            target: ElementRef::Index(i),
            prop,
            ..
        } = action
        else {
            continue;
        };
        let target = &styles[*i];
        let valid = match prop.as_str() {
            "grid-auto-flow" => grid(target.display),
            "order" => {
                !target.positioned
                    && doc.elements[*i]
                        .parent
                        .is_some_and(|p| grid(styles[p].display))
            }
            _ => continue,
        };
        if target.hidden || !valid {
            return Err("script".into());
        }
    }
    Ok(())
}

impl Resolved {
    pub(super) fn apply_grid_tracks(
        &mut self,
        style: &mut BoxStyle,
        parent: Option<Display>,
        calc: &mut CalcTable,
    ) -> Result<(), String> {
        for (axis, list) in self.track_lists.iter().enumerate() {
            let Some(raw) = list else { continue };
            if axis >= 2 {
                style.grid_container.auto_tracks[axis - 2] =
                    values::parse_track_list(raw, calc, None)?;
                continue;
            }
            let (sizes, mut names) = GridLineNames::split_repeated_template(raw, 1)?;
            let tracks = values::parse_track_list(
                &sizes,
                calc,
                Some(&mut style.grid_container.auto_repeat[axis]),
            )?;
            if axis == 0 {
                style.grid.columns = tracks;
            } else {
                style.grid.rows = tracks;
            }
            if raw.contains('[') && style.grid_container.auto_repeat[axis].is_some() {
                let copies = named_repeat_count(style, axis, parent, calc)?;
                if copies != 1 {
                    names = GridLineNames::split_repeated_template(raw, copies)?.1;
                }
            }
            self.grid_line_names[axis] = Some(names);
        }
        if let Some(rows) = &self.grid_areas {
            let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
            let [area_rows, area_cols] = GridLineNames::from_areas(&refs).map_err(str::to_owned)?;
            let [row_count, col_count] = GridLineNames::area_tracks(&refs);
            for (axis, (area_names, area_count)) in [(area_cols, col_count), (area_rows, row_count)]
                .into_iter()
                .enumerate()
            {
                match &mut self.grid_line_names[axis] {
                    Some(existing) => existing.merge(&area_names),
                    None => self.grid_line_names[axis] = Some(area_names),
                }
                let explicit = if axis == 0 {
                    &mut style.grid.columns
                } else {
                    &mut style.grid.rows
                };
                if area_count > explicit.len() {
                    if style.grid_container.auto_repeat[axis].is_some() {
                        return Err("grid-template-areas".into());
                    }
                    let auto_tracks = &mut style.grid_container.auto_tracks[axis];
                    let extra = area_count - explicit.len();
                    if auto_tracks.is_empty() {
                        explicit.resize(area_count, GridTrackSize::Auto);
                    } else {
                        for i in 0..extra {
                            explicit.push(auto_tracks[i % auto_tracks.len()].clone());
                        }
                        let shift = extra % auto_tracks.len();
                        auto_tracks.rotate_left(shift);
                    }
                }
            }
        }
        Ok(())
    }
}

// Line names must be resolved before the children enter the tree. Only use a
// count that the parent and percentage bases cannot change during layout.
fn named_repeat_count(
    style: &BoxStyle,
    axis: usize,
    parent: Option<Display>,
    calc: &CalcTable,
) -> Result<usize, String> {
    use LengthValue::{Auto, Px};
    let limits = [style.min_size[axis], style.max_size[axis]];
    let known = matches!(style.size[axis], Px(_))
        || (axis == 1 && style.size[axis] == Auto && limits != [Auto; 2]);
    if !known
        || !matches!(
            parent,
            Some(Display::Block | Display::FlowRoot | Display::InlineBlock)
        )
        || !matches!(
            style.position,
            super::Position::Static | super::Position::Relative
        )
        || style.aspect_ratio.is_some()
        || !limits.iter().all(|v| matches!(v, Auto | Px(_)))
        || !style.padding.iter().all(|v| matches!(v, Px(_)))
    {
        return Err("grid repeat constraint".into());
    }
    let space = ConstraintSpace {
        writing: style.writing,
        ..Default::default()
    };
    auto_repeat_count(style, axis, &QuestionKind::Layout(space), calc)
        .map_err(|_| "grid repeat count".into())
}
