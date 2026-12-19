//! What the tab panels' link reads of kept rows and renders again in them (LLP 1190 C4).

use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;

/// The tab panels' link reads and extends kept rows through these (LLP 1190 C4). They read
/// and write fields and call public entries alone, so a product without the link compiles
/// the rows as without them.
impl Rows {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn turn_nested(
        &self,
        program: &Program<'_>,
        p: &Plan,
        turn: &mut Turn<'_>,
        scope: &mut dyn Scope,
        changed: &BTreeSet<usize>,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        id: &str,
        patch: &mut Patch,
    ) -> Result<bool, Failure> {
        let kept = &self.kept[self.at[id]];
        let mut whole = false;
        for (k, n) in kept.nested.iter().enumerate() {
            // Each nested region turns with the writes under it alone, and one that neither a
            // write nor a change reaches stays as it is.
            let writes: LocalWrites<Value> = writes
                .iter()
                .filter(|(addr, _)| {
                    addr.strip_prefix(n.rows.path.as_str())
                        .is_some_and(|t| t.starts_with(':'))
                })
                .map(|(addr, write)| (addr.clone(), write.clone()))
                .collect();
            if writes.is_empty() && !n.rows.reads_any(changed.iter()) {
                continue;
            }
            let Some(parent) = n.parent else {
                whole = true;
                break;
            };
            // The windows before this nested region are charged first, while the windows
            // its turn may close still hold their charges: a crossing there is decided by a
            // whole render, which visits every window as the turn leaves it.
            if let Some(hook) = program.hook {
                if hook.borrow().before_kept(p, parent, scope, turn).is_err() {
                    whole = true;
                    break;
                }
            }
            match exact_core_regions::template::within(&n.frames, scope, |scope| {
                let enclosing = program.window_frames(&n.frames);
                let program = Program {
                    enclosing: &enclosing,
                    ..*program
                };
                n.rows
                    .turn(&program, p, turn, parent, scope, changed, previous, &writes)
            })? {
                Some(nested) => {
                    #[cfg(test)]
                    {
                        patch.rendered += nested.rendered;
                    }
                    patch.nested.push((id.to_owned(), k, nested));
                }
                None => {
                    whole = true;
                    break;
                }
            }
        }
        if whole {
            let mut kept_nested = Vec::new();
            for entry in patch.nested.drain(..) {
                if entry.0 == id {
                    collect_dropped(&entry.2, &mut patch.dropped);
                } else {
                    kept_nested.push(entry);
                }
            }
            patch.nested = kept_nested;
        }
        Ok(!whole)
    }

    /// The occurrences' identities in order: the patch's order where it changes it.
    #[inline]
    pub(crate) fn identities<'a>(&'a self, patch: Option<&'a Patch>) -> Vec<&'a str> {
        if let Some(run_patch) = patch.and_then(|p| p.runs.as_ref()) {
            return run_patch.identities(&self.kept);
        }
        match patch.and_then(|p| p.order.as_ref()) {
            Some(order) => order.iter().map(String::as_str).collect(),
            None => self.kept.iter().map(|k| k.identity.as_str()).collect(),
        }
    }

    /// The frame address of the occurrence `identity`, under which its rows' sites are.
    #[inline]
    pub(crate) fn address(&self, identity: &str) -> String {
        format!("{}:{}:{identity}", self.path, identity.len())
    }

