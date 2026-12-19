use super::*;

#[test]
fn sparse_branches_route_every_bit_after_relocation() {
    assert!(core::mem::size_of::<DirNode>() <= 32);
    let mut tree = SparseIndex::default();
    tree.insert(0, 7);
    for bit in (0..128).rev() {
        tree.insert(1 << bit, bit);
    }
    for bit in 0..128 {
        let number = 1 << bit;
        assert_eq!(tree.get(number), Some(bit as usize));
        assert_eq!(tree.get(!number), None);
        tree.update(number, 128 + bit);
        assert_eq!(tree.get(number), Some(128 + bit as usize));
        tree.remove(number);
        assert_eq!(tree.get(number), None);
        assert_eq!(tree.get(0), Some(7));
    }
}

#[test]
fn sparse_and_dense_pages_insert_remove_pop_and_reinsert() {
    let mut pages: Pages<u64> = Pages::default();
    // Dense sequential pages.
    for i in 0..600u32 {
        let key = NodeKey {
            index: i,
            generation: 0,
        };
        assert_eq!(pages.insert(key, u64::from(i)), None);
    }
    assert_eq!(pages.len(), 600);
    // Remove middle dense page completely (256..512).
    for i in 256..512u32 {
        let key = NodeKey {
            index: i,
            generation: 0,
        };
        assert_eq!(pages.remove(&key), Some(u64::from(i)));
    }
    // Sparse out-of-order generations (distinct pages, reverse and scrambled).
    for g in (1..=1000u32).rev() {
        let key = NodeKey {
            index: g % 7,
            generation: g.wrapping_mul(2654435761) | 1,
        };
        pages.insert(key, u64::from(g));
    }
    assert_eq!(pages.len(), 600 - 256 + 1000);
    for g in 1..=1000u32 {
        let key = NodeKey {
            index: g % 7,
            generation: g.wrapping_mul(2654435761) | 1,
        };
        assert_eq!(pages.get(&key), Some(&u64::from(g)));
    }
    // Remove half the sparse keys and verify remaining dense + sparse keys.
    for g in (1..=1000u32).step_by(2) {
        let key = NodeKey {
            index: g % 7,
            generation: g.wrapping_mul(2654435761) | 1,
        };
        assert_eq!(pages.remove(&key), Some(u64::from(g)));
        assert_eq!(pages.get(&key), None);
    }
    for i in (0..256u32).chain(512..600u32) {
        let key = NodeKey {
            index: i,
            generation: 0,
        };
        assert_eq!(pages.get(&key), Some(&u64::from(i)));
    }
    for g in (2..=1000u32).step_by(2) {
        let key = NodeKey {
            index: g % 7,
            generation: g.wrapping_mul(2654435761) | 1,
        };
        assert_eq!(pages.get(&key), Some(&u64::from(g)));
    }
    // Drain via pop().
    let expected = pages.len();
    let mut popped = 0;
    while pages.pop().is_some() {
        popped += 1;
    }
    assert_eq!(popped, expected);
    assert!(pages.is_empty());
    assert_eq!(pages.iter().count(), 0);
    // Re-insert into previously drained dense & sparse slots.
    let k1 = NodeKey {
        index: 300,
        generation: 0,
    };
    let k2 = NodeKey {
        index: 1,
        generation: 99,
    };
    assert_eq!(pages.insert(k1, 11), None);
    assert_eq!(pages.insert(k2, 22), None);
    assert_eq!(pages.get(&k1), Some(&11));
    assert_eq!(pages.get(&k2), Some(&22));
}

/// One slot on each page, at the page's first key.
fn page_key(page: usize) -> NodeKey {
    NodeKey {
        index: u32::try_from(page * 256).unwrap(),
        generation: 0,
    }
}

