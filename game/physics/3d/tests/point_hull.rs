#[path = "../../hulls/src/hulls.rs"]
#[allow(dead_code)]
mod added_hulls;
use added_hulls::AddedHulls;

mod common;
use common::*;
use exact_game_data::{decode, encode};
use exact_game_math::{atan2, sqrt, Quat};

fn cube() -> Vec<Vec3> {
    (0..8)
        .map(|i| {
            let side = |bit: u32| if i & bit == 0 { -1. } else { 1. };
            Vec3::new(side(1), side(2), side(4))
        })
        .collect()
}

#[test]
fn point_hull_bytes_follow_geometry_under_permutation() {
    let mut cloud = cube();
    cloud.extend([
        Vec3::ZERO,
        Vec3::X,
        Vec3::new(1., 1., 0.),
        cloud[5],
        -Vec3::ZERO,
    ]);
    let pinned = encode(&ConvexHull3D::from_points(cloud.clone()).unwrap());
    let shape = decode::<ConvexHull3D>(&pinned).unwrap();
    assert_eq!(encode(&shape), pinned);
    for _ in 0..cloud.len() {
        cloud.rotate_left(1);
        assert_eq!(
            encode(&ConvexHull3D::from_points(cloud.clone()).unwrap()),
            pinned
        );
        cloud.reverse();
        assert_eq!(
            encode(&ConvexHull3D::from_points(cloud.clone()).unwrap()),
            pinned
        );
        cloud.reverse();
    }
    assert_eq!(encode(&ConvexHull3D::from_points(cube()).unwrap()), pinned);
    let moved = cloud
        .iter_mut()
        .find(|p| **p == Vec3::new(-1., -1., -1.))
        .unwrap();
    moved.x = -2.;
    assert_ne!(encode(&ConvexHull3D::from_points(cloud).unwrap()), pinned);
}

#[test]
fn point_hull_refusals_name_the_unsatisfied_bound() {
    assert_eq!(
        ConvexHull3D::from_points(vec![Vec3::ZERO; 4]),
        Err(StepError::Invalid(
            "too few distinct hull points. Supply four distinct points spanning a volume"
        ))
    );
    let plane = [Vec3::ZERO, Vec3::X, Vec3::Z, Vec3::X + Vec3::Z];
    assert_eq!(
        ConvexHull3D::from_points(plane.into()),
        Err(StepError::Invalid(
            "degenerate point hull. Supply a resolved three-dimensional volume"
        ))
    );
    let cloud: Vec<_> = (0..40)
        .map(|i| {
            let x = (i as f32 - 20.) / 20.;
            Vec3::new(x, x * x, x * x * x)
        })
        .collect();
    assert!(matches!(
        ConvexHull3D::from_points(cloud),
        Err(StepError::Capacity {
            field: "point hull faces",
            limit: 64,
            ..
        })
    ));
    assert!(matches!(
        ConvexHull3D::from_points(vec![Vec3::ZERO; 65]),
        Err(StepError::Capacity {
            field: "point hull points",
            limit: 64,
            required: 65
        })
    ));
}

#[test]
fn an_authored_point_hull_uses_the_existing_density_and_contact_path() {
    let mut game = scene();
    let root = game.edit(|w| {
        floor(w);
        let hull = ConvexHull3D::from_points(cube()).unwrap();
        w.insert_resource(Shapes3D::seal(vec![hull], vec![]).unwrap());
        let mut def = BodyDef::new(
            Motion::Dynamic,
            Pose {
                translation: Vec3::new(0., 1.05, 0.),
                ..Pose::IDENTITY
            },
        );
        def.mass = BodyMass::Density(2.);
        let root = spawn_body(w, def, &[BodyShape::new(ShapeSource::convex(0))]).unwrap();
        let mass = w.require::<MassProps3D>(root);
        assert_eq!(mass.inv_mass, 1. / 16.);
        assert!(mass.inv_inertia[..3]
            .iter()
            .all(|&x| (x - 3. / 32.).abs() < 1e-6));
        root
    });
    game.step(120);
    assert_eq!(
        game.world().get::<Velocity3D>(root).unwrap().flags,
        FLAG_ASLEEP
    );
    let save = game.save();
    let mut load = Sim::load::<Scene>(&save).unwrap();
    for _ in 0..120 {
        game.step(1);
        load.step(1);
        assert_eq!(game.save(), load.save());
    }
}

