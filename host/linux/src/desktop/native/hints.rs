//! Keep the hint below the native caret and outside the document.
use super::*;

glib::wrapper! {
    struct Area(ObjectSubclass<AreaData>)
        @extends TextView, Widget,
        @implements gtk4::Accessible, gtk4::AccessibleText, gtk4::Buildable,
            gtk4::ConstraintTarget, gtk4::Scrollable;
}

#[derive(Default)]
struct AreaData {
    hint: RefCell<Option<Hint>>,
}

struct Hint {
    text: String,
    ink: Option<u32>,
    edit: std::rc::Weak<FieldEdit>,
    layout: Option<(u32, pango::Layout)>,
}

#[glib::object_subclass]
impl ObjectSubclass for AreaData {
    const NAME: &'static str = "ExactDesktopTextArea";
    type Type = Area;
    type ParentType = TextView;
}

impl ObjectImpl for AreaData {}
impl WidgetImpl for AreaData {}
impl TextViewImpl for AreaData {
    fn snapshot_layer(&self, layer: gtk4::TextViewLayer, snapshot: gtk4::Snapshot) {
        if layer != gtk4::TextViewLayer::BelowText {
            return;
        }
        let mut hint = self.hint.borrow_mut();
        let Some(hint) = hint.as_mut() else { return };
        let Some(edit) = hint.edit.upgrade() else {
            return;
        };
        let view = self.obj();
        if edit.marked.get() || edit.settling.get() || view.buffer().char_count() != 0 {
            return;
        }
        let rect = view.visible_rect();
        // GtkTextView reserves one logical pixel for the caret at the line end.
        let width = rect.width() - view.left_margin() - view.right_margin() - 1;
        if width <= 0 || rect.height() <= 0 {
            return;
        }
        let context = view.pango_context();
        let serial = context.serial();
        // The caret can blink without a change to the hint or its font.
        let (version, layout) = hint.layout.get_or_insert_with(|| {
            let layout = view.create_pango_layout(Some(&hint.text));
            layout.set_wrap(pango::WrapMode::WordChar);
            layout.set_ellipsize(pango::EllipsizeMode::End);
            (serial, layout)
        });
        if *version != serial {
            layout.context_changed();
            *version = serial;
        }
        layout.set_width(width.saturating_mul(pango::SCALE));
        layout.set_height(rect.height().saturating_mul(pango::SCALE));
        let colour = if let Some(ink) = hint.ink {
            let [r, g, b, a] = ink.to_be_bytes().map(|v| f32::from(v) / 255.);
            gdk::RGBA::new(r, g, b, a)
        } else {
            let mut colour = view.color();
            colour.set_alpha(colour.alpha() * 0.65);
            colour
        };
        // GTK has already translated the layer to buffer coordinates.
        let origin = view.iter_location(&view.buffer().start_iter());
        snapshot.translate(&graphene::Point::new(
            view.left_margin() as f32,
            origin.y() as f32,
        ));
        snapshot.append_layout(layout, &colour);
    }
}

pub(super) fn new() -> TextView {
    let view = glib::Object::new::<Area>();
    view.set_wrap_mode(gtk4::WrapMode::WordChar);
    view.set_accepts_tab(false);
    view.set_top_margin(6);
    view.set_left_margin(8);
    view.set_right_margin(8);
    view.upcast()
}

pub(super) fn apply(view: &TextView, c: &Control, edit: &Rc<FieldEdit>) {
    let area = view.downcast_ref::<Area>().unwrap();
    let hint = &area.imp().hint;
    let Some(text) = c.meta.placeholder.as_deref().filter(|s| !s.is_empty()) else {
        if hint.take().is_some() {
            view.reset_property(gtk4::AccessibleProperty::Placeholder);
            view.queue_draw();
        }
        return;
    };
    let ink = c
        .meta
        .preferences
        .as_ref()
        .and_then(|p| p.placeholder_colour)
        .map(|v| c.palette.pick(v));
    if let Some(old) = hint.borrow_mut().as_mut().filter(|old| old.text == text) {
        if old.ink != ink {
            old.ink = ink;
            view.queue_draw();
        }
        return;
    }
    hint.replace(Some(Hint {
        text: text.into(),
        ink,
        edit: Rc::downgrade(edit),
        layout: None,
    }));
    view.update_property(&[Property::Placeholder(text)]);
    view.queue_draw();
}
