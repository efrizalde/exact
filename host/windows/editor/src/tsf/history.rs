//! A group shares unchanged rope leaves. Its two boundaries track the
//! prefix and suffix untouched by any splice, including IME rewrites.
use super::{position, viewport::Layout, Store};
use crate::Document;
use ropey::Rope;
use std::{collections::VecDeque, ops::Range, rc::Rc};
use windows::Win32::UI::TextServices::*;
use windows_core::Result;

const GROUPS: usize = 128;
const CHANGED_UNITS: usize = 1 << 20;

#[derive(Copy, Clone, Eq, PartialEq)]
pub(super) enum Kind {
    Atomic,
    Typing,
    Backspace,
    Delete,
}

pub(super) struct State {
    revision: u64,
    text: Rope,
    selection: Range<usize>,
    style: TS_SELECTIONSTYLE,
    trailing: bool,
}

impl State {
    pub fn capture(store: &Store, doc: &Document) -> Self {
        Self {
            revision: doc.revision(),
            text: doc.text.clone(),
            selection: doc.selection(),
            style: store.style.get(),
            trailing: store.trailing.get(),
        }
    }

    fn units(&self) -> usize {
        self.text.len_utf16_cu()
    }
}

struct Change {
    before: State,
    start: usize,
    suffix: usize,
}

impl Change {
    fn slice<'a>(&self, state: &'a State) -> ropey::RopeSlice<'a> {
        let start = state.text.utf16_cu_to_char(self.start);
        let end = state.text.utf16_cu_to_char(state.units() - self.suffix);
        state.text.slice(start..end)
    }

    fn extend(&mut self, at: Range<usize>, units: usize) {
        self.start = self.start.min(at.start);
        self.suffix = self.suffix.min(units - at.end);
    }
}

struct Group {
    change: Change,
    after: State,
}

impl Group {
    fn cost(&self) -> usize {
        let unchanged = self.change.start + self.change.suffix;
        (self.change.before.units() - unchanged) + (self.after.units() - unchanged)
    }
}

#[derive(Default)]
pub(super) struct History {
    groups: VecDeque<Group>,
    cursor: usize,
    joining: Option<Kind>,
    composition: Option<Change>,
    keep: u64,
    pub saved: [Option<Rc<Layout>>; 2],
    units: usize,
}

impl History {
    // Intermediate paints in a typing group must not evict its starting
    // layout. Replaying an edit saves the other side for the return trip.
    pub fn remember(&mut self, old: &Rc<Layout>, next: &Layout) {
        let edited = old.revision != next.revision;
        // A jump or resize can use the spare slot beside an undo view.
        if let Some(undo) = self.saved[0]
            .as_deref()
            .filter(|l| !edited && l.revision != old.revision)
        {
            if old.can_save(next, self.saved[1].as_deref()) && old.fits_with(Some(undo)) {
                self.saved[1] = Some(old.clone());
            }
            return;
        }
        if edited && old.revision != self.keep {
            // A paste can still be waiting for layout when typing starts.
            // Keep the previous keystroke even then, without evicting Undo.
            let spare = self.saved[1]
                .as_ref()
                .is_none_or(|l| l.revision > self.keep);
            if self.joining == Some(Kind::Typing)
                && old.revision > self.keep
                && spare
                && old.can_save(next, None)
                && self.saved[0]
                    .as_deref()
                    .is_none_or(|l| old.fits_with(Some(l)))
            {
                self.saved[1] = Some(old.clone());
            }
            return;
        }
        if old.can_save(next, self.saved[0].as_deref()) {
            // On undo the view we just restored can give up its slot.
            let mut views = self.saved.iter().flatten();
            let spare = views.find(|l| {
                let useful = if edited {
                    !l.same_ink(next)
                } else {
                    l.revision == old.revision && l.can_save(next, None)
                };
                useful && old.fits_with(Some(l))
            });
            self.saved = [Some(old.clone()), spare.cloned()];
        } else if edited {
            // Short rows can move a distant paragraph without changing it.
            self.saved[0].take_if(|l| l.revision != old.revision);
            self.saved[1] = None;
        } else if let Some(start) = self.saved[0].as_deref() {
            // During a resize, keep the starting size and the last step.
            // A saved edit has priority over either end of the drag.
            if self.saved[1]
                .as_deref()
                .is_none_or(|l| l.revision == old.revision)
                && old.can_save(next, None)
                && old.fits_with(Some(start))
            {
                self.saved[1] = Some(old.clone());
            }
        }
    }

    pub fn begin(&mut self, before: State) {
        self.keep = before.revision;
        self.joining = None;
        self.composition = Some(Change {
            start: before.units(),
            suffix: before.units(),
            before,
        });
    }

