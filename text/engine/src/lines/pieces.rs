use super::*;
use crate::itemize::{InlineBox, InlineEdge};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::no_std_collections::{HashMap, HashSet};

/// What one rectangle of a culled box is: a run of consecutive text of the
/// box or of one culled descendant (each text its own rectangle, in the
/// box's font at its baseline, which a culled box shares with its culled
/// descendants); a tab; a descendant box that generates a rectangle (one
/// with edges, or an empty one); or an atomic inline (the pinned browser's
/// culled-inline controls).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Leaf {
    Text(usize),
    Hyphen,
    Tab(usize),
    Box(usize, usize),
    Atomic(NodeKey),
}

#[derive(Clone, Copy)]
struct Run {
    item: usize,
    leaf: Leaf,
    level: Option<u8>,
    left: f64,
    right: f64,
    baseline: LayoutUnit,
    style: usize,
}

struct Piece {
    box_index: usize,
    first: usize,
    last: usize,
    has_content: bool,
    /// Every cell of the box on this line is white space the line removed.
    removed: bool,
    present: [bool; 2],
    edges: [InlineEdge; 2],
    left: f64,
    right: f64,
    baseline: LayoutUnit,
    fragments: Vec<[f64; 2]>,
    fragment: Option<[f64; 2]>,
    next_visual: usize,
    /// A culled box's rectangles in visual order, and the visual position
    /// of the last cell inside it: a run continues only across adjacent cells.
    runs: Vec<Run>,
    descendant_fragments: HashSet<(usize, usize)>,
    last_visual: usize,
}

impl Piece {
    fn interval(&self, part: usize) -> [f64; 2] {
        if self.fragments.is_empty() {
            [self.left, self.right]
        } else {
            self.fragments
                .get(part)
                .copied()
                .unwrap_or_else(|| self.fragment.unwrap())
        }
    }
}

#[derive(Default)]
pub(super) struct Pieces {
    indices: HashMap<usize, usize>,
    members: Vec<Piece>,
    /// Where the next published rectangle comes from: a piece and, for a
    /// culled box, one of its runs.
    cursor: (usize, usize),
}

impl Pieces {
    pub(super) fn retire(&mut self, arena: &exact_layout::FragmentArena) {
        arena.retire_list(core::mem::take(&mut self.members));
    }

    pub(super) fn observe(
        &mut self,
        p: PreparedRef<'_>,
        index: usize,
        cell: usize,
        line: Range<usize>,
        has_content: bool,
    ) {
        // White space the line removed: a space outside its painted cells.
        let bx = &p.itemization.boxes[index];
        // A space trimmed from a whole box leaves its empty rectangle.
        let only_space = bx.cells.len() == 1 && p.settings.applies(PlaceRule::CollapsedBox);
        let removed = !has_content && p.flow.cells[cell].ch() == ' ' && !only_space;
        if let Some(&i) = self.indices.get(&index) {
            let piece = &mut self.members[i];
            piece.removed &= removed;
            if has_content {
                if !piece.has_content {
                    piece.first = cell;
                    piece.has_content = true;
                }
                piece.last = cell;
            }
            return;
        }
        let mut present = [
            bx.boundaries[0] && line.contains(&bx.cells.start),
            bx.boundaries[1] && line.contains(&bx.cells.end.saturating_sub(1)),
        ];
        let mut edges = bx.edges;
        if bx.direction == Direction::Rtl {
            present.reverse();
            edges.reverse();
        }
        let edges = core::array::from_fn(|i| {
            if present[i] {
                edges[i]
            } else {
                InlineEdge::default()
            }
        });
        self.indices.insert(index, self.members.len());
        self.members.push(Piece {
            box_index: index,
            first: cell,
            last: cell,
            has_content,
            removed,
            present,
            edges,
            left: 0.,
            right: 0.,
            baseline: LayoutUnit::ZERO,
            fragments: Vec::new(),
            fragment: None,
            next_visual: 0,
            runs: Vec::new(),
            descendant_fragments: HashSet::new(),
            last_visual: usize::MAX,
        });
    }

    pub(super) fn attachment(&self, i: usize) -> Option<[(usize, InlineEdge); 2]> {
        let piece = self.members.get(i)?;
        Some([(piece.first, piece.edges[0]), (piece.last, piece.edges[1])])
    }

    /// Whether the cell sets the box's piece baseline: one alignment lookup
    /// a piece.
    pub(super) fn sets_baseline(&self, index: usize, cell: usize) -> bool {
        self.members[self.indices[&index]].first == cell
    }

    /// A descendant's margin lies inside its ancestor's piece.
    pub(super) fn place(
        &mut self,
        index: usize,
        cell: usize,
        baseline: Option<LayoutUnit>,
        interval: &mut [f64; 2],
    ) {
        let piece = &mut self.members[self.indices[&index]];
        if piece.first == cell {
            piece.left = interval[0] - piece.edges[0].decoration.to_f64();
            piece.baseline = baseline.unwrap_or_default();
            interval[0] = piece.left - piece.edges[0].margin.to_f64();
        }
        if piece.last == cell {
            piece.right = interval[1] + piece.edges[1].decoration.to_f64();
            interval[1] = piece.right + piece.edges[1].margin.to_f64();
        }
    }

