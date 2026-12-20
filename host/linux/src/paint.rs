//! The scene painted into a frame (LLP 1231 D3). One walk over the applied snapshot and
//! its companion: it holds no tree of its own and asks the engine nothing (P12).
//!
//! What an author wrote is painted as written. What a control leaves unsaid is drawn
//! plainly, as a small display's own interface draws it: black ink on a white ground, a
//! one pixel frame, and the control the keys are on shown with ink and ground swapped.

use crate::font;
use crate::frame::{faded, inner, pixel, Clip, Frame, Grid, Picture, Radii, Rect, SQUARE};
use crate::navigation::Navigation;
use exact_core_engine::{TerminalCompanion, TerminalNodeMeta};
use exact_scene::text::WhiteSpace;
use exact_scene::{flag, state, Authored, ClipRect, Font, Heading, Kind, Paint, PaintOrder};
use exact_scene::{Snapshot, Text, TextColour, TextStyle};
use std::collections::HashMap;

mod field;
mod offsets;
pub use field::{Field, FieldAdvance, FieldSpan, FieldStyle};
pub use offsets::Effects;

/// The display's ground and ink, and the pair a disabled control is drawn in.
pub const GROUND: u32 = 0xffff_ffff;
pub const INK: u32 = 0x0000_00ff;
pub const DISABLED_GROUND: u32 = 0xcccc_ccff;
pub const DISABLED_INK: u32 = 0x9999_99ff;
/// The wash an open dialog puts over what is behind it.
pub const SCRIM: u32 = 0xffff_ffbf;
/// The corner a control's own frame is drawn with, and the gap inside a field's frame.
const CONTROL_RADII: Radii = [(3, 3); 4];
const FIELD_PAD: i32 = 3;

/// A node that a key can reach, where the frame shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Control {
    pub node: u32,
    /// Its whole box at the scroll offsets painted, which may reach outside `clip`.
    pub rect: Rect,
    /// What its clipping ancestors let through.
    pub clip: Rect,
}

/// A scrolling box: its port on the display, and its content's height and painted offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroller {
    pub node: u32,
    pub port: Rect,
    pub content: f32,
    pub offset: f32,
}

/// One painted frame, with what input is aimed at while it is shown.
#[derive(Clone, Debug)]
pub struct Painted {
    pub frame: Frame,
    /// Every pressable, editable or focusable node shown that is not inert, enabled or
    /// not, in paint order: a later one is above an earlier one.
    pub controls: Vec<Control>,
    pub scrollers: Vec<Scroller>,
    /// How many scene nodes the walk painted or passed through.
    pub visited: usize,
    rows: Option<RowRun>,
}

/// The largest distance a row's ink can reach above or below its top.
/// The displayed hit targets already hold the individual row positions.
#[derive(Clone, Copy, Debug)]
struct RowRun {
    revision: u64,
    above: i32,
    below: i32,
}

impl RowRun {
    fn check(view: &View<'_>, shown: &Painted) -> Option<Self> {
        let [port] = shown.scrollers.as_slice() else {
            return None;
        };
        if view.snapshot.roots() != [port.node] || !view.companion.open_modals.is_empty() {
            return None;
        }
        let root = view.snapshot.item(port.node)?;
        if root.children.is_empty()
            || root.children.len() != shown.controls.len()
            || !whole(root.node.y)
            || !whole(port.offset.round())
        {
            return None;
        }
        let mut run = Self {
            revision: view.companion.revision,
            above: 0,
            below: 0,
        };
        for (&id, control) in root.children.iter().zip(&shown.controls) {
            if id != control.node {
                return None;
            }
            let row = view.snapshot.item(id)?;
            let r = row.node;
            let kind = Kind::of(r.kind)?;
            if r.flags & (flag::SCROLLS | flag::EDITABLE) != 0
                || kind == Kind::Text
                || kind.drawn_by_role()
                || !whole(r.y)
                || !whole(r.height)
            {
                return None;
            }
            run.below = run.below.max(control.rect.h);
            for &label in &row.children {
                let child = view.snapshot.item(label)?;
                let c = child.node;
                if !child.children.is_empty()
                    || Kind::of(c.kind)? != Kind::Text
                    || c.flags
                        & (flag::SCROLLS | flag::PRESSABLE | flag::FOCUSABLE | flag::EDITABLE)
                        != 0
                    || !whole(c.y)
                    || !whole(c.height)
                {
                    return None;
                }
                let (_, text) = view.snapshot.row::<Text>(label)?;
                // A line consumes at least one byte. A label can wrap below
                // its layout box, or precede the top of its containing row.
                let lines = i32::try_from(text.len()).ok()?.checked_add(1)?;
                let line = font::LINE.checked_mul(text_scale(view.snapshot, label))?;
                let reach = lines.checked_mul(i32::try_from(line).ok()?)?;
                run.above = run.above.max(-(c.y as i32));
                run.below = run
                    .below
                    .max((c.y as i32).checked_add(reach.max(c.height as i32))?);
            }
        }
        Some(run)
    }
}

// Integer translations commute with snapping only while the composed
// positions (port, offset, row, label and height) stay exact in f32.
fn whole(n: f32) -> bool {
    n.abs() <= (1 << 21) as f32 && n.fract() == 0.
}

impl Painted {
    /// This frame's input rows were verified to contain no editors.
    pub fn has_only_readonly_rows(&self) -> bool {
        self.rows.is_some()
    }
}

pub(crate) fn paint_static<const HARDWARE: bool>(
    view: &View<'_>,
    navigation: &Navigation,
    pixels: Vec<u32>,
    quads: &mut Vec<Quad>,
    previous: Option<&Painted>,
) -> Painted {
    let eligible = HARDWARE
        && view.focus.is_none()
        && view.caret.is_none()
        && view.companion.open_modals.is_empty()
        && view.snapshot.roots().len() == 1;
    let reuse = previous.filter(|old| {
        eligible
            && old
                .rows
                .is_some_and(|run| run.revision == view.companion.revision)
            && (old.frame.width, old.frame.height) == view.size
            && old.scrollers.len() == 1
    });
    let mut painted = paint_with::<HARDWARE>(
        view,
        navigation,
        Palette::default(),
        None,
        pixels,
        &mut |_, _, _| false,
        Some(quads),
        &|_| Effect::default(),
        reuse,
    );
    if eligible && painted.rows.is_none() {
        painted.rows = RowRun::check(view, &painted);
    }
    painted
}

/// No inline drawings, for presenters that draw vectors themselves.
pub static EMPTY_VECTORS: std::sync::LazyLock<HashMap<u32, Picture>> =
    std::sync::LazyLock::new(HashMap::new);

