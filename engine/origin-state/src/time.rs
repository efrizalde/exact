//! The date as a host fact: the Unix time at which the session's clock read
//! zero, and the viewer's offset from UTC (LLP 1027.000.000, LLP 1230 D3).

use exact_plan::Value;
use std::time::Instant;

/// Maximum finite clock value in milliseconds (`2^53 - 1`, IEEE 754 exact integer ceiling).
pub const MAX_CLOCK_MS: f64 = 9_007_199_254_740_991.0;

/// Reserved resource source, answered before the app data seam.
pub const SOURCE: &str = "exactTime";
/// Fields an app may declare, filled by name.
pub const FIELDS: &[&str] = &[
    "epochAtZero",
    "utcOffset",
    "locale",
    "formatLocale",
    "resolvedLocale",
    "timeZone",
    "seed",
];

/// The launch seed is a whole number below this, 2^32, on every host
/// (LLP 1116.005 D5), so `%` and `>>> 0` take all of it.
pub const SEED_LIMIT: f64 = 4_294_967_296.0;

/// Why a host-supplied wall-time or place fact was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeError {
    /// `WallTime` had a non-finite, negative, or out-of-range offset value.
    InvalidTime,
    /// `Place` had an empty, malformed, or out-of-range locale, zone, or seed.
    InvalidPlace,
}

/// The drive's seed as given (default 1), refused unless it is a whole
/// number below 2^32, the range every host draws (LLP 1116.005 D5).
pub fn agent_seed(value: Option<String>) -> Result<f64, String> {
    let Some(value) = value else { return Ok(1.0) };
    value.parse::<u32>().map(f64::from).map_err(|_| {
        format!(
            "EXACT_AGENT_SEED: a whole number from 0 through 2^32 - 1 (4294967295), not {value:?}"
        )
    })
}

/// POSIX message and date locales as BCP 47 (LLP 1101.003 D6).
/// Each category takes the first non-empty of `LC_ALL`, its variable, and
/// `LANG`. An absent date locale leaves `formatLocale` following `locale`.
pub fn posix_locales(env: impl Fn(&str) -> Option<String>) -> (String, String) {
    let category = |name| {
        ["LC_ALL", name, "LANG"]
            .into_iter()
            .find_map(|key| env(key).filter(|s| !s.is_empty()))
            .map(|value| posix_locale(&value))
    };
    (
        category("LC_MESSAGES").unwrap_or_else(|| "en-US".into()),
        category("LC_TIME").unwrap_or_default(),
    )
}

fn posix_locale(value: &str) -> String {
    let (head, modifier) = value.split_once('@').unwrap_or((value, ""));
    let tag = head.split('.').next().unwrap_or("");
    if tag.is_empty() || matches!(tag, "C" | "POSIX") {
        return "en-US".into();
    }
    let mut parts = tag.split(['_', '-']);
    let language = parts.next().unwrap_or("").to_ascii_lowercase();
    let region = parts.next().map(|part| {
        if part.len() == 2 {
            part.to_ascii_uppercase()
        } else {
            part.to_string()
        }
    });
    let script = match modifier {
        "latin" => Some("Latn"),
        "cyrillic" => Some("Cyrl"),
        _ => None,
    };
    [Some(language), script.map(str::to_string), region]
        .into_iter()
        .flatten()
        .chain(parts.map(str::to_string))
        .collect::<Vec<_>>()
        .join("-")
}

/// What the host said about the date. Zero until it says: the bake, and a
/// host that has not supplied it, answer an unknown date as `0`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WallTime {
    /// Unix milliseconds at which `performanceNow()` read zero.
    pub epoch_at_zero: f64,
    /// Minutes east of UTC in the viewer's zone (UTC+2 is `120`).
    pub utc_offset: f64,
}

/// The date, offset and zone observed together by a live host.
#[derive(Clone, Debug, PartialEq)]
pub struct WallSample {
    /// Unix time at session zero and the current local offset.
    pub time: WallTime,
    /// The local zone identifier, which can change without an offset change.
    pub zone: String,
}

impl WallSample {
    /// Ignore sampling jitter so an unchanged clock cannot issue new queries.
    pub fn update(&mut self, next: Self) -> bool {
        if self.zone == next.zone
            && self.time.utc_offset == next.time.utc_offset
            && (self.time.epoch_at_zero - next.time.epoch_at_zero).abs() < 100.
        {
            return false;
        }
        *self = next;
        true
    }
}

