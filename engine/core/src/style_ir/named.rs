//! Per-session font starts: the kernel's named text styles, each read at the session's body.
use super::*;
use crate::{
    journal::TxnJournal,
    layout_seam::{LayoutDriver, LayoutSeam},
    SlotId,
};
use alloc::boxed::Box;

/// A named style's row: its size in points at each of `BODIES`, and its weight and
/// leading in each column.
struct Row {
    sizes: [f32; BODY_COUNT],
    ios_pitches: [f32; BODY_COUNT],
    weights: [u16; 4],
    leading: [u32; 4],
}
include!(concat!(env!("OUT_DIR"), "/fonts.rs"));

/// A row of sizes, one at each of `BODIES`, read where the body is `body` points, as the
/// kernel reads its ramp (`exact_kernel::style::relative::text_style_size`): at a body
/// the row gives, that size; between two, the line between them; below the first or above
/// the last, the nearest size scaled with the body. The operations and their order are
/// the kernel's, so the two agree to the bit.
fn ramp(sizes: &[f32; BODY_COUNT], body: f32) -> f32 {
    let last = BODY_COUNT - 1;
    if body <= BODIES[0] {
        return sizes[0] * body / BODIES[0];
    }
    if body >= BODIES[last] {
        return sizes[last] * body / BODIES[last];
    }
    let i = BODIES.iter().position(|&b| b >= body).unwrap_or(last);
    let (b0, b1) = (BODIES[i - 1], BODIES[i]);
    let t = (body - b0) / (b1 - b0);
    sizes[i - 1] + (sizes[i] - sizes[i - 1]) * t
}

/// The size in points of the named style `id` at a body, in binary32 and unrounded, as
/// a box started from the style holds it: this runs the reader a session's link runs
/// (`start`), which alone reads the rows, so a comparison of this is a comparison of
/// what a product computes. `None` where the table has no such style or the size is
/// outside the range of a font size.
pub fn size(id: u16, body: BodyFont) -> Option<f32> {
    let mut style = ComputedStyle::default();
    FontColumn(0, Some(NAMED_STYLES))
        .start(&mut style, (id, f32::MAX), false, false, body)
        .ok()?;
    Some(style.text.size(style.font_size))
}

fn id(text: &str) -> Option<u16> {
    let name = text.trim();
    NAMES
        .iter()
        .position(|&(style, alias)| {
            name.get(..7)
                .is_some_and(|p| p.eq_ignore_ascii_case("-exact-"))
                && name[7..].eq_ignore_ascii_case(style)
                || !alias.is_empty() && name.eq_ignore_ascii_case(alias)
        })
        .map(|i| i as u16)
}
impl StyleValue {
    pub fn named_font(self) -> Option<(u16, f32)> {
        let (id, cap) = match self {
            Self::NamedFont(id) => (id, f32::MAX),
            Self::CappedFont(id, bits) => (id, f32::from_bits(bits)),
            _ => return None,
        };
        (valid(id) && cap.is_finite() && cap > 0.).then_some((id, cap))
    }
}
pub(super) fn valid(id: u16) -> bool {
    usize::from(id) < NAMES.len()
}

/// What a session links where its plan can name a text style, and only there. Every
/// piece of named-style work is one of these functions, which nothing else names: the
/// reader of the styles' rows, which starts a computed style from one; the style a name
/// is, which the literal parser asks; and the set that marks the boxes so started: its
/// making, a mark with its growth and its entry in the turn's journal, the undo of a
/// mark and a body change's visit of the marked boxes. A session without the link runs
/// none of them.
pub struct Named {
    lengths: &'static [[f32; BODY_COUNT]],
    start: fn(&mut ComputedStyle, Start) -> Result<(), CoreFault>,
    id: fn(&str) -> Option<u16>,
    pub(super) rem_line_height: fn(&str) -> Option<StyleValue>,
    hold: fn(NamedStyles) -> Box<Held>,
    mark: fn(&mut Held, u32, bool, &mut TxnJournal) -> Result<(), CoreFault>,
    toggle: fn(&mut Held, u32),
    restyle: Restyle,
}
pub type NamedStyles = &'static Named;
/// A body change's visit of the marked boxes: the seam, the roots it has restyled, the
/// turn's journal and the session's driver.
pub(crate) type Restyle = fn(
    &mut LayoutSeam,
    &[SlotId],
    &mut TxnJournal,
    &mut Option<Box<dyn LayoutDriver>>,
) -> Result<(), CoreFault>;
/// The link every session whose links are not selected holds.
pub const NAMED_STYLES: NamedStyles = &Named {
    lengths: &[],
    start,
    id,
    rem_line_height: literal::rem_line_height,
    hold,
    mark,
    toggle,
    restyle,
};