/// What a frame is painted from: one applied revision and the host's presentation state.
pub struct View<'a> {
    pub snapshot: &'a Snapshot,
    pub companion: &'a TerminalCompanion,
    pub menus: Option<&'a exact_core_engine::terminal_menus::Menus>,
    /// Each scroller's offset down its content, in pixels.
    pub scroll: &'a HashMap<u32, f32>,
    /// The control the keys are on, where that is shown.
    pub focus: Option<u32>,
    /// The field that takes each key as it is typed: its caret is drawn.
    pub caret: Option<u32>,
    /// A field's text as last typed, until the engine publishes it.
    pub typed: &'a HashMap<u32, String>,
    /// The picture the app last gave for each image source.
    pub pictures: &'a HashMap<String, Picture>,
    /// The rasterized drawing for each mounted inline Svg root.
    pub vectors: &'a HashMap<u32, Picture>,
    /// The caret's character offset in the caret field, where a
    /// selection was set; absent puts it at the text's end.
    pub caret_at: Option<usize>,
    /// The caret field's selection as ordered character offsets,
    /// highlighted where it covers text.
    pub selection: Option<(usize, usize)>,
    /// The IME composition standing in the caret field: painted
    /// over the selection, underlined, in place of the value it
    /// will replace when it commits.
    pub composition: Option<&'a str>,
    pub size: (u32, u32),
}

/// What a subtree inherits from above it.
#[derive(Clone, Copy)]
struct Inherited {
    palette: Palette,
    moving: bool,
    origin: (f32, f32),
    clip: Clip,
    ink: u32,
    alpha: u32,
}

pub fn paint(view: &View<'_>) -> Painted {
    paint_with::<false>(
        view,
        &Navigation::read(view.snapshot, view.companion, None),
        Palette::default(),
        None,
        Vec::new(),
        &mut |_, _, _| false,
        None,
        &|_| Effect::default(),
        None,
    )
}

/// The current label in paint order. Button titles follow their background
/// and precede the focus indicator.
#[derive(Clone, Copy)]
pub struct Label<'a> {
    pub id: u32,
    pub text: &'a str,
    pub rect: Rect,
    pub clip: Clip,
    pub ink: u32,
    pub button: bool,
    pub white_space: WhiteSpace,
    /// `line-clamp`: at most this many lines paint, the last
    /// ellipsized. Zero is unclamped.
    pub clamp: u32,
}

pub trait Native {
    /// A scaled surface supplies all its own text. Controls and scroll
    /// ports keep their layout coordinates for input.
    fn grid(&self) -> Grid {
        Grid::ONE
    }

    /// A separate surface takes the whole face.
    fn delegate(&mut self, _id: u32, _kind: Kind, _rect: Rect) -> bool {
        false
    }

    fn delegate_scoped(&mut self, id: u32, kind: Kind, rect: Rect, _palette: Palette) -> bool {
        self.delegate(id, kind, rect)
    }

    /// A native painter owns every label or none. It may record a label
    /// at the current position in the batch until the first CPU draw.
    fn label(
        &mut self,
        _view: &View<'_>,
        _frame: &mut Frame,
        _label: Label<'_>,
        _batch: &mut Option<&mut Vec<Quad>>,
    ) -> bool {
        false
    }

    /// A native painter may take a field's text, caret, selection,
    /// and composition in the authored face. The ground and frame
    /// are already painted and the batch already finished, so the
    /// field paints straight into the frame in paint order.
    fn field(
        &mut self,
        _view: &View<'_>,
        _frame: &mut Frame,
        _field: Field<'_>,
        _batch: &mut Option<&mut Vec<Quad>>,
    ) -> bool {
        false
    }

    fn pending(&self) -> bool {
        false
    }

    fn replay(&mut self, _frame: &mut Frame, _quads: &[Quad]) {}
}

impl<F: FnMut(u32, Kind, Rect) -> bool> Native for F {
    fn delegate(&mut self, id: u32, kind: Kind, rect: Rect) -> bool {
        self(id, kind, rect)
    }
}

#[cfg(feature = "desktop")]
pub(crate) struct Scoped<F>(pub F);

#[cfg(feature = "desktop")]
impl<F: FnMut(u32, Kind, Rect, Palette) -> bool> Native for Scoped<F> {
    fn delegate_scoped(&mut self, id: u32, kind: Kind, rect: Rect, palette: Palette) -> bool {
        (self.0)(id, kind, rect, palette)
    }
}

const MAX_QUADS: usize = 65536;
const MAX_EDGE: i32 = 16384;

/// A fill or one cell of the bitmap strike. Clipping preserves the original origin.
#[derive(Clone, Copy, Debug)]
pub struct Quad {
    pub rect: Rect,
    pub clip: Rect,
    pub radius: u16,
    pub glyph: Option<u8>,
    pub rgba: u32,
}

impl Quad {
    pub fn rasterize(&self, frame: &mut Frame) {
        self.replay::<true>(frame)
    }

    fn replay<const HARDWARE: bool>(&self, frame: &mut Frame) {
        let clip = Clip::to(self.clip);
        if let Some(index) = self.glyph.filter(|_| HARDWARE) {
            let ch = char::from_u32(font::FIRST + u32::from(index)).unwrap();
            frame.text(
                ch.encode_utf8(&mut [0; 4]),
                self.rect.x,
                self.rect.y,
                self.rect.w as u32 / u16::BITS,
                clip,
                self.rgba,
            );
        } else {
            let r = i32::from(self.radius);
            frame.fill(self.rect, [(r, r); 4], clip, self.rgba);
        }
    }
}

fn ground(frame: &mut Frame) {
    let count = (frame.width * frame.height) as usize;
    if frame.pixels.capacity() < count {
        *frame = Frame::new(frame.width, frame.height, GROUND);
    } else {
        frame.pixels.clear();
        frame.pixels.resize(count, crate::frame::opaque(GROUND));
    }
}

/// On the first unsupported operation, finish the prefix on the CPU and
/// keep the remainder of this walk there. No second traversal or reordering.
pub fn finish<const HARDWARE: bool>(
    frame: &mut Frame,
    batch: &mut Option<&mut Vec<Quad>>,
    native: &mut impl Native,
) {
    if !native.pending() {
        flush::<HARDWARE>(frame, batch);
    } else if let Some(quads) = batch.take() {
        ground(frame);
        native.replay(frame, quads);
        quads.clear();
    }
}

fn flush<const HARDWARE: bool>(frame: &mut Frame, batch: &mut Option<&mut Vec<Quad>>) {
    if let Some(quads) = batch.take() {
        ground(frame);
        for quad in quads.drain(..) {
            quad.replay::<HARDWARE>(frame);
        }
    }
}

/// Presentation changes for one node in the current snapshot.
/// Translation carries descendants. Background replaces an existing fill only.
#[derive(Clone, Copy, Debug, Default)]
pub struct Effect {
    pub dx: i16,
    pub dy: i16,
    /// Red in the high byte and alpha in the low byte.
    pub background: Option<u32>,
}