#[test]
fn increasing_pages_keep_only_the_dense_chunks_that_hold_a_page() {
    const WINDOW: usize = 300;
    for chunks in [8, 64] {
        let mut pages: Pages<usize> = Pages::default();
        let mut most = 0;
        for page in 0..chunks * PAGES_PER_CHUNK {
            assert_eq!(pages.insert(page_key(page), page), None);
            if let Some(gone) = page.checked_sub(WINDOW) {
                assert_eq!(pages.remove(&page_key(gone)), Some(gone));
                assert_eq!(pages.get(&page_key(gone)), None);
            }
            let first = page.saturating_sub(WINDOW - 1);
            assert_eq!(pages.index.dense_base, first / PAGES_PER_CHUNK);
            most = most.max(pages.index.dense.len());
        }
        let end = chunks * PAGES_PER_CHUNK;
        for page in end - WINDOW..end {
            assert_eq!(pages.get(&page_key(page)), Some(&page));
        }
        assert_eq!(pages.len(), WINDOW);
        assert_eq!(most, 3, "{chunks} chunks of increasing pages");
        assert!(pages.index.sparse.is_none());

        // Emptied, the dense chunks keep the last one, partly filled, and go on.
        let end = end + 10;
        for page in end - 10..end {
            assert_eq!(pages.insert(page_key(page), page), None);
        }
        for page in end - WINDOW - 10..end {
            assert_eq!(pages.remove(&page_key(page)), Some(page));
        }
        assert!(pages.is_empty());
        assert_eq!(pages.index.dense.len(), 1);
        assert_eq!(pages.insert(page_key(end), end), None);
        assert_eq!(pages.get(&page_key(end)), Some(&end));
        assert!(pages.index.sparse.is_none());

        // A page below the first dense chunk comes back through the sparse index.
        assert_eq!(pages.insert(page_key(5), 5), None);
        assert_eq!(pages.get(&page_key(5)), Some(&5));
        assert!(pages.index.sparse.is_some());
        assert_eq!(pages.remove(&page_key(5)), Some(5));
        assert_eq!(pages.remove(&page_key(end)), Some(end));
        assert!(pages.is_empty());
    }
}

#[test]
fn a_page_that_stays_does_not_keep_the_emptied_chunks_after_it() {
    const WINDOW: usize = 300;
    for chunks in [8, 64] {
        let mut pages: Pages<usize> = Pages::default();
        let mut most = 0;
        for page in 0..chunks * PAGES_PER_CHUNK {
            assert_eq!(pages.insert(page_key(page), page), None);
            if let Some(gone) = page.checked_sub(WINDOW).filter(|&gone| gone != 0) {
                assert_eq!(pages.remove(&page_key(gone)), Some(gone));
                assert!(pages.index.sparse.is_none(), "removing {gone} moved pages");
            }
            let held = pages.index.dense.iter().filter(|c| !c.slots.is_empty());
            most = most.max(held.count());
        }
        assert_eq!(most, 4, "{chunks} chunks behind a page that stays");
        assert_eq!(pages.len(), WINDOW + 1);
        assert_eq!(pages.get(&page_key(0)), Some(&0));
        let end = chunks * PAGES_PER_CHUNK;
        for page in end - WINDOW..end {
            assert_eq!(pages.get(&page_key(page)), Some(&page));
        }
        // A page put back in an emptied chunk takes its slots again.
        assert_eq!(pages.get(&page_key(PAGES_PER_CHUNK)), None);
        assert_eq!(pages.insert(page_key(PAGES_PER_CHUNK), 1), None);
        assert_eq!(pages.get(&page_key(PAGES_PER_CHUNK)), Some(&1));
        assert_eq!(pages.remove(&page_key(PAGES_PER_CHUNK)), Some(1));
        assert_eq!(pages.remove(&page_key(0)), Some(0));
        assert_eq!(pages.get(&page_key(0)), None);
        let first = (end - WINDOW) / PAGES_PER_CHUNK;
        assert_eq!(pages.index.dense_base, first, "{chunks} chunks");
        assert!(pages.index.sparse.is_none());
    }
}

#[test]
fn pages_that_stay_in_every_chunk_hold_at_most_the_dense_chunk_limit() {
    for chunks in [72, 576] {
        let mut pages: Pages<usize> = Pages::default();
        let mut most = 0;
        for page in 0..chunks * PAGES_PER_CHUNK {
            assert_eq!(pages.insert(page_key(page), page), None);
            if let Some(gone) = page
                .checked_sub(1)
                .filter(|gone| gone % PAGES_PER_CHUNK != 0)
            {
                assert_eq!(pages.remove(&page_key(gone)), Some(gone));
            }
            most = most.max(pages.index.dense.len());
        }
        assert_eq!(most, DENSE_CHUNKS, "{chunks} chunks of pages that stay");
        for chunk in 0..chunks {
            let page = chunk * PAGES_PER_CHUNK;
            assert_eq!(pages.get(&page_key(page)), Some(&page));
        }
        assert_eq!(pages.len(), chunks + 1);
    }
}

