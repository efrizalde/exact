#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout::*;

pub(crate) fn as_self(value: AlignItems) -> AlignSelf {
    match value {
        AlignItems::Normal => AlignSelf::Normal,
        AlignItems::Stretch => AlignSelf::Stretch,
        AlignItems::Start | AlignItems::FlexStart => AlignSelf::Start,
        AlignItems::End | AlignItems::FlexEnd => AlignSelf::End,
        AlignItems::Center => AlignSelf::Center,
        AlignItems::Baseline => AlignSelf::Baseline,
        AlignItems::LastBaseline => AlignSelf::LastBaseline,
    }
}

pub(crate) fn resolve_alignment(
    value: GridAlignment,
    fallback: AlignSelf,
    axis: usize,
    parent: Writing,
    child: Writing,
) -> (AlignSelf, bool) {
    // Physical axis in the parent grid: 0 = horizontal (X), 1 = vertical (Y).
    let physical = axis ^ usize::from(parent.mode.is_vertical());
    let parent_rev = parent.reversed_physical_axes()[physical];
    let child_rev = child.reversed_physical_axes()[physical];
    let reversed = parent_rev != child_rev;
    let edges = if reversed {
        [AlignSelf::End, AlignSelf::Start]
    } else {
        [AlignSelf::Start, AlignSelf::End]
    };
    match value {
        GridAlignment::Standard(AlignSelf::Auto) => (fallback, false),
        GridAlignment::Standard(align) => (align, false),
        GridAlignment::Safe(align) => (align, true),
        GridAlignment::SelfStart { safe } => (edges[0], safe),
        GridAlignment::SelfEnd { safe } => (edges[1], safe),
        GridAlignment::Left { safe } | GridAlignment::Right { safe } => {
            let is_left = matches!(value, GridAlignment::Left { .. });
            // CSS Box Alignment 3 §5.2: `left` / `right` align along the container's inline axis
            // (matching Chrome 156: on `vertical-lr`/`vertical-rl`, `justify-self: left|right`
            // align to the physical low/high edge of the vertical inline axis; on the block axis
            // they fall back to `start`).
            let align = if axis == 0 {
                let want_low = is_left;
                let start_is_low = !parent_rev;
                if want_low == start_is_low {
                    AlignSelf::Start
                } else {
                    AlignSelf::End
                }
            } else {
                AlignSelf::Start
            };
            (align, safe)
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Default)]
pub(crate) enum ContentAlign {
    #[default]
    Start,
    End,
    Center,
    Between,
    Around,
    Evenly,
    Stretch,
}

impl From<JustifyContent> for ContentAlign {
    fn from(v: JustifyContent) -> Self {
        match v {
            JustifyContent::Normal | JustifyContent::Stretch => Self::Stretch,
            JustifyContent::Start | JustifyContent::FlexStart => Self::Start,
            JustifyContent::End | JustifyContent::FlexEnd => Self::End,
            JustifyContent::Center => Self::Center,
            JustifyContent::SpaceBetween => Self::Between,
            JustifyContent::SpaceAround => Self::Around,
            JustifyContent::SpaceEvenly => Self::Evenly,
        }
    }
}

impl From<AlignContent> for ContentAlign {
    fn from(v: AlignContent) -> Self {
        match v {
            AlignContent::Normal | AlignContent::Stretch => Self::Stretch,
            AlignContent::Start | AlignContent::FlexStart | AlignContent::Baseline => Self::Start,
            AlignContent::End | AlignContent::FlexEnd | AlignContent::LastBaseline => Self::End,
            AlignContent::Center => Self::Center,
            AlignContent::SpaceBetween => Self::Between,
            AlignContent::SpaceAround => Self::Around,
            AlignContent::SpaceEvenly => Self::Evenly,
        }
    }
}