pub(crate) fn paint_with<const HARDWARE: bool>(
    view: &View<'_>,
    navigation: &Navigation,
    palette: Palette,
    base: Option<Frame>,
    pixels: Vec<u32>,
    native: &mut impl Native,
    mut batch: Option<&mut Vec<Quad>>,
    effect: &impl Fn(u32) -> Effect,
    previous: Option<&Painted>,
) -> Painted {
    let bounds = Rect {
        w: view.size.0 as i32,
        h: view.size.1 as i32,
        ..Rect::default()
    };
    let surface = native.grid().rect(bounds);
    let mut frame = Frame {
        width: surface.w as u32,
        height: surface.h as u32,
        pixels,
    };
    if let Some(quads) = &mut batch {
        quads.clear();
        // A fallback to pixels replays this ground before the other fills.
        if palette.dark {
            quads.push(Quad {
                rect: surface,
                clip: surface,
                radius: 0,
                glyph: None,
                rgba: palette.role(exact_scene::ColourRole::Canvas).unwrap(),
            });
        }
    } else if let Some(base) = base {
        frame = base;
    } else {
        ground(&mut frame);
    }
    let mut out = Painted {
        frame,
        controls: Vec::new(),
        scrollers: Vec::new(),
        visited: 0,
        rows: None,
    };
    let whole = Inherited {
        palette,
        moving: false,
        origin: (0.0, 0.0),
        clip: Clip::to(bounds),
        ink: palette
            .role(exact_scene::ColourRole::CanvasText)
            .unwrap_or(INK),
        alpha: 255,
    };
    // Paint order often matches the side table. Leave a mismatched row
    // for a later node and use the ordinary lookup for the current node.
    let mut fills = view.snapshot.rows::<Paint>().iter().peekable();
    let sample = &mut |id| {
        let paint = fills
            .next_if(|(&key, _)| key == u64::from(id))
            .map(|(_, row)| row)
            .or_else(|| view.snapshot.row::<Paint>(id));
        (effect(id), paint.map(|r| &r.0))
    };
    for &root in view.snapshot.roots() {
        node::<HARDWARE>(
            view, &mut out, root, whole, false, navigation, native, &mut batch, sample, previous,
        );
    }
    for dialog in open_dialogs(view) {
        let Some(record) = view.snapshot.item(dialog).map(|item| item.node) else {
            continue;
        };
        // What is behind an open dialog takes no input while it is open.
        out.controls.clear();
        out.scrollers.clear();
        finish::<HARDWARE>(&mut out.frame, &mut batch, native);
        out.frame.fill(surface, SQUARE, Clip::to(surface), SCRIM);
        // The dialog is centred on the display, wherever layout left its box.
        let centre = |side: u32, length: f32| ((side as f32 - length) / 2.0).max(0.0).round();
        let origin = (
            centre(view.size.0, record.width) - record.x,
            centre(view.size.1, record.height) - record.y,
        );
        node::<HARDWARE>(
            view,
            &mut out,
            dialog,
            Inherited {
                palette: palette.ancestors(view, dialog),
                origin,
                ..whole
            },
            true,
            navigation,
            native,
            &mut batch,
            sample,
            None,
        );
    }
    for binding in view.menus.into_iter().flat_map(|m| &m.stack) {
        let Some(anchor) = out
            .controls
            .iter()
            .find(|c| c.node == binding.opener.node)
            .map(|c| c.rect)
        else {
            break;
        };
        let id = binding.root.node;
        let Some(item) = view.snapshot.item(id) else {
            break;
        };
        let record = item.node;
        let (x, y) = binding.place(
            [anchor.x, anchor.y, anchor.w, anchor.h],
            [record.width.round() as i32, record.height.round() as i32],
            view.size,
        );
        let origin = (x as f32 - record.x, y as f32 - record.y);
        node::<HARDWARE>(
            view,
            &mut out,
            id,
            Inherited {
                palette: palette.ancestors(view, id),
                origin,
                ..whole
            },
            true,
            navigation,
            native,
            &mut batch,
            sample,
            None,
        );
    }
    if let Some(quads) = batch {
        if HARDWARE && (!quads.is_empty() || native.pending()) {
            // The device clears its own target. A previous CPU frame can retire.
            out.frame.pixels = Vec::new();
        } else {
            ground(&mut out.frame);
        }
    }
    out
}

