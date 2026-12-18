//! What every side table shares, written once over [`Side`]: unpack, bytes, the change
//! between two, and applying a change.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use crate::*;

pub(crate) fn range<T>(table: &[T], offset: u32, count: u32) -> Refused<&[T]> {
    let start = offset as usize;
    let end = start.checked_add(count as usize);
    let range = end.and_then(|end| table.get(start..end));
    range.ok_or_else(|| "a record points outside its revision's arena; republish whole".into())
}

#[inline]
fn text_slice(utf8: &[u8], offset: u32, count: u32) -> Refused<&str> {
    let bytes = range(utf8, offset, count)?;
    if bytes.is_empty() {
        return Ok("");
    }
    core::str::from_utf8(bytes).map_err(|_| "a string is not UTF-8".into())
}

/// Append the borrowed side rows to the outgoing revision in key order.
pub(crate) struct Feed<'a>(pub &'a mut Revision, pub &'a Sides, pub Refusal);

impl Visit for Feed<'_> {
    fn side<R: Side>(&mut self) {
        let rows = R::of(self.1);
        if rows.is_empty() || self.2.is_err() {
            return;
        }
        let r = &mut self.0;
        r.header.tables |= Header::table_bit(R::TABLE as u32);
        R::rows_mut(r).reserve_exact(rows.len());
        self.2 = rows.values().try_for_each(|(row, text)| {
            let mut row = *row;
            row.set_text((len32(r.utf8.len())?, len32(text.len())?));
            r.utf8.extend_from_slice(text.as_bytes());
            R::rows_mut(r).push(row);
            Ok(())
        });
    }
}

/// A revision's side rows by key, with their strings.
struct Decode<'a>(&'a Revision, Sides, Refusal);

impl Visit for Decode<'_> {
    fn side<R: Side>(&mut self) {
        let rows = R::rows(self.0);
        if rows.is_empty() {
            return;
        }
        let target = R::of_mut(&mut self.1);
        for row in rows {
            if let Err(e) = row.validate() {
                self.2 = Err(e);
                continue;
            }
            let (offset, count) = row.text();
            let text = text_slice(&self.0.utf8, offset, count).and_then(|t| {
                row.validate_text(t)
                    .map(|()| if t.is_empty() { String::new() } else { t.to_owned() })
            });
            let mut r = *row;
            r.set_text((0, 0));
            match text.map(|t| target.insert(r.key(), (r, t))) {
                Ok(None) => {}
                Ok(Some(_)) => self.2 = Err(duplicate(R::TABLE, r.key())),
                Err(e) => self.2 = Err(e),
            }
        }
    }
}

/// Validate every side table in `Revision` in place without building temporary maps,
/// returning only the decoded `Entry` rows (typically empty or tiny) for navigation checks.
struct ValidateSides<'a>(&'a Revision, Rows<Entry>, Refusal);

impl Visit for ValidateSides<'_> {
    fn side<R: Side>(&mut self) {
        let rows = R::rows(self.0);
        if rows.is_empty() {
            return;
        }
        let utf8 = &self.0.utf8;
        let mut prev_key: Option<u64> = None;
        let mut sorted = true;
        let saved_err = self.2.clone();
        for row in rows {
            if let Err(e) = row.validate() {
                self.2 = Err(e);
                continue;
            }
            let (offset, count) = row.text();
            let text = match text_slice(utf8, offset, count) {
                Ok(t) => t,
                Err(e) => {
                    self.2 = Err(e);
                    continue;
                }
            };
            if let Err(e) = row.validate_text(text) {
                self.2 = Err(e);
                continue;
            }
            let key = row.key();
            if let Some(prev) = prev_key {
                if key == prev {
                    self.2 = Err(duplicate(R::TABLE, key));
                    continue;
                }
                if key < prev {
                    sorted = false;
                    break;
                }
            }
            prev_key = Some(key);
        }
        if !sorted {
            // Unsorted rows only occur in synthetic inputs; replay with an ordered set so
            // duplicate detection and last-error precedence match `Decode` exactly.
            self.2 = saved_err;
            let mut seen = alloc::collections::BTreeSet::new();
            for row in rows {
                if let Err(e) = row.validate() {
                    self.2 = Err(e);
                    continue;
                }
                let (offset, count) = row.text();
                let text = match text_slice(utf8, offset, count) {
                    Ok(t) => t,
                    Err(e) => {
                        self.2 = Err(e);
                        continue;
                    }
                };
                if let Err(e) = row.validate_text(text) {
                    self.2 = Err(e);
                    continue;
                }
                if !seen.insert(row.key()) {
                    self.2 = Err(duplicate(R::TABLE, row.key()));
                }
            }
        }
    }
}

#[cold]
fn duplicate(table: Table, key: u64) -> String {
    format!("{} {key} has two rows", table.name())
}

/// Roots, nodes with their child lists, and side rows.
pub(crate) type Decoded = (Vec<u32>, Vec<Item>, Sides);

