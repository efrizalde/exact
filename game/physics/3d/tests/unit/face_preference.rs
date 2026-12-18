use super::*;

fn cube(centre: V, yaw: f32, roll: f32) -> Geometry {
    let q = Quat::from_axis_angle(V::Y, yaw) * Quat::from_axis_angle(V::X, roll);
    Geometry {
        kind: Kind::Box(V::splat(0.5)),
        centre,
        axes: [V::X, V::Y, V::Z].map(|v| q.rotate(v)),
    }
}
/// Brick-stacked cubes, nearly aligned, at the depths and turns a settled pile reaches.
fn resting_pairs() -> Vec<(Geometry, Geometry)> {
    let mut out = Vec::new();
    for i in 0..40 {
        let yaw = (i as f32 - 20.) * 2.5e-4;
        for k in 0..10 {
            let roll = (k as f32 - 5.) * 1e-4;
            let depth = 0.001 + 0.0005 * k as f32;
            let top = cube(V::new(0.52, 1. - depth, 0.01 * i as f32), yaw, roll);
            out.push((cube(V::ZERO, 0., 0.), top));
        }
    }
    out
}
fn counts(preference: f32) -> (usize, usize) {
    let mut s = GeoScratch::default();
    let pairs = resting_pairs();
    let full = pairs
        .iter()
        .filter(|(a, b)| sat_preferring(a, b, &mut s, preference, Some(EDGE_SCREEN)).count == 4)
        .count();
    (full, pairs.len())
}
#[test]
fn nearly_aligned_resting_cubes_give_four_point_patches() {
    let (full, all) = counts(EDGE_PREFERENCE);
    assert_eq!(full, all, "face contacts that lost points");
}
#[test]
fn seeded_strict_axis_choice_loses_resting_points() {
    let (full, all) = counts(0.);
    assert!(
        full < all,
        "a strict choice kept every point: {full} of {all}"
    );
}
#[test]
fn crossed_edges_still_give_an_edge_contact() {
    let mut s = GeoScratch::default();
    let turned = |axis: V, centre: V| Geometry {
        axes: [V::X, V::Y, V::Z].map(|v| Quat::from_axis_angle(axis, 0.785).rotate(v)),
        ..cube(centre, 0., 0.)
    };
    let a = turned(V::Z, V::ZERO);
    let b = turned(V::X, V::new(0.01, 1.4, 0.02));
    let points = (0..8).map(|i| a.local_point(i)).collect();
    let faces = FACES.iter().map(|f| f.to_vec()).collect();
    let hull = Geometry {
        kind: Kind::Hull(Shared::new(ConvexHull3D::seal(points, faces).unwrap())),
        ..a.clone()
    };
    for first in [&a, &hull] {
        let p = sat(first, &b, &mut s);
        assert!(is_edge(&p), "expected edge features");
        assert!((p.n.y - 1.).abs() < 1e-3);
    }
}
/// Turned box pairs from a fixed sequence, touching, crossed or apart, with unequal
/// extents.
fn turned_pairs() -> Vec<(Geometry, Geometry)> {
    let mut x = 0x2545_f491u32;
    let mut next = move || {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as f32 / u32::MAX as f32
    };
    let mut box_at = |centre: V| {
        let axis = V::new(next() - 0.5, next() - 0.5, next() - 0.5).normalize_or_zero();
        let q = Quat::from_axis_angle(axis, 6.3 * next());
        let half = V::new(0.2 + next(), 0.2 + next(), 0.2 + next());
        Geometry {
            kind: Kind::Box(half),
            centre,
            axes: [V::X, V::Y, V::Z].map(|v| q.rotate(v)),
        }
    };
    (0..4000)
        .map(|i| {
            let d = 0.5 + 2.5 * (i % 40) as f32 / 40.;
            let a = box_at(V::ZERO);
            (a, box_at(V::new(d * 0.6, d * 0.7, d * 0.4)))
        })
        .collect()
}
/// How many pairs give a patch whose bits differ from testing every edge axis, and
/// how many of all the pairs an edge axis won.
fn screened_differences(screen: f32) -> (usize, usize) {
    let mut s = GeoScratch::default();
    let bits = |p: &Patch| {
        let mut v = vec![
            p.n.x.to_bits(),
            p.n.y.to_bits(),
            p.n.z.to_bits(),
            p.count as u32,
        ];
        for w in &p.points[..p.count] {
            v.extend(
                [w.a, w.b]
                    .iter()
                    .flat_map(|q| [q.x, q.y, q.z])
                    .map(f32::to_bits),
            );
            v.extend(w.feature);
        }
        v
    };
    let mut differ = 0;
    let mut edges = 0;
    for (a, b) in turned_pairs() {
        let all = sat_preferring(&a, &b, &mut s, EDGE_PREFERENCE, None);
        let screened = sat_preferring(&a, &b, &mut s, EDGE_PREFERENCE, Some(screen));
        differ += usize::from(bits(&all) != bits(&screened));
        edges += usize::from(all.count == 1 && all.points[0].feature[0] & 0x40000000 != 0);
    }
    (differ, edges)
}
#[test]
fn screening_edge_axes_chooses_as_testing_all_of_them() {
    let (differ, edges) = screened_differences(EDGE_SCREEN);
    assert!(edges > 200, "{edges} edge contacts");
    assert_eq!(differ, 0);
}
#[test]
fn seeded_overeager_screen_changes_patches() {
    assert!(screened_differences(-0.5).0 > 0);
}
/// Unit cubes, the second turned and placed so every face axis overlaps by about
/// 4e-4 while an edge axis separates them by about 4e-4: within the preference.
fn nearly_separated() -> (Geometry, Geometry, Quat, V) {
    let q = Quat::from_axis_angle(
        V::new(0.66595, -0.030914, -0.065795).normalize_or_zero(),
        0.340849,
    );
    let centre = V::new(0.048503, 1.154659, -0.365164);
    let b = Geometry {
        axes: [V::X, V::Y, V::Z].map(|v| q.rotate(v)),
        ..cube(centre, 0., 0.)
    };
    (cube(V::ZERO, 0., 0.), b, q, centre)
}
#[test]
fn face_preference_never_turns_a_separating_edge_axis_into_contact() {
    let (a, b, _, _) = nearly_separated();
    let mut s = GeoScratch::default();
    let faces = [a.axes, b.axes].concat().into_iter().map(|v| {
        (b.centre - a.centre).dot(v).abs()
            - a.radius_on(v, V::splat(0.5))
            - b.radius_on(v, V::splat(0.5))
    });
    let deepest = faces.fold(f32::NEG_INFINITY, f32::max);
    assert!((-6e-4..-2e-4).contains(&deepest), "face gap {deepest}");
    for (name, screen) in [("screened", Some(EDGE_SCREEN)), ("every axis", None)] {
        let p = sat_preferring(&a, &b, &mut s, EDGE_PREFERENCE, screen);
        let gap = p.nearest().map_or(f32::INFINITY, |p| p.0);
        assert!(gap > 2e-4, "{name}: separated boxes report a gap of {gap}");
        assert!(is_edge(&p), "{name}: the separating edge axis is chosen");
    }
}
fn is_edge(p: &Patch) -> bool {
    p.count == 1 && p.points[0].feature.iter().all(|f| f & 0x40000000 != 0)
}
#[test]
fn seeded_preference_on_a_separating_axis_chooses_a_face() {
    let (a, b, _, _) = nearly_separated();
    let mut s = GeoScratch {
        handicap_separating: true,
        ..Default::default()
    };
    let p = sat_preferring(&a, &b, &mut s, EDGE_PREFERENCE, None);
    assert!(!is_edge(&p), "the seed chooses a face axis");
    // Clipping on that face still measures the witnesses apart, so even the seed
    // reports no contact for this pair.
    assert!(p.nearest().map_or(f32::INFINITY, |p| p.0) > 0.);
}
/// The nearly separated cubes as a static body and a dynamic one, without gravity:
/// whether their pair touches after a step, with the dynamic one swept or not.
fn touches_after_a_step(swept: bool) -> bool {
    use crate::fallback_tests::common::{self as c, Pose, Transform};
    let (_, _, q, centre) = nearly_separated();
    let mut sim = c::scene();
    let (low, high) = sim.edit(|w| {
        c::no_gravity(w);
        let low = c::body(w, 0., 0., 0, c::block(0.5, 0.5));
        let high = c::body(w, 0., 0., 2, c::block(0.5, 0.5));
        let pose = Pose {
            translation: centre,
            rotation: q,
            ..Pose::IDENTITY
        };
        w.insert(high, Transform(pose));
        let mut rigid = *w.require::<RigidBody3D>(high);
        rigid.ccd_mode = u8::from(swept);
        c::set(w, high, rigid);
        (low, high)
    });
    sim.step(1);
    let pair = Pair::new(EntityKey::from_entity(low), EntityKey::from_entity(high)).unwrap();
    let touching = sim.world().resource::<TouchingSet>().0.get(&pair).is_some();
    touching
}
#[test]
fn nearly_separated_bodies_do_not_touch_discrete_or_swept() {
    assert!(!touches_after_a_step(false), "discrete");
    assert!(!touches_after_a_step(true), "swept");
}

