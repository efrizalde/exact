//! Sparse integer directory. Nibbles decrease along a path, bounding lookup by at most
//! sixteen steps (four for dense tables up to 65,536 slots). A retained root copies only
//! the path being written.
use alloc::{rc::Rc, vec, vec::Vec};

#[derive(Clone)]
enum Node<T> {
    Entry(u64, T),
    Branch {
        /// Bit shift of the branched nibble, a multiple of 4 in `0..=60`.
        shift: u8,
        /// Common bits strictly above this branch's nibble.
        prefix: u64,
        /// Occupied nibbles in `0..16`.
        mask: u16,
        /// Present children in ascending nibble order.
        children: Vec<Rc<Node<T>>>,
    },
}

pub struct Directory<T>(Option<Rc<Node<T>>>);

impl<T> Clone for Directory<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Default for Directory<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T> Directory<T> {
    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    pub(crate) async fn drop_async(self) {
        self.drop_with_async(async |_| {}).await;
    }

    pub(crate) async fn drop_with_async<F>(mut self, mut drop_val: F)
    where
        F: AsyncFnMut(T),
    {
        let Some(root) = self.0.take() else {
            return;
        };
        let mut stack = vec![root];
        let mut dropped = 0usize;
        while let Some(node) = stack.pop() {
            if let Ok(node) = Rc::try_unwrap(node) {
                match node {
                    Node::Entry(_, val) => drop_val(val).await,
                    Node::Branch { children, .. } => {
                        for child in children {
                            stack.push(child);
                        }
                    }
                }
                dropped += 1;
                if dropped % 16 == 0 {
                    crate::stepped::yield_checkpoint().await;
                }
            }
        }
    }
}

#[inline]
fn nibble(key: u64, shift: u8) -> u32 {
    ((key >> shift) & 0xf) as u32
}

#[inline]
fn prefix_mask(shift: u8) -> u64 {
    if shift >= 60 {
        0
    } else {
        !0u64 << (shift + 4)
    }
}

#[inline]
fn prefix_of(key: u64, shift: u8) -> u64 {
    key & prefix_mask(shift)
}

#[inline]
fn diff_shift(a: u64, b: u64) -> u8 {
    debug_assert_ne!(a, b);
    (((63 - (a ^ b).leading_zeros()) / 4) * 4) as u8
}

#[inline]
fn child_index(mask: u16, bit: u16) -> usize {
    (mask & (bit - 1)).count_ones() as usize
}

fn fork<T>(shift: u8, a_key: u64, a: Rc<Node<T>>, b_key: u64, b: Rc<Node<T>>) -> Rc<Node<T>> {
    let na = nibble(a_key, shift);
    let nb = nibble(b_key, shift);
    debug_assert_ne!(na, nb);
    let mask = (1u16 << na) | (1u16 << nb);
    let children = if na < nb { vec![a, b] } else { vec![b, a] };
    Rc::new(Node::Branch {
        shift,
        prefix: prefix_of(a_key, shift),
        mask,
        children,
    })
}

impl<T> Directory<T> {
    pub fn iter(&self) -> impl Iterator<Item = (u64, &T)> {
        let mut stack: Vec<_> = self.0.as_deref().into_iter().collect();
        core::iter::from_fn(move || loop {
            match stack.pop()? {
                Node::Entry(k, value) => return Some((*k, value)),
                Node::Branch { children, .. } => {
                    for child in children.iter().rev() {
                        stack.push(child.as_ref());
                    }
                }
            }
        })
    }

    pub fn get(&self, key: u64) -> Option<&T> {
        let mut node = self.0.as_deref()?;
        loop {
            match node {
                Node::Entry(k, v) => return (*k == key).then_some(v),
                Node::Branch {
                    shift,
                    prefix,
                    mask,
                    children,
                } => {
                    if prefix_of(key, *shift) != *prefix {
                        return None;
                    }
                    let bit = 1u16 << nibble(key, *shift);
                    if mask & bit == 0 {
                        return None;
                    }
                    node = &children[child_index(*mask, bit)];
                }
            }
        }
    }
}

impl<T: Clone> Directory<T> {
    pub fn get_mut(&mut self, key: u64) -> Option<&mut T> {
        let mut node = self.0.as_mut()?;
        loop {
            match node.as_ref() {
                Node::Entry(k, _) => {
                    if *k != key {
                        return None;
                    }
                    let Node::Entry(_, v) = Rc::make_mut(node) else {
                        unreachable!()
                    };
                    return Some(v);
                }
                Node::Branch {
                    shift,
                    prefix,
                    mask,
                    ..
                } => {
                    let (shift, prefix, mask) = (*shift, *prefix, *mask);
                    if prefix_of(key, shift) != prefix {
                        return None;
                    }
                    let bit = 1u16 << nibble(key, shift);
                    if mask & bit == 0 {
                        return None;
                    }
                    let idx = child_index(mask, bit);
                    let Node::Branch { children, .. } = Rc::make_mut(node) else {
                        unreachable!()
                    };
                    node = &mut children[idx];
                }
            }
        }
    }

