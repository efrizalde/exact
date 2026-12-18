#[derive(Debug, Clone)]
struct SumTree {
    sums: Entries<f64>,
    measured: Entries<u64>,
    base: usize,
    head: usize,
    len: usize,
    zeros: usize,
    #[cfg(test)]
    visits: std::cell::Cell<usize>,
}

pub(crate) struct HeightPreview<'a> {
    tree: &'a SumTree,
    sums: Option<HashMap<usize, f64>>,
}

impl HeightPreview<'_> {
    pub(crate) fn set_height(&mut self, position: usize, height: f64) {
        let mut node = self.tree.base + self.tree.head + position;
        let old = self
            .sums
            .as_ref()
            .and_then(|s| s.get(&node))
            .copied()
            .unwrap_or(self.tree.sums[node]);
        if height == old {
            return;
        }
        let sums = self.sums.get_or_insert_with(HashMap::new);
        sums.insert(node, height);
        while node > 1 {
            node /= 2;
            let left = sums
                .get(&(node * 2))
                .copied()
                .unwrap_or(self.tree.sums[node * 2]);
            let right = sums
                .get(&(node * 2 + 1))
                .copied()
                .unwrap_or(self.tree.sums[node * 2 + 1]);
            sums.insert(node, left + right);
        }
    }

    pub fn total_height(&self) -> f64 {
        self.sums
            .as_ref()
            .and_then(|s| s.get(&1))
            .copied()
            .unwrap_or(self.tree.total())
    }
}

impl SumTree {
    fn min_epoch(&self, range: Range<usize>) -> u64 {
        let (mut left, mut right) = (
            range.start + self.head + self.base,
            range.end + self.head + self.base,
        );
        let mut epoch = u64::MAX;
        while left < right {
            #[cfg(test)]
            self.visits.set(self.visits.get() + 1);
            if left & 1 != 0 {
                epoch = epoch.min(self.measured[left]);
                left += 1;
            }
            if right & 1 != 0 {
                right -= 1;
                epoch = epoch.min(self.measured[right]);
            }
            left /= 2;
            right /= 2;
        }
        epoch
    }
    fn set_epoch(&mut self, index: usize, epoch: u64) {
        self.set_epoch_raw(self.head + index, epoch);
    }
    fn set_epoch_raw(&mut self, raw: usize, mut epoch: u64) {
        let mut node = self.base + raw;
        while self.measured[node] != epoch {
            self.measured[node] = epoch;
            if node == 1 {
                break;
            }
            node /= 2;
            epoch = self.measured[node * 2].min(self.measured[node * 2 + 1]);
        }
    }
    fn capacity(len: usize) -> Result<usize, IndexError> {
        len.max(1)
            .checked_next_power_of_two()
            .and_then(|base| base.checked_mul(2))
            .filter(|&capacity| capacity <= isize::MAX as usize / core::mem::size_of::<f64>())
            .ok_or(IndexError::CapacityOverflow)
    }

    fn empty(len: usize) -> Result<Self, IndexError> {
        let capacity = Self::capacity(len)?;
        Ok(Self {
            sums: vec![0.0; capacity].into(),
            measured: vec![u64::MAX; capacity].into(),
            base: capacity / 2,
            head: 0,
            len: 0,
            zeros: 0,
            #[cfg(test)]
            visits: std::cell::Cell::new(0),
        })
    }

    fn new(rows: &[RowHeight]) -> Result<Self, IndexError> {
        let mut tree = Self::empty(rows.len())?;
        tree.fill(rows);
        if !tree.total().is_finite() {
            return Err(IndexError::ExtentOverflow);
        }
        Ok(tree)
    }

