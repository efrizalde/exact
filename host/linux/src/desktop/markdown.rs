//! Apply source ranges to one native buffer. Edits, selection and undo all
//! operate on the original Markdown, including characters hidden by a tag.
use exact_markdown::{self as md, ParagraphKind, Range};
use gtk4::{glib, pango, prelude::*, TextBuffer, TextTag, TextView};
use std::{cell::Cell, rc::Rc};

pub(super) struct Editor {
    enabled: Rc<Cell<bool>>,
    preview: Option<String>,
    refresh: Rc<dyn Fn()>,
}

impl Editor {
    pub fn new(view: &TextView) -> Self {
        // A paste can move both marks and change the text in a single GTK
        // operation. Wait until its iterators have been released.
        let enabled = Rc::new(Cell::new(false));
        let refresh = {
            let enabled = enabled.clone();
            let weak = view.downgrade();
            let pending = Rc::new(Cell::new(false));
            Rc::new(move || {
                if !enabled.get() || pending.replace(true) {
                    return;
                }
                let (weak, pending, enabled) = (weak.clone(), pending.clone(), enabled.clone());
                glib::idle_add_local_once(move || {
                    if let Some(view) = weak.upgrade() {
                        let b = view.buffer();
                        if enabled.get() {
                            let selection = (view.is_editable() && view.has_focus()).then(|| {
                                b.selection_bounds().map_or_else(
                                    || (b.cursor_position(), b.cursor_position()),
                                    |(a, z)| (a.offset(), z.offset()),
                                )
                            });
                            render(&b, selection);
                        }
                    }
                    pending.set(false);
                });
            })
        };
        let update = refresh.clone();
        view.buffer().connect_changed(move |_| update());
        let update = refresh.clone();
        view.buffer().connect_mark_set(move |b, _, mark| {
            if *mark == b.get_insert() || *mark == b.selection_bound() {
                update();
            }
        });
        let update = refresh.clone();
        view.connect_has_focus_notify(move |_| update());
        Self {
            enabled,
            refresh,
            preview: None,
        }
    }

    pub fn show(&mut self, view: &TextView, markup: bool, source: &str) {
        let buffer = view.buffer();
        let enabled = markup && view.is_editable();
        let changed = self.enabled.replace(enabled) != enabled;
        if markup && !enabled {
            if self.preview.as_deref() != Some(source) {
                preview(&buffer, source);
                self.preview = Some(source.to_owned());
            }
        } else {
            if self.preview.take().is_some()
                || buffer.text(&buffer.start_iter(), &buffer.end_iter(), true) != source
            {
                buffer.set_text(source);
            } else if changed && !enabled {
                buffer.remove_all_tags(&buffer.start_iter(), &buffer.end_iter());
            }
            if changed && enabled {
                (self.refresh)();
            }
        }
    }
}

fn preview(buffer: &TextBuffer, source: &str) {
    // A reader exposes the same character offsets to the screen reader and
    // GTK. Invisible syntax would give the two APIs different lengths.
    let pieces = md::pieces(source);
    buffer.set_text(&md::spoken(&pieces));
    let tags = buffer.tag_table();
    let mut start = buffer.start_iter();
    for p in pieces {
        let mut end = start;
        end.forward_chars(p.text.chars().count() as i32);
        let name = format!(
            "preview-{}-{}-{}-{}-{}-{:?}",
            p.weight, p.scale, p.italic, p.mono, p.strike, p.role
        );
        let tag = tags.lookup(&name).unwrap_or_else(|| {
            let mut t = TextTag::builder()
                .name(name)
                .scale(p.scale as f64)
                .strikethrough(p.strike);
            if p.weight != 0 {
                t = t.weight(p.weight as i32);
            }
            if p.mono {
                t = t.family("monospace");
            }
            if p.italic {
                t = t.style(pango::Style::Italic);
            }
            match p.role {
                md::Role::Link => t = t.underline(pango::Underline::Single),
                md::Role::Marker | md::Role::Quote => t = t.foreground("#777777"),
                _ => {}
            }
            let tag = t.build();
            tags.add(&tag);
            tag
        });
        buffer.apply_tag(&tag, &start, &end);
        start = end;
    }
}