/// The right half of the base is one binary32 epsilon higher. The cloud
/// seals with four bottom triangles. No single triangle supports the full base.
#[test]
fn a_split_base_settles_on_the_floor_in_either_order() {
    let ring = [
        (-2., 0.),
        (-1., -2.),
        (1., -2.),
        (2., 0.),
        (1., 2.),
        (-1., 2.),
    ];
    let mut points = Vec::new();
    for y in [-1., 1.] {
        for (x, z) in ring {
            let lift = if x > 0. && y < 0. { f32::EPSILON } else { 0. };
            points.push(Vec3::new(x, y + lift, z));
        }
    }
    check_rest(points, Quat::IDENTITY, 11);
}

/// Rounding the golden ratio and its reciprocal splits each pentagon into
/// three triangles. A diagonal between two triangles must not separate the
/// body from the floor on an axis outside its adjacent normals.
#[test]
fn a_dodecahedron_settles_on_the_floor_in_either_order() {
    let phi = (1. + sqrt(5.)) * 0.5;
    let inv = phi.recip();
    let mut points = cube();
    for x in [-inv, inv] {
        for y in [-phi, phi] {
            points.extend([
                Vec3::new(0., x, y),
                Vec3::new(x, y, 0.),
                Vec3::new(y, 0., x),
            ]);
        }
    }
    let turn = Quat::from_axis_angle(Vec3::X, -atan2(1., phi));
    check_rest(points, turn, 36);
}

fn check_rest(points: Vec<Vec3>, rotation: Quat, faces: usize) {
    let hull = ConvexHull3D::from_points(points.clone()).unwrap();
    assert_eq!(sealed(&hull).1.len(), faces);
    let height = points
        .iter()
        .map(|&v| -rotation.rotate(v).y)
        .fold(0., f32::max);
    for floor_first in [true, false] {
        let mut game = scene();
        let root = game.edit(|w| {
            if floor_first {
                floor(w);
            }
            w.insert_resource(Shapes3D::seal(vec![hull.clone()], vec![]).unwrap());
            let def = BodyDef::new(
                Motion::Dynamic,
                Pose {
                    translation: Vec3::Y * height,
                    rotation,
                    ..Pose::IDENTITY
                },
            );
            let e = spawn_body(w, def, &[BodyShape::new(ShapeSource::convex(0))]).unwrap();
            if !floor_first {
                floor(w);
            }
            e
        });
        for tick in 1..=90 {
            game.step(1);
            let pose = game.world().get::<Transform>(root).unwrap().0;
            for &v in &points {
                let y = pose.translation.y + pose.rotation.rotate(v).y;
                assert!(
                    y >= -0.008,
                    "floor first {floor_first} tick {tick} vertex y {y}"
                );
            }
        }
        assert_eq!(
            game.world().get::<Velocity3D>(root).unwrap().flags,
            FLAG_ASLEEP
        );
    }
}

type P = [f64; 3];

fn wide(v: Vec3) -> P {
    [v.x, v.y, v.z].map(f64::from)
}
fn sub(a: P, b: P) -> P {
    std::array::from_fn(|i| a[i] - b[i])
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The sealed vertices and faces, read from the hull's saved bytes.
fn sealed(hull: &ConvexHull3D) -> (Vec<Vec3>, Vec<Vec<u32>>) {
    use exact_game_data::{Data, Reader};
    let bytes = encode(hull);
    let mut r = Reader::new(&bytes);
    let vertices = Vec::<Vec3>::decode(&mut r).unwrap();
    let faces = Vec::<Vec<u32>>::decode(&mut r).unwrap();
    (vertices, faces)
}

/// The stated tolerance: 2^-30 of the cloud's extent, in binary64 over the
/// sealed binary32 vertices. Every face's vertices lie within it of the
/// face's own plane (its Newell normal through its centroid), no sealed
/// vertex lies farther than it in front of any face, each face turns one
/// way, every input point is inside the hull to within it, and the volume is
/// positive. Returns the first violation.
fn hull_defect(cloud: &[Vec3], hull: &ConvexHull3D) -> Option<String> {
    let (vertices, faces) = sealed(hull);
    let points: Vec<P> = vertices.iter().copied().map(wide).collect();
    let all: Vec<P> = cloud.iter().copied().map(wide).collect();
    let extent = (0..3)
        .map(|i| {
            let (lo, hi) = all.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                (lo.min(p[i]), hi.max(p[i]))
            });
            hi - lo
        })
        .fold(0., f64::max);
    let tol = extent * 2f64.powi(-30);
    let mut volume = 0.;
    for (k, face) in faces.iter().enumerate() {
        let ring: Vec<P> = face.iter().map(|&i| points[i as usize]).collect();
        let n = ring.len() as f64;
        let c = ring
            .iter()
            .fold([0.; 3], |s, p| std::array::from_fn(|i| s[i] + p[i] / n));
        let mut normal = [0.; 3];
        for i in 0..ring.len() {
            let w = cross(sub(ring[i], c), sub(ring[(i + 1) % ring.len()], c));
            normal = std::array::from_fn(|j| normal[j] + w[j]);
        }
        let length = dot(normal, normal).sqrt();
        if length == 0. {
            return Some(format!("face {k} has no area"));
        }
        let normal = normal.map(|x| x / length);
        for p in &ring {
            let off = dot(normal, sub(*p, c)).abs();
            if off > tol {
                return Some(format!("face {k} is not planar: {off:e} over {tol:e}"));
            }
        }
        for (i, p) in points.iter().chain(&all).enumerate() {
            let out = dot(normal, sub(*p, c));
            if out > tol {
                return Some(format!("point {i} is {out:e} in front of face {k}"));
            }
        }
        for i in 0..ring.len() {
            let [a, b, d] = [0, 1, 2].map(|j| ring[(i + j) % ring.len()]);
            if dot(cross(sub(b, a), sub(d, b)), normal) <= 0. {
                return Some(format!("face {k} turns back at its vertex {}", i + 1));
            }
        }
        for i in 1..ring.len() - 1 {
            volume += dot(ring[0], cross(ring[i], ring[i + 1])) / 6.;
        }
    }
    (volume <= 0.).then(|| format!("volume {volume:e}"))
}