    fn push(
        &mut self,
        row: RowHeight,
        front: bool,
        journal: Option<&mut Journal>,
    ) -> Result<(), IndexError> {
        if (front && self.head == 0) || (!front && self.head + self.len == self.base) {
            // Keep the old tree for exact rollback. Recentring can change sum rounding.
            let mut next = Self::empty(self.len + 2)?;
            next.len = self.len;
            next.zeros = self.zeros;
            next.head = (next.base - self.len) / 2;
            let from = self.base + self.head;
            let to = next.base + next.head;
            next.sums[to..to + self.len].copy_from_slice(&self.sums[from..from + self.len]);
            next.measured[to..to + self.len].copy_from_slice(&self.measured[from..from + self.len]);
            next.rebuild();
            let old = core::mem::replace(self, next);
            if let Some(journal) = journal {
                journal.undo.push(Undo::Tree(Box::new(old)));
            }
        }
        let raw = if front {
            self.head - 1
        } else {
            self.head + self.len
        };
        self.set_raw(raw, row.height, false)?;
        self.set_epoch_raw(raw, row.measured_epoch.unwrap_or(0));
        self.zeros += usize::from(row.height == 0.0);
        if front {
            self.head = raw;
        }
        self.len += 1;
        Ok(())
    }

    fn pop_back(&mut self) {
        self.len -= 1;
        let raw = self.head + self.len;
        let was_zero = self.sums[self.base + raw] == 0.0;
        self.set_raw(raw, 0.0, false).expect("zero fits");
        self.set_epoch_raw(raw, u64::MAX);
        self.zeros -= usize::from(was_zero);
    }

    fn pop_front(&mut self) {
        let raw = self.head;
        let was_zero = self.sums[self.base + raw] == 0.0;
        self.set_raw(raw, 0.0, false).expect("zero fits");
        self.set_epoch_raw(raw, u64::MAX);
        self.zeros -= usize::from(was_zero);
        self.head += 1;
        self.len -= 1;
    }

    /// `previous` is the current row snapshot, retained until the splice commits.
    fn replace(&mut self, rows: &[RowHeight], previous: &[RowHeight]) -> Result<(), IndexError> {
        let capacity = Self::capacity(rows.len())?;
        if capacity != self.sums.len() {
            *self = Self::new(rows)?;
            return Ok(());
        }
        self.fill(rows);
        if !self.total().is_finite() {
            self.fill(previous);
            return Err(IndexError::ExtentOverflow);
        }
        Ok(())
    }

    fn fill(&mut self, rows: &[RowHeight]) {
        let base = self.base;
        if self.len > 0 {
            self.sums[base + self.head..base + self.head + self.len].fill(0.0);
            self.measured[base + self.head..base + self.head + self.len].fill(u64::MAX);
        }
        self.head = (base - rows.len()) / 2;
        self.zeros = 0;
        #[cfg(test)]
        work::count(rows.len());
        for (i, row) in rows.iter().enumerate() {
            let slot = base + self.head + i;
            self.sums[slot] = row.height;
            self.measured[slot] = row.measured_epoch.unwrap_or(0);
            self.zeros += usize::from(row.height == 0.0);
        }
        self.len = rows.len();
        self.rebuild();
    }

    fn rebuild(&mut self) {
        for node in (1..self.base).rev() {
            self.sums[node] = self.sums[node * 2] + self.sums[node * 2 + 1];
            self.measured[node] = self.measured[node * 2].min(self.measured[node * 2 + 1]);
        }
    }

    fn total(&self) -> f64 {
        self.sums[1]
    }

    /// Prune whole zero-height subtrees, including gaps inside the endpoint band.
    /// Work depends on selected rows and tree depth, not on the gap's row count.
    fn positive_ranges(&self, band: &Range<usize>) -> Vec<Range<usize>> {
        let mut ranges = Vec::with_capacity(3);
        if !band.is_empty() {
            if self.zeros == 0 {
                // Keep the usual all-positive window lookup O(log N).
                ranges.push(band.clone());
            } else {
                let raw_band = (band.start + self.head)..(band.end + self.head);
                self.collect_positive(1, 0..self.base, &raw_band, &mut ranges);
                for r in &mut ranges {
                    r.start -= self.head;
                    r.end -= self.head;
                }
            }
        }
        ranges
    }

