//! Lexical state of a keyed arm. A render constructs the next set of live
//! frames alongside the scene. Discarding it also discards its local writes.
use crate::{scene_delta::Field, Directory, Ordered, SlotId};
use alloc::{collections::BTreeMap, rc::Rc, string::String, vec::Vec};
use core::cell::{Cell, Ref, RefCell};

pub type LocalWrites<V> = BTreeMap<String, BTreeMap<u32, V>>;

pub struct Context<V>(Option<Rc<Frame<V>>>);
impl<V> Clone for Context<V> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}
/// Retained handlers and window sites can outlive an enclosing render. Share
/// unchanged slots with them. A render that writes a slot gets a fresh cell,
/// so dropping the candidate leaves the committed value intact.
struct Local<V> {
    value: RefCell<V>,
    rendered: Cell<bool>,
}

impl<V> Local<V> {
    fn new(value: V) -> Rc<Self> {
        Rc::new(Self {
            value: RefCell::new(value),
            rendered: Cell::new(false),
        })
    }
}

struct Frame<V> {
    region: Option<u32>,
    outer: Context<V>,
    address: String,
    value: Option<V>,
    index: Option<usize>,
    locals: BTreeMap<u32, Rc<Local<V>>>,
    /// Optional mounted `component_uses` id and captured value-prop arguments for framed
    /// component action/handler dispatch (`LLP 1243.002` D1/D2).
    component_use: Option<(u32, u32, Rc<[V]>)>,
}
impl<V> Default for Context<V> {
    fn default() -> Self {
        Self(None)
    }
}
impl<V> Context<V> {
    /// Number of frames between this occurrence and the requested lexical owner.
    pub fn cut(&self, region: Option<u32>) -> Option<u16> {
        let mut frame = self.0.as_deref();
        let mut depth = 0u16;
        while let Some(f) = frame {
            if region.is_some() && region == f.region {
                return Some(depth);
            }
            depth = depth.checked_add(1)?;
            frame = f.outer.0.as_deref();
        }
        region.is_none().then_some(depth)
    }
    fn find_slot(&self, id: u32) -> Option<(&str, &Local<V>)> {
        let mut frame = self.0.as_deref();
        while let Some(f) = frame {
            if let Some(v) = f.locals.get(&id) {
                return Some((&f.address, v));
            }
            frame = f.outer.0.as_deref();
        }
        None
    }
    pub fn owner_slot(&self, id: u32) -> Option<(&str, Ref<'_, V>)> {
        self.find_slot(id)
            .map(|(address, local)| (address, local.value.borrow()))
    }

