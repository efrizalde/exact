//! Remote checks may stage bytes. Only the healthy session can change the selection.
use super::*;
use exact_delivery::Selection;
use std::{
    io,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub(super) struct Pending {
    store: Delivery,
    before: Selection,
    id: ReleaseId,
}

impl Pending {
    pub(super) fn select(mut self, now: impl FnOnce() -> Option<u64>) -> Result<(), String> {
        self.store
            .activate_if_current_at(self.id, SCHEMA.writes, self.before, now)
            .map_err(detail)
    }
}

struct Transfer<'a> {
    agent: ureq::Agent,
    cancel: &'a AtomicBool,
}

impl Transfer<'_> {
    fn check(&self) -> io::Result<()> {
        if self.cancel.load(Ordering::Acquire) {
            return Err(io::Error::other("Linux update check cancelled"));
        }
        Ok(())
    }

    fn get(&self, url: &str, exact: Option<u64>) -> Result<impl Read + '_, String> {
        self.check().map_err(detail)?;
        let response = self
            .agent
            .get(url)
            .config()
            .timeout_per_read(Some(Duration::from_secs(5)))
            .build()
            .header("Accept-Encoding", "identity")
            .header("Cache-Control", "no-cache")
            .call()
            .map_err(detail)?;
        let status = response.status();
        if status != 200 {
            return Err(format!(
                "Update service returned HTTP {status}. Expected 200."
            ));
        }
        let headers = response.headers();
        if headers
            .get_all("content-encoding")
            .iter()
            .any(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
        {
            return Err("Serve uncompressed Linux update files.".into());
        }
        if let Some(value) = headers.get("content-length") {
            let size = value
                .to_str()
                .map_err(detail)?
                .parse::<u64>()
                .map_err(detail)?;
            if exact.map_or(size > METADATA_JSON_LIMIT as u64, |n| n != size) {
                return Err("The update service returned an unexpected file length.".into());
            }
        }
        Ok(Body {
            transfer: self,
            reader: response.into_body().into_reader(),
        })
    }
}

struct Body<'a, R> {
    transfer: &'a Transfer<'a>,
    reader: R,
}

impl<R: Read> Read for Body<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.transfer.check()?;
        self.reader.read(buf)
    }
}

pub(super) fn fetch(
    app: &Installation,
    active: ActiveRelease,
    cancel: &AtomicBool,
    now: impl Fn() -> Option<u64>,
) -> Result<Option<Pending>, String> {
    let transfer = Transfer {
        agent: crate::http_agent::agent(),
        cancel,
    };
    transfer.check().map_err(detail)?;
    let mut store = app.store()?;
    let before = store.selection().map_err(detail)?;
    if before.release != active {
        return Ok(None);
    }
    // A timed-out reader can briefly outlive its window. Never queue a
    // second network transfer behind it or hold the store's transaction lock.
    let lease = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(app.config.store_root.join("download.lock"))
        .map_err(detail)?;
    lease.try_lock().map_err(detail)?;
    let mut metadata = Vec::new();
    transfer
        .get(&app.origin, None)?
        .take(METADATA_JSON_LIMIT as u64 + 1)
        .read_to_end(&mut metadata)
        .map_err(detail)?;
    transfer.check().map_err(detail)?;
    if store.selection().map_err(detail)? != before {
        return Ok(None);
    }
    let (id, blob) = app.stage(&mut store, &metadata, now())?;
    if active == ActiveRelease::Staged(id) {
        return Ok(None);
    }
    if store.missing_blobs(id).map_err(detail)?.contains(&blob) {
        // The bootstrap admits a bare origin as well as a metadata path.
        let parent = app
            .origin
            .rsplit_once('/')
            .filter(|(base, _)| base.contains("://"))
            .map_or(app.origin.as_str(), |(base, _)| base);
        let url = format!("{parent}/blobs/{}", encode_hex(blob.sha256));
        let input = transfer.get(&url, Some(blob.bytes))?;
        store.stage_blob(id, blob.sha256, input).map_err(detail)?;
    }
    transfer.check().map_err(detail)?;
    let mut data = Vec::new();
    store
        .staged_asset(id, ASSET)
        .map_err(detail)?
        .read_to_end(&mut data)
        .map_err(detail)?;
    app.validate(&data)?;
    Ok(Some(Pending { store, before, id }))
}

impl Installation {
    /// Check the launcher's configured origin after the first mapped paint.
    /// Selecting a release changes the next launch. Replacing the open view
    /// still requires the app's explicit activation command.
    pub fn run_online(mut self) -> Result<(), String> {
        self.online = true;
        self.run()
    }
}

// A check owns a unique cancellation flag. The worker retains it until
// delivery, so no later mount can accept the same completion by accident.
pub(in crate::desktop) struct Completion {
    ticket: Arc<AtomicBool>,
    result: Result<Option<Box<Pending>>, String>,
}

#[derive(Default)]
pub(super) struct Checks {
    last: Option<Instant>,
    ticket: Option<Arc<AtomicBool>>,
    pending: Option<Box<Pending>>,
}

impl Drop for Checks {
    fn drop(&mut self) {
        if let Some(ticket) = self.ticket.take() {
            ticket.store(true, Ordering::Release);
        }
    }
}

impl Checks {
    pub(super) fn start(
        &mut self,
        app: &Installation,
        current: ActiveRelease,
        notify: impl FnOnce(Completion) + Send + 'static,
    ) {
        if !app.online
            || self.ticket.is_some()
            || self.pending.is_some()
            || self
                .last
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
        {
            return;
        }
        self.last = Some(Instant::now());
        let ticket = Arc::new(AtomicBool::new(false));
        self.ticket = Some(ticket.clone());
        let app = app.clone();
        let work = thread::Builder::new()
            .name("exact-update".into())
            .spawn(move || {
                let result = fetch(&app, current, &ticket, timestamp).map(|v| v.map(Box::new));
                if !ticket.load(Ordering::Acquire) {
                    notify(Completion { ticket, result });
                }
            });
        if let Err(e) = work {
            self.ticket = None;
            eprintln!("Cannot start the Linux update check. {e}");
        }
    }

    pub(super) fn receive(&mut self, response: Completion) -> bool {
        if !self
            .ticket
            .as_ref()
            .is_some_and(|t| Arc::ptr_eq(t, &response.ticket))
        {
            return false;
        }
        self.ticket = None;
        match response.result {
            Ok(next) => self.pending = next,
            Err(e) => eprintln!("Cannot check for a Linux update. {e}"),
        }
        true
    }

    pub(super) fn publish(&mut self, healthy: bool) {
        if healthy {
            if let Some(next) = self.pending.take() {
                if let Err(e) = next.select(timestamp) {
                    eprintln!("Cannot select the downloaded Linux update. {e}");
                }
            }
        }
    }
}

#[cfg(test)]
#[test]
fn seeded_network_gtk_ignores_completions_from_a_closed_mount() {
    let ticket = Arc::new(AtomicBool::new(false));
    let old = Checks {
        ticket: Some(ticket.clone()),
        last: None,
        pending: None,
    };
    let late = Completion {
        ticket: ticket.clone(),
        result: Ok(None),
    };
    drop(old);
    assert!(ticket.load(Ordering::Acquire));
    let current = Arc::new(AtomicBool::new(false));
    let mut checks = Checks {
        ticket: Some(current.clone()),
        last: None,
        pending: None,
    };
    assert!(!checks.receive(late));
    assert!(checks.receive(Completion {
        ticket: current,
        result: Ok(None)
    }));
}