/// The diagonal joining vertices 0 and 5 is above the floor, but the
/// corner on one side of it is below. Only the corner can support the cube.
#[test]
fn a_flat_diagonal_cannot_separate_a_tilted_hull_from_the_floor() {
    let floor = Geometry {
        kind: Kind::Box(V::new(4., 0.5, 4.)),
        ..cube(-V::Y * 0.5, 0., 0.)
    };
    let unit = cube(V::ZERO, 0., 0.);
    let points = (0..8).map(|i| unit.point(i) * 2.).collect();
    let mut faces: Vec<_> = FACES.iter().map(|f| f.to_vec()).collect();
    faces[2] = vec![0, 1, 5];
    faces.push(vec![0, 5, 4]);
    let q = Quat::from_axis_angle((V::X + V::Z).normalize_or_zero(), 0.0007);
    let hull = Geometry {
        kind: Kind::Hull(Shared::new(ConvexHull3D::seal(points, faces).unwrap())),
        centre: V::Y * 1.0005,
        axes: [V::X, V::Y, V::Z].map(|v| q.rotate(v)),
    };
    for (a, b) in [(&floor, &hull), (&hull, &floor)] {
        let p = sat(a, b, &mut GeoScratch::default());
        let gap = p.nearest().unwrap().0;
        assert!(gap < -0.0004, "gap {gap}");
    }
}

