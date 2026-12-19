use super::super::apply_tests::node_item;
use super::*;
fn tree() -> Snapshot {
    let mut s = Snapshot { roots: vec![1, 4], ..Snapshot::default() };
    for (id, y, kids) in
        [(1, 0.125, vec![2]), (2, 0.125, vec![3]), (3, 0., vec![]), (4, 0., vec![])]
    {
        for &child in &kids {
            s.parents.insert(child, id);
        }
        s.put_item(node_item(id, 1, y, 0, kids));
    }
    s
}
fn project(g: &PixelGrid, id: u32, y: f64, h: f64) -> (f64, f64) {
    let [_, t, _, h] = g.frame(Some(id), [0., y, 21., h]);
    (t, h)
}
#[test]
fn adjacent_edges_use_the_absolute_layout_position() {
    let s = tree();
    let mut g = PixelGrid::default();
    assert!(g.update(&s, true, 3., &[], []).is_empty());
    assert_eq!(project(&g, 1, 0.125, 52.), (1. / 3., 52.));
    assert_eq!(project(&g, 2, 0., 52.), (0., 52.));
    let (_, a) = project(&g, 4, 0.125, 0.125);
    let (b, _) = project(&g, 4, 0.25, 12.);
    assert_eq!(a, b);
    assert_eq!(b, 1. / 3.);
    assert_eq!(project(&g, 4, -0.5, 1.), (-1. / 3., 1.));
    assert_eq!(project(&g, 4, 0.5, 1.), (2. / 3., 1.));
    assert_eq!(g.frame(None, [0., 338.828125, 352., 50.]), [0., 1016. / 3., 352., 50.]);
    // A viewless parent is already included in the local frame.
    assert_eq!(g.frame(None, [0., 0.25, 4., 4.])[1], 1. / 3.);
    assert_eq!(s.item(1).unwrap().node.y, 0.125);
}
#[test]
fn only_moves_that_change_a_parent_fraction_revisit_its_descendants() {
    let mut s = tree();
    let mut g = PixelGrid::default();
    g.update(&s, true, 3., &[], []);
    s.items.get_mut(&1).unwrap().node.y += 10.;
    assert!(g.update(&s, false, 3., &[1], []).is_empty());
    s.items.get_mut(&1).unwrap().node.y = 0.;
    let changed = g.update(&s, false, 3., &[1, 1], []);
    assert!(changed.contains(&2) && changed.contains(&3) && !changed.contains(&4));
    assert_eq!(project(&g, 1, 0.125, 52.), (0., 52.));
    // Dirty children can arrive before the parent in a delta.
    s.items.get_mut(&2).unwrap().node.y = 0.0625;
    s.items.get_mut(&1).unwrap().node.y = 0.125;
    g.update(&s, false, 3., &[2, 1], []);
    assert_eq!(project(&g, 2, 0.125, 4.), (0., 4.));
    s.items.get_mut(&1).unwrap().children.clear();
    s.items.get_mut(&4).unwrap().children.push(2);
    s.parents.insert(2, 4);
    g.update(&s, false, 3., &[2], []);
    assert_eq!(project(&g, 2, 0.125, 4.), (1. / 3., 4.));
    let changed = g.update(&s, false, 2., &[], []);
    assert_eq!(changed.len(), 4);
    assert_eq!(project(&g, 2, 0.125, 4.), (0., 4.));
    s.items.remove(&2);
    s.items.remove(&3);
    s.items.get_mut(&4).unwrap().children.clear();
    g.update(&s, false, 2., &[], [2, 3]);
    assert!(!g.origins.contains_key(&2));
    assert!(!g.origins.contains_key(&3));
}