    pub(crate) fn get_or_insert_with<E>(
        &mut self,
        key: u64,
        make: impl FnOnce() -> Result<T, E>,
    ) -> Result<&mut T, E> {
        let mut node = match &mut self.0 {
            slot @ None => {
                let root = slot.insert(Rc::new(Node::Entry(key, make()?)));
                let Node::Entry(_, value) = Rc::make_mut(root) else {
                    unreachable!()
                };
                return Ok(value);
            }
            Some(node) => node,
        };
        loop {
            let (other, shift) = match node.as_ref() {
                Node::Entry(k, _) if *k == key => break,
                Node::Entry(k, _) => (*k, diff_shift(*k, key)),
                Node::Branch { shift, prefix, .. } if prefix_of(key, *shift) != *prefix => {
                    (*prefix, diff_shift(*prefix, key))
                }
                Node::Branch { shift, mask, .. } => {
                    let bit = 1u16 << nibble(key, *shift);
                    let idx = child_index(*mask, bit);
                    let Node::Branch { mask, children, .. } = Rc::make_mut(node) else {
                        unreachable!()
                    };
                    if *mask & bit == 0 {
                        children.insert(idx, Rc::new(Node::Entry(key, make()?)));
                        *mask |= bit;
                        node = &mut children[idx];
                        break;
                    }
                    node = &mut children[idx];
                    continue;
                }
            };
            let new = Rc::new(Node::Entry(key, make()?));
            *node = fork(shift, other, node.clone(), key, new);
            let Node::Branch { children, .. } = Rc::make_mut(node) else {
                unreachable!()
            };
            let index = usize::from(nibble(other, shift) < nibble(key, shift));
            node = &mut children[index];
            break;
        }
        let Node::Entry(_, value) = Rc::make_mut(node) else {
            unreachable!()
        };
        Ok(value)
    }

    pub fn put(&mut self, key: u64, value: T) {
        let Some(mut node) = self.0.as_mut() else {
            self.0 = Some(Rc::new(Node::Entry(key, value)));
            return;
        };
        loop {
            match node.as_ref() {
                Node::Entry(old_key, _) => {
                    let old_key = *old_key;
                    if old_key == key {
                        if let Some(Node::Entry(_, v)) = Rc::get_mut(node) {
                            *v = value;
                        } else {
                            *node = Rc::new(Node::Entry(key, value));
                        }
                    } else {
                        let shift = diff_shift(old_key, key);
                        let old = node.clone();
                        let new = Rc::new(Node::Entry(key, value));
                        *node = fork(shift, old_key, old, key, new);
                    }
                    return;
                }
                Node::Branch {
                    shift,
                    prefix,
                    mask,
                    ..
                } => {
                    let (shift, prefix, mask) = (*shift, *prefix, *mask);
                    let key_prefix = prefix_of(key, shift);
                    if key_prefix != prefix {
                        let split = diff_shift(prefix, key_prefix);
                        let old = node.clone();
                        let new = Rc::new(Node::Entry(key, value));
                        *node = fork(split, prefix, old, key, new);
                        return;
                    }
                    let bit = 1u16 << nibble(key, shift);
                    let idx = child_index(mask, bit);
                    let Node::Branch { mask, children, .. } = Rc::make_mut(node) else {
                        unreachable!()
                    };
                    if *mask & bit == 0 {
                        *mask |= bit;
                        children.insert(idx, Rc::new(Node::Entry(key, value)));
                        return;
                    }
                    node = &mut children[idx];
                }
            }
        }
    }

    /// Keep the prepared entries and splice in disjoint subtrees as a unit.
    pub(crate) fn overlay(&mut self, incoming: Self) {
        fn path<T>(node: &Node<T>) -> (u64, Option<u8>) {
            match node {
                Node::Entry(key, _) => (*key, None),
                Node::Branch { prefix, shift, .. } => (*prefix, Some(*shift)),
            }
        }
        fn merge<T: Clone>(held: &mut Rc<Node<T>>, new: &Rc<Node<T>>) {
            if Rc::ptr_eq(held, new) {
                return;
            }
            let (a, level) = path(held);
            let (b, next) = path(new);
            if a != b {
                let split = diff_shift(a, b);
                if Some(split) > level.max(next) {
                    *held = fork(split, a, held.clone(), b, new.clone());
                    return;
                }
            }
            if level > next {
                let Node::Branch {
                    shift,
                    mask,
                    children,
                    ..
                } = Rc::make_mut(held)
                else {
                    unreachable!()
                };
                let bit = 1u16 << nibble(b, *shift);
                let idx = child_index(*mask, bit);
                if *mask & bit == 0 {
                    *mask |= bit;
                    children.insert(idx, new.clone());
                } else {
                    merge(&mut children[idx], new);
                }
            } else if let Node::Branch { children, .. } = new.as_ref() {
                for child in children {
                    merge(held, child);
                }
            } else {
                *held = new.clone();
            }
        }

        if let Some(root) = incoming.0 {
            match &mut self.0 {
                Some(held) => merge(held, &root),
                None => self.0 = Some(root),
            }
        }
    }

