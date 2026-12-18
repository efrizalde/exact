//! Place a repeated child interval in a validated, acyclic declaration tree.
use alloc::{collections::BTreeMap, vec, vec::Vec};
#[derive(Clone, Copy)]
pub struct Interval<I> {
    pub parent: I,
    pub first: u32,
    last: u32,
}
impl<I: Copy + Eq> Interval<I> {
    pub fn new(mut sites: impl Iterator<Item = (Option<I>, u32)>) -> Option<Self> {
        let (parent, first) = sites.next()?;
        let mut span = Self {
            parent: parent?,
            first,
            last: first,
        };
        for (_, order) in sites {
            span.first = span.first.min(order);
            span.last = span.last.max(order);
        }
        Some(span)
    }
    /// The narrowest child interval containing every declaration. Ascending
    /// from a child keeps its order at each candidate ancestor.
    pub fn common(
        mut sites: impl Iterator<Item = (Option<I>, u32)>,
        parent: impl Fn(I) -> (Option<I>, u32),
    ) -> Option<Self>
    where
        I: Ord,
    {
        let (mut node, mut order) = sites.next()?;
        let mut chain = Vec::new();
        while let Some(id) = node {
            chain.push((id, 1usize, order, order));
            (node, order) = parent(id);
        }
        let mut count = 1usize;
        if chain.len() <= 16 {
            for (mut node, mut order) in sites {
                count += 1;
                while let Some(id) = node {
                    if let Some((_, hits, first, last)) = chain.iter_mut().find(|e| e.0 == id) {
                        *hits += 1;
                        *first = (*first).min(order);
                        *last = (*last).max(order);
                    }
                    (node, order) = parent(id);
                }
            }
            return chain.into_iter().find_map(|(parent, hits, first, last)| {
                (hits == count).then_some(Self {
                    parent,
                    first,
                    last,
                })
            });
        }
        let mut spans = BTreeMap::new();
        for &(id, hits, first, last) in &chain {
            spans.insert(id, (hits, first, last));
        }
        for (mut node, mut order) in sites {
            count += 1;
            while let Some(id) = node {
                if let Some((hits, first, last)) = spans.get_mut(&id) {
                    *hits += 1;
                    *first = (*first).min(order);
                    *last = (*last).max(order);
                }
                (node, order) = parent(id);
            }
        }
        chain.into_iter().find_map(|(parent, _, _, _)| {
            let (hits, first, last) = spans[&parent];
            (hits == count).then_some(Self {
                parent,
                first,
                last,
            })
        })
    }
    pub fn map<T>(self, id: impl FnOnce(I) -> T) -> Interval<T> {
        Interval {
            parent: id(self.parent),
            first: self.first,
            last: self.last,
        }
    }
    pub fn contains(&self, parent: Option<I>, order: u32) -> bool {
        parent == Some(self.parent) && (self.first..=self.last).contains(&order)
    }
}
pub fn schedule<I: Copy + Ord>(
    nodes: impl Iterator<Item = (I, Option<I>, u32)>,
    span: Option<Interval<I>>,
) -> (Vec<I>, Option<(I, usize)>) {
    let mut children = BTreeMap::<Option<I>, Vec<(u32, Option<I>)>>::new();
    for (id, parent, order) in nodes {
        if !span.is_some_and(|s| s.contains(parent, order)) {
            children.entry(parent).or_default().push((order, Some(id)));
        }
    }
    if let Some(s) = span {
        children
            .entry(Some(s.parent))
            .or_default()
            .push((s.first, None));
    }
    for siblings in children.values_mut() {
        siblings.sort_by(|a, b| b.cmp(a));
    }
    let mut pending = children.remove(&None).unwrap_or_default();
    let mut order = Vec::new();
    let mut marker = None;
    while let Some((_, site)) = pending.pop() {
        if let Some(id) = site {
            order.push(id);
            pending.extend(children.remove(&Some(id)).into_iter().flatten());
        } else {
            marker = span.map(|s| (s.parent, order.len()));
        }
    }
    (order, marker)
}

