extern crate std;
use super::*;
use alloc::collections::BTreeMap;

fn balanced<K, V>(link: &Link<K, V>) -> u8 {
    let Some(node) = link else { return 0 };
    let (l, r) = (balanced(&node.left), balanced(&node.right));
    assert!(l.abs_diff(r) <= 1, "an unbalanced node");
    assert_eq!(node.height, 1 + l.max(r), "a stale height");
    node.height
}

/// Each operation agrees with an ordered map, and a copy taken before it is unchanged.
#[test]
fn agrees_with_an_ordered_map_and_copies_stand() {
    let (mut map, mut model) = (Ordered::default(), BTreeMap::new());
    let mut snapshots = Vec::new();
    let mut seed = 7u64;
    for step in 0..4_000u32 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let key = (seed >> 33) % 512;
        if seed >> 63 == 0 {
            assert_eq!(map.insert(key, step), model.insert(key, step).is_none());
        } else {
            assert_eq!(map.remove(&key), model.remove(&key).is_some());
        }
        if step % 400 == 0 {
            snapshots.push((map.clone(), model.clone()));
        }
        assert_eq!(map.len(), model.len());
        balanced(&map.root);
    }
    for (map, model) in snapshots.iter().chain([&(map, model)]) {
        let got: Vec<_> = map.iter().map(|(k, v)| (*k, *v)).collect();
        let want: Vec<_> = model.iter().map(|(k, v)| (*k, *v)).collect();
        assert_eq!(got, want);
        for from in [0, 100, 511, 600] {
            let got: Vec<_> = map.range_from(&from).map(|(k, _)| *k).collect();
            let want: Vec<_> = model.range(from..).map(|(k, _)| *k).collect();
            assert_eq!(got, want);
        }
    }
}

/// Cost law: each write to a copy makes at most height + 2 nodes (its path, the node
/// it adds and one a double rotation copies), at 1,000 and at 16,000 keys, and shares
/// every other node. The seed builds the copy over again, and
/// the same check refuses it.
#[test]
fn a_write_to_a_copy_copies_only_its_path() {
    for seed in [false, true] {
        let mut refused = 0;
        for n in [1_000u64, 16_000] {
            let mut map = Ordered::default();
            for key in 0..n {
                map.insert(key * 2, ());
            }
            let before = map.clone();
            let mut after = if seed {
                let mut rebuilt = Ordered::default();
                for (key, _) in before.iter() {
                    rebuilt.insert(*key, ());
                }
                rebuilt
            } else {
                before.clone()
            };
            after.insert(n + 1, ());
            after.remove(&(n / 2 * 2));
            let bound = 2 * (usize::from(height(&before.root)) + 2);
            let made = after.copied_from(&before);
            std::println!("{n} keys seed={seed}: {made} nodes made, bound {bound}");
            if made > bound {
                refused += 1;
            } else {
                assert_eq!(before.len() + 1 - 1, after.len());
            }
            assert!(before.contains_key(&(n / 2 * 2)), "the copy taken stands");
        }
        assert_eq!(refused, if seed { 2 } else { 0 }, "seed={seed}");
    }
}

#[test]
fn single_pass_remove_and_for_each_match_iter_and_copy_nothing_when_absent() {
    let mut map = Ordered::default();
    for k in 0..256u32 {
        map.insert(k * 2, k);
    }
    let snap = map.clone();
    // Removing an absent key on a shared map must copy zero nodes and preserve root identity.
    assert!(!map.remove(&1));
    assert!(!map.remove(&999));
    assert!(map.ptr_eq(&snap));
    assert_eq!(map.copied_from(&snap), 0);

    let mut visited = Vec::new();
    map.for_each(|&k, &v| visited.push((k, v)));
    let iter_items: Vec<_> = map.iter().map(|(&k, &v)| (k, v)).collect();
    assert_eq!(visited, iter_items);

    let mut stopped = Vec::new();
    map.for_each_from(&100, |&k, &v| {
        if k >= 120 {
            return ControlFlow::Break(());
        }
        stopped.push((k, v));
        ControlFlow::Continue(())
    });
    let range_items: Vec<_> = map
        .range_from(&100)
        .take_while(|(&k, _)| k < 120)
        .map(|(&k, &v)| (k, v))
        .collect();
    assert_eq!(stopped, range_items);

    // Removing present keys on both shared and uniquely owned roots preserves snapshot isolation.
    for k in (0..256u32).step_by(3) {
        assert!(map.remove(&(k * 2)));
    }
    balanced(&map.root);
    assert_eq!(snap.len(), 256);
    assert_eq!(map.len(), 256 - 86);
}
