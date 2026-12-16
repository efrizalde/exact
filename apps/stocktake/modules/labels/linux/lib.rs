use super::api::item_label::{Events, Implementation, Props};
use exact_linux::desktop::views::{
    gtk::{self, accessible::Property, prelude::*, DrawingArea, Widget},
    qrcodegen::{QrCode, QrCodeEcc},
};

pub struct ItemLabel {
    area: DrawingArea,
    code: String,
}

impl Implementation for ItemLabel {
    fn new(_: Events) -> Self {
        let area = DrawingArea::new();
        area.set_accessible_role(gtk::AccessibleRole::Img);
        Self {
            area,
            code: String::new(),
        }
    }

    fn widget(&self) -> Widget {
        self.area.clone().upcast()
    }

    fn update(&mut self, props: Props) {
        if self.code == props.code {
            return;
        }
        self.code = props.code;
        let label = format!("Product code {}", self.code);
        self.area.update_property(&[Property::Label(&label)]);
        let qr = QrCode::encode_text(&self.code, QrCodeEcc::Medium).ok();
        self.area.set_draw_func(move |_, cr, width, height| {
            cr.set_source_rgb(1., 1., 1.);
            let _ = cr.paint();
            let Some(qr) = &qr else { return };
            // Leave four clear modules on every side and keep edges on whole pixels.
            let n = qr.size();
            let step = width.min(height) / (n + 8);
            if step < 1 {
                return;
            }
            let left = (width - n * step) / 2;
            let top = (height - n * step) / 2;
            cr.set_source_rgb(0., 0., 0.);
            for y in 0..n {
                for x in 0..n {
                    if qr.get_module(x, y) {
                        cr.rectangle(
                            (left + x * step).into(),
                            (top + y * step).into(),
                            step.into(),
                            step.into(),
                        );
                    }
                }
            }
            let _ = cr.fill();
        });
        self.area.queue_draw();
    }
}
