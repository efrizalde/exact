use super::api::{
    camera_preview::{Command, Events, Implementation, Props},
    EnableArgs, Presentations, RequestCamera,
};
use exact_linux::desktop::{
    camera::{Mode, Stream, Update},
    views::gtk::{self, accessible::Property, cairo, gdk, gio, glib, prelude::*},
};
use std::{
    cell::RefCell,
    f64::consts::TAU,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

pub struct Presenter;

impl Presentations for Presenter {
    fn enable(_: &str, _: EnableArgs) -> Result<RequestCamera<String>, String> {
        Ok(RequestCamera(|allowed| {
            // Repeated decisions must still trigger a new feed update.
            let decision = if allowed { "approved" } else { "denied" };
            format!("{decision}-{}", glib::uuid_string_random())
        }))
    }
}

fn privacy_panel() -> Option<gio::DesktopAppInfo> {
    gio::DesktopAppInfo::new("gnome-privacy-panel.desktop")
}

// GDK downloads native-endian Cairo ARGB32. The Linux presenter targets x86-64.
fn texture(bytes: &glib::Bytes, width: i32, height: i32) -> gdk::Texture {
    gdk::MemoryTexture::new(
        width,
        height,
        gdk::MemoryFormat::B8g8r8a8Premultiplied,
        bytes,
        width as usize * 4,
    )
    .upcast()
}

struct Shot {
    pixels: glib::Bytes,
    image: gdk::Texture,
}

fn crop(w: i32, h: i32, width: i32, height: i32) -> (i32, i32) {
    let scale = (width as f64 / w as f64).max(height as f64 / h as f64);
    let side = |size: i32, max| ((size as f64 / scale).round() as i32).clamp(1, max);
    (side(width, w), side(height, h))
}

impl Shot {
    fn freeze(image: &gdk::Texture, width: i32, height: i32) -> Self {
        let (w, h) = (image.width(), image.height());
        let mut raw = vec![0; (w * h * 4) as usize];
        image.download(&mut raw, w as usize * 4);
        let (cw, ch) = crop(w, h, width, height);
        let x = (w - cw) / 2;
        let y = (h - ch) / 2;
        let mut visible = Vec::with_capacity((cw * ch * 4) as usize);
        for row in y..y + ch {
            let first = ((row * w + x) * 4) as usize;
            visible.extend_from_slice(&raw[first..first + cw as usize * 4]);
        }
        let pixels = glib::Bytes::from_owned(visible);
        Self {
            image: texture(&pixels, cw, ch),
            pixels,
        }
    }

    fn sample(&self, x: f64, y: f64, width: i32, height: i32) -> String {
        let (w, h) = (self.image.width(), self.image.height());
        let (cw, ch) = crop(w, h, width, height);
        let col = (w - cw) / 2 + (x * f64::from(cw)) as i32;
        let row = (h - ch) / 2 + (y * f64::from(ch)) as i32;
        let i = ((row.clamp(0, h - 1) * w + col.clamp(0, w - 1)) * 4) as usize;
        let p = &self.pixels[i..i + 3];
        format!("#{:02X}{:02X}{:02X}", p[2], p[1], p[0])
    }
}

fn rgb(color: u32) -> (f64, f64, f64) {
    let channel = |shift: u32| f64::from((color >> shift) & 255) / 255.;
    (channel(16), channel(8), channel(0))
}

fn sample_scene() -> Option<gdk::Texture> {
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 900, 1200).ok()?;
    {
        let ctx = cairo::Context::new(&surface).ok()?;
        let gradient = |top, bottom, y, height| {
            let paint = cairo::LinearGradient::new(0., y, 0., y + height);
            for (at, color) in [(0., top), (1., bottom)] {
                let (r, g, b) = rgb(color);
                paint.add_color_stop_rgb(at, r, g, b);
            }
            let _ = ctx.set_source(&paint);
            ctx.rectangle(0., y, 900., height);
            let _ = ctx.fill();
        };
        let shape = |color, points: &[i32]| {
            let (r, g, b) = rgb(color);
            ctx.set_source_rgb(r, g, b);
            for pt in points.chunks_exact(2) {
                ctx.line_to(pt[0].into(), pt[1].into());
            }
            let _ = ctx.fill();
        };
        gradient(0xF89578, 0xFFE7A4, 0., 662.);
        let (r, g, b) = rgb(0xFF4F27);
        ctx.set_source_rgb(r, g, b);
        ctx.arc(568., 324., 150., 0., TAU);
        ctx.fill().ok()?;
        for (x, y) in [(211, 310), (268, 256), (322, 292)] {
            shape(
                0x382D44,
                &[
                    x - 25,
                    y - 10,
                    x - 5,
                    y - 5,
                    x,
                    y,
                    x + 6,
                    y - 9,
                    x + 25,
                    y - 16,
                    x + 9,
                    y - 5,
                    x,
                    y + 7,
                ],
            );
        }
        shape(
            0x28375A,
            &[0, 490, 105, 522, 169, 585, 268, 605, 431, 668, 0, 668],
        );
        shape(
            0x29394F,
            &[900, 485, 834, 537, 792, 584, 692, 612, 628, 668, 900, 668],
        );

        gradient(0x5BC1B6, 0x056577, 662., 538.);
        for i in 0..24 {
            let y = 665 + i * 9 + i * i / 2;
            let x = 529 + i * 53 % 89;
            let half = 55 + i * 11 % 90;
            shape(
                if i < 12 { 0xFFE69D } else { 0xFBA26A },
                &[
                    x - half,
                    y,
                    x + half,
                    y - 2,
                    x + half / 2,
                    y + 6,
                    x - half * 3 / 5,
                    y + 8,
                ],
            );
        }
        shape(
            0x144059,
            &[
                0, 670, 398, 670, 220, 689, 306, 698, 155, 706, 211, 726, 0, 777,
            ],
        );
        shape(
            0x22506B,
            &[900, 670, 671, 670, 783, 687, 729, 697, 900, 732],
        );
        shape(0xFEF3CC, &[325, 638, 325, 812, 207, 812]);
        shape(0xFF6336, &[337, 676, 408, 810, 337, 810]);
        shape(0x172F41, &[189, 824, 430, 824, 384, 851, 225, 851]);
        shape(0x96D8C5, &[190, 859, 438, 856, 231, 869]);
        shape(
            0xFCDE9E,
            &[262, 884, 350, 879, 313, 890, 357, 905, 257, 901],
        );
        shape(
            0x0A4957,
            &[0, 911, 85, 939, 181, 1029, 320, 1084, 425, 1200, 0, 1200],
        );
        shape(
            0x152E3E,
            &[
                900, 803, 814, 882, 791, 975, 658, 1028, 592, 1097, 423, 1158, 402, 1200, 900, 1200,
            ],
        );
        shape(
            0x10293B,
            &[0, 948, 83, 980, 156, 1090, 342, 1155, 408, 1200, 0, 1200],
        );
    }
    let bytes = glib::Bytes::from_owned(surface.data().ok()?.to_vec());
    Some(texture(&bytes, 900, 1200))
}

