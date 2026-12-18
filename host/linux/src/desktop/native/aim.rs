//! Bind a command to the mounted control before GTK allocates its frame.
use super::*;
use crate::host::Aimed;

pub(in crate::desktop) fn bind(
    requests: Vec<(u32, Aimed)>,
    controls: &[Control],
    _modal: bool,
) -> Vec<(Target, Aimed)> {
    requests
        .into_iter()
        .filter_map(|(node, action)| {
            let c = controls.iter().find(|c| c.target.node == node)?;
            #[cfg(feature = "commands")]
            if matches!(action, Aimed::Edit(_))
                && (c.kind != Kind::Field || c.modal != _modal || !c.enabled || c.hidden)
            {
                return None;
            }
            Some((c.target, action))
        })
        .collect()
}

pub(in crate::desktop) enum Request {
    Scroll(Widget, bool),
    #[cfg(feature = "commands")]
    Edit(Box<Write>),
}

pub(in crate::desktop) fn mount(
    widgets: &HashMap<Target, Native>,
    _editors: &Rc<Editors>,
    aims: Vec<(Target, Aimed)>,
    _ack: u64,
) -> Vec<Request> {
    aims.into_iter()
        .filter_map(|(target, action)| {
            let native = widgets.get(&target)?;
            Some(match action {
                Aimed::Focus | Aimed::Reveal => {
                    Request::Scroll(native.widget.clone(), matches!(action, Aimed::Focus))
                }
                #[cfg(feature = "commands")]
                Aimed::Edit(command) => Request::Edit(Box::new(Write {
                    command,
                    widget: native.widget.clone(),
                    edit: Rc::downgrade(native.edit.as_ref()?),
                    applying: native.applying.clone(),
                    editors: _editors.clone(),
                    ack: _ack,
                })),
            })
        })
        .collect()
}

pub(in crate::desktop) fn run(batch: Vec<Request>) {
    #[cfg(feature = "commands")]
    let mut batch = batch;
    // Test the whole batch against its input watermark before the first
    // replacement advances the serial for the next one.
    #[cfg(feature = "commands")]
    batch.retain(|request| match request {
        Request::Edit(write) => write
            .edit
            .upgrade()
            .is_some_and(|e| e.sent.get() <= write.ack),
        _ => true,
    });
    for request in batch {
        match request {
            Request::Scroll(widget, focus) => scroll::reveal(&widget, focus),
            #[cfg(feature = "commands")]
            Request::Edit(write) => write.apply(),
        }
    }
}

#[cfg(feature = "commands")]
use field::Write;

#[cfg(feature = "commands")]
mod field {
    use super::*;
    use exact_core_engine::{EditorCommand, ReplacementSelection, TextReplacement};

    pub(in crate::desktop) struct Write {
        pub(super) command: EditorCommand,
        pub(super) widget: Widget,
        pub(super) edit: std::rc::Weak<FieldEdit>,
        pub(super) applying: Rc<Cell<bool>>,
        pub(super) editors: Rc<Editors>,
        pub(super) ack: u64,
    }

    enum Field {
        Line(gtk4::Text),
        Body(TextView),
    }

    impl Field {
        fn from(widget: &Widget) -> Option<Self> {
            if let Some(entry) = widget.downcast_ref::<Entry>() {
                Some(Self::Line(entry.delegate()?.downcast().ok()?))
            } else {
                editor(widget).map(Self::Body)
            }
        }

        fn usable(&self) -> bool {
            match self {
                Self::Line(text) => text.is_editable() && text.is_sensitive() && text.is_mapped(),
                Self::Body(view) => view.is_editable() && view.is_sensitive() && view.is_mapped(),
            }
        }

        fn focus(&self) -> bool {
            match self {
                Self::Line(text) => text.is_focus() || text.grab_focus_without_selecting(),
                Self::Body(view) => view.is_focus() || view.grab_focus(),
            }
        }

        fn source(&self) -> glib::GString {
            match self {
                Self::Line(text) => text.text(),
                Self::Body(view) => {
                    let b = view.buffer();
                    let (a, z) = b.bounds();
                    b.text(&a, &z, true)
                }
            }
        }

        fn selection(&self) -> [i32; 2] {
            match self {
                Self::Line(text) => [text.selection_bound(), text.position()],
                Self::Body(view) => {
                    let b = view.buffer();
                    [
                        b.iter_at_mark(&b.selection_bound()).offset(),
                        b.cursor_position(),
                    ]
                }
            }
        }

        fn select(&self, [anchor, cursor]: [i32; 2]) {
            match self {
                Self::Line(text) => text.select_region(anchor, cursor),
                Self::Body(view) => {
                    let b = view.buffer();
                    b.select_range(&b.iter_at_offset(cursor), &b.iter_at_offset(anchor));
                    view.scroll_mark_onscreen(&b.get_insert());
                }
            }
        }

        fn replace(&self, [a, z]: [i32; 2], value: &str) {
            match self {
                Self::Line(text) => {
                    if history::commit(text, [a, z], value) {
                        return;
                    }
                    // Keep PRIMARY on X11 by moving a live selection onto the
                    // inserted text before removing the original characters.
                    let max = text.max_length();
                    let fits = text.buffer().bytes() + value.len() <= u16::MAX as usize
                        && (max == 0
                            || i32::from(text.buffer().length()) + value.chars().count() as i32
                                <= max);
                    if fits && !value.is_empty() && text.selection_bounds().is_some() {
                        let mut end = z;
                        text.insert_text(value, &mut end);
                        text.select_region(z, end);
                        text.delete_text(a, z);
                    } else {
                        text.delete_text(a, z);
                        if !value.is_empty() {
                            let mut at = a;
                            text.insert_text(value, &mut at);
                        }
                    }
                }
                Self::Body(view) => {
                    let b = view.buffer();
                    b.begin_user_action();
                    let mut end = b.iter_at_offset(z);
                    b.insert(&mut end, value);
                    if !value.is_empty() && b.has_selection() {
                        b.select_range(&end, &b.iter_at_offset(z));
                    }
                    b.delete(&mut b.iter_at_offset(a), &mut b.iter_at_offset(z));
                    b.end_user_action();
                }
            }
        }
    }

