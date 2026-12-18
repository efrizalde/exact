//! Evidence belongs to one boot, even though the service owners survive.
use super::*;
use crate::host::Request;

#[derive(Default)]
pub(super) struct Attempt {
    pending: HashMap<u64, (String, bool)>,
    refresh: bool,
    pub(super) drawn: bool,
    pub(super) answered: bool,
    request: Option<Request>,
}

impl Attempt {
    pub(super) fn issued(&mut self, key: u64, source: &str) {
        self.pending.insert(key, (source.to_owned(), true));
    }

    pub(super) fn completed(&mut self, key: u64, accepted: bool) {
        if let Some((_, fresh)) = self.pending.remove(&key) {
            self.answered |= fresh && accepted;
        }
    }

    pub(super) fn restart(&mut self) {
        for (_, fresh) in self.pending.values_mut() {
            *fresh = false;
        }
        self.refresh = true;
        self.answered = false;
        self.drawn = false;
        self.request = None;
    }

    // A forced read supersedes an outstanding call for the same resource.
    // Leave it with its caller and refresh a free source instead.
    pub(super) fn refresh(&mut self, engine: &mut CoreDrawing) -> Result<(), String> {
        if self.refresh && !self.answered {
            let sources = exact_core_plan::app_sources(engine.plan());
            let free: Vec<_> = sources
                .iter()
                .filter(|source| !self.pending.values().any(|(name, _)| name == *source))
                .map(String::as_str)
                .collect();
            if !free.is_empty() {
                engine.refresh_terminal_sources(&free)?;
                self.refresh = false;
            }
        }
        Ok(())
    }

    pub(super) fn commands(&mut self, engine: &mut CoreDrawing) -> bool {
        let mut reload = false;
        for (name, args) in engine.drain_terminal_commands() {
            if args.is_empty() {
                match name.as_str() {
                    "reload" => reload = true,
                    "deliveryActivate" => self.request = Some(Request::Activate),
                    "deliveryCheck" if self.request.is_none() => {
                        self.request = Some(Request::Check)
                    }
                    _ => {}
                }
            }
        }
        reload
    }
}

impl<P: Into<Motion> + 'static> updates::live::drawing::Surface for Session<P> {
    fn engine(&mut self) -> &mut CoreDrawing {
        &mut self.engine
    }

    fn request(&mut self) -> Option<Request> {
        self.attempt.as_mut()?.request.take()
    }

    fn ready(&mut self) -> Result<bool, String> {
        self.publish()?;
        Ok(self.ack.is_some())
    }

    fn refuse(&mut self) -> Result<(), String> {
        if let Some(ack) = self.ack.take() {
            if self.engine.refuse_canvas(&ack) != Verdict::Accepted {
                return Err("Cannot retire the failed canvas frame.".into());
            }
        }
        Ok(())
    }

    fn observed(&self) -> bool {
        self.attempt.as_ref().is_some_and(|a| a.drawn && a.answered)
    }

    fn restart_observation(&mut self) {
        self.attempt.get_or_insert_default().restart();
        self.backings.clear();
    }

    fn pump(&mut self) -> Result<(), String> {
        Session::pump(self)
    }
}
