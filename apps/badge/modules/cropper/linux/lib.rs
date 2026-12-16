use super::api::{
    badge_preview::{Events, Implementation, Props},
    Crop, EditArgs, Editor, Presentations,
};
use exact_linux::desktop::views::gtk::{
    self, accessible::Property, cairo, gdk, glib, prelude::*, DrawingArea, Orientation, Widget,
};
use std::{cell::Cell, f64::consts::PI, rc::Rc};

const WIDTH: i32 = 960;
const MIN_WIDTH: i32 = WIDTH / 4;

#[derive(Clone, Copy)]
struct Square {
    x: i32,
    y: i32,
    width: i32,
    turns: i32,
}

impl Square {
    const FULL: Self = Self {
        x: 0,
        y: 0,
        width: WIDTH,
        turns: 0,
    };

    fn decode(session: &str, token: &str) -> Option<Self> {
        let mut fields = token.split('/');
        if fields.next()? != "v1" || fields.next()? != session {
            return None;
        }
        let mut number = || fields.next()?.parse::<i32>().ok();
        let square = Self {
            x: number()?,
            y: number()?,
            width: number()?,
            turns: number()?,
        };
        if fields.next().is_some()
            || !(MIN_WIDTH..=WIDTH).contains(&square.width)
            || !(0..=3).contains(&square.turns)
        {
            return None;
        }
        let range = 0..=WIDTH - square.width;
        (range.contains(&square.x) && range.contains(&square.y)).then_some(square)
    }

    fn pan(self, dx: f64, dy: f64) -> Self {
        let offset = |origin: i32, delta: f64| {
            (f64::from(origin) - delta)
                .round()
                .clamp(0., f64::from(WIDTH - self.width)) as i32
        };
        Self {
            x: offset(self.x, dx),
            y: offset(self.y, dy),
            ..self
        }
    }

    fn zoom(self, scale: f64) -> Self {
        let width = (f64::from(WIDTH) / scale.clamp(1., 4.)).round() as i32;
        let shift = f64::from(width - self.width) / 2.;
        Self { width, ..self }.pan(shift, shift)
    }

    fn rotate(self) -> Self {
        Self {
            x: WIDTH - self.y - self.width,
            y: self.x,
            turns: (self.turns + 1) % 4,
            ..self
        }
    }

    fn draw(
        self,
        pen: &cairo::Context,
        w: i32,
        h: i32,
        round: bool,
        editor: bool,
    ) -> Result<(), cairo::Error> {
        let side = side(w, h);
        let radius = side / 2.;
        pen.translate(f64::from(w) / 2., f64::from(h) / 2.);
        pen.save()?;
        if round {
            pen.arc(0., 0., radius, 0., 2. * PI);
            pen.clip();
        }
        let scale = side / f64::from(self.width);
        pen.translate(-radius, -radius);
        pen.scale(scale, scale);
        pen.translate(480. - f64::from(self.x), 480. - f64::from(self.y));
        pen.rotate(f64::from(self.turns) * PI / 2.);
        pen.scale(2., 2.);
        pen.translate(-240., -240.);
        pen.rectangle(0., 0., 480., 480.);
        pen.clip();
        midnight(pen)?;
        pen.restore()?;
        if editor {
            pen.rectangle(
                -f64::from(w),
                -f64::from(h),
                f64::from(w) * 2.,
                f64::from(h) * 2.,
            );
            pen.new_sub_path();
            pen.arc(0., 0., radius, 0., 2. * PI);
            pen.set_fill_rule(cairo::FillRule::EvenOdd);
            pen.set_source_rgba(0.03, 0.02, 0.10, 0.66);
            pen.fill()?;
            pen.arc(0., 0., radius, 0., 2. * PI);
            pen.set_source_rgb(1., 1., 1.);
            pen.set_line_width(2.);
            pen.stroke()?;
        }
        Ok(())
    }
}

fn side(w: i32, h: i32) -> f64 {
    f64::from(w.min(h).max(1))
}

pub struct BadgePreview {
    session: String,
    view: DrawingArea,
}

impl Implementation for BadgePreview {
    fn new(events: Events) -> Self {
        let view = DrawingArea::new();
        view.set_accessible_role(gtk::AccessibleRole::Img);
        view.update_property(&[Property::Label("Badge preview")]);
        Self {
            session: events.session().to_owned(),
            view,
        }
    }

    fn widget(&self) -> Widget {
        self.view.clone().upcast()
    }

