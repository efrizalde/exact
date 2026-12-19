//! Clock open entries selected from the product's plan.
#[path = "../../src/utc_offset.rs"]
mod local;
use exact_engine_api::{Engine, Verdict};
use exact_engine_origin::Collecting;
use exact_origin_state::time::{extending_launch, Launch, WallTime};
use exact_origin_state::MAX_CLOCK_MS;
use local::utc_offset;
#[cfg(any(test, not(feature = "timer")))]
use std::time::Instant;
use std::time::{SystemTime, UNIX_EPOCH};

fn wall_time(date: SystemTime, elapsed: f64) -> Result<WallTime, String> {
    let epoch = date.duration_since(UNIX_EPOCH).map_err(|error| {
        format!("the system date is before the Unix epoch: {error}; correct it and reopen")
    })?;
    Ok(WallTime {
        epoch_at_zero: epoch.as_secs_f64() * 1_000. - elapsed,
        utc_offset: utc_offset(epoch.as_secs())?,
    })
}

fn seed_wall(
    launch: &mut Launch,
    sample: impl FnOnce() -> (SystemTime, f64),
) -> Result<(), String> {
    if launch.time.is_some() {
        return Ok(());
    }
    let (date, elapsed) = sample();
    launch.time = Some(wall_time(date, launch.clock.unwrap_or(0.) + elapsed)?);
    #[cfg(target_os = "macos")]
    launch
        .place
        .get_or_insert_with(|| exact_origin_state::time::Place {
            time_zone: exact_apple_session::device_place().0,
            ..Default::default()
        });
    Ok(())
}

#[cfg(any(target_os = "macos", test))]
pub(super) fn refresh_wall(
    engine: &mut Collecting,
    mut date: impl FnMut() -> SystemTime,
    zone: String,
) -> Result<(), String> {
    let (date, elapsed) = bracket_wall(&mut || engine.sample_elapsed(), &mut date);
    let time = wall_time(date, elapsed)?;
    time.validate().map_err(|_| "invalid wall time")?;
    let sample = exact_origin_state::time::WallSample { time, zone };
    if engine.refresh_wall_clock(&sample) != Verdict::Accepted {
        return Err("could not refresh the collection clock".into());
    }
    Ok(())
}

pub(super) fn open_location(engine: &mut Collecting, url: &str) -> Result<String, String> {
    engine
        .open(url)
        .map_err(|error| format!("unknown location {url}: {error:?}; open exact3:///"))
}

#[inline(never)]
pub(super) fn open_wall(
    engine: &mut Collecting,
    url: &str,
    sample: impl FnOnce() -> (SystemTime, f64),
) -> Result<String, String> {
    if engine.is_open() {
        return open_location(engine, url);
    }
    extending_launch(
        |launch| seed_wall(launch, sample),
        || open_location(engine, url),
    )?
}

/// The process's monotonic clock in milliseconds from now: the elapsed sampler of an origin
/// that schedules no timer.
#[cfg(any(test, not(feature = "timer")))]
pub(super) fn monotonic() -> impl FnMut() -> f64 + 'static {
    let zero = Instant::now();
    move || zero.elapsed().as_secs_f64() * 1_000.
}

/// Read wall time bracketed by elapsed samples, retrying wide intervals to bound
/// pause bias between the two clocks.
fn bracket_wall(
    elapsed: &mut impl FnMut() -> f64,
    wall: &mut impl FnMut() -> SystemTime,
) -> (SystemTime, f64) {
    const MAX_ATTEMPTS: usize = 8;
    const TIGHT_SPAN_MS: f64 = 1.;
    let mut best: Option<(f64, SystemTime, f64)> = None;
    for _ in 0..MAX_ATTEMPTS {
        let before = elapsed();
        let date = wall();
        let after = elapsed();
        let span = (after - before).max(0.);
        let mid = before + span / 2.;
        if best.is_none_or(|(best_span, _, _)| span < best_span) {
            best = Some((span, date, mid));
        }
        if span <= TIGHT_SPAN_MS {
            break;
        }
    }
    let (_, date, mid) = best.expect("at least one bracket attempt");
    (date, mid)
}

