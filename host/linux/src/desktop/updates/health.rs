//! One channel and one lease per launch. A retired window has no way to
//! confirm the boot of a later generation.
use super::*;
use exact_delivery::{host::STABILITY_MS, Error};
use futures_channel::oneshot;
use std::time::Duration;

type Close = UnboundedSender<Result<(), String>>;

pub(super) enum Event {
    #[cfg(feature = "signed-network")]
    Download(online::Completion),
    First(Instant, Close),
    Stable(Instant),
    End(Instant, bool),
}

pub(in super::super) struct Witness {
    events: Sender<Event>,
    #[cfg(all(feature = "vulkan-canvas", feature = "signed-network"))]
    pub(in crate::desktop) probe: Option<crate::live::Probe>,
    timer: Rc<Cell<Option<glib::JoinHandle<()>>>>,
}

impl Witness {
    #[cfg(all(feature = "vulkan-canvas", feature = "signed-network"))]
    pub(in crate::desktop) fn cancel_on_close(&self) -> impl FnOnce() + 'static {
        let timer = self.timer.clone();
        move || {
            if let Some(task) = timer.take() {
                task.abort()
            }
        }
    }
    pub(in super::super) fn painted(self, ground: &Ground, close: Close) {
        #[cfg(all(feature = "vulkan-canvas", feature = "signed-network"))]
        if let Some(p) = &self.probe {
            p.arm(close.clone());
        }
        let first = Instant::now();
        if self.events.send(Event::First(first, close)).is_err() {
            return;
        }
        let events = self.events;
        // A cold destination can leave the first drawing off screen
        // until the user returns to its parent.
        #[cfg(all(feature = "vulkan-canvas", feature = "signed-network"))]
        let ready = self.probe.as_ref().map(|probe| probe.when_ready());
        #[cfg(not(all(feature = "vulkan-canvas", feature = "signed-network")))]
        let ready = None;
        self.timer
            .set(Some(after_stability(ground, ready, move |at| {
                #[cfg(all(feature = "vulkan-canvas", feature = "signed-network"))]
                if self.probe.is_some_and(|p| !p.healthy()) {
                    return;
                }
                let _ = events.send(Event::Stable(at));
            })));
    }
}

pub(super) fn after_stability(
    ground: &Ground,
    ready: Option<oneshot::Receiver<()>>,
    report: impl FnOnce(Instant) + 'static,
) -> glib::JoinHandle<()> {
    let weak = ground.downgrade();
    glib::spawn_future_local(async move {
        glib::timeout_future(Duration::from_millis(STABILITY_MS)).await;
        if let Some(ready) = ready {
            if ready.await.is_err() {
                return;
            }
        }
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
    #[cfg(feature = "signed-network")] mut origin: Option<(&Installation, Sender<Event>)>,
) -> Result<(), String> {
    let mut pixel = None;
    let mut close = None;
    let mut retired = false;
    #[cfg(feature = "signed-network")]
    let mut checks = online::Checks::default();
    #[cfg(feature = "signed-network")]
    let mut healthy = false;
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
                let result = session.mark_first_pixel(0);
                #[cfg(feature = "signed-network")]
                if result.is_ok() {
                    if let Some((app, send)) = origin.take() {
                        checks.start(app, session.active_release(), move |v| {
                            let _ = send.send(Event::Download(v));
                        });
                    }
                }
                result
            }
            Event::Stable(now) => {
                let Some(start) = pixel else { continue };
                let ms = now.duration_since(start).as_millis() as u64;
                let result = session.mark_healthy(ms);
                #[cfg(feature = "signed-network")]
                if result.is_ok() {
                    healthy = true;
                    checks.publish(true);
                }
                result
            }
            #[cfg(feature = "signed-network")]
            Event::Download(response) => {
                if checks.receive(response) {
                    checks.publish(healthy);
                }
                continue;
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
        let entry = self.entry.clone();
        self.observed(Self::load, |content, witness| {
            facts::show(
                content.app,
                content.plan,
                content.catalogue,
                (),
                Some(content.facts),
                Options {
                    entry,
                    witness,
                    ..Default::default()
                },
            )
        })
    }

    pub(super) fn observed<T: Send + 'static>(
        self,
        load: impl FnOnce(&Self, &HostSession) -> Result<T, String> + Send + 'static,
        show: impl FnOnce(T, Option<Witness>) -> Result<(), String>,
    ) -> Result<(), String> {
        gtk4::init().map_err(detail)?;
        let (send, ready) = oneshot::channel();
        let (events, rx) = mpsc::channel();
        #[cfg(feature = "signed-network")]
        let notify = self.online.then(|| events.clone());
        let owner = thread::spawn(move || {
            let mut session = self.launch()?;
            let content = match load(&self, &session) {
                Ok(content) => content,
                Err(e) => {
                    session.mark_abnormal_exit(0).map_err(detail)?;
                    return Err(e);
                }
            };
            let leased = session.boot_id().is_some();
            #[cfg(feature = "signed-network")]
            let leased = leased || self.online;
            send.send((content, leased))
                .map_err(|_| "Linux signed window was closed")?;
            observe(
                &mut session,
                rx,
                #[cfg(feature = "signed-network")]
                notify.map(|tx| (&self, tx)),
            )
        });
        let result = match glib::MainContext::default().block_on(ready) {
            Err(_) => Err("Linux signed launch was interrupted".into()),
            Ok((content, leased)) => {
                let timer = Rc::new(Cell::new(None));
                let witness = leased.then(|| Witness {
                    events: events.clone(),
                    #[cfg(all(feature = "vulkan-canvas", feature = "signed-network"))]
                    probe: None,
                    timer: timer.clone(),
                });
                let result = show(content, witness);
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
