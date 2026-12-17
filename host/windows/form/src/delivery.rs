use exact_windows_editor::Edit;
use std::collections::VecDeque;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};

const BACKLOG: usize = 16_384;
const TEXT_LIMIT: usize = 16 << 20;
const EVENT_CAPACITY: usize = 256;
pub(crate) const TURN: usize = 64;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Viewport {
    pub pixels: (i32, i32),
    pub dpi: u32,
    pub text_scale: f32,
    pub offset: i32,
    #[cfg(windows)]
    pub contrast: Option<exact_windows_editor::tsf::Contrast>,
}

pub(crate) enum Event {
    Edit(Edit),
    Submit {
        field: exact_windows_editor::Field,
        displayed: u64,
        revision: u64,
    },
    Press {
        button: exact_windows_form::ButtonId,
        displayed: u64,
    },
    Back,
    Paint(Viewport),
    Close,
}

impl Event {
    fn bytes(&self) -> usize {
        match self {
            Self::Edit(edit) => edit.inserted.capacity(),
            _ => 0,
        }
    }
}

pub(crate) struct Queue {
    tx: SyncSender<Event>,
    waiting: VecDeque<Event>,
    bytes: usize,
}

impl Queue {
    pub fn channel() -> (Self, Receiver<Event>) {
        let (tx, rx) = sync_channel(EVENT_CAPACITY);
        (
            Self {
                tx,
                waiting: VecDeque::new(),
                bytes: 0,
            },
            rx,
        )
    }

    fn offer(&self, event: Event) -> Result<Option<Event>, &'static str> {
        match self.tx.try_send(event) {
            Ok(()) => Ok(None),
            Err(TrySendError::Full(event)) => Ok(Some(event)),
            Err(TrySendError::Disconnected(_)) => Err("Form engine disconnected"),
        }
    }

    pub fn post(&mut self, mut event: Event) -> Result<(), &'static str> {
        if self.waiting.is_empty() {
            event = match self.offer(event)? {
                None => return Ok(()),
                Some(unsent) => unsent,
            };
        }
        // The window stops posting after Close. Reserve its slot even at the limit.
        if (!matches!(event, Event::Close) && self.waiting.len() >= BACKLOG - 1)
            || event.bytes() > TEXT_LIMIT - self.bytes
        {
            return Err("Form input backlog full");
        }
        self.bytes += event.bytes();
        self.waiting.push_back(event);
        Ok(())
    }

    // Each engine turn publishes a reply, even if the presenter skipped the copy.
    pub fn ready(&mut self) -> Result<(), &'static str> {
        for _ in 0..TURN {
            let Some(event) = self.waiting.pop_front() else {
                break;
            };
            let bytes = event.bytes();
            if let Some(event) = self.offer(event)? {
                self.waiting.push_front(event);
                break;
            }
            self.bytes -= bytes;
            if self.waiting.is_empty() {
                self.waiting = VecDeque::new();
                break;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../tests/desktop/delivery.rs"]
mod tests;