    pub fn remove(&mut self, key: u64) {
        fn erase<T: Clone>(node: &mut Rc<Node<T>>, key: u64) -> bool {
            match node.as_ref() {
                Node::Entry(k, _) => *k == key,
                Node::Branch {
                    shift,
                    prefix,
                    mask,
                    ..
                } => {
                    let (shift, prefix, mask) = (*shift, *prefix, *mask);
                    if prefix_of(key, shift) != prefix {
                        return false;
                    }
                    let bit = 1u16 << nibble(key, shift);
                    if mask & bit == 0 {
                        return false;
                    }
                    let idx = child_index(mask, bit);
                    let Node::Branch { mask, children, .. } = Rc::make_mut(node) else {
                        unreachable!()
                    };
                    if erase(&mut children[idx], key) {
                        *mask &= !bit;
                        children.remove(idx);
                        if children.len() == 1 {
                            *node = children.pop().unwrap();
                        }
                    }
                    false
                }
            }
        }
        if self.get(key).is_none() {
            return;
        }
        if self.0.as_mut().is_some_and(|n| erase(n, key)) {
            self.0 = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Directory;
    use alloc::{collections::BTreeMap, vec::Vec};

    #[test]
    fn lazy_insert_preserves_siblings_and_snapshots_on_refusal() {
        let mut dir = Directory::default();
        for k in [0xf0, 0xf3, 0x01] {
            *dir.get_or_insert_with(k, || Ok::<_, ()>(0)).unwrap() = k;
        }
        let held = dir.clone();
        *dir.get_or_insert_with(0xf0, || Err(())).unwrap() += 1;
        assert_eq!(dir.get_or_insert_with(0xf2, || Err(())), Err(()));
        assert_eq!(dir.get(0xf2), None);
        assert_eq!(dir.get(0xf3), Some(&0xf3));
        assert_eq!(dir.get(0x01), Some(&0x01));
        assert_eq!(dir.get(0xf0), Some(&0xf1));
        assert_eq!(held.get(0xf0), Some(&0xf0));
    }

    #[test]
    fn overlay_matches_replacement_across_sparse_and_dense_prefixes() {
        let mut dir = Directory::default();
        let mut model = BTreeMap::new();
        for shift in [0, 60, 4, 32, 0, 56, 8, 60] {
            let prior = dir.clone();
            let mut incoming = Directory::default();
            for i in 0..57u64 {
                incoming.put(i << shift, i + shift as u64);
            }
            assert!(prior.iter().eq(model.iter().map(|(&k, v)| (k, v))));
            dir.overlay(incoming.clone());
            model.extend(incoming.iter().map(|(k, &v)| (k, v)));
            assert!(dir.iter().eq(model.iter().map(|(&k, v)| (k, v))));
            for (key, value) in incoming.iter() {
                assert!(core::ptr::eq(dir.get(key).unwrap(), value));
            }
        }
    }

    #[test]
    fn ordered_persistent_and_sparse() {
        let mut dir = Directory::default();
        let mut model = BTreeMap::new();
        let mut x = 0x9e37_79b9_7f4a_7c15u64;
        for i in 0..2_000u64 {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let k = if i % 3 == 0 { i } else { x };
            dir.put(k, i);
            model.insert(k, i);
        }
        let snapshot = dir.clone();
        let keys: Vec<_> = model.keys().copied().collect();
        for (idx, k) in keys.iter().copied().enumerate() {
            assert_eq!(dir.get(k), Some(&model[&k]));
            if idx % 2 == 0 {
                *dir.get_mut(k).unwrap() += 10_000;
            } else {
                dir.remove(k);
            }
        }
        dir.remove(u64::MAX);
        assert_eq!(dir.get_mut(u64::MAX), None);
        let snap_items: Vec<_> = snapshot.iter().map(|(k, &v)| (k, v)).collect();
        let model_items: Vec<_> = model.iter().map(|(&k, &v)| (k, v)).collect();
        assert_eq!(snap_items, model_items);
        let after: Vec<_> = dir.iter().map(|(k, &v)| (k, v)).collect();
        let expected: Vec<_> = keys
            .iter()
            .enumerate()
            .filter(|(idx, _)| idx % 2 == 0)
            .map(|(_, k)| (*k, model[k] + 10_000))
            .collect();
        assert_eq!(after, expected);
    }
}
