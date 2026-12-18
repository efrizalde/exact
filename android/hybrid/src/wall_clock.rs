//! Device wall clock, UTC offset, IANA time zone, and locale seeding for `exactTime()`
//! on standalone Android (`LLP 1027.000.000`).

use crate::Session;
use exact_core_plan::host_facts::HostFacts;
use exact_engine_api::Verdict;

/// Maximum finite clock value in milliseconds (`2^53 - 1`, IEEE 754 exact integer ceiling).
pub const MAX_WALL_CLOCK_MS: f64 = 9_007_199_254_740_991.0;

/// Maximum accepted absolute UTC offset in minutes (`±18h`, matching `CoreEngine::set_time`).
pub const MAX_UTC_OFFSET_MINUTES: f64 = 18.0 * 60.0;

/// Minimum `epochAtZero` shift in milliseconds treated as a real clock change during refresh
/// (ignores sub-100 ms sampling jitter across lifecycle transitions).
pub const EPOCH_JITTER_MS: f64 = 100.0;

/// One device wall-clock and place sample captured from Android (`System.currentTimeMillis()`,
/// `java.util.TimeZone.getDefault()`, and `java.util.Locale.getDefault()`).
#[derive(Clone, Debug, PartialEq)]
pub struct WallClockSample {
    /// Current Unix epoch milliseconds (`System.currentTimeMillis()`).
    pub epoch_ms: f64,
    /// Minutes east of UTC at `epoch_ms` (`TimeZone.getOffset(epochMs) / 60_000.0`).
    pub utc_offset_minutes: f64,
    /// IANA time zone identifier (`TimeZone.getDefault().id`, e.g. `"Asia/Singapore"`).
    pub time_zone: String,
    /// BCP 47 display locale tag (`Locale.getDefault(Category.DISPLAY).toLanguageTag()`).
    pub locale: String,
    /// BCP 47 formatting locale tag (`Locale.getDefault(Category.FORMAT).toLanguageTag()`).
    pub format_locale: String,
}

impl WallClockSample {
    /// Apply validated wall-clock and place fields onto `facts`, subtracting `elapsed_ms` to
    /// derive `epoch_at_zero`. Unavailable or malformed fields preserve the existing values.
    fn apply(&self, facts: &mut HostFacts, elapsed_ms: f64) {
        if (0.0..=MAX_WALL_CLOCK_MS).contains(&self.epoch_ms)
            && self.utc_offset_minutes.abs() <= MAX_UTC_OFFSET_MINUTES
        {
            let elapsed = if elapsed_ms.is_finite() && elapsed_ms >= 0.0 {
                elapsed_ms
            } else {
                0.0
            };
            let next_epoch = (self.epoch_ms - elapsed).max(0.0);
            let next_offset = if self.utc_offset_minutes == 0.0 {
                0.0
            } else {
                self.utc_offset_minutes
            };
            if (facts.epoch_at_zero - next_epoch).abs() >= EPOCH_JITTER_MS
                || (facts.epoch_at_zero == 0.0 && next_epoch > 0.0)
            {
                facts.epoch_at_zero = next_epoch;
            }
            facts.utc_offset = next_offset;
        }
        if valid_time_zone(&self.time_zone) {
            facts.time_zone.clone_from(&self.time_zone);
        }
        let locale = normalize_locale_tag(&self.locale);
        if let Some(loc) = &locale {
            facts.locale.clone_from(loc);
            facts.resolved_locale.clone_from(loc);
        }
        if let Some(fmt) = normalize_locale_tag(&self.format_locale).or(locale) {
            facts.format_locale = fmt;
        }
    }
}

/// Validate an IANA time zone name (matching `engine/origin-state` `Place::validate` and Apple's
/// `clock_place::apply`: preserves underscores such as `"America/St_Johns"`).
pub(crate) fn valid_time_zone(zone: &str) -> bool {
    !zone.is_empty()
        && zone.len() <= 64
        && zone
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'+' | b'-'))
}

/// Validate and normalize a BCP 47 / ICU locale identifier to hyphen-separated BCP 47 form,
/// rejecting empty, undetermined (`"und"`), POSIX, overly long, or malformed tags.
pub(crate) fn normalize_locale_tag(identifier: &str) -> Option<String> {
    let tag = identifier.split('@').next().unwrap_or_default();
    if tag.is_empty()
        || tag.len() > 64
        || tag.eq_ignore_ascii_case("und")
        || tag.eq_ignore_ascii_case("posix")
    {
        return None;
    }
    let mut parts = tag.split(['_', '-']);
    let language = parts.next().unwrap_or_default();
    let valid = (2..=8).contains(&language.len())
        && language.bytes().all(|b| b.is_ascii_alphabetic())
        && parts
            .all(|s| (1..=8).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric()));
    valid.then(|| tag.replace('_', "-"))
}

fn copy_wall_clock_facts(dst: &mut HostFacts, src: &HostFacts) {
    dst.epoch_at_zero = src.epoch_at_zero;
    dst.utc_offset = src.utc_offset;
    dst.time_zone.clone_from(&src.time_zone);
    dst.locale.clone_from(&src.locale);
    dst.format_locale.clone_from(&src.format_locale);
    dst.resolved_locale.clone_from(&src.resolved_locale);
}

pub(crate) fn launch_facts(
    engine: &mut crate::core_engine::CoreEngine,
    sample: Option<WallClockSample>,
) -> HostFacts {
    let mut facts = HostFacts::default();
    if let Some(sample) =
        sample.filter(|_| exact_origin_state::time::reads_wall_clock(engine.plan()))
    {
        engine.update_host_facts(|dst| {
            sample.apply(dst, 0.0);
            copy_wall_clock_facts(&mut facts, dst);
        });
    }
    facts
}

impl Session {
    /// Refresh `exactTime()` host facts after a runtime time, time zone, or locale change.
    ///
    /// Computes the candidate `HostFacts` before touching `CoreEngine` so unchanged refreshes
    /// (including sub-100 ms sampling jitter) return `false` without invoking `update_host_facts`
    /// or settling. Passes Kotlin's non-pausing `loader_now_ms` to `pump_loader` while deriving
    /// `epoch_at_zero` against the session's live elapsed clock.
    pub fn refresh_wall_clock(&mut self, sample: WallClockSample, loader_now_ms: u64) -> bool {
        if !exact_origin_state::time::reads_wall_clock(self.engine.plan()) {
            return false;
        }
        #[cfg(any(not(exact_core_product), exact_clock))]
        let elapsed_ms = if self.deadline.live_installed {
            self.deadline.clock.now_ms()
        } else {
            0.0
        };
        #[cfg(not(any(not(exact_core_product), exact_clock)))]
        let elapsed_ms = 0.0;
        let mut candidate = self.wall_clock.clone();
        sample.apply(&mut candidate, elapsed_ms);
        if candidate == self.wall_clock {
            return false;
        }
        let verdict = self
            .engine
            .update_host_facts(|facts| copy_wall_clock_facts(facts, &candidate));
        if verdict == Verdict::Accepted {
            self.wall_clock = candidate;
            self.pump_loader(loader_now_ms);
            true
        } else {
            false
        }
    }
}