    fn collect_positive(
        &self,
        node: usize,
        span: Range<usize>,
        band: &Range<usize>,
        ranges: &mut Vec<Range<usize>>,
    ) {
        #[cfg(test)]
        self.visits.set(self.visits.get() + 1);
        if self.sums[node] == 0.0 || span.end <= band.start || span.start >= band.end {
            return;
        }
        if node >= self.base {
            if let Some(last) = ranges.last_mut() {
                if last.end == span.start {
                    last.end = span.end;
                    return;
                }
            }
            ranges.push(span);
            return;
        }
        let middle = span.start + (span.end - span.start) / 2;
        self.collect_positive(node * 2, span.start..middle, band, ranges);
        self.collect_positive(node * 2 + 1, middle..span.end, band, ranges);
    }

    fn set(&mut self, index: usize, height: f64) -> Result<(), IndexError> {
        self.set_raw(self.head + index, height, true)
    }

    fn set_raw(&mut self, raw: usize, height: f64, track_zeros: bool) -> Result<(), IndexError> {
        // Check the new root before publishing any writes; overflow is atomic.
        let mut node = self.base + raw;
        let mut sum = height;
        while node > 1 {
            sum += self.sums[node ^ 1];
            node /= 2;
        }
        if !sum.is_finite() {
            return Err(IndexError::ExtentOverflow);
        }
        let mut node = self.base + raw;
        if track_zeros {
            self.zeros =
                self.zeros - usize::from(self.sums[node] == 0.0) + usize::from(height == 0.0);
        }
        self.sums[node] = height;
        while node > 1 {
            node /= 2;
            self.sums[node] = self.sums[node * 2] + self.sums[node * 2 + 1];
        }
        Ok(())
    }

    fn prefix(&self, end: usize) -> f64 {
        if end == self.len {
            return self.total();
        }
        let mut node = 1;
        let mut span = self.base;
        let mut remaining = self.head + end;
        let mut before = 0.0;
        let mut after = self.total();
        while node < self.base {
            #[cfg(test)]
            self.visits.set(self.visits.get() + 1);
            span /= 2;
            let middle = self.split(node, before, after);
            node *= 2;
            if remaining >= span {
                before = middle;
                node += 1;
                remaining -= span;
            } else {
                after = middle;
            }
        }
        before
    }

    // Different associations of floating-point sums can disagree by an ulp.
    // Share the same parent-bounded splits between prefix and lookup so prefix
    // positions never decrease, and never assign rounding residue to zero rows.
    fn split(&self, node: usize, before: f64, after: f64) -> f64 {
        let left = self.sums[node * 2];
        if left == 0.0 {
            before
        } else if self.sums[node * 2 + 1] == 0.0 {
            after
        } else {
            (before + left).min(after)
        }
    }

    /// inclusive=true finds the first bottom >= offset (end of a half-open band),
    /// false finds the first bottom > offset (start of that band).
    fn find(&self, offset: f64, inclusive: bool) -> Option<usize> {
        if self.len == 0 || self.total() == 0.0 {
            return None;
        }
        let contains = |bottom: f64| {
            if inclusive {
                bottom >= offset
            } else {
                bottom > offset
            }
        };
        if !contains(self.total()) {
            return None;
        }
        let mut node = 1;
        let mut before = 0.0;
        let mut after = self.total();
        while node < self.base {
            #[cfg(test)]
            self.visits.set(self.visits.get() + 1);
            let bottom = self.split(node, before, after);
            node *= 2;
            if contains(bottom) {
                after = bottom;
            } else {
                before = bottom;
                node += 1;
            }
        }
        let index = (node - self.base).checked_sub(self.head)?;
        (index < self.len).then_some(index)
    }
}
