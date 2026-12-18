//! Test-scoped work, shared by the snapshot and the side tables it copies during an apply.
use crate::{Side, Sides, Snapshot, Visit};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Work {
    pub side_rows: usize,
    pub retirement_searches: usize,
    pub entry_reads: usize,
    pub parent_reads: usize,
    pub listings: usize,
    pub parent_writes: usize,
    /// Keys compared while testing visits against the change's entry removals.
    pub removal_probes: usize,
    /// Records copied through side table and incoming row clones.
    pub record_copies: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Counter(Option<Rc<Cell<Option<Work>>>>);

impl Counter {
    pub(crate) fn count(&self, update: impl FnOnce(&mut Work)) {
        if let Some(sample) = &self.0 {
            if let Some(mut work) = sample.get() {
                update(&mut work);
                sample.set(Some(work));
            }
        }
    }

    pub(crate) fn finish(&self) -> Work {
        self.0.as_ref().unwrap().take().unwrap()
    }
}

impl Snapshot {
    pub(crate) fn reset_work(&mut self) {
        self.work = Counter(Some(Rc::new(Cell::new(Some(Work::default())))));
        self.sides.track_work(&self.work);
    }
}

impl Sides {
    pub(crate) fn track_work(&mut self, work: &Counter) {
        struct Track<'a>(&'a mut Sides, &'a Counter);
        impl Visit for Track<'_> {
            fn side<R: Side>(&mut self) {
                R::of_mut(self.0).set_work(self.1.clone());
            }
        }
        crate::each_side(&mut Track(self, work));
    }
}

pub(crate) fn count_clone(sides: &Sides) {
    struct Count<'a>(&'a Sides);
    impl Visit for Count<'_> {
        fn side<R: Side>(&mut self) {
            let rows = R::of(self.0);
            rows.count(|work| work.side_rows += rows.len());
        }
    }
    crate::each_side(&mut Count(sides));
}