/// The open dialogs' nodes, in the order they were opened.
fn open_dialogs(view: &View<'_>) -> Vec<u32> {
    let named = |id: &String| {
        let mut nodes = view.companion.nodes.iter();
        nodes
            .find(|(_, m)| m.id.as_ref() == Some(id))
            .map(|(&node, _)| node)
    };
    view.companion
        .open_modals
        .iter()
        .filter_map(named)
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn node<'scene, const HARDWARE: bool>(
    view: &View<'scene>,
    out: &mut Painted,
    id: u32,
    from: Inherited,
    top_root: bool,
    navigation: &Navigation,
    native: &mut impl Native,
    batch: &mut Option<&mut Vec<Quad>>,
    sample: &mut impl FnMut(u32) -> (Effect, Option<&'scene Paint>),
    previous: Option<&Painted>,
) {
    let snapshot = view.snapshot;
    let Some(item) = snapshot.item(id) else {
        return;
    };
    let meta = view.companion.nodes.get(&id);
    let menu = meta.is_some_and(|m| m.popover.is_some()) && view.companion.menu_root(id);
    let dialog = meta.is_some_and(|m| m.semantic_tag.as_deref() == Some("dialog"));
    if navigation.covered(snapshot, id) || (!top_root && (dialog || menu)) {
        return;
    }
    out.visited += 1;
    let record = item.node;
    let (change, fill) = sample(id);
    let origin = (
        from.origin.0 + record.x + f32::from(change.dx),
        from.origin.1 + record.y + f32::from(change.dy),
    );
    let rect = Rect::snap(origin.0, origin.1, record.width, record.height);
    let alpha =
        (from.alpha as f32 * meta.map_or(1.0, |m| m.opacity.clamp(0.0, 1.0))).round() as u32;
    let kind = Kind::of(record.kind).unwrap_or(Kind::Box);
    let palette = from.palette.enter(view.companion, id);
    let ink = || palette.text_ink(snapshot, id).unwrap_or(from.ink);
    let delegated = native.delegate_scoped(id, kind, rect, palette);
    let grid = native.grid();
    // GTK composes the controls over a canvas and moves a gesture subtree.
    // Baking the same backgrounds underneath would double their opacity.
    let moving = from.moving
        || (delegated
            && (menu
                || matches!(kind, Kind::Canvas | Kind::Pressable)
                || meta.is_some_and(|m| m.has_gesture || m.height_owner)));
    // The corners of the node's own shape, and its padding edge if it has a border.
    let (mut radii, mut widths) = (SQUARE, [0; 4]);
    let mut styled = None;
    if let Some(p) = fill.filter(|_| !moving && !navigation.transparent(id)) {
        let mut paint = palette.resolve(snapshot, id, *p);
        radii = corners(&paint);
        if let Some(background) = change.background {
            paint.background_light = background;
        }
        widths = boxed::<HARDWARE>(
            &mut out.frame,
            &paint,
            (rect, radii),
            from.clip,
            alpha,
            batch,
            native,
        );
        // The authored box is already painted above; the control's face
        // must not paint its plain ground and frame over it. A background
        // the author left transparent reaches the scene as no background
        // at all, so only a coloured ground counts as authored here.
        let ground = paint.background_light & 255 != 0;
        styled = Some(Styled {
            radii,
            widths,
            ground,
            dark: palette.dark,
            ink: match ground {
                true => ink(),
                false => palette.text_ink(snapshot, id).unwrap_or(INK),
            },
        });
    }
    let source = meta.and_then(|m| m.image_source.as_deref());
    if let Some(picture) = source.and_then(|key| view.pictures.get(key).filter(|_| alpha != 0)) {
        finish::<HARDWARE>(&mut out.frame, batch, native);
        let fit = meta.map_or(0, |m| m.object_fit);
        let (iw, ih) = (picture.width.into(), picture.height.into());
        let [x, y, w, h] = crate::frame::image_box(fit, rect.w, rect.h, iw, ih).map(|n| n as f32);
        let dest = grid.rect(Rect::snap(rect.x as f32 + x, rect.y as f32 + y, w, h));
        let clip = grid.clip(from.clip.within(rect));
        // A symbol is drawn in its `color` (inherited where unauthored),
        // and an authored tint paints a raster's silhouette; the
        // provider's own ink is only coverage for either. An untinted
        // raster keeps its pixels.
        let tint = meta
            .and_then(|m| m.tint)
            .map(|pair| palette.pick(pair))
            .or_else(|| source.is_some_and(|s| s.starts_with("symbol:")).then(ink));
        out.frame
            .paint_picture_tinted(picture, dest, clip, alpha, tint);
    }
    if kind == Kind::Svg && alpha != 0 {
        if let Some(picture) = view.vectors.get(&id) {
            finish::<HARDWARE>(&mut out.frame, batch, native);
            let (iw, ih) = (picture.width.into(), picture.height.into());
            let [x, y, w, h] = crate::frame::image_box(0, rect.w, rect.h, iw, ih).map(|n| n as f32);
            let dest = grid.rect(Rect::snap(rect.x as f32 + x, rect.y as f32 + y, w, h));
            let clip = grid.clip(from.clip.within(rect));
            out.frame.paint_picture(picture, dest, clip, alpha);
        }
    }
    if !HARDWARE && (kind.drawn_by_role() || kind == Kind::Text) {
        finish::<HARDWARE>(&mut out.frame, batch, native);
    }
    if kind.drawn_by_role() && !delegated {
        let disabled = record.flags & flag::DISABLED != 0;
        radii = face::<HARDWARE>(
            view, out, id, kind, rect, from.clip, alpha, disabled, styled, batch, native,
        );
    } else if kind == Kind::Text && !delegated {
        if let Some((_, text)) = snapshot.row::<Text>(id) {
            let label = Label {
                id,
                text,
                rect,
                clip: from.clip,
                ink: faded(ink(), alpha),
                button: false,
                white_space: white_space(view.companion.nodes.get(&id)),
                clamp: view
                    .companion
                    .nodes
                    .get(&id)
                    .and_then(|m| m.paragraph)
                    .map_or(0, |p| p.clamp),
            };
            if !native.label(view, &mut out.frame, label, batch) {
                lines::<HARDWARE>(view.snapshot, &mut out.frame, label, batch);
            }
        }
    }
    let reachable = flag::PRESSABLE | flag::EDITABLE | flag::FOCUSABLE;
    let pan_target = meta.is_some_and(|m| m.has_pan || m.has_drop || m.has_drag);
    if (record.flags & reachable != 0 || pan_target) && !snapshot.authored_inert(id) {
        out.controls.push(Control {
            node: id,
            rect,
            clip: from.clip.rect,
        });
    }
    if !kind.drawn_by_role() && (!item.children.is_empty() || record.flags & flag::SCROLLS != 0) {
        let mut below = Inherited {
            palette,
            moving,
            origin,
            ink: ink(),
            alpha,
            ..from
        };
        if let Some((clip, _)) = snapshot.row::<ClipRect>(id) {
            let port = Rect::snap(
                origin.0 + clip.x,
                origin.1 + clip.y,
                clip.width,
                clip.height,
            );
            below.clip = from.clip.within(port);
            // Rounded corners clip at the padding edge they round.
            let padding = inner(rect, radii, widths);
            if padding.1 != SQUARE {
                below.clip.round = Some(padding);
            }
        }
        if record.flags & flag::SCROLLS != 0 {
            let content = meta.and_then(|m| m.content_bottom).unwrap_or(record.height);
            let most = (content - record.height).max(0.0);
            let offset = view
                .scroll
                .get(&id)
                .copied()
                .unwrap_or(0.0)
                .clamp(0.0, most);
            out.scrollers.push(Scroller {
                node: id,
                port: rect.intersect(from.clip.rect),
                content,
                offset,
            });
            if delegated {
                // A native viewport moves its own backgrounds together with its children.
                below.clip = Clip::to(Rect::default());
            } else {
                below.origin.1 -= offset.round();
            }
        }
        let order = snapshot.rows::<PaintOrder>();
        let rank = |&c: &u32| order.get(&u64::from(c)).map_or(0, |(row, _)| row.rank);
        let mut children = std::borrow::Cow::from(item.children.as_slice());
        if children.len() > 1 && !order.is_empty() && !children.iter().map(rank).is_sorted() {
            children.to_mut().sort_by_key(rank);
        }
        if let Some((old, run, port)) = previous.and_then(|old| {
            let port = out.scrollers.first()?;
            (port.node == id && old.controls.len() == children.len() && whole(port.offset.round()))
                .then_some((old, old.rows?, *port))
        }) {
            let shift = old.scrollers[0].offset.round() as i32 - port.offset.round() as i32;
            let clip = below.clip.rect;
            out.rows = Some(run);
            out.controls.reserve_exact(children.len());
            for (&child, mut target) in children.iter().zip(old.controls.iter().copied()) {
                target.rect.y += shift;
                if target.node == child
                    && (target.rect.y.saturating_add(run.below) <= clip.y
                        || target.rect.y.saturating_sub(run.above) >= clip.y + clip.h)
                {
                    out.controls.push(target);
                } else {
                    node::<HARDWARE>(
                        view, out, child, below, false, navigation, native, batch, sample, None,
                    );
                }
            }
        } else {
            for &child in children.iter() {
                node::<HARDWARE>(
                    view, out, child, below, false, navigation, native, batch, sample, None,
                );
            }
        }
    }
    if view.focus == Some(id) {
        finish::<HARDWARE>(&mut out.frame, batch, native);
        out.frame
            .invert(grid.rect(rect), grid.radii(radii), grid.clip(from.clip));
    }
}

/// The worker selects colors before handing a frame to the display.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Palette {
    pub(crate) dark: bool,
    pub(crate) styled: bool,
    pub(crate) accent: Option<[u32; 2]>,
    pub(crate) caret: Option<[u32; 2]>,
    pub(crate) system_accent: Option<u32>,
}

impl Palette {
    fn ancestors(mut self, view: &View<'_>, id: u32) -> Self {
        if !view.companion.scopes.is_empty() {
            let mut parents = Vec::new();
            let mut at = view.snapshot.parent(id);
            while let Some(node) = at {
                parents.push(node);
                at = view.snapshot.parent(node);
            }
            for node in parents.into_iter().rev() {
                self = self.enter(view.companion, node);
            }
        }
        self
    }

    pub(crate) fn enter(mut self, companion: &TerminalCompanion, node: u32) -> Self {
        use exact_core_plan::paint::ScopeColor;
        let Some(scope) = companion.scopes.get(&node) else {
            return self;
        };
        if let Some(dark) = scope.dark {
            self.dark = dark;
            self.styled = true;
        }
        self.accent = match scope.accent {
            ScopeColor::Inherit => self.accent,
            ScopeColor::Auto => self.system_accent.map(|color| [color; 2]),
            ScopeColor::Pair(pair) => Some(pair),
        };
        self.caret = match scope.caret {
            ScopeColor::Inherit => self.caret,
            ScopeColor::Auto => None,
            ScopeColor::Pair(pair) => Some(pair),
        };
        self
    }

