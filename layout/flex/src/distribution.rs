//! CSS §9.7. Round and item cursors survive a budget boundary.
use crate::geometry::{U, ZERO};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_layout_unit::FlexItem;
/// A flex factor as the pinned browser holds it: single precision, widened
/// exactly. One that is not positive, or not a number, is zero, and an
/// infinite one is the largest finite value.
pub(crate) fn factor(v: f32) -> f64 {
    if v > 0. {
        f64::from(v.min(f32::MAX))
    } else {
        0.
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Target {
    pub css: FlexItem,
    pub size: U,
    frozen: bool,
    weight: f64,
    /// The binary64 sum, in CSS order, of the weights of the unfrozen
    /// items up to and including this one.
    pub through: f64,
    violation: i64,
}

impl Target {
    pub fn new(css: FlexItem) -> Self {
        Self {
            size: css.base,
            css,
            frozen: false,
            weight: 0.,
            through: 0.,
            violation: 0,
        }
    }
    pub fn hypothetical(&self) -> U {
        self.css.base.min(self.css.max).max(self.css.min).max(ZERO)
    }
}

/// Shares run from the last CSS item to the first. Rounding each share
/// also reduces the space left for the next item (CSS Flexbox 1 §9.7).
#[derive(Default)]
pub(crate) struct PhaseShares {
    remaining: i64,
}

impl PhaseShares {
    pub fn new(remaining: i64) -> Self {
        Self { remaining }
    }

    /// The share of an item of this `weight`, where `through` is the sum
    /// of the weights from the first unfrozen item to this one, added in
    /// CSS order in binary64. That sum is the weights left; the pinned
    /// browser does not form it by subtracting the weights already served.
    pub fn next(&mut self, weight: f64, through: f64) -> i64 {
        if weight == 0. {
            return 0;
        }
        // The pinned browser divides the weight by the weights left before
        // it multiplies, both in binary64, and rounds half away from zero.
        // A share of exactly half a unit falls to whichever side that
        // ratio's last bit puts it.
        let ratio = weight / through;
        #[cfg(not(exact_core_no_std))]
        let share = (self.remaining as f64 * ratio).round() as i64;
        #[cfg(exact_core_no_std)]
        let share = libm::round(self.remaining as f64 * ratio) as i64;
        self.remaining -= share;
        share
    }
}

#[derive(Clone, Copy)]
enum Pass {
    Initial,
    Freeze(core::cmp::Ordering),
    Shares,
}

pub(crate) struct Resolution {
    index: usize,
    pass: Pass,
    growing: bool,
    capacity: i64,
    initial: i64,
    free: i64,
    /// The unfrozen factors and weights, each added in CSS order in
    /// binary64.
    factors: f64,
    weights: f64,
    violations: i64,
    shares: PhaseShares,
}

impl Resolution {
    pub fn new(capacity: i64, growing: bool) -> Self {
        Self {
            index: 0,
            pass: Pass::Initial,
            capacity,
            growing,
            initial: capacity,
            free: capacity,
            factors: 0.,
            weights: 0.,
            violations: 0,
            shares: PhaseShares::default(),
        }
    }
    fn round(&mut self) {
        self.pass = Pass::Freeze(self.violations.cmp(&0));
        self.weights = 0.;
        self.free = self.capacity;
        self.factors = 0.;
        self.violations = 0;
    }
    /// One item, or one round boundary. No input-sized atomic distribution.
    pub fn step(&mut self, items: &mut [Target]) -> bool {
        if self.index == items.len() {
            self.index = 0;
            match self.pass {
                Pass::Initial | Pass::Freeze(_) => {
                    if matches!(self.pass, Pass::Initial) {
                        self.initial = self.free;
                    }
                    // Every unfrozen factor is positive, even for a zero base.
                    if self.factors == 0. {
                        return true;
                    }
                    // Factors that sum below one share out that part of
                    // the initial free space, in whole units toward zero.
                    if self.factors < 1. {
                        let part = (self.initial as f64 * self.factors) as i64;
                        if part.abs() < self.free.abs() {
                            self.free = part;
                        }
                    }
                    self.shares = PhaseShares::new(self.free);
                    self.pass = Pass::Shares;
                }
                Pass::Shares if self.violations == 0 => return true,
                Pass::Shares => self.round(),
            }
            return false;
        }
        let index = if matches!(self.pass, Pass::Shares) {
            items.len() - self.index - 1
        } else {
            self.index
        };
        let t = &mut items[index];
        self.index += 1;
        let base = i64::from(t.css.base.raw());
        if matches!(self.pass, Pass::Shares) {
            if !t.frozen {
                let raw = base + self.shares.next(t.weight, t.through);
                let clamped = raw
                    .min(t.css.max.raw().into())
                    .max(t.css.min.raw().into())
                    .max(0);
                t.size = U::from_raw(clamped as i32);
                t.violation = clamped - raw;
                self.violations += t.violation;
            }
            return false;
        }
        let weight = factor(if self.growing {
            t.css.grow
        } else {
            t.css.shrink
        });
        match self.pass {
            Pass::Initial => {
                let hyp = t.hypothetical();
                t.frozen = weight == 0.
                    || if self.growing {
                        t.css.base > hyp
                    } else {
                        t.css.base < hyp
                    };
                t.size = if t.frozen { hyp } else { t.css.base };
            }
            Pass::Freeze(sign) => t.frozen |= t.violation.cmp(&0) == sign,
            Pass::Shares => unreachable!(),
        }
        // Freezing one item does not consult its neighbours. Collect the
        // next round's weights in this same forward pass, still in CSS order.
        if t.frozen {
            self.free -= i64::from(t.size.raw());
        } else {
            self.free -= base;
            self.factors += weight;
            // A shrink weight is the binary64 product of the
            // factor and the base, each held exactly.
            t.weight = if self.growing {
                weight
            } else {
                weight * f64::from(t.css.base.raw().max(0))
            };
            self.weights += t.weight;
            t.through = self.weights;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A factor as the batch rule holds it, written apart from the solver's:
    /// one that is not a number or not positive is zero, and an infinite one
    /// is the largest finite single-precision value.
    fn held(v: f32) -> f64 {
        if v.is_nan() || v <= 0. {
            0.
        } else if v.is_infinite() {
            f64::from(f32::MAX)
        } else {
            f64::from(v)
        }
    }

    // A batch rendition of the captured flex rule. The resumable solver
    // must agree across suspension points, when a weight or a sum is wider
    // than binary64, at factors from 2^-100 to 2^100, and at an infinite
    // factor or one that is not a number.
    fn reference(capacity: U, items: &[FlexItem]) -> Vec<U> {
        batch(capacity, items, held)
    }

    fn batch(capacity: U, items: &[FlexItem], held: fn(f32) -> f64) -> Vec<U> {
        let clamp = |i: usize, raw: f64| {
            raw.min(f64::from(items[i].max.raw()))
                .max(f64::from(items[i].min.raw()))
                .max(0.)
        };
        let base: Vec<_> = items.iter().map(|i| f64::from(i.base.raw())).collect();
        let hypothetical: Vec<_> = base.iter().enumerate().map(|(i, &n)| clamp(i, n)).collect();
        let capacity = f64::from(capacity.raw());
        let growing = hypothetical.iter().sum::<f64>() < capacity;
        let factors: Vec<_> = items
            .iter()
            .map(|i| held(if growing { i.grow } else { i.shrink }))
            .collect();
        let mut frozen: Vec<_> = (0..items.len())
            .map(|i| {
                factors[i] == 0.
                    || if growing {
                        base[i] > hypothetical[i]
                    } else {
                        base[i] < hypothetical[i]
                    }
            })
            .collect();
        let mut sizes = hypothetical.clone();
        let free = |sizes: &[f64], frozen: &[bool]| {
            capacity
                - (0..items.len())
                    .map(|i| if frozen[i] { sizes[i] } else { base[i] })
                    .sum::<f64>()
        };
        let initial = free(&sizes, &frozen);
        for round in 0.. {
            // A round that does not end the loop freezes an item.
            assert!(round <= items.len(), "a round froze no item");
            let active: Vec<_> = (0..items.len()).filter(|&i| !frozen[i]).collect();
            let sum = active.iter().map(|&i| factors[i]).sum::<f64>();
            let mut remaining = free(&sizes, &frozen);
            if sum < 1. {
                #[cfg(not(exact_core_no_std))]
                let limited = (initial * sum).trunc();
                #[cfg(exact_core_no_std)]
                let limited = libm::trunc(initial * sum);
                if limited.abs() < remaining.abs() {
                    remaining = limited;
                }
            }
            let weight = |i| factors[i] * if growing { 1. } else { f64::max(base[i], 0.) };
            let weights: Vec<_> = active.iter().map(|&i| weight(i)).collect();
            let mut violations = Vec::new();
            for (k, i) in active.into_iter().enumerate().rev() {
                let weight = weights[k];
                // The weights left are added again from the first.
                let total = weights[..=k].iter().sum::<f64>();
                let share = if weight == 0. {
                    0.
                } else {
                    #[cfg(not(exact_core_no_std))]
                    let s = (remaining * (weight / total)).round();
                    #[cfg(exact_core_no_std)]
                    let s = libm::round(remaining * (weight / total));
                    s
                };
                remaining -= share;
                let desired = base[i] + share;
                sizes[i] = clamp(i, desired);
                violations.push((i, sizes[i] - desired));
            }
            let violation = violations.iter().map(|(_, v)| *v).sum::<f64>();
            if violation == 0. {
                break;
            }
            for (i, v) in violations {
                frozen[i] = v != 0. && v.signum() == violation.signum();
            }
        }
        sizes.into_iter().map(|n| U::from_raw(n as i32)).collect()
    }

    /// One zero-base item growing by an infinite factor, or one that is not
    /// a number, in one unit of space: the solver bounds the first and
    /// takes the unit, and gives the second nothing, as the reference does.
    /// Seed: a reference that widens the infinite factor as it stands forms
    /// infinity over infinity and freezes nothing.
    #[test]
    fn non_finite_factors_are_held_alike_in_both_writings() {
        let item = |grow| FlexItem {
            base: ZERO,
            min: ZERO,
            max: U::from_raw(i32::MAX),
            grow,
            shrink: 1.,
        };
        for (grow, size) in [(f32::INFINITY, 1), (f32::NAN, 0)] {
            let mut targets = vec![Target::new(item(grow))];
            let mut resolution = Resolution::new(1, true);
            // A frozen target needs one visit and a pass boundary. A
            // flexible one needs the reverse share and its boundary as well.
            let visits = (1..).find(|_| resolution.step(&mut targets)).unwrap();
            assert_eq!(visits, if size == 0 { 2 } else { 4 });
            assert_eq!(targets[0].size, U::from_raw(size), "{grow}");
            assert_eq!(reference(U::from_raw(1), &[item(grow)]), [targets[0].size]);
        }
        let capped = FlexItem {
            max: ZERO,
            ..item(1.)
        };
        let mut targets = [Target::new(capped), Target::new(item(1.))];
        let mut rounds = Resolution::new(2, true);
        // The first item freezes after the first round. A second forward
        // pass and its reverse shares suffice to give both units to the other.
        assert_eq!((1..).find(|_| rounds.step(&mut targets)), Some(12));
        assert_eq!(targets.map(|t| t.size), [ZERO, U::from_raw(2)]);
        let widened = std::panic::catch_unwind(|| {
            batch(U::from_raw(1), &[item(f32::INFINITY)], |v| f64::from(v))
        });
        assert!(widened.is_err());
    }

    #[test]
    fn resumable_rounds_match_the_batch_rule() {
        let mut state = 139u64;
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 32) as u32
        };
        let factors = [
            0.,
            0.25,
            0.75,
            1.,
            2.3,
            1.0 / 1048576.,
            1048576.,
            1. + f32::EPSILON,
            2f32.powi(-100),
            2f32.powi(100),
            3e-30,
            f32::INFINITY,
            f32::NAN,
        ];
        for case in 0..400 {
            let count = 1 + (next() % 70) as usize;
            let mut items = Vec::new();
            for _ in 0..count {
                let base = U::from_raw((next() % (1 << 28)) as i32 - (1 << 18));
                let min = U::from_raw((next() % (1 << 20)) as i32);
                let max = U::from_raw((next() % (1 << 29)) as i32);
                items.push(FlexItem {
                    base,
                    min,
                    max,
                    grow: factors[next() as usize % factors.len()],
                    shrink: factors[next() as usize % factors.len()],
                });
            }
            let cap = U::from_raw((next() >> 1) as i32);
            let expected = reference(cap, &items);
            let mut targets: Vec<_> = items.into_iter().map(Target::new).collect();
            let hyp = targets
                .iter()
                .map(|t| i64::from(t.hypothetical().raw()))
                .sum::<i64>();
            let mut resolution = Resolution::new(cap.raw().into(), hyp < i64::from(cap.raw()));
            while !resolution.step(&mut targets) {}
            assert_eq!(
                targets.iter().map(|t| t.size).collect::<Vec<_>>(),
                expected,
                "case {case}"
            );
        }
    }
}