/// A declaration contributes to its parent node or, for an arm root, its arm.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum Group {
    Node(u32),
    Arm(u32),
}
/// Equal orders keep the declaration tables' traversal order, then row id.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Site {
    Branch(u32),
    Use(u32),
    Slot(u32),
    Node(u32),
}
#[derive(Clone, Copy)]
pub struct Place {
    pub arm: Option<u32>,
    pub parent: Option<u32>,
    pub order: u32,
}
impl Place {
    fn group(self) -> Option<Group> {
        self.parent
            .map(Group::Node)
            .or_else(|| self.arm.map(Group::Arm))
    }
}
const TAG_SHIFT: u32 = 30;
const ID_MASK: u32 = (1 << TAG_SHIFT) - 1;

/// A [`Site`] packed into 4 bytes: 2 tag bits (`Branch`, `Use`, `Slot`, `Node`) + 30-bit id.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct PackedSite(u32);

impl PackedSite {
    #[inline]
    fn pack(tag: u32, id: usize) -> Result<Self, &'static str> {
        if id > ID_MASK as usize {
            return Err("regions.container");
        }
        Ok(Self((tag << TAG_SHIFT) | (id as u32)))
    }

    #[inline]
    pub fn unpack(self) -> Site {
        let id = self.0 & ID_MASK;
        match self.0 >> TAG_SHIFT {
            0 => Site::Branch(id),
            1 => Site::Use(id),
            2 => Site::Slot(id),
            _ => Site::Node(id),
        }
    }
}

