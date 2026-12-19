//! Project the scene into GTK widgets. Each activation belongs to one shown target.
pub(super) mod aim;
use super::*;
use exact_scene::{state, Role};
use gtk4::{
    accessible::State, AccessibleRole as Ar, AccessibleTristate as Tri, InputHints, InputPurpose,
    ProgressBar, ScrolledWindow, Spinner, StateFlags as Flags, TextView,
};
use std::cell::LazyCell;
use std::fmt::Write;

#[cfg(feature = "glass-trial")]
mod glass;

pub(super) struct DialogSlot {
    root: gtk4::Overlay,
    widgets: std::cell::OnceCell<DialogWidgets>,
}

pub(super) struct DialogWidgets {
    pub card: gtk4::Frame,
    pub content: gtk4::Overlay,
    popup: Fixed,
}

impl DialogSlot {
    pub(super) fn new(root: &gtk4::Overlay) -> Self {
        Self {
            root: root.clone(),
            widgets: Default::default(),
        }
    }

    pub(super) fn is_open(&self) -> bool {
        self.widgets.get().is_some_and(|d| d.card.get_visible())
    }

    pub(super) fn popup(&self) -> &Fixed {
        &self.widgets.get().expect("modal frame").popup
    }

    pub(super) fn display(&self, page: &ScrolledWindow, visible: bool) -> Option<&DialogWidgets> {
        let dialog = if visible {
            self.widgets.get_or_init(|| {
                let popup = Fixed::new();
                let content = dialog_content(&popup);
                let card = gtk4::Frame::builder()
                    .accessible_role(Ar::Dialog)
                    .child(&content)
                    .visible(false)
                    .halign(gtk4::Align::Center)
                    .valign(gtk4::Align::Center)
                    .build();
                card.add_css_class("background");
                self.root.add_overlay(&card);
                // Menus and notices can already be above the page.
                card.insert_after(&self.root, Some(page));
                DialogWidgets {
                    card,
                    content,
                    popup,
                }
            })
        } else {
            self.widgets.get()?
        };
        // A hidden parent must not prevent dismissal.
        if dialog.card.get_visible() != visible {
            dialog.card.set_visible(visible);
            page.set_sensitive(!visible);
            page.update_state(&[State::Hidden(visible)]);
        }
        visible.then_some(dialog)
    }
}

// GtkFixed measures wrapped labels at their minimum width. The worker
// already sized the dialog using the line breaks at the displayed width.
pub(super) fn dialog_content(popup: &Fixed) -> gtk4::Overlay {
    let content = gtk4::Overlay::new();
    content.add_overlay(popup);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content
}

pub(super) fn wheel_step(
    shift: i32,
    mut events: impl Iterator<Item = (gdk::ScrollUnit, bool)>,
) -> bool {
    // A shifted document still needs its rows from the worker.
    shift == 0 && events.any(|(unit, stop)| unit == gdk::ScrollUnit::Wheel && !stop)
}

// An input arriving just after paint can miss the next refresh.
// Advance only the pending clock source. GTK still runs layout and paint.
pub(super) fn draw_input(widget: &Widget) {
    use glib::translate::{from_glib_none, ToGlibPtr};
    let context = glib::MainContext::default();
    let Some(clock) = widget.frame_clock().filter(|_| context.is_owner()) else {
        return;
    };
    // SAFETY: GTK owns the clock and its sources on this thread. Keep the
    // clock live and take a source reference before returning to the loop.
    let source: Option<glib::Source> = unsafe {
        from_glib_none(glib::ffi::g_main_context_find_source_by_user_data(
            context.to_glib_none().0,
            clock.as_ptr().cast(),
        ))
    };
    if let Some(source) = source {
        let now = glib::monotonic_time();
        advance_frame(&source, now, clock.refresh_info(now).0);
    }
}

fn advance_frame(source: &glib::Source, now: i64, interval: i64) {
    let remaining = source.ready_time().saturating_sub(now);
    // After an idle paint GTK can add a 60 Hz period on a faster display.
    let limit = interval.saturating_add(interval.max(16_667));
    if interval <= 0 || !(1..=limit).contains(&remaining) {
        return;
    }
    // Source names are implementation details. Leave unknown schedulers alone.
    let expected = match source.name().as_deref() {
        Some("[gtk] gdk_frame_clock_flush_idle") => glib::ffi::G_PRIORITY_DEFAULT + 1,
        Some("[gtk] gdk_frame_clock_paint_idle") => gdk::PRIORITY_REDRAW as i32,
        _ => return,
    };
    if source.priority() == expected {
        use glib::translate::ToGlibPtr;
        // SAFETY: the reference keeps the source alive. Zero makes it ready
        // for normal dispatch without calling GTK reentrantly.
        unsafe { glib::ffi::g_source_set_ready_time(source.to_glib_none().0, 0) };
    }
}

glib::wrapper! {
    struct Pressable(ObjectSubclass<PressableData>)
        @extends Button, Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget, gtk4::Actionable;
}

#[derive(Default)]
struct PressableData {
    click: std::cell::OnceCell<Box<dyn Fn(&Button)>>,
    fill: Cell<u32>,
    caption: RefCell<Option<(String, pango::AttrList, Option<text::Run>)>>,
}

#[glib::object_subclass]
impl ObjectSubclass for PressableData {
    const NAME: &'static str = "ExactDesktopPressable";
    type Type = Pressable;
    type ParentType = Button;

    // The app draws the face. Keep native hover rules off this class.
    fn class_init(class: &mut Self::Class) {
        class.set_css_name("exact-pressable");
    }
}

impl ObjectImpl for PressableData {}
impl ButtonImpl for PressableData {
    fn clicked(&self) {
        self.parent_clicked();
        if let Some(click) = self.click.get() {
            click(self.obj().upcast_ref());
        }
    }
}
impl WidgetImpl for PressableData {
    #[allow(deprecated)]
    fn snapshot(&self, snapshot: &gtk4::Snapshot) {
        let w = self.obj();
        let rgba = self.fill.get();
        if rgba & 255 != 0 {
            let [r, g, b, a] = rgba.to_be_bytes().map(|v| f32::from(v) / 255.);
            snapshot.append_color(
                &gdk::RGBA::new(r, g, b, a),
                &graphene::Rect::new(0., 0., w.width() as f32, w.height() as f32),
            );
        }
        self.parent_snapshot(snapshot);
        // Rows can leave the list before GTK draws them. Shape text only here.
        let caption = self.caption.borrow();
        let Some((text, attrs, _)) = caption.as_ref() else {
            return;
        };
        let layout = w.create_pango_layout(Some(text));
        layout.set_attributes(Some(attrs));
        layout.set_ellipsize(pango::EllipsizeMode::End);
        layout.set_width(w.width().saturating_mul(pango::SCALE));
        let (_, logical) = layout.pixel_extents();
        // A right-to-left line already has an offset inside its layout.
        let x = (w.width() - logical.width()).div_euclid(2) - logical.x();
        let y = (w.height() - logical.height()).div_euclid(2) - logical.y();
        snapshot.save();
        snapshot.translate(&graphene::Point::new(x as f32, y as f32));
        snapshot.append_layout(&layout, &w.style_context().color());
        snapshot.restore();
    }
}