#[test]
fn one_pixel_of_title_motion_keeps_the_rows_on_their_grid() {
    let mut s = tree();
    let mut g = PixelGrid::default();
    g.update(&s, true, 2., &[], []);
    let before = project(&g, 2, 0., 52.);
    for delta in [-0.5, 1.5, -1.] {
        s.items.get_mut(&1).unwrap().node.y += delta;
        assert!(g.update(&s, false, 2., &[1], []).is_empty());
        assert_eq!(project(&g, 2, 0., 52.), before);
    }
    // At three pixels per point, half a point changes the descendant's phase.
    g.update(&s, true, 3., &[], []);
    s.items.get_mut(&1).unwrap().node.y -= 0.5;
    assert!(g.update(&s, false, 3., &[1], []).contains(&3));
}

#[test]
fn retiring_a_large_window_releases_node_and_pixel_storage() {
    use crate::{Acknowledgement, Producer, Tables};
    let window = |end| {
        let mut items = vec![node_item(1, 1, 0., 0, (2..=end).collect())];
        items.extend((2..=end).map(|id| node_item(id, 1, 0., 0, vec![])));
        Tables { roots: vec![1], items, ..Tables::default() }
    };
    let mut producer = Producer::new(1, 1).unwrap();
    let mut grid = PixelGrid::default();
    producer.walked(window(1024)).unwrap().unwrap();
    grid.update(producer.snapshot(), true, 2., &[], []);
    let mut scaled = PixelGrid::default();
    assert_eq!(scaled.update(producer.snapshot(), false, 2., &[], []).len(), 1024);
    producer.acknowledge(&Acknowledgement::new(1, 1, 1)).unwrap();
    let change = producer.walked(window(64)).unwrap().unwrap();
    let scene = producer.snapshot();
    let removed = change.removals.iter().map(|r| r.key as u32);
    grid.update(scene, false, 2., &[1], removed.clone());
    assert_eq!(scaled.update(scene, false, 3., &[1], removed).len(), 64);
    assert_eq!(scene.tables(), window(64));
    assert_eq!(grid.origins.len(), 64);
    for capacity in [
        scene.items.dense.capacity(),
        scene.items.index.capacity(),
        scene.parents.capacity(),
        grid.origins.capacity(),
        grid.stack.capacity(),
        scaled.origins.capacity(),
        scaled.changed.capacity(),
    ] {
        assert!(capacity <= 2 * 64, "kept capacity {capacity} for 64 nodes");
    }
}

#[test]
fn delta_frames_match_the_absolute_edges_of_a_fresh_tree() {
    let mut s = Snapshot { roots: vec![1], ..Snapshot::default() };
    for id in 1..=96 {
        let mut item = node_item(
            id,
            1,
            ((id * 13) % 63) as f32 / 64.,
            0,
            if id == 96 { vec![] } else { vec![id + 1] },
        );
        item.node.x = -(id as f32) / 64.;
        item.node.width = 30.375;
        if id > 1 {
            s.parents.insert(id, id - 1);
        }
        s.put_item(item);
    }
    let mut g = PixelGrid::default();
    for scale in [2., 3., 1.5] {
        g.update(&s, true, scale, &[], []);
        for offset in [17., -4.125, 0.328125, 0.5] {
            for id in [65, 8, 23] {
                s.items.get_mut(&id).unwrap().node.y += offset;
            }
            g.update(&s, false, scale, &[65, 8, 23], []);
            let mut position = [0., 0.];
            let pixel = |x: f64| (x * scale + 0.5).floor();
            for id in 1..=96 {
                let n = &s.item(id).unwrap().node;
                let [x, y, w, h] =
                    g.frame(s.parent(id), [n.x, n.y, n.width, n.height].map(f64::from));
                position[0] += x;
                position[1] += y;
                let (l, t, _, _) = s.window_frame(id).unwrap();
                let expected = [l, t, l + n.width, t + n.height].map(|v| pixel(f64::from(v)));
                let edges = [position[0], position[1], position[0] + w, position[1] + h]
                    .map(|v| (v * scale).round());
                assert_eq!(edges, expected, "node {id}, scale {scale}");
            }
        }
    }
}
