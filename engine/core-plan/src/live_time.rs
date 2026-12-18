//! Live time and interval progress share a session's presentation clock (LLP 1190 C4).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::vocab::{f64_ceil, f64_round, PropId};
use alloc::collections::BTreeMap;
use exact_core::scene_delta::StringProperty;
use exact_core::{CoreFault, SlotId, TimeWrite, Turn};
use exact_num::date::{civil, MONTHS, WEEKDAYS};

#[cfg(not(exact_core_no_std))]
fn f64_floor(x: f64) -> f64 {
    x.floor()
}
#[cfg(exact_core_no_std)]
fn f64_floor(x: f64) -> f64 {
    libm::floor(x)
}

#[cfg(not(exact_core_no_std))]
fn f64_rem_euclid(a: f64, b: f64) -> f64 {
    a.rem_euclid(b)
}
#[cfg(exact_core_no_std)]
fn f64_rem_euclid(a: f64, b: f64) -> f64 {
    let r = libm::fmod(a, b);
    if r < 0.0 {
        r + b.abs()
    } else {
        r
    }
}

#[derive(Clone, Copy)]
struct TimeRequest<'a> {
    datetime: f64,
    now: f64,
    format: &'a str,
    utc_offset: f64,
}

/// Contract dates have Gregorian years 1 through 9999.
pub(crate) fn instant(n: f64) -> bool {
    n.is_finite() && (-62_135_596_800_000.0..=253_402_300_799_999.0).contains(&n)
}

fn seconds(r: &TimeRequest<'_>) -> u64 {
    let delta = r.datetime - r.now;
    if r.format == "countdown" {
        f64_ceil(delta.max(0.0) / 1000.0) as u64
    } else {
        f64_floor(delta.abs() / 1000.0) as u64
    }
}

fn relative(delta: f64) -> (i64, &'static str) {
    let minutes = f64_ceil(delta / 60_000.0);
    let (divisor, unit) = if minutes.abs() < 60.0 {
        (1.0, "minute")
    } else if minutes.abs() < 1440.0 {
        (60.0, "hour")
    } else if minutes.abs() < 43_200.0 {
        (1440.0, "day")
    } else if minutes.abs() < 525_600.0 {
        (43_200.0, "month")
    } else {
        (525_600.0, "year")
    };
    (f64_round(minutes / divisor) as i64, unit)
}

fn duration_shape(r: &TimeRequest<'_>) -> u32 {
    let hours = seconds(r) / 3600;
    if hours == 0 {
        0
    } else {
        hours.ilog10() + 1
    }
}