pub struct CameraPreview {
    root: gtk::Overlay,
    state: Rc<RefCell<Finder>>,
}

struct Finder {
    owner: Weak<RefCell<Self>>,
    window: Option<(glib::WeakRef<gtk::Window>, glib::SignalHandlerId)>,
    events: Events,
    picture: gtk::Picture,
    marks: gtk::DrawingArea,
    phase: &'static str,
    feed: String,
    pending: bool,
    grid: bool,
    active: bool,
    stream: Option<Stream>,
    preview: Option<gdk::Texture>,
    shot: Option<Shot>,
    marker: Option<(f64, f64)>,
    deadline: Option<Instant>,
    timer: Option<glib::SourceId>,
}

impl Finder {
    fn show(&mut self, phase: &'static str) {
        if phase != self.phase {
            self.phase = phase;
            self.events.emit_phase(phase.into());
        }
        let label = match phase {
            "review" => "Photo. Tap to pick a color",
            "sample" => "Sample landscape",
            "preview" => "Camera preview",
            "busy" => "Capturing",
            _ => "Camera off",
        };
        self.picture.update_property(&[Property::Label(label)]);
        self.marks.queue_draw();
    }

    fn stop(&mut self) {
        self.stream.take();
        self.preview.take();
        if let Some(timer) = self.timer.take() {
            timer.remove();
        }
        self.deadline = None;
        self.picture.set_paintable(None::<&gdk::Texture>);
        self.marks.queue_draw();
    }

    fn activate(&mut self, active: bool) {
        if self.active == active {
            return;
        }
        self.active = active;
        if active {
            self.resume();
        } else {
            self.stop();
        }
    }