fn render(buffer: &TextBuffer, selection: Option<(i32, i32)>) {
    let (start, end) = buffer.bounds();
    let source = buffer.text(&start, &end, true);
    buffer.remove_all_tags(&start, &end);
    // GTK counts scalars, the shared parser counts UTF-16 code units.
    let mut offsets = Vec::with_capacity(source.len() + 1);
    offsets.push(0);
    for c in source.chars() {
        offsets.push(offsets.last().unwrap() + c.len_utf16() as u32);
    }
    let reveal = selection.map(|(a, b)| Range {
        start: offsets[a as usize],
        end: offsets[b as usize],
    });
    let styled = md::style(&source, reveal);
    let at = |i| buffer.iter_at_offset(offsets.partition_point(|&v| v < i) as i32);
    let tags = buffer.tag_table();
    let apply =
        |range: Range, name: &str, make: &dyn Fn(gtk4::builders::TextTagBuilder) -> TextTag| {
            let tag = tags.lookup(name).unwrap_or_else(|| {
                let tag = make(TextTag::builder().name(name));
                tags.add(&tag);
                tag
            });
            buffer.apply_tag(&tag, &at(range.start), &at(range.end));
        };
    let code = |tag: gtk4::builders::TextTagBuilder| tag.family("monospace").build();
    for p in styled.paragraphs {
        match p.kind {
            ParagraphKind::Heading(level) => {
                let scale = [1.65, 1.42, 1.25, 1.16, 1.1, 1.0][level as usize - 1];
                apply(p.range, &format!("h{level}"), &|tag| {
                    tag.weight(700).scale(scale).pixels_above_lines(6).build()
                });
            }
            ParagraphKind::Code(_) | ParagraphKind::Table => apply(p.range, "code", &code),
            ParagraphKind::Task(true) => {
                apply(p.range, "done", &|tag| tag.strikethrough(true).build())
            }
            _ => {}
        }
        if p.quote > 0 {
            apply(p.range, "quote", &|tag| {
                tag.left_margin(24).style(pango::Style::Italic).build()
            });
        }
    }
    for s in styled.spans {
        if s.style & md::BOLD != 0 {
            apply(s.range, "bold", &|tag| tag.weight(700).build());
        }
        if s.style & md::ITALIC != 0 {
            apply(s.range, "italic", &|tag| {
                tag.style(pango::Style::Italic).build()
            });
        }
        if s.style & md::CODE != 0 {
            apply(s.range, "code", &code);
        }
        if s.style & md::STRIKE != 0 {
            apply(s.range, "done", &|tag| tag.strikethrough(true).build());
        }
        if s.style & (md::LINK | md::IMAGE) != 0 {
            apply(s.range, "link", &|tag| {
                tag.underline(pango::Underline::Single).build()
            });
        }
        if s.style & md::MARKER != 0 {
            apply(s.range, "marker", &|tag| tag.foreground("#777777").build());
        }
    }
    for range in styled.hidden {
        // GTK drops invisible text from clipboard and accessibility reads.
        // Collapse the glyphs while retaining source offsets and copy semantics.
        apply(range, "hidden", &|tag| {
            tag.scale(0.001)
                .foreground_rgba(&gtk4::gdk::RGBA::TRANSPARENT)
                .build()
        });
    }
}

#[test]
#[ignore = "requires a GTK display"]
fn seeded_markdown_reveals_the_selected_paragraph_without_changing_the_source() {
    gtk4::init().unwrap();
    let buffer = TextBuffer::default();
    let source = "# 🌎 Trip\n**Train** and `ferry`";
    buffer.set_text(source);
    let visible = || {
        source
            .chars()
            .enumerate()
            .filter_map(|(i, c)| {
                (!buffer
                    .iter_at_offset(i as i32)
                    .tags()
                    .iter()
                    .any(|t| t.scale() < 0.01))
                .then_some(c)
            })
            .collect::<String>()
    };
    render(&buffer, None);
    assert_eq!(visible(), "🌎 Trip\nTrain and ferry");
    // At the line break a one-unit shift would reveal the next paragraph.
    render(&buffer, Some((8, 8)));
    assert_eq!(visible(), "# 🌎 Trip\nTrain and ferry");
    let train = buffer.iter_at_offset(12);
    assert!(train.tags().iter().any(|tag| tag.weight() >= 700));
    buffer.place_cursor(&train);
    render(&buffer, Some((12, 12)));
    assert_eq!(visible(), "🌎 Trip\n**Train** and `ferry`");
    assert_eq!(buffer.cursor_position(), 12);
    assert_eq!(
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), true),
        source
    );
    assert!(!buffer.can_undo());
    assert_eq!(
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
        source
    );
    let list = "# 🌎 Trip\n- [ ] **Train** and `ferry`";
    preview(&buffer, list);
    assert_eq!(
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false),
        md::spoken(&md::pieces(list))
    );
    assert!(buffer
        .start_iter()
        .tags()
        .iter()
        .any(|tag| tag.weight() >= 700));
}
