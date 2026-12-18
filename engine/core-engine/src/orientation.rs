//! Screen orientation requests (LLP 1172.008.001 D1, D3).
//!
//! A turn observes only committed rows. The reverse index links a changed ancestor to
//! its holders. A whole publication rebuilds those links but preserves continuous
//! activations, including a current orientation latched before the publication.
use crate::screen::Shown;
use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    vec::Vec,
};
use exact_core::{
    scene_delta::{columns::Value, StringProperty, TextNode},
    SlotId,
};
use exact_plan::orientation::{types, ALL};
use exact_schema::PropId;

/// Latest desired interface orientations, in plan bit order.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Orientation {
    pub incarnation: u64,
    pub revision: u64,
    pub mask: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Request {
    Fixed(u8),
    Natural,
    Current,
}

fn request(row: &TextNode) -> Option<Request> {
    let columns = row.properties.carried()?;
    let Value::Str(word) = columns.get(PropId::Orientationlock as u16)? else {
        return None;
    };
    word.with_str(|word| match word {
        "current" => Some(Request::Current),
        "natural" => Some(Request::Natural),
        _ => types(word).map(Request::Fixed),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Link {
    parent: Option<SlotId>,
    hidden: bool,
    modal: bool,
}

struct Ancestor {
    link: Link,
    holders: BTreeSet<SlotId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Activation {
    Hidden,
    Modal,
    Pending,
    Mask(u8),
}

struct Holder {
    mount: u32,
    site: u32,
    request: Request,
    active: Activation,
    chain: Vec<SlotId>,
}

#[derive(Default)]
pub(super) struct Holders {
    bound: bool,
    cold: bool,
    state: Orientation,
    base: u8,
    natural: u8,
    observed: u8,
    holders: BTreeMap<SlotId, Holder>,
    ancestors: BTreeMap<SlotId, Ancestor>,
    // Pending edits are relative to the published scene. Read the previous edits too:
    // a withdrawal undone before publication no longer appears in the delta.
    pub(super) seen: Vec<SlotId>,
    open: Vec<String>,
    // Count each excluded bit so withdrawal and observation do not scan other holders.
    excluded: [usize; 4],
    constraints: BTreeMap<(u32, u8), usize>,
    conflicts: BTreeSet<Vec<(u32, u8)>>,
    pending: BTreeSet<SlotId>,
    #[cfg(test)]
    visits: u64,
}

impl Holders {
    pub(super) fn of(plan: &exact_plan::Plan) -> Self {
        Self {
            bound: exact_core_plan::orientationlock_required(plan),
            base: ALL,
            ..Self::default()
        }
    }

    pub(super) fn open(&mut self) {
        let incarnation = self.state.incarnation + 1;
        *self = Self {
            bound: self.bound,
            cold: true,
            base: self.base,
            natural: self.natural,
            observed: self.observed,
            #[cfg(test)]
            visits: self.visits,
            state: Orientation {
                incarnation,
                revision: 0,
                mask: self.base,
            },
            ..Self::default()
        };
    }

    pub(super) fn close(&mut self) {
        let mut state = self.state;
        if state.mask != self.base {
            state.mask = self.base;
            state.revision += 1;
        }
        *self = Self {
            state,
            base: self.base,
            bound: self.bound,
            #[cfg(test)]
            visits: self.visits,
            ..Self::default()
        };
    }

    fn count(&mut self, site: u32, mask: u8, add: bool) {
        if mask == ALL {
            return;
        }
        let adjusted = |n: usize| if add { n + 1 } else { n - 1 };
        let count = self.constraints.entry((site, mask)).or_default();
        *count = adjusted(*count);
        if *count == 0 {
            self.constraints.remove(&(site, mask));
        }
        for (i, n) in self.excluded.iter_mut().enumerate() {
            if mask & (1 << i) == 0 {
                *n = adjusted(*n);
            }
        }
    }

    fn remove(&mut self, id: SlotId) -> Option<Holder> {
        let holder = self.holders.remove(&id)?;
        self.pending.remove(&id);
        if let Activation::Mask(mask) = holder.active {
            self.count(holder.site, mask, false);
        }
        for at in &holder.chain {
            let node = self.ancestors.get_mut(at).unwrap();
            node.holders.remove(&id);
            if node.holders.is_empty() {
                self.ancestors.remove(at);
            }
        }
        Some(holder)
    }

    fn activate(
        &mut self,
        id: SlotId,
        mut holder: Holder,
        old: Option<Holder>,
        lines: &mut Vec<String>,
    ) {
        let prior = old.filter(|h| h.mount == holder.mount && h.site == holder.site);
        let previous = prior.as_ref().map(|h| h.active);
        let site = holder.site;
        if holder.active == Activation::Pending {
            let mask = match holder.request {
                Request::Fixed(mask) => mask,
                Request::Natural => self.natural,
                Request::Current => match prior.map(|h| (h.request, h.active)) {
                    Some((Request::Current, Activation::Mask(mask))) => mask,
                    _ => self.observed,
                },
            };
            if mask != 0 {
                holder.active = Activation::Mask(mask);
                self.count(site, mask, true);
            } else {
                self.pending.insert(id);
                if previous != Some(Activation::Pending) {
                    lines.push(format!(
                        "orientationlock pending at site {site}: waiting for interface orientation"
                    ));
                }
            }
        } else if holder.active == Activation::Modal && previous != Some(Activation::Modal) {
            lines.push(format!("orientationlock at site {site} is inside a dialog or popover. Move the request to the screen content."));
        }
        self.holders.insert(id, holder);
    }

    fn commit(&mut self, lines: &mut Vec<String>) {
        let mut mask = self.base;
        for (i, n) in self.excluded.iter().enumerate() {
            if *n != 0 {
                mask &= !(1 << i);
            }
        }
        if mask == 0 {
            mask = self.base;
            let sites: Vec<_> = self
                .constraints
                .keys()
                .copied()
                .filter(|(_, bits)| bits & self.base != self.base)
                .collect();
            if !self.conflicts.contains(&sites) {
                lines.push(format!("orientationlock conflict at sites (site, mask) {sites:?}. Using the allowed mask {mask}."));
                self.conflicts.insert(sites);
            }
        }
        if self.state.mask != mask {
            self.state.mask = mask;
            self.state.revision += 1;
        }
    }

    fn feedback(&mut self, base: u8, natural: u8, observed: u8, lines: &mut Vec<String>) {
        if (base, natural, observed) == (self.base, self.natural, self.observed) {
            return;
        }
        let mut changed = base != self.base;
        if self.natural != 0 && natural != self.natural {
            self.pending
                .extend(self.holders.iter().filter_map(|(&id, h)| {
                    (h.request == Request::Natural && matches!(h.active, Activation::Mask(_)))
                        .then_some(id)
                }));
        }
        self.base = base;
        self.natural = natural;
        self.observed = observed;
        for id in core::mem::take(&mut self.pending) {
            let holder = self.holders.get_mut(&id).unwrap();
            let mask = if holder.request == Request::Current {
                observed
            } else {
                natural
            };
            if mask == 0 {
                self.pending.insert(id);
            } else {
                let old = core::mem::replace(&mut holder.active, Activation::Mask(mask));
                let site = holder.site;
                if let Activation::Mask(previous) = old {
                    self.count(site, previous, false);
                }
                self.count(site, mask, true);
                changed = true;
            }
        }
        if changed {
            self.commit(lines);
        }
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    crate::CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: crate::DataPath,
{
    /// A read never guesses the observed orientation from the desired one.
    pub fn orientationlock(&self) -> Orientation {
        self.orientation.state
    }

    /// The host supplies the effective manifest and platform masks and the natural
    /// direction. Zero denotes missing platform feedback, never a desired direction.
    pub fn observe_orientation(
        &mut self,
        manifest: u8,
        platform: u8,
        natural: u8,
        observed: u8,
    ) -> Option<Orientation> {
        let base = manifest & platform & ALL;
        let single = |bit: u8| bit.is_power_of_two() && bit & ALL != 0;
        if base == 0 || !single(natural) || (observed != 0 && !single(observed)) {
            return None;
        }
        // UIKit attaches its view before opening the launch URL. Seed that first
        // turn with the actual base and observation, without publishing a session yet.
        let mut lines = Vec::new();
        self.orientation
            .feedback(base, natural, observed, &mut lines);
        let session = self.session.as_mut()?;
        for line in lines {
            session.push_log(line);
        }
        Some(self.orientation.state)
    }

    pub(super) fn refresh_orientation(&mut self) {
        if !self.orientation.bound || self.session.is_none() {
            return;
        }
        let mut holders = core::mem::take(&mut self.orientation);
        let mut lines = Vec::new();
        self.revise_orientation(&mut holders, &mut lines);
        self.orientation = holders;
        if let Some(session) = self.session.as_mut() {
            for line in lines {
                session.push_log(line);
            }
        }
    }

    fn revise_orientation(&self, holders: &mut Holders, lines: &mut Vec<String>) {
        let session = self.session.as_ref().unwrap();
        let reader = session.reader();
        let open = session.open_modals().unwrap_or(&[]);
        let shown = Shown::new(open);
        let link = |row: &TextNode| Link {
            parent: row.layout.and_then(|l| l.parent),
            hidden: row.layout.is_none() || self.hidden(row, &shown),
            modal: row
                .properties
                .string(StringProperty::SemanticTag)
                .is_some_and(|tag| tag == "dialog")
                || row
                    .properties
                    .carried()
                    .is_some_and(|set| set.get(PropId::Popover as u16).is_some()),
        };
        let mut stale = BTreeSet::new();
        if !holders.cold && !self.view.status.recovering() {
            let previous = holders.seen.len();
            holders.seen.extend(session.core().pending_edit_ids());
            for &id in &holders.seen {
                let row = reader.get(id);
                if let Some(node) = holders.ancestors.get(&id) {
                    if row.as_ref().map(link) != Some(node.link) {
                        stale.extend(node.holders.iter().copied());
                    }
                }
                let before = holders.holders.get(&id).map(|h| (h.mount, h.request));
                let now = row
                    .as_ref()
                    .and_then(|r| Some((r.mount_generation, request(r)?)));
                if before != now {
                    stale.insert(id);
                }
            }
            holders.seen.drain(..previous);
            if (ROUTES && self.view.status.routed()) || holders.open != open {
                stale.extend(holders.holders.keys().copied());
            }
        } else {
            // Finish the fallible walk before touching any latch or journal entry.
            stale.extend(holders.holders.keys().copied());
            for row in reader.preorder(&self.view.sites.roots) {
                let Ok((row, _)) = row else {
                    return;
                };
                if request(&row).is_some() {
                    stale.insert(row.id);
                }
            }
            holders.seen.clear();
            holders.cold = false;
        }
        if holders.open != open {
            holders.open = open.to_vec();
        }
        if stale.is_empty() {
            return;
        }
        for id in stale {
            let old = holders.remove(id);
            let Some(row) = reader.get(id) else {
                continue;
            };
            let Some(request) = request(&row) else {
                continue;
            };
            #[cfg(test)]
            {
                holders.visits += 1;
            }
            let mut chain = Vec::new();
            let mut active = Activation::Pending;
            let mut at = Some(id);
            while let Some(slot) = at {
                let Some(node) = reader.get(slot) else {
                    active = Activation::Hidden;
                    break;
                };
                let current = link(&node);
                if current.hidden {
                    active = Activation::Hidden;
                } else if current.modal && active != Activation::Hidden {
                    active = Activation::Modal;
                }
                let index = holders.ancestors.entry(slot).or_insert_with(|| Ancestor {
                    link: current,
                    holders: BTreeSet::new(),
                });
                index.link = current;
                index.holders.insert(id);
                chain.push(slot);
                at = current.parent;
            }
            let site = session.node_site(id).map_or(row.number, |node| node.0);
            holders.activate(
                id,
                Holder {
                    mount: row.mount_generation,
                    site,
                    request,
                    active,
                    chain,
                },
                old,
                lines,
            );
        }
        holders.commit(lines);
    }
}

#[cfg(all(
    test,
    feature = "development",
    not(exact_core_no_std),
    not(exact_core_product)
))]
#[path = "orientation_tests.rs"]
mod tests;