#[test]
fn a_removed_out_of_order_page_lets_increasing_pages_go_on_densely() {
    let mut pages: Pages<usize> = Pages::default();
    assert_eq!(pages.insert(page_key(0), 0), None);
    assert_eq!(pages.insert(page_key(1_000), 1_000), None);
    assert_eq!(pages.remove(&page_key(1_000)), Some(1_000));
    for page in 1..=600 {
        assert_eq!(pages.insert(page_key(page), page), None);
    }
    assert_eq!(pages.index.dense_len, 601);
    assert_eq!(pages.index.dense.len(), 3);
    for page in 0..=600 {
        assert_eq!(pages.get(&page_key(page)), Some(&page));
    }
    assert_eq!(pages.get(&page_key(1_000)), None);
}

#[test]
fn demoted_dense_chunks_release_directory_storage_when_drained() {
    const TOTAL: usize = 256 * PAGES_PER_CHUNK; // 65,536 pages (256 chunks > 64 dense limit)

    // Full drain in ascending order: both dense and sparse directories release all chunks.
    let mut pages: Pages<usize> = Pages::default();
    for page in 0..TOTAL {
        assert_eq!(pages.insert(page_key(page), page), None);
    }
    assert_eq!(pages.index.dense.len(), DENSE_CHUNKS);
    assert!(pages.index.sparse.as_deref().unwrap().chunks.len() > 64);
    for page in 0..TOTAL {
        assert_eq!(pages.remove(&page_key(page)), Some(page));
    }
    assert!(pages.is_empty());
    assert_eq!(pages.index.dense.len(), 0);
    assert!(pages.index.sparse.is_none());

    // Drain leaving page 0 live (demoted into sparse): dense releases all chunks and
    // sparse compacts down to a single live entry and one chunk.
    let mut pages: Pages<usize> = Pages::default();
    for page in 0..TOTAL {
        assert_eq!(pages.insert(page_key(page), page), None);
    }
    for page in 1..TOTAL {
        assert_eq!(pages.remove(&page_key(page)), Some(page));
    }
    assert_eq!(pages.len(), 1);
    assert_eq!(pages.get(&page_key(0)), Some(&0));
    assert_eq!(pages.index.dense.len(), 0);
    let sparse = pages
        .index
        .sparse
        .as_deref()
        .expect("page 0 stays in sparse");
    assert_eq!(sparse.entries, 1);
    assert_eq!(sparse.chunks.len(), 1);
    assert!(sparse.chunks.capacity() <= 8);

    // Removing the last live page drops the sparse directory completely.
    assert_eq!(pages.remove(&page_key(0)), Some(0));
    assert!(pages.is_empty());
    assert_eq!(pages.index.dense.len(), 0);
    assert!(pages.index.sparse.is_none());

    // Drain in descending order as well.
    let mut pages: Pages<usize> = Pages::default();
    for page in 0..TOTAL {
        assert_eq!(pages.insert(page_key(page), page), None);
    }
    for page in (0..TOTAL).rev() {
        assert_eq!(pages.remove(&page_key(page)), Some(page));
    }
    assert!(pages.is_empty());
    assert_eq!(pages.index.dense.len(), 0);
    assert!(pages.index.sparse.is_none());
}

