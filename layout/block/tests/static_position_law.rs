//! A static position is resolved by the box that is the containing block
//! (LLP 1186 §2.1), so no fragment below that box holds anything that
//! depends on it. The law: over generated trees, an edit in place of an
//! ancestor's direction, position or padding publishes the geometry a
//! fresh layout of the edited tree publishes, while the exporter's own
//! fragment is reused.
//!
//! Seeded: an exporter that reads its containing block's direction and
//! padding from the tree and keeps what it read in its fragment. The law
//! refuses it under each of the three edits.
mod common;

use common::*;
use exact_layout::*;
use exact_layout_grid::GridFrame;

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 33) as u32 % n
    }
    fn pick<T: Copy>(&mut self, of: &[T]) -> T {
        of[self.below(of.len() as u32) as usize]
    }
    fn direction(&mut self) -> Writing {
        Writing {
            direction: self.pick(&[Direction::Ltr, Direction::Rtl]),
            ..Default::default()
        }
    }
    fn padding(&mut self) -> [LengthValue; 4] {
        std::array::from_fn(|_| LengthValue::Px(self.below(9) as f32))
    }
}

/// Sixty-fourths of a pixel, so that odd and even counts both occur.
fn units(n: u32) -> LengthValue {
    LengthValue::Px(n as f32 / 64.)
}

/// A relative root, an outer block, an inner block that no edit touches, an
/// exporter (a static grid, flex container or block) and its absolutely
/// positioned child. The inner block and the exporter have fixed sizes, so
/// an edit above them leaves the exporter's space as it was.
#[derive(Clone)]
struct Shape {
    styles: [BoxStyle; 5],
}

const ROOT: usize = 0;
const OUTER: usize = 1;
const EXPORTER: usize = 3;
const CHILD: usize = 4;

fn shape(rng: &mut Rng) -> Shape {
    let root = BoxStyle {
        position: Position::Relative,
        writing: rng.direction(),
        padding: rng.padding(),
        ..sized(400., 300.)
    };
    let outer = BoxStyle {
        position: rng.pick(&[Position::Static, Position::Relative]),
        writing: rng.direction(),
        padding: rng.padding(),
        margin: rng.padding(),
        ..block()
    };
    let inner = BoxStyle {
        writing: rng.direction(),
        padding: rng.padding(),
        size: [units(250 * 64 + rng.below(2)), LengthValue::Auto],
        ..block()
    };
    let alignment = |rng: &mut Rng| {
        let place = rng.pick(&[AlignSelf::Start, AlignSelf::Center, AlignSelf::End]);
        if rng.below(2) == 0 {
            GridAlignment::Safe(place)
        } else {
            GridAlignment::Standard(place)
        }
    };
    let mut exporter = BoxStyle {
        display: rng.pick(&[Display::Grid, Display::Grid, Display::Flex, Display::Block]),
        writing: rng.direction(),
        padding: rng.padding(),
        justify_content: rng.pick(&[
            JustifyContent::Start,
            JustifyContent::Center,
            JustifyContent::End,
        ]),
        align_items: rng.pick(&[AlignItems::Start, AlignItems::Center, AlignItems::End]),
        size: [
            units(200 * 64 + rng.below(2)),
            units(60 * 64 + rng.below(2)),
        ],
        ..Default::default()
    };
    exporter.grid = GridStyle {
        columns: vec![GridTrackSize::Length(LengthValue::Px(40.))],
        rows: vec![GridTrackSize::Length(LengthValue::Px(20.))],
    };
    // A box narrower than the exporter, wider than it, and wider than the
    // root, of an odd or even count of units.
    let width = rng.pick(&[23, 137, 331, 420]) * 64 + rng.below(2);
    let child = BoxStyle {
        position: Position::Absolute,
        writing: rng.direction(),
        size: [units(width), units(17 * 64 + rng.below(2))],
        margin: [
            LengthValue::Px(rng.below(4) as f32),
            LengthValue::Px(rng.below(6) as f32),
            LengthValue::Px(rng.below(3) as f32),
            LengthValue::Px(rng.below(5) as f32),
        ],
        grid_item: GridItemStyle {
            justify_self: alignment(rng),
            align_self: alignment(rng),
            ..Default::default()
        },
        ..block()
    };
    Shape {
        styles: [root, outer, inner, exporter, child],
    }
}