/// Track root-relative lengths without linking the names or size ramps.
pub const BODY_READERS: NamedStyles = &Named {
    start: |_, _| Err(CoreFault::InvalidPlan),
    id: |_| None,
    ..*NAMED_STYLES
};

/// Products that use a body-dependent box metric share the body invalidation set.
pub const WITH_LENGTHS: NamedStyles = &Named {
    lengths: LENGTHS,
    ..*NAMED_STYLES
};
pub const LENGTHS_ONLY: NamedStyles = &Named {
    lengths: LENGTHS,
    ..*BODY_READERS
};

pub(super) fn valid_length(id: u8) -> bool {
    usize::from(id) < LENGTHS.len()
}

impl Named {
    pub fn has_length(&self, id: u8) -> bool {
        usize::from(id) < self.lengths.len()
    }
}

/// What a session holds of the named styles where its links select them, behind one
/// pointer: the link, and the boxes whose size starts from a named style.
pub struct Held {
    link: NamedStyles,
    pub(crate) paint: Option<Box<dyn Fn(u32, Option<u32>) -> bool>>,
    /// A bit a slot and a word a page of slots.
    marks: Vec<u64>,
    /// The pages that hold a mark, in order: what a body change reads, so its work is
    /// of the boxes marked and not of the slots the session has had. It has room for
    /// every page of `marks` before a mark is made, so a mark and its undo ask for none.
    pages: Vec<u32>,
}
impl Named {
    /// A session's holding of the link, with no box marked.
    pub(crate) fn hold(&'static self) -> Box<Held> {
        (self.hold)(self)
    }
    /// The style a literal names, by its `-exact-` name or its alias.
    pub(super) fn id(&self, text: &str) -> Option<u16> {
        (self.id)(text)
    }
}
impl Held {
    /// The link the session holds.
    pub(crate) fn link(&self) -> NamedStyles {
        self.link
    }
    /// Mark the box in `slot`, growing the set to hold it, where `is`, and unmark it
    /// where not, entered in the turn's journal first.
    pub(crate) fn mark(
        &mut self,
        slot: u32,
        is: bool,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        (self.link.mark)(self, slot, is, j)
    }
    /// Mark a slot's box where it is not marked and unmark it where it is: the undo of
    /// either, which asks for no room.
    pub(crate) fn toggle(&mut self, slot: u32) {
        (self.link.toggle)(self, slot)
    }
    /// The visit a body change makes of the marked boxes.
    pub(crate) fn restyle(&self) -> Restyle {
        self.link.restyle
    }
    /// The marks of a page of slots and the pages that hold one, for a test to read.
    #[cfg(test)]
    pub(crate) fn read(&self, page: usize) -> (Option<u64>, &[u32]) {
        (self.marks.get(page).copied(), &self.pages)
    }
}
fn hold(link: NamedStyles) -> Box<Held> {
    Box::new(Held {
        link,
        paint: None,
        marks: Vec::new(),
        pages: Vec::new(),
    })
}
fn cover(held: &mut Held, slot: u32) -> Result<(), CoreFault> {
    let pages = (slot / u64::BITS) as usize + 1;
    if pages > held.marks.len() {
        held.marks.try_reserve(pages - held.marks.len())?;
        held.pages.try_reserve(pages - held.pages.len())?;
        held.marks.resize(pages, 0);
    }
    Ok(())
}
fn mark(held: &mut Held, slot: u32, is: bool, j: &mut TxnJournal) -> Result<(), CoreFault> {
    if is {
        cover(held, slot)?;
    }
    j.before_named(slot)?;
    toggle(held, slot);
    Ok(())
}
fn toggle(held: &mut Held, slot: u32) {
    let page = slot / u64::BITS;
    let Some(word) = held.marks.get_mut(page as usize) else {
        return;
    };
    let was = *word;
    *word ^= 1 << (slot % u64::BITS);
    if (was == 0) == (*word == 0) {
        return;
    }
    let at = held.pages.partition_point(|&listed| listed < page);
    if was == 0 {
        held.pages.insert(at, page);
    } else {
        held.pages.remove(at);
    }
}
/// Restyle each marked box at the body the seam now holds, but for the roots, which the
/// caller has restyled: a named root is visited once. The pages read are the pages that
/// hold a mark, each counted, and roots already restyled are masked out per page via a
/// page bitmask (O(1) per page, counted in `named_root_checks`). A restyle at another body
/// leaves a box's start as it was, so the pages listed and the word read stand while their
/// boxes are restyled.
fn restyle(
    seam: &mut LayoutSeam,
    roots: &[SlotId],
    j: &mut TxnJournal,
    driver: &mut Option<Box<dyn LayoutDriver>>,
) -> Result<(), CoreFault> {
    let root_masks = if roots.len() > 1 {
        let mut masks = crate::directory::Directory::<u64>::default();
        for &root in roots {
            let page = u64::from(root.slot / u64::BITS);
            let bit = 1u64 << (root.slot % u64::BITS);
            if let Some(word) = masks.get_mut(page) {
                *word |= bit;
            } else {
                masks.put(page, bit);
            }
        }
        Some(masks)
    } else {
        None
    };
    let single_root = (roots.len() == 1).then(|| {
        (
            roots[0].slot / u64::BITS,
            1u64 << (roots[0].slot % u64::BITS),
        )
    });
    let mut at = 0;
    let page = |seam: &LayoutSeam, at: usize| {
        let held = seam.named.as_deref()?;
        let page = *held.pages.get(at)?;
        Some((page, held.marks[page as usize]))
    };
    while let Some((page, mut marked)) = page(seam, at) {
        seam.count_named_read();
        if let Some((root_page, bit)) = single_root {
            seam.count_named_root_check();
            if root_page == page {
                marked &= !bit;
            }
        } else if let Some(masks) = &root_masks {
            seam.count_named_root_check();
            if let Some(&mask) = masks.get(u64::from(page)) {
                marked &= !mask;
            }
        }
        while marked != 0 {
            let slot = page * u64::BITS + marked.trailing_zeros();
            marked &= marked - 1;
            let held = seam.rows.rows.get(slot).and_then(Option::as_ref);
            let generation = held.ok_or(CoreFault::StaleSlot)?.0;
            seam.restyle(SlotId { slot, generation }, j, driver)?;
        }
        at += 1;
    }
    Ok(())
}

