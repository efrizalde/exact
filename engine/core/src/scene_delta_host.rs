//! Tie the host's revision numbers to the immutable epochs it is presenting.
use super::{CoreFault, CoreSession};

#[derive(Default)]
pub struct HostPublication {
    dirty: bool,
    offset_only: bool,
    route: bool,
    #[cfg(exact_tier2_text)]
    force_whole: bool,
    flight: Option<(u64, u64)>,
    recovery: Option<u64>,
    acknowledged: u64,
}
impl HostPublication {
    /// Replace the presenter, keeping any frozen epoch for the next whole scene.
    pub fn restart_presentation(&mut self) {
        self.recovery = self.flight.take().map(|(_, epoch)| epoch).or(self.recovery);
        self.acknowledged = 0;
        self.changed(true);
    }
    pub fn changed(&mut self, route: bool) {
        self.offset_only = false;
        self.dirty = true;
        self.route |= route;
    }
    #[cfg(exact_tier2_text)]
    pub fn force_whole_projection(&mut self) {
        self.offset_only = false;
        self.dirty = true;
        self.force_whole = true;
    }
    /// Scroll offsets live outside the reader. Keep geometry preparation
    /// scheduled, but leave input on the published rows until a window
    /// changes a row or an order, or any other writer dirties the host.
    pub fn scrolled(&mut self, core: &CoreSession) {
        self.offset_only = (!self.dirty || self.offset_only) && !core.scene.pending.any();
        self.dirty = true;
    }

    pub fn offset_only(&self, core: &CoreSession) -> bool {
        self.offset_only && !self.recovering() && !self.route && !core.scene.pending.any()
    }

    pub fn dirty(&self) -> bool {
        self.dirty
    }
    /// A route change waits for this publication.
    pub fn routed(&self) -> bool {
        self.route
    }
    pub fn recovering(&self) -> bool {
        #[cfg(exact_tier2_text)]
        if self.force_whole {
            return true;
        }
        self.recovery.is_some()
    }
    /// The last publication the host confirmed, even while the next is in flight.
    pub fn acknowledged_revision(&self) -> u64 {
        self.acknowledged
    }
    pub fn in_flight(&self) -> bool {
        self.flight.is_some()
    }
    /// Preparation may inspect the scene before geometry readers have settled.
    /// Only the publication step can discard a change with no visible delta.
    pub fn has_scene(&self, core: &CoreSession) -> bool {
        self.flight.is_none()
            && self.dirty
            && (self.route || self.recovering() || core.has_revision())
    }

    pub fn ready(&mut self, core: &CoreSession) -> bool {
        let ready = self.has_scene(core);
        if self.flight.is_none() {
            self.dirty = ready;
            self.offset_only &= ready;
        }
        ready
    }
    pub fn taken(
        &mut self,
        core: &mut CoreSession,
        revision: Option<u64>,
    ) -> Result<(), CoreFault> {
        if let Some(revision) = revision {
            let epoch = core.freeze_reader(self.recovery)?;
            self.flight = Some((revision, epoch));
            self.recovery = None;
        }
        self.offset_only = false;
        self.dirty = false;
        self.route = false;
        #[cfg(exact_tier2_text)]
        {
            self.force_whole = false;
        }
        Ok(())
    }
    pub fn settle(
        &mut self,
        core: &mut CoreSession,
        revision: u64,
        present: bool,
    ) -> Result<(), CoreFault> {
        if present && revision != 0 && revision == self.acknowledged {
            return Ok(());
        }
        let (_, epoch) = self
            .flight
            .filter(|(r, _)| *r == revision)
            .ok_or(CoreFault::StaleBase)?;
        if present {
            core.acknowledge(epoch)?;
            self.acknowledged = revision;
        } else {
            self.recovery = Some(core.republish_whole(epoch)?);
            self.acknowledged = 0;
            self.offset_only = false;
            self.dirty = true;
        }
        self.flight = None;
        Ok(())
    }
}