    fn update(&mut self, props: Props) {
        let crop = Square::decode(&self.session, &props.token);
        self.view.set_draw_func(move |_, pen, w, h| {
            let _ = crop
                .unwrap_or(Square::FULL)
                .draw(pen, w, h, crop.is_some(), false);
        });
        self.view.queue_draw();
    }
}

pub struct Presenter;

impl Presentations for Presenter {
    fn edit(session: &str, _: EditArgs) -> Result<Editor<Crop>, String> {
        let square = Rc::new(Cell::new(Square::FULL));
        let area = DrawingArea::builder()
            .focusable(true)
            .hexpand(true)
            .vexpand(true)
            .content_width(196)
            .content_height(196)
            .build();
        area.set_accessible_role(gtk::AccessibleRole::Img);
        area.update_property(&[Property::Label(
            "Move the illustration with the arrow keys or drag it",
        )]);
        let draw = square.clone();
        area.set_draw_func(move |_, pen, w, h| {
            let _ = draw.get().draw(pen, w, h, false, true);
        });

        let zoom = gtk::Scale::with_range(Orientation::Horizontal, 1., 4., 0.05);
        zoom.set_hexpand(true);
        zoom.update_property(&[Property::Label("Zoom")]);
        let dimension = gtk::Label::new(Some("960 px"));
        let redraw = area.clone();
        let selection = square.clone();
        let label = dimension.clone();
        zoom.connect_value_changed(move |scale| {
            let next = selection.get().zoom(scale.value());
            selection.set(next);
            label.set_text(&format!("{} px", next.width));
            redraw.queue_draw();
        });
        gestures(&area, &zoom, &square);

        let rotate = gtk::Button::with_label("Rotate");
        let redraw = area.clone();
        let selection = square.clone();
        rotate.connect_clicked(move |_| {
            selection.set(selection.get().rotate());
            redraw.queue_draw();
        });
        let row = gtk::Box::new(Orientation::Horizontal, 10);
        row.append(&rotate);
        row.append(&gtk::Label::new(Some("Zoom")));
        row.append(&zoom);
        row.append(&dimension);

        let content = gtk::Box::new(Orientation::Vertical, 12);
        content.set_margin_start(16);
        content.set_margin_end(16);
        content.set_margin_top(16);
        content.set_margin_bottom(16);
        content.append(&area);
        content.append(&row);
        let session = session.to_owned();
        Ok(Editor {
            title: "Crop badge".into(),
            content: content.upcast(),
            finish: Box::new(move |accepted| {
                if !accepted {
                    return Crop {
                        token: String::new(),
                        size: String::new(),
                    };
                }
                let Square { x, y, width, turns } = square.get();
                Crop {
                    token: format!("v1/{session}/{x}/{y}/{width}/{turns}"),
                    size: format!("{width} × {width} px"),
                }
            }),
        })
    }
}

fn gestures(area: &DrawingArea, zoom: &gtk::Scale, square: &Rc<Cell<Square>>) {
    let drag = gtk::GestureDrag::new();
    let start = Rc::new(Cell::new(Square::FULL));
    let base = start.clone();
    let selection = square.clone();
    drag.connect_drag_begin(move |gesture, _, _| {
        base.set(selection.get());
        if let Some(area) = gesture.widget() {
            area.grab_focus();
        }
    });
    let selection = square.clone();
    drag.connect_drag_update(move |gesture, x, y| {
        if let Some(area) = gesture.widget() {
            let initial = start.get();
            let scale = f64::from(initial.width) / side(area.width(), area.height());
            selection.set(initial.pan(x * scale, y * scale));
            area.queue_draw();
        }
    });
    area.add_controller(drag);

    let keys = gtk::EventControllerKey::new();
    let selection = square.clone();
    keys.connect_key_pressed(move |control, key, _, _| {
        let (dx, dy) = match key {
            gdk::Key::Left => (-12., 0.),
            gdk::Key::Right => (12., 0.),
            gdk::Key::Up => (0., -12.),
            gdk::Key::Down => (0., 12.),
            _ => return glib::Propagation::Proceed,
        };
        selection.set(selection.get().pan(dx, dy));
        if let Some(area) = control.widget() {
            area.queue_draw();
        }
        glib::Propagation::Stop
    });
    area.add_controller(keys);

    let pinch = gtk::GestureZoom::new();
    let initial = Rc::new(Cell::new(1.));
    let start = initial.clone();
    let slider = zoom.downgrade();
    pinch.connect_begin(move |_, _| {
        if let Some(slider) = slider.upgrade() {
            start.set(slider.value());
        }
    });
    let slider = zoom.downgrade();
    pinch.connect_scale_changed(move |_, scale| {
        if let Some(slider) = slider.upgrade() {
            slider.set_value(initial.get() * scale);
        }
    });
    area.add_controller(pinch);

    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    let slider = zoom.downgrade();
    scroll.connect_scroll(move |_, _, dy| {
        if let Some(slider) = slider.upgrade() {
            slider.set_value(slider.value() - dy * 0.25);
        }
        glib::Propagation::Stop
    });
    area.add_controller(scroll);
}

