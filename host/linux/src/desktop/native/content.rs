//! Accessible names and authoritative edits of live widget content.
use super::*;
use gtk4::ffi::{self, GTK_ACCESSIBLE_STATE_BUSY, GTK_ACCESSIBLE_STATE_HIDDEN};

pub(super) fn set_flags(w: &gtk4::Accessible, hidden: bool, busy: bool) {
    let mut keys = [GTK_ACCESSIBLE_STATE_HIDDEN, GTK_ACCESSIBLE_STATE_BUSY];
    let values = [hidden.to_value(), busy.to_value()];
    let flags = values.as_ptr().cast();
    // SAFETY: Value wraps GValue transparently. Both arrays live for this
    // synchronous call, with a matching boolean for each state in order.
    unsafe { ffi::gtk_accessible_update_state_value(w.as_ptr(), 2, keys.as_mut_ptr(), flags) }
}

pub(super) fn label_value(name: &str) -> glib::Value {
    match name {
        "" => glib::Value::from_static_str(glib::gstr!("")),
        text => text.to_value(),
    }
}

pub(super) fn set_name(w: &gtk4::Accessible, name: &str) {
    let mut label = ffi::GTK_ACCESSIBLE_PROPERTY_LABEL;
    let value = label_value(name);
    // SAFETY: The widget, label key and its string GValue stay live for
    // this synchronous GTK call. A single property needs no vectors.
    unsafe { ffi::gtk_accessible_update_property_value(w.as_ptr(), 1, &mut label, value.as_ptr()) }
}

// Clearing a selection releases PRIMARY on X11. A delayed loss of
// ownership can then erase the restored selection. Move both ends to
// the replacement before removing the original text.
pub(super) fn replace_entry(field: &Entry, source: &str) {
    let Some(text) = field.delegate().filter(|text| text.is_focus()) else {
        field.set_text(source);
        return;
    };
    let cursor = text.position();
    let anchor = text.selection_bound();
    if anchor != cursor {
        let buffer = field.buffer();
        let old = buffer.length();
        let undo = text.enables_undo();
        text.set_enable_undo(false);
        // The two strings may exceed GTK's entry buffer limit together.
        let inserted = buffer.insert_text(old, source);
        if usize::from(inserted) == source.chars().count() {
            let shift = |i: i32| i32::from(old) + i.min(i32::from(inserted));
            field.select_region(shift(anchor), shift(cursor));
            buffer.delete_text(0, Some(old));
            text.set_enable_undo(undo);
            return;
        }
        text.set_enable_undo(undo);
    }
    field.set_text(source);
    let end = i32::from(field.text_length());
    field.select_region(anchor.min(end), cursor.min(end));
}

pub(in crate::desktop) fn replace_text(field: &TextView, source: &str) {
    let buffer = field.buffer();
    if !field.is_focus() || !field.is_editable() {
        buffer.set_text(source);
        return;
    }
    let cursor = buffer.cursor_position();
    let anchor = buffer.iter_at_mark(&buffer.selection_bound()).offset();
    if cursor == anchor {
        buffer.set_text(source);
        buffer.place_cursor(&buffer.iter_at_offset(cursor.min(buffer.char_count())));
        return;
    }
    let old = buffer.char_count();
    buffer.begin_irreversible_action();
    buffer.insert(&mut buffer.end_iter(), source);
    let length = buffer.char_count() - old;
    let shift = |i: i32| buffer.iter_at_offset(old + i.min(length));
    buffer.select_range(&shift(cursor), &shift(anchor));
    buffer.delete(&mut buffer.start_iter(), &mut buffer.iter_at_offset(old));
    buffer.end_irreversible_action();
}
