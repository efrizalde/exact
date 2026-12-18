//! Wheel input waiting for DirectWrite. The new field height and row
//! pitch decide how far each turn moves, so keep distances in lines.
#[derive(Default)]
pub(super) struct Wheel(Vec<Run>);

struct Run {
    lines: i32,
    count: u8,
}

// Bound both storage and the work of walking through intervening rows.
const RUNS: usize = 64;
const REPEATS: u8 = 8;

impl Wheel {
    pub(super) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(super) fn full(&self) -> bool {
        self.0.len() == RUNS
    }

    pub(super) fn steps(&self) -> impl Iterator<Item = i32> + '_ {
        self.0
            .iter()
            .flat_map(|run| std::iter::repeat_n(run.lines, usize::from(run.count)))
    }

    pub(super) fn push(&mut self, lines: i32) {
        debug_assert!(!self.full());
        match self.0.last_mut() {
            Some(run) if run.lines == lines && run.count < REPEATS => run.count += 1,
            _ => self.0.push(Run { lines, count: 1 }),
        }

        // At an edge a turn and its inverse need not cancel. Three
        // equal steps forward, back, forward always end one step ahead
        // (clipped). Fold a reversal only when both flanks cover it.
        while let [.., first, back, last] = self.0.as_mut_slice() {
            if first.lines != last.lines
                || first.lines.checked_neg() != Some(back.lines)
                || first.count < back.count
                || last.count < back.count
            {
                break;
            }
            let count = first.count - back.count + last.count;
            if count > REPEATS {
                break;
            }
            first.count = count;
            self.0.pop();
            self.0.pop();
        }
    }
}
