//! A keyboard to type on (LLP 1231 D10). A key is its Linux key code, named by the key
//! map copied from exact2 (`keymap.rs`) with Shift as held. What a key then does is what
//! exact2's keyboard does (`host/painted/src/presenter/shortcuts.rs` and
//! `keyboard_tests.rs`), which is what the web does.

use super::{After, Calls, Editing, Editor, Host, Http};
use crate::font;
use crate::keymap;
use crate::keys::{Held, Keys};
use crate::paint::field_value;
use exact_core_engine::{CoreEngine, DataPath};
use exact_scene::Kind;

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
    /// Focus events share the input queue with text changes. A blur
    /// belongs to the edit that started it, even if the field survives.
    pub fn editor_focus(&mut self, field: Editor, entered: bool) -> Result<(), String> {
        let node = field.node;
        if self.inert(node)
            || !self.snapshot.item(node).is_some_and(|i| {
                i.node.generation == field.generation && Kind::of(i.node.kind) == Some(Kind::Field)
            })
        {
            return Ok(());
        }
        if entered {
            if !self.enabled(node)
                || self
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.field.serial >= field.serial)
            {
                return Ok(());
            }
            let initial = self
                .engine
                .terminal_needs_commit(node)
                .then(|| self.field_text(node).to_owned());
            self.editor = Some(Editing {
                field,
                initial,
                changed: None,
            });
        } else {
            let Some(edit) = self.editor.as_mut().filter(|e| e.field == field) else {
                return Ok(());
            };
            if let Some(text) = edit
                .changed
                .take()
                .filter(|v| Some(v) != edit.initial.as_ref())
            {
                self.engine.terminal_change(node, &text)?;
                self.settle()?;
                if self.editor.is_none() {
                    return Ok(());
                }
            }
            self.editor = None;
        }
        self.engine.terminal_focus(node, entered)?;
        self.settle()
    }

    pub fn take_native_blur(&mut self) -> Option<Editor> {
        self.blur
            .take()
            .filter(|field| self.editor.as_ref().is_some_and(|e| e.field == *field))
    }

    /// Say which keys the display's keyboard is. A session boots with a keyboard to type on.
    pub fn keys_are(&mut self, keys: Keys) {
        self.keys = keys;
        self.stale = true;
    }

    /// The keys held as the keyboard arrives at the app, by Linux key code, or none as it
    /// leaves: the modifiers among them are held for the keys that follow.
    pub fn keys_held(&mut self, codes: &[u32]) {
        let bits = codes.iter().filter_map(|&code| Held::bit(code));
        self.modifiers = bits.fold(0, |held, bit| held | bit);
    }

    /// A key of the display's keyboard went down, by its Linux key code, or repeats while
    /// it is held. On a keypad the code is the key its table gives ([`Host::key`]); on a
    /// keyboard it is the key a US keyboard has there ([`Host::stroke`]).
    pub fn key_down(&mut self, code: u32, repeat: bool) -> Result<After, String> {
        if let Keys::Keypad(keypad) = self.keys {
            let key = keypad
                .iter()
                .find(|&&(at, _)| at == code)
                .map(|&(_, key)| key);
            return match (key, repeat) {
                (Some(key), false) => self.key(key),
                (Some(key), true) => self.repeat(key),
                (None, _) => Ok(After::Stay),
            };
        }
        let modifier = Held::bit(code);
        self.modifiers |= modifier.unwrap_or(0);
        let held = Held::of(self.modifiers);
        match keymap::key(code, held.shift) {
            Some((_, name)) if !(repeat && modifier.is_some()) => self.stroke(name, held, repeat),
            _ => Ok(After::Stay),
        }
    }

    /// A key of the display's keyboard came up.
    pub fn key_up(&mut self, code: u32) {
        self.modifiers &= !Held::bit(code).unwrap_or(0);
    }

    /// A key of a keyboard to type on, named as UI Events names it (`KeyboardEvent.key`),
    /// with the modifiers held, against the frame presented. In order:
    ///
    /// 1. A shown button whose `aria-keyshortcuts` names the chord takes it, and is
    ///    pressed unless it is disabled or the key is a repeat. A field keeps its typing:
    ///    while the focus is in one, only Escape or a chord with Control or Meta is a
    ///    button's.
    /// 2. The page's `keydown` handlers hear it, and one that calls `preventDefault()`
    ///    keeps it.
    /// 3. The key does what it does on the web. Tab moves the focus to the next stop and
    ///    Shift+Tab to the one before. A key that types joins a focused field's text, and
    ///    Backspace takes its last character. Enter and Space press a focused control.
    ///    Escape dismisses an open dialog. The Back key, and Alt with the left arrow, go
    ///    one step back. The arrows, Page Up, Page Down, Home and End scroll.
    pub fn stroke(&mut self, name: &str, held: Held, repeat: bool) -> Result<After, String> {
        let field = |host: &Self| host.live_focus().filter(|&focus| host.editable(focus));
        let typed = field(self).is_some() && name != "Escape" && !(held.control || held.meta);
        if let Some(button) = self.answers(name, held).filter(|_| !typed) {
            if !repeat && self.enabled(button) {
                self.press(button)?;
            }
            return Ok(self.after());
        }
        if self.heard(name)? || matches!(name, "Shift" | "Control" | "Alt" | "Meta") {
            return Ok(self.after());
        }
        // A key shows where the focus is, wherever a pointer left it unshown.
        if !std::mem::replace(&mut self.ring, true) {
            self.stale = true;
        }
        let back = name == "BrowserBack" || (name == "ArrowLeft" && held.alt && !held.control);
        if name == "Tab" && held.types() {
            self.tab(held.shift);
        } else if back || name == "Escape" {
            // Escape is an open dialog's. Back at the first screen has no step to take,
            // and a window stays open: only a keypad's Back asks the system to leave.
            if !repeat && (back || !self.companion.open_modals.is_empty()) {
                self.back()?;
            }
        } else if let Some(field) = field(self).filter(|_| held.types()) {
            self.edit(field, name);
        } else if matches!(name, "Enter" | " ") && held.types() {
            if let Some(focus) = self.live_focus().filter(|_| !repeat) {
                self.press(focus)?;
            }
        } else if held.types() && !held.shift {
            let line = font::LINE as f32;
            match name {
                "ArrowDown" => self.scroll_by(|_| line),
                "ArrowUp" => self.scroll_by(|_| -line),
                "PageDown" => self.scroll_by(|port| (port - line).max(line)),
                "PageUp" => self.scroll_by(|port| -(port - line).max(line)),
                "End" => self.scroll_by(|_| f32::INFINITY),
                "Home" => self.scroll_by(|_| f32::NEG_INFINITY),
                _ => {}
            }
        }
        self.settle()?;
        Ok(self.after())
    }

    /// Tab: the focus moves to the next stop in the page's order, or with `back` to the
    /// one before, and from the last around to the first. From a focus that is no stop it
    /// goes on from that node's place in the page.
    fn tab(&mut self, back: bool) {
        let order = self.snapshot.all_reading_order();
        let place = |node: u32| order.iter().position(|&other| other == node);
        let mut stops: Vec<(usize, u32)> = self
            .stops(true)
            .iter()
            .filter_map(|&(node, _)| Some((place(node)?, node)))
            .collect();
        stops.sort_unstable();
        let from = self.focus.and_then(place);
        let next = match (from, back) {
            (Some(from), false) => stops.iter().find(|stop| stop.0 > from).or(stops.first()),
            (Some(from), true) => stops.iter().rfind(|stop| stop.0 < from).or(stops.last()),
            (None, false) => stops.first(),
            (None, true) => stops.last(),
        };
        if let Some(&(_, next)) = next {
            self.focus_by_key(next);
        }
    }

    /// Type a key into `field`, at the end of its text: a key that types a character adds
    /// it, and Backspace takes the last away.
    fn edit(&mut self, field: u32, name: &str) {
        let text = field_value(&self.snapshot, &self.companion, &self.typed, field).to_string();
        let chars = text.chars().count() as u32;
        let [start, end] = self
            .selection
            .get(&field)
            .copied()
            .unwrap_or([chars, chars]);
        let (start, end) = (start.min(chars), end.min(chars).max(start.min(chars)));
        let mut characters = name.chars();
        let (next, caret) = match (characters.next(), characters.next()) {
            (Some(character), None) => {
                let mut next: String = text.chars().take(start as usize).collect();
                next.push(character);
                next.extend(text.chars().skip(end as usize));
                (next, start + 1)
            }
            _ if name == "Backspace" && (start < end || start > 0) => {
                let from = if start < end { start } else { start - 1 };
                let mut next: String = text.chars().take(from as usize).collect();
                next.extend(text.chars().skip(end as usize));
                (next, from)
            }
            _ => return,
        };
        self.selection.insert(field, [caret, caret]);
        self.type_text(field, next);
    }
}