fn relative_delay(datetime: f64, now: f64) -> f64 {
    let minutes = f64_ceil((datetime - now) / 60_000.0);
    let current = relative(datetime - now);
    let mut lo = 1;
    let mut hi = 525_600;
    while lo < hi {
        let mid = (lo + hi) / 2;
        if relative((minutes - f64::from(mid)) * 60_000.0) == current {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    60_000.0 - f64_rem_euclid(now - datetime, 60_000.0) + f64::from(lo - 1) * 60_000.0
}

fn english(r: &TimeRequest<'_>) -> Option<String> {
    if !instant(r.datetime) || !exact_schema::bars::TIME_FORMATS.contains(&r.format) {
        return None;
    }
    if matches!(r.format, "timer" | "countdown") {
        let s = seconds(r);
        return Some(if s >= 3600 {
            format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
        } else {
            format!("{:02}:{:02}", s / 60, s % 60)
        });
    }
    if r.format == "relative" {
        let (n, unit) = relative(r.datetime - r.now);
        if n == 0 {
            return Some("now".into());
        }
        let unit = match unit {
            "minute" => "min.",
            "hour" => "hr.",
            "month" => "mo.",
            "year" => "yr.",
            _ => {
                if n.abs() == 1 {
                    "day"
                } else {
                    "days"
                }
            }
        };
        return Some(if n < 0 {
            format!("{} {unit} ago", n.abs())
        } else {
            format!("in {n} {unit}")
        });
    }
    let wall = r.datetime + r.utc_offset * 60_000.0;
    let days = f64_floor(wall / 86_400_000.0) as i64;
    let (year, month, day) = civil(days);
    let name = MONTHS[month as usize - 1];
    Some(match r.format {
        "date-short" => format!("{month}/{day}/{:02}", year % 100),
        "date-medium" => format!("{} {day}, {year}", &name[..3]),
        "date-long" => format!("{name} {day}, {year}"),
        "date-full" => format!(
            "{}, {name} {day}, {year}",
            WEEKDAYS[(days + 4).rem_euclid(7) as usize]
        ),
        _ => {
            let rem = f64_rem_euclid(wall, 86_400_000.0);
            let rem = if rem >= 86_400_000.0 { 0.0 } else { rem };
            let s = (rem / 1000.0) as u64;
            let h = s / 3600;
            let period = if h < 12 { "AM" } else { "PM" };
            let h = if h % 12 == 0 { 12 } else { h % 12 };
            if r.format == "time-short" {
                format!("{h}:{:02} {period}", s / 60 % 60)
            } else {
                format!("{h}:{:02}:{:02} {period}", s / 60 % 60, s % 60)
            }
        }
    })
}

fn reservation(r: &TimeRequest<'_>, text: &str) -> String {
    if r.format == "relative" {
        let mut values = vec!["in 59 min, 59 sec".into(), "59 min, 59 sec ago".into()];
        for minutes in [
            59.0,
            23.0 * 60.0,
            29.0 * 1440.0,
            11.0 * 43_200.0,
            9998.0 * 525_600.0,
        ] {
            for sign in [-1.0, 1.0] {
                let q = TimeRequest {
                    datetime: 0.0,
                    now: sign * minutes * 60_000.0,
                    ..*r
                };
                if let Some(v) = english(&q) {
                    values.push(v);
                }
            }
        }
        return values.join("\n");
    }
    if matches!(r.format, "timer" | "countdown") {
        // The English formatter uses ASCII digits. Reserve one more hour digit
        // for elapsed time, and the initial fields for a countdown.
        let model = if r.format == "timer" {
            format!("{}:00:00", 10_u64.pow(duration_shape(r)))
        } else {
            text.to_owned()
        };
        let mut candidates = String::new();
        for digit in '0'..='9' {
            candidates.extend(
                model
                    .chars()
                    .map(|c| if c.is_ascii_digit() { digit } else { c }),
            );
            candidates.push('\n');
        }
        candidates.push_str(&model);
        return candidates;
    }
    text.to_owned()
}

/// Wall clock origin and locale context for `<time datetime=...>`.
#[derive(Clone, Debug, PartialEq)]
pub struct TimeContext {
    pub epoch_at_zero: f64,
    pub utc_offset: f64,
    pub locale: String,
    pub time_zone: String,
}

impl Default for TimeContext {
    fn default() -> Self {
        Self {
            epoch_at_zero: 0.0,
            utc_offset: 0.0,
            locale: "en-US".into(),
            time_zone: "UTC".into(),
        }
    }
}

impl TimeContext {
    pub fn from_host_facts(facts: &exact_core_data::host_facts::HostFacts) -> Self {
        Self {
            epoch_at_zero: facts.epoch_at_zero,
            utc_offset: facts.utc_offset,
            locale: facts.locale.clone(),
            time_zone: facts.time_zone.clone(),
        }
    }
}

#[derive(Clone, Default)]
struct LiveNode {
    is_time: bool,
    datetime: Option<f64>,
    format: Option<String>,
    due: Option<f64>,
    text: Option<String>,
    reserve: Option<String>,
    duration_shape: u32,
}

#[derive(Clone, Default)]
struct Interval {
    start: Option<f64>,
    end: Option<f64>,
    value: Option<f64>,
    due: Option<f64>,
}

impl Interval {
    fn refresh(
        &mut self,
        turn: &mut Turn<'_>,
        columns: &'static crate::ColumnLink,
        id: SlotId,
        now_ms: f64,
        epoch: f64,
    ) -> Result<bool, CoreFault> {
        let now = epoch + now_ms;
        let range = self
            .start
            .zip(self.end)
            .filter(|&(a, b)| instant(a) && instant(b) && b > a);
        let value = range.map(|(a, b)| ((now - a) / (b - a)).clamp(0., 1.));
        self.due = range.and_then(|(start, end)| {
            if now < start {
                Some(start - epoch)
            } else if now < end {
                Some((now_ms + 1000. - f64_rem_euclid(now - start, 1000.)).min(end - epoch))
            } else {
                None
            }
        });
        // Retain both inputs even when neither can be published. An edit to
        // just one endpoint can restore the entire range in the next turn.
        if range.is_none() || self.value.is_none() {
            for (prop, number) in [
                (PropId::Start, range.map(|r| r.0)),
                (PropId::End, range.map(|r| r.1)),
                (PropId::Max, range.map(|_| 1.)),
            ] {
                let kind = (columns.kind)(prop as u16).ok_or(CoreFault::InvalidPlan)?;
                if !(columns.publish)(
                    columns.store,
                    turn,
                    id,
                    prop as u16,
                    kind,
                    number.map(exact_plan::Value::Number).as_ref(),
                )? {
                    return Err(CoreFault::TypeMismatch);
                }
            }
            turn.progress_present(id, range.is_some())?;
        }
        if self.value == value {
            return Ok(false);
        }
        if let Some(fraction) = value {
            turn.set_string_property(id, StringProperty::Value, &exact_num::js(fraction))?;
        } else {
            turn.clear_string_property(id, StringProperty::Value)?;
        }
        self.value = value;
        Ok(true)
    }
}

/// Staged with the turn so a refusal preserves the committed presentation and deadlines.
#[derive(Clone)]
pub(crate) struct LiveTimes {
    pub(crate) context: TimeContext,
    pub(crate) context_changed: bool,
    columns: &'static crate::ColumnLink,
    nodes: BTreeMap<SlotId, LiveNode>,
    intervals: BTreeMap<SlotId, Interval>,
}

impl LiveTimes {
    pub(crate) fn new(
        columns: &'static crate::ColumnLink,
        facts: Option<&exact_core_data::host_facts::HostFacts>,
    ) -> Self {
        let context = facts.map(TimeContext::from_host_facts).unwrap_or_default();
        Self {
            context_changed: false,
            context,
            columns,
            nodes: BTreeMap::new(),
            intervals: BTreeMap::new(),
        }
    }

    pub(crate) fn due(&self) -> Option<f64> {
        self.nodes
            .values()
            .filter_map(|v| v.due)
            .chain(self.intervals.values().filter_map(|v| v.due))
            .reduce(f64::min)
    }

    #[cfg(not(exact_core_no_std))]
    pub(crate) fn reservation(&self, id: SlotId) -> Option<&str> {
        self.nodes.get(&id)?.reserve.as_deref()
    }

    pub(crate) fn has_text(&self, id: SlotId) -> bool {
        self.nodes.get(&id).is_some_and(|v| v.text.is_some())
    }

    pub(crate) fn stage(
        &self,
        turn: &mut Turn<'_>,
        names: &mut exact_core::scene_names::Names,
        now_ms: f64,
        context: &TimeContext,
    ) -> Result<(Self, bool), CoreFault> {
        let mut next = self.clone();
        let reset = self.context_changed || self.context != *context;
        if reset {
            next.context_changed = false;
            next.context.clone_from(context);
        }
        turn.for_each_time_write(
            PropId::Datetime as u16,
            PropId::TimeFormat as u16,
            [PropId::Start as u16, PropId::End as u16],
            |id, write| match write {
                TimeWrite::Removed => {
                    next.nodes.remove(&id);
                    next.intervals.remove(&id);
                }
                TimeWrite::Tag(Some("time")) => next.nodes.entry(id).or_default().is_time = true,
                TimeWrite::Tag(_) => {
                    if let Some(node) = next.nodes.get_mut(&id) {
                        node.is_time = false;
                    }
                }
                TimeWrite::Datetime(dt) => next.nodes.entry(id).or_default().datetime = dt,
                TimeWrite::Format(fmt) => {
                    next.nodes.entry(id).or_default().format = fmt.map(Into::into)
                }
                TimeWrite::Start(start) => {
                    let interval = next.intervals.entry(id).or_default();
                    interval.start = start;
                    interval.due = Some(now_ms);
                }
                TimeWrite::End(end) => {
                    let interval = next.intervals.entry(id).or_default();
                    interval.end = end;
                    interval.due = Some(now_ms);
                }
            },
        );
        let mut mutated = false;
        next.intervals.retain(|id, _| turn.is_live(*id));
        for (&id, interval) in &mut next.intervals {
            if reset || interval.due.is_some_and(|due| due <= now_ms) {
                mutated |=
                    interval.refresh(turn, self.columns, id, now_ms, context.epoch_at_zero)?;
            }
        }
        next.nodes.retain(|id, _| turn.is_live(*id));
        let now = context.epoch_at_zero + now_ms;
        for (&id, live) in &mut next.nodes {
            let changed = reset
                || self.nodes.get(&id).is_none_or(|old| {
                    old.is_time != live.is_time
                        || old.datetime != live.datetime
                        || old.format != live.format
                });
            if !changed && !live.due.is_some_and(|due| due <= now_ms) {
                continue;
            }
            let request = live
                .datetime
                .filter(|_| live.is_time)
                .map(|datetime| TimeRequest {
                    datetime,
                    now,
                    format: live.format.as_deref().unwrap_or("date-medium"),
                    utc_offset: context.utc_offset,
                });
            let text = request.as_ref().and_then(english);
            if let (Some(request), Some(text)) = (request, &text) {
                let shape = duration_shape(&request);
                if changed || (request.format == "timer" && shape > live.duration_shape) {
                    live.duration_shape = shape;
                    let reserve = reservation(&request, text);
                    if live.reserve.as_ref() != Some(&reserve) {
                        turn.set_text_reservation(id, Some(&reserve))?;
                        live.reserve = Some(reserve);
                        mutated = true;
                    }
                }
                let datetime = request.datetime;
                live.due = match request.format {
                    "relative" => Some(now_ms + relative_delay(datetime, now)),
                    "timer" | "countdown" if request.format != "countdown" || datetime > now => {
                        Some(now_ms + 1000.0 - f64_rem_euclid(now - datetime, 1000.0))
                    }
                    _ => None,
                };
            } else {
                live.due = None;
                if live.reserve.take().is_some() {
                    turn.set_text_reservation(id, None)?;
                    mutated = true;
                }
            }
            if live.text != text {
                turn.text_present(id, text.is_some())?;
                turn.set_text(id, text.as_deref().unwrap_or(""))?;
                if names.role(id).is_some() {
                    names.show(id, text.is_some())?;
                }
                live.text = text;
                mutated = true;
            }
        }
        next.nodes.retain(|_, live| live.is_time);
        Ok((next, mutated))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_time_wraps_tiny_negative_wall_to_midnight_not_noon() {
        let req = TimeRequest {
            datetime: 0.0,
            now: 0.0,
            format: "time-short",
            utc_offset: -1e-15,
        };
        assert_eq!(english(&req).as_deref(), Some("12:00 AM"));
        let med = TimeRequest {
            format: "time-medium",
            ..req
        };
        assert_eq!(english(&med).as_deref(), Some("12:00:00 AM"));
    }
}