#[test]
fn split_faces_keep_the_four_outer_corners_in_both_orders() {
    fn split_cube(y: f32, face: usize, offset: usize) -> Geometry {
        let unit = cube(V::ZERO, 0., 0.);
        let points = (0..8).map(|i| unit.point(i)).collect();
        let mut faces: Vec<_> = FACES.iter().map(|f| f.to_vec()).collect();
        let mut corners = FACES[face];
        corners.rotate_left(offset);
        let [a, b, c, d] = corners;
        faces[face] = vec![a, b, c];
        faces.push(vec![a, c, d]);
        Geometry {
            kind: Kind::Hull(Shared::new(ConvexHull3D::seal(points, faces).unwrap())),
            ..cube(V::Y * y, 0., 0.)
        }
    }
    let top = split_cube(1., 2, 0);
    let floor = cube(V::ZERO, 0., 0.);
    let crossed = split_cube(0., 3, 1);
    for base in [&floor, &crossed] {
        for (a, b) in [(base, &top), (&top, base)] {
            let p = sat(a, b, &mut GeoScratch::default());
            assert_eq!(p.count, 4);
            for x in [-0.5, 0.5] {
                for z in [-0.5, 0.5] {
                    let corner = V::new(x, 0.5, z);
                    assert!(
                        p.points.iter().any(|w| w.a == corner && w.b == corner),
                        "missing {corner:?}"
                    );
                }
            }
        }
    }
}
