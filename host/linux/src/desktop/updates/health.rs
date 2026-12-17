//! One channel and one lease per launch. A retired window has no way to
//! confirm the boot of a later generation.
use super::*;
use exact_delivery::{host::STABILITY_MS, Error};
use futures_channel::oneshot;
use std::time::Duration;

type Close = UnboundedSender<Result<(), String>>;

pub(super) enum Event {
    First(Instant, Close),
    Stable(Instant),
    End(Instant, bool),
}

pub(in super::super) struct Witness {
    events: Sender<Event>,
    timer: Rc<Cell<Option<glib::JoinHandle<()>>>>,
}

impl Witness {
    pub(in super::super) fn painted(self, ground: &Ground, close: Close) {
        let first = Instant::now();
        if self.events.send(Event::First(first, close)).is_err() {
            return;
        }
        let events = self.events;
        self.timer.set(Some(after_stability(ground, move |at| {
            let _ = events.send(Event::Stable(at));
        })));
    }
}

pub(super) fn after_stability(
    ground: &Ground,
    report: impl FnOnce(Instant) + 'static,
) -> glib::JoinHandle<()> {
    let weak = ground.downgrade();
    glib::spawn_future_local(async move {
        glib::timeout_future(Duration::from_millis(STABILITY_MS)).await;
        let Some(ground) = weak.upgrade() else { return };
        while !ground.is_mapped() {
            let (tx, rx) = oneshot::channel();
            let tx = Cell::new(Some(tx));
            let handler = ground.connect_map(move |_| {
                if let Some(send) = tx.take() {
                    let _ = send.send(());
                }
            });
            let _ = rx.await;
            ground.disconnect(handler);
        }
        report(Instant::now());
    })
}

pub(super) fn observe(
    session: &mut HostSession,
    events: mpsc::Receiver<Event>,
) -> Result<(), String> {
    let mut pixel = None;
    let mut close = None;
    let mut retired = session.boot_id().is_none();
    while let Ok(event) = events.recv() {
        if let Event::End(at, clean) = event {
            if retired {
                return Ok(());
            }
            let result = if clean {
                session.mark_clean_exit()
            } else if let Some(start) = pixel {
                let ms = at.duration_since(start).as_millis() as u64;
                if ms < STABILITY_MS {
                    session.report_unhealthy("presentation", ms).map(|_| ())
                } else {
                    session.mark_abnormal_exit(ms)
                }
            } else {
                session.mark_abnormal_exit(0)
            };
            return match result {
                Ok(()) | Err(Error::StaleBoot) => Ok(()),
                Err(e) => Err(detail(e)),
            };
        }
        if retired {
            continue;
        }
        let result = match event {
            Event::First(now, signal) if pixel.is_none() => {
                close = Some(signal);
                pixel = Some(now);
                session.mark_first_pixel(0)
            }
            Event::Stable(now) => {
                let Some(start) = pixel else { continue };
                let ms = now.duration_since(start).as_millis() as u64;
                session.mark_healthy(ms)
            }
            _ => continue,
        };
        match result {
            Ok(()) => (),
            Err(Error::StaleBoot) => retired = true,
            Err(e) => {
                if let Some(tx) = close.take() {
                    let _ = tx.unbounded_send(Err(detail(&e)));
                }
                // Retain the selected generation until the app has stopped.
                for event in events {
                    if matches!(event, Event::End(..)) {
                        break;
                    }
                }
                return Err(detail(e));
            }
        }
    }
    Err("Linux signed window ended without a close result".into())
}

impl Installation {
    /// Open one selected generation, retaining the read pin until GTK and
    /// the app worker have closed. Run on the main thread.
    pub fn run(self) -> Result<(), String> {
        #[cfg(feature = "signed-live")]
        if self.presenter == api::Provider::Live {
            return self.run_live();
        }
        gtk4::init().map_err(detail)?;
        let (send, ready) = oneshot::channel();
        let (events, rx) = mpsc::channel();
        let owner = thread::spawn(move || {
            let mut session = self.launch()?;
            let content = match self.load(&session) {
                Ok(content) => content,
                Err(e) => {
                    session.mark_abnormal_exit(0).map_err(detail)?;
                    return Err(e);
                }
            };
            let leased = session.boot_id().is_some();
            send.send((content, leased))
                .map_err(|_| "Linux signed window was closed")?;
            observe(&mut session, rx)
        });
        let result = match glib::MainContext::default().block_on(ready) {
            Err(_) => Err("Linux signed launch was interrupted".into()),
            Ok((content, leased)) => {
                let timer = Rc::new(Cell::new(None));
                let witness = leased.then(|| Witness {
                    events: events.clone(),
                    timer: timer.clone(),
                });
                let result = facts::show(
                    content.app,
                    content.plan,
                    content.catalogue,
                    (),
                    Some(content.facts),
                    Options {
                        witness,
                        ..Default::default()
                    },
                );
                if let Some(task) = timer.take() {
                    task.abort();
                }
                let _ = events.send(Event::End(Instant::now(), result.is_ok()));
                result
            }
        };
        owner.join().map_err(|_| "Linux delivery worker failed")??;
        result
    }
}