/// A host that polls for clock changes uses the same elapsed origin for boot and wake.
pub struct WallPoll {
    /// Zero of the session timer.
    pub origin: Instant,
    /// Last sample published to the session.
    pub sample: WallSample,
    next: f64,
}

impl WallPoll {
    /// Read the launch anchor before starting the session.
    pub fn start(read: impl FnOnce(Instant) -> Result<WallSample, String>) -> Result<Self, String> {
        let origin = Instant::now();
        Ok(Self {
            origin,
            sample: read(origin)?,
            next: 1000.,
        })
    }

    /// Preserve window and place facts across collection opens on the same elapsed clock.
    pub fn launch(&self) -> Launch {
        let mut launch = current_launch();
        launch.time = Some(self.sample.time);
        launch.clock = Some(self.origin.elapsed().as_secs_f64() * 1000.);
        launch
            .place
            .get_or_insert_default()
            .time_zone
            .clone_from(&self.sample.zone);
        launch
    }

    /// The next poll cannot postpone an earlier session deadline.
    pub fn deadline(&self, due: Option<f64>) -> Option<f64> {
        Some(due.map_or(self.next, |at| at.min(self.next)))
    }

    /// A late wake takes one sample and schedules the next poll from that wake.
    pub fn changed(
        &mut self,
        now: f64,
        read: impl FnOnce(Instant) -> Result<WallSample, String>,
    ) -> Result<bool, String> {
        if now < self.next {
            return Ok(false);
        }
        let sample = read(self.origin)?;
        self.next = now + 1000.;
        Ok(self.sample.update(sample))
    }
}

std::thread_local! {
    static LAUNCH: std::cell::RefCell<Launch> = const { std::cell::RefCell::new(Launch::NONE) };
}

/// What a host knows at launch, before boot: the date, place, live clock, and
/// window launch facts.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Launch {
    /// The date (`set_time`'s fact).
    pub time: Option<WallTime>,
    /// Where the viewer is (`set_place`'s fact, its seed included).
    pub place: Option<Place>,
    /// Where a live clock reads as the boot starts.
    pub clock: Option<f64>,
    /// The window's name (`main` when none is told).
    pub window_name: Option<String>,
    /// Whether the router launches rooted.
    pub rooted: bool,
}

impl Launch {
    /// Nothing known: the boot reads the defaults.
    pub const NONE: Launch = Launch {
        time: None,
        place: None,
        clock: None,
        window_name: None,
        rooted: false,
    };
}

/// Boot under `time`, the date the host knows at launch.
pub fn launching<T>(time: Option<WallTime>, boot: impl FnOnce() -> T) -> T {
    launching_with(
        Launch {
            time,
            ..Launch::NONE
        },
        boot,
    )
}

/// Boot under what the host knows at launch ([`Launch`]): a fact that does
/// not validate is left out, and the boot reads the default for it.
pub fn launching_with<T>(launch: Launch, boot: impl FnOnce() -> T) -> T {
    struct Restore(Option<Launch>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(outer) = self.0.take() {
                LAUNCH.with(|l| *l.borrow_mut() = outer);
            }
        }
    }
    let launch = Launch {
        time: launch.time.filter(|t| t.validate().is_ok()),
        place: launch.place.filter(|p| p.validate().is_ok()),
        clock: launch.clock.filter(|t| (0.0..=MAX_CLOCK_MS).contains(t)),
        window_name: launch.window_name,
        rooted: launch.rooted,
    };
    let _restore = Restore(Some(LAUNCH.with(|l| l.replace(launch))));
    boot()
}

/// `boot` under the launch being booted under, without its date.
pub fn without_launch_time<T>(boot: impl FnOnce() -> T) -> T {
    launching_with(
        Launch {
            place: launch_place(),
            ..Launch::NONE
        },
        boot,
    )
}

/// The date a boot under [`launching`] reads first.
pub fn launch_time() -> WallTime {
    LAUNCH.with(|l| l.borrow().time).unwrap_or_default()
}

