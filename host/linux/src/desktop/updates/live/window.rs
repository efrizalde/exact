//! The freeze frame drains old GTK events before the worker swaps engines.
use super::*;

pub(in crate::desktop) struct Display {
    close: UnboundedSender<Result<(), String>>,
    cancelled: Arc<AtomicBool>,
    watch: Cell<Option<glib::JoinHandle<()>>>,
    pending: Cell<Option<(u64, Step)>>,
    timer: Cell<Option<glib::JoinHandle<()>>>,
}

impl Display {
    pub(in crate::desktop) fn new(
        cancelled: Arc<AtomicBool>,
        close: UnboundedSender<Result<(), String>>,
    ) -> Rc<Self> {
        Rc::new(Self {
            cancelled,
            close,
            watch: Cell::default(),
            pending: Cell::default(),
            timer: Cell::default(),
        })
    }

    pub(in crate::desktop) fn expired(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub(in crate::desktop) fn present(&self, frame: worker::Frame, state: &mut WindowState) {
        let id = frame.receipt.id;
        if let Some(task) = self.watch.take() {
            task.abort()
        }
        if frame.step != Step::None {
            self.pending.set(Some((frame.receipt.id, frame.step)));
            if frame.step == Step::Freeze {
                state.window.set_sensitive(false);
            }
        }
        if let Err(error) = state.present(frame) {
            eprintln!("GTK presentation failed. {error}");
            state.ground.imp().pending.take();
            let _ = state.input.send(Action::Live(Event::Failed(id)));
        }
    }

    // Start only when GTK has painted the input barrier. An occluded window
    // that has yet to paint cannot time out a handoff it has never begun.
    fn watch_worker(&self) {
        let close = self.close.clone();
        let cancelled = self.cancelled.clone();
        self.watch.set(Some(glib::spawn_future_local(async move {
            glib::timeout_future(Duration::from_secs(30)).await;
            cancelled.store(true, Ordering::Release);
            let _ = close.unbounded_send(Err(
                "The update stopped responding. Reopen the application.".into(),
            ));
        })));
    }

    pub(in crate::desktop) fn painted(&self, ground: &Ground, input: &Sender<Action>, id: u64) {
        let Some((receipt, step)) = self.pending.get() else {
            return;
        };
        if receipt != id {
            return;
        }
        self.pending.take();
        if step == Step::Freeze {
            self.watch_worker();
        }
        let _ = input.send(Action::Live(Event::Painted(step, id, Instant::now())));
        if matches!(step, Step::Replace | Step::Resume) {
            if let Some(window) = ground.root().and_downcast::<Window>() {
                window.set_sensitive(true);
            }
        }
        if !matches!(step, Step::Start | Step::Replace) {
            return;
        }
        self.cancel();
        let input = input.clone();
        self.timer
            .set(Some(health::after_stability(ground, None, move |at| {
                let _ = input.send(Action::Live(Event::Stable(id, at)));
            })));
    }

    fn cancel(&self) {
        if let Some(task) = self.timer.take() {
            task.abort();
        }
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        if let Some(task) = self.watch.take() {
            task.abort()
        }
        self.cancel()
    }
}
