//! A pointer and a finger (LLP 1231 D11), aimed at the frame presented. The rules are the
//! cases exact2 holds its own presenter to (`host/painted/src/presenter/touch_tests.rs`),
//! which are the web's and Android's.

use super::{Calls, Host, Http};
use crate::font;
use crate::keys::Keys;
use exact_core_engine::{CoreEngine, DataPath};
use exact_scene::flag;

/// How far a finger may drift from where it came down and still tap, in pixels: Android's
/// touch slop (`ViewConfiguration.getScaledTouchSlop`, 8 dp).
pub const TOUCH_SLOP: f32 = 8.0;

/// A finger on the display.
#[derive(Clone, Copy)]
pub(super) struct Contact {
    id: i32,
    down: (f32, f32),
    /// The control under the finger as it came down.
    target: Option<u32>,
    /// Once the finger has left the slop: the scroller it moves, and where it last was.
    pan: Option<(Option<u32>, f32)>,
}

impl<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    > Host<C, H, DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    /// The pointer's button went down at a point of the frame presented. The focus moves
    /// to the control there, and is shown only on a field; a press on no control takes the
    /// focus from where it was.
    pub fn pointer_down(&mut self, x: f32, y: f32) -> Result<(), String> {
        self.pressed = self.hit(x, y);
        self.pan_at = Some((x, y));
        // The presented frame scrolled a focused field's text to
        // show its caret; the click maps through the same shift.
        let was_focused = self.focus.is_some() && self.focus == self.pressed;
        self.aim(self.pressed);
        if let Some(field) = self.pressed.filter(|&node| self.editable(node)) {
            if let Some(at) = self.caret_at_point(field, x, y, was_focused) {
                self.selection.insert(field, [at, at]);
                self.stale = true;
            }
        }
        self.settle()
    }

    /// The character offset in `field` nearest the point, as the
    /// painter laid its text out: inside the frame's padding,
    /// moved left to show the caret where the field was focused
    /// and its text too long, its line box centred in the field.
    /// A secure field measures its mask.
    fn caret_at_point(&self, field: u32, x: f32, y: f32, scrolled: bool) -> Option<u32> {
        let rect = self
            .presented
            .as_ref()?
            .controls
            .iter()
            .rev()
            .find(|control| control.node == field)
            .map(|control| control.rect)?;
        let value = self.field_text(field);
        let secure = self
            .companion
            .nodes
            .get(&field)
            .is_some_and(|meta| meta.secure);
        let shown: String = match secure {
            true => "*".repeat(value.chars().count()),
            false => value.to_string(),
        };
        let within_x = rect.x + 4;
        let within_w = (rect.w - 8).max(0);
        let caret = self
            .selection
            .get(&field)
            .map_or(shown.chars().count(), |&[_, caret]| {
                (caret as usize).min(shown.chars().count())
            });
        // The painter's own measure: the authored face where a
        // native painter stands, else the bitmap strike.
        let advance = |at: usize| {
            self.field_caret_advance(field, &shown, at)
                .unwrap_or_else(|| {
                    let head: String = shown.chars().take(at).collect();
                    (font::width(&head) as f32, 0., font::LINE as f32)
                })
        };
        let count = shown.chars().count();
        let (caret_x, caret_y, caret_h) = advance(caret);
        let end = caret_x.round() as i32 + 1;
        let left = within_x - (end + 1 - within_w).max(0) * i32::from(scrolled);
        let target = x - left as f32;
        // The line box centres in the field, moving up only to
        // keep a caret below the fold in view, as the painter
        // places it; the click's line is read through that top.
        let (_, last_y, last_h) = advance(count);
        let total = last_y + last_h;
        let mut top = ((rect.h as f32 - total) / 2.).max(0.);
        if scrolled {
            top = top.min(rect.h as f32 - 1. - (caret_y + caret_h));
        }
        let row = y - rect.y as f32 - top;
        let mut best = (0u32, f32::INFINITY);
        for at in 0..=count {
            let (x, line_y, line_h) = advance(at);
            let off_line = if (line_y..line_y + line_h).contains(&row) {
                0.
            } else {
                (row - line_y).abs().min((row - line_y - line_h).abs())
            };
            let distance = off_line * 10_000. + (x - target).abs();
            if distance < best.1 {
                best = (at as u32, distance);
            }
        }
        Some(best.0)
    }

    /// The pointer's button came up at a point: the control it went down on is pressed if
    /// the pointer is still on it.
    /// The pointer moved with its button held: over a field it
    /// drags the selection from where the button went down; any
    /// other node hears pan travel, where it declares a pan
    /// handler.
    pub fn pointer_move(&mut self, x: f32, y: f32) -> Result<(), String> {
        let (Some(node), Some((px, py))) = (self.pressed, self.pan_at) else {
            return Ok(());
        };
        self.pan_at = Some((x, y));
        if self.editable(node) && self.focus == Some(node) {
            if let Some(at) = self.caret_at_point(node, x, y, true) {
                let anchor = self.selection.get(&node).map_or(at, |&[anchor, _]| anchor);
                if self.selection.get(&node) != Some(&[anchor, at]) {
                    self.selection.insert(node, [anchor, at]);
                    self.stale = true;
                }
            }
            return self.settle();
        }
        let (dx, dy) = ((x - px) as f64, (y - py) as f64);
        if dx == 0.0 && dy == 0.0 {
            return Ok(());
        }
        self.engine.terminal_pan(node, dx, dy)?;
        self.posted = true;
        self.settle()
    }

    /// The innermost drop target at a point: the topmost painted
    /// control there that declares a drop or drag handler. A field
    /// inside a drop target does not shadow it.
    fn drag_target(&self, x: f32, y: f32) -> Option<u32> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let controls = &self.presented.as_ref()?.controls;
        controls
            .iter()
            .rev()
            .filter(|control| control.rect.intersect(control.clip).contains(x, y))
            .map(|control| control.node)
            .find(|node| {
                self.companion
                    .nodes
                    .get(node)
                    .is_some_and(|meta| meta.has_drop || meta.has_drag)
            })
    }

    /// A file drag is over a point: the target it entered hears
    /// dragenter, the one it left hears dragleave, and the target
    /// under it hears dragover. The shell reports the dragged
    /// paths, so handlers see the same files a drop would deliver.
    pub fn drag_files_over(&mut self, x: f32, y: f32, files: &[String]) -> Result<(), String> {
        let target = self.drag_target(x, y);
        if target != self.drag_over.map(|(node, ..)| node) {
            if let Some((left, ..)) = self.drag_over.take() {
                self.engine.terminal_drag(
                    left,
                    x as f64,
                    y as f64,
                    files,
                    exact_plan::EventKind::Dragleave,
                )?;
                self.posted = true;
            }
            self.drag_over = target.map(|node| (node, x, y));
            if let Some(entered) = target {
                self.engine.terminal_drag(
                    entered,
                    x as f64,
                    y as f64,
                    files,
                    exact_plan::EventKind::Dragenter,
                )?;
                self.posted = true;
            }
        }
        if let Some(node) = target {
            self.drag_over = Some((node, x, y));
            self.engine.terminal_drag(
                node,
                x as f64,
                y as f64,
                files,
                exact_plan::EventKind::Dragover,
            )?;
            self.posted = true;
        }
        self.settle()
    }

    /// A file drag left the window or was cancelled: the target it
    /// was over hears dragleave, and nothing stays lit.
    pub fn drag_files_leave(&mut self, files: &[String]) -> Result<(), String> {
        if let Some((left, x, y)) = self.drag_over.take() {
            self.engine.terminal_drag(
                left,
                x as f64,
                y as f64,
                files,
                exact_plan::EventKind::Dragleave,
            )?;
            self.posted = true;
        }
        self.settle()
    }

    /// Files dropped at a point: the innermost drop target there
    /// hears the drop. A drop ends the drag, so no dragleave
    /// follows it.
    pub fn drop_files(&mut self, x: f32, y: f32, files: &[String]) -> Result<(), String> {
        self.drag_over = None;
        let Some(node) = self.drag_target(x, y) else {
            return Ok(());
        };
        self.engine.terminal_drop(node, x as f64, y as f64, files)?;
        self.posted = true;
        self.settle()
    }

    pub fn pointer_up(&mut self, x: f32, y: f32) -> Result<(), String> {
        self.pan_at = None;
        match self.pressed.take() {
            Some(pressed) if self.hit(x, y) == Some(pressed) => self.activate(pressed),
            _ => Ok(()),
        }
    }

    /// The pointer left the display or the seat lost its pointer: nothing stays pressed.
    pub fn pointer_leave(&mut self) {
        self.pressed = None;
        self.pan_at = None;
    }

    /// The wheel turned over a point by `dy` pixels, down when positive: the innermost
    /// scroller there that can move that way moves.
    pub fn wheel(&mut self, x: f32, y: f32, dy: f32) -> Result<(), String> {
        self.wheel_series(x, y, dy, std::iter::empty())
    }

    /// Sample consecutive turns at one point in one direction. Stop polling at
    /// an edge or on nested ports so the next turn can choose another target.
    pub fn wheel_series(
        &mut self,
        x: f32,
        y: f32,
        dy: f32,
        more: impl Iterator<Item = f32>,
    ) -> Result<(), String> {
        let scrollers = self.scrollers_at(x, y);
        if let [node] = scrollers.as_slice() {
            if let Some((_, port, content)) = self.port(*node) {
                let most = (content - port).max(0.);
                let mut next = self.offset(*node);
                for delta in std::iter::once(dy).chain(more) {
                    let before = next;
                    next = (before + delta).clamp(0., most);
                    if next == before || next == 0. || next == most {
                        break;
                    }
                }
                self.scroll_to(*node, next, port, content);
            }
        } else if let Some(&scroller) = scrollers.iter().find(|&&s| self.room(s, dy)) {
            self.scroll_node(scroller, dy);
        }
        self.settle()
    }

    /// A finger came down at a point of the frame presented. One finger is followed: a
    /// second, while the first is down, is not.
    pub fn touch_down(&mut self, id: i32, x: f32, y: f32) {
        let target = self.hit(x, y);
        self.contact.get_or_insert(Contact {
            id,
            down: (x, y),
            target,
            pan: None,
        });
    }

    /// The finger moved. Within the slop of where it came down it is still a tap. Past
    /// it the finger pans: the innermost scroller under where it came down that can move
    /// that way follows it from there, and the lift presses nothing.
    pub fn touch_move(&mut self, id: i32, x: f32, y: f32) -> Result<(), String> {
        let Some(mut contact) = self.contact.filter(|contact| contact.id == id) else {
            return Ok(());
        };
        match contact.pan {
            None => {
                let (dx, dy) = (x - contact.down.0, y - contact.down.1);
                if dx.hypot(dy) <= self.slop {
                    return Ok(());
                }
                let under = self.scrollers_at(contact.down.0, contact.down.1);
                let moves = under.iter().find(|&&scroller| self.room(scroller, -dy));
                contact.pan = Some((moves.or(under.first()).copied(), y));
            }
            Some((scroller, last)) => {
                if let Some(scroller) = scroller {
                    self.scroll_node(scroller, last - y);
                }
                contact.pan = Some((scroller, y));
            }
        }
        self.contact = Some(contact);
        self.settle()
    }

    /// The finger lifted. A tap moves the focus to the control it came down on, as a
    /// pointer's press does, and presses it.
    pub fn touch_up(&mut self, id: i32) -> Result<(), String> {
        let Some(contact) = self.contact.filter(|contact| contact.id == id) else {
            return Ok(());
        };
        self.contact = None;
        if contact.pan.is_some() {
            return Ok(());
        }
        self.aim(contact.target);
        match contact.target {
            Some(target) => self.activate(target),
            None => self.settle(),
        }
    }

    /// The display took the finger away: nothing is pressed.
    pub fn touch_cancel(&mut self) {
        self.contact = None;
    }

    /// Use `slop` as the distance a finger may drift and still tap, for a display whose
    /// system gives its own, or for a check that seeds another.
    pub fn slop_with(&mut self, slop: f32) {
        self.slop = slop;
    }

    /// The topmost control the presented frame shows at a point.
    fn hit(&self, x: f32, y: f32) -> Option<u32> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let controls = &self.presented.as_ref()?.controls;
        let mut over = controls.iter().rev();
        let shown = over.find(|control| control.rect.intersect(control.clip).contains(x, y));
        shown.map(|control| control.node)
    }

    /// The scrollers the presented frame shows at a point, the innermost first.
    fn scrollers_at(&self, x: f32, y: f32) -> Vec<u32> {
        let (x, y) = (x.floor() as i32, y.floor() as i32);
        let scrollers = self.presented.iter().flat_map(|shown| &shown.scrollers);
        let under = scrollers
            .rev()
            .filter(|scroller| scroller.port.contains(x, y));
        under.map(|scroller| scroller.node).collect()
    }

    /// Move the focus as a press at `target` does: to an enabled control that takes the
    /// focus, and from everything for a press on none. A disabled control leaves the
    /// focus where it is. A focus a pointer placed is not shown, but on a field.
    fn aim(&mut self, target: Option<u32>) {
        let flags = |node: u32| self.snapshot.item(node).map_or(0, |item| item.node.flags);
        let takes = flag::FOCUSABLE | flag::EDITABLE;
        let before = self.painted_focus();
        self.focus = match target {
            Some(node) if flags(node) & flag::DISABLED != 0 => return,
            Some(node) if flags(node) & takes != 0 => Some(node),
            _ => None,
        };
        self.ring = false;
        self.stale |= before != self.painted_focus();
    }

    /// Press `node` as a click or a tap does. A field is not pressed: with no keyboard to
    /// type on, the system's keyboard is put up for it.
    fn activate(&mut self, node: u32) -> Result<(), String> {
        if self.enabled(node) && self.editable(node) {
            if matches!(self.keys, Keys::Keypad(_)) {
                self.ask_keyboard(node);
            }
        } else if self.enabled(node) && self.pressable(node) {
            return self.press(node);
        }
        self.settle()
    }
}
