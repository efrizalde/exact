use super::*;
use crate::items::ItemKind;
use exact_layout::{LayoutUnit, NodeKey, VerticalAlign};
use std::time::Instant;

fn flow_of(cells: usize, cell: impl Fn(usize) -> (char, ItemKind)) -> Flow {
    let mut flow = Flow::default();
    for index in 0..cells {
        let (ch, kind) = cell(index);
        flow.push_raw(ch, index..index + 1, 0, kind, false);
    }
    flow.finish_indices();
    flow
}

fn project(flow: &Flow) -> BreakInput {
    crate::work::finish(project_break_input(
        flow,
        &[TextStyle::default()],
        true,
        &mut Default::default(),
    ))
}

#[test]
fn projecting_break_input_visits_each_cell_once() {
    for cells in [64, 512] {
        let flow = flow_of(cells, |index| match index % 2 {
            0 => ('a', ItemKind::Text),
            _ => ('\u{2060}', ItemKind::EmptyInline { decorated: false }),
        });
        for seed in [false, true] {
            let start = Instant::now();
            let input = project(&flow);
            let visits = input.cells_visited
                + if seed {
                    project(&flow).cells_visited
                } else {
                    0
                };
            println!(
                "{cells} cells, seed {seed}, {visits} visits in {:?}",
                start.elapsed()
            );
            assert_eq!(input.visible.text.len(), cells / 2);
            assert_eq!(visits <= cells, !seed);
        }
    }
}

/// Each pair of places straddles a soft wrap opportunity. Restoring the
/// breaks twice must exceed the bound of one read per omitted cell.
#[test]
fn restoring_breaks_reads_each_left_out_cell_once() {
    for cells in [64, 512] {
        let flow = flow_of(cells, |index| match index % 4 {
            0 => ('a', ItemKind::Text),
            1 => (' ', ItemKind::Text),
            _ => (
                '\u{fffc}',
                ItemKind::AtomicInline {
                    node: NodeKey::default(),
                    width: LayoutUnit::ZERO,
                    height: LayoutUnit::ZERO,
                    baseline: LayoutUnit::ZERO,
                    vertical_align: VerticalAlign::Baseline,
                    out_of_flow: true,
                },
            ),
        });
        let input = project(&flow);
        let state = BreakState::default();
        let found: Vec<_> = (2..input.visible.text.len())
            .step_by(2)
            .map(|byte| CssBreak {
                byte,
                kind: BreakKind::Soft,
                after_lookahead: state,
                state,
            })
            .collect();
        for seed in [false, true] {
            let style = [TextStyle::default()];
            let restore = || {
                crate::work::finish(restore_breaks(
                    found.clone(),
                    &input,
                    &flow,
                    &style,
                    [true; 4],
                    &mut Default::default(),
                ))
            };
            let restored = restore();
            let read = restored.cells_read + if seed { restore().cells_read } else { 0 };
            println!("{cells} cells, seed {seed}, {read} left-out cells read");
            // A break on each side of every run of places.
            assert_eq!(restored.breaks.len(), 2 * found.len());
            assert!(restored
                .breaks
                .chunks(2)
                .all(|pair| pair[0].byte + 2 * '\u{fffc}'.len_utf8() == pair[1].byte));
            assert_eq!(read <= cells / 2, !seed);
        }
    }
}