/// Where a fresh session's clock starts: the live clock's reading a boot under
/// [`launching_with`] was told, else zero.
pub fn launch_clock() -> f64 {
    LAUNCH.with(|l| l.borrow().clock).unwrap_or(0.0)
}

/// The window's name a boot under [`launching_with`] was told, else `main`.
pub fn launch_window_name() -> String {
    LAUNCH
        .with(|l| l.borrow().window_name.clone())
        .unwrap_or_else(|| "main".into())
}

/// Whether a boot under [`launching_with`] launches its router rooted.
pub fn launch_rooted() -> bool {
    LAUNCH.with(|l| l.borrow().rooted)
}

/// Where the viewer is, when a boot under [`launching_with`] was told.
pub fn launch_place() -> Option<Place> {
    LAUNCH.with(|l| l.borrow().place.clone())
}

/// Snapshot the current thread-local launch facts.
#[doc(hidden)]
pub fn current_launch() -> Launch {
    LAUNCH.with(|facts| facts.borrow().clone())
}

impl WallTime {
    /// Refuse a non-finite or implausible fact before changing any state.
    pub fn validate(self) -> Result<(), TimeError> {
        if self.epoch_at_zero.is_finite()
            && self.epoch_at_zero >= 0.0
            && self.utc_offset.is_finite()
            && self.utc_offset.abs() <= 18.0 * 60.0
        {
            Ok(())
        } else {
            Err(TimeError::InvalidTime)
        }
    }

    /// Fill a declared field; unknown names are refused.
    pub fn field(self, name: &str) -> Option<Value> {
        match name {
            "epochAtZero" => Some(Value::Number(self.epoch_at_zero)),
            "utcOffset" => Some(Value::Number(self.utc_offset)),
            _ => None,
        }
    }
}

/// Where the viewer is: a BCP 47 locale (`en-GB`) and an IANA zone
/// (`Europe/London`). Usable by `Intl` before the host reports: `en-US`/`UTC`.
#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    /// BCP 47, the device's first preferred language.
    pub locale: String,
    /// IANA, the device's current zone.
    pub time_zone: String,
    /// A whole number below 2^32 ([`SEED_LIMIT`]) from the platform's
    /// secure random source, drawn once per launch.
    pub seed: f64,
    /// BCP 47, the regional format the platform's own date and number
    /// formatters use.
    pub format_locale: String,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            locale: "en-US".into(),
            time_zone: "UTC".into(),
            seed: 0.0,
            format_locale: String::new(),
        }
    }
}

impl Place {
    /// The place a host tells before a boot, as `set_place`'s input:
    /// `locale NUL timeZone NUL seed`, then optionally `NUL formatLocale`.
    pub fn launched(text: &str) -> Option<Place> {
        let mut fields = text.split('\0');
        let (locale, time_zone) = (fields.next()?, fields.next()?);
        let seed = exact_num::parse_f64(fields.next()?).ok()?;
        let place = Place {
            locale: locale.into(),
            time_zone: time_zone.into(),
            seed,
            format_locale: fields.next().unwrap_or("").into(),
        };
        place.validate().is_ok().then_some(place)
    }

    /// Refuse what no host would report: a fact that is empty, long, or has
    /// characters neither form uses.
    pub fn validate(&self) -> Result<(), TimeError> {
        let fine = |s: &str, extra: &[char]| {
            !s.is_empty()
                && s.len() <= 64
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || extra.contains(&c))
        };
        if fine(&self.locale, &[])
            && (self.format_locale.is_empty() || fine(&self.format_locale, &[]))
            && fine(&self.time_zone, &['/', '_', '+'])
            && self.seed.is_finite()
            && self.seed >= 0.0
            && self.seed.fract() == 0.0
            && self.seed < SEED_LIMIT
        {
            Ok(())
        } else {
            Err(TimeError::InvalidPlace)
        }
    }

    /// Fill a declared field; the date's fields are [`WallTime`]'s.
    pub fn field(&self, name: &str) -> Option<Value> {
        match name {
            "locale" => Some(Value::str(&self.locale)),
            "formatLocale" => Some(Value::str(if self.format_locale.is_empty() {
                &self.locale
            } else {
                &self.format_locale
            })),
            "timeZone" => Some(Value::str(&self.time_zone)),
            "seed" => Some(Value::Number(self.seed)),
            _ => None,
        }
    }
}

