#![cfg(windows)]
use exact_windows_editor::{
    tsf::{Motion, Store},
    Document, Edit, Field,
};
use windows::Win32::Foundation::HWND;
use windows_core::{ComObject, Result};

fn store(text: &str) -> ComObject<Store> {
    let field = Field {
        session: 1,
        generation: 2,
        node: 3,
    };
    Store::multiline(HWND::default(), Document::new(field, 7, text).unwrap())
}

fn splice(store: &Store) -> Edit {
    let mut edits = store.take_edits();
    assert_eq!(edits.len(), 1);
    edits.pop().unwrap()
}

#[test]
fn seeded_history_opt_in_and_branch_discard() -> Result<()> {
    let store = store("a");
    store.insert("b")?;
    splice(&store);
    store.undo()?;
    assert!(store.take_edits().is_empty());
    store.enable_history();
    store.insert("🦊")?;
    splice(&store);
    store.undo()?;
    let undo = splice(&store);
    assert_eq!(undo.replaced, 1..3);
    assert_eq!(undo.revision, 3);
    store.redo()?;
    assert_eq!(splice(&store).inserted, "🦊");
    store.undo()?;
    splice(&store);
    store.insert("字")?;
    assert_eq!(splice(&store).revision, 6);
    store.redo()?;
    assert!(store.take_edits().is_empty());
    Ok(())
}

#[test]
fn seeded_splice_can_join_the_next_grapheme_without_replacing_it() -> Result<()> {
    let store = store("👩🚀x");
    store.enable_history();
    store.navigate(Motion::Right, false)?;
    store.insert("\u{200d}")?;
    assert_eq!(splice(&store).replaced, 2..2);
    assert_eq!(store.selection(), 5..5);
    assert!(store.undo()?);
    assert_eq!(splice(&store).replaced, 2..3);
    assert_eq!(store.selection(), 2..2);
    assert!(store.redo()?);
    assert_eq!(splice(&store).replaced, 2..2);
    assert_eq!(store.selection(), 5..5);
    store.delete(false)?;
    assert_eq!(splice(&store).replaced, 0..5);
    assert_eq!(store.selection(), 0..0);
    Ok(())
}

#[test]
fn seeded_backwards_selection_and_grapheme_deletion() -> Result<()> {
    let store = store("X🦊e\u{301}\n");
    store.enable_history();
    store.navigate(Motion::End, false)?;
    for _ in 0..3 {
        store.navigate(Motion::Left, true)?;
    }
    assert_eq!(store.selection(), 1..6);
    store.insert("Y")?;
    splice(&store);
    store.undo()?;
    let edit = splice(&store);
    assert_eq!(edit.replaced, 1..2);
    assert_eq!(edit.inserted, "🦊e\u{301}\n");
    assert_eq!(store.selection(), 1..6);
    store.navigate(Motion::Right, true)?;
    assert_eq!(store.selection(), 3..6);
    store.navigate(Motion::End, false)?;
    for _ in 0..3 {
        store.delete(false)?;
    }
    assert_eq!(store.take_edits().len(), 3);
    store.undo()?;
    let edit = splice(&store);
    assert_eq!(edit.replaced, 1..1);
    assert_eq!(edit.inserted, "🦊e\u{301}\n");
    assert_eq!(store.selection(), 6..6);
    store.redo()?;
    assert_eq!(splice(&store).replaced, 1..6);
    Ok(())
}

#[test]
fn seeded_undo_keeps_only_bounded_groups_and_splices_the_touched_span() -> Result<()> {
    let prefix = "x".repeat(1024 * 1024);
    let store = store(&prefix);
    store.enable_history();
    store.navigate(Motion::End, false)?;
    for _ in 0..129 {
        store.insert("x")?;
    }
    assert_eq!(store.take_edits().len(), 129);
    for index in (1..=128).rev() {
        store.undo()?;
        let at = prefix.len() + index;
        assert_eq!(splice(&store).replaced, at..at + 1);
    }
    store.undo()?;
    assert!(store.take_edits().is_empty());
    Ok(())
}

#[test]
fn seeded_oversized_edit_keeps_one_undo_and_drops_stale_offsets() -> Result<()> {
    let store = store("a");
    store.enable_history();
    store.insert("b")?;
    store.insert(&"🦊".repeat(524289))?;
    store.take_edits();
    assert!(store.undo()?);
    assert_eq!(splice(&store).replaced, 1..1048579);
    assert!(!store.undo()?);
    assert!(store.redo()?);
    store.insert("C")?;
    assert!(store.undo()?);
    assert!(!store.undo()?);
    Ok(())
}

#[test]
fn seeded_forward_delete_stops_on_navigation() -> Result<()> {
    let store = store("a🦊\r\nbc");
    store.enable_history();
    for _ in 0..3 {
        store.delete(true)?;
    }
    store.navigate(Motion::Right, false)?;
    store.delete(true)?;
    store.take_edits();
    store.undo()?;
    assert_eq!(splice(&store).inserted, "c");
    store.undo()?;
    let edit = splice(&store);
    assert_eq!(edit.replaced, 0..0);
    assert_eq!(edit.inserted, "a🦊\r\n");
    Ok(())
}

#[test]
fn seeded_limit_change_keeps_the_undo_cursor_until_a_group_fits() -> Result<()> {
    let store = store("ab");
    store.enable_history();
    store.navigate(Motion::End, false)?;
    store.insert("🦊")?;
    store.undo()?;
    store.take_edits();
    store.set_limit(3);
    assert!(!store.redo()?);
    assert_eq!(store.selection(), 2..2);
    assert!(store.take_edits().is_empty());
    store.set_limit(4);
    assert!(store.redo()?);
    assert_eq!(splice(&store).inserted, "🦊");
    Ok(())
}