impl Pressable {
    fn update_caption(&self, c: &Control) -> bool {
        let caption = &self.imp().caption;
        // Keep a label when its words add to the accessible name.
        if c.symbol.is_some()
            || c.graphic.is_some()
            || c.photo.is_some()
            || c.title.is_empty()
            || c.title.contains(['\n', '\r', '\u{2028}', '\u{2029}'])
            || (!c.name.is_empty()
                && c.name != c.title
                && c.name
                    .split_ascii_whitespace()
                    .ne(c.title.split_ascii_whitespace()))
        {
            if caption.take().is_some() {
                self.queue_draw();
            }
            return false;
        }
        if self.child().is_some() {
            self.set_child(None::<&Widget>);
        }
        let run = c.runs.first().filter(|_| c.runs.len() == 1).copied();
        let attrs = std::cell::OnceCell::new();
        if !caption.borrow().as_ref().is_some_and(|(title, list, old)| {
            *title == c.title
                && (run.is_some() && run == *old || list == attrs.get_or_init(|| text::attrs(c)))
        }) {
            let attrs = attrs.into_inner().unwrap_or_else(|| text::attrs(c));
            caption.replace(Some((c.title.clone(), attrs, run)));
            self.queue_draw();
        }
        true
    }

    // A solid face needs only a paint invalidation. Keep shaped faces in CSS.
    fn update_face(&self, c: &Control) -> bool {
        let fill = c.background.filter(|p| {
            c.material.is_none()
                && c.sticky.is_none()
                && [p.top, p.right, p.bottom, p.left] == [0.; 4]
                && [
                    (p.top_left_x, p.top_left_y),
                    (p.top_right_x, p.top_right_y),
                    (p.bottom_left_x, p.bottom_left_y),
                    (p.bottom_right_x, p.bottom_right_y),
                ] == [(0., 0.); 4]
        });
        let rgba = fill.map_or(0, |p| p.background_light);
        if self.imp().fill.replace(rgba) != rgba {
            self.queue_draw();
        }
        fill.is_some()
    }
}

#[derive(Default)]
pub(super) struct Background(Option<(gtk4::CssProvider, String)>);