/// Whether a plan's resource table reads the wall clock.
pub fn reads_wall_clock(plan: &exact_plan::Plan) -> bool {
    plan.resources
        .iter()
        .any(|row| plan.str(row.source) == SOURCE)
}

/// Add host facts to the current launch without discarding facts already supplied to it.
pub fn extending_launch<T>(
    update: impl FnOnce(&mut Launch) -> Result<(), String>,
    boot: impl FnOnce() -> T,
) -> Result<T, String> {
    let mut launch = LAUNCH.with(|facts| facts.borrow().clone());
    update(&mut launch)?;
    Ok(launching_with(launch, boot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_late_wall_poll_corrects_the_next_open_and_keeps_earlier_deadlines() {
        let mut sample = WallSample {
            time: WallTime {
                epoch_at_zero: 10_000.,
                utc_offset: -480.,
            },
            zone: "America/Los_Angeles".into(),
        };
        let mut poll = WallPoll::start(|_| Ok(sample.clone())).unwrap();
        assert_eq!(poll.deadline(Some(500.)), Some(500.));
        assert!(!poll.changed(500., |_| panic!("early poll")).unwrap());
        assert_eq!(poll.deadline(Some(2000.)), Some(1000.));
        let origin = poll.origin;
        sample.time.epoch_at_zero += 86_400_000.;
        sample.time.utc_offset = 345.;
        sample.zone = "Asia/Kathmandu".into();
        assert!(poll
            .changed(12_500., |zero| {
                assert_eq!(zero, origin);
                Ok(sample.clone())
            })
            .unwrap());
        assert_eq!(poll.deadline(None), Some(13_500.));
        let launch = poll.launch();
        assert_eq!(launch.time, Some(sample.time));
        assert_eq!(launch.place.unwrap().time_zone, sample.zone);
        sample.time.epoch_at_zero -= 30_000.;
        assert!(poll.changed(13_500., |_| Ok(sample.clone())).unwrap());
        assert_eq!(poll.launch().time, Some(sample.time));
        sample.zone = "Asia/Katmandu".into();
        assert!(poll.changed(14_500., |_| Ok(sample.clone())).unwrap());
        sample.time.utc_offset = 330.;
        assert!(poll.changed(15_500., |_| Ok(sample.clone())).unwrap());
        sample.time.epoch_at_zero += 0.5;
        assert!(!poll.changed(16_500., |_| Ok(sample)).unwrap());
        assert_eq!(poll.origin, origin);
    }

    #[test]
    fn posix_locales_drop_codesets_and_modifiers() {
        for (value, expected) in [
            ("sr_RS@latin", "sr-Latn-RS"),
            ("sr_RS.UTF-8@cyrillic", "sr-Cyrl-RS"),
            ("ca_ES@valencia", "ca-ES"),
            ("de_DE.UTF-8@euro", "de-DE"),
            ("de-DE", "de-DE"),
            ("zh-Hant-TW", "zh-Hant-TW"),
            ("en-US-u-hc-h23", "en-US-u-hc-h23"),
            ("C@calendar=gregorian", "en-US"),
            ("POSIX", "en-US"),
        ] {
            assert_eq!(posix_locale(value), expected);
        }
    }

    #[test]
    fn locale_environment_precedence_and_posix_normalization() {
        for (all, messages, lang, expected) in [
            ("fr_CA.UTF-8", "de_DE.UTF-8", "en_US.UTF-8", "fr-CA"),
            ("", "de_DE.UTF-8", "en_US.UTF-8", "de-DE"),
            ("", "", "en_US.UTF-8", "en-US"),
            ("C.UTF-8", "fr_FR", "en_US", "en-US"),
            ("POSIX", "", "", "en-US"),
            ("", "", "sr_RS.UTF-8@latin", "sr-Latn-RS"),
            ("", "", "", "en-US"),
        ] {
            assert_eq!(
                posix_locales(|key| Some(
                    match key {
                        "LC_ALL" => all,
                        "LC_MESSAGES" => messages,
                        "LC_TIME" => "",
                        "LANG" => lang,
                        _ => unreachable!(),
                    }
                    .into()
                ))
                .0,
                expected
            );
        }
    }
}