    /// Render the occurrences `ids` again after `patch`, each where the patch leaves it,
    /// and update their rows in place: `Ok(false)` where one is gone or its rows differ in
    /// number or key from those placed, and the region renders whole. A tab panel the
    /// selection makes is made this way, so its turn renders its own occurrence alone. An
    /// occurrence keeps the regions nested in it as its first render does.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn remake(
        &self,
        patch: &mut Patch,
        program: &Program<'_>,
        p: &Plan,
        turn: &mut Turn<'_>,
        parent: SlotId,
        scope: &mut dyn Scope,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        ids: &[String],
    ) -> Result<bool, Failure> {
        let (mut edits, mut fresh, mut gone, mut done) =
            (Vec::new(), Instances::default(), Vec::new(), Vec::new());
        for id in ids {
            let index = if let Some(run_patch) = &patch.runs {
                run_patch.index_of(id, &self.at)
            } else {
                match &patch.order {
                    Some(order) => order.iter().position(|o| o == id),
                    None => self.at.get(id.as_str()).copied(),
                }
            };
            let at_patch = patch.kept.iter().position(|(i, _)| i == id);
            let kept = match at_patch {
                Some(at) => patch.kept[at].1.as_ref(),
                None => self.at.get(id.as_str()).map(|&i| &self.kept[i]),
            };
            let (Some(index), Some(kept)) = (index, kept) else {
                return Ok(false);
            };
            if let Some(hook) = program.hook {
                let mut bytes = kept.bytes;
                for (_, k, nested) in patch.nested.iter().filter(|(owner, ..)| owner == id) {
                    bytes = bytes - kept.nested[*k].rows.bytes + nested.bytes;
                }
                hook.borrow().release_outer(bytes);
            }
            let keyed = Keyed {
                identity: id.clone(),
                key: kept.key.clone(),
                item: kept.item.clone(),
                bytes: kept.key_bytes,
                own: kept.own,
            };
            let mut hook = Nest {
                program,
                previous,
                writes,
                found: Vec::new(),
                nest: self.nest,
            };
            let mut sole: exact_core_regions::template::Hook<'_> =
                (self.nest || program.hook.is_some()).then_some(&mut hook as _);
            let rendered = (program.links.occurrence)(
                program.program,
                p,
                self.region,
                &self.path,
                &self.context,
                scope,
                previous,
                writes,
                &mut fresh,
                &keyed,
                index,
                &mut sole,
            );
            drop(sole);
            let mut r = rendered.map_err(Failure::Trap)?;
            if let Some(theme) = program.theme {
                (theme.rows)(p, &mut r.nodes);
            }
            turn.table_work().count(|c| {
                c.rows_rendered += r.nodes.len() as u64;
                c.bindings_run += fields_of(&r.nodes);
            });
            let same = |(&slot, node): (&SlotId, &Node<Value>)| {
                matches!(
                    turn.collection(parent).and_then(|c| c.row(slot)).and_then(|r| r.key(0)),
                    Some(exact_core::keyed::Scalar::Utf8(key)) if *key == node.row.key
                )
            };
            if r.nodes.len() != kept.slots.len() || !kept.slots.iter().zip(&r.nodes).all(same) {
                return Ok(false);
            }
            let slots = kept.slots.clone();
            for (&slot, node) in slots.iter().zip(r.nodes) {
                slots_under(turn, slot, &mut gone);
                edits.push(Placed::Update { id: slot, node });
            }
            let made = Kept {
                identity: id.clone(),
                key: keyed.key,
                item: keyed.item,
                first_else: r.first_else,
                reads: r.reads,
                key_bytes: keyed.bytes,
                own: keyed.own,
                bytes: r.bytes,
                slots,
                nested: hook.found,
            };
            done.push((made, at_patch));
        }
        // A nested region's own turn is superseded by its occurrence's render.
        patch.nested.retain(|(id, ..)| !ids.contains(id));
        program.place(turn, parent, edits, previous, &mut fresh, &gone)?;
        let replaced: Vec<String> = ids.iter().map(|id| self.address(id)).collect();
        patch.live.patch(&replaced, &gone, fresh);
        patch.dropped.extend(gone);
        for address in replaced {
            if !patch.replaced.contains(&address) {
                patch.replaced.push(address);
            }
        }
        for (mut made, at) in done {
            placed_under(turn, parent, &made.slots, &mut made.nested);
            match at {
                Some(at) => patch.kept[at].1 = Some(made),
                None => patch.kept.push((made.identity.clone(), Some(made))),
            }
        }
        self.recharge(patch)?;
        Ok(true)
    }

    /// The region's charge after `patch`, as the turn's own is checked once it is decided.
    #[inline]
    fn recharge(&self, patch: &mut Patch) -> Result<(), Failure> {
        let (mut was, mut is) = (0usize, 0usize);
        for (id, kept) in &patch.kept {
            was += self.at.get(id.as_str()).map_or(0, |&i| self.kept[i].bytes);
            is += kept.as_ref().map_or(0, |k| k.bytes);
        }
        for (id, k, nested) in &patch.nested {
            was += self.kept[self.at[id.as_str()]].nested[*k].rows.bytes;
            is += nested.bytes;
        }
        let overflow = Failure::Fault(CoreFault::IntegerOverflow);
        let total = (self.bytes.checked_sub(was))
            .and_then(|kept| kept.checked_add(is))
            .ok_or(overflow)?;
        if total > self.limit {
            let trap = Trap::ValueTooLarge { pc: 0 };
            let trap = trap.at(exact_core_eval::ReadSite::Region(self.region));
            return Err(Failure::Trap(trap));
        }
        patch.bytes = total;
        Ok(())
    }

    /// The region kept at `path` inside `identity` and the patch that applies to it.
    #[inline]
    pub(crate) fn kept_under<'a>(
        &'a self,
        patch: Option<&'a Patch>,
        identity: &str,
        path: &str,
    ) -> Option<(&'a Rows, Option<&'a Patch>)> {
        let fresh = patch.and_then(|p| p.kept.iter().find(|(id, _)| id == identity));
        let kept = match fresh {
            Some((_, kept)) => kept.as_ref(),
            None => self.at.get(identity).map(|&i| &self.kept[i]),
        }?;
        let k = kept.nested.iter().position(|n| n.rows.path == path)?;
        let turned = patch.filter(|_| fresh.is_none()).and_then(|p| {
            let turned = p
                .nested
                .iter()
                .find(|(id, at, _)| id == identity && *at == k);
            turned.map(|(_, _, patch)| patch)
        });
        Some((&kept.nested[k].rows, turned))
    }

    /// Make the panels at `sites` by rendering again, after `patch`, the innermost kept
    /// occurrence that holds each: one of a region kept inside an occurrence that stays,
    /// else one of the rows' own. `Ok(false)` where no occurrence holds a site, or
    /// [`Rows::remake`] answers so, and the region renders whole.
    #[inline]
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn remake_at(
        &self,
        patch: &mut Patch,
        program: &Program<'_>,
        p: &Plan,
        turn: &mut Turn<'_>,
        parent: SlotId,
        scope: &mut dyn Scope,
        previous: &Instances<Value>,
        writes: &LocalWrites<Value>,
        sites: &[String],
    ) -> Result<bool, Failure> {
        let under = |address: String, site: &String| {
            let tail = site.strip_prefix(address.as_str());
            tail.is_some_and(|t| t.starts_with('/'))
        };
        let mut own: Vec<String> = Vec::new();
        let mut inner: Vec<(String, usize, Vec<String>)> = Vec::new();
        for site in sites {
            let ids = self.identities(Some(patch));
            let Some(id) = ids.into_iter().find(|id| under(self.address(id), site)) else {
                return Ok(false);
            };
            let stays = !patch.kept.iter().any(|(k, _)| k == id);
            let kept = self.at.get(id).map(|&i| &self.kept[i]).filter(|_| stays);
            let mut held = None;
            for (k, n) in kept.iter().flat_map(|kept| kept.nested.iter().enumerate()) {
                let under_nested = site
                    .strip_prefix(n.rows.path.as_str())
                    .is_some_and(|t| t.starts_with(':'));
                if under_nested {
                    held = Some(k);
                    break;
                }
            }
            match held {
                Some(k) => match inner.iter_mut().find(|(o, at, _)| o == id && *at == k) {
                    Some((_, _, sub)) => sub.push(site.clone()),
                    None => inner.push((id.to_owned(), k, vec![site.clone()])),
                },
                None => own.push(id.to_owned()),
            }
        }
        own.dedup();
        inner.retain(|(id, ..)| !own.contains(id));
        if !own.is_empty() {
            let made = self.remake(
                patch, program, p, turn, parent, scope, previous, writes, &own,
            )?;
            if !made {
                return Ok(false);
            }
        }
        for (id, k, mut sub_sites) in inner {
            sub_sites.dedup();
            let n = &self.kept[self.at[id.as_str()]].nested[k];
            let Some(at) = n.parent else {
                return Ok(false);
            };
            let turned = patch
                .nested
                .iter()
                .position(|(i, j, _)| *i == id && *j == k);
            let mut nested = match turned {
                Some(i) => patch.nested.remove(i).2,
                None => Patch {
                    order: None,
                    runs: None,
                    kept: Vec::new(),
                    subject: None,
                    bytes: n.rows.bytes,
                    replaced: Vec::new(),
                    dropped: Vec::new(),
                    live: Instances::default(),
                    #[cfg(test)]
                    rendered: 0,
                    nested: Vec::new(),
                    staged: Default::default(),
                },
            };
            let made = exact_core_regions::template::within(&n.frames, scope, |scope| {
                let enclosing = program.window_frames(&n.frames);
                let program = Program {
                    enclosing: &enclosing,
                    ..*program
                };
                n.rows.remake_at(
                    &mut nested,
                    &program,
                    p,
                    turn,
                    at,
                    scope,
                    previous,
                    writes,
                    &sub_sites,
                )
            })?;
            patch.nested.push((id, k, nested));
            if !made {
                return Ok(false);
            }
        }
        self.recharge(patch)?;
        Ok(true)
    }
}