fn build(shape: &Shape) -> (SimpleTree, [NodeKey; 5]) {
    let mut tree = SimpleTree::default();
    let mut parent = None;
    let keys = std::array::from_fn(|i| {
        let key = tree.insert(parent, shape.styles[i].clone());
        parent = Some(key);
        key
    });
    (tree, keys)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Direction,
    Position,
    Padding,
}

/// The ancestor an edit changes and its style after the edit.
fn edited(shape: &Shape, edit: Edit, rng: &mut Rng) -> (usize, BoxStyle) {
    let at = match edit {
        // The root is the layout root: only the outer block's position
        // decides which box is the containing block.
        Edit::Position => OUTER,
        _ => rng.pick(&[ROOT, OUTER]),
    };
    let mut style = shape.styles[at].clone();
    match edit {
        Edit::Direction => {
            style.writing.direction = match style.writing.direction {
                Direction::Ltr => Direction::Rtl,
                Direction::Rtl => Direction::Ltr,
            }
        }
        Edit::Position => {
            style.position = match style.position {
                Position::Static => Position::Relative,
                _ => Position::Static,
            }
        }
        Edit::Padding => {
            // The inline-start and inline-end padding change by different
            // amounts, so the padding box moves and changes its width.
            let LengthValue::Px(left) = style.padding[3] else {
                unreachable!()
            };
            style.padding[3] = LengthValue::Px(left + 1. + rng.below(40) as f32);
            style.padding[1] = LengthValue::Px(rng.below(40) as f32);
        }
    }
    (at, style)
}

type Geometry = Vec<(NodeKey, i64, i64, LayoutSize)>;

/// Every fragment's node, its offset from the root's border box and its
/// size, in the order the tree publishes them.
fn geometry(arena: &FragmentArena, root: FragmentId) -> Geometry {
    fn walk(arena: &FragmentArena, id: FragmentId, x: i64, y: i64, out: &mut Geometry) {
        let f = arena.get(id);
        out.push((f.node, x, y, f.size));
        for child in f.children.iter() {
            walk(
                arena,
                child.fragment,
                x + i64::from(child.offset.x.raw()),
                y + i64::from(child.offset.y.raw()),
                out,
            );
        }
    }
    let mut out = vec![];
    walk(arena, root, 0, 0, &mut out);
    out
}

fn fragment_of(arena: &FragmentArena, root: FragmentId, node: NodeKey) -> Option<FragmentId> {
    let f = arena.get(root);
    if f.node == node {
        return Some(root);
    }
    let found = f
        .children
        .iter()
        .find_map(|child| fragment_of(arena, child.fragment, node));
    found
}

/// The seed: a grid that reads its containing block from the tree and
/// keeps what it read in the static positions it exports.
struct ReadsItsContainingBlock(GridFrame);

impl SolverFrame for ReadsItsContainingBlock {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        let step = self.0.step(ctx, budget);
        let FrameStep::Finish(FrameAnswer::Layout(id)) = step else {
            return step;
        };
        let mut fragment = (*ctx.arena.get(id)).clone();
        if fragment.out_of_flow.is_empty() {
            return step;
        }
        let mut containing = ctx.tree.parent(ctx.node);
        while let Some(box_) = containing {
            if ctx.tree.style(box_).position != Position::Static || ctx.tree.parent(box_).is_none()
            {
                break;
            }
            containing = ctx.tree.parent(box_);
        }
        let style = ctx.tree.style(containing.unwrap());
        let LengthValue::Px(left) = style.padding[3] else {
            unreachable!()
        };
        let mut entries = fragment.out_of_flow.to_vec();
        for entry in &mut entries {
            entry.static_writing.direction = style.writing.direction;
            entry.static_position.x = entry.static_position.x + px(left as i32);
        }
        fragment.out_of_flow = entries.into_boxed_slice();
        for child in fragment.children.iter() {
            ctx.arena.retain(child.fragment);
        }
        FrameStep::Finish(FrameAnswer::Layout(ctx.arena.insert(fragment)))
    }
}