pub(crate) fn decode_nodes(r: &Revision) -> Refused<(Vec<u32>, Vec<Item>)> {
    let roots = range(&r.children, 0, r.header.roots)?.to_vec();
    let mut items = Vec::with_capacity(r.nodes.len());
    for n in &r.nodes {
        let slice = range(&r.children, n.children_offset, n.children_count)?;
        let children = if slice.is_empty() { Vec::new() } else { slice.to_vec() };
        let node = Node { children_offset: 0, children_count: 0, ..*n };
        items.push(Item { node, children });
    }
    Ok((roots, items))
}

pub(crate) fn decode(r: &Revision) -> Refused<Decoded> {
    let (roots, items) = decode_nodes(r)?;
    let mut decode = Decode(r, Sides::default(), Ok(()));
    each_side(&mut decode);
    decode.2.map(|()| (roots, items, decode.1))
}

pub(crate) fn decode_for_apply(r: &Revision) -> Refused<(Vec<u32>, Vec<Item>, Rows<Entry>)> {
    let (roots, items) = decode_nodes(r)?;
    let mut check = ValidateSides(r, Rows::new(), Ok(()));
    each_side(&mut check);
    check.2?;
    for row in &r.entries {
        let mut clean = *row;
        clean.set_text((0, 0));
        check.1.insert(clean.key(), (clean, String::new()));
    }
    Ok((roots, items, check.1))
}

/// The rows to send and the keys to remove for `new` against `old`. A row of a node that
/// was removed or replaced went with the node (`wiped`), so it is sent again if it remains.
pub(crate) struct Diff<'a> {
    pub old: &'a Sides,
    pub new: &'a Sides,
    pub wiped: &'a Ids,
    pub rows: Sides,
    pub removals: Vec<Removal>,
}

impl Visit for Diff<'_> {
    fn side<R: Side>(&mut self) {
        let (old, new) = (R::of(self.old), R::of(self.new));
        let wiped = |k: &u64| R::BY_NODE && self.wiped.contains(&(*k as u32));
        for (k, row) in new.iter().filter(|(k, row)| wiped(k) || old.get(k) != Some(row)) {
            R::of_mut(&mut self.rows).insert(*k, row.clone());
        }
        let gone = old.keys().filter(|k| !new.contains_key(k) && !wiped(k));
        let table = R::TABLE as u32;
        self.removals.extend(gone.map(|&key| Removal { key, table }));
    }
}

/// A change's side rows and removals against what is held, one table at a time: checked
/// without mutating (`commit` false), then, once every check of the revision has passed, moved
/// in place without cloning retained tables (`commit` true). Both phases share one visit per
/// table.
pub(crate) struct Pass<'a> {
    pub held: &'a mut Sides,
    pub revision: &'a Revision,
    pub removals: &'a [Removal],
    pub removal_mask: u64,
    /// Nodes this change removes; their rows go with them.
    pub gone: &'a Ids,
    /// Whether a node exists once the change is applied.
    pub after: &'a dyn Fn(u32) -> bool,
    pub commit: bool,
    pub result: Refusal,
    #[cfg(any(test, exact_canvas_measure))]
    pub touched: &'a mut usize,
    /// Seed: `Label` is checked during the commit, after earlier tables changed.
    #[cfg(test)]
    pub defer_label: bool,
}

impl Visit for Pass<'_> {
    fn side<R: Side>(&mut self) {
        #[cfg(test)]
        if self.defer_label && R::TABLE == Table::Label {
            if !self.commit || self.result.is_err() {
                return;
            }
            self.table::<R>(false);
        }
        #[cfg(test)]
        if self.commit && self.result.is_err() {
            return;
        }
        self.table::<R>(self.commit);
    }
}

/// A side row's refusal, out of line so each table's visit carries only the call.
#[inline(never)]
fn refusal(table: Table, key: u64, removal: bool) -> String {
    let name = table.name();
    if removal {
        format!("removes {name} {key}, not held; republish whole")
    } else {
        format!("{name} row of {key} has no node; publish it")
    }
}

impl Sides {
    /// Remove the rows of departing nodes before installing their replacements.
    /// Returns the number of candidate keys examined across node tables.
    pub fn remove_nodes(&mut self, gone: &Ids) -> usize {
        let Some(&first) = gone.first() else { return 0 };
        let last = *gone.last().unwrap();
        // Node numbers assigned to a window of rows often form one run.
        // Distinct keys fill the interval exactly when there are no gaps.
        let run = ((last - first) as usize == gone.len() - 1).then_some((first, last));
        struct Departures<'a> {
            ids: &'a Ids,
            run: Option<(u32, u32)>,
            #[cfg(test)]
            searches: usize,
        }
        impl Departures<'_> {
            // Share the lookup across all record types.
            #[inline(never)]
            fn keep(&mut self, node: u32) -> bool {
                if let Some((first, last)) = self.run {
                    return !(first..=last).contains(&node);
                }
                #[cfg(test)]
                {
                    self.searches += 1;
                }
                !self.ids.contains(&node)
            }
        }
        struct Retire<'a> {
            sides: &'a mut Sides,
            gone: Departures<'a>,
            reads: usize,
        }
        impl Visit for Retire<'_> {
            fn side<R: Side>(&mut self) {
                if !R::BY_NODE {
                    return;
                }
                let held = R::of_mut(self.sides);
                if held.is_empty() {
                    return;
                }
                if held.len() < self.gone.ids.len() {
                    self.reads += held.len();
                    held.retain(|&key, _| self.gone.keep(key as u32));
                    #[cfg(test)]
                    held.count(|w| {
                        w.retirement_searches += core::mem::take(&mut self.gone.searches)
                    });
                } else {
                    for &node in self.gone.ids {
                        self.reads += 1;
                        held.remove(&u64::from(node));
                    }
                }
            }
        }
        let gone = Departures {
            ids: gone,
            run,
            #[cfg(test)]
            searches: 0,
        };
        let mut retire = Retire { sides: self, gone, reads: 0 };
        each_side(&mut retire);
        retire.reads
    }
}