    /// Render reads include conditional arms, component arguments and list
    /// rows. A speculative read can conservatively require another render.
    pub fn render_slot(&self, id: u32) -> Option<Ref<'_, V>> {
        let (_, local) = self.find_slot(id)?;
        local.rendered.set(true);
        Some(local.value.borrow())
    }

    pub fn stage(
        &self,
        changes: &mut LocalWrites<V>,
        slot: u32,
        value: V,
        equal: impl FnOnce(&V, &V) -> bool,
    ) -> Result<(), crate::CoreFault> {
        let (address, old) = self.owner_slot(slot).ok_or(crate::CoreFault::StaleScope)?;
        if !equal(&old, &value) {
            changes
                .entry(address.into())
                .or_default()
                .insert(slot, value);
        }
        Ok(())
    }
    fn frame(&self, depth: u16) -> Option<&Frame<V>> {
        let mut frame = self.0.as_deref()?;
        for _ in 0..depth {
            frame = frame.outer.0.as_deref()?;
        }
        Some(frame)
    }
    pub fn item(&self, depth: u16) -> Option<(&V, usize)> {
        let frame = self.frame(depth)?;
        Some((frame.value.as_ref()?, frame.index?))
    }
    pub fn bound(&self, depth: u16) -> Option<&V> {
        let frame = self.frame(depth)?;
        frame.value.as_ref().filter(|_| frame.index.is_none())
    }
    fn component_frames(&self) -> impl Iterator<Item = (u32, u32, &[V], &Self)> {
        core::iter::successors(self.0.as_deref(), |f| f.outer.0.as_deref()).filter_map(|f| {
            let (id, start, args) = f.component_use.as_ref()?;
            Some((*id, *start, args.as_ref(), &f.outer))
        })
    }
    /// A window can replay a fill that reads an argument from any enclosing call.
    pub fn same_component_props(&self, other: &Self, same: impl Fn(&V, &V) -> bool) -> bool {
        let mut right = other.component_frames();
        for (id, start, args, _) in self.component_frames() {
            let Some((other_id, other_start, values, _)) = right.next() else {
                return false;
            };
            if (id, start) != (other_id, other_start)
                || args.len() != values.len()
                || !args.iter().zip(values).all(|(a, b)| same(a, b))
            {
                return false;
            }
        }
        right.next().is_none()
    }
    /// Look up the nearest captured value prop (LLP 1243.002 D2).
    pub fn component_prop(&self, derive: u32) -> Option<&V> {
        self.component_frames()
            .find_map(|(_, start, args, _)| args.get(derive.checked_sub(start)? as usize))
    }
    /// The enclosing use and its caller resolve action props (LLP 1243.002 D1).
    pub fn enclosing_component_use(&self) -> Option<(u32, Context<V>)> {
        self.component_frames()
            .next()
            .map(|(id, _, _, outer)| (id, outer.clone()))
    }
}

/// Only frames with locals and sites that take input need an index. Each index is
/// persistent: a clone shares it, and installing a render into a clone copies only the
/// paths that render writes. A turn stages the next instances beside those that stand and
/// commits them by a move, which allocates nothing.
pub struct Instances<V> {
    fields: Directory<Vec<(Field, Option<V>)>>,
    frames: Ordered<Rc<str>, Rc<Frame<V>>>,
    sites: Ordered<Rc<str>, (u32, Context<V>)>,
}
impl<V> Default for Instances<V> {
    fn default() -> Self {
        Self {
            fields: Directory::default(),
            frames: Ordered::default(),
            sites: Ordered::default(),
        }
    }
}
impl<V> Clone for Instances<V> {
    fn clone(&self) -> Self {
        Self {
            fields: self.fields.clone(),
            frames: self.frames.clone(),
            sites: self.sites.clone(),
        }
    }
}
impl<V> Instances<V> {
    /// The fields cached for a row, as its last render evaluated them.
    pub fn fields(&self, id: SlotId) -> &[(Field, Option<V>)] {
        self.fields.get(id.bits()).map_or(&[], |fields| fields)
    }
    pub(super) fn has_fields(&self) -> bool {
        !self.fields.is_empty()
    }
    pub(super) fn set_fields(&mut self, id: SlotId, fields: Vec<(Field, Option<V>)>)
    where
        V: Clone,
    {
        self.fields.put(id.bits(), fields);
    }
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.frames.is_empty() && self.sites.is_empty()
    }
    /// Whether a site that takes input is bound: its handler runs in the context its
    /// render captured.
    pub fn binds(&self) -> bool {
        !self.sites.is_empty()
    }
    /// The frames and sites held.
    pub fn len(&self) -> usize {
        self.frames.len() + self.sites.len()
    }
    /// The frame and site index nodes these instances hold that `before` does not: what
    /// staging them from a clone of `before` copied or made. A work count for tests.
    pub fn copied_from(&self, before: &Self) -> usize {
        self.frames.copied_from(&before.frames) + self.sites.copied_from(&before.sites)
    }
}
impl<V: Clone> Instances<V> {
    fn locals<E>(
        &self,
        address: &str,
        writes: &LocalWrites<V>,
        init: impl FnOnce() -> Result<BTreeMap<u32, V>, E>,
    ) -> Result<BTreeMap<u32, Rc<Local<V>>>, E> {
        let mut locals = match self.frames.get(address) {
            Some(frame) => frame.locals.clone(),
            None => init()?
                .into_iter()
                .map(|(k, v)| (k, Local::new(v)))
                .collect(),
        };
        if let Some(changes) = writes.get(address) {
            locals.extend(changes.iter().map(|(&k, v)| (k, Local::new(v.clone()))));
        }
        Ok(locals)
    }

