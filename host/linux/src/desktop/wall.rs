//! Relate the session's elapsed clock to the desktop date and zone (LLP 1231.000 D30).
use exact_origin_state::time::{WallPoll, WallSample, WallTime};
use std::time::Instant;

pub fn read(origin: Instant) -> Result<WallSample, String> {
    let elapsed = || origin.elapsed().as_secs_f64() * 1000.;
    let before = elapsed();
    let now = gtk4::glib::DateTime::now_local().map_err(|e| e.to_string())?;
    Ok(WallSample {
        time: wall_at(&now, before, elapsed())?,
        zone: now.timezone().identifier().into(),
    })
}

fn wall_at(now: &gtk4::glib::DateTime, before: f64, after: f64) -> Result<WallTime, String> {
    let unix = now.to_unix() as f64 * 1000. + f64::from(now.microsecond()) / 1000.;
    let time = WallTime {
        epoch_at_zero: unix - (before + after) / 2.,
        utc_offset: now.utc_offset().as_microseconds() as f64 / 60_000_000.,
    };
    time.validate().map_err(|_| "invalid desktop clock")?;
    Ok(time)
}

#[cfg(feature = "origin")]
pub fn refresh_collection(
    poll: &mut WallPoll,
    now: f64,
    engine: Option<&mut exact_engine_origin::Collecting>,
) -> Result<(), String> {
    if !poll.changed(now, read)? {
        return Ok(());
    }
    if engine
        .is_some_and(|e| e.refresh_wall_clock(&poll.sample) != exact_engine_api::Verdict::Accepted)
    {
        return Err("could not refresh the collection clock".into());
    }
    Ok(())
}

#[cfg(feature = "wall-clock")]
pub(crate) struct Clock {
    pub poll: WallPoll,
    seed: u32,
}

#[cfg(feature = "wall-clock")]
impl Clock {
    pub fn new(plan: &exact_plan::Plan) -> Result<Option<Box<Self>>, String> {
        if !exact_linux_api::services::needs_clock(plan) {
            return Ok(None);
        }
        Ok(Some(Box::new(Self {
            poll: WallPoll::start(read)?,
            seed: getrandom::u32().map_err(|e| e.to_string())?,
        })))
    }

    fn apply(&self, facts: &mut exact_core_plan::host_facts::HostFacts) {
        facts.epoch_at_zero = self.poll.sample.time.epoch_at_zero;
        facts.utc_offset = self.poll.sample.time.utc_offset;
        facts.time_zone.clone_from(&self.poll.sample.zone);
    }

    pub fn boot(&self, engine: &mut exact_core_engine::CoreEngine) {
        let (locale, format) =
            exact_origin_state::time::posix_locales(|key| std::env::var(key).ok());
        engine.update_host_facts(|facts| {
            self.apply(facts);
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
        if !self.poll.changed(now, read)? {
            return Ok(false);
        }
        if engine.update_host_facts(|facts| self.apply(facts))
            != exact_engine_api::Verdict::Accepted
        {
            return Err("could not refresh the session clock".into());
        }
        Ok(true)
    }
}

#[cfg(all(test, feature = "wall-clock"))]
#[path = "../../tests/desktop/wall.rs"]
mod tests;