/// The named style a box's size starts from, and what of it the box takes.
#[derive(Clone, Copy)]
pub struct Start {
    column: u8,
    font: (u16, f32),
    /// The box's font shorthand names the style: its weight and leading start there too.
    shorthand: bool,
    /// The box declares a line height of its own.
    own_leading: bool,
    body: BodyFont,
}

/// A session's column of the kernel text-style table, in the table's declared order, and
/// the reader of the named styles' rows where the session's links hold one.
#[derive(Clone, Copy, Default)]
pub struct FontColumn(u8, Option<NamedStyles>);
impl FontColumn {
    pub(super) fn length(self, id: u8, body: BodyFont) -> Result<f32, CoreFault> {
        let row = self
            .1
            .and_then(|styles| styles.lengths.get(usize::from(id)))
            .ok_or(CoreFault::InvalidPlan)?;
        Ok(ramp(row, body.points()))
    }

    pub(super) fn tracks_body(self) -> bool {
        self.1.is_some()
    }

    pub fn index(self) -> usize {
        usize::from(self.0)
    }
    /// The column alone: a session of it reads no named style until its links give it
    /// their reader.
    pub fn from_index(column: usize) -> Option<Self> {
        (column < HEADING.len()).then_some(Self(column as u8, None))
    }
    /// The column with the reader a session's links hold, or with none.
    pub fn with_named(self, styles: Option<NamedStyles>) -> Self {
        Self(self.0, styles)
    }
    pub(super) fn heading(self) -> u16 {
        HEADING[usize::from(self.0)]
    }
    /// Start `style` from a named size and its cap. A session whose links hold no reader is
    /// one whose plan names no text style: a named size there is another plan's.
    pub(super) fn start(
        self,
        style: &mut ComputedStyle,
        font: (u16, f32),
        shorthand: bool,
        own_leading: bool,
        body: BodyFont,
    ) -> Result<(), CoreFault> {
        let named = self.1.ok_or(CoreFault::InvalidPlan)?;
        (named.start)(
            style,
            Start {
                column: self.0,
                font,
                shorthand,
                own_leading,
                body,
            },
        )
    }
}

