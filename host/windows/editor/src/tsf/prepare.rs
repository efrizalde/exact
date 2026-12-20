// Attach every effect before measurement. Adding a brush later
// makes DirectWrite measure the paragraph again on the window thread.
use super::Decoration;
use ropey::Rope;
use std::{
    cell::{Cell, RefCell},
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::{channel, Receiver, Sender, TryRecvError},
        Arc,
    },
    thread::{self, JoinHandle},
};
use windows::Win32::{
    Foundation::*,
    Graphics::{Direct2D::ID2D1SolidColorBrush, DirectWrite::*, Gdi::InvalidateRect},
    UI::TextServices::TS_E_NOLAYOUT,
};
use windows_core::{Interface, Result};

pub(super) const SAVED_UNITS: usize = 131_072;

pub(super) type Effect = (Decoration, ID2D1SolidColorBrush);
pub(super) type Effects = Option<Arc<[Effect]>>;
type Shape = (IDWriteTextLayout, f32, Effects);

pub(super) fn layout(
    factory: &IDWriteFactory,
    format: &IDWriteTextFormat,
    width: f32,
    text: &[u16],
    effects: Effects,
    interactive: bool,
    stop: Option<&Arc<AtomicBool>>,
    spacing: f32,
) -> Result<Shape> {
    let boundary = |i| i <= text.len() && !matches!(text.get(i), Some(0xdc00..=0xdfff));
    unsafe {
        let layout = factory.CreateTextLayout(text, format, width, f32::MAX)?;
        if spacing != 0. && !text.is_empty() {
            // Authored letter-spacing: extra advance after each
            // glyph cluster, as in CSS.
            layout.cast::<IDWriteTextLayout1>()?.SetCharacterSpacing(
                0.,
                spacing,
                0.,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: text.len() as u32,
                },
            )?;
        }
        for (span, brush) in effects.as_deref().unwrap_or_default() {
            if span.range.is_empty() || !boundary(span.range.start) || !boundary(span.range.end) {
                return Err(E_INVALIDARG.into());
            }
            let range = DWRITE_TEXT_RANGE {
                startPosition: span.range.start as u32,
                length: span.range.len() as u32,
            };
            layout.SetDrawingEffect(brush, range)?;
            if span.bold {
                layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range)?;
            }
            if span.strike {
                layout.SetStrikethrough(true, range)?;
            }
            if span.italic {
                layout.SetFontStyle(DWRITE_FONT_STYLE_ITALIC, range)?;
            }
        }
        let sample = if interactive { text } else { &[] };
        let metrics = super::fallback::measure(factory, &layout, sample, stop)?;
        (metrics.height > 0.)
            .then_some((layout, metrics.height, effects))
            .ok_or_else(|| E_INVALIDARG.into())
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Key {
    pub revision: u64,
    pub font_epoch: u64,
    pub dpi: u32,
    pub wrap_width: Option<f32>,
}

#[derive(Clone)]
pub(super) struct Request {
    pub key: Key,
    pub number: usize,
    pub text: Rope,
    pub format: IDWriteTextFormat,
    pub spacing: f32,
    pub effects: Effects,
}

impl Request {
    fn matches(&self, other: &Self) -> bool {
        fn styles(effects: &Effects) -> impl Iterator<Item = &Decoration> {
            effects.iter().flat_map(|list| list.iter().map(|e| &e.0))
        }
        (self.text.is_instance(&other.text) || self.text == other.text)
            && styles(&self.effects).eq(styles(&other.effects))
    }

    fn shape(&self, factory: &IDWriteFactory, stop: Option<&Arc<AtomicBool>>) -> Result<Shape> {
        let mut text = Vec::with_capacity(self.text.len_utf16_cu());
        for chunk in self.text.chunks() {
            if stop.is_some_and(|flag| flag.load(Relaxed)) {
                return Err(E_ABORT.into());
            }
            text.extend(chunk.encode_utf16());
        }
        layout(
            factory,
            &self.format,
            self.key.wrap_width.unwrap_or(f32::MAX),
            &text,
            self.effects.clone(),
            true,
            stop,
            self.spacing,
        )
    }
}

type Work = (Request, Arc<AtomicBool>);

struct Worker {
    request: Sender<Work>,
    replies: Receiver<Result<Shape>>,
    thread: JoinHandle<()>,
    busy: Option<Work>,
    ready: Vec<(Request, Shape)>,
}

