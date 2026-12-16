//! GStreamer owns capture and decoding on a worker. GTK owns the displayed texture.
use super::{Mode, Update};
use futures_channel::mpsc::{channel, Receiver, Sender};
use gstreamer::{self as gst, prelude::*};
use gtk4::{gdk, glib};
use std::{
    os::fd::{AsRawFd, OwnedFd},
    time::{Duration, Instant},
};

pub(super) enum Item {
    Frame {
        width: i32,
        height: i32,
        rgba: Vec<u8>,
    },
    Barcode(String),
}

impl Item {
    pub fn update(self) -> Update {
        match self {
            Self::Barcode(value) => Update::Barcode(value),
            Self::Frame {
                width,
                height,
                rgba,
            } => Update::Frame(gdk::MemoryTexture::new(
                width,
                height,
                gdk::MemoryFormat::R8g8b8a8,
                &glib::Bytes::from_owned(rgba),
                width as usize * 4,
            )),
        }
    }
}

pub(super) fn open(fd: OwnedFd, mode: Mode) -> Receiver<Item> {
    // One pending preview. A separate sender reserves room for the final scan.
    let (mut frames, rx) = channel(0);
    let mut result = frames.clone();
    let _ = std::thread::Builder::new()
        .name("camera".into())
        .spawn(move || {
            if let Some(code) = capture(fd, mode, &mut frames) {
                let _ = result.try_send(Item::Barcode(code));
            }
        });
    rx
}

struct Pipeline(gst::Pipeline);

impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.0.set_state(gst::State::Null);
    }
}

fn capture(fd: OwnedFd, mode: Mode, frames: &mut Sender<Item>) -> Option<String> {
    gst::init().ok()?;
    if frames.is_closed() {
        return None;
    }
    let reader = match mode {
        Mode::Scan => "zbar message=true ! videoconvert !",
        Mode::Preview => "",
    };
    // pipewiresrc duplicates the portal descriptor when the source connects.
    // Keep our copy open until the pipeline has stopped.
    let pipeline = Pipeline(
        gst::parse::launch(&format!(
            "pipewiresrc fd={} always-copy=true ! video/x-raw;image/jpeg ! decodebin ! videoconvert ! {reader} \
         video/x-raw,format=RGBA,width=[1,3840],height=[1,2160] ! \
         appsink name=preview sync=false max-buffers=1 drop=true wait-on-eos=false",
            fd.as_raw_fd(),
        ))
        .ok()?
        .downcast::<gst::Pipeline>()
        .ok()?,
    );
    let sink = pipeline
        .0
        .by_name("preview")?
        .downcast::<gstreamer_app::AppSink>()
        .ok()?;
    let bus = pipeline.0.bus()?;
    pipeline.0.set_state(gst::State::Playing).ok()?;
    let mut last = Instant::now();
    while !frames.is_closed() {
        let sample = sink.try_pull_sample(gst::ClockTime::from_mseconds(100));
        for message in bus.iter() {
            match message.view() {
                gst::MessageView::Error(_) | gst::MessageView::Eos(_) => return None,
                gst::MessageView::Element(element) => {
                    if let Some(barcode) = element.structure().filter(|s| s.name() == "barcode") {
                        if let Ok(code) = barcode.get::<String>("symbol") {
                            return Some(code);
                        }
                    }
                }
                _ => {}
            }
        }
        if let Some(sample) = sample {
            last = Instant::now();
            let _ = frames.try_send(preview(&sample)?);
        } else if last.elapsed() >= Duration::from_secs(10) {
            break;
        }
    }
    None
}

fn preview(sample: &gst::Sample) -> Option<Item> {
    let caps = sample.caps()?.structure(0)?;
    let width = caps.get::<i32>("width").ok()?;
    let height = caps.get::<i32>("height").ok()?;
    let bytes = sample.buffer()?.map_readable().ok()?;
    if !(1..=3840).contains(&width)
        || !(1..=2160).contains(&height)
        || bytes.len() != (width * height * 4) as usize
    {
        return None;
    }
    Some(Item::Frame {
        width,
        height,
        rgba: bytes.to_vec(),
    })
}