impl Background {
    // Keep the provider local to the widget and its session.
    #[allow(deprecated)]
    pub fn apply(&mut self, w: &impl IsA<Widget>, properties: String) {
        if properties.is_empty() && self.0.is_none() {
            return;
        }
        let (css, old) = self.0.get_or_insert_with(|| {
            let css = gtk4::CssProvider::new();
            w.style_context()
                .add_provider(&css, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
            (css, String::new())
        });
        if properties != *old {
            css.load_from_string(&format!("* {{{properties}}}"));
            // Clearing the last declaration can leave a cached background
            // in the next child snapshot, even after the style is empty.
            if properties.is_empty() {
                w.queue_draw();
            }
            *old = properties;
        }
    }
}

#[cfg(test)]
#[path = "../../tests/desktop/native.rs"]
mod tests;

fn push_fill(css: &mut String, kind: Kind, rgba: u32) {
    write!(css, "background: #{rgba:08x};").unwrap();
    if kind == Kind::Pressable {
        // The scene owns the fill, including any intermediate colors.
        css.push_str(" transition: none;");
    }
}

// Insets keep GTK from adding border widths to the engine's allocation.
fn push_insets(css: &mut String, p: &exact_scene::Paint) {
    let start = css.len();
    for (x, y, colour) in [
        (0., p.top, p.top_light),
        (-p.right, 0., p.right_light),
        (0., -p.bottom, p.bottom_light),
        (p.left, 0., p.left_light),
    ] {
        if (x != 0. || y != 0.) && colour & 255 != 0 {
            let prefix = if css.len() == start {
                "box-shadow: "
            } else {
                ", "
            };
            write!(css, "{prefix}inset {x}px {y}px 0 #{colour:08x}").unwrap();
        }
    }
    if css.len() != start {
        css.push(';');
    }
}

pub(super) struct Native {
    #[cfg(feature = "providers")]
    pub child: Option<views::Mount>,
    pub widget: Widget,
    #[cfg(feature = "commands")]
    pub select: Option<forms::Select>,
    #[cfg(feature = "commands")]
    picker: Option<forms::picker::Field>,
    #[cfg(feature = "commands")]
    markdown: Option<markdown::Editor>,
    #[cfg(feature = "reader-trial")]
    reader: Option<reader::Mount>,
    #[cfg(feature = "showcase")]
    pub(super) region: Option<Box<regions::Mount>>,
    pub parent: Option<Target>,
    content: Option<Fixed>,
    pub scroll: Option<scroll::Scroll>,
    background: Background,
    drawing: raster::Drawing,
    pub pose: Option<Rc<Cell<photo::Pose>>>,
    pub menu: Option<Box<layers::Command>>,
    #[cfg(all(feature = "commands", feature = "origin"))]
    pub link: Option<std::sync::Arc<origin::links::Link>>,
    handle: Option<Box<height::Mount>>,
    dataset: Option<String>,
    kind: Kind,
    role: Role,
    pressed_state: bool,
    expanded_state: bool,
    applying: LazyCell<Rc<Cell<bool>>>,
    edit: Option<Rc<FieldEdit>>,
    tint: Option<gtk4::CssProvider>,
}

fn label(halign: gtk4::Align) -> Label {
    Label::builder()
        .halign(halign)
        .ellipsize(pango::EllipsizeMode::End)
        .build()
}

fn captioned_symbol(button: &Button, c: &Control) {
    let row = button
        .child()
        .and_downcast::<gtk4::Box>()
        .filter(|row| {
            row.first_child()
                .is_some_and(|w| w.is::<gtk4::Image>() == c.symbol.is_some())
        })
        .unwrap_or_else(|| {
            let row = gtk4::Box::new(gtk4::Orientation::Horizontal, 4);
            let icon: Widget = if c.symbol.is_some() {
                gtk4::Image::new().upcast()
            } else {
                DrawingArea::new().upcast()
            };
            icon.set_accessible_role(gtk4::AccessibleRole::Presentation);
            icon.set_halign(gtk4::Align::Center);
            icon.set_valign(gtk4::Align::Center);
            row.append(&icon);
            let text = label(gtk4::Align::Center);
            row.append(&text);
            row.set_can_target(false);
            row.set_halign(gtk4::Align::Center);
            button.set_child(Some(&row));
            row
        });
    let tab = c.role == Role::Tab;
    row.set_orientation(if tab {
        gtk4::Orientation::Vertical
    } else {
        gtk4::Orientation::Horizontal
    });
    row.set_spacing(if tab { 0 } else { 4 });
    let icon = row.first_child().unwrap();
    if let Some(name) = c.symbol {
        icon.downcast_ref::<gtk4::Image>()
            .unwrap()
            .set_icon_name(Some(name));
    } else if let Some(graphic) = &c.graphic {
        graphic.apply(&icon, c.palette.dark);
    }
    icon.set_size_request(16, 16);
    let text = row.last_child().and_downcast::<Label>().unwrap();
    text.set_text(&c.title);
    text::apply(&text, c);
}

// A semantic container must leave its empty space available to controls
// underneath it. Disabling targeting on the whole widget also blocks children.
glib::wrapper! {
    struct Group(ObjectSubclass<GroupData>)
        @extends Fixed, Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

#[derive(Default)]
struct GroupData {
    #[cfg(feature = "glass-trial")]
    surface: Cell<glass::Surface>,
    passive: Cell<bool>,
    single: Cell<bool>,
}

#[glib::object_subclass]
impl ObjectSubclass for GroupData {
    const NAME: &'static str = "ExactDesktopGroup";
    type Type = Group;
    type ParentType = Fixed;
}

impl ObjectImpl for GroupData {}
impl FixedImpl for GroupData {}
impl WidgetImpl for GroupData {
    #[cfg(feature = "glass-trial")]
    fn snapshot(&self, frame: &gtk4::Snapshot) {
        if glass::snapshot(&self.obj(), frame).is_none() {
            self.parent_snapshot(frame);
        }
    }

    fn contains(&self, x: f64, y: f64) -> bool {
        !self.passive.get() && self.parent_contains(x, y)
    }
}

pub(super) fn structure(role: Role) -> Option<Ar> {
    Some(match role {
        Role::Alert => Ar::Alert,
        Role::Alertdialog => Ar::AlertDialog,
        Role::Application => Ar::Application,
        Role::Article => Ar::Article,
        Role::Banner => Ar::Banner,
        Role::Blockquote => Ar::BlockQuote,
        Role::Caption => Ar::Caption,
        Role::Cell => Ar::Cell,
        Role::Columnheader => Ar::ColumnHeader,
        Role::Comment => Ar::Comment,
        Role::Dialog => Ar::Dialog,
        Role::Document => Ar::Document,
        Role::Feed => Ar::Feed,
        Role::Form => Ar::Form,
        Role::Grid => Ar::Grid,
        Role::Gridcell => Ar::GridCell,
        Role::Group => Ar::Group,
        Role::Heading => Ar::Heading,
        Role::List => Ar::List,
        Role::Listbox => Ar::ListBox,
        Role::Listitem => Ar::ListItem,
        Role::Log => Ar::Log,
        Role::Main => Ar::Main,
        Role::Marquee => Ar::Marquee,
        Role::Math => Ar::Math,
        Role::Menu => Ar::Menu,
        Role::Menubar => Ar::MenuBar,
        Role::Navigation => Ar::Navigation,
        Role::Note => Ar::Note,
        Role::Option => Ar::Option,
        Role::Paragraph => Ar::Paragraph,
        Role::Radiogroup => Ar::RadioGroup,
        Role::Row => Ar::Row,
        Role::Rowgroup => Ar::RowGroup,
        Role::Rowheader => Ar::RowHeader,
        Role::Search => Ar::Search,
        Role::Separator => Ar::Separator,
        Role::Status => Ar::Status,
        Role::Table => Ar::Table,
        Role::Tablist => Ar::TabList,
        Role::Tabpanel => Ar::TabPanel,
        Role::Time => Ar::Time,
        Role::Timer => Ar::Timer,
        Role::Toolbar => Ar::Toolbar,
        Role::Tooltip => Ar::Tooltip,
        Role::Tree => Ar::Tree,
        Role::Treegrid => Ar::TreeGrid,
        Role::Treeitem => Ar::TreeItem,
        Role::Complementary
        | Role::Code
        | Role::Contentinfo
        | Role::Region
        | Role::Searchbox
        | Role::Meter => Ar::Group,
        _ => return None,
    })
}

fn standalone_image(c: &Control) -> bool {
    (c.graphic.is_some() || c.photo.is_some()) && !matches!(c.kind, Kind::Pressable | Kind::Button)
}

fn gesture_data(c: &Control) -> Option<&String> {
    c.meta.dataset.as_ref().filter(|_| c.meta.has_gesture)
}

fn role(c: &Control) -> Option<Ar> {
    #[cfg(feature = "canvas-trial")]
    if c.kind == Kind::Canvas {
        return Some(Ar::Group);
    }
    if standalone_image(c) {
        return Some(Ar::Img);
    }
    Some(match c.role {
        Role::Tab => Ar::Tab,
        Role::Menuitem => Ar::MenuItem,
        Role::Menuitemcheckbox => Ar::MenuItemCheckbox,
        Role::Menuitemradio => Ar::MenuItemRadio,
        Role::Radio => Ar::Radio,
        Role::Link => Ar::Link,
        Role::Searchbox if c.kind == Kind::Field && !c.multiline => Ar::SearchBox,
        Role::Meter if c.kind == Kind::Progress && c.state & state::VALUED != 0 => Ar::Meter,
        Role::Treeitem | Role::Option => return structure(c.role),
        role if matches!(c.kind, Kind::Box | Kind::Text | Kind::Scroll) => return structure(role),
        _ => return None,
    })
}

fn selection_keys(button: &Button) {
    let keys = gtk4::EventControllerKey::new();
    keys.connect_key_pressed(|keys, key, _, mods| {
        let forward = match key {
            gdk::Key::Left | gdk::Key::Up => false,
            gdk::Key::Right | gdk::Key::Down => true,
            _ => return glib::Propagation::Proceed,
        };
        if mods.intersects(gtk4::accelerator_get_default_mod_mask()) {
            return glib::Propagation::Proceed;
        }
        let current = keys.widget().unwrap();
        let parent = current.parent().unwrap();
        let mut next = current.clone();
        loop {
            let sibling = if forward {
                next.next_sibling().or_else(|| parent.first_child())
            } else {
                next.prev_sibling().or_else(|| parent.last_child())
            };
            let Some(widget) = sibling else { break };
            if widget == current {
                break;
            }
            if widget.accessible_role() == current.accessible_role() && widget.is_sensitive() {
                if let Some(button) = widget.downcast_ref::<Button>() {
                    button.grab_focus();
                    button.emit_clicked();
                    return glib::Propagation::Stop;
                }
            }
            next = widget;
        }
        glib::Propagation::Proceed
    });
    button.add_controller(keys);
}

fn field_state(field: &impl IsA<gtk4::Accessible>, c: &Control) -> bool {
    use gtk4::AccessibleInvalidState as Invalid;
    let prefs = c.meta.preferences.as_deref();
    let read_only = prefs.is_some_and(|p| p.read_only);
    let invalid = match prefs.and_then(|p| p.invalid.as_deref()) {
        None | Some("false" | "") => Invalid::False,
        Some("grammar") => Invalid::Grammar,
        Some("spelling") => Invalid::Spelling,
        Some(_) => Invalid::True,
    };
    field.update_state(&[State::Invalid(invalid)]);
    field.update_property(&[Property::ReadOnly(read_only)]);
    !read_only
}

fn field_hints(meta: &exact_core_engine::TerminalNodeMeta) -> (InputPurpose, InputHints) {
    let p = meta.preferences.as_deref();
    let mode = p.and_then(|p| p.input_mode.as_deref());
    let purpose = if meta.secure {
        InputPurpose::Password
    } else {
        match mode {
            Some("email") => InputPurpose::Email,
            Some("url") => InputPurpose::Url,
            Some("numeric") => InputPurpose::Digits,
            Some("decimal") => InputPurpose::Number,
            Some("tel") => InputPurpose::Phone,
            _ => InputPurpose::FreeForm,
        }
    };
    let mut hints = match p.and_then(|p| p.capitalization.as_deref()) {
        Some("characters") => InputHints::UPPERCASE_CHARS,
        Some("words") => InputHints::UPPERCASE_WORDS,
        Some("sentences" | "on") => InputHints::UPPERCASE_SENTENCES,
        _ => InputHints::empty(),
    };
    if meta.secure || p.and_then(|p| p.completion.as_deref()) == Some("off") {
        hints = InputHints::PRIVATE | InputHints::NO_SPELLCHECK;
    } else if let Some(p) = p {
        let correct = p.autocorrect.as_deref();
        if p.text_replacement != Some(false)
            && correct != Some("off")
            && (p.completion.is_some() || correct == Some("on"))
        {
            hints |= InputHints::WORD_COMPLETION;
        }
        match p.spellcheck {
            Some(true) => hints |= InputHints::SPELLCHECK,
            Some(false) => hints |= InputHints::NO_SPELLCHECK,
            None => {}
        }
    }
    (purpose, hints)
}

// Input methods can use the surface's unmap notification to dismiss their
// popups. Keep the editor realized until those handlers have returned.
pub(super) async fn destroy(window: &Window) {
    if let Some(surface) = window.surface() {
        let (send, unmapped) = futures_channel::oneshot::channel();
        let send = Cell::new(Some(send));
        let handler = surface.connect_mapped_notify(move |surface| {
            if !surface.is_mapped() {
                if let Some(send) = send.take() {
                    let _ = send.send(());
                }
            }
        });
        // Closing before the first map can cancel both notifications.
        let limit = if surface.is_mapped() { 250 } else { 0 };
        window.set_visible(false);
        let timeout = glib::timeout_future(std::time::Duration::from_millis(limit));
        let _ = select(unmapped, timeout).await;
        surface.disconnect(handler);
    }
    window.destroy();
}

pub(super) fn editor(w: &Widget) -> Option<TextView> {
    w.downcast_ref::<ScrolledWindow>()?.child()?.downcast().ok()
}

// Rebuilding a full list from zero moves the retained widgets at each growth.
// Covered descendants need no native entry, and the next screen may be smaller.
pub(super) fn refill(map: &mut HashMap<Target, Native>, count: usize) -> HashMap<Target, Native> {
    let next = HashMap::with_capacity(map.len().min(count));
    std::mem::replace(map, next)
}

pub(super) type Siblings = HashMap<Fixed, (Widget, Vec<Widget>)>;

// A lone bare button has no projected descendants to retire. If a later
// sibling arrives this frame, the button still heads the physical children.
pub(super) fn record(order: &mut Siblings, parent: &Fixed, child: &Widget) {
    if let Some(group) = parent.downcast_ref::<Group>() {
        let only = &group.imp().single;
        if only.take() {
            order.insert(parent.clone(), (parent.first_child().unwrap(), Vec::new()));
        } else if child.is::<Pressable>()
            && child.next_sibling().is_none()
            && parent.first_child().as_ref() == Some(child)
        {
            only.set(true);
            return;
        }
    }
    if let Some((_, rest)) = order.get_mut(parent) {
        rest.push(child.clone());
    } else {
        order.insert(parent.clone(), (child.clone(), Vec::new()));
    }
}

pub(super) fn restack<'a>(
    siblings: Siblings,
    retired: impl IntoIterator<Item = &'a Widget, IntoIter: Clone>,
    root: &gtk4::Overlay,
    editors: &Editors,
) {
    // GTK picks the next pointer target at unmap. A button can leave before
    // its row, so find the surviving container while the tree is intact.
    let retired = retired.into_iter();
    let mut pending = HashMap::new();
    for gone in retired.clone() {
        let flags = gone.state_flags() & (Flags::PRELIGHT | Flags::ACTIVE);
        if flags.is_empty() {
            continue;
        }
        if let Some(parent) = std::iter::successors(gone.parent(), WidgetExt::parent)
            .filter_map(|w| w.downcast::<Fixed>().ok())
            .find(|parent| siblings.contains_key(parent))
        {
            *pending.entry(parent).or_insert(Flags::empty()) |= flags;
        }
    }
    for (parent, flags) in pending {
        if flags == Flags::PRELIGHT {
            let layout = parent.layout_manager().unwrap();
            layout.allocate(&parent, parent.width(), parent.height(), parent.baseline());
        }
    }
    for gone in retired {
        editors.fields.borrow_mut().remove(gone);
        let parent = gone.parent();
        if parent.as_ref() == Some(root.upcast_ref()) {
            root.remove_overlay(gone);
        } else if let Some(parent) = parent.and_downcast::<Fixed>() {
            parent.remove(gone);
        }
    }
    // A departing sibling can make every following child look out of order.
    for (container, (first, children)) in siblings {
        let mut previous = None;
        for child in std::iter::once(&first).chain(&children) {
            if child.prev_sibling().as_ref() != previous {
                child.insert_after(&container, previous);
            }
            previous = Some(child);
        }
    }
}

mod content;
mod hints;
use content::replace_entry;
pub(super) use content::replace_text;
#[cfg(feature = "commands")]
pub(super) mod history;

struct FieldEdit {
    target: Target,
    serial: Rc<Cell<u64>>,
    input: Sender<Action>,
    focus_serial: Cell<u64>,
    advance: Cell<bool>,
    sent: Cell<u64>,
    marked: Cell<bool>,
    settling: Cell<bool>,
    deferred: Cell<bool>,
    #[cfg(feature = "commands")]
    selection: Cell<u64>,
}

impl FieldEdit {
    fn new(target: Target, serial: Rc<Cell<u64>>, input: Sender<Action>) -> Rc<Self> {
        Rc::new(Self {
            target,
            serial,
            input,
            focus_serial: Cell::default(),
            advance: Cell::default(),
            sent: Cell::default(),
            marked: Cell::default(),
            settling: Cell::default(),
            deferred: Cell::default(),
            #[cfg(feature = "commands")]
            selection: Cell::default(),
        })
    }

