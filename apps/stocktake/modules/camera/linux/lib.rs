use super::api::{
    camera_box::{Events, Implementation, Props},
    Presentations, RequestCamera, RequestCameraArgs,
};
use exact_linux::desktop::{
    camera::{Mode, Stream, Update},
    views::gtk::{self, accessible::Property, prelude::*},
};

pub struct Presenter;

impl Presentations for Presenter {
    fn request_camera(_: &str, _: RequestCameraArgs) -> Result<RequestCamera<bool>, String> {
        Ok(RequestCamera(|granted| granted))
    }
}

pub struct CameraBox {
    picture: gtk::Picture,
    _stream: Stream,
}

impl Implementation for CameraBox {
    fn new(events: Events) -> Self {
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.update_property(&[Property::Label("Product scanner")]);
        let view = picture.clone();
        let stream = events.camera(Mode::Scan, move |events, update| match update {
            Update::Frame(texture) => view.set_paintable(Some(&texture)),
            Update::Barcode(code) => events.emit_scanned(code),
            Update::Unavailable => events.emit_unavailable("Camera unavailable".into()),
        });
        Self {
            picture,
            _stream: stream,
        }
    }

    fn widget(&self) -> gtk::Widget {
        self.picture.clone().upcast()
    }

    fn update(&mut self, _: Props) {}
}
