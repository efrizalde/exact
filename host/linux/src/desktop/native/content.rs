//! Authoritative edits preserve a live selection but start a new history.
use super::*;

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
