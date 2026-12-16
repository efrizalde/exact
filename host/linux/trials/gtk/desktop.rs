use super::session::{self, Face, Input, Page};
use exact_scene::Kind;
use futures_channel::mpsc::unbounded;
use futures_util::{
    future::{select, Either},
    StreamExt,
};
use gtk4::{
    accessible::Property, cairo, gdk, glib, prelude::*, Button, DrawingArea, Entry,
    EventControllerKey, Fixed, Label, Overlay, Widget, Window,
};
use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::mpsc::{self, Sender},
};

struct Leaf {
    kind: Kind,
    widget: Widget,
    applying: Rc<Cell<bool>>,
    pending: Rc<Cell<u64>>,
}

impl Leaf {
    fn new(face: &Face, input: Sender<Input>, serial: Rc<Cell<u64>>) -> Self {
        let id = face.id;
        let applying = Rc::new(Cell::new(false));
        let pending = Rc::new(Cell::new(0));
        let widget = match face.kind {
            Kind::Field => {
                let field = Entry::new();
                let echo = applying.clone();
                let last = pending.clone();
                field.connect_changed(move |entry| {
                    if !echo.get() {
                        serial.set(serial.get() + 1);
                        last.set(serial.get());
                        let _ = input.send(Input::Edit(id, entry.text().into(), last.get()));
                    }
                });
                field.upcast()
            }
            Kind::Button | Kind::Pressable => {
                let button = Button::new();
                button.set_has_frame(face.kind == Kind::Button);
                button.connect_clicked(move |_| {
                    let _ = input.send(Input::Press(id));
                });
                button.upcast()
            }
            Kind::Text => Label::builder().xalign(0.0).build().upcast(),
            _ => unreachable!(),
        };
        Self {
            kind: face.kind,
            widget,
            applying,
            pending,
        }
    }

    fn update(&self, face: &Face, edited: u64) {
        let widget = &self.widget;
        widget.set_size_request(face.rect.w, face.rect.h);
        widget.set_sensitive(face.enabled);
        if let Some(entry) = widget.downcast_ref::<Entry>() {
            entry.set_visibility(!face.secure);
            entry.set_placeholder_text(face.placeholder.as_deref());
            // Do not replay an old value over newer keystrokes or move the caret
            // when the engine returns the very edit the widget sent.
            if self.pending.get() <= edited && entry.text().as_str() != face.text {
                self.applying.set(true);
                entry.set_text(&face.text);
                self.applying.set(false);
            }
        } else if let Some(button) = widget.downcast_ref::<Button>() {
            button.set_label(&face.text);
        } else if let Some(label) = widget.downcast_ref::<Label>() {
            label.set_text(&face.text);
        }
        widget.update_property(&[Property::Label(&face.name)]);
    }
}

struct Form {
    back: Button,
    paper: DrawingArea,
    fixed: Fixed,
    leaves: HashMap<u32, Leaf>,
    input: Sender<Input>,
    serial: Rc<Cell<u64>>,
    receipt: Rc<RefCell<Option<Sender<()>>>>,
}

impl Form {
    fn show(&mut self, page: Page) -> Result<(), String> {
        self.back.set_visible(page.can_back);
        let (w, h) = page.size;
        let surface = cairo::ImageSurface::create_for_data(
            page.pixels,
            cairo::Format::Rgb24,
            w as i32,
            h as i32,
            4 * w as i32,
        )
        .map_err(|e| e.to_string())?;
        let mut live = HashMap::new();
        for face in page.faces {
            let leaf = match self.leaves.remove(&face.id) {
                Some(leaf) if leaf.kind == face.kind => leaf,
                old => {
                    if let Some(old) = old {
                        self.fixed.remove(&old.widget);
                    }
                    let leaf = Leaf::new(&face, self.input.clone(), self.serial.clone());
                    self.fixed.put(&leaf.widget, 0.0, 0.0);
                    leaf
                }
            };
            leaf.update(&face, page.edited);
            self.fixed
                .move_(&leaf.widget, face.rect.x as f64, face.rect.y as f64);
            live.insert(face.id, leaf);
        }
        for old in self.leaves.values() {
            self.fixed.remove(&old.widget);
        }
        self.leaves = live;
        self.receipt.replace(Some(page.shown));
        self.paper.set_draw_func(move |_, context, _, _| {
            context
                .set_source_surface(&surface, 0.0, 0.0)
                .expect("frame surface");
            context.paint().expect("frame paint");
        });
        self.paper.queue_draw();
        Ok(())
    }
}

pub fn run<H: exact_linux::Http>(
    title: &str,
    load: impl FnOnce() -> Result<(exact_plan::Plan, H), String> + Send + 'static,
) -> Result<(), String> {
    gtk4::init().map_err(|e| e.to_string())?;
    let vertical = gtk4::Orientation::Vertical;
    let row_height = Button::with_label("M")
        .measure(vertical, -1)
        .0
        .max(Entry::new().measure(vertical, -1).0);
    let (input, events) = mpsc::channel();
    let (pages, mut frames) = unbounded();
    let worker = std::thread::spawn(move || {
        if let Err(error) = session::drive(load, row_height, events, &pages) {
            let _ = pages.unbounded_send(Err(error));
        }
    });
    let paper = DrawingArea::new();
    let fixed = Fixed::new();
    let overlay = Overlay::new();
    overlay.set_child(Some(&paper));
    overlay.add_overlay(&fixed);
    let window = Window::builder()
        .title(title)
        .default_width(540)
        .default_height(480)
        .child(&overlay)
        .build();
    let header = gtk4::HeaderBar::new();
    let back = Button::with_label("Back");
    back.set_visible(false);
    let post = input.clone();
    back.connect_clicked(move |_| {
        let _ = post.send(Input::Back);
    });
    header.pack_start(&back);
    window.set_titlebar(Some(&header));
    let keys = EventControllerKey::new();
    let post = input.clone();
    keys.connect_key_pressed(move |_, key, _, state| {
        let modifiers = state & gtk4::accelerator_get_default_mod_mask();
        if key == gdk::Key::Left && modifiers == gdk::ModifierType::ALT_MASK {
            let _ = post.send(Input::Back);
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    let post = input.clone();
    paper.connect_resize(move |_, w, h| {
        if w > 0 && h > 0 {
            let _ = post.send(Input::Resize(w as u32, h as u32));
        }
    });
    let (close, mut closed) = unbounded();
    window.connect_close_request(move |_| {
        let _ = close.unbounded_send(());
        glib::Propagation::Proceed
    });
    window.present();
    let receipt: Rc<RefCell<Option<Sender<()>>>> = Rc::default();
    let pending = receipt.clone();
    window.frame_clock().unwrap().connect_after_paint(move |_| {
        if let Some(shown) = pending.take() {
            let _ = shown.send(());
        }
    });
    let mut form = Form {
        back,
        paper,
        fixed,
        leaves: HashMap::new(),
        input: input.clone(),
        serial: Rc::default(),
        receipt,
    };
    let result = glib::MainContext::default().block_on(async {
        loop {
            match select(frames.next(), closed.next()).await {
                Either::Left((Some(page), _)) => form.show(page?)?,
                Either::Left((None, _)) => {
                    return Err("the Linux session stopped before the window closed".into())
                }
                Either::Right(_) => break,
            }
        }
        Ok(())
    });
    drop(frames);
    form.receipt.take();
    let _ = input.send(Input::Close);
    worker.join().map_err(|_| "Linux session panicked")?;
    result
}