    /// A missing owner (including a window's own frame) needs normal settlement.
    pub fn unread(&self, writes: &LocalWrites<V>) -> bool {
        writes.iter().all(|(address, slots)| {
            self.frames.get(address.as_str()).is_some_and(|frame| {
                slots
                    .keys()
                    .all(|id| frame.locals.get(id).is_some_and(|v| !v.rendered.get()))
            })
        })
    }

    /// Apply a checked set of unread writes only after the turn has committed.
    pub fn install_unread(&mut self, writes: LocalWrites<V>) {
        for (address, slots) in writes {
            let frame = self.frames.get(address.as_str()).expect("checked owner");
            for (id, value) in slots {
                frame.locals[&id].value.replace(value);
            }
        }
    }

    pub fn enter<E>(
        &mut self,
        previous: &Self,
        writes: &LocalWrites<V>,
        outer: &Context<V>,
        address: String,
        item: Option<V>,
        index: usize,
        init: impl FnOnce() -> Result<BTreeMap<u32, V>, E>,
    ) -> Result<Context<V>, E> {
        self.enter_in(previous, writes, outer, address, item, index, None, init)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn enter_in<E>(
        &mut self,
        previous: &Self,
        writes: &LocalWrites<V>,
        outer: &Context<V>,
        address: String,
        value: Option<V>,
        index: impl Into<Option<usize>>,
        region: Option<u32>,
        init: impl FnOnce() -> Result<BTreeMap<u32, V>, E>,
    ) -> Result<Context<V>, E> {
        let locals = previous.locals(&address, writes, init)?;
        let has_locals = !locals.is_empty();
        let frame = Rc::new(Frame {
            region,
            outer: outer.clone(),
            address,
            value,
            index: index.into(),
            locals,
            component_use: None,
        });
        if has_locals {
            self.frames
                .insert(Rc::from(frame.address.as_str()), frame.clone());
        }
        Ok(Context(Some(frame)))
    }
    /// Enter a mounted `component_uses` frame: persists local slots (if any) under `address`,
    /// records `(use_id, props_start, prop_values)` for event/action dispatch, and chains `outer`
    /// as the caller's context (`LLP 1243.002` D2).
    #[allow(clippy::too_many_arguments)]
    pub fn enter_component<E>(
        &mut self,
        previous: &Self,
        writes: &LocalWrites<V>,
        outer: &Context<V>,
        address: String,
        region: u32,
        use_id: u32,
        props_start: u32,
        prop_values: Rc<[V]>,
        init: impl FnOnce() -> Result<BTreeMap<u32, V>, E>,
    ) -> Result<Context<V>, E> {
        let locals = previous.locals(&address, writes, init)?;
        let has_locals = !locals.is_empty();
        let frame = Rc::new(Frame {
            region: Some(region),
            outer: outer.clone(),
            address,
            value: None,
            index: None,
            locals,
            component_use: Some((use_id, props_start, prop_values)),
        });
        if has_locals {
            self.frames
                .insert(Rc::from(frame.address.as_str()), frame.clone());
        }
        Ok(Context(Some(frame)))
    }
    pub fn bind(&mut self, key: String, site: u32, context: &Context<V>) {
        self.sites.insert(Rc::from(key), (site, context.clone()));
    }
    pub fn site(&self, key: &str) -> Option<&(u32, Context<V>)> {
        self.sites.get(key)
    }
    /// Install a render of some occurrences: every frame and site at or under each of
    /// `replaced`'s prefixes and every field of `dropped` go, but for those the render
    /// holds, then `render`'s come in. Its work is O(k log n) for the k entries it removes
    /// or writes among n.
    pub fn patch(&mut self, replaced: &[String], dropped: &[SlotId], render: Self) {
        for prefix in replaced {
            drop_under(&mut self.frames, prefix, &render.frames, false);
            drop_under(&mut self.sites, prefix, &render.sites, false);
        }
        for id in dropped {
            if render.fields.get(id.bits()).is_none() {
                self.fields.remove(id.bits());
            }
        }
        if self.is_empty() {
            *self = render;
            return;
        }
        self.fields.overlay(render.fields);
        for (key, frame) in render.frames.iter() {
            self.frames.insert(key.clone(), frame.clone());
        }
        for (key, site) in render.sites.iter() {
            self.sites.insert(key.clone(), site.clone());
        }
    }
    /// A static site owns both its direct node path and every keyed arm
    /// at that position. A colon can also occur *inside* a key, so this
    /// broader match is valid only along a path of decimal positions.
    pub(super) fn staged_sites(
        &self,
        replaced: &[String],
        dropped: &[SlotId],
        render: Self,
    ) -> Self {
        let mut next = self.clone();
        for prefix in replaced {
            drop_under(&mut next.frames, prefix, &render.frames, true);
            drop_under(&mut next.sites, prefix, &render.sites, true);
        }
        next.patch(&[], dropped, render);
        next
    }
    /// These instances with every index node copied, sharing none: what staging a turn
    /// costs an index that is not persistent. A seed for work checks.
    #[doc(hidden)]
    pub fn copied(&self) -> Self {
        let mut copy = Self::default();
        for (id, fields) in self.fields.iter() {
            copy.fields.put(id, fields.clone());
        }
        for (key, frame) in self.frames.iter() {
            copy.frames.insert(key.clone(), frame.clone());
        }
        for (key, site) in self.sites.iter() {
            copy.sites.insert(key.clone(), site.clone());
        }
        copy
    }
    /// These instances with `render` installed over them as [`Instances::patch`] installs
    /// it, built beside these, which stand: installing the result is a move.
    pub fn staged(&self, replaced: &[String], dropped: &[SlotId], render: Self) -> Self {
        let mut next = self.clone();
        next.patch(replaced, dropped, render);
        next
    }
}

/// Remove `prefix` and every key that continues it with a path separator, but for the
/// keys `stays` holds.
fn drop_under<T: Clone>(
    map: &mut Ordered<Rc<str>, T>,
    prefix: &str,
    stays: &Ordered<Rc<str>, T>,
    root: bool,
) {
    let under: Vec<Rc<str>> = map
        .range_from(prefix)
        .take_while(|(k, _)| k.starts_with(prefix))
        .filter(|(k, _)| {
            k.len() == prefix.len()
                || k.as_bytes()[prefix.len()] == b'/'
                || (root && k.as_bytes()[prefix.len()] == b':')
        })
        .filter(|(k, _)| !stays.contains_key(&***k))
        .map(|(k, _)| k.clone())
        .collect();
    for k in under {
        map.remove(&*k);
    }
}

impl<V: Clone> Instances<V> {
    /// A tab panel whose contents were made at `address`, its node's site. It is held as a
    /// frame without locals, so it lasts while a render keeps the panel and goes with it.
    pub fn make(&mut self, address: String) {
        let frame = Rc::new(Frame {
            region: None,
            outer: Context::default(),
            address: address.clone(),
            value: None,
            index: None,
            locals: BTreeMap::new(),
            component_use: None,
        });
        self.frames.insert(Rc::from(address), frame);
    }
    /// Whether the contents of the tab panel at `address` were made.
    pub fn made(&self, address: &str) -> bool {
        self.frames.contains_key(address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::{format, string::ToString, vec};

    fn site(map: &mut Instances<u32>, key: &str) {
        map.bind(key.into(), 0, &Context::default());
    }

    #[test]
    fn staged_fields_keep_the_rendered_entries() {
        let mut live = Instances::default();
        let mut render = Instances::default();
        for slot in 0..64 {
            live.set_fields(SlotId::initial(slot), vec![(Field::Role, Some(slot))]);
        }
        for slot in 32..96 {
            render.set_fields(SlotId::initial(slot), vec![(Field::Role, Some(slot + 100))]);
        }
        let old = SlotId::initial(7);
        let fresh = SlotId {
            generation: 1,
            ..old
        };
        let updated = SlotId::initial(35);
        render.set_fields(fresh, vec![(Field::Role, Some(107))]);
        let staged = live.staged(&[], &[old, updated], render.clone());
        assert!(staged.fields(old).is_empty());
        assert_eq!(live.fields(old)[0].1, Some(7));
        assert_eq!(live.fields(updated)[0].1, Some(35));
        assert_eq!(staged.fields(fresh)[0].1, Some(107));
        assert_eq!(staged.fields(updated)[0].1, Some(135));
        for (key, entry) in render.fields.iter() {
            assert!(core::ptr::eq(staged.fields.get(key).unwrap(), entry));
        }
    }

    /// A patch removes what a replaced prefix holds, a path separator apart, but for what
    /// the render holds, and keeps keys that only share the prefix's text.
    #[test]
    fn a_patch_replaces_under_its_prefixes_only() {
        let mut live = Instances::default();
        for key in [
            "/0:3:a/b",
            "/0:3:a/b/1",
            "/0:3:a/b/1/0:2:k1/0",
            "/0:3:a/bc",
            "/0/2",
        ] {
            site(&mut live, key);
        }
        let mut render = Instances::default();
        site(&mut render, "/0:3:a/b/1");
        let before = live.clone();
        live.patch(&["/0:3:a/b".into()], &[], render);
        let held: Vec<_> = live.sites.keys().map(|k| format!("{k}")).collect();
        assert_eq!(held, ["/0/2", "/0:3:a/b/1", "/0:3:a/bc"]);
        assert_eq!(
            before.sites.len(),
            5,
            "the instances a patch began from stand"
        );
    }

    /// Cost law: staging one occurrence's render over n held occurrences copies at most
    /// 2·(1.45 log2 n + 2) index nodes, at 1,000 and at 8,000 occurrences, and shares
    /// every other. The seed stages by copying every entry, and the same check refuses it.
    #[test]
    fn staging_one_occurrence_copies_only_its_paths() {
        for seed in [false, true] {
            let mut refused = 0;
            for n in [1_000usize, 8_000] {
                let mut live = Instances::<u32>::default();
                for i in 0..n {
                    site(&mut live, &format!("/0:{}:{i}/0", i.to_string().len()));
                }
                let id = (n / 2).to_string();
                let key = format!("/0:{}:{id}/0", id.len());
                let mut render = Instances::default();
                site(&mut render, &key);
                let replaced = vec![format!("/0:{}:{id}", id.len())];
                let next = if seed {
                    let mut copied = Instances::default();
                    for (k, v) in live.sites.iter() {
                        copied.sites.insert(Rc::from(&**k), v.clone());
                    }
                    copied.patch(&replaced, &[], render);
                    copied
                } else {
                    live.staged(&replaced, &[], render)
                };
                let log = usize::BITS - n.leading_zeros();
                let bound = 2 * (log as usize * 3 / 2 + 2);
                if next.copied_from(&live) > bound {
                    refused += 1;
                }
                assert_eq!(next.sites.len(), n);
            }
            assert_eq!(refused, if seed { 2 } else { 0 }, "seed={seed}");
        }
    }
}