    pub fn pick(self, pair: [u32; 2]) -> u32 {
        pair[usize::from(self.dark)]
    }

    // Scene role indices are one-based. A literal color has no role.
    pub fn role(self, role: exact_scene::ColourRole) -> Option<u32> {
        TerminalCompanion::neutral_role(role, self.dark, self.accent.map(|pair| self.pick(pair)))
    }

    pub fn text_ink(self, scene: &Snapshot, id: u32) -> Option<u32> {
        scene
            .row::<exact_scene::ColourRoles>(id)
            .and_then(|(r, _)| self.role(r.text))
            .or_else(|| {
                scene
                    .row::<TextColour>(id)
                    .map(|(r, _)| self.pick([r.light, r.dark]))
            })
    }

    pub fn box_paint(self, scene: &Snapshot, id: u32) -> Option<Paint> {
        Some(self.resolve(scene, id, scene.row::<Paint>(id)?.0))
    }
    fn resolve(self, scene: &Snapshot, id: u32, mut p: Paint) -> Paint {
        if !self.dark && scene.rows::<exact_scene::ColourRoles>().is_empty() {
            return p;
        }
        let roles = scene
            .row::<exact_scene::ColourRoles>(id)
            .map(|(r, _)| *r)
            .unwrap_or_default();
        let color = |light, dark, role| self.role(role).unwrap_or_else(|| self.pick([light, dark]));
        // The rasterizer and the GTK box both read the light slots of this local copy.
        p.background_light = color(p.background_light, p.background_dark, roles.background);
        p.top_light = color(p.top_light, p.top_dark, roles.top);
        p.right_light = color(p.right_light, p.right_dark, roles.right);
        p.bottom_light = color(p.bottom_light, p.bottom_dark, roles.bottom);
        p.left_light = color(p.left_light, p.left_dark, roles.left);
        p
    }
}

fn corners(paint: &Paint) -> Radii {
    [
        (paint.top_left_x, paint.top_left_y),
        (paint.top_right_x, paint.top_right_y),
        (paint.bottom_right_x, paint.bottom_right_y),
        (paint.bottom_left_x, paint.bottom_left_y),
    ]
    .map(|(rx, ry)| (pixel(rx), pixel(ry)))
}

fn solid(quads: &mut Vec<Quad>, rect: Rect, radii: Radii, clip: Clip, rgba: u32) -> bool {
    let seen = rect.intersect(clip.rect);
    if seen.is_empty() {
        return true;
    }
    // Keep doubled distances and their squared sum within signed 32 bits.
    if rgba & 255 != 255
        || clip.round.is_some()
        || radii != [(radii[0].0, radii[0].0); 4]
        || rect.w.max(rect.h) > MAX_EDGE
        || quads.len() >= MAX_QUADS
    {
        return false;
    }
    quads.push(Quad {
        rect,
        clip: seen,
        rgba,
        glyph: None,
        // All eight radii are equal. The shorter side bounds their diameter.
        radius: radii[0].0.clamp(0, rect.w.min(rect.h) / 2) as u16,
    });
    true
}

fn caption<const HARDWARE: bool>(
    frame: &mut Frame,
    batch: &mut Option<&mut Vec<Quad>>,
    line: &str,
    (x, y): (i32, i32),
    scale: u32,
    clip: Clip,
    rgba: u32,
) {
    if let Some(quads) = batch.as_mut().filter(|_| HARDWARE) {
        let start = quads.len();
        if clip.round.is_none()
            && rgba & 255 == 255
            && scale <= MAX_EDGE as u32 / font::LINE.max(u16::BITS)
        {
            let mut cell = Rect {
                x,
                y,
                w: (u16::BITS * scale) as i32,
                h: (font::LINE * scale) as i32,
            };
            if clip.rect.is_empty() || y >= clip.rect.y + clip.rect.h || y + cell.h <= clip.rect.y {
                return;
            }
            for ch in line.chars() {
                if cell.x >= clip.rect.x + clip.rect.w {
                    break;
                }
                let index = font::glyph_index(ch);
                let seen = cell.intersect(clip.rect);
                if !seen.is_empty() && ch != ' ' {
                    if quads.len() >= MAX_QUADS || index > u8::MAX as usize {
                        // Replay earlier lines exactly once, then paint this whole line.
                        quads.truncate(start);
                        flush::<HARDWARE>(frame, batch);
                        return frame.text(line, x, y, scale, clip, rgba);
                    }
                    quads.push(Quad {
                        rect: cell,
                        clip: seen,
                        rgba,
                        radius: 0,
                        glyph: Some(index as u8),
                    });
                }
                cell.x += i32::from(font::GLYPHS[index].0) * scale as i32;
            }
            return;
        }
        flush::<HARDWARE>(frame, batch);
    }
    frame.text(line, x, y, scale, clip, rgba);
}

// Snapping a one-unit border can leave different radii on the four
// inner corners. Only the short bands at the ends need individual rows.
fn control_inset(quads: &mut Vec<Quad>, rect: Rect, radii: Radii, clip: Clip, rgba: u32) -> bool {
    if radii == [(radii[0].0, radii[0].0); 4] {
        return solid(quads, rect, radii, clip, rgba);
    }
    let band = radii.iter().map(|r| r.1).max().unwrap();
    if band > 32 || clip.round.is_some() {
        return false;
    }
    let shape = Clip {
        rect,
        round: Some((rect, radii)),
    };
    let mut y = rect.y;
    let bottom = rect.y + rect.h;
    while y < bottom {
        let (x, end) = shape.columns(y, rect.x, rect.x + rect.w);
        let h = if y == rect.y + band {
            (rect.h - 2 * band).max(1)
        } else {
            1
        };
        let row = Rect {
            x,
            y,
            w: end - x,
            h,
        };
        if !solid(quads, row, SQUARE, clip, rgba) {
            return false;
        }
        y += h;
    }
    true
}

/// Return border widths so only clipping parents have to fit their padding edge.
fn boxed<const HARDWARE: bool>(
    frame: &mut Frame,
    paint: &Paint,
    (rect, radii): (Rect, Radii),
    clip: Clip,
    alpha: u32,
    batch: &mut Option<&mut Vec<Quad>>,
    native: &mut impl Native,
) -> [i32; 4] {
    let grid = native.grid();
    let area = grid.rect(rect);
    let corners = grid.radii(radii);
    let clip = grid.clip(clip);
    let rgba = faded(paint.background_light, alpha);
    let widths = [paint.top, paint.right, paint.bottom, paint.left].map(pixel);
    if let Some(quads) = batch {
        let handled = if widths == [0; 4] {
            rgba & 255 == 0 || solid(quads, area, corners, clip, rgba)
        } else {
            area.intersect(clip.rect).is_empty()
        };
        if handled {
            return widths;
        }
        finish::<HARDWARE>(frame, batch, native);
    }
    frame.fill(area, corners, clip, rgba);
    if widths != [0; 4] {
        let colours = [
            paint.top_light,
            paint.right_light,
            paint.bottom_light,
            paint.left_light,
        ]
        .map(|colour| faded(colour, alpha));
        frame.border(area, corners, grid.widths(rect, widths), colours, clip);
    }
    widths
}

