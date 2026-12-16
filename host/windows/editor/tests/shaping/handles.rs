// Each retained row names the old slot's handle. The changed middle can
// use free handles, even if the number of slots changed.
pub fn handles(old: &[usize], count: usize, head: usize, tail: usize) -> (Vec<usize>, Vec<usize>) {
    assert!(head + tail <= count.min(old.len()));
    let mut next = vec![usize::MAX; count];
    let mut index = vec![usize::MAX; count.max(old.iter().copied().max().map_or(0, |x| x + 1))];
    next[..head].copy_from_slice(&old[..head]);
    next[count - tail..].copy_from_slice(&old[old.len() - tail..]);
    for slot in (0..head).chain(count - tail..count) {
        assert_eq!(index[next[slot]], usize::MAX);
        index[next[slot]] = slot;
    }
    let mut available = 0;
    for (slot, id) in next.iter_mut().enumerate().take(count - tail).skip(head) {
        while index[available] != usize::MAX {
            available += 1;
        }
        index[available] = slot;
        *id = available;
    }
    (next, index)
}
