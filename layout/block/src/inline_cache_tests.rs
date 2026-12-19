use super::*;
use exact_layout::{DeterministicShaper, FragmentArena, TextStyle};
use exact_text::{
    items::Items,
    lines::{Prepared, Settings},
};

fn prepare_core(text: &str) -> Rc<PreparedCore> {
    let mut shaper = DeterministicShaper::default();
    Prepared::new(
        &Items::plain(text),
        &[TextStyle::default()],
        Settings::default(),
        &mut shaper,
    )
    .unwrap()
    .core
}

fn key(index: u32, text: &str) -> PreparedCacheKey {
    PreparedCacheKey {
        block_node: NodeKey {
            index,
            generation: 1,
        },
        run_index: 0,
        block_epoch: Epoch(1),
        text_digest: u64::from(index),
        source_len: text.len(),
        env_revision: 1,
        direction: Direction::Ltr,
        tab_size_bits: 8.0_f64.to_bits(),
    }
}

fn lru_keys(cache: &PreparedCoreCache) -> Vec<PreparedCacheKey> {
    let mut keys = Vec::new();
    let mut cur = cache.head;
    while let Some(slot) = cur {
        keys.push(cache.slots[slot].key);
        cur = cache.slots[slot].next;
    }
    keys
}

#[test]
fn cold_oldest_entry_does_not_grow_recency_storage_under_hot_hits() {
    let core_a = prepare_core("Cold paragraph A stays idle in cache.");
    let core_b = prepare_core("Hot paragraph B is laid out at changing widths.");
    let core_c = prepare_core("Third paragraph C forces one LRU eviction.");
    let cost_a = core_a.estimated_bytes().max(64);
    let cost_b = core_b.estimated_bytes().max(64);
    let cost_c = core_c.estimated_bytes().max(64);

    let key_a = key(1, "A");
    let key_b = key(2, "B");
    let key_c = key(3, "C");

    // Fit A and B together, but evict one entry when C is inserted.
    let max_bytes = (cost_a + cost_b).max(cost_b + cost_c);
    assert!(cost_a + cost_b + cost_c > max_bytes);

    let mut cache = PreparedCoreCache::with_max_bytes(max_bytes);
    assert!(cache.insert(key_a, core_a.clone()).is_empty());
    assert!(cache.insert(key_b, core_b.clone()).is_empty());

    for _ in 0..10_000 {
        let hit = cache.get(key_b).expect("B must stay resident");
        assert!(Rc::ptr_eq(&hit, &core_b));
    }

    // Recency storage is strictly bound to resident entries (never 10,002 stamps).
    assert_eq!(cache.index.len(), 2);
    assert_eq!(cache.slots.len(), 2);
    assert_eq!(lru_keys(&cache), alloc::vec![key_a, key_b]);

    // Inserting C must evict cold A before hot B and preserve link integrity.
    let evicted = cache.insert(key_c, core_c.clone());
    assert_eq!(evicted.len(), 1);
    assert!(Rc::ptr_eq(&evicted[0], &core_a));
    assert!(cache.get(key_a).is_none());
    assert!(Rc::ptr_eq(&cache.get(key_b).unwrap(), &core_b));
    assert!(Rc::ptr_eq(&cache.get(key_c).unwrap(), &core_c));
    assert_eq!(cache.index.len(), 2);
    assert_eq!(cache.slots.len(), 2);
    assert_eq!(lru_keys(&cache), alloc::vec![key_b, key_c]);

    // Replacing an existing entry refreshes recency without duplicating slots.
    let core_b2 = prepare_core("Replacement core for B.");
    let replaced = cache.insert(key_b, core_b2.clone());
    assert_eq!(replaced.len(), 1);
    assert!(Rc::ptr_eq(&replaced[0], &core_b));
    assert_eq!(cache.index.len(), 2);
    assert_eq!(cache.slots.len(), 2);
    assert_eq!(lru_keys(&cache), alloc::vec![key_c, key_b]);
}

#[test]
fn stale_epoch_replaces_in_place_and_evict_node_reclaims_storage() {
    let arena = FragmentArena::default();
    let mut cache = PreparedCoreCache::default();
    let core_v1 = prepare_core("Version 1 paragraph.");
    let core_v2 = prepare_core("Version 2 paragraph with updated text.");

    let mut k_v1 = key(1, "v1");
    let mut k_run1 = k_v1;
    k_run1.run_index = 1;
    assert!(cache.insert(k_v1, core_v1.clone()).is_empty());
    assert!(cache.insert(k_run1, core_v1.clone()).is_empty());
    assert_eq!(cache.slots.len(), 2);

    // Updating the node's epoch replaces the (node, run_index) slot in place.
    k_v1.block_epoch = Epoch(2);
    k_v1.text_digest = 999;
    let evicted = cache.insert(k_v1, core_v2.clone());
    assert_eq!(evicted.len(), 1);
    assert!(Rc::ptr_eq(&evicted[0], &core_v1));
    assert_eq!(cache.slots.len(), 2);
    assert!(cache.get(key(1, "v1")).is_none());
    assert!(Rc::ptr_eq(&cache.get(k_v1).unwrap(), &core_v2));

    // A sparse run can outlive every earlier run of the same block.
    let mut sparse = key(2, "a");
    sparse.run_index = u32::MAX;
    let small = prepare_core("a");
    cache.insert(sparse, small.clone());
    for i in 3..=2048 {
        cache.insert(key(i, "a"), small.clone());
    }
    assert_eq!(cache.slots.len(), 2049);
    for i in 1..=2048 {
        cache.evict_node(key(i, "a").block_node, &arena);
    }
    assert!(cache.slots.is_empty());
    assert!(cache.index.is_empty());
    assert!(cache.extra_runs.is_empty());
    assert_eq!(cache.bytes, 0);
    assert!(cache.slots.capacity() <= 64);
    let mut queue = arena.release_queue();
    while queue.drain(64) > 0 {}
}