/// What the author styled on a control, already painted as its box: the
/// face keeps it and supplies only what was left unsaid.
#[derive(Clone, Copy)]
struct Styled {
    radii: Radii,
    widths: [i32; 4],
    /// The author coloured the ground, so it is not the host's to fill.
    ground: bool,
    /// The scheme the authored ground resolved in, so decoration
    /// marks take the same side of `light-dark()` as the ground.
    dark: bool,
    /// The ink its text is written in.
    ink: u32,
}

/// A control the scene leaves to its host, drawn plainly (above). Returns the
/// corners its shape has.
#[allow(clippy::too_many_arguments)]
fn face<const HARDWARE: bool>(
    view: &View<'_>,
    out: &mut Painted,
    id: u32,
    kind: Kind,
    bounds: Rect,
    layout_clip: Clip,
    alpha: u32,
    disabled: bool,
    styled: Option<Styled>,
    batch: &mut Option<&mut Vec<Quad>>,
    native: &mut impl Native,
) -> Radii {
    let (ground, host_ink) = match disabled {
        true => (DISABLED_GROUND, DISABLED_INK),
        false => (GROUND, INK),
    };
    let ink = match styled {
        Some(styled) if !disabled => styled.ink,
        _ => host_ink,
    };
    let (ground, host_ink, ink) = (
        faded(ground, alpha),
        faded(host_ink, alpha),
        faded(ink, alpha),
    );
    let frame = &mut out.frame;
    let grid = native.grid();
    let rect = grid.rect(bounds);
    let clip = grid.clip(layout_clip);
    let border = grid.widths(bounds, [1; 4]);
    let middle = rect.y + (rect.h - font::LINE as i32) / 2;
    // The shape the face is drawn in, and where its plain ground goes:
    // nowhere over an authored ground, inside an authored frame, and
    // otherwise the whole box inside the host's own frame.
    let plain = match kind {
        Kind::Field | Kind::Progress => SQUARE,
        _ => CONTROL_RADII,
    };
    let corners = styled.map_or(plain, |styled| styled.radii);
    let shape = grid.radii(corners);
    let authored_ground = styled.is_some_and(|styled| styled.ground);
    let framed = styled.is_some_and(|styled| styled.widths != [0; 4]);
    let inside = match styled.filter(|_| framed) {
        Some(styled) => inner(rect, shape, grid.widths(bounds, styled.widths)),
        None => inner(rect, shape, border),
    };
    match kind {
        Kind::Progress => {
            finish::<HARDWARE>(frame, batch, native);
            let authored = view.snapshot.row::<Authored>(id).map(|(row, _)| *row);
            if let Some(row) = authored.filter(|row| row.state & state::VALUED != 0) {
                if !authored_ground {
                    frame.fill(inside.0, inside.1, clip, ground);
                    if !framed {
                        frame.border(rect, shape, border, [host_ink; 4], clip);
                    }
                }
                let inside = grid.rect(bounds.inset([2; 4]));
                let done = i64::from(inside.w) * i64::from(row.value.min(1_000_000)) / 1_000_000;
                let bar = Rect {
                    w: done as i32,
                    ..inside
                };
                frame.fill(bar, SQUARE, clip, ink);
            } else {
                // Indeterminate: a ring of dots in the ink, over
                // whatever ground the scene painted. The plain
                // white box this used to draw is a light-scheme
                // field face; on a dark ground it read as a solid
                // white square, and no authored ground, frame or
                // colour could talk it out of painting one.
                let side = rect.w.min(rect.h);
                if side >= 6 {
                    let dot = (side / 6).max(2);
                    let reach = (side - dot) as f32 / 2.0;
                    let (cx, cy) = (
                        rect.x as f32 + rect.w as f32 / 2.0,
                        rect.y as f32 + rect.h as f32 / 2.0,
                    );
                    for step in 0..8 {
                        let angle = std::f32::consts::TAU * step as f32 / 8.0;
                        let (dx, dy) = (angle.cos() * reach, angle.sin() * reach);
                        let cell = Rect {
                            x: (cx + dx - dot as f32 / 2.0).round() as i32,
                            y: (cy + dy - dot as f32 / 2.0).round() as i32,
                            w: dot,
                            h: dot,
                        };
                        // The leading dot is full ink; the tail
                        // fades around the ring.
                        let fade = 255 - step * 28;
                        frame.fill(cell, [(dot / 2, dot / 2); 4], clip, faded(ink, fade));
                    }
                }
            }
            corners
        }
        Kind::Field => {
            finish::<HARDWARE>(frame, batch, native);
            if !authored_ground {
                frame.fill(inside.0, inside.1, clip, ground);
                if !framed {
                    frame.border(rect, shape, border, [host_ink; 4], clip);
                }
            }
            let meta = view.companion.nodes.get(&id);
            let value = field_value(view.snapshot, view.companion, view.typed, id);
            let placeholder = meta.and_then(|m| m.placeholder.as_deref()).unwrap_or("");
            let secure = meta.is_some_and(|m| m.secure);
            let caret = view.caret == Some(id);
            // The selection the caret field holds, clamped to its
            // value; absent, the caret stands at the text's end.
            let chars = value.chars().count();
            let (sel_start, sel_end) = match view.selection.filter(|_| caret) {
                Some((start, end)) => (start.min(chars), end.min(chars)),
                None => (chars, chars),
            };
            // An IME composition paints in place of the selection
            // it will replace, masked in a secure field.
            let composition = view.composition.filter(|_| caret);
            let (shown, colour) = match composition {
                Some(composing) => {
                    let mask = |text: &str| match secure {
                        true => "*".repeat(text.chars().count()),
                        false => text.to_string(),
                    };
                    let mut shown = mask(&value.chars().take(sel_start).collect::<String>());
                    shown.push_str(&mask(composing));
                    shown.push_str(&mask(&value.chars().skip(sel_end).collect::<String>()));
                    (shown, ink)
                }
                None => match (value.is_empty(), secure) {
                    (true, _) => (
                        placeholder.to_string(),
                        match authored_ground {
                            true => faded(ink, 128),
                            false => faded(DISABLED_INK, alpha),
                        },
                    ),
                    (false, true) => ("*".repeat(chars), ink),
                    (false, false) => (value.to_string(), ink),
                },
            };
            // The caret sits after the composition, else at the
            // selection's moving end, or the text's end where no
            // selection was set.
            let caret_at = caret.then(|| match composition {
                Some(composing) => sel_start + composing.chars().count(),
                None if value.is_empty() => 0,
                None => view
                    .caret_at
                    .map_or(shown.chars().count(), |at| at.min(shown.chars().count())),
            });
            // Decoration spans paint over the field ground and under
            // its text. Offsets are UTF-16 units into the value as
            // shown; marks follow the authored ground's scheme, and
            // over the host's plain white ground stay on its light
            // side.
            let spans: &[exact_core_engine::DecorationSpan] = match meta {
                Some(meta) if !value.is_empty() && !meta.secure && composition.is_none() => {
                    &meta.decorations
                }
                _ => &[],
            };
            let side = usize::from(authored_ground && styled.is_some_and(|styled| styled.dark));
            let resolved: Vec<FieldSpan> = spans
                .iter()
                .map(|span| FieldSpan {
                    start: span.start,
                    end: span.end,
                    background: span.background.map(|pair| faded(pair[side], alpha)),
                    color: span.color.map(|pair| faded(pair[side], alpha)),
                    underline: span.underline,
                    strike: span.strike,
                })
                .collect();
            // A native painter takes the whole field in its authored
            // face; declining leaves the bitmap strike below.
            if native.field(
                view,
                frame,
                Field {
                    id,
                    text: &shown,
                    rect: bounds,
                    clip: layout_clip,
                    ink: colour,
                    style: FieldStyle::of(meta),
                    caret: caret_at,
                    caret_ink: ink,
                    selection: (composition.is_none() && sel_start < sel_end)
                        .then_some((sel_start, sel_end)),
                    selection_ink: faded(0xbdd7_ffff, alpha),
                    composition: composition
                        .map(|composing| (sel_start, sel_start + composing.chars().count())),
                    spans: &resolved,
                },
                batch,
            ) {
                return corners;
            }
            let within = rect.inset([1, 1 + FIELD_PAD, 1, 1 + FIELD_PAD]);
            let inside = clip.within(within);
            // A text too long for the field is moved left to show
            // its caret.
            let end = match value.is_empty() && composition.is_none() {
                true => 0,
                false => {
                    let at = match composition {
                        Some(composing) => sel_start + composing.chars().count(),
                        None => view
                            .caret_at
                            .filter(|_| caret)
                            .map_or(shown.chars().count(), |at| at.min(shown.chars().count())),
                    };
                    let head: String = shown.chars().take(at).collect();
                    font::width(&head) as i32 + 1
                }
            };
            let left = within.x - (end + 1 - within.w).max(0) * i32::from(caret);
            // The selection's highlight, or the composition's
            // underline, over the ground and under the text.
            let marked = match composition {
                Some(composing) => Some((sel_start, sel_start + composing.chars().count())),
                None if sel_start < sel_end => Some((sel_start, sel_end)),
                None => None,
            };
            if let Some((from, to)) = marked {
                let head: String = shown.chars().take(from).collect();
                let body: String = shown.chars().skip(from).take(to - from).collect();
                let (x, w) = (left + font::width(&head) as i32, font::width(&body) as i32);
                if composition.is_some() {
                    let rect = Rect {
                        x,
                        y: middle + font::LINE as i32 - 2,
                        w,
                        h: 1,
                    };
                    frame.fill(rect, SQUARE, inside, ink);
                } else {
                    let rect = Rect {
                        x,
                        y: middle,
                        w,
                        h: font::LINE as i32,
                    };
                    frame.fill(rect, SQUARE, inside, faded(0xbdd7_ffff, alpha));
                }
            }
            let span_box = |span: &exact_core_engine::DecorationSpan| {
                let mut units = 0u32;
                let (mut from, mut to) = (None, None);
                for (at, ch) in shown.char_indices() {
                    if units == span.start {
                        from = Some(at);
                    }
                    if units == span.end {
                        to = Some(at);
                    }
                    units += ch.len_utf16() as u32;
                }
                if units == span.end {
                    to = Some(shown.len());
                }
                let (from, to) = (from?, to?);
                (from < to).then(|| {
                    (
                        left + font::width(&shown[..from]) as i32,
                        font::width(&shown[from..to]) as i32,
                        &shown[from..to],
                    )
                })
            };
            for span in spans {
                if let (Some(background), Some((x, w, _))) =
                    (span.background.map(|pair| pair[side]), span_box(span))
                {
                    let rect = Rect {
                        x,
                        y: middle,
                        w,
                        h: font::LINE as i32,
                    };
                    frame.fill(rect, SQUARE, inside, faded(background, alpha));
                }
            }
            frame.text(&shown, left, middle, 1, inside, colour);
            for span in spans {
                let Some((x, w, text)) = span_box(span) else {
                    continue;
                };
                if let Some(span_colour) = span.color.map(|pair| pair[side]) {
                    frame.text(text, x, middle, 1, inside, faded(span_colour, alpha));
                }
                let line_colour = faded(span.color.map_or(ink, |pair| pair[side]), alpha);
                if span.underline {
                    let rect = Rect {
                        x,
                        y: middle + font::LINE as i32 - 2,
                        w,
                        h: 1,
                    };
                    frame.fill(rect, SQUARE, inside, line_colour);
                }
                if span.strike {
                    let rect = Rect {
                        x,
                        y: middle + font::LINE as i32 / 2,
                        w,
                        h: 1,
                    };
                    frame.fill(rect, SQUARE, inside, line_colour);
                }
            }
            if caret {
                let bar = Rect {
                    x: left + end,
                    y: middle + 1,
                    w: 1,
                    h: font::LINE as i32 - 2,
                };
                frame.fill(bar, SQUARE, inside, ink);
            }
            corners
        }
        _ => {
            // For an opaque control the border is the outer fill minus its inset.
            if !authored_ground
                && (!HARDWARE
                    || !batch.as_mut().is_some_and(|quads| {
                        (framed || solid(quads, rect, shape, clip, host_ink))
                            && control_inset(quads, inside.0, inside.1, clip, ground)
                    }))
            {
                finish::<HARDWARE>(frame, batch, native);
                frame.fill(inside.0, inside.1, clip, ground);
                if !framed {
                    frame.border(rect, shape, border, [host_ink; 4], clip);
                }
            }
            let label = label(view.snapshot, id);
            let clip = clip.within(rect);
            if native.label(
                view,
                frame,
                Label {
                    id,
                    text: &label,
                    rect: bounds,
                    clip: layout_clip.within(bounds),
                    ink,
                    button: true,
                    white_space: WhiteSpace::Nowrap,
                    clamp: 0,
                },
                batch,
            ) {
                return corners;
            }
            let left = rect.x + (rect.w - font::width(&label) as i32) / 2;
            caption::<HARDWARE>(frame, batch, &label, (left, middle), 1, clip, ink);
            corners
        }
    }
}