    pub fn commit(&mut self, after: State, rejected: bool) {
        if let Some(change) = self.composition.take() {
            if !rejected
                && change.start + change.suffix <= change.before.units()
                && change.slice(&change.before) != change.slice(&after)
            {
                self.push(change, after, Kind::Atomic);
            }
        }
    }

    pub fn record(&mut self, before: State, after: State, at: Range<usize>, kind: Kind) {
        if let Some(change) = &mut self.composition {
            change.extend(at, before.units());
            return;
        }
        let mut change = Change {
            start: at.start,
            suffix: before.units() - at.end,
            before,
        };
        if self.joining == Some(kind) && change.before.selection.is_empty() {
            let previous = self.groups.pop_back().unwrap();
            self.cursor -= 1;
            self.units -= previous.cost();
            let units = change.before.units();
            change = previous.change;
            change.extend(at, units);
        }
        self.push(change, after, kind);
    }

    fn push(&mut self, change: Change, after: State, kind: Kind) {
        while self.groups.len() > self.cursor {
            self.units -= self.groups.pop_back().unwrap().cost();
        }
        self.keep = change.before.revision;
        let group = Group { change, after };
        self.units += group.cost();
        self.groups.push_back(group);
        // Even a paste larger than the usual history budget must be reversible.
        while self.groups.len() > GROUPS || (self.units > CHANGED_UNITS && self.groups.len() > 1) {
            self.units -= self.groups.pop_front().unwrap().cost();
        }
        self.cursor = self.groups.len();
        self.joining = (kind != Kind::Atomic).then_some(kind);
    }
}

impl Store {
    // A service can set the final selection after SetText or EndComposition.
    // Committing an earlier composition can add a group without changing text.
    pub(super) fn with_service_history(&self, grant: impl FnOnce() -> Result<()>) -> Result<()> {
        let previous = self
            .history
            .borrow()
            .as_ref()
            .and_then(|h| h.groups.back().map(|g| g.after.revision));
        let result = grant();
        if let Some(group) = self
            .history
            .borrow_mut()
            .as_mut()
            .and_then(|h| h.groups.back_mut())
        {
            let after = &mut group.after;
            let doc = self.document.borrow();
            if Some(after.revision) != previous
                && after.revision == doc.revision()
                && doc.composition().is_none()
            {
                after.selection = doc.selection();
                after.style = self.style.get();
                after.trailing = self.trailing.get();
            }
        }
        result
    }

    pub fn enable_history(&self) {
        self.history
            .borrow_mut()
            .get_or_insert_with(History::default);
    }

    pub fn stop_group(&self) {
        if let Some(history) = self.history.borrow_mut().as_mut() {
            history.joining = None;
        }
    }

    pub fn history_steps(&self) -> (bool, bool) {
        self.history.borrow().as_ref().map_or((false, false), |h| {
            (h.cursor > 0, h.cursor < h.groups.len())
        })
    }

    pub fn undo(&self) -> Result<bool> {
        self.replay(false)
    }

    pub fn redo(&self) -> Result<bool> {
        self.replay(true)
    }

    fn replay(&self, redo: bool) -> Result<bool> {
        self.finish_appends()?;
        if self.lock.get() != 0 {
            return Err(TS_E_SYNCHRONOUS.into());
        }
        if self.is_composing() {
            return Ok(false);
        }
        let change = {
            let mut slot = self.history.borrow_mut();
            let Some(history) = slot.as_mut() else {
                return Ok(false);
            };
            history.joining = None;
            let index = if redo {
                history.cursor
            } else if history.cursor > 0 {
                history.cursor - 1
            } else {
                return Ok(false);
            };
            let Some(group) = history.groups.get(index) else {
                return Ok(false);
            };
            let change = &group.change;
            let target = if redo { &group.after } else { &change.before };
            let mut doc = self.document.borrow_mut();
            let at = change.start..doc.units() - change.suffix;
            let span = change.slice(target);
            if !doc.fits(at.len(), span.len_utf16_cu()) {
                return Ok(false);
            }
            let text = span.to_string();
            let revision = doc.revision();
            let edit = doc.replace(at.clone(), &text).map_err(position)?;
            history.keep = revision;
            doc.select(target.selection.clone()).map_err(position)?;
            self.style.set(target.style);
            self.trailing.set(target.trailing);
            self.column.take();
            self.reveal.set(super::Reveal::Caret);
            history.cursor = index + usize::from(redo);
            edit.map(|edit| {
                self.record_edit(edit);
                TS_TEXTCHANGE {
                    acpStart: at.start as i32,
                    acpOldEnd: at.end as i32,
                    acpNewEnd: (target.units() - change.suffix) as i32,
                }
            })
        };
        self.notify(change, true)?;
        Ok(true)
    }
}
