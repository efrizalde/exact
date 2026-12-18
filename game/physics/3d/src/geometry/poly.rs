use super::*;

#[derive(Clone, Debug, PartialEq)]
pub struct ConvexHull3D {
    pub(super) vertices: Vec<V>,
    faces: Vec<Vec<u32>>,
    normals: Vec<V>,
    edges: Vec<[u32; 4]>,
    pub(super) lo: V,
    pub(super) hi: V,
    pub(super) inner_radius: f32,
}
impl Data for ConvexHull3D {
    fn shape() -> exact_game_data::Shape {
        super::shape_record::<Vec<Vec<u32>>>("exact.physics.convex_hull_3d", "faces")
    }
    fn encode(&self, w: &mut exact_game_data::Writer) {
        self.vertices.encode(w);
        self.faces.encode(w);
    }
    fn decode(r: &mut exact_game_data::Reader) -> Result<Self, exact_game_data::DecodeError> {
        let at = r.position();
        Self::seal(Vec::decode(r)?, Vec::decode(r)?).map_err(|_| {
            exact_game_data::DecodeError::Invalid {
                at,
                what: "invalid sealed topology",
            }
        })
    }
}
impl ConvexHull3D {
    /// Faces run counterclockwise as seen from outside. Indices determine feature order.
    pub fn seal(vertices: Vec<V>, faces: Vec<Vec<u32>>) -> Result<Self, StepError> {
        valid(vertices.len() >= 4 && faces.len() >= 4, "closed hull")?;
        for &v in &vertices {
            check_vec3(v)?;
        }
        let extent = bounds(&vertices, 0.);
        let eps = 1e-6 * (extent.max - extent.min).length().max(1.);
        let mut normals = Vec::new();
        let mut directed = Vec::new();
        for (i, f) in faces.iter().enumerate() {
            valid(
                f.len() >= 3 && f.iter().all(|&v| (v as usize) < vertices.len()),
                "hull indices",
            )?;
            let v = |k: usize| vertices[f[k % f.len()] as usize];
            let n = (v(1) - v(0)).cross(v(2) - v(0)).normalize_or_zero();
            valid(
                n != V::ZERO && vertices.iter().all(|p| n.dot(*p - v(0)) <= eps),
                "convex hull plane",
            )?;
            for j in 0..f.len() {
                valid(
                    n.dot(v(j) - v(0)).abs() <= eps
                        && (v(j + 1) - v(j)).cross(v(j + 2) - v(j + 1)).dot(n) > 0.,
                    "convex face winding",
                )?;
                let (a, b) = (f[j], f[(j + 1) % f.len()]);
                // The tuple matches mesh sealing's, so both share one sort.
                directed.push((a.min(b), a.max(b), a < b, i, 0usize));
            }
            normals.push(n);
        }
        sort(&mut directed);
        let mut edges = Vec::new();
        for e in directed.chunks(2) {
            valid(
                e.len() == 2 && e[0].0 == e[1].0 && e[0].1 == e[1].1 && e[0].2 != e[1].2,
                "hull edge incidence",
            )?;
            edges.push([e[0].0, e[0].1, e[0].3 as u32, e[1].3 as u32]);
        }
        let centre = vertices.iter().copied().fold(V::ZERO, |a, b| a + b) / vertices.len() as f32;
        let inner_radius = faces
            .iter()
            .zip(&normals)
            .map(|(f, n)| (vertices[f[0] as usize] - centre).dot(*n))
            .fold(f32::INFINITY, f32::min);
        Ok(Self {
            inner_radius,
            vertices,
            faces,
            normals,
            edges,
            lo: extent.min,
            hi: extent.max,
        })
    }
}
const FACES: [[u32; 4]; 6] = [
    [0, 4, 6, 2],
    [1, 3, 7, 5],
    [0, 1, 5, 4],
    [2, 6, 7, 3],
    [0, 2, 3, 1],
    [4, 5, 7, 6],
];
const EDGES: [[u32; 4]; 12] = [
    [0, 1, 2, 4],
    [2, 3, 3, 4],
    [4, 5, 2, 5],
    [6, 7, 3, 5],
    [0, 2, 0, 4],
    [1, 3, 1, 4],
    [4, 6, 0, 5],
    [5, 7, 1, 5],
    [0, 4, 0, 2],
    [1, 5, 1, 2],
    [2, 6, 0, 3],
    [3, 7, 1, 3],
];
impl Geometry {
    pub(super) fn face_count(&self) -> usize {
        match &self.kind {
            Kind::Box(_) => 6,
            Kind::Hull(h) => h.faces.len(),
            _ => 0,
        }
    }
    pub(super) fn face(&self, i: usize) -> &[u32] {
        match &self.kind {
            Kind::Box(_) => &FACES[i],
            Kind::Hull(h) => &h.faces[i],
            _ => unreachable!(),
        }
    }
    /// A support polygon can be split among several sealed facets when
    /// binary32 rounding lifts a corner. Compare each facet to the selected
    /// plane in local space so a chain of small bends cannot turn a corner.
    pub(super) fn facets(&self, face: usize) -> impl Iterator<Item = usize> + '_ {
        let hull = match &self.kind {
            Kind::Hull(h) => Some(h),
            _ => None,
        };
        std::iter::once(face).chain(hull.into_iter().flat_map(move |h| {
            let n = h.normals[face];
            let origin = h.vertices[h.faces[face][0] as usize];
            let eps = 1e-6 * (h.hi - h.lo).length();
            (0..h.faces.len()).filter(move |&i| {
                i != face
                    && (h.normals[i] - n).length_squared() <= 1e-12
                    && h.faces[i]
                        .iter()
                        .all(|&id| (h.vertices[id as usize] - origin).dot(n).abs() <= eps)
            })
        }))
    }
    pub(super) fn normal(&self, i: usize) -> V {
        match &self.kind {
            Kind::Box(_) => self.axes[i / 2] * if i.is_multiple_of(2) { -1. } else { 1. },
            Kind::Hull(h) => self.vector(h.normals[i]),
            _ => unreachable!(),
        }
    }
    pub(super) fn point(&self, i: u32) -> V {
        self.vertex(self.local_point(i))
    }
    /// A vertex in the shape's own frame, before its centre and axes.
    pub(super) fn local_point(&self, i: u32) -> V {
        match &self.kind {
            Kind::Box(h) => V::new(
                if i & 1 == 0 { -h.x } else { h.x },
                if i & 2 == 0 { -h.y } else { h.y },
                if i & 4 == 0 { -h.z } else { h.z },
            ),
            Kind::Hull(h) => h.vertices[i as usize],
            _ => unreachable!(),
        }
    }
    pub(super) fn support(&self, n: V) -> u32 {
        let dir = self.inverse_rotate(n);
        match &self.kind {
            Kind::Box(_) => {
                u32::from(dir.x > 0.) + 2 * u32::from(dir.y > 0.) + 4 * u32::from(dir.z > 0.)
            }
            Kind::Hull(h) => {
                h.vertices
                    .iter()
                    .enumerate()
                    .rev()
                    .max_by(|a, b| norm_zero(a.1.dot(dir)).total_cmp(&norm_zero(b.1.dot(dir))))
                    .unwrap()
                    .0 as u32
            }
            _ => unreachable!(),
        }
    }
    /// Half the largest extent of a box or hull's local bounds.
    fn extent(&self) -> f32 {
        let h = match &self.kind {
            Kind::Box(h) => *h,
            Kind::Hull(h) => (h.hi - h.lo) * 0.5,
            _ => unreachable!(),
        };
        h.x.max(h.y).max(h.z)
    }
    fn radius_on(&self, n: V, h: V) -> f32 {
        (n.dot(self.axes[0]).abs() * h.x + n.dot(self.axes[1]).abs() * h.y)
            + n.dot(self.axes[2]).abs() * h.z
    }
    pub(super) fn edges(&self) -> &[[u32; 4]] {
        match &self.kind {
            Kind::Box(_) => &EDGES,
            Kind::Hull(h) => &h.edges,
            _ => unreachable!(),
        }
    }
    pub(super) fn incident(&self, n: V) -> usize {
        if matches!(self.kind, Kind::Box(_)) {
            let dots = self.axes.map(|axis| axis.dot(n));
            if dots.iter().all(|d| d.is_finite()) {
                // Opposite faces have opposite projections. A tie selects the
                // first face in the same order as the general face walk.
                let mut axis = 0;
                for i in 1..3 {
                    if dots[i].abs() > dots[axis].abs() {
                        axis = i;
                    }
                }
                return 2 * axis + usize::from(dots[axis] < 0.);
            }
        }
        (0..self.face_count())
            .min_by(|&a, &b| {
                norm_zero(self.normal(a).dot(n)).total_cmp(&norm_zero(self.normal(b).dot(n)))
            })
            .unwrap()
    }
    fn admits(&self, e: [u32; 4], n: V) -> bool {
        let [_, _, a, b] = e;
        let (u, v) = (self.normal(a as usize), self.normal(b as usize));
        // The arc tests lose their scale when a face splits along a
        // diagonal. Only a direction close to the short arc can qualify.
        // Check the endpoint used for the gap against the actual support.
        if (u - v).length_squared() <= 1e-6 {
            return (n - u).length_squared() <= 4e-6
                && (self.point(self.support(n)) - self.point(e[0])).dot(n) <= 0.;
        }
        let axis = u.cross(v);
        axis.dot(u.cross(n)) >= -1e-6 && axis.dot(n.cross(v)) >= -1e-6 && (u + v).dot(n) >= 0.
    }
}