    fn resume(&mut self) {
        if !self.active || self.feed.is_empty() {
            return;
        }
        if let Some(shot) = &self.shot {
            self.picture.set_paintable(Some(&shot.image));
            self.show("review");
            return;
        }
        match self.feed.as_str() {
            "auto" => self.show("ask"),
            "sample" => {
                self.preview = sample_scene();
                self.picture.set_paintable(self.preview.as_ref());
                self.show(if self.preview.is_some() {
                    "sample"
                } else {
                    "error"
                });
            }
            _ => {
                // Consume each portal result once, even across focus changes.
                if !std::mem::take(&mut self.pending) {
                    self.show("ask");
                    return;
                }
                if !self.feed.starts_with("approved-") {
                    self.show(if privacy_panel().is_some() {
                        "denied"
                    } else {
                        "error"
                    });
                    return;
                }
                self.show("busy");
                let owner = self.owner.clone();
                self.stream = Some(self.events.camera(Mode::Preview, move |_, update| {
                    let Some(state) = owner.upgrade() else { return };
                    let mut finder = state.borrow_mut();
                    match update {
                        Update::Frame(frame) => {
                            finder.picture.set_paintable(Some(&frame));
                            finder.preview = Some(frame.upcast());
                            if finder.phase != "preview" && finder.deadline.is_none() {
                                finder.show("preview");
                            }
                        }
                        Update::Unavailable => {
                            finder.stop();
                            finder.show("error");
                        }
                        Update::Barcode(_) => {}
                    }
                }));
            }
        }
    }

    fn pick(&mut self, x: f64, y: f64) {
        if let Some(shot) = &self.shot {
            let color = shot.sample(x, y, self.marks.width(), self.marks.height());
            self.marker = Some((x, y));
            self.events.emit_picked(color);
            self.marks.queue_draw();
        }
    }

    fn shutter(&mut self) {
        if !self.active || !self.marks.is_mapped() || self.phase != "busy" {
            return;
        }
        if let Some(until) = self.deadline {
            let remaining = until.saturating_duration_since(Instant::now());
            if !remaining.is_zero() {
                self.marks.queue_draw();
                let owner = self.owner.clone();
                let pause = remaining.min(Duration::from_secs(1));
                self.timer = Some(glib::timeout_add_local_once(pause, move || {
                    if let Some(state) = owner.upgrade() {
                        let mut finder = state.borrow_mut();
                        finder.timer.take();
                        finder.shutter();
                    }
                }));
                return;
            }
        }
        let (w, h) = (self.marks.width(), self.marks.height());
        if let Some(frame) = self.preview.as_ref().filter(|_| w > 0 && h > 0) {
            self.shot = Some(Shot::freeze(frame, w, h));
            self.stop();
            self.resume();
            self.pick(0.5, 0.5);
        } else {
            self.stop();
            self.show("error");
        }
    }

    fn draw(&self, ctx: &cairo::Context, w: f64, h: f64) {
        if !self.active || (self.shot.is_none() && self.preview.is_none()) {
            ctx.set_source_rgb(0.105, 0.12, 0.14);
            let _ = ctx.paint();
            ctx.set_source_rgba(1., 1., 1., 0.46);
            ctx.set_line_width(2.);
            for dx in [-1., 1.] {
                for dy in [-1., 1.] {
                    let (x, y) = (w / 2. + dx * 40., h / 2. + dy * 35.);
                    ctx.move_to(x - dx * 17., y);
                    ctx.line_to(x, y);
                    ctx.line_to(x, y - dy * 17.);
                }
            }
            let _ = ctx.stroke();
            ctx.arc(w / 2., h / 2., 15., 0., TAU);
            let _ = ctx.stroke();
            return;
        }
        if self.grid && self.shot.is_none() {
            ctx.set_source_rgba(1., 1., 1., 0.7);
            ctx.set_line_width(1.);
            for t in [1. / 3., 2. / 3.] {
                ctx.move_to(t * w, 0.);
                ctx.line_to(t * w, h);
                ctx.move_to(0., t * h);
                ctx.line_to(w, t * h);
            }
            let _ = ctx.stroke();
        }
        if let Some(end) = self.deadline {
            let number = end
                .saturating_duration_since(Instant::now())
                .as_secs_f64()
                .ceil()
                .max(1.);
            let text = number.to_string();
            ctx.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Bold);
            ctx.set_font_size(82.);
            ctx.set_source_rgba(0., 0., 0., 0.48);
            ctx.arc(w / 2., h / 2., 66., 0., TAU);
            let _ = ctx.fill();
            if let Ok(ext) = ctx.text_extents(&text) {
                ctx.set_source_rgb(1., 1., 1.);
                ctx.move_to(
                    (w - ext.width()) / 2. - ext.x_bearing(),
                    (h - ext.height()) / 2. - ext.y_bearing(),
                );
                let _ = ctx.show_text(&text);
            }
        }
        if let Some((x, y)) = self.marker {
            for (size, color) in [(5., 0.), (3., 1.)] {
                ctx.set_line_width(size);
                ctx.set_source_rgba(color, color, color, 0.95);
                ctx.arc(w * x, h * y, 16., 0., TAU);
                let _ = ctx.stroke();
            }
        }
    }

    fn disconnect(&mut self) {
        if let Some((window, signal)) = self.window.take() {
            if let Some(window) = window.upgrade() {
                window.disconnect(signal);
            }
        }
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        self.disconnect();
        self.stop();
    }
}