    fn observe(
        self: &Rc<Self>,
        input: Sender<Action>,
        field: &Widget,
        applying: Rc<Cell<bool>>,
    ) -> impl Fn(&str) + 'static {
        let area = field.downcast_ref::<TextView>().map(|v| v.downgrade());
        let preedit = scroll::watch_caret(field, applying);
        let weak = Rc::downgrade(self);
        move |text| {
            let Some(edit) = weak.upgrade() else { return };
            preedit(!text.is_empty());
            #[cfg(feature = "commands")]
            history::invalidate(&edit);
            let active = !text.is_empty();
            if edit.marked.replace(active) == active {
                return;
            }
            if active {
                if let Some(view) = area.as_ref().and_then(|v| v.upgrade()) {
                    view.queue_draw();
                }
                return;
            }
            if edit.settling.replace(true) {
                return;
            }
            // GTK can clear the preedit before delivering the committed text.
            // Let that edit enter the queue first. Never replay a saved string.
            let area = area.clone();
            let weak = weak.clone();
            let input = input.clone();
            glib::idle_add_local_once(move || {
                let Some(edit) = weak.upgrade() else { return };
                edit.settling.set(false);
                if let Some(view) = area.and_then(|v| v.upgrade()) {
                    view.queue_draw();
                }
                if !edit.marked.get() && edit.deferred.take() {
                    let _ = input.send(Action::RefreshField(edit.target));
                }
            });
        }
    }

