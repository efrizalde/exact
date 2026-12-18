//! Identifier rows pinned to the frame taken by the AppKit presenter.
use super::*;
use exact_apple_session::identifiers;

#[derive(Default)]
pub(super) struct IdentifierRows {
    entries: Vec<(u32, u32, usize)>,
    text: String,
}

impl IdentifierRows {
    fn end(&self, count: usize) -> usize {
        self.entries[..count].last().map_or(0, |row| row.2)
    }

    fn get(&self, index: usize) -> Option<(u32, u32, &str)> {
        let &(slot, id, end) = self.entries.get(index)?;
        Some((slot, id, &self.text[self.end(index)..end]))
    }

    fn prefix(&self, count: usize) -> Self {
        let mut rows = Self {
            entries: Vec::with_capacity(self.entries.len()),
            text: String::with_capacity(self.text.len()),
        };
        rows.entries.extend_from_slice(&self.entries[..count]);
        rows.text.push_str(&self.text[..self.end(count)]);
        rows
    }
}

impl Frame {
    // A display update can advance the reader epoch without changing any names.
    // Hold the last naming epoch so a current cursor can skip the entire table.
    pub(super) fn project_identifiers(&mut self, engine: &CoreEngine, visible: Option<&Self>) {
        if let Some(frame) = visible {
            self.fixed_identifiers = frame.fixed_identifiers;
            self.reader_stamp = frame.reader_stamp;
            self.stamp = frame.stamp;
            self.rows = frame.rows.clone();
            if self.fixed_identifiers {
                return;
            }
        } else {
            self.fixed_identifiers = identifiers::fixed(engine.plan());
        }
        let empty = IdentifierRows::default();
        let old = self.rows.as_deref().unwrap_or(&empty);
        let mut matching = 0;
        let mut changed = None;
        let stamp = engine.test_identifiers(self.reader_stamp, |slot, id, name| {
            #[cfg(test)]
            {
                self.identifier_visits += 1;
            }
            if changed.is_none() && old.get(matching) == Some((slot, id, name)) {
                matching += 1;
                return;
            }
            let rows = changed.get_or_insert_with(|| old.prefix(matching));
            rows.text.push_str(name);
            rows.entries.push((slot, id, rows.text.len()));
        });
        let Some(stamp) = stamp else { return };
        self.reader_stamp = Some(stamp);
        if let Some(rows) = changed {
            self.rows = Some(Arc::new(rows));
        } else if matching != old.entries.len() {
            self.rows = (matching != 0).then(|| Arc::new(old.prefix(matching)));
        } else if self.stamp.is_some_and(|s| s.0 == stamp.0) {
            return;
        }
        self.stamp = Some(stamp);
    }
}

/// # Safety
/// Main owns the worker handle and cursor. The callback borrows its bytes during the call.
#[no_mangle]
pub unsafe extern "C" fn exact_worker_identifiers(
    raw: *mut c_void,
    cursor: *mut identifiers::Cursor,
    ctx: *mut c_void,
    receive: identifiers::Receive,
) -> *mut identifiers::Cursor {
    let s = &*raw.cast::<WorkerSession>();
    let Some(names) = s.meta.0.lock().unwrap().appkit.visible.clone() else {
        return cursor;
    };
    identifiers::read_test_identifiers(
        |since, visit| {
            if since == names.stamp {
                return None;
            }
            if let Some(rows) = &names.rows {
                let mut start = 0;
                for &(slot, id, end) in &rows.entries {
                    visit(slot, id, &rows.text[start..end]);
                    start = end;
                }
            }
            names.stamp
        },
        cursor,
        ctx,
        receive,
    )
}
