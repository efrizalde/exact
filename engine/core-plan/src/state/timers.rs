//! Interval timers (`after` / `every`, gated and keyed) settled inside each core turn.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;

const FRAME_MS: f64 = 1000.0 / 60.0;

/// Frame timer rows store `interval_ms == 0` and beat at the 60 Hz virtual frame.
pub(super) fn row_interval(row: &exact_plan::TimersRow) -> f64 {
    if row.frame {
        FRAME_MS
    } else {
        row.interval_ms as f64
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum TimerKey {
    Str(String),
    Num(u64),
    Bool(bool),
}

impl TimerKey {
    fn from_value(v: &Value) -> Option<Self> {
        match v {
            Value::Number(n) if n.is_finite() => {
                Some(Self::Num((if *n == 0.0 { 0.0 } else { *n }).to_bits()))
            }
            Value::Bool(b) => Some(Self::Bool(*b)),
            other => other.as_str().map(|s| Self::Str(s.to_owned())),
        }
    }
}

/// Virtual 60 Hz frame beat matching Lean's `virtualFrame base k = base + k * 1000 / 60`
/// (`semantics/Contract/Runtime.lean:669`, `LLP 1258.003` D3): multiply before dividing so
/// 6 frames land at exact `base + 100.0 ms` and 60 frames land at exact `base + 1000.0 ms`.
pub(super) fn virtual_frame(base: f64, k: u64) -> f64 {
    base + (k as f64) * 1000.0 / 60.0
}

#[derive(Clone)]
pub(super) struct TimerSlot {
    gate: Vec<Step>,
    key: Vec<Step>,
    pub(super) armed: bool,
    pub(super) current_key: Option<TimerKey>,
    pub(super) next_ms: f64,
    /// Virtual-frame anchor and beat counter (`k >= 1`) for `every(frame)` timers.
    pub(super) frame_base: f64,
    pub(super) frame_k: u64,
    /// True when the last live firing re-keyed or re-armed this timer so live completion
    /// rescheduling anchors at `done + interval` rather than the discarded `nominal` phase.
    pub(super) rearmed_live: bool,
}

#[derive(Clone, Debug)]
pub(super) struct TimerUpdate {
    index: usize,
    armed: bool,
    key: Option<TimerKey>,
    next_ms: f64,
    frame_base: f64,
    frame_k: u64,
}

pub(super) fn init<const DATA: bool>(
    p: &Plan,
    lower: fn(&[u8]) -> Result<Vec<Step>, String>,
    state: &mut State,
    questions: &BTreeMap<usize, exact_core_data::Question>,
) -> Result<(), String> {
    if p.timers.is_empty() {
        return Ok(());
    }
    let now = state.now_ms;
    let mut slots = Vec::with_capacity(p.timers.len());
    for row in &p.timers {
        let gate = if row.gated {
            lower(&p.code_at(row.gate))?
        } else {
            Vec::new()
        };
        let key = if row.keyed {
            lower(&p.code_at(row.key))?
        } else {
            Vec::new()
        };
        let immediate = !(row.gated || row.keyed || row.change);
        slots.push(TimerSlot {
            gate,
            key,
            armed: immediate,
            current_key: None,
            next_ms: if immediate {
                if row.frame {
                    virtual_frame(now, 1)
                } else {
                    now + row_interval(row)
                }
            } else {
                f64::INFINITY
            },
            frame_base: now,
            frame_k: 1,
            rearmed_live: false,
        });
    }
    state.timers = slots;
    let changes = BTreeMap::new();
    let updates = gate_step::<DATA>(p, state, &changes, Some(questions), now)
        .map_err(|e| format!("timer boot: {e:?}"))?;
    apply(&mut state.timers, updates);
    Ok(())
}

/// Evaluate gated/keyed timers against the candidate settled state inside the turn's
/// transaction boundary. A trap or non-key value refuses the whole turn cleanly.
pub(super) fn gate_step<const DATA: bool>(
    p: &Plan,
    state: &State,
    changes: &BTreeMap<usize, Value>,
    questions: Option<&BTreeMap<usize, exact_core_data::Question>>,
    now_ms: f64,
) -> Result<Vec<TimerUpdate>, ActionError> {
    if state.timers.is_empty() {
        return Ok(Vec::new());
    }
    let run = state.run.ok_or(ActionError::MissingRouter)?;
    let mut updates = Vec::new();
    for (i, (row, slot)) in p.timers.iter().zip(&state.timers).enumerate() {
        if !(row.gated || row.keyed) {
            continue;
        }
        let mut scope = Image::<DATA>::new(state, changes);
        scope.questions = questions;
        let on = if row.gated {
            run(&slot.gate, p, &mut scope).map_err(ActionError::Trap)? == Value::Bool(true)
        } else {
            true
        };
        let key = if row.keyed && on {
            let value = run(&slot.key, p, &mut scope).map_err(ActionError::Trap)?;
            Some(TimerKey::from_value(&value).ok_or_else(|| {
                ActionError::Trap(if matches!(value, Value::Number(_)) {
                    Trap::NonFiniteKey { pc: 0 }
                } else {
                    Trap::TypeMismatch {
                        pc: 0,
                        op: Opcode::Return,
                    }
                })
            })?)
        } else {
            None
        };
        if slot.armed != on || slot.current_key != key {
            updates.push(TimerUpdate {
                index: i,
                armed: on,
                key,
                next_ms: if !on {
                    f64::INFINITY
                } else if row.change && row.interval_ms == 0 {
                    state.change_key.unwrap_or(now_ms)
                } else if row.frame {
                    virtual_frame(now_ms, 1)
                } else {
                    now_ms + row_interval(row)
                },
                frame_base: now_ms,
                frame_k: 1,
            });
        }
    }
    Ok(updates)
}

pub(super) fn apply(timers: &mut [TimerSlot], updates: Vec<TimerUpdate>) {
    for u in updates {
        let slot = &mut timers[u.index];
        slot.armed = u.armed;
        slot.current_key = u.key;
        slot.next_ms = u.next_ms;
        slot.frame_base = u.frame_base;
        slot.frame_k = u.frame_k;
        slot.rearmed_live = false;
    }
}

pub(super) fn due(timers: &[TimerSlot], plan: &Plan, pending: bool) -> Option<(f64, usize)> {
    timers
        .iter()
        .enumerate()
        .filter(|(_, t)| t.armed && t.next_ms.is_finite())
        .filter(|(i, _)| !pending || plan.timers[*i].wait != 2)
        .map(|(i, t)| (t.next_ms, i))
        .min_by(|(a, ia), (b, ib)| {
            a.total_cmp(b)
                .then((plan.timers[*ia].wait == 4).cmp(&(plan.timers[*ib].wait == 4)))
                .then(ia.cmp(ib))
        })
}

/// The first beat of a timer's phase (`beat + k * interval`) strictly after `t` and `beat`.
#[cfg(not(exact_core_no_std))]
fn floor_f64(x: f64) -> f64 {
    x.floor()
}
#[cfg(exact_core_no_std)]
fn floor_f64(x: f64) -> f64 {
    libm::floor(x)
}

pub(super) fn beat_after(beat: f64, interval: f64, t: f64) -> f64 {
    let mut k = (floor_f64((t - beat) / interval) + 1.0).max(1.0);
    while k > 1.0 && beat + (k - 1.0) * interval > t {
        k -= 1.0;
    }
    while beat + k * interval <= t {
        k += 1.0;
    }
    beat + k * interval
}

/// Fire one due interval timer in its own turn.
#[inline(never)]
pub(super) fn step<const DATA: bool, const SELECT: u32>(
    session: &mut Session<DATA, SELECT>,
    index: usize,
    live: bool,
    cutoff: f64,
) -> Result<Vec<SlotsId>, ActionError> {
    let row = &session.plan.timers[index];
    let (once, is_frame, interval, action) = (
        row.once || row.change,
        row.frame,
        row_interval(row),
        row.action,
    );
    let (nominal, old_key, old_change_key, frame_base, frame_k) = {
        let state = session.state.as_ref().ok_or(ActionError::MissingRouter)?;
        let slot = &state.timers[index];
        (
            slot.next_ms,
            slot.current_key.clone(),
            state.change_key,
            slot.frame_base,
            slot.frame_k,
        )
    };
    let next_k = frame_k.saturating_add(1);
    let next_ms = if once {
        f64::INFINITY
    } else if live {
        beat_after(nominal, interval, session.now_ms.max(cutoff))
    } else if is_frame {
        virtual_frame(frame_base, next_k)
    } else {
        nominal + interval
    };
    if !once && (!next_ms.is_finite() || next_ms <= nominal) {
        return Err(ActionError::ClockOutOfRange);
    }
    {
        let state = session.state.as_mut().ok_or(ActionError::MissingRouter)?;
        state.timers[index].next_ms = next_ms;
        if is_frame && !live {
            state.timers[index].frame_k = next_k;
        }
        state.timers[index].rearmed_live = false;
        state.change_key = Some(nominal);
    }
    let result = session.invoke(action, &[], Context::default(), |_, _| Ok(()));
    if let Some(state) = session.state.as_mut() {
        state.change_key = old_change_key;
    }
    if live && !once && result.is_ok() {
        let done = session.now_ms;
        if let Some(state) = session.state.as_mut() {
            let slot = &mut state.timers[index];
            if slot.armed {
                if slot.current_key == old_key && slot.next_ms == next_ms {
                    slot.next_ms = beat_after(nominal, interval, done.max(cutoff));
                } else {
                    slot.rearmed_live = true;
                    slot.next_ms = done + interval;
                }
            }
        }
    }
    result
}

pub(super) fn reschedule_live(
    row: &exact_plan::TimersRow,
    slot: &mut TimerSlot,
    nominal: f64,
    done: f64,
    cutoff: f64,
) {
    if !(row.once || row.change) && slot.armed {
        let interval = row_interval(row);
        slot.next_ms = if slot.rearmed_live {
            done + interval
        } else {
            beat_after(nominal, interval, done.max(cutoff))
        };
    }
}

#[cfg(test)]
mod tests;