    fn changed(self: &Rc<Self>, applying: Rc<Cell<bool>>) -> impl Fn(String) + 'static {
        let weak = Rc::downgrade(self);
        move |text| {
            if !applying.get() {
                if let Some(edit) = weak.upgrade() {
                    edit.publish(text);
                }
            }
        }
    }

    fn publish(&self, text: String) {
        let n = self.serial.get() + 1;
        self.serial.set(n);
        self.sent.set(n);
        self.deferred.set(false);
        let _ = self.input.send(Action::Edit(self.target, n, text));
    }

    fn ready(&self, ack: u64, differs: impl FnOnce() -> bool) -> bool {
        if self.sent.get() > ack {
            return false;
        }
        if self.marked.get() || self.settling.get() {
            self.deferred.set(differs());
            return false;
        }
        true
    }
}

// A compositor can replace its keyboard without changing the focused
// editor. Only changes to the window's logical focus end an edit.
#[derive(Default)]
pub(super) struct Editors {
    fields: RefCell<HashMap<Widget, std::rc::Weak<FieldEdit>>>,
    active: Cell<Option<(Target, u64)>>,
    serial: Cell<u64>,
}

impl Editors {
    pub fn register(&self, native: &Native) {
        if let Some(edit) = &native.edit {
            #[cfg(feature = "commands")]
            history::watch(native, edit);
            self.fields
                .borrow_mut()
                .insert(native.widget.clone(), Rc::downgrade(edit));
        }
    }

    fn focused(&self, window: &Window) -> Option<Rc<FieldEdit>> {
        let mut widget = gtk4::prelude::GtkWindowExt::focus(window)?;
        let fields = self.fields.borrow();
        loop {
            if let Some(field) = fields.get(&widget) {
                return field.upgrade();
            }
            widget = widget.parent()?;
        }
    }

    pub fn composing(&self, window: &Window) -> bool {
        self.focused(window)
            .is_some_and(|edit| edit.marked.get() || edit.settling.get())
    }

    pub fn watch(window: &Window, input: Sender<Action>) -> Rc<Self> {
        let editors = Rc::new(Self::default());
        // The first Tab after a click can move focus on press and show
        // the keyboard indicator only on release.
        let weak = Rc::downgrade(&editors);
        let changed = move |window: &Window| {
            let Some(editors) = weak.upgrade() else {
                return;
            };
            let focused = editors.focused(window);
            let next = focused.as_ref().map(|edit| edit.target);
            if next.is_none() && window.gets_focus_visible() {
                scroll::reveal_keyboard_focus(window);
            }
            if editors.active.get().map(|(t, _)| t) == next {
                return;
            }
            if let Some((target, n)) = editors.active.take() {
                let _ = input.send(Action::Editor(target, n, false));
            }
            if let Some(field) = focused {
                let target = field.target;
                let n = editors.serial.get() + 1;
                field.focus_serial.set(n);
                editors.serial.set(n);
                editors.active.set(Some((target, n)));
                let _ = input.send(Action::Editor(target, n, true));
            }
        };
        window.connect_focus_widget_notify(changed.clone());
        window.connect_focus_visible_notify(changed);
        editors
    }

    pub fn owns(&self, field: crate::host::Editor) -> bool {
        self.active.get().is_some_and(|(t, n)| {
            t.node == field.node && t.generation == field.generation && n == field.serial
        })
    }
}

impl Native {
    pub fn container(&self) -> &Fixed {
        self.scroll
            .as_ref()
            .map(|scroll| &scroll.content)
            .or(self.content.as_ref())
            .unwrap_or_else(|| self.widget.downcast_ref().unwrap())
    }

    pub fn reusable(&self, c: &Control) -> bool {
        #[cfg(all(feature = "commands", feature = "origin"))]
        if self.link != c.link {
            return false;
        }
        #[cfg(feature = "providers")]
        if let Some(child) = &self.child {
            return self.parent == c.parent
                && c.child_data().is_ok_and(|(tag, _)| child.tag == tag);
        }
        #[cfg(feature = "showcase")]
        if !self.same_region(c) {
            return false;
        }
        let canvas = cfg!(feature = "canvas-trial") && c.kind == Kind::Canvas;
        self.menu == c.menu
            && self.handle.as_ref().map(|m| &m.binding) == c.handle.as_ref().map(|h| &h.binding)
            && self.dataset.as_ref() == gesture_data(c)
            && self.content.is_some() == (c.group && (c.kind == Kind::Pressable || canvas))
            && self.kind == c.kind
            && self.role == c.role
            && (!canvas && standalone_image(c)) == self.widget.is::<DrawingArea>()
            && self.parent == c.parent
            && (c.multiline || c.port.is_some()) == self.widget.is::<ScrolledWindow>()
            && (c.kind != Kind::Progress
                || self.widget.is::<ProgressBar>() == (c.state & state::VALUED != 0))
    }

