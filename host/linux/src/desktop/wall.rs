//! Relate the session's elapsed clock to the desktop date and zone (LLP 1231.000 D30).
use exact_origin_state::time::{posix_locales, WallTime};
use std::time::Instant;

#[derive(Clone)]
struct Sample {
    time: WallTime,
    zone: String,
}

impl Sample {
    fn read(origin: Instant) -> Result<Self, String> {
        let (time, now, _) = super::wall_time(origin)?;
        Ok(Self {
            time,
            zone: now.timezone().identifier().into(),
        })
    }

    fn update(&mut self, next: Self) -> bool {
        // Ignore sampling jitter so an unchanged clock cannot issue new queries.
        if self.zone == next.zone
            && self.time.utc_offset == next.time.utc_offset
            && (self.time.epoch_at_zero - next.time.epoch_at_zero).abs() < 100.
        {
            return false;
        }
        *self = next;
        true
    }

    fn apply(&self, facts: &mut exact_core_plan::host_facts::HostFacts) {
        facts.epoch_at_zero = self.time.epoch_at_zero;
        facts.utc_offset = self.time.utc_offset;
        facts.time_zone.clone_from(&self.zone);
    }
}

pub(crate) struct Clock {
    pub origin: Instant,
    pub next: f64,
    sample: Sample,
    seed: u32,
}

impl Clock {
    pub fn new(plan: &exact_plan::Plan) -> Result<Option<Box<Self>>, String> {
        if !exact_linux_api::services::needs_clock(plan) {
            return Ok(None);
        }
        let seed = getrandom::u32().map_err(|e| e.to_string())?;
        let origin = Instant::now();
        let sample = Sample::read(origin)?;
        Ok(Some(Box::new(Self {
            origin,
            next: 1000.,
            sample,
            seed,
        })))
    }

    pub fn boot(&self, engine: &mut exact_core_engine::CoreEngine) {
        let (locale, format) = posix_locales(|key| std::env::var(key).ok());
        engine.update_host_facts(|facts| {
            self.sample.apply(facts);
            facts.seed = f64::from(self.seed);
            facts.resolved_locale.clone_from(&locale);
            facts.locale = locale;
            facts.format_locale = format;
        });
    }

    pub fn refresh(
        &mut self,
        now: f64,
        engine: &mut exact_core_engine::CoreEngine,
    ) -> Result<bool, String> {
        if now < self.next {
            return Ok(false);
        }
        self.next = now + 1000.;
        if !self.sample.update(Sample::read(self.origin)?) {
            return Ok(false);
        }
        if engine.update_host_facts(|facts| self.sample.apply(facts))
            != exact_engine_api::Verdict::Accepted
        {
            return Err("could not refresh the session clock".into());
        }
        Ok(true)
    }
}

#[cfg(test)]
#[path = "../../tests/desktop/wall.rs"]
mod tests;
