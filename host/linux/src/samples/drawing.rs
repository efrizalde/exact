//! Vector geometry and positioned text from the shared SDUI renderer.
use exact_sdui_host::{decode_sdv1, ChartVectorLowering, SDV1_FLAG_BOLD, SDV1_FLAG_CENTERED};
use exact_vector::record::{decode_runtime, Record};
use gtk4::{accessible::Property, pango, prelude::*, DrawingArea, Label};
use std::{cell::RefCell, rc::Rc, sync::Arc};

use super::region::{column, label};
use exact_linux::desktop::draw_static;

fn record(bytes: &[u8]) -> Result<Arc<Record>, String> {
    let r = decode_runtime(bytes)?;
    if !r.rows.is_empty() {
        return Err("unbound dynamic paint".into());
    }
    Ok(Arc::new(r))
}

fn canvas(title: &str, height: i32) -> DrawingArea {
    let area = DrawingArea::builder()
        .content_height(height)
        .hexpand(true)
        .build();
    area.set_accessible_role(gtk4::AccessibleRole::Img);
    area.update_property(&[Property::Label(title)]);
    area
}

pub fn leaf(bytes: &[u8], title: &str) -> Result<DrawingArea, String> {
    let scene = decode_sdv1(bytes).map_err(|e| format!("{e:?}"))?;
    let geometry = record(&scene.vector_wire)?;
    let w = f64::from(scene.width);
    let h = f64::from(scene.height);
    let area = canvas(title, ((h * 1.25).ceil() as i32).max(106));
    area.set_draw_func(move |area, cr, width, height| {
        let scale = (f64::from(width) / w).min(f64::from(height) / h).min(1.5);
        cr.translate(
            (f64::from(width) - scale * w) / 2.,
            (f64::from(height) - scale * h) / 2.,
        );
        cr.scale(scale, scale);
        cr.set_source_rgb(0.98, 0.986, 1.);
        cr.rectangle(0., 0., w, h);
        let _ = cr.fill();
        if draw_static(&geometry, area, cr, w, h).is_err() {
            return;
        }
        for run in &scene.runs {
            let text = area.create_pango_layout(Some(&run.text));
            let mut font = pango::FontDescription::from_string("Sans");
            font.set_absolute_size(f64::from(run.font_size_pt) * f64::from(pango::SCALE));
            if run.flags & SDV1_FLAG_BOLD != 0 {
                font.set_weight(pango::Weight::Bold);
            }
            text.set_font_description(Some(&font));
            let (tw, th) = text.pixel_size();
            let centered = run.flags & SDV1_FLAG_CENTERED != 0;
            let target = f64::from(run.width);
            let height = f64::from(run.height);
            let available = if centered {
                (target - 10.).max(1.)
            } else {
                target
            };
            let fit = (available / f64::from(tw.max(1))).clamp(0.01, 1.);
            let x = f64::from(run.x) + (target - fit * f64::from(tw)) / 2.;
            let y = f64::from(run.y) + (height - f64::from(th)) / 2.;
            // Flowchart edge labels occupy a single line over a connector.
            if centered && height < 2. * f64::from(run.font_size_pt) {
                cr.set_source_rgb(0.98, 0.986, 1.);
                cr.rectangle(x - 2., y, fit * f64::from(tw) + 4., f64::from(th));
                let _ = cr.fill();
            }
            cr.set_source_rgb(0.105, 0.17, 0.25);
            let _ = cr.save();
            cr.translate(x, y);
            cr.scale(fit, 1.);
            pangocairo::functions::show_layout(cr, &text);
            let _ = cr.restore();
        }
    });
    Ok(area)
}

pub const WIDTH: f32 = 640.;
pub const HEIGHT: f32 = 180.;

pub struct Chart {
    pub root: gtk4::Box,
    area: DrawingArea,
    readout: Label,
    data: Rc<RefCell<Option<ChartVectorLowering>>>,
}