    impl Write {
        pub(super) fn apply(self) {
            let Some(edit) = self.edit.upgrade() else {
                return;
            };
            let Some(window) = self.widget.root().and_downcast::<Window>() else {
                return;
            };
            let Some(field) = Field::from(&self.widget) else {
                return;
            };
            let before = edit.sent.get();
            let valid = || {
                field.usable()
                    && !edit.marked.get()
                    && !edit.settling.get()
                    && !self.editors.composing(&window)
                    && edit.sent.get() == before
            };
            if !valid() {
                return;
            }
            let source = field.source();
            let Some(change) = Change::read(&self.command, &source, field.selection(), &field)
            else {
                return;
            };
            if !field.focus()
                || !valid()
                || field.source() != source
                || !self
                    .editors
                    .focused(&window)
                    .is_some_and(|f| Rc::ptr_eq(&edit, &f))
            {
                return;
            }
            if let Some(replace) = change.replace {
                self.applying.set(true);
                field.replace(replace.range, replace.value);
                self.applying.set(false);
                let current = field.source();
                let matched = replace.matches(&source, &current);
                if current != source {
                    edit.publish(current.into());
                }
                // Native filters can change the result. Never retry an edit
                // or select offsets computed for a different string.
                if !matched {
                    return;
                }
            }
            field.select(change.selection);
            if let Field::Line(text) = &field {
                history::selection(text, &edit);
            }
            scroll::reveal(&self.widget, false);
        }
    }

    // Offsets outside the text clamp to its end. A UTF-16 offset between
    // a surrogate pair has no GTK character boundary.
    fn offset(source: &str, mut units: u32) -> Option<i32> {
        let mut count = 0;
        for c in source.chars() {
            if units == 0 {
                break;
            }
            units = units.checked_sub(c.len_utf16() as u32)?;
            count += 1;
        }
        Some(count)
    }

    struct Replacement<'a> {
        range: [i32; 2],
        bytes: std::ops::Range<usize>,
        value: &'a str,
    }

    impl Replacement<'_> {
        fn matches(&self, source: &str, actual: &str) -> bool {
            actual
                .strip_prefix(&source[..self.bytes.start])
                .and_then(|s| s.strip_suffix(&source[self.bytes.end..]))
                == Some(self.value)
        }
    }

    struct Change<'a> {
        replace: Option<Replacement<'a>>,
        selection: [i32; 2],
    }

    impl<'a> Change<'a> {
        fn read(
            command: &'a EditorCommand,
            source: &str,
            selection: [i32; 2],
            field: &Field,
        ) -> Option<Self> {
            let range = |[a, z]: [u32; 2]| Some([offset(source, a)?, offset(source, z)?]);
            let mut replace = None;
            let selection = match command {
                EditorCommand::Select => [0, source.chars().count() as i32],
                EditorCommand::Range { offsets, backward } => {
                    let [a, z] = range(*offsets)?;
                    if *backward {
                        [z, a]
                    } else {
                        [a, z]
                    }
                }
                EditorCommand::Replace(edit) => {
                    let TextReplacement {
                        text,
                        range: explicit,
                        selection: mode,
                    } = edit.as_ref();
                    let [anchor, cursor] = selection;
                    let (lo, hi) = (anchor.min(cursor), anchor.max(cursor));
                    let [a, z] = match explicit {
                        Some(pair) => range(*pair)?,
                        None => [lo, hi],
                    };
                    if text.contains('\0') {
                        return None;
                    }
                    let start = source
                        .char_indices()
                        .nth(a as usize)
                        .map_or(source.len(), |(i, _)| i);
                    let end = source
                        .char_indices()
                        .nth(z as usize)
                        .map_or(source.len(), |(i, _)| i);
                    let after = a.checked_add(i32::try_from(text.chars().count()).ok()?)?;
                    let bytes = source.len() - (end - start) + text.len();
                    if bytes > i32::MAX as usize {
                        return None;
                    }
                    if let Field::Line(line) = field {
                        let max = line.max_length();
                        if text.contains(['\r', '\n'])
                            || bytes > u16::MAX as usize
                            || (max > 0
                                && source.chars().count() as i32 - (z - a) + (after - a) > max)
                        {
                            return None;
                        }
                    }
                    if source[start..end] != **text {
                        replace = Some(Replacement {
                            range: [a, z],
                            bytes: start..end,
                            value: text,
                        });
                    }
                    match mode {
                        ReplacementSelection::Select => [a, after],
                        ReplacementSelection::Start => [a, a],
                        ReplacementSelection::End => [after, after],
                        ReplacementSelection::Preserve => {
                            let shift = |v, inside| {
                                if v > z {
                                    v - z + after
                                } else if v > a {
                                    inside
                                } else {
                                    v
                                }
                            };
                            let next = [shift(lo, a), shift(hi, after)];
                            if anchor > cursor {
                                [next[1], next[0]]
                            } else {
                                next
                            }
                        }
                    }
                }
            };
            Some(Self { replace, selection })
        }
    }
}