// Match the 480-point illustration in ios/Midnight.swift at two pixels per point.
fn midnight(pen: &cairo::Context) -> Result<(), cairo::Error> {
    let ink = |rgb: u32| {
        let component = |shift: u32| f64::from((rgb >> shift) & 255) / 255.;
        pen.set_source_rgb(component(16), component(8), component(0));
    };
    let polygon = |color, points: &[(f64, f64)]| {
        ink(color);
        for &(x, y) in points {
            pen.line_to(x, y);
        }
        pen.fill()
    };
    let ellipse = |x, y, w: f64, h: f64| -> Result<(), cairo::Error> {
        pen.save()?;
        pen.translate(x, y);
        pen.scale(w / 2., h / 2.);
        pen.arc(0., 0., 1., 0., 2. * PI);
        pen.restore()
    };
    let oval = |color, x, y, w, h| {
        ink(color);
        ellipse(x, y, w, h)?;
        pen.fill()
    };
    let fur = 0x212137;
    let cream = 0xfff6c8;
    let peach = 0xffbba6;
    let mint = 0x80e2c1;
    ink(0xfcd55a);
    pen.rectangle(0., 0., 480., 480.);
    pen.fill()?;
    for (x, y, r) in [
        (53., 110., 20.),
        (235., 58., 14.),
        (430., 157., 12.),
        (52., 349., 11.),
        (402., 380., 24.),
        (95., 434., 9.),
    ] {
        polygon(
            cream,
            &[
                (x, y - r * 1.4),
                (x + r * 0.25, y - r * 0.3),
                (x + r, y),
                (x + r * 0.25, y + r * 0.3),
                (x, y + r * 1.4),
                (x - r * 0.25, y + r * 0.3),
                (x - r, y),
                (x - r * 0.25, y - r * 0.3),
            ],
        )?;
    }
    oval(fur, 240., 467., 276., 330.)?;
    pen.save()?;
    pen.rectangle(0., 380., 480., 100.);
    pen.clip();
    oval(0xf35d3f, 240., 467., 276., 330.)?;
    ellipse(240., 467., 276., 330.)?;
    pen.clip();
    ink(cream);
    for y in [399., 435., 471.] {
        pen.rectangle(0., y, 480., 12.);
        pen.fill()?;
    }
    pen.restore()?;
    polygon(fur, &[(95., 213.), (117., 66.), (224., 147.)])?;
    polygon(fur, &[(256., 147.), (363., 66.), (385., 213.)])?;
    polygon(peach, &[(122., 172.), (133., 106.), (188., 148.)])?;
    polygon(peach, &[(292., 148.), (347., 106.), (358., 172.)])?;
    oval(fur, 240., 240., 319., 239.)?;
    pen.set_line_cap(cairo::LineCap::Round);
    pen.set_line_width(4.);
    for sign in [-1., 1.] {
        ink(fur);
        for slope in [-1., 0., 1.] {
            pen.move_to(240. + sign * 115., 282. + slope * 11.);
            pen.line_to(240. + sign * 200., 284. + slope * 31.);
            pen.stroke()?;
        }
        let x = 240. + sign * 70.;
        oval(mint, x, 232., 122., 122.)?;
        oval(fur, x, 232., 105., 105.)?;
        oval(cream, x, 232., 87., 87.)?;
        oval(fur, x + 7., 226., 38., 72.)?;
        oval(0xffffff, x + 13., 208., 12., 12.)?;
    }
    ink(mint);
    pen.rectangle(228., 226., 24., 9.);
    pen.fill()?;
    polygon(peach, &[(224., 275.), (256., 275.), (240., 292.)])?;
    ink(cream);
    for x in [227., 253.] {
        pen.arc(x, 293., 13., 0., PI);
        pen.stroke()?;
    }
    Ok(())
}