impl Implementation for CameraPreview {
    fn new(events: Events) -> Self {
        let root = gtk::Overlay::new();
        root.set_overflow(gtk::Overflow::Hidden);
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.set_can_shrink(true);
        let marks = gtk::DrawingArea::new();
        root.set_child(Some(&picture));
        root.add_overlay(&marks);
        let state = Rc::new_cyclic(|owner| {
            RefCell::new(Finder {
                owner: owner.clone(),
                window: None,
                events,
                picture,
                marks: marks.clone(),
                phase: "ask",
                feed: String::new(),
                pending: false,
                grid: false,
                active: false,
                stream: None,
                preview: None,
                shot: None,
                marker: None,
                deadline: None,
                timer: None,
            })
        });
        let weak = Rc::downgrade(&state);
        marks.set_draw_func(move |_, ctx, w, h| {
            if let Some(state) = weak.upgrade() {
                state.borrow().draw(ctx, w.into(), h.into());
            }
        });
        let tap = gtk::GestureClick::new();
        let weak = Rc::downgrade(&state);
        tap.connect_released(move |_, _, x, y| {
            if let Some(state) = weak.upgrade() {
                let mut finder = state.borrow_mut();
                let (w, h) = (finder.marks.width(), finder.marks.height());
                if finder.active && w > 0 && h > 0 {
                    finder.pick(x / f64::from(w), y / f64::from(h));
                }
            }
        });
        marks.add_controller(tap);

        let weak = Rc::downgrade(&state);
        root.connect_map(move |widget| {
            let Some(window) = widget.root().and_downcast::<gtk::Window>() else {
                return;
            };
            let Some(state) = weak.upgrade() else { return };
            let mut finder = state.borrow_mut();
            finder.disconnect();
            let owner = weak.clone();
            let signal = window.connect_is_active_notify(move |window| {
                if let Some(state) = owner.upgrade() {
                    state.borrow_mut().activate(window.is_active());
                }
            });
            finder.window = Some((window.downgrade(), signal));
            finder.activate(window.is_active());
        });
        let weak = Rc::downgrade(&state);
        root.connect_unmap(move |_| {
            if let Some(state) = weak.upgrade() {
                let mut finder = state.borrow_mut();
                finder.disconnect();
                finder.activate(false);
            }
        });
        Self { root, state }
    }

    fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    fn update(&mut self, props: Props) {
        let mut finder = self.state.borrow_mut();
        finder.grid = props.grid;
        finder.marks.queue_draw();
        if finder.feed != props.feed {
            finder.stop();
            finder.shot.take();
            finder.marker = None;
            finder.feed = props.feed;
            finder.pending = true;
            finder.resume();
        }
    }

    fn command(&mut self, command: Command) {
        let mut finder = self.state.borrow_mut();
        if !finder.active {
            return;
        }
        match command {
            Command::Shutter { delay } if matches!(finder.phase, "preview" | "sample") => {
                finder.deadline = delay.then(|| Instant::now() + Duration::from_secs(3));
                finder.show("busy");
                finder.shutter();
            }
            Command::Retake {} if matches!(finder.phase, "review" | "error") => {
                finder.stop();
                finder.shot.take();
                finder.marker = None;
                finder.resume();
            }
            Command::Settings {} if finder.phase == "denied" => {
                if privacy_panel()
                    .is_none_or(|panel| panel.launch(&[], None::<&gio::AppLaunchContext>).is_err())
                {
                    finder.show("error");
                }
            }
            _ => {}
        }
    }
}