/// Find each nested region's node under an occurrence's rows at `parent` and keep the
/// region's row slots there, as a whole render's placing does, for an occurrence the panel
/// link renders again.
#[inline]
fn placed_under(turn: &Turn<'_>, parent: SlotId, slots: &[SlotId], nested: &mut [Nested]) {
    for n in nested {
        let mut queue: Vec<(SlotId, SlotId)> = slots.iter().map(|&s| (parent, s)).collect();
        n.parent = None;
        while let Some((at, id)) = queue.pop() {
            let row = turn.collection(at).and_then(|c| c.row(id));
            let Some(exact_core::keyed::Scalar::Utf8(key)) = row.and_then(|r| r.key(0)) else {
                continue;
            };
            if *key == n.node {
                n.parent = Some(id);
                break;
            }
            if n.node.starts_with(key.as_str()) {
                if let Some(c) = turn.collection(id) {
                    queue.extend(c.iter().map(|child| (id, child)));
                }
            }
        }
        let Some(at) = n.parent else {
            continue;
        };
        let Some(c) = turn.collection(at) else {
            continue;
        };
        let (mut slots, width) = (c.iter(), n.rows.width.unwrap_or(0));
        for kept in &mut n.rows.kept {
            kept.slots = slots.by_ref().take(width).collect();
            placed_under(turn, at, &kept.slots, &mut kept.nested);
        }
    }
}

/// Every slot at or under `id`, through the keyed collections mounted below it, added to
/// `out`.
#[inline]
fn slots_under(turn: &Turn<'_>, id: SlotId, out: &mut Vec<SlotId>) {
    let mut at = out.len();
    out.push(id);
    while at < out.len() {
        if let Some(c) = turn.collection(out[at]) {
            out.extend(c.iter());
        }
        at += 1;
    }
}

/// The field bodies a render evaluated, over every node it produced; zero in a release
/// build, which counts no work.
#[inline]
fn fields_of(rows: &[Node<Value>]) -> u64 {
    #[cfg(debug_assertions)]
    {
        rows.iter()
            .map(|n| n.fields.len() as u64 + 2 + fields_of(&n.children))
            .sum()
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = rows;
        0
    }
}
