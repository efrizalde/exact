//! The store retains both generations while GTK paints a new drawing plan.
use super::*;
use api::delivery::linked;
use exact_core_engine::CoreDrawing;
use std::sync::Mutex;

pub(in crate::desktop) trait Surface {
    fn engine(&mut self) -> &mut CoreDrawing;
    fn request(&mut self) -> Option<Request>;
    fn ready(&mut self) -> Result<bool, String>;
    fn observed(&self) -> bool;
    fn refuse(&mut self) -> Result<(), String>;
    fn restart_observation(&mut self);
    fn pump(&mut self) -> Result<(), String>;
}

type Drawing = Owner<(), ()>;

fn candidate(install: &Installation, generation: &Generation) -> Result<exact_plan::Plan, String> {
    let mut bytes = Vec::new();
    generation
        .open_asset(ASSET)
        .map_err(detail)?
        .take(BUNDLE_JSON_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(detail)?;
    if bytes.len() > BUNDLE_JSON_LIMIT {
        return Err("The signed drawing exceeds the package limit.".into());
    }
    Ok(install.drawing(&bytes)?.session.plan)
}

impl Drawing {
    fn update(&self, host: &mut impl Surface) -> Result<(), String> {
        if host.engine().set_delivery(self.facts.clone()) != Verdict::Accepted {
            return Err("Cannot update the drawing's delivery facts.".into());
        }
        host.pump()
    }

    fn show(&mut self, host: &mut impl Surface, id: Option<ReleaseId>) -> Result<(), String> {
        self.offer = id;
        if self.facts.staged != self.offer.is_some() {
            self.facts.staged = self.offer.is_some();
            self.update(host)?;
        }
        Ok(())
    }

    fn changed(&mut self, host: &mut impl Surface) -> Result<(), String> {
        self.first = None;
        self.stable = false;
        self.offer = None;
        self.check_pending = false;
        self.facts = self.install.release_facts(self.session.active_release());
        host.restart_observation();
        self.update(host)
    }
}

impl<B: Surface> Handoff<B> for Drawing {
    fn request(host: &mut B) -> Option<Request> {
        host.request()
    }

    fn ready(host: &mut B) -> Result<bool, String> {
        host.ready()
    }

    fn observed(host: &B) -> bool {
        host.observed()
    }

    fn check(&mut self, host: &mut B) -> Result<(), String> {
        if self.offer.is_some() {
            return Ok(());
        }
        self.check_pending = !self.stable;
        if self.stable {
            let offer = self
                .session
                .live_offer()
                .map_err(detail)?
                .and_then(|(id, generation)| {
                    let plan = candidate(&self.install, &generation).ok()?;
                    host.engine().prepare_presentation(plan).ok()?;
                    Some(id)
                });
            self.show(host, offer)?;
        }
        Ok(())
    }

    fn adopt(&mut self, host: &mut B) -> Result<bool, String> {
        let Some(id) = self.offer else {
            return Ok(false);
        };
        if !self.stable {
            self.show(host, None)?;
            return Ok(false);
        }
        let release = self.session.active_release();
        let mut edit = None;
        let claim = self
            .session
            .adopt_live_pinned(id, &mut edit, |generation, _| {
                let plan = candidate(&self.install, generation)
                    .map_err(|_| Error::Schema("Invalid signed drawing"))?;
                host.engine()
                    .prepare_presentation(plan)
                    .map(Some)
                    .map_err(|_| Error::Schema("Open the drawing on the next launch"))
            });
        let pin = match claim {
            Ok((_, pin)) => pin,
            Err(Error::StaleRelease | Error::Schema(_)) => {
                self.show(host, None)?;
                return Ok(false);
            }
            Err(e) => return Err(detail(e)),
        };
        self.retired = Some(Retired {
            host: (),
            app: (),
            release,
            facts: self.facts.clone(),
            _pin: pin,
        });
        self.first = None;
        self.stable = false;
        if let Err(e) = host
            .engine()
            .apply_presentation(edit.ok_or("No prepared drawing")?)
        {
            if self.recover(host, Instant::now())? {
                return Ok(true);
            }
            return Err(e);
        }
        self.changed(host)?;
        Ok(true)
    }

    fn recover(&mut self, host: &mut B, at: Instant) -> Result<bool, String> {
        let Some(old) = self.retired.take() else {
            return Ok(false);
        };
        let ms = self
            .first
            .map_or(0, |(_, start)| at.duration_since(start).as_millis() as u64);
        if ms >= STABILITY_MS {
            return Ok(false);
        }
        let release = self
            .session
            .report_unhealthy("presentation", ms)
            .map_err(detail)?;
        if release != old.release {
            return Err("Reopen the drawing to load the selected recovery release.".into());
        }
        host.refuse()?;
        let plan = candidate(&self.install, &old._pin)?;
        let previous = host.engine().prepare_presentation(plan)?;
        host.engine().apply_presentation(previous)?;
        self.changed(host)?;
        Ok(true)
    }
}

/// Reload joins the old worker before opening the current generation again.
#[derive(Clone)]
pub(in crate::desktop) struct Active(Arc<Mutex<Drawing>>);

impl Active {
    pub(in crate::desktop::updates) fn new(install: Installation) -> Result<Self, String> {
        let session = install.launch()?;
        verify(&session)?;
        let facts = install.release_facts(session.active_release());
        Ok(Self(Arc::new(Mutex::new(Owner {
            install,
            session,
            facts,
            app: (),
            retired: None,
            offer: None,
            check_pending: false,
            first: None,
            stable: false,
        }))))
    }

    pub(in crate::desktop) fn open(&self) -> Result<(DeliveryFacts, linked::Content), String> {
        let owner = self.0.lock().map_err(detail)?;
        let content = owner
            .install
            .drawing(&owner.session.open_asset(ASSET).map_err(detail)?)?;
        Ok((owner.facts.clone(), content))
    }

    pub(in crate::desktop) fn control<B: Surface>(
        &self,
        input: Sender<Action>,
        cancelled: Arc<AtomicBool>,
        run: impl FnOnce(&mut Control<'_, B>) -> Result<(), String>,
    ) -> Result<(), String> {
        let mut owner = self.0.lock().map_err(detail)?;
        let mut boundary = Boundary {
            notify: owner.install.online.then_some(input),
            ..Default::default()
        };
        let result = run(&mut |host, event| boundary.turn(&mut owner, host, event));
        if cancelled.load(Ordering::Acquire) {
            owner.session.abandon();
            return Err("The drawing update stopped responding.".into());
        }
        result
    }

    pub(in crate::desktop::updates) fn finish(
        &self,
        result: Result<(), String>,
    ) -> Result<(), String> {
        let mut owner = self.0.lock().map_err(detail)?;
        let ms = owner
            .first
            .map_or(0, |(_, first)| first.elapsed().as_millis() as u64);
        let mark = if result.is_ok() {
            owner.session.mark_clean_exit()
        } else if owner.retired.is_some() && ms < STABILITY_MS {
            owner
                .session
                .report_unhealthy("presentation", ms)
                .map(|_| ())
        } else {
            owner.session.mark_abnormal_exit(ms)
        };
        match mark {
            Ok(()) | Err(Error::StaleBoot) => result,
            Err(e) => Err(detail(e)),
        }
    }
}

#[cfg(all(test, feature = "activity-trial"))]
#[path = "../../../../tests/desktop/drawing_owner.rs"]
mod tests;