/// Block frames link the alignment rules, which a block exporter's
/// positioned child with `justify-self` asks for.
fn job(tree: SimpleTree, seeded: bool) -> LayoutSession {
    let registry = registry().with_configured_factory(move |q| {
        let frame: Box<dyn SolverFrame> = match q.solver {
            Solver::Block => {
                Box::new(exact_layout_block::BlockFrame::new(&q.kind).with_block_alignment())
            }
            Solver::Grid if seeded => Box::new(ReadsItsContainingBlock(GridFrame::new(&q.kind))),
            _ => return None,
        };
        Some(Ok(frame))
    });
    LayoutReleases::default().into_job(1, 1, tree, registry)
}

#[derive(Default, Debug)]
struct Tally {
    trees: u32,
    /// Trees whose exporter's fragment the edited layout reused.
    reused: u32,
    /// Trees whose positioned child the edit moved or resized.
    moved: u32,
    /// Trees whose layout after the edit in place differs from a fresh one.
    stale: u32,
}

fn law(edit: Edit, seeded: bool) -> Tally {
    let mut tally = Tally::default();
    for seed in 0..256_u64 {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ (seed << 8 | edit as u64));
        let mut shape = shape(&mut rng);
        if seeded {
            // The seeded exporter is a grid.
            shape.styles[EXPORTER].display = Display::Grid;
        }
        let (tree, keys) = build(&shape);
        let mut live = job(tree, seeded);
        let before = run(&mut live, keys[ROOT], 400, 64).root;
        let exporter = fragment_of(live.arena(), before, keys[EXPORTER]).unwrap();
        let child_before: Geometry = geometry(live.arena(), before)
            .into_iter()
            .filter(|entry| entry.0 == keys[CHILD])
            .collect();
        assert_eq!(child_before.len(), 1, "seed {seed}: one positioned box");

        let (at, style) = edited(&shape, edit, &mut rng);
        shape.styles[at] = style.clone();
        let key = keys[at];
        assert_eq!(
            live.write(move |tree| tree.set_style(key, style)),
            WriteDisposition::Applied
        );
        let after = run(&mut live, keys[ROOT], 400, 64).root;
        let in_place = geometry(live.arena(), after);

        let (tree, fresh_keys) = build(&shape);
        assert_eq!(fresh_keys, keys);
        let mut fresh = job(tree, seeded);
        let rebuilt = run(&mut fresh, keys[ROOT], 400, 64).root;
        let from_scratch = geometry(fresh.arena(), rebuilt);

        tally.trees += 1;
        tally.reused +=
            u32::from(fragment_of(live.arena(), after, keys[EXPORTER]) == Some(exporter));
        tally.moved += u32::from(
            !from_scratch
                .iter()
                .any(|entry| child_before.contains(entry)),
        );
        if in_place != from_scratch {
            tally.stale += 1;
            assert!(
                seeded,
                "seed {seed}, {edit:?}: {in_place:?} is not {from_scratch:?}"
            );
        }
    }
    tally
}

#[test]
fn an_ancestor_edited_in_place_publishes_what_a_fresh_layout_does() {
    // The instrument's floors, beside each edit: the trees whose positioned
    // box the edit must move, and the trees the seed must leave stale. The
    // exporter's fragment is the cached one in every tree.
    for (edit, moved, stale) in [
        (Edit::Direction, 96, 48),
        (Edit::Position, 24, 160),
        (Edit::Padding, 192, 80),
    ] {
        let tally = law(edit, false);
        println!("{edit:?}: {tally:?}");
        assert_eq!((tally.trees, tally.reused, tally.stale), (256, 256, 0));
        assert!(tally.moved >= moved, "{edit:?}: {tally:?}");

        let seeded = law(edit, true);
        println!("{edit:?} seeded: {seeded:?}");
        assert_eq!((seeded.trees, seeded.reused), (256, 256));
        assert!(seeded.stale >= stale, "{edit:?}: {seeded:?}");
    }
}
