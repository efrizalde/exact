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

fn push_side_row<R: Side>(r: &mut Revision, row: &R, text: &str, table_bit: u64) -> Refusal {
    r.header.tables |= table_bit;
    let mut row = *row;
    if R::HAS_TEXT || !text.is_empty() {
        row.set_text((len32(r.utf8.len())?, len32(text.len())?));
        r.utf8.extend_from_slice(text.as_bytes());
    }
    R::rows_mut(r).push(row);
    Ok(())
}

fn feed_rows<R: Side>(r: &mut Revision, rows: &Rows<R>) -> Refusal {
    R::rows_mut(r).reserve_exact(rows.len());
    if R::HAS_TEXT {
        r.utf8.reserve(rows.values().map(|(_, text)| text.len()).sum());
    }
    let bit = Header::table_bit(R::TABLE as u32);
    rows.values().try_for_each(|(row, text)| push_side_row(r, row, text, bit))
}

/// Append the borrowed side rows to the outgoing revision in key order.
pub(crate) struct Feed<'a>(pub &'a mut Revision, pub &'a Sides, pub Refusal);

impl Visit for Feed<'_> {
    fn side<R: Side>(&mut self) {
        let rows = R::of(self.1);
        if !rows.is_empty() && self.2.is_ok() {
            self.2 = feed_rows(self.0, rows);
        }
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
/// tracking the bitmask of tables that actually carry rows.
struct ValidateSides<'a> {
    revision: &'a Revision,
    present_mask: u64,
    result: Refusal,
}