/// What a live open returns: the location opened, and the session clock's reading where the
/// sampler reads zero, or `None` when the session was already open on its clock.
pub(super) type Opened = Result<(String, Option<f64>), String>;

/// A fault a kept test seeds through the same opener and presentation entries; the product
/// compiles none of them.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Seed {
    /// The boot starts at the supplied clock, not where the live clock reads as it starts.
    BootAtZero,
    /// The live clock adds the boot's reading to a sampler that already counts it.
    DoubleCounted,
    /// The presentation's zero leaves out the supplied clock's offset.
    IgnoredOffset,
    /// A boot clock past the clock range is handed to the boot unchecked.
    UncheckedRange,
    /// A refused arrival drops the arrivals behind it.
    StopAtRefusal,
    /// `clock_to` posts a relative interval and stops at the first refused timer.
    IntervalClock,
}

pub(super) fn open_clocked(
    engine: &mut Collecting,
    url: &str,
    elapsed: impl FnMut() -> f64 + 'static,
    mut wall: impl FnMut() -> SystemTime,
    #[cfg(test)] seed: Option<Seed>,
) -> Opened {
    open_live(
        engine,
        url,
        elapsed,
        |launch, elapsed| seed_wall(launch, || bracket_wall(elapsed, &mut wall)),
        #[cfg(test)]
        seed,
    )
}

pub(super) fn open_monotonic(
    engine: &mut Collecting,
    url: &str,
    elapsed: impl FnMut() -> f64 + 'static,
    #[cfg(test)] seed: Option<Seed>,
) -> Opened {
    open_live(
        engine,
        url,
        elapsed,
        |_, _| Ok(()),
        #[cfg(test)]
        seed,
    )
}

/// The boot clock `offset + elapsed`, refused past the runner's clock range: the boot would
/// otherwise drop it and start at zero while the live clock kept the offset.
fn boot_clock(offset: f64, elapsed: f64) -> Result<f64, String> {
    let start = offset + elapsed;
    if start.is_finite() && (0.0..=MAX_CLOCK_MS).contains(&start) {
        return Ok(start);
    }
    Err(format!(
        "the launch clock reads {start} ms as the boot starts, past the clock range of {MAX_CLOCK_MS} ms; launch with a smaller clock"
    ))
}

/// Boot where the live clock reads as the boot starts, then lend the runner that same clock,
/// so what the boot arms (`after(ms)`) is due `ms` from then however long the open ran
/// before it. A clock the host already supplied reads `offset` where `elapsed` reads zero.
#[inline(never)]
fn open_live<S: FnMut() -> f64 + 'static>(
    engine: &mut Collecting,
    url: &str,
    mut elapsed: S,
    facts: impl FnOnce(&mut Launch, &mut S) -> Result<(), String>,
    #[cfg(test)] seed: Option<Seed>,
) -> Opened {
    if engine.is_open() {
        return open_location(engine, url).map(|opened| (opened, None));
    }
    let mut offset = 0.;
    #[cfg(test)]
    let mut boot = 0.;
    let opened = extending_launch(
        |launch| {
            offset = launch.clock.unwrap_or(0.);
            facts(launch, &mut elapsed)?;
            let reading = elapsed();
            #[cfg(test)]
            if seed == Some(Seed::UncheckedRange) {
                launch.clock = Some(offset + reading);
                return Ok(());
            }
            let start = boot_clock(offset, reading)?;
            launch.clock = Some(start);
            #[cfg(test)]
            {
                boot = start;
                if seed == Some(Seed::BootAtZero) {
                    launch.clock = Some(offset);
                }
            }
            Ok(())
        },
        || open_location(engine, url),
    )??;
    #[cfg(test)]
    let live = match seed {
        Some(Seed::DoubleCounted) => offset + boot,
        _ => offset,
    };
    #[cfg(not(test))]
    let live = offset;
    assert_eq!(
        engine.live_clock(Box::new(move || live + elapsed())),
        Verdict::Accepted
    );
    Ok((opened, Some(offset)))
}
