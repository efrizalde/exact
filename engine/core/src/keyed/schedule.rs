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
pub struct Topology {
    // CSR offsets for nodes (`0..=node_count`) followed by arms (`node_count + 1..`).
    offsets: Vec<u32>,
    node_count: usize,
    sites: Vec<(u32, Site)>,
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
        Self::from_places(
            span,
            nodes.iter().copied(),
            |id| nodes[id as usize].arm,
            regions.iter().copied(),
            uses.iter().copied(),
            slots.iter().copied(),
            skip_regions,
        )
    }

    pub fn from_places(
        span: Interval<u32>,
        nodes: impl ExactSizeIterator<Item = Place>,
        node_arm: impl Fn(u32) -> Option<u32>,
        regions: impl ExactSizeIterator<Item = Place>,
        uses: impl ExactSizeIterator<Item = Place>,
        slots: impl ExactSizeIterator<Item = Place>,
        skip_regions: &[bool],
    ) -> Result<Self, &'static str> {
        let mut rows = Vec::with_capacity(nodes.len() + regions.len() + uses.len() + slots.len());
        let mut max_node = 0usize;
        let mut max_arm = 0usize;
        let outside = |p: Place| {
            p.arm.is_none() && p.parent == Some(span.parent) && !span.contains(p.parent, p.order)
        };
        let mut push_row = |group: Group, order: u32, site: Site| {
            match group {
                Group::Node(id) => max_node = max_node.max(id as usize + 1),
                Group::Arm(id) => max_arm = max_arm.max(id as usize + 1),
            }
            rows.push((group, order, site));
        };
        let mut add = |p: Place, site| {
            if p.parent.is_some_and(|n| node_arm(n) != p.arm) {
                return Err("regions.container");
            }
            push_row(p.group().ok_or("regions.container")?, p.order, site);
            Ok(())
        };
        for (i, p) in regions.enumerate() {
            if !skip_regions.get(i).copied().unwrap_or(false) {
                add(p, Site::Branch(i as u32))?;
            }
        }
        for (i, p) in uses.enumerate() {
            if !outside(p) {
                add(p, Site::Use(i as u32))?;
            }
        }
        for (i, p) in slots.enumerate() {
            add(p, Site::Slot(i as u32))?;
        }
        for (i, p) in nodes.enumerate() {
            if let Some(group) = p.group().filter(|_| !outside(p)) {
                push_row(group, p.order, Site::Node(i as u32));
            }
        }
        u32::try_from(rows.len()).map_err(|_| "regions.container")?;
        let arm_start = max_node + 1;
        let mut offsets = vec![0u32; arm_start + max_arm + 1];
        for &(group, _, _) in &rows {
            let idx = match group {
                Group::Node(id) => id as usize,
                Group::Arm(id) => arm_start + id as usize,
            };
            offsets[idx] += 1;
        }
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
        let mut sites = vec![(0u32, Site::Node(0)); rows.len()];
        for (group, order, site) in rows {
            let slot = match group {
                Group::Node(id) => &mut offsets[id as usize],
                Group::Arm(id) => &mut offsets[arm_start + id as usize],
            };
            sites[*slot as usize] = (order, site);
            *slot += 1;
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
                    if !slice.windows(2).all(|p| p[0].0 <= p[1].0) {
                        slice.sort_by_key(|item| item.0);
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
    pub fn children(&self, group: Group) -> &[(u32, Site)] {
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
        let mut stack = vec![(self.root, 0u16)];
        let mut nodes = Vec::with_capacity(self.node_count);
        let mut visited_arms: Vec<bool> = Vec::new();
        while let Some((group, depth)) = stack.pop() {
            if depth > 128 {
                return Err("regions.depth");
            }
            for (_, site) in self.children(group) {
                match *site {
                    Site::Node(id) => {
                        nodes.push(id);
                        stack.push((Group::Node(id), depth + 1));
                    }
                    Site::Branch(id) => {
                        stack.extend(arms(id).map(|id| (Group::Arm(id), depth + 1)))
                    }
                    Site::Use(id) => {
                        let (def_arm, slot_arm) = use_arms(id);
                        for arm in [def_arm, slot_arm].into_iter().flatten() {
                            let idx = arm as usize;
                            if idx >= visited_arms.len() {
                                visited_arms.resize(idx + 1, false);
                            }
                            if !visited_arms[idx] {
                                visited_arms[idx] = true;
                                stack.push((Group::Arm(arm), depth + 1));
                            }
                        }
                    }
                    Site::Slot(_) => {}
                }
            }
        }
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
    assert!(matches!(
        tree.children(tree.root),
        [
            (_, Site::Branch(1)),
            (_, Site::Use(1)),
            (_, Site::Slot(0)),
            (_, Site::Node(1)),
            (_, Site::Node(3))
        ]
    ));
    assert!(tree.children(Group::Node(1)).is_empty());
}