/// A field's text: what was last typed into it, until the engine publishes its value.
pub(crate) fn field_value<'a>(
    snapshot: &'a Snapshot,
    companion: &'a TerminalCompanion,
    typed: &'a HashMap<u32, String>,
    field: u32,
) -> &'a str {
    let held = snapshot.row::<Text>(field).map(|(_, text)| text.as_str());
    let published = companion.nodes.get(&field).and_then(|m| m.value.as_deref());
    let typed = typed.get(&field).map(String::as_str);
    typed.or(published).or(held).unwrap_or("")
}

/// A menu caption can include a trailing disclosure mark. Other
/// pressables with several labels keep each label's layout and ink.
pub fn single_caption(scene: &Snapshot, node: u32) -> bool {
    let Some(it) = scene.item(node) else {
        return false;
    };
    (it.children.len() <= 1 || scene.role(node) == Some(exact_scene::Role::Menuitem))
        && it.children.iter().all(|&id| {
            scene
                .item(id)
                .is_some_and(|item| Kind::of(item.node.kind) == Some(Kind::Text))
        })
}

/// A native button measures its face as one box. Its symbol and caption
/// can have zero-sized layout boxes even when both should be visible.
pub fn button_symbol(scene: &Snapshot, companion: &TerminalCompanion, node: u32) -> Option<u32> {
    let [image, caption] = scene.item(node)?.children.as_slice() else {
        return None;
    };
    let source = companion.nodes.get(image)?.image_source.as_deref()?;
    (source.starts_with("symbol:") && scene.row::<Text>(*caption).is_some()).then_some(*image)
}