impl FontColumn {
    /// The column of this index with the link a session holds, or with none.
    pub(crate) fn held(index: u8, held: Option<&Held>) -> Self {
        Self(index, held.map(Held::link))
    }
}
/// The nearest named style and whether a shorthand supplies its leading or weight.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct FontStart {
    pub weight: u16,
    pub leading: u32,
    pub weight_said: bool,
    pub leading_kind: LeadingKind,
}
/// Named typography supplies a multiplier, unless a nearer declaration supplies
/// its own multiplier, absolute points, or the normal metrics of the face.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum LeadingKind {
    #[default]
    Fallback,
    Shorthand,
    Number,
    Points,
    Normal,
}
const _: () = assert!(core::mem::size_of::<FontStart>() == 8);
impl FontStart {
    pub fn line_height(self, font: f32) -> Option<f32> {
        let value = f32::from_bits(self.leading);
        match self.leading_kind {
            LeadingKind::Number => Some(value * font),
            LeadingKind::Points => Some(value),
            LeadingKind::Normal => None,
            _ => (self.leading != 0).then_some(value * font),
        }
    }
    pub(crate) fn leading_flags(self) -> u8 {
        match self.leading_kind {
            LeadingKind::Fallback => 0,
            LeadingKind::Shorthand => 2,
            LeadingKind::Number => 2 | 4,
            LeadingKind::Points => 2 | 8,
            LeadingKind::Normal => 2 | 16,
        }
    }
    pub(super) fn set_leading(&mut self, v: StyleValue) -> Result<(), CoreFault> {
        (self.leading_kind, self.leading) = match v {
            StyleValue::Length(n) => (LeadingKind::Points, (n as f32 / 64.).to_bits()),
            StyleValue::Points(n) => (LeadingKind::Points, n),
            StyleValue::Factor(n) => (LeadingKind::Number, n),
            StyleValue::Auto => (LeadingKind::Normal, 0),
            _ => return Err(MalformedStyle),
        };
        Ok(())
    }
}
#[cfg(any(test, exact_material_type))]
impl BodyFont {
    /// Android reports each distinct Material size and line height in dp with the window.
    pub fn material(dp: [f32; MATERIAL_SP.len()]) -> Option<Self> {
        if dp.iter().any(|&x| Self::from_points(x).is_none()) || dp.windows(2).any(|p| p[0] > p[1])
        {
            return None;
        }
        let mut body = Self::from_points(dp[BODY_SP])?;
        body.material = Some(dp.map(f32::to_bits));
        Some(body)
    }
}