impl Visit for ValidateSides<'_> {
    fn side<R: Side>(&mut self) {
        let rows = R::rows(self.revision);
        if rows.is_empty() {
            return;
        }
        self.present_mask |= Header::table_bit(R::TABLE as u32);
        let utf8 = &self.revision.utf8;
        let check_text = R::HAS_TEXT;
        let mut prev_key: Option<u64> = None;
        let mut sorted = true;
        let saved_err = self.result.clone();
        for row in rows {
            if let Err(e) = row.validate() {
                self.result = Err(e);
                continue;
            }
            if check_text {
                let (offset, count) = row.text();
                let text = match text_slice(utf8, offset, count) {
                    Ok(t) => t,
                    Err(e) => {
                        self.result = Err(e);
                        continue;
                    }
                };
                if let Err(e) = row.validate_text(text) {
                    self.result = Err(e);
                    continue;
                }
            }
            let key = row.key();
            if let Some(prev) = prev_key {
                if key == prev {
                    self.result = Err(duplicate(R::TABLE, key));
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
            self.result = saved_err;
            let mut seen = alloc::collections::BTreeSet::new();
            for row in rows {
                if let Err(e) = row.validate() {
                    self.result = Err(e);
                    continue;
                }
                if check_text {
                    let (offset, count) = row.text();
                    let text = match text_slice(utf8, offset, count) {
                        Ok(t) => t,
                        Err(e) => {
                            self.result = Err(e);
                            continue;
                        }
                    };
                    if let Err(e) = row.validate_text(text) {
                        self.result = Err(e);
                        continue;
                    }
                }
                if !seen.insert(row.key()) {
                    self.result = Err(duplicate(R::TABLE, row.key()));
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

pub(crate) fn validate_sides(r: &Revision) -> Refused<(u64, Rows<Entry>)> {
    let mut check = ValidateSides { revision: r, present_mask: 0, result: Ok(()) };
    each_side(&mut check);
    check.result?;
    let mut entries = Rows::new();
    for row in &r.entries {
        let mut clean = *row;
        clean.set_text((0, 0));
        entries.insert(clean.key(), (clean, String::new()));
    }
    Ok((check.present_mask, entries))
}

/// Diff `new` against `old` via a single sorted merge-join and encode changed rows and
/// removals directly into `revision`, avoiding any intermediate `Sides` or string clones.
pub(crate) struct DiffEncode<'a> {
    pub old: &'a Sides,
    pub new: &'a Sides,
    pub wiped: &'a [u32],
    pub revision: &'a mut Revision,
    pub result: Refusal,
}

impl Visit for DiffEncode<'_> {
    fn side<R: Side>(&mut self) {
        if self.result.is_err() {
            return;
        }
        let (old, new) = (R::of(self.old), R::of(self.new));
        if old.is_empty() && new.is_empty() {
            return;
        }
        let table = R::TABLE as u32;
        let table_bit = Header::table_bit(table);
        let wiped = if R::BY_NODE { self.wiped } else { &[] };
        let removed = |key: u64| wiped.binary_search(&(key as u32)).is_ok();
        if old.is_empty() {
            self.result = feed_rows(self.revision, new);
            return;
        }
        if new.is_empty() {
            for &key in old.keys() {
                if !removed(key) {
                    self.revision.removals.push(Removal { key, table });
                    self.revision.header.tables |= table_bit;
                }
            }
            return;
        }
        #[cfg(any(test, exact_chunked_rows))]
        if wiped.is_empty() {
            let rev = &mut *self.revision;
            match Rows::diff_aligned(old, new, |change| match change {
                crate::rows::RowDiff::Removed(ok) => {
                    rev.removals.push(Removal { key: ok, table });
                    rev.header.tables |= table_bit;
                    Ok(())
                }
                crate::rows::RowDiff::Upsert(nv) => {
                    push_side_row::<R>(rev, &nv.0, &nv.1, table_bit)
                }
            }) {
                Ok(true) => return,
                Err(e) => return self.result = Err(e),
                Ok(false) => {}
            }
        }
        let mut oi = old.iter();
        let mut ni = new.iter();
        let mut cur_o = oi.next();
        let mut cur_n = ni.next();
        while let (Some((&ok, ov)), Some((&nk, nv))) = (cur_o, cur_n) {
            if ok < nk {
                if !removed(ok) {
                    self.revision.removals.push(Removal { key: ok, table });
                    self.revision.header.tables |= table_bit;
                }
                cur_o = oi.next();
            } else if nk < ok {
                if let Err(e) = push_side_row::<R>(self.revision, &nv.0, &nv.1, table_bit) {
                    self.result = Err(e);
                    return;
                }
                cur_n = ni.next();
            } else {
                if removed(nk) || ov != nv {
                    if let Err(e) = push_side_row::<R>(self.revision, &nv.0, &nv.1, table_bit) {
                        self.result = Err(e);
                        return;
                    }
                }
                cur_o = oi.next();
                cur_n = ni.next();
            }
        }
        while let Some((&ok, _)) = cur_o {
            if !removed(ok) {
                self.revision.removals.push(Removal { key: ok, table });
                self.revision.header.tables |= table_bit;
            }
            cur_o = oi.next();
        }
        while let Some((_, nv)) = cur_n {
            if let Err(e) = push_side_row::<R>(self.revision, &nv.0, &nv.1, table_bit) {
                self.result = Err(e);
                return;
            }
            cur_n = ni.next();
        }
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
    pub active_mask: u64,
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
        if self.active_mask & Header::table_bit(R::TABLE as u32) == 0 {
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
                    #[cfg(any(test, exact_chunked_rows))]
                    if let Some((first, last)) = self.gone.run {
                        self.reads += self.gone.ids.len();
                        held.remove_range(u64::from(first), u64::from(last));
                        return;
                    }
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
            if !R::HAS_TEXT {
                #[cfg(any(test, exact_chunked_rows))]
                if held.is_empty() && incoming.windows(2).all(|pair| pair[0].key() < pair[1].key())
                {
                    held.populate_sorted(incoming.iter().map(|row| {
                        let clean = *row;
                        (clean.key(), (clean, String::new()))
                    }));
                    return;
                }
                for row in incoming {
                    let clean = *row;
                    held.insert(clean.key(), (clean, String::new()));
                }
                return;
            }
            let utf8 = &self.revision.utf8;
            #[cfg(any(test, exact_chunked_rows))]
            if held.is_empty() && incoming.windows(2).all(|pair| pair[0].key() < pair[1].key()) {
                held.populate_sorted(incoming.iter().map(|row| {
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
                    (clean.key(), (clean, text))
                }));
                return;
            }
            for row in incoming {
                let mut clean = *row;
                let (offset, count) = clean.text();
                clean.set_text((0, 0));
                let slice = if count == 0 {
                    ""
                } else {
                    let start = offset as usize;
                    let end = start + count as usize;
                    core::str::from_utf8(&utf8[start..end]).unwrap()
                };
                #[cfg(any(test, exact_chunked_rows))]
                held.upsert_text(clean.key(), clean, slice);
                #[cfg(not(any(test, exact_chunked_rows)))]
                held.insert(
                    clean.key(),
                    (clean, if slice.is_empty() { String::new() } else { slice.to_owned() }),
                );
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