impl Chart {
    pub fn new() -> Self {
        let root = column(6);
        let area = canvas("Chart", HEIGHT as i32);
        let readout = label("", "chart-value");
        let data = Rc::<RefCell<Option<ChartVectorLowering>>>::default();
        let motion = gtk4::EventControllerMotion::new();
        motion.connect_motion({
            let data = data.clone();
            let readout = readout.clone();
            move |motion, x, _| {
                let Some(widget) = motion.widget() else {
                    return;
                };
                let width = widget.width().max(1) as f32;
                if let Some(point) = data
                    .borrow()
                    .as_ref()
                    .and_then(|chart| chart.scrub_lookup(x as f32 * WIDTH / width))
                {
                    readout.set_text(&point.label);
                }
            }
        });
        area.add_controller(motion);
        root.append(&area);
        root.append(&readout);
        Self {
            root,
            area,
            readout,
            data,
        }
    }

    pub fn replace(&self, chart: ChartVectorLowering) -> Result<(), String> {
        let geometry = record(&chart.wire)?;
        let name = chart.legend.join(", ");
        let summary = match (chart.hit_targets.first(), chart.hit_targets.last()) {
            (Some(first), Some(last)) => {
                format!("{}    {}   →   {}", name, first.label, last.label)
            }
            _ => name,
        };
        self.readout.set_text(&summary);
        self.area.update_property(&[Property::Label(&summary)]);
        *self.data.borrow_mut() = Some(chart);
        self.area.set_draw_func(move |area, cr, w, h| {
            cr.scale(
                f64::from(w) / f64::from(WIDTH),
                f64::from(h) / f64::from(HEIGHT),
            );
            let _ = draw_static(&geometry, area, cr, WIDTH.into(), HEIGHT.into());
        });
        self.area.queue_draw();
        Ok(())
    }
}

/// Native illustration of the two arms and their path. No artifact is loaded.
pub fn preview() -> DrawingArea {
    let area = canvas("Static preview of a double pendulum and its orbit", 330);
    area.set_draw_func(|_, cr, w, h| {
        use std::f64::consts::TAU;

        cr.translate(f64::from(w) / 2., f64::from(h) / 2.);
        let scale = f64::from(w.min(h)) / 300.;
        cr.scale(scale, scale);
        cr.set_source_rgb(0.02, 0.045, 0.13);
        let _ = cr.paint();
        cr.set_line_width(1.);
        cr.set_source_rgba(0.5, 0.73, 0.96, 0.17);
        for r in [36., 68., 100., 132.] {
            cr.arc(0., 0., r, 0., TAU);
            let _ = cr.stroke();
        }
        let arms = |tick: f64| {
            let (a, b) = (1.25 + tick * 0.035).sin_cos();
            let (c, d) = (2.1 - tick * 0.055).sin_cos();
            let (x, y) = (68. * a, 68. * b);
            (x, y, x + 64. * c, y + 64. * d)
        };
        cr.set_line_width(1.8);
        for i in 0..300 {
            let (_, _, x, y) = arms(f64::from(i));
            let (_, _, x2, y2) = arms(f64::from(i + 1));
            cr.move_to(x, y);
            cr.line_to(x2, y2);
            cr.set_source_rgba(0.22, 0.74, 0.97, 0.08 + f64::from(i) / 330.);
            let _ = cr.stroke();
        }
        let (x, y, u, v) = arms(300.);
        cr.move_to(0., 0.);
        cr.line_to(x, y);
        cr.line_to(u, v);
        cr.set_source_rgb(0.89, 0.91, 0.94);
        let _ = cr.stroke();
        cr.arc(0., 0., 3., 0., TAU);
        let _ = cr.fill();
        cr.arc(x, y, 6., 0., TAU);
        cr.set_source_rgb(0.38, 0.65, 0.98);
        let _ = cr.fill();
        cr.arc(u, v, 6., 0., TAU);
        cr.set_source_rgb(0.96, 0.45, 0.71);
        let _ = cr.fill();
    });
    area
}