    pub fn create(
        c: &Control,
        tx: Sender<Action>,
        serial: Rc<Cell<u64>>,
        button_focus: &std::cell::OnceCell<gtk4::CssProvider>,
        #[cfg(feature = "providers")] views: &views::Registry,
    ) -> Result<Self, String> {
        let applying: LazyCell<Rc<Cell<bool>>> = LazyCell::default();
        let edit =
            (c.kind == Kind::Field).then(|| FieldEdit::new(c.target, serial.clone(), tx.clone()));
        let target = c.target;
        let motion = tx.clone();
        let drag = (tx.clone(), serial);
        let scroll = c
            .port
            .as_ref()
            .map(|_| scroll::Scroll::new(target, tx.clone()));
        let mut content = None;
        #[cfg(feature = "reader-trial")]
        let reader = (c.kind == Kind::WebView).then(|| reader::Mount::new(tx.clone()));
        #[cfg(feature = "commands")]
        let picker = c
            .picker
            .as_ref()
            .map(|_| forms::picker::Field::new(target, tx.clone()));
        #[cfg(feature = "commands")]
        let select = (c.kind == Kind::Select).then(|| forms::Select::new(target, tx.clone()));
        #[cfg(feature = "providers")]
        let mut child = None;
        let widget: Widget = match c.kind {
            #[cfg(feature = "canvas-trial")]
            Kind::Canvas => {
                let layer = gtk4::Overlay::new();
                let drawing = DrawingArea::new();
                drawing.set_accessible_role(Ar::Presentation);
                drawing.set_can_target(false);
                layer.set_child(Some(&drawing));
                #[cfg(exact_canvas_draw)]
                let children = canvas::container();
                #[cfg(not(exact_canvas_draw))]
                let children = Fixed::new();
                layer.add_overlay(&children);
                layer.set_overflow(gtk4::Overflow::Hidden);
                content = Some(children);
                layer.upcast()
            }
            #[cfg(feature = "providers")]
            Kind::NativeView => {
                let mount = views.mount(c.child_data()?.0, target, tx.clone())?;
                let widget = mount.frame.clone().upcast();
                child = Some(mount);
                widget
            }
            #[cfg(feature = "commands")]
            Kind::Date | Kind::Time | Kind::File => {
                picker.as_ref().unwrap().button.clone().upcast()
            }
            #[cfg(feature = "commands")]
            Kind::Select => select.as_ref().unwrap().widget.clone().upcast(),
            #[cfg(feature = "commands")]
            Kind::Checkbox | Kind::Switch | Kind::Range => {
                forms::input(c.kind, target, tx.clone(), applying.clone())
            }
            #[cfg(feature = "reader-trial")]
            Kind::WebView => reader.as_ref().unwrap().widget(),
            _ if standalone_image(c) => DrawingArea::new().upcast(),
            Kind::Scroll => scroll.as_ref().unwrap().window.clone().upcast(),
            Kind::Field if c.multiline => {
                let field = hints::new();
                let editor = edit.as_ref().unwrap();
                let observe = editor.observe(tx.clone(), field.upcast_ref(), applying.clone());
                let changed = editor.changed(applying.clone());
                field.connect_preedit_changed(move |_, text| observe(text));
                field.buffer().connect_changed(move |b| {
                    let (start, end) = b.bounds();
                    changed(b.text(&start, &end, true).into());
                });
                ScrolledWindow::builder()
                    .child(&field)
                    .has_frame(true)
                    .build()
                    .upcast()
            }
            Kind::Field => {
                let field = Entry::new();
                field.set_width_chars(1);
                let text = field
                    .delegate()
                    .and_downcast::<gtk4::Text>()
                    .ok_or("GTK entry needs its text delegate")?;
                // GTK 4.14 uses the single-line drop length for its accessibility range.
                #[cfg(feature = "transfers")]
                text.set_truncate_multiline(true);
                let editor = edit.as_ref().unwrap();
                let observe = editor.observe(tx.clone(), text.upcast_ref(), applying.clone());
                text.connect_preedit_changed(move |_, text| observe(text));
                let changed = editor.changed(applying.clone());
                field.connect_changed(move |v| changed(v.text().into()));
                let submit = tx.clone();
                let weak = Rc::downgrade(editor);
                field.connect_activate(move |entry| {
                    let Some(editor) = weak.upgrade() else { return };
                    let _ = submit.send(Action::Submit(target, editor.focus_serial.get()));
                    if editor.advance.get() {
                        if let Some(root) = entry.root().and_then(|r| r.downcast::<Window>().ok()) {
                            root.child_focus(gtk4::DirectionType::TabForward);
                        }
                    }
                });

                field.upcast()
            }
            Kind::Text => {
                let text = label(gtk4::Align::Fill);
                text.set_xalign(0.);
                text.upcast()
            }
            Kind::Progress if c.state & state::VALUED != 0 => ProgressBar::new().upcast(),
            Kind::Progress => {
                let spinner = Spinner::new();
                spinner.start();
                spinner.upcast()
            }
            _ if c.group && !matches!(c.kind, Kind::Pressable | Kind::Button) => {
                glib::Object::new::<Group>().upcast()
            }
            _ if c.symbol.is_some() && !matches!(c.kind, Kind::Pressable | Kind::Button) => {
                gtk4::Image::from_icon_name(c.symbol.unwrap()).upcast()
            }
            _ => {
                let button = if c.kind == Kind::Pressable && c.role == Role::Button && !c.group {
                    let button: Button = glib::Object::new::<Pressable>().upcast();
                    button.set_has_frame(false);
                    let style = button_focus.get_or_init(|| {
                        let style = gtk4::CssProvider::new();
                        style.load_from_string(
                            "* { padding: 0; min-width: 0; min-height: 0; border-width: 0; }\n\
                             *:focus-visible { outline: 2px solid alpha(@theme_selected_bg_color, 0.5); outline-offset: -2px; }",
                        );
                        style
                    });
                    #[allow(deprecated)]
                    button
                        .style_context()
                        .add_provider(style, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
                    button
                } else {
                    Button::builder().has_frame(c.kind == Kind::Button).build()
                };
                if c.group {
                    let child = Fixed::new();
                    child.set_can_target(false);
                    button.set_child(Some(&child));
                    content = Some(child);
                }
                if c.parent.is_some() && matches!(c.role, Role::Radio | Role::Tab) {
                    selection_keys(&button);
                }
                let menu = c.menu.clone();
                #[cfg(all(feature = "commands", feature = "origin"))]
                let link = c.link.clone();
                let click = move |_button: &Button| {
                    #[cfg(all(feature = "commands", feature = "origin"))]
                    if let Some(link) = &link {
                        return link.activate(_button, target, &tx);
                    }
                    let action = match &menu {
                        Some(cmd) => Action::Menu(target, cmd.clone()),
                        None => Action::Press(target),
                    };
                    let _ = tx.send(action);
                };
                if let Some(bare) = button.downcast_ref::<Pressable>() {
                    bare.imp().click.get_or_init(|| Box::new(click));
                } else {
                    button.connect_clicked(click);
                }
                button.upcast()
            }
        };
        if c.meta.has_hover {
            let controller = gtk4::EventControllerMotion::new();
            let enter = motion.clone();
            controller.connect_enter(move |_, _, _| {
                let _ = enter.send(Action::Hover(target, true));
            });
            controller.connect_leave(move |_| {
                let _ = motion.send(Action::Hover(target, false));
            });
            widget.add_controller(controller);
        }
        if let Some(role) = role(c) {
            widget.set_accessible_role(role);
        }
        Ok(Self {
            #[cfg(feature = "providers")]
            child,
            #[cfg(feature = "reader-trial")]
            reader,
            #[cfg(feature = "commands")]
            select,
            #[cfg(feature = "commands")]
            picker,
            #[cfg(feature = "commands")]
            markdown: None,
            handle: c
                .handle
                .as_ref()
                .map(|h| height::attach(&widget, h, target, drag)),
            widget,
            content,
            scroll,
            #[cfg(feature = "showcase")]
            region: None,
            background: Background::default(),
            drawing: raster::Drawing::default(),
            parent: c.parent,
            pose: None,
            dataset: gesture_data(c).cloned(),
            kind: c.kind,
            menu: c.menu.clone(),
            #[cfg(all(feature = "commands", feature = "origin"))]
            link: c.link.clone(),
            role: c.role,
            pressed_state: false,
            expanded_state: false,
            applying,
            edit,
            tint: None,
        })
    }

    #[allow(deprecated)]
    pub fn apply(&mut self, c: &Control, ack: u64, sources: &mut raster::Sources) {
        let w = &self.widget;
        if let (Some(mount), Some(handle)) = (&self.handle, &c.handle) {
            mount.displayed.set((handle.height, handle.deliveries));
        }
        if let Some(group) = w.downcast_ref::<Group>() {
            #[cfg(feature = "glass-trial")]
            glass::apply(group, c);
            group.imp().passive.set(c.passive);
            group.imp().single.set(false);
            // Fixed clips by default, including a child's shadow and focus ring.
            w.set_overflow(if c.passive && !c.meta.height_owner {
                gtk4::Overflow::Visible
            } else {
                gtk4::Overflow::Hidden
            });
        } else if c.meta.height_owner {
            w.set_overflow(gtk4::Overflow::Hidden);
        }
        if let (Some(scroll), Some(port)) = (&self.scroll, &c.port) {
            scroll.apply(port);
        }
        let mut properties = String::new();
        let pressable = w.downcast_ref::<Pressable>();
        if w.is::<Button>() {
            w.set_focus_on_click(!c.meta.retain_focus);
            if pressable.is_none() {
                // The allocated box includes the authored padding.
                properties.push_str("padding: 0; min-width: 0; min-height: 0; border-width: 0;");
            }
        }
        if let Some(icon) = w.downcast_ref::<gtk4::Image>() {
            icon.set_pixel_size(c.rect.w.min(c.rect.h));
        }
        if self.content.is_some() {
            properties.push_str("padding: 0; border: 0;");
        }
        if c.kind == Kind::Field {
            if let Some(pair) = c.palette.caret {
                write!(properties, "caret-color: #{:08x};", c.palette.pick(pair)).unwrap();
            }
        }
        if c.palette.styled || (c.kind == Kind::Button && c.palette.accent.is_some()) {
            use exact_scene::ColourRole;
            let (face, label) = match c.kind {
                Kind::Button => (Some(ColourRole::ButtonFace), ColourRole::ButtonText),
                Kind::Field => (Some(ColourRole::Field), ColourRole::FieldText),
                _ => (None, ColourRole::CanvasText),
            };
            if let Some(fill) = face.and_then(|role| c.palette.role(role)) {
                write!(properties, "background: #{fill:08x};").unwrap();
            }
            if let Some(ink) = c.ink.or_else(|| c.palette.role(label)) {
                write!(properties, "color: #{ink:08x};").unwrap();
            }
        }
        if c.symbol.is_some() {
            if let Some(ink) = c
                .meta
                .tint
                .map(|pair| c.palette.pick(pair))
                .or(c.ink)
                .or_else(|| c.palette.accent.map(|pair| c.palette.pick(pair)))
            {
                write!(properties, "color: #{ink:08x};").unwrap();
            }
        }
        if c.menu.as_ref().is_some_and(|m| m.opens()) {
            w.update_property(&[Property::HasPopup(true)]);
            w.update_state(&[State::Expanded(Some(false))]);
        }
        if c.role == Role::Menu {
            properties.push_str(
                "background-color: @theme_bg_color; box-shadow: 0 4px 12px #0003, 0 0 0 1px #0002;",
            );
        }
        if let Some(colour) = c.material {
            properties.push_str(&format!(
                "background: #{colour:08x}; box-shadow: inset 0 0 0 1px #18224020, inset 0 1px #ffffffaa;"
            ));
        }
        let solid = pressable.is_some_and(|button| button.update_face(c));
        if let Some(p) = c.background.filter(|_| !solid) {
            if p.background_light & 255 != 0 {
                push_fill(&mut properties, c.kind, p.background_light);
            }
            if c.material.is_some()
                || p.background_light & 255 != 0
                || p.top + p.right + p.bottom + p.left > 0.
            {
                write!(
                    properties,
                    "border-radius: {}px {}px {}px {}px;",
                    p.top_left_x, p.top_right_x, p.bottom_right_x, p.bottom_left_x
                )
                .unwrap();
            }
            push_insets(&mut properties, &p);
        }
        self.background.apply(w, properties);
        w.set_sensitive(c.enabled);
        // A group can have a descendant that restores pointer-events:auto.
        w.set_can_target(c.group || !c.meta.pointer_ignored);
        let class = |name: &str, on| {
            if on {
                w.add_css_class(name)
            } else {
                w.remove_css_class(name)
            }
        };
        class("background", c.sticky.is_some());
        w.set_size_request(c.rect.w, c.rect.h);
        #[cfg(feature = "reader-trial")]
        if let Some(reader) = &mut self.reader {
            reader.present(c.document.as_deref());
        }
        w.set_opacity(f64::from(c.meta.opacity.clamp(0., 1.)));
        let name = if c.name.is_empty() && c.kind != Kind::Field {
            &c.title
        } else {
            &c.name
        };
        content::set_flags(w, c.hidden, c.state & state::BUSY != 0);
        // GTK 4.14 collapses several distinct roles in the AT-SPI bridge.
        // Changing a region's name must not replace the editors it contains.
        match c.role {
            Role::Region if name.trim().is_empty() => {
                w.reset_property(gtk4::AccessibleProperty::Description)
            }
            Role::Columnheader => w.update_property(&[Property::Description("column header")]),
            Role::Contentinfo => w.update_property(&[Property::Description("content info")]),
            Role::Main
            | Role::Navigation
            | Role::Banner
            | Role::Complementary
            | Role::Code
            | Role::Region
            | Role::Feed => {
                w.update_property(&[Property::Description(c.role.name())]);
            }
            _ => {}
        }
        let selected = c.state & state::SELECTED != 0;
        let checked = c.state & state::CHECKED != 0;
        let pressed = c.state & state::PRESSED != 0;
        let tri = |yes| if yes { Tri::True } else { Tri::False };
        if c.state & (state::EXPANDED | state::COLLAPSED) != 0 {
            self.expanded_state = true;
            w.update_state(&[State::Expanded(Some(c.state & state::EXPANDED != 0))]);
        } else if self.expanded_state {
            w.reset_state(gtk4::AccessibleState::Expanded);
            self.expanded_state = false;
        }
        match c.role {
            Role::Tab | Role::Treeitem | Role::Option => {
                w.update_state(&[State::Selected(Some(selected))])
            }
            Role::Radio | Role::Menuitemradio | Role::Menuitemcheckbox => {
                w.update_state(&[State::Checked(tri(checked))])
            }
            _ if c.meta.toggle || pressed => {
                self.pressed_state = true;
                w.update_state(&[State::Pressed(tri(pressed))]);
            }
            _ if self.pressed_state => {
                // An unpressed toggle still has a state. An ordinary button has none.
                w.reset_state(gtk4::AccessibleState::Pressed);
                self.pressed_state = false;
            }
            _ => {}
        }
        class("suggested-action", selected || checked || pressed);
        class("destructive-action", c.meta.destructive);
        #[cfg(feature = "commands")]
        if let (Some(picker), Some(field)) = (&self.picker, &c.picker) {
            picker.update(c, field);
            return;
        }
        #[cfg(feature = "commands")]
        if let Some(form) = c.form.as_deref() {
            self.applying.set(true);
            forms::apply(w, form);
            self.applying.set(false);
        }
        if pressable.is_some_and(|button| button.update_caption(c)) {
            // The button draws this caption itself. It still needs its name below.
        } else if c.kind == Kind::Button
            && !c.title.is_empty()
            && (c.symbol.is_some() || c.graphic.is_some())
        {
            captioned_symbol(w.downcast_ref::<Button>().unwrap(), c);
        } else if let Some(photo) = &c.photo {
            // A button can replace its child. Only a direct drawing area keeps its callback.
            if !w.is::<DrawingArea>() || self.drawing.changed(photo) {
                photo.apply(w, c, sources);
            }
        } else if let Some(graphic) = &c.graphic {
            self.drawing = raster::Drawing::default();
            graphic.apply(w, c.palette.dark);
        } else if let Some(field) = w.downcast_ref::<Entry>() {
            field.set_editable(field_state(field, c));
            field.set_placeholder_text(c.meta.placeholder.as_deref());
            field.set_visibility(!c.meta.secure);
            let (purpose, hints) = field_hints(&c.meta);
            field.set_input_purpose(purpose);
            field.set_input_hints(hints);
            let edit = self.edit.as_ref().unwrap();
            edit.advance.set(
                c.meta
                    .preferences
                    .as_ref()
                    .and_then(|p| p.enter_key.as_deref())
                    == Some("next"),
            );
            let differs = || field.text().as_str() != c.title;
            if edit.ready(ack, differs) && differs() {
                self.applying.set(true);
                #[cfg(feature = "commands")]
                history::invalidate(edit);
                replace_entry(field, &c.title);
                self.applying.set(false);
            }
            if let Some(text) = field
                .first_child()
                .and_then(|w| w.first_child())
                .filter(|w| w.css_name() == "placeholder")
            {
                if let Some(old) = self.tint.take() {
                    text.style_context().remove_provider(&old);
                }
                if let Some(colour) = c
                    .meta
                    .preferences
                    .as_ref()
                    .and_then(|p| p.placeholder_colour)
                    .map(|pair| c.palette.pick(pair))
                {
                    let css = gtk4::CssProvider::new();
                    css.load_from_string(&format!("* {{color: #{colour:08x};}}"));
                    text.style_context()
                        .add_provider(&css, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
                    self.tint = Some(css);
                }
            }
        } else if let Some(field) = editor(w) {
            field.set_editable(field_state(&field, c));
            let (purpose, hints) = field_hints(&c.meta);
            field.set_input_purpose(purpose);
            field.set_input_hints(hints);
            field.update_property(&[Property::Label(name), Property::MultiLine(true)]);
            let edit = self.edit.as_ref().unwrap();
            hints::apply(&field, c, edit);
            let buffer = field.buffer();
            let differs = || {
                let (a, b) = buffer.bounds();
                buffer.text(&a, &b, true).as_str() != c.title
            };
            #[cfg(feature = "commands")]
            let markdown = c.meta.markup_markdown || self.markdown.is_some();
            #[cfg(not(feature = "commands"))]
            let markdown = false;
            if edit.ready(ack, || markdown || differs()) {
                self.applying.set(true);
                if markdown {
                    #[cfg(feature = "commands")]
                    self.markdown
                        .get_or_insert_with(|| markdown::Editor::new(&field))
                        .show(&field, c.meta.markup_markdown, &c.title);
                } else if differs() {
                    replace_text(&field, &c.title);
                }
                self.applying.set(false);
            }
        } else if let Some(bar) = w.downcast_ref::<ProgressBar>() {
            bar.set_fraction(f64::from(c.value.min(1_000_000)) / 1_000_000.);
        } else if let Some(button) = w.downcast_ref::<Button>().filter(|_| !c.group) {
            if let Some(icon) = c.symbol {
                button.set_icon_name(icon);
            } else {
                let text = button.child().and_downcast::<Label>().unwrap_or_else(|| {
                    let text = label(gtk4::Align::Center);
                    button.set_child(Some(&text));
                    text
                });
                text.set_text(&c.title);
                text::apply(&text, c);
            }
        } else if let Some(text) = w.downcast_ref::<Label>() {
            text.set_text(&c.title);
            text::apply(text, c);
        }
        // Setting a label's text can replace its accessible name.
        content::set_name(w, name);
    }
}