/// A control's text nodes in reading order.
pub fn label(snapshot: &Snapshot, control: u32) -> String {
    let (mut texts, mut stack) = (Vec::new(), vec![control]);
    while let Some(id) = stack.pop() {
        if let Some((_, text)) = snapshot.row::<Text>(id) {
            texts.push(text.as_str());
        }
        if let Some(item) = snapshot.item(id) {
            stack.extend(item.children.iter().rev().copied());
        }
    }
    texts.join(" ")
}

fn text_scale(snapshot: &Snapshot, id: u32) -> u32 {
    let size = snapshot.row::<Font>(id).map(|(font, _)| font.size);
    let size = size.or(snapshot.row::<Heading>(id).map(|(heading, _)| heading.size));
    font::scale(size.unwrap_or(font::SIZE))
}

pub fn white_space(meta: Option<&TerminalNodeMeta>) -> WhiteSpace {
    match meta.map_or(0, |m| m.white_space) {
        1 => WhiteSpace::Nowrap,
        2 => WhiteSpace::Pre,
        3 => WhiteSpace::PreWrap,
        4 => WhiteSpace::PreLine,
        _ => WhiteSpace::Normal,
    }
}

/// A text node's lines, broken as layout measured them.
fn lines<const HARDWARE: bool>(
    snapshot: &Snapshot,
    frame: &mut Frame,
    label: Label<'_>,
    batch: &mut Option<&mut Vec<Quad>>,
) {
    let Label {
        id,
        text,
        rect,
        clip,
        ink,
        white_space,
        clamp,
        ..
    } = label;
    // Wrapped text may extend below its box, but never above its first line.
    if rect.y >= clip.rect.y + clip.rect.h {
        return;
    }
    let scale = text_scale(snapshot, id);
    let alignment = snapshot
        .row::<TextStyle>(id)
        .map_or(0, |(style, _)| style.alignment);
    let limit = rect.w.max(0) as u32 / scale;
    let mut index = 0;
    // A clamped paragraph paints at most its clamp of lines; when
    // wrapping produced more, the last painted line is rebuilt from
    // the remaining text and ellipsized to the limit.
    let mut pending: Option<(String, u32)> = None;
    let paint_line = |frame: &mut Frame,
                      batch: &mut Option<&mut Vec<Quad>>,
                      line: &str,
                      width: u32,
                      index: u32| {
        let spare = rect.w - (width * scale) as i32;
        let left = rect.x + (spare.max(0) as f32 * font::xalign(alignment, false)) as i32;
        let top = rect.y + (index * font::LINE * scale) as i32;
        caption::<HARDWARE>(frame, batch, line, (left, top), scale, clip, ink);
    };
    wrapped_for_paint(
        text,
        limit,
        white_space,
        scale,
        rect.y,
        clip.rect.y,
        |line, width| {
            if clamp == 0 || index + 1 < clamp {
                paint_line(frame, batch, line, width, index);
                index += 1;
            } else if index + 1 == clamp {
                pending = Some((line.to_owned(), width));
                index += 1;
            } else if let Some((last, _)) = pending.take() {
                let joined = format!("{last} {line}");
                let cut = ellipsize(&joined, limit);
                let width = font::width(&cut);
                paint_line(frame, batch, &cut, width, clamp - 1);
            }
        },
    );
    if let Some((last, width)) = pending {
        paint_line(frame, batch, &last, width, clamp - 1);
    }
}

/// `text` cut to `limit` pixels at scale one, ending in an ellipsis.
fn ellipsize(text: &str, limit: u32) -> String {
    if font::width(text) <= limit {
        return text.to_owned();
    }
    let mut cut = String::new();
    for ch in text.chars() {
        let trial = format!("{cut}{ch}…");
        if font::width(&trial) > limit {
            break;
        }
        cut.push(ch);
    }
    format!("{}…", cut.trim_end())
}

fn wrapped_for_paint(
    text: &str,
    limit: u32,
    space: WhiteSpace,
    scale: u32,
    top: i32,
    clip_top: i32,
    emit: impl FnMut(&str, u32),
) {
    if top < clip_top {
        // Each additional line consumes at least one byte, even a blank
        // paragraph. The layout box alone cannot rule out visible overflow.
        let line = u64::from(font::LINE) * u64::from(scale);
        let bound = line.saturating_mul(text.len() as u64 + 1);
        if bound <= u64::from(clip_top.abs_diff(top)) {
            return;
        }
    }
    font::each_line(text, Some(limit), space, emit);
}

#[test]
fn seeded_bitmap_batch_falls_back_in_the_middle_of_a_line() {
    let mut frame = Frame::new(40, 18, GROUND);
    let clip = Clip::to(frame.bounds());
    let mut quads = Vec::new();
    let first = Rect {
        x: 0,
        y: 0,
        w: 1,
        h: 1,
    };
    assert!(solid(&mut quads, first, SQUARE, clip, INK));
    quads.resize(MAX_QUADS - 1, quads[0]);
    let mut expected = frame.clone();
    expected.fill(first, SQUARE, clip, INK);
    expected.text("AB", 2, 0, 1, clip, INK);
    let mut slot = Some(&mut quads);
    caption::<true>(&mut frame, &mut slot, "AB", (2, 0), 1, clip, INK);
    assert!(slot.is_none() && quads.is_empty());
    assert_eq!(frame, expected);
}

#[test]
fn seeded_distant_text_skips_wrap_but_keeps_visible_overflow() {
    let collect = |text: &str, limit, space, scale, top, clip_top| {
        let mut lines = Vec::new();
        wrapped_for_paint(text, limit, space, scale, top, clip_top, |line, _| {
            lines.push(line.to_owned())
        });
        lines
    };
    use WhiteSpace::*;
    let height = font::LINE as i32 * 2;
    for space in [Normal, Nowrap, Pre, PreLine, PreWrap] {
        for text in ["a b c", "\n\nA", " \n\n x  ", "ä 文 x", ""] {
            let lines = font::wrap(text, Some(1), space);
            let last = lines.len() as i32 * height;
            assert_eq!(collect(text, 1, space, 2, -last, -1), lines);
            assert!(collect(text, 1, space, 2, -400_000, 0).is_empty());
        }
    }
    assert_eq!(collect("\n\nA", 1, Pre, 2, -3 * height + 1, 0).len(), 3);
    assert!(!collect("x", 1, Pre, u32::MAX, i32::MIN, i32::MAX).is_empty());
}

#[test]
fn ellipsize_cuts_to_limit_with_ellipsis() {
    assert_eq!(ellipsize("short", 200), "short");
    let cut = ellipsize("Add retry backoff to the payment webhook handler", 120);
    assert!(cut.ends_with('…'), "{cut}");
    assert!(font::width(&cut) <= 120, "{cut} {}", font::width(&cut));
}
