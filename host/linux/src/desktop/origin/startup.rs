//! Only a refused device start can be retried. Ready transfers ownership to the running session.
use super::*;
use exact_origin_start::{Retry, StartRefused, Why};
use exact_partition_writer::Refused;
use exact_store_api::Refusal;
use std::path::PathBuf;

pub struct Prompt {
    pub id: u64,
    pub message: String,
}

impl Prompt {
    pub async fn retry(&self, window: &Window, closing: impl std::future::Future + Unpin) -> bool {
        let dialog = gtk4::AlertDialog::builder()
            .message("Collection unavailable")
            .detail(&self.message)
            .buttons(["Close", "Retry"])
            .cancel_button(0)
            .default_button(0)
            .build();
        let cancel = gtk4::gio::Cancellable::new();
        let (reply, choice) = futures_channel::oneshot::channel();
        dialog.choose(Some(window), Some(&cancel), move |result| {
            let _ = reply.send(matches!(result, Ok(1)));
        });
        match select(closing, choice).await {
            Either::Right((retry, _)) => retry.unwrap_or(false),
            Either::Left((_, choice)) => {
                // GTK must finish dismissing the dialog before we destroy its parent.
                cancel.cancel();
                let _ = choice.await;
                false
            }
        }
    }
}

// The worker and its poster share this callback. Its last drop follows release of the
// directory, even if the start timed out and detached the worker.
struct Notify(Sender<Action>);

impl Notify {
    fn wake(&self) {
        let _ = self.0.send(Action::Wake);
    }
}

impl Drop for Notify {
    fn drop(&mut self) {
        let _ = self.0.send(Action::WriterReleased);
    }
}

pub(super) struct Startup<'a> {
    channels: &'a worker::Channels,
    pub size: (u32, u32),
    grace: Option<Duration>,
    prompt: u64,
}

impl<'a> Startup<'a> {
    pub fn new(channels: &'a worker::Channels, size: (u32, u32)) -> Self {
        Self {
            channels,
            size,
            grace: Some(Duration::from_millis(150)),
            prompt: 0,
        }
    }

    pub fn connect(
        &mut self,
        app: &api::App,
        mut envelope: exact_plan::collection::CollectionPlan,
        path: PathBuf,
        font: text::Font,
        dev: bool,
    ) -> Result<Option<Started<Local>>, String> {
        let font = Rc::new(font);
        loop {
            let partition = collection_partition(&app.id, &envelope.declaration().name);
            let collection = CollectionLinks::for_admitted_plan(&envelope);
            let writer = if collection.has_projected_order() {
                ProjectedOrigin::LINKS
            } else {
                None
            };
            let notify = Notify(self.channels.input.clone());
            let font = font.clone();
            let size = self.size;
            let start = exact_origin_start::start_admitted(
                envelope,
                ProductLinks { collection, writer },
                path.clone(),
                move || NativeDirectory::new(partition, Default::default()),
                exact_engine_origin::descriptor,
                LIMIT,
                move || notify.wake(),
                move |launch, selection| {
                    Collecting::from_styled_selection(
                        selection,
                        1,
                        Box::new(font.measurer()),
                        viewport(size),
                        api::desktop_links(),
                        Origin {
                            app_id: launch.app_id,
                            epoch: launch.epoch,
                            draws: Draws::Live(Box::new(draw)),
                        },
                    )
                    .map(Local)
                },
            );
            let why = match start {
                Err(why) => why,
                Ok(mut start) => loop {
                    if matches!(self.receive(Some(start.deadline()))?, Some(Action::End)) {
                        return Ok(None);
                    }
                    start = match start.pump() {
                        Progress::Waiting(next) => next,
                        Progress::Ready(session) => return Ok(Some(session)),
                        Progress::Refused(why) => break why,
                    };
                },
            };
            if !self.recover(why, dev)? {
                return Ok(None);
            }
            // Replay the admitted bytes even if an update replaced the package on disk.
            let Some(api::Payload::Device(bytes)) = &app.payload else {
                return Err("Missing device collection".into());
            };
            envelope = api::origin::plan(bytes)?;
        }
    }

    fn receive(&mut self, deadline: Option<Instant>) -> Result<Option<Action>, String> {
        let events = &self.channels.events;
        let action = match deadline {
            Some(at) if Instant::now() >= at => return Ok(None),
            Some(at) => match events.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(action) => action,
                Err(RecvTimeoutError::Timeout) => return Ok(None),
                Err(RecvTimeoutError::Disconnected) => Action::End,
            },
            None => events.recv().unwrap_or(Action::End),
        };
        self.resize(&action)?;
        Ok(Some(action))
    }

    fn resize(&mut self, action: &Action) -> Result<(), String> {
        if let Action::Size(w, h) = *action {
            self.size = worker::dimensions(w, h)?;
        }
        Ok(())
    }

    fn recover(&mut self, why: StartRefused, dev: bool) -> Result<bool, String> {
        if dev || why.retry() == Retry::Never {
            return Err(why.message());
        }
        let mut grace = match why.why {
            Why::Store(Refused::Store(Refusal::Busy)) => self.grace.take(),
            _ => None,
        };
        let mut released = false;
        loop {
            let deadline = grace.take().map(|delay| Instant::now() + delay);
            if deadline.is_none() {
                self.prompt += 1;
                let prompt = Prompt {
                    id: self.prompt,
                    message: why.message(),
                };
                let frame = Frame {
                    refusal: Some(Box::new(prompt)),
                    ..Default::default()
                };
                if self.channels.frames.unbounded_send(Ok(frame)).is_err() {
                    return Ok(false);
                }
            }
            loop {
                match self.receive(deadline)? {
                    Some(Action::End) => return Ok(false),
                    Some(Action::WriterReleased) => released = true,
                    Some(Action::Retry(id)) if deadline.is_none() && id == self.prompt => break,
                    None => break,
                    _ => {}
                }
            }
            if !released {
                // A stalled writer returns to the prompt. Never start a second one.
                let until = Instant::now() + LIMIT;
                while let Some(action) = self.receive(Some(until))? {
                    match action {
                        Action::End => return Ok(false),
                        Action::WriterReleased => {
                            released = true;
                            break;
                        }
                        _ => {}
                    }
                }
            }
            if released {
                break;
            }
        }
        // A close queued behind Retry wins before the next open.
        while let Ok(action) = self.channels.events.try_recv() {
            if matches!(action, Action::End) {
                return Ok(false);
            }
            self.resize(&action)?;
        }
        Ok(true)
    }
}

#[cfg(test)]
#[path = "startup_tests.rs"]
mod tests;