impl Pass<'_> {
    #[inline(always)]
    fn table<R: Side>(&mut self, commit: bool) {
        let (held, incoming, table) = (R::of_mut(self.held), R::rows(self.revision), R::TABLE);
        if self.removal_mask & Header::table_bit(table as u32) != 0 {
            for r in self.removals.iter().filter(|r| r.table == table as u32) {
                #[cfg(any(test, exact_canvas_measure))]
                {
                    *self.touched += 1;
                }
                if commit {
                    held.remove(&r.key);
                } else if !held.contains_key(&r.key)
                    || (R::BY_NODE && self.gone.contains(&(r.key as u32)))
                {
                    return self.result = Err(refusal(table, r.key, true));
                }
            }
        }
        if commit {
            if incoming.is_empty() {
                return;
            }
            #[cfg(any(test, exact_canvas_measure))]
            {
                *self.touched += incoming.len();
            }
            let utf8 = &self.revision.utf8;
            for row in incoming {
                let mut clean = *row;
                let (offset, count) = clean.text();
                clean.set_text((0, 0));
                let text = if count == 0 {
                    String::new()
                } else {
                    let start = offset as usize;
                    let end = start + count as usize;
                    core::str::from_utf8(&utf8[start..end]).unwrap().to_owned()
                };
                held.insert(clean.key(), (clean, text));
            }
        } else if R::BY_NODE && !incoming.is_empty() {
            let mut missing = None::<u64>;
            for row in incoming {
                #[cfg(any(test, exact_canvas_measure))]
                {
                    *self.touched += 1;
                }
                let k = row.key();
                if !(self.after)(k as u32) {
                    missing = Some(missing.map_or(k, |best| best.min(k)));
                }
            }
            if let Some(k) = missing {
                return self.result = Err(refusal(table, k, false));
            }
        }
    }
}

/// Test-only reference side applier: operates on a cloned `Sides`, matching the previous path.
#[cfg(test)]
pub(crate) struct ApplyClone<'a, const COUNT: bool> {
    pub held: &'a mut Sides,
    pub rows: &'a Sides,
    pub removals: &'a [Removal],
    pub gone: &'a Ids,
    pub after: &'a dyn Fn(u32) -> bool,
    pub result: Refusal,
}

#[cfg(test)]
impl<const COUNT: bool> Visit for ApplyClone<'_, COUNT> {
    fn side<R: Side>(&mut self) {
        let removals = self.removals.iter().filter(|r| r.table == R::TABLE as u32);
        let (held, table) = (R::of_mut(self.held), R::TABLE.name());
        let wiped = |k: u64| R::BY_NODE && self.gone.contains(&(k as u32));
        let incoming = R::of(self.rows);
        let stale = removals.clone().map(|r| r.key).find(|&k| {
            if COUNT {
                incoming.count(|work| work.side_rows += 1);
            }
            !held.contains_key(&k) || wiped(k)
        });
        let orphan = incoming.keys().find(|k| {
            if COUNT {
                incoming.count(|work| work.side_rows += 1);
            }
            R::BY_NODE && !(self.after)(**k as u32)
        });
        if let Some(k) = stale {
            return self.result = Err(format!("removes {table} {k}, not held; republish whole"));
        } else if let Some(k) = orphan {
            return self.result = Err(format!("{table} row of {k} has no node; publish it"));
        }
        if R::BY_NODE {
            if COUNT {
                incoming.count(|work| work.side_rows += self.gone.len());
            }
            self.gone.iter().for_each(|&g| _ = held.remove(&u64::from(g)));
        }
        removals.for_each(|r| {
            if COUNT {
                incoming.count(|work| work.side_rows += 1);
            }
            held.remove(&r.key);
        });
        if COUNT {
            incoming.count(|work| work.side_rows += incoming.len());
        }
        held.extend(incoming.iter().map(|(k, v)| {
            #[cfg(test)]
            incoming.count(|work| work.record_copies += 1);
            (*k, v.clone())
        }));
    }
}

#[cfg(test)]
pub(crate) fn count_rows(held: &Sides) -> usize {
    struct Count<'a>(&'a Sides, usize);
    impl Visit for Count<'_> {
        fn side<R: Side>(&mut self) {
            self.1 += R::of(self.0).len();
        }
    }
    let mut count = Count(held, 0);
    each_side(&mut count);
    count.1
}