pub struct Topology {
    // CSR offsets for nodes (`0..=node_count`) followed by arms (`node_count + 1..`).
    offsets: Vec<u32>,
    node_count: usize,
    sites: Vec<PackedSite>,
    pub root: Group,
}
impl Topology {
    pub fn new(
        span: Interval<u32>,
        nodes: &[Place],
        regions: &[Place],
    ) -> Result<Self, &'static str> {
        Self::with_uses(span, nodes, regions, &[], &[], &[])
    }
    pub fn with_uses(
        span: Interval<u32>,
        nodes: &[Place],
        regions: &[Place],
        uses: &[Place],
        slots: &[Place],
        skip_regions: &[bool],
    ) -> Result<Self, &'static str> {
        let max_arm_hint = nodes
            .iter()
            .chain(regions)
            .chain(uses)
            .chain(slots)
            .filter_map(|p| p.arm)
            .max()
            .map_or(0, |a| a as usize + 1);
        Self::from_places(
            span,
            max_arm_hint,
            nodes.iter().copied(),
            |id| nodes[id as usize].arm,
            regions.iter().copied(),
            uses.iter().copied(),
            slots.iter().copied(),
            skip_regions,
            |site| match site {
                Site::Branch(i) => regions[i as usize].order,
                Site::Use(i) => uses[i as usize].order,
                Site::Slot(i) => slots[i as usize].order,
                Site::Node(i) => nodes[i as usize].order,
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn from_places(
        span: Interval<u32>,
        arm_count: usize,
        nodes: impl ExactSizeIterator<Item = Place> + Clone,
        node_arm: impl Fn(u32) -> Option<u32>,
        regions: impl ExactSizeIterator<Item = Place> + Clone,
        uses: impl ExactSizeIterator<Item = Place> + Clone,
        slots: impl ExactSizeIterator<Item = Place> + Clone,
        skip_regions: &[bool],
        order_of: impl Fn(Site) -> u32,
    ) -> Result<Self, &'static str> {
        let outside = |p: Place| {
            p.arm.is_none() && p.parent == Some(span.parent) && !span.contains(p.parent, p.order)
        };
        let node_cap = nodes.len() + 1;
        let mut offsets = vec![0u32; node_cap + arm_count + 1];
        let mut max_node = 0usize;
        let mut max_arm = 0usize;
        let mut total = 0usize;
        let mut bump = |group: Group| {
            total += 1;
            match group {
                Group::Node(id) => {
                    let idx = id as usize;
                    max_node = max_node.max(idx + 1);
                    offsets[idx] += 1;
                }
                Group::Arm(id) => {
                    let idx = id as usize;
                    max_arm = max_arm.max(idx + 1);
                    if node_cap + idx >= offsets.len() {
                        offsets.resize(node_cap + idx + 2, 0);
                    }
                    offsets[node_cap + idx] += 1;
                }
            }
        };
        let check_place = |p: Place, tag: u32, idx: usize| {
            PackedSite::pack(tag, idx)?;
            if p.parent.is_some_and(|n| node_arm(n) != p.arm) {
                return Err("regions.container");
            }
            p.group().ok_or("regions.container")
        };
        for (i, p) in regions.clone().enumerate() {
            if !skip_regions.get(i).copied().unwrap_or(false) {
                let g = check_place(p, 0, i)?;
                bump(g);
            }
        }
        for (i, p) in uses.clone().enumerate() {
            if !outside(p) {
                let g = check_place(p, 1, i)?;
                bump(g);
            }
        }
        for (i, p) in slots.clone().enumerate() {
            let g = check_place(p, 2, i)?;
            bump(g);
        }
        for (i, p) in nodes.clone().enumerate() {
            if let Some(g) = p.group().filter(|_| !outside(p)) {
                PackedSite::pack(3, i)?;
                bump(g);
            }
        }
        u32::try_from(total).map_err(|_| "regions.container")?;
        let arm_start = max_node + 1;
        if arm_start < node_cap && max_arm > 0 {
            offsets.copy_within(node_cap..node_cap + max_arm, arm_start);
        }
        offsets.truncate(arm_start + max_arm + 1);
        offsets.shrink_to_fit();
        let mut cur = 0u32;
        for c in &mut offsets[..max_node] {
            let n = *c;
            *c = cur;
            cur += n;
        }
        offsets[max_node] = cur;
        let arm_base = cur;
        for c in &mut offsets[arm_start..arm_start + max_arm] {
            let n = *c;
            *c = cur;
            cur += n;
        }
        offsets[arm_start + max_arm] = cur;
        let mut sites = vec![PackedSite(0); cur as usize];
        let mut push = |group: Group, site: PackedSite| {
            let slot = match group {
                Group::Node(id) => &mut offsets[id as usize],
                Group::Arm(id) => &mut offsets[arm_start + id as usize],
            };
            sites[*slot as usize] = site;
            *slot += 1;
        };
        for (i, p) in regions.enumerate() {
            if !skip_regions.get(i).copied().unwrap_or(false) {
                push(p.group().unwrap(), PackedSite((i as u32) & ID_MASK));
            }
        }
        for (i, p) in uses.enumerate() {
            if !outside(p) {
                push(
                    p.group().unwrap(),
                    PackedSite((1 << TAG_SHIFT) | ((i as u32) & ID_MASK)),
                );
            }
        }
        for (i, p) in slots.enumerate() {
            push(
                p.group().unwrap(),
                PackedSite((2 << TAG_SHIFT) | ((i as u32) & ID_MASK)),
            );
        }
        for (i, p) in nodes.enumerate() {
            if let Some(g) = p.group().filter(|_| !outside(p)) {
                push(g, PackedSite((3 << TAG_SHIFT) | ((i as u32) & ID_MASK)));
            }
        }
        if max_node > 0 {
            offsets.copy_within(0..max_node, 1);
            offsets[0] = 0;
        }
        if max_arm > 0 {
            offsets.copy_within(arm_start..arm_start + max_arm, arm_start + 1);
            offsets[arm_start] = arm_base;
        }
        for range in [0..=max_node, arm_start..=arm_start + max_arm] {
            for w in offsets[range].windows(2) {
                let (s, e) = (w[0] as usize, w[1] as usize);
                if e - s > 1 {
                    let slice = &mut sites[s..e];
                    if !slice
                        .windows(2)
                        .all(|pair| order_of(pair[0].unpack()) <= order_of(pair[1].unpack()))
                    {
                        slice.sort_by_key(|item| order_of(item.unpack()));
                    }
                }
            }
        }
        Ok(Self {
            root: Group::Node(span.parent),
            offsets,
            node_count: max_node,
            sites,
        })
    }
    #[inline]
    pub fn children(&self, group: Group) -> &[PackedSite] {
        let (offsets, id) = match group {
            Group::Node(id) => (&self.offsets[..=self.node_count], id as usize),
            Group::Arm(id) => (&self.offsets[self.node_count + 1..], id as usize),
        };
        if id + 1 < offsets.len() {
            &self.sites[offsets[id] as usize..offsets[id + 1] as usize]
        } else {
            &[]
        }
    }
    pub fn visit_nodes_with_uses<E>(
        &self,
        arms: impl Fn(u32) -> core::ops::Range<u32>,
        use_arms: impl Fn(u32) -> (Option<u32>, Option<u32>),
        depth_err: impl FnOnce() -> E,
        mut visit: impl FnMut(u32) -> Result<(), E>,
    ) -> Result<(), E> {
        let mut stack = vec![(self.root, 0u16)];
        let mut visited_arms: Vec<u64> = Vec::new();
        while let Some((group, depth)) = stack.pop() {
            if depth > 128 {
                return Err(depth_err());
            }
            for &packed in self.children(group) {
                match packed.unpack() {
                    Site::Node(id) => {
                        visit(id)?;
                        stack.push((Group::Node(id), depth + 1));
                    }
                    Site::Branch(id) => {
                        stack.extend(arms(id).map(|id| (Group::Arm(id), depth + 1)))
                    }
                    Site::Use(id) => {
                        let (def_arm, slot_arm) = use_arms(id);
                        for arm in [def_arm, slot_arm].into_iter().flatten() {
                            let idx = arm as usize;
                            let word = idx >> 6;
                            if word >= visited_arms.len() {
                                visited_arms.resize(word + 1, 0u64);
                            }
                            let bit = 1u64 << (idx & 63);
                            if visited_arms[word] & bit == 0 {
                                visited_arms[word] |= bit;
                                stack.push((Group::Arm(arm), depth + 1));
                            }
                        }
                    }
                    Site::Slot(_) => {}
                }
            }
        }
        Ok(())
    }
    pub fn descendants(
        &self,
        arms: impl Fn(u32) -> core::ops::Range<u32>,
    ) -> Result<Vec<u32>, &'static str> {
        self.descendants_with_uses(arms, |_| (None, None))
    }
    pub fn descendants_with_uses(
        &self,
        arms: impl Fn(u32) -> core::ops::Range<u32>,
        use_arms: impl Fn(u32) -> (Option<u32>, Option<u32>),
    ) -> Result<Vec<u32>, &'static str> {
        let mut nodes = Vec::with_capacity(self.node_count);
        self.visit_nodes_with_uses(
            arms,
            use_arms,
            || "regions.depth",
            |id| {
                nodes.push(id);
                Ok(())
            },
        )?;
        Ok(nodes)
    }
}

#[test]
fn equal_orders_keep_table_then_row_order_inside_the_interval() {
    let root = Place {
        arm: None,
        parent: None,
        order: 0,
    };
    let child = Place {
        parent: Some(0),
        order: 2,
        ..root
    };
    let sibling = Place { order: 3, ..child };
    let span = Interval::new(core::iter::once((child.parent, child.order))).unwrap();
    let tree = Topology::with_uses(
        span,
        &[root, child, sibling, child],
        &[child, child],
        &[sibling, child],
        &[child],
        &[true, false],
    )
    .unwrap();
    let unpacked: Vec<Site> = tree
        .children(tree.root)
        .iter()
        .map(|s| s.unpack())
        .collect();
    assert!(matches!(
        unpacked.as_slice(),
        [
            Site::Branch(1),
            Site::Use(1),
            Site::Slot(0),
            Site::Node(1),
            Site::Node(3)
        ]
    ));
    assert!(tree.children(Group::Node(1)).is_empty());
}