impl Worker {
    fn start(hwnd: HWND, factory: IDWriteFactory) -> Result<Self> {
        let (request, jobs) = channel::<Work>();
        let (reply, replies) = channel();
        let window = hwnd.0 as usize;
        let thread = thread::Builder::new()
            .spawn(move || {
                for (job, stop) in jobs {
                    let result = job.shape(&factory, Some(&stop));
                    if reply.send(result).is_err() {
                        break;
                    }
                    unsafe {
                        let _ = InvalidateRect(Some(HWND(window as *mut _)), None, false);
                    }
                }
            })
            .map_err(|_| E_FAIL)?;
        Ok(Self {
            request,
            replies,
            thread,
            busy: None,
            ready: Vec::new(),
        })
    }

    fn collect(&mut self, current: Option<&Request>) -> Result<()> {
        let mut spare = false;
        let mut keep = |job: &mut Request, can_spare: bool| {
            let Some(current) = current else {
                return false;
            };
            let (key, number) = (current.key, current.number);
            if job.key == key {
                return true;
            }
            let same_view = Key {
                revision: key.revision,
                ..job.key
            };
            if same_view != key {
                return false;
            }
            if job.matches(current) {
                job.key = key;
                job.number = number;
                return true;
            }
            // We visit the caret first. The paragraph number can suggest
            // a neighbor to keep, but only identical text can use it.
            if can_spare && !spare && job.number != number && job.text.len_utf16_cu() <= SAVED_UNITS
            {
                spare = true;
                return true;
            }
            false
        };
        self.ready.retain_mut(|(job, ..)| keep(job, true));
        if let Some((mut job, stop)) = self.busy.take() {
            match self.replies.try_recv() {
                Ok(result) => {
                    // Undo can restore the text after we asked DirectWrite to stop.
                    if !stop.load(Relaxed) && keep(&mut job, result.is_ok()) {
                        self.ready.push((job, result?));
                    }
                }
                Err(TryRecvError::Empty) => {
                    if !stop.load(Relaxed) && !keep(&mut job, true) {
                        stop.store(true, Relaxed);
                    }
                    self.busy = Some((job, stop));
                }
                Err(TryRecvError::Disconnected) => return Err(E_FAIL.into()),
            }
        }
        Ok(())
    }
}

pub(super) struct Preparation {
    pub hwnd: HWND,
    worker: RefCell<Option<Worker>>,
    requested: Cell<Option<Key>>,
}

impl Drop for Preparation {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            // Stop notifications before the field's HWND can be recycled.
            if let Some((_, stop)) = worker.busy {
                stop.store(true, Relaxed);
            }
            drop(worker.request);
            let _ = worker.thread.join();
        }
    }
}

impl Preparation {
    pub fn new(hwnd: HWND) -> Self {
        Self {
            hwnd,
            worker: RefCell::default(),
            requested: Cell::default(),
        }
    }

    pub fn paragraph(
        &self,
        job: Request,
        factory: &IDWriteFactory,
        queued_span: Option<usize>,
    ) -> Result<Shape> {
        let key = job.key;
        let mut slot = self.worker.borrow_mut();
        if let Some(worker) = slot.as_mut() {
            worker.collect(Some(&job))?;
            if let Some((_, shape)) = worker.ready.iter().find(|(ready, _)| ready.matches(&job)) {
                return Ok(shape.clone());
            }
            // A jump can change the destination without changing the revision.
            // Leave finished replies and possible neighbors available.
            if let (Some(span), Some((pending, stop))) = (queued_span, &worker.busy) {
                if pending.key == key
                    && pending.number.abs_diff(job.number) > span
                    && !pending.matches(&job)
                {
                    stop.store(true, Relaxed);
                }
            }
        }
        // A paste and the next keystroke can arrive in one input burst.
        // Let the update region collect them before submitting the job.
        if queued_span.is_some() && self.requested.replace(Some(key)) != Some(key) {
            drop(slot);
            unsafe { InvalidateRect(Some(self.hwnd), None, false).ok()? };
            return Err(TS_E_NOLAYOUT.into());
        }
        if queued_span.is_none() {
            drop(slot);
            return job.shape(factory, None);
        }
        // The next paint reads the latest edit. Never queue obsolete copies.
        let worker = match slot.as_mut() {
            Some(worker) if worker.busy.is_some() => return Err(TS_E_NOLAYOUT.into()),
            Some(worker) => worker,
            None => slot.insert(Worker::start(self.hwnd, factory.clone())?),
        };
        let work = (job, Arc::new(AtomicBool::new(false)));
        worker.request.send(work.clone()).map_err(|_| E_FAIL)?;
        worker.busy = Some(work);
        Err(TS_E_NOLAYOUT.into())
    }

    pub fn finished(&self) -> Result<()> {
        self.requested.take();
        if let Some(worker) = self.worker.borrow_mut().as_mut() {
            worker.collect(None)?;
        }
        Ok(())
    }
}