#[test]
fn recycled_generations_stay_dense_and_handle_collisions() {
    let mut pages: Pages<u64> = Pages::default();
    for i in 0..600u32 {
        assert_eq!(
            pages.insert(
                NodeKey {
                    index: i,
                    generation: 0
                },
                u64::from(i)
            ),
            None
        );
    }
    // Simulate virtualized scroll recycling across 200 generations on slots 0..600.
    for gen in 1..=200u32 {
        let base = (gen * 37) % 560;
        for off in 0..40u32 {
            let idx = base + off;
            let old_gen = pages
                .nodes()
                .find_map(|(k, _)| (k.index == idx).then_some(k.generation))
                .unwrap();
            let old = NodeKey {
                index: idx,
                generation: old_gen,
            };
            assert!(pages.remove(&old).is_some());
            assert_eq!(pages.get(&old), None);
            let next = NodeKey {
                index: idx,
                generation: old_gen + 1,
            };
            assert_eq!(
                pages.insert(next, u64::from(gen) * 1000 + u64::from(idx)),
                None
            );
        }
        assert!(
            pages.index.sparse.is_none(),
            "recycled slots stayed on dense index pages at gen {gen}"
        );
        assert_eq!(pages.page_count(), 3);
        assert_eq!(pages.overflow, 0);
    }

    // Explicit collision: tag > 0 occupies primary, then tag == 0 arrives and evicts it to overflow.
    let mut c: Pages<u32> = Pages::default();
    let k_high = NodeKey {
        index: 5,
        generation: 7,
    };
    let k_zero = NodeKey {
        index: 5,
        generation: 0,
    };
    let k_other = NodeKey {
        index: 5,
        generation: 9,
    };
    assert_eq!(c.insert(k_high, 70), None);
    assert_eq!(c.insert(k_zero, 10), None);
    assert_eq!(c.insert(k_other, 90), None);
    assert_eq!(c.len(), 3);
    assert_eq!(c.get(&k_high), Some(&70));
    assert_eq!(c.get(&k_zero), Some(&10));
    assert_eq!(c.get(&k_other), Some(&90));
    // Updating an overflow key must update in place without duplicating it.
    assert_eq!(c.insert(k_high, 71), Some(70));
    assert_eq!(c.len(), 3);
    assert_eq!(c.get(&k_high), Some(&71));
    // Removing primary leaves overflow keys intact and findable.
    assert_eq!(c.remove(&k_zero), Some(10));
    assert_eq!(c.get(&k_zero), None);
    assert_eq!(c.get(&k_high), Some(&71));
    assert_eq!(c.get(&k_other), Some(&90));
    // Updating overflow key while primary is now empty still updates in place.
    assert_eq!(c.insert(k_high, 72), Some(71));
    assert_eq!(c.len(), 2);
    assert_eq!(c.get(&k_high), Some(&72));
    // Verify iter() reconstructs exact NodeKey bits for both primary and overflow.
    let mut seen: Vec<(NodeKey, u32)> = c.nodes().map(|(k, &v)| (k, v)).collect();
    seen.sort_by_key(|(k, _)| (k.index, k.generation));
    assert_eq!(seen, vec![(k_high, 72), (k_other, 90)]);
    // With generation zero the two page numbers have the same low 32 bits.
    for node in [k_high, k_zero] {
        let mut scenes: Pages<u32> = Pages::default();
        let s0: crate::SceneKey = (node, 0);
        let s1: crate::SceneKey = (node, 1);
        scenes.insert_fresh(s0, 100);
        scenes.insert_fresh(s1, 200);
        assert_eq!(scenes.get(&s0), Some(&100));
        assert_eq!(scenes.get(&s1), Some(&200));
        assert_eq!(scenes.remove(&s0), Some(100));
        assert_eq!(scenes.get(&s1), Some(&200));
        assert_eq!(scenes.remove(&s1), Some(200));
        assert!(scenes.is_empty());
    }
}

#[test]
fn node_marks_stay_dense_across_generations_and_handle_collisions() {
    let mut marks = NodeMarks::default();
    for round in 1..=20u32 {
        for idx in 0..600u32 {
            let key = NodeKey {
                index: idx,
                generation: round + (idx % 7),
            };
            assert!(marks.insert(key));
            assert!(!marks.insert(key));
            assert!(marks.contains(&key));
            assert!(!marks.contains(&NodeKey {
                index: idx,
                generation: key.generation + 1,
            }));
        }
        assert_eq!(marks.entries, 0, "no radix splits for single-gen-per-index");
        // Colliding generation on same index falls back cleanly to radix tree.
        let collide = NodeKey {
            index: 42,
            generation: round + 999,
        };
        assert!(marks.insert(collide));
        assert!(!marks.insert(collide));
        assert!(marks.contains(&collide));
        assert!(marks.contains(&NodeKey {
            index: 42,
            generation: round + (42 % 7),
        }));
        assert_eq!(marks.len(), 601);
        marks.clear();
        assert!(marks.is_empty());
        assert!(!marks.contains(&collide));
    }
}

#[test]
fn page_index_promotes_sparse_entry_when_dense_grows_past_it() {
    let mut index = PageIndex::default();
    index.insert(0, 10);
    // Insert beyond dense_len + 16 so page 25 starts in the sparse tree.
    index.insert(25, 250);
    assert_eq!(index.get(25), Some(250));
    // Advance dense_len past 25 in small steps so dense absorbs page 25.
    index.insert(15, 150);
    index.insert(30, 300);
    assert_eq!(index.get(25), Some(250));
    // Updating and removing page 25 must find it in dense rather than losing it.
    index.update(25, 251);
    assert_eq!(index.get(25), Some(251));
    index.remove(25);
    assert_eq!(index.get(25), None);
    assert_eq!(index.get(30), Some(300));
}