    /// Keep boxes on either side of reordered content in separate rectangles.
    /// An ancestor's opening placeholder belongs to that ancestor.
    pub(super) fn fragment(
        &mut self,
        index: usize,
        cell: usize,
        visual: usize,
        [before, after]: [bool; 2],
        interval: [f64; 2],
    ) {
        let piece = &mut self.members[self.indices[&index]];
        let [left, right] = [
            if cell == piece.first {
                piece.left
            } else {
                interval[0]
            },
            if cell == piece.last {
                piece.right
            } else {
                interval[1]
            },
        ];
        if visual == piece.next_visual && !before {
            piece.fragment.as_mut().unwrap()[1] = right;
        } else if let Some(previous) = piece.fragment.replace([left, right]) {
            piece.fragments.push(previous);
        }
        piece.next_visual = if after { 0 } else { visual + 1 };
    }

    pub(super) fn descendant(&self, index: usize) -> Leaf {
        Leaf::Box(index, self.members[self.indices[&index]].fragments.len())
    }

    /// One cell of a culled box, at visual position `visual`: it extends
    /// the box's last run when that run has the same source and ended at
    /// the cell before, and starts a run otherwise. A cell with no leaf
    /// (a bidi control, a forced break) only marks the position.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn leaf(
        &mut self,
        index: usize,
        leaf: Option<Leaf>,
        item: usize,
        level: Option<u8>,
        content: [f64; 2],
        visual: usize,
        baseline: LayoutUnit,
        style: usize,
    ) {
        let piece = &mut self.members[self.indices[&index]];
        let adjacent = piece.last_visual.wrapping_add(1) == visual;
        piece.last_visual = visual;
        let Some(leaf) = leaf else { return };
        if let Leaf::Box(child, part) = leaf {
            if !piece.descendant_fragments.insert((child, part)) {
                return;
            }
        }
        match piece.runs.last_mut() {
            Some(run) if adjacent && run.item == item && run.leaf == leaf && run.level == level => {
                run.left = run.left.min(content[0]);
                run.right = run.right.max(content[1]);
            }
            _ => piece.runs.push(Run {
                item,
                leaf,
                level,
                left: content[0],
                right: content[1],
                baseline,
                style,
            }),
        }
    }

    fn own(&self, boxes: &[InlineBox], piece: &Piece, part: usize) -> PlacedInline {
        let bx = &boxes[piece.box_index];
        let [left, right] = piece.interval(part);
        let inline = unit(left, Rounding::Trunc);
        PlacedInline {
            node: bx.node,
            style: bx.style,
            inline,
            width: (unit(right, Rounding::Trunc) - inline).max(LayoutUnit::ZERO),
            baseline: piece.baseline,
            edges: [
                part == 0 && piece.present[0],
                part == piece.fragments.len() && piece.present[1],
            ],
            extent_of: None,
            atomic: None,
        }
    }

    /// The next rectangle to publish: a box's own piece, or one rectangle
    /// of a culled box's contents.
    pub(super) fn next(
        &mut self,
        boxes: &[InlineBox],
        atomics: &[PlacedAtomic],
    ) -> Option<PlacedInline> {
        let (i, run) = self.cursor;
        if run == 0 && i < self.members.len() {
            // Visit source text and child boxes in order. Each contributes its
            // own visual fragments from left to right.
            let left = |r: &Run, members: &[Piece], indices: &HashMap<usize, usize>| match r.leaf {
                Leaf::Box(k, part) => members[indices[&k]].interval(part)[0],
                _ => r.left,
            };
            let mut runs = core::mem::take(&mut self.members[i].runs);
            runs.sort_by(|a, b| {
                let item = |r: &Run| match r.leaf {
                    Leaf::Box(k, _) => boxes[k].cells.start,
                    _ => r.item,
                };
                item(a).cmp(&item(b)).then_with(|| {
                    left(a, &self.members, &self.indices).total_cmp(&left(
                        b,
                        &self.members,
                        &self.indices,
                    ))
                })
            });
            self.members[i].runs = runs;
        }
        let piece = self.members.get(i)?;
        // A culled box whose only cells on the line are white space the
        // line removed has no rectangle there.
        if boxes[piece.box_index].culled && piece.runs.is_empty() && piece.removed {
            self.cursor = (i + 1, 0);
            return self.next(boxes, atomics);
        }
        let culled = boxes[piece.box_index].culled && !piece.runs.is_empty();
        if !culled {
            self.cursor = if run < piece.fragments.len() {
                (i, run + 1)
            } else {
                (i + 1, 0)
            };
            return Some(self.own(boxes, piece, run));
        }
        let r = piece.runs[run];
        self.cursor = if run + 1 < piece.runs.len() {
            (i, run + 1)
        } else {
            (i + 1, 0)
        };
        let node = boxes[piece.box_index].node;
        let text = |style| {
            let inline = unit(r.left, Rounding::Trunc);
            PlacedInline {
                node,
                style,
                inline,
                width: (unit(r.right, Rounding::Trunc) - inline).max(LayoutUnit::ZERO),
                baseline: r.baseline,
                edges: [false; 2],
                extent_of: None,
                atomic: None,
            }
        };
        Some(match r.leaf {
            Leaf::Text(_) | Leaf::Hyphen | Leaf::Tab(_) => PlacedInline {
                baseline: piece.baseline,
                ..text(boxes[piece.box_index].style)
            },
            Leaf::Box(k, part) => {
                let child = self.own(boxes, &self.members[self.indices[&k]], part);
                PlacedInline {
                    node,
                    extent_of: Some(child.node),
                    ..child
                }
            }
            Leaf::Atomic(atomic) => match atomics.iter().find(|a| a.node == atomic) {
                Some(a) => PlacedInline {
                    inline: a.inline,
                    width: a.size.width,
                    atomic: Some([a.top, a.size.height]),
                    ..text(r.style)
                },
                None => text(r.style),
            },
        })
    }
}