#[derive(Clone, Copy)]
enum Winner {
    Face(usize, usize),
    Edge(usize, usize),
}
/// Among overlapping axes, an edge axis must beat the best face axis by this fraction
/// of the two shapes' extents. Nearly parallel edges give an axis within rounding of
/// a face normal; letting it win turns a resting face contact into a single point. A
/// separating edge axis competes unhandicapped, so the sign of the best separation
/// is the sign of the true one.
const EDGE_PREFERENCE: f32 = 1e-3;
/// A box edge axis is normalised only when its unnormalised gap could still beat the
/// best axis: the squared test below rejects only axes it rules out by this
/// relative margin, far above its rounding, so the exact test sees every axis that
/// can win and the chosen axis is the same as testing them all.
const EDGE_SCREEN: f32 = 1e-4;
pub(super) fn sat(a: &Geometry, b: &Geometry, s: &mut GeoScratch) -> Patch {
    sat_preferring(a, b, s, EDGE_PREFERENCE, Some(EDGE_SCREEN))
}
/// Whether an edge axis of squared length `l` whose gap along the unnormalised axis
/// is `g`, with rounding at most `e`, certainly scores at most `c` once normalised.
#[cfg_attr(target_arch = "wasm32", inline(never))]
fn ruled_out(g: f32, e: f32, l: f32, c: f32, screen: f32) -> bool {
    let high = g + e;
    if c >= 0. {
        high <= 0. || high * high < c * c * l * (1. - screen)
    } else {
        high < 0. && high * high > c * c * l * (1. + screen)
    }
}
#[allow(clippy::needless_range_loop)]
fn sat_preferring(
    a: &Geometry,
    b: &Geometry,
    s: &mut GeoScratch,
    preference: f32,
    screen: Option<f32>,
) -> Patch {
    let tol = preference * (a.extent() + b.extent());
    // An edge axis's score: its separation, less the preference while it overlaps.
    #[cfg(not(test))]
    let separating = |gap: f32| gap > 0.;
    #[cfg(test)]
    let separating = |gap: f32| gap > 0. && !s.handicap_separating;
    let edge_score = |gap: f32| if separating(gap) { gap } else { gap - tol };
    // The separation an edge axis must exceed to score above `best`.
    let edge_bar = |best: f32| {
        if best >= 0. {
            best
        } else {
            (best + tol).min(0.)
        }
    };
    let mut n = V::X;
    let best = std::cell::Cell::new(f32::NEG_INFINITY);
    let mut winner = Winner::Face(0, 0);
    let mut select = |v: V, gap: f32, id: Winner| {
        if gap > best.get() {
            best.set(gap);
            n = v;
            winner = id;
        }
    };
    if let (Kind::Box(ha), Kind::Box(hb)) = (&a.kind, &b.kind) {
        let delta = b.centre - a.centre;
        let mut abs_c = [[0.0f32; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                abs_c[i][j] = a.axes[i].dot(b.axes[j]).abs();
            }
        }
        // Face axes of A and B: reuse `abs_c` and its transpose instead of
        // repeating nine axis dot products.
        for j in 0..3 {
            let v = a.axes[j];
            let d = delta.dot(v);
            let positive = d >= 0.;
            let rb = (abs_c[j][0] * hb.x + abs_c[j][1] * hb.y) + abs_c[j][2] * hb.z;
            select(
                if positive { v } else { -v },
                d.abs() - a.radius_on(v, *ha) - rb,
                Winner::Face(0, 2 * j + usize::from(positive)),
            );
        }
        for j in 0..3 {
            let v = b.axes[j];
            let d = delta.dot(v);
            let positive = d >= 0.;
            let ra = (abs_c[0][j] * ha.x + abs_c[1][j] * ha.y) + abs_c[2][j] * ha.z;
            select(
                if positive { v } else { -v },
                d.abs() - ra - b.radius_on(v, *hb),
                Winner::Face(1, 2 * j + usize::from(!positive)),
            );
        }
        let gap = |v| delta.dot(v).abs() - a.radius_on(v, *ha) - b.radius_on(v, *hb);
        for (i, &u) in a.axes.iter().enumerate() {
            for (j, &v) in b.axes.iter().enumerate() {
                let axis = u.cross(v);
                let l = axis.length_squared();
                if l <= 1e-12 {
                    continue;
                }
                // The gap is positively homogeneous in the axis.
                let terms = [
                    delta.dot(axis).abs(),
                    a.radius_on(axis, *ha),
                    b.radius_on(axis, *hb),
                ];
                let rounding = 1e-5 * (terms[0] + terms[1] + terms[2]);
                let gap_scaled = terms[0] - terms[1] - terms[2];
                let bar = edge_bar(best.get());
                if screen.is_some_and(|f| ruled_out(gap_scaled, rounding, l, bar, f)) {
                    continue;
                }
                let axis = axis / exact_game_math::sqrt(l);
                let axis = if axis.dot(delta) >= 0. { axis } else { -axis };
                select(axis, edge_score(gap(axis)), Winner::Edge(i * 4, j * 4));
            }
        }
        if let Winner::Edge(i, j) = winner {
            let edge = |g: &Geometry, start: usize, v: V| {
                (start..start + 4)
                    .rev()
                    .max_by(|&a, &b| {
                        let p = |i: usize| g.point(g.edges()[i][0]).dot(v);
                        norm_zero(p(a)).total_cmp(&norm_zero(p(b)))
                    })
                    .unwrap()
            };
            winner = Winner::Edge(edge(a, i, n), edge(b, j, -n));
        }
    } else {
        for (side, g, other, sign) in [(0, a, b, 1.), (1, b, a, -1.)] {
            for i in 0..g.face_count() {
                let v = g.normal(i);
                select(
                    v * sign,
                    (other.point(other.support(-v)) - g.point(g.face(i)[0])).dot(v),
                    Winner::Face(side, i),
                );
            }
        }
        for (i, &ae) in a.edges().iter().enumerate() {
            for (j, &be) in b.edges().iter().enumerate() {
                let dir =
                    |g: &Geometry, e: [u32; 4]| (g.point(e[1]) - g.point(e[0])).normalize_or_zero();
                let axis = dir(a, ae).cross(dir(b, be));
                if axis.length_squared() <= 1e-12 {
                    continue;
                }
                let axis = axis.normalize_or_zero();
                for v in [axis, -axis] {
                    if a.admits(ae, v) && b.admits(be, -v) {
                        select(
                            v,
                            edge_score((b.point(be[0]) - a.point(ae[0])).dot(v)),
                            Winner::Edge(i, j),
                        );
                    }
                }
            }
        }
    }
    match winner {
        Winner::Face(0, i) => clip::faces(a, i, b, n, s),
        Winner::Face(_, i) => clip::faces(b, i, a, -n, s).flip(),
        Winner::Edge(i, j) => {
            let segment =
                |g: &Geometry, i: usize| [g.point(g.edges()[i][0]), g.point(g.edges()[i][1])];
            let (p, q) = rounded::segments(segment(a, i), segment(b, j));
            Patch::single(n, p, q, [0x40000000 | i as u32, 0x40000000 | j as u32])
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/face_preference.rs"]
mod face_preference_tests;
#[cfg(test)]
#[path = "../../tests/unit/seam.rs"]
mod seam_tests;

impl Geometry {
    /// A finite facet used as the prescribed partner of another terrain.
    /// Both windings give clipping its incident polygon. Its three side
    /// planes bound the footprint, including in an edge-on encounter.
    pub(crate) fn source_material(
        m: exact_game_physics_sources::MaterialShape,
    ) -> Result<Self, StepError> {
        use exact_game_physics_sources::MaterialShape;
        match m {
            MaterialShape::Box(b) => {
                let mut c = exact_game_collide::Collider::new(exact_game_collide::Shape::Box {
                    half: (b.max - b.min) * 0.5,
                });
                c.offset = (b.min + b.max) * 0.5;
                Self::from_shape(c, None, None, MotionKind::STATIC)
            }
            MaterialShape::Facet(points) => {
                let v = points.map(vec3);
                let normal = super::mesh::unit_normal(points)?;
                let mut normals = vec![normal, -normal];
                let mut faces = vec![vec![0, 1, 2], vec![2, 1, 0]];
                let mut edges = Vec::new();
                for i in 0..3 {
                    let j = (i + 1) % 3;
                    normals.push((v[j] - v[i]).cross(normal).normalize_or_zero());
                    faces.push(vec![i as u32, j as u32]);
                    edges.push([i as u32, j as u32, 0, 1]);
                }
                let bb = bounds(&v, 0.);
                let h = ConvexHull3D {
                    vertices: v.to_vec(),
                    faces,
                    normals,
                    edges,
                    lo: bb.min,
                    hi: bb.max,
                    inner_radius: f32::INFINITY,
                };
                Ok(Self {
                    kind: Kind::Hull(Shared::new(h)),
                    axes: [V::X, V::Y, V::Z],
                    centre: V::ZERO,
                })
            }
            MaterialShape::Line(_) => Err(StepError::Invalid("planar terrain in spatial material")),
        }
    }
}
