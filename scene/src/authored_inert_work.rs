use super::*;

fn work(rows: u32, seed: bool) -> (usize, usize) {
    use std::cell::Cell;

    let mut scene = Snapshot::default();
    scene.roots.push(1);
    let button = flag::PRESSABLE;
    let mut insert = |id, flags, y, children| {
        scene.put_item(Item {
            node: Node { node: id, flags, y, width: 100., height: 100., ..Node::default() },
            children,
        });
    };
    insert(1, 0, 0., vec![3, 2]);
    insert(2, 0, 100., (5..5 + rows).collect());
    insert(3, 0, 0., vec![4]);
    insert(4, button, 0., vec![]);
    for id in 5..5 + rows {
        insert(id, button, 0., vec![]);
    }
    scene.sides.entries.extend([
        (1, (Entry::new(1, 2, 1, 0, 0, 0, 0, 0), "/".into())),
        (2, (Entry::new(2, 3, 1, 1, Presentation::Sheet as u32, 0, 0, 0), "/sheet".into())),
    ]);
    scene.cover();
    if seed {
        scene.covered.clear();
    }

    let visits = Cell::new(0);
    let start = std::time::Instant::now();
    assert_eq!(
        scene.hit_in(1, (0., 0.), (50., 50.), &|_| (0., 0.), false, &|| visits
            .update(|count| count + 1)),
        Some(4),
    );
    let hit_time = start.elapsed();
    let hit = visits.replace(0);
    let start = std::time::Instant::now();
    scene.preorder_visiting(1, true, &mut || visits.update(|count| count + 1));
    let preorder = visits.get();
    eprintln!(
        "{rows} rows, bypass coverage {seed}: hit {hit} {hit_time:?}, preorder {preorder} {:?}",
        start.elapsed()
    );
    (hit, preorder)
}

#[test]
fn covered_page_cost_follows_the_open_sheet() {
    for rows in [10, 10_000] {
        let actual = work(rows, false);
        assert_eq!(actual, (4, 4));
        let seed = work(rows, true);
        assert_eq!(seed, (4 + rows as usize, 4 + rows as usize));
        assert!(seed.0 > 4 && seed.1 > 4, "the route-pruning law must refuse the seed");
    }
}

#[test]
fn a_single_caption_needs_no_pending_siblings() {
    let mut scene = Snapshot::default();
    for (id, children) in [
        (1, vec![2]),
        (2, vec![3]),
        (3, vec![]),
        (4, vec![1, 5, 6]),
        (5, vec![7]),
        (6, vec![]),
        (7, vec![]),
    ] {
        let node = Node { node: id, ..Node::default() };
        for &child in &children {
            scene.parents.insert(child, id);
        }
        scene.put_item(Item { node, children });
    }
    for flags in [0, flag::AUTHOREDINERT] {
        let node = Node { node: 8, flags, ..Node::default() };
        scene.put_item(Item { node, children: vec![] });
        for live in [true, false] {
            let walk = |root| {
                let mut ids = Vec::new();
                let mut slots = 0;
                scene.walk_preorder(root, live, &mut |n| slots = slots.max(n), &mut |item| {
                    ids.push(item.node.node);
                    item.node.node != 5
                });
                (ids, slots)
            };
            assert_eq!(walk(1), (vec![1, 2, 3], 0));
            assert_eq!(walk(4).0, [4, 1, 2, 3, 5, 6]);
        }
    }
}