/// Start a style from a named style: its size is the style's row read at the body, kept
/// in binary32; its weight and leading are the column's, where the box declares none.
fn start(style: &mut ComputedStyle, named: Start) -> Result<(), CoreFault> {
    let Start {
        column,
        font: (id, cap),
        shorthand,
        own_leading,
        body,
    } = named;
    let row = ROWS.get(usize::from(id)).ok_or(MalformedStyle)?;
    let index = usize::from(column);
    #[cfg(any(test, exact_material_type))]
    let measured = body.material.as_ref().map(|dp| {
        let (face, pitch) = MATERIAL[usize::from(id)];
        (f32::from_bits(dp[face]), f32::from_bits(dp[pitch]))
    });
    #[cfg(not(any(test, exact_material_type)))]
    let measured: Option<(f32, f32)> = None;
    let size = measured.map_or_else(|| ramp(&row.sizes, body.points()), |(size, _)| size);
    style.set_font_points(size.min(cap))?;
    style.inherits &= !2;
    if shorthand {
        style.inherits &= !(32 | 64);
    }
    if !style.text.own_weight() && (shorthand || !style.text.start.weight_said) {
        style.text.start.weight = row.weights[index];
        style.text.start.weight_said = shorthand;
        if style.text.weight != 0 {
            style.text.weight = row.weights[index];
        }
    }
    if !own_leading && (shorthand || style.text.start.leading_kind == LeadingKind::Fallback) {
        // The preferred font's pitch supplies a ratio, so a capped or
        // inherited size scales its line box along with the face.
        style.text.start.leading = if let Some((_, pitch)) = measured {
            (pitch / size).to_bits()
        } else if index == IOS_COLUMN {
            (ramp(&row.ios_pitches, body.points()) / size).to_bits()
        } else {
            row.leading[index]
        };
        style.text.start.leading_kind = if shorthand {
            LeadingKind::Shorthand
        } else {
            LeadingKind::Fallback
        };
    }
    Ok(())
}

#[cfg(test)]
mod schema_parity_tests {
    use super::*;

    #[test]
    fn material_uses_the_device_size_and_pitch_for_each_role() {
        // Android at 420 dpi, font scale 2. The 16 sp body alone loses both ends of the curve.
        let dp = [
            22., 24., 26., 28., 34., 35., 36., 37.333332, 39.771427, 43.314285, 50.4,
        ];
        let body = BodyFont::material(dp).unwrap();
        assert_eq!(body.points(), 28.);
        for (name, face, pitch) in [
            ("large-title", 43.314285, 50.4),
            ("title1", 37.333332, 43.314285),
            ("title2", 36., 39.771427),
            ("title3", 35., 37.333332),
            ("headline", 28., 36.),
            ("body", 28., 36.),
            ("callout", 28., 36.),
            ("subheadline", 26., 34.),
            ("footnote", 24., 28.),
            ("caption1", 24., 28.),
            ("caption2", 22., 28.),
        ] {
            let id = id(&alloc::format!("-exact-{name}")).unwrap();
            let mut style = ComputedStyle::default();
            FontColumn::default()
                .with_named(Some(NAMED_STYLES))
                .start(&mut style, (id, f32::MAX), false, false, body)
                .unwrap();
            let size = style.text.size(style.font_size);
            assert_eq!(size, face, "{name}");
            let line = style.text.start.line_height(size).unwrap();
            assert!((line - pitch).abs() < 0.00001, "{name}: {line}");
        }
        let mut invalid = dp;
        invalid[7] = f32::NAN;
        assert!(BodyFont::material(invalid).is_none());
        invalid[7] = 25.;
        assert!(BodyFont::material(invalid).is_none());
    }

    #[test]
    fn generated_button_and_inset_constants_match_kernel() {
        let (w, h) = exact_schema::metrics::BUTTON_DEFAULT_SIZE;
        assert_eq!(BUTTON_SIZE, [(w * 64.) as i32, (h * 64.) as i32]);
        let mut inset = exact_kernel_style::StyleProps::default();
        inset.border_style_top = exact_kernel_style::BorderStyle::Inset;
        inset.border_style_right = exact_kernel_style::BorderStyle::Inset;
        inset.border_style_bottom = exact_kernel_style::BorderStyle::Inset;
        inset.border_style_left = exact_kernel_style::BorderStyle::Inset;
        let shades = inset
            .border_colors(exact_kernel_style::ColorValue::Role(1))
            .map(|c| match c {
                exact_kernel_style::ColorValue::Fixed(c) => (c.0, c.0),
                exact_kernel_style::ColorValue::LightDark(l, d) => (l.0, d.0),
                _ => panic!("an inset side is shaded from a fixed colour"),
            });
        assert_eq!(INSET_SHADES, shades);
    }
}