struct Lcg(u64);
impl Lcg {
    fn unit(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64 * 2. - 1.
    }
}

/// Clouds of five kinds, each with perturbations from 2^-50 to 2^-10 of
/// its extent: a cube with interior points, a plane of points and an apex,
/// near-coincident pairs, slivers, and points on a sphere.
fn clouds() -> Vec<(String, Vec<Vec3>)> {
    let mut rng = Lcg(0x5eed);
    let mut out = Vec::new();
    for k in [50, 40, 30, 24, 20, 16, 10] {
        let s = 2f64.powi(-k);
        for case in 0..4 {
            let mut jitter = |p: [f64; 3], scale: f64| {
                let q: [f64; 3] = std::array::from_fn(|i| p[i] + scale * s * rng.unit());
                Vec3::new(q[0] as f32, q[1] as f32, q[2] as f32)
            };
            let scale = [1., 3., 0.25, 1000.][case];
            let mut cube = Vec::new();
            for i in 0..8 {
                let b = |bit: u32| if i & bit == 0 { -scale } else { scale };
                cube.push(jitter([b(1), b(2), b(4)], 2. * scale));
            }
            for i in 0..4 {
                cube.push(jitter([0.1 * f64::from(i) * scale, 0., 0.], 0.));
            }
            out.push((format!("cube 2^-{k} x{scale}"), cube));
            let mut plane: Vec<_> = (0..12)
                .map(|i| {
                    let (x, z) = ((i % 4) as f64, (i / 4) as f64);
                    jitter([x * scale, 0., z * scale], scale)
                })
                .collect();
            plane.push(jitter([1.5 * scale, scale, 1.5 * scale], 0.));
            out.push((format!("plane 2^-{k} x{scale}"), plane));
            let mut pairs = Vec::new();
            for corner in [
                [0., 0., 0.],
                [1., 0., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [1., 1., 1.],
            ] {
                let p = corner.map(|x| x * scale);
                pairs.push(jitter(p, 0.));
                pairs.push(jitter(p, scale));
            }
            out.push((format!("pairs 2^-{k} x{scale}"), pairs));
            let sliver = vec![
                jitter([0., 0., 0.], 0.),
                jitter([scale, 0., 0.], 0.),
                jitter([0., 0., scale], 0.),
                jitter([0.3 * scale, s * scale, 0.3 * scale], 0.),
                jitter([0.5 * scale, 0., 0.5 * scale], scale),
            ];
            out.push((format!("sliver 2^-{k} x{scale}"), sliver));
            let sphere: Vec<_> = (0..16)
                .map(|i| {
                    let t = f64::from(i) * 2.399_963;
                    let y = 1. - 2. * (f64::from(i) + 0.5) / 16.;
                    let r = (1. - y * y).sqrt();
                    jitter([r * t.cos() * scale, y * scale, r * t.sin() * scale], scale)
                })
                .collect();
            out.push((format!("sphere 2^-{k} x{scale}"), sphere));
        }
    }
    out
}

fn orders(cloud: &[Vec3]) -> Vec<Vec<Vec3>> {
    let mut reversed = cloud.to_vec();
    reversed.reverse();
    let mut rotated = cloud.to_vec();
    rotated.rotate_left(3 % cloud.len());
    let mut shuffled = cloud.to_vec();
    let mut rng = Lcg(cloud.len() as u64);
    for i in (1..shuffled.len()).rev() {
        let j = ((rng.unit() + 1.) * 0.5 * (i + 1) as f64) as usize;
        shuffled.swap(i, j.min(i));
    }
    vec![reversed, rotated, shuffled]
}

#[test]
fn generated_clouds_seal_planar_convex_hulls_in_every_order_or_refuse_by_name() {
    let (mut accepted, mut refused) = (0, 0);
    let mut defects = Vec::new();
    let clouds = clouds();
    for (name, cloud) in &clouds {
        match ConvexHull3D::from_points(cloud.clone()) {
            Ok(hull) => {
                accepted += 1;
                if let Some(defect) = hull_defect(cloud, &hull) {
                    defects.push(format!("{name}: {defect}"));
                }
                for order in orders(cloud) {
                    if ConvexHull3D::from_points(order).map(|h| encode(&h)) != Ok(encode(&hull)) {
                        defects.push(format!("{name}: another order seals other bytes"));
                    }
                }
            }
            Err(StepError::Invalid(
                "degenerate point hull. Supply a resolved three-dimensional volume"
                | "too few distinct hull points. Supply four distinct points spanning a volume",
            ))
            | Err(StepError::Capacity { .. }) => {
                refused += 1;
                for order in orders(cloud) {
                    if ConvexHull3D::from_points(order).is_ok() {
                        defects.push(format!("{name}: another order is accepted"));
                    }
                }
            }
            Err(other) => defects.push(format!("{name}: unnamed refusal {other:?}")),
        }
    }
    println!(
        "{} clouds: {accepted} sealed, {refused} refused by name",
        clouds.len()
    );
    assert!(defects.is_empty(), "{defects:#?}");
    // A generator whose clouds are refused checks nothing. The refusals are
    // planes, near-coincident pairs and slivers flatter than 2^-24.
    assert!(accepted * 4 >= clouds.len() * 3, "only {accepted} sealed");
}

/// The A2 cloud: the unit cube with one bottom corner raised 2^-42. Its
/// bottom is one face, planar to well within the tolerance, and the seed, a
/// corner raised past what the tolerance admits but within what `seal`
/// accepts, is refused by the same check.
#[test]
fn a_raised_corner_is_planar_within_the_tolerance_and_the_seed_is_refused() {
    let cube = |raise: f32| -> Vec<Vec3> {
        (0..8)
            .map(|i| {
                let b = |bit: u32| if i & bit == 0 { 0. } else { 1. };
                let z = if i == 3 { raise } else { b(4) };
                Vec3::new(b(1), b(2), z)
            })
            .collect()
    };
    let raised = cube(2f32.powi(-42));
    let hull = ConvexHull3D::from_points(raised.clone()).unwrap();
    assert_eq!(hull_defect(&raised, &hull), None);
    let faces = sealed(&hull).1;
    println!("raised 2^-42: {} faces", faces.len());
    let seeded = cube(1.5e-6);
    let sealed_by_hand = ConvexHull3D::seal(
        seeded.clone(),
        vec![
            vec![0, 2, 3, 1],
            vec![4, 5, 7, 6],
            vec![0, 1, 5, 4],
            vec![2, 6, 7, 3],
            vec![0, 4, 6, 2],
            vec![1, 3, 7, 5],
        ],
    )
    .unwrap();
    let refused = hull_defect(&seeded, &sealed_by_hand).expect("the seed is refused");
    assert!(refused.contains("not planar"), "{refused}");
    println!("seed refused: {refused}");
}

#[test]
fn an_invalid_recipe_names_a_repair() {
    for (cloud, repair) in [
        (vec![Vec3::ZERO; 4], "four distinct"),
        (
            vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::X + Vec3::Y],
            "volume",
        ),
        (
            vec![Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::splat(f32::NAN)],
            "finite",
        ),
    ] {
        let error = ConvexHull3D::from_points(cloud).unwrap_err();
        assert!(
            matches!(error, StepError::Invalid(s) if s.contains(". ") && s.contains(repair)),
            "{error:?}"
        );
    }
}
