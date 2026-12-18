use super::*;
use exact_game_collide::{Collider, Shape};
use exact_game_core::Data;
use exact_game_data::Shared;
use exact_game_spatial::Aabb;
mod clip;
mod mass;
mod mesh;
mod poly;
pub(crate) mod query_shapes;
mod rounded;
pub use mesh::TriMesh3D;
pub use poly::ConvexHull3D;

fn shape_record<T: Data>(name: &'static str, topology: &'static str) -> exact_game_data::Shape {
    use exact_game_data::{fnv1a, Field, Record, Shape};
    Shape::Record(Record {
        id: fnv1a(name.as_bytes()),
        name,
        fields: vec![
            Field {
                tag: 0,
                name: "vertices",
                shape: Vec::<V>::shape(),
                default: None,
            },
            Field {
                tag: 1,
                name: topology,
                shape: T::shape(),
                default: None,
            },
        ],
        retired: exact_game_data::Retired::default(),
    })
}
#[derive(Clone, Debug, PartialEq, Data)]
#[data(name = "exact.physics.shapes_3d")]
pub struct Shapes3D {
    hulls: Shared<Vec<Shared<ConvexHull3D>>>,
    meshes: Shared<Vec<Shared<TriMesh3D>>>,
}
impl Shapes3D {
    pub fn seal(hulls: Vec<ConvexHull3D>, meshes: Vec<TriMesh3D>) -> Result<Self, StepError> {
        Ok(Self {
            hulls: Shared::new(hulls.into_iter().map(Shared::new).collect()),
            meshes: Shared::new(meshes.into_iter().map(Shared::new).collect()),
        })
    }
}
#[derive(Clone)]
enum Kind {
    Empty,
    Round { radius: f32, half: f32 },
    Box(V),
    Hull(Shared<ConvexHull3D>),
    Mesh(Shared<TriMesh3D>),
}
#[derive(Clone)]
pub(crate) struct Geometry {
    kind: Kind,
    centre: V,
    axes: [V; 3],
}
impl Geometry {
    #[cfg(physics_profile)]
    pub(crate) fn profile_shape(&self) -> usize {
        match self.kind {
            Kind::Box(_) => 0,
            Kind::Round { half: 0., .. } => 1,
            Kind::Round { .. } => 2,
            Kind::Hull(_) => 3,
            Kind::Mesh(_) => 4,
            Kind::Empty => unreachable!("an empty shape has no parts"),
        }
    }

    pub fn read(
        c: Option<Collider>,
        w: &World,
        e: Entity,
        owner: Entity,
    ) -> Result<Self, StepError> {
        let axes = [V::X, V::Y, V::Z];
        let Some(c) = c else {
            return Ok(Self {
                kind: Kind::Empty,
                centre: V::ZERO,
                axes,
            });
        };
        let reference = w.get::<ShapeRef>(e).map(|row| *row);
        let table = reference.map(|_| w.resource::<Shapes3D>());
        let motion = if reference.is_some_and(|r| r.table_kind == 2) {
            w.require::<RigidBody3D>(owner).motion_kind
        } else {
            MotionKind::STATIC
        };
        Self::from_shape(c, reference, table.as_deref(), motion)
    }

    pub(super) fn from_shape(
        c: Collider,
        reference: Option<ShapeRef>,
        table: Option<&Shapes3D>,
        motion: u8,
    ) -> Result<Self, StepError> {
        let kind = if let Some(r) = reference {
            let table = table.ok_or(StepError::Invalid("shape reference"))?;
            match r.table_kind {
                1 => table.hulls.get(r.ordinal as usize).cloned().map(Kind::Hull),
                2 => {
                    valid(motion == MotionKind::STATIC, "static terrain body")?;
                    table
                        .meshes
                        .get(r.ordinal as usize)
                        .cloned()
                        .map(Kind::Mesh)
                }
                _ => None,
            }
            .ok_or(StepError::Invalid("shape reference"))?
        } else {
            match c.shape {
                Shape::Box { half } => {
                    check_vec3(half)?;
                    valid(half.x.min(half.y).min(half.z) > 0., "box extents")?;
                    Kind::Box(half)
                }
                shape => {
                    let (radius, half) = match shape {
                        Shape::Sphere { radius } => (radius, 0.),
                        Shape::Capsule {
                            radius,
                            half_height,
                        } => (radius, half_height),
                        _ => unreachable!(),
                    };
                    valid(
                        check_finite(radius)? > 0. && check_finite(half)? >= 0.,
                        "rounded primitive",
                    )?;
                    Kind::Round { radius, half }
                }
            }
        };
        Ok(Self {
            kind,
            centre: check_vec3(c.offset)?,
            axes: [V::X, V::Y, V::Z],
        })
    }
    /// Bound the authored core before baking a child pose into rounded vertices.
    pub fn child_reach(&self, local: Pose, centre: V) -> (f32, f32) {
        let pivot = wide::rotate_unit(
            local.rotation.inverse(),
            wide::Point::from(centre) - wide::Point::from(local.translation),
        ) - self.centre.into();
        let reach = |p: V| (wide::Point::from(p) - pivot).length();
        let (core, radius) = match &self.kind {
            Kind::Empty => return (0., 0.),
            Kind::Box(h) => (
                (wide::Point(pivot.0.map(f64::abs)) + (*h).into()).length(),
                0.,
            ),
            Kind::Round { half, radius } => {
                (reach(V::Y * *half).max(reach(-V::Y * *half)), *radius)
            }
            Kind::Hull(h) => (h.vertices.iter().copied().map(reach).fold(0., f64::max), 0.),
            Kind::Mesh(m) => (m.vertices.iter().copied().map(reach).fold(0., f64::max), 0.),
        };
        (
            -wide::lower(-core),
            -wide::lower(-(core + f64::from(radius))),
        )
    }
    pub fn attach(&mut self, local: Pose) {
        let turn = orthonormal(local.rotation);
        self.centre = turn.rotate(self.centre * local.scale) + local.translation;
        self.axes = self.axes.map(|axis| turn.rotate(axis));
    }
    #[inline]
    fn vector(&self, v: V) -> V {
        self.axes[0] * v.x + self.axes[1] * v.y + self.axes[2] * v.z
    }
    #[inline]
    fn inverse_rotate(&self, v: V) -> V {
        vec3(self.axes.map(|axis| axis.dot(v)))
    }
    #[inline]
    fn vertex(&self, v: V) -> V {
        self.centre + self.vector(v)
    }
    #[inline]
    pub fn place(&self, b: &Body, out: &mut Self) {
        out.centre = b.origin() + b.rot.rotate(self.centre);
        out.axes = self.axes.map(|axis| b.rot.rotate(axis));
    }
    pub fn solid_radius(&self) -> f32 {
        self.sweep_slop(f32::INFINITY)
    }
    pub fn sweep_slop(&self, slop: f32) -> f32 {
        slop.min(match &self.kind {
            Kind::Round { radius, .. } => *radius,
            Kind::Box(h) => h.x.min(h.y).min(h.z),
            Kind::Hull(h) => h.inner_radius,
            Kind::Mesh(_) | Kind::Empty => slop,
        })
    }
    pub fn placed(&self, b: &Body) -> Self {
        let mut out = self.clone();
        self.place(b, &mut out);
        out
    }
    pub fn len(&self) -> usize {
        match &self.kind {
            Kind::Empty => 0,
            Kind::Mesh(m) => m.clusters.len(),
            _ => 1,
        }
    }
    pub fn part(&self, i: usize) -> Part<'_> {
        Part(self, i)
    }
    pub fn cluster_intersects(&self, i: usize, other: Aabb, slop: f32) -> bool {
        let Kind::Mesh(mesh) = &self.kind else {
            return true;
        };
        mesh.intersects(self, i, other, slop)
    }
    pub fn bounds(&self, margin: f32) -> Aabb {
        let (lo, hi) = match &self.kind {
            Kind::Empty => (V::ZERO, V::ZERO),
            Kind::Round { radius, half } => {
                let half = self.axes[1] * *half;
                let d = maxv(half, -half) + V::splat(*radius);
                return bounds(&[self.centre - d, self.centre + d], margin);
            }
            Kind::Box(h) => (-*h, *h),
            Kind::Hull(h) => (h.lo, h.hi),
            Kind::Mesh(m) => (m.lo, m.hi),
        };
        let mid = self.vertex((lo + hi) * 0.5);
        let h = (hi - lo) * 0.5;
        let [x, y, z] = self.axes.map(|v| maxv(v, -v));
        let d = x * h.x + y * h.y + z * h.z + V::splat(margin);
        Aabb {
            min: mid - d,
            max: mid + d,
        }
    }
    /// The least value of the shape's support along `n`.
    pub(super) fn lowest(&self, n: V) -> f32 {
        match &self.kind {
            Kind::Empty => f32::INFINITY,
            Kind::Round { radius, half } => {
                self.centre.dot(n) - half * self.axes[1].dot(n).abs() - radius
            }
            _ => self.point(self.support(-n)).dot(n),
        }
    }
    /// A point inside the shape: its centre, or the mean of a hull's vertices.
    pub fn interior(&self) -> V {
        match &self.kind {
            Kind::Hull(h) => {
                let sum = h.vertices.iter().fold(V::ZERO, |s, &v| s + v);
                self.vertex(sum / h.vertices.len() as f32)
            }
            _ => self.centre,
        }
    }
    pub fn reach(&self, centre: V) -> f32 {
        let rounding = match &self.kind {
            Kind::Round { radius, .. } => *radius,
            _ => 0.,
        };
        self.turn(centre) + rounding
    }
    /// The reach of the core about `centre`, from differences so that a far
    /// centre does not round a small offset away.
    pub fn turn(&self, centre: V) -> f32 {
        let d = self.centre - centre;
        let reach = |v| (d + self.vector(v)).length();
        let vertices = match &self.kind {
            Kind::Empty => return 0.,
            Kind::Round { half, .. } => {
                let axis = V::Y * *half;
                return reach(axis).max(reach(-axis));
            }
            Kind::Box(h) if self.axes == [V::X, V::Y, V::Z] => {
                return (maxv(d, -d) + *h).length();
            }
            Kind::Box(_) => {
                return (0..8)
                    .map(|i| reach(self.local_point(i)))
                    .fold(0., f32::max);
            }
            Kind::Hull(h) => &h.vertices,
            Kind::Mesh(m) => &m.vertices,
        };
        vertices.iter().copied().map(reach).fold(0., f32::max)
    }
}
#[derive(Clone, Copy)]
pub(crate) struct Part<'a>(&'a Geometry, usize);
impl Part<'_> {
    pub(crate) fn capsule_travel(&self, body: &Body, dt: f32) -> Option<[V; 2]> {
        matches!(self.0.kind, Kind::Round { half, .. } if half > 0.).then(|| {
            rounded::core(self.0)
                .0
                .map(|p| (body.v + body.spin.cross(p - body.p)) * dt)
        })
    }
    pub(crate) fn is_mesh(&self) -> bool {
        matches!(self.0.kind, Kind::Mesh(_))
    }
    /// The arm from a body's centre `p` to this part's witness `at`, whose
    /// outward normal is `out`. Where the placement's spacing exceeds a
    /// thousandth of a sphere's radius its arm is its core and radius, D2's
    /// `R * (a - c)`, not the rounded witness.
    pub(crate) fn arm(&self, at: V, p: V, out: V) -> V {
        match self.0.kind {
            Kind::Round { radius, half: 0. }
                if p.x.abs().max(p.y.abs()).max(p.z.abs()) * f32::EPSILON > 1e-3 * radius =>
            {
                (self.0.centre - p) + out * radius
            }
            _ => at - p,
        }
    }
    /// A sphere touching the interior of a box face has that authored normal.
    /// Rounded witness subtraction can turn parallel faces into a narrow wedge.
    pub(crate) fn clamp_normal(&self, other: &Part, original: V) -> V {
        let (sphere, slab, sign) = match (&self.0.kind, &other.0.kind) {
            (Kind::Round { half: 0., .. }, Kind::Box(_)) => (self.0, other.0, -1.),
            (Kind::Box(_), Kind::Round { half: 0., .. }) => (other.0, self.0, 1.),
            _ => return original,
        };
        let Kind::Box(h) = slab.kind else {
            unreachable!()
        };
        let p = slab.inverse_rotate(sphere.centre - slab.centre);
        let mut outside = [(p.x, h.x), (p.y, h.y), (p.z, h.z)]
            .into_iter()
            .enumerate()
            .filter(|(_, (x, extent))| x.abs() > *extent);
        if let (Some((i, (x, _))), None) = (outside.next(), outside.next()) {
            let face = slab.axes[i] * (sign * x.signum());
            if face.dot(original) > 0.999999 {
                return face;
            }
        }
        original
    }
    /// The part's interior point, where a mesh reads its sidedness.
    pub(crate) fn interior(&self) -> V {
        self.0.interior()
    }
    /// A saved feature ordinal of this part as this build names it.
    pub(crate) fn canonical(&self, feature: u32) -> u32 {
        match &self.0.kind {
            Kind::Mesh(m) => m.canonical(self.1, feature),
            _ => feature,
        }
    }

    /// Face clipping selects the response normal. At a rim that plane may
    /// intersect both whole cores. Search their finite separating axes.
    pub(crate) fn separating_axis(&self, other: &Part, first: V) -> V {
        // A mesh carrier certifies its contact normal against the authored
        // supports. Only a convex pair has the axes enumerated below.
        if self.is_mesh() || other.is_mesh() {
            return first;
        }
        let (a, b) = (self.0, other.0);
        let gap = |n: V| a.lowest(-n) + b.lowest(n);
        let mut best = (first, gap(first));
        let mut test = |n: V| {
            if n != V::ZERO {
                let g = gap(n);
                if g > best.1 {
                    best = (n, g);
                }
            }
        };
        for (shape, sign) in [(a, 1.), (b, -1.)] {
            for i in 0..shape.face_count() {
                test(shape.normal(i) * sign);
            }
        }
        let count = |g: &Geometry| {
            if matches!(g.kind, Kind::Round { .. }) {
                1
            } else {
                g.edges().len()
            }
        };
        let edge = |g: &Geometry, i: usize| {
            if matches!(g.kind, Kind::Round { .. }) {
                rounded::core(g).0
            } else {
                let [a, b, ..] = g.edges()[i];
                [g.point(a), g.point(b)]
            }
        };
        for i in 0..count(a) {
            for j in 0..count(b) {
                let (u, v) = (edge(a, i), edge(b, j));
                let n = (u[1] - u[0]).cross(v[1] - v[0]).normalize_or_zero();
                test(n);
                test(-n);
                let (p, q) = rounded::segments(u, v);
                test((q - p).normalize_or_zero());
            }
        }
        best.0
    }

    pub(crate) fn face_height(&self, other: &Self) -> f32 {
        let Kind::Mesh(m) = &self.0.kind else {
            unreachable!()
        };
        let (origin, n) = m.plane(self.1);
        (self.0.inverse_rotate(other.interior() - self.0.centre) - origin).dot(n)
    }
    pub(crate) fn covers(&self, other: &Self) -> bool {
        let Kind::Mesh(m) = &self.0.kind else {
            return false;
        };
        m.covers(self.0, self.1, other.0)
    }
    pub(crate) fn front(&self) -> Option<V> {
        if let Kind::Mesh(m) = &self.0.kind {
            Some(self.0.vector(m.plane(self.1).1))
        } else {
            None
        }
    }
}
impl Proxy {
    #[inline]
    pub(crate) fn local_plane(
        &self,
        body: &Body,
        origin: V,
        n: impl Into<wide::Point>,
    ) -> wide::SupportAxis {
        let mut a = wide::SupportAxis::new(body.pose, origin, n).through(self.inputs.relative);
        let offset = self.collider.unwrap().offset;
        if offset != V::ZERO {
            a.offset += a.direction.dot(offset.into());
        }
        a
    }
    #[inline]
    pub(crate) fn support_plane(&self, part: usize, body: &Body, origin: V, n: V) -> f64 {
        self.authored_support(part, body, origin, n.into())
    }
    pub(crate) fn authored_support(
        &self,
        part: usize,
        body: &Body,
        origin: V,
        n: wide::Point,
    ) -> f64 {
        let axis = self.local_plane(body, origin, n);
        let dir = axis.direction;
        axis.offset
            + match &self.parts.kind {
                Kind::Empty => f64::NEG_INFINITY,
                Kind::Round { radius, half } => {
                    -f64::from(*half) * dir.0[1].abs() - f64::from(*radius) * axis.length
                }
                Kind::Box(h) => {
                    -(dir.0[0].abs() * f64::from(h.x)
                        + dir.0[1].abs() * f64::from(h.y)
                        + dir.0[2].abs() * f64::from(h.z))
                }
                Kind::Hull(h) => h
                    .vertices
                    .iter()
                    .map(|&p| dir.dot(p.into()))
                    .fold(f64::INFINITY, f64::min),
                Kind::Mesh(m) => m.support_plane(part, dir),
            }
    }
}
#[derive(Clone, Copy, Default)]
pub(crate) struct Witness {
    pub a: V,
    pub b: V,
    pub feature: [u32; 2],
}
/// Order a patch's few witnesses by insertion, without linking a general sort.
fn insertion_sort(v: &mut [Witness], less: impl Fn(&Witness, &Witness) -> bool) {
    for i in 1..v.len() {
        let mut j = i;
        while j > 0 && less(&v[j], &v[j - 1]) {
            v.swap(j, j - 1);
            j -= 1;
        }
    }
}
fn by_feature(points: &mut [Witness]) {
    insertion_sort(points, |a, b| a.feature < b.feature);
}
#[derive(Default)]
pub(crate) struct Patch {
    pub n: V,
    pub count: usize,
    pub points: [Witness; 4],
    pub degraded: bool,
    pub lower_bound: Option<f32>,
}
impl Patch {
    fn single(n: V, a: V, b: V, feature: [u32; 2]) -> Self {
        let mut out = Self {
            n,
            count: 1,
            ..Self::default()
        };
        out.points[0] = Witness { a, b, feature };
        out
    }
    fn two(n: V, points: [Witness; 2]) -> Self {
        let [a, b] = points;
        let mut out = Self::single(n, a.a, a.b, a.feature);
        out.points[1] = b;
        out.count = 2;
        by_feature(&mut out.points[..2]);
        out
    }
    fn flip(mut self) -> Self {
        self.n = -self.n;
        for p in &mut self.points[..self.count] {
            std::mem::swap(&mut p.a, &mut p.b);
            p.feature.swap(0, 1)
        }
        by_feature(&mut self.points[..self.count]);
        self
    }
    #[inline]
    pub fn nearest(&self) -> Option<(f32, Witness)> {
        self.points[..self.count]
            .iter()
            .map(|p| ((p.b - p.a).dot(self.n), p))
            .min_by(|a, b| norm_zero(a.0).total_cmp(&norm_zero(b.0)))
            .map(|(gap, point)| (gap, *point))
    }
}
#[derive(Default)]
pub(crate) struct GeoScratch {
    /// Where a sweep reads a mesh pair's sidedness: the other shape's
    /// interior point when the step's sweep first met the pair, so a body
    /// that reaches a rim with its centre past the triangle's plane still
    /// meets the triangle it approached from the front (LLP 1188 D4). None
    /// outside a sweep.
    pub(crate) side: Option<V>,
    /// Linearized travel of the two core ends for unswept mesh contacts.
    pub(crate) capsule_travel: Option<[V; 2]>,
    #[cfg(test)]
    pub(crate) iteration_limit: Option<usize>,
    /// Seed: hold a separating edge axis to the face preference too.
    #[cfg(test)]
    pub(crate) handicap_separating: bool,
    /// Bounds a sweep evaluated, region by region for a mesh.
    #[cfg(test)]
    pub(crate) region_visits: u64,
    /// Seed: a mesh sweep visits every region of the cluster, reachable or not.
    #[cfg(test)]
    pub(crate) unbounded_regions_seed: bool,
    /// Seed: a box or hull sweep advances on the clipped gap alone.
    #[cfg(test)]
    pub(crate) clipped_gap_seed: bool,
    /// Candidate: the sweep charges a convex pair only the spin across the
    /// normal, not the whole spin times its reach.
    #[cfg(test)]
    pub(crate) reduced_spin_candidate: bool,
    /// Seed: a clipped pair's support-plane cap adds the whole length
    /// tolerance, scaled by both bodies' reach.
    #[cfg(test)]
    pub(crate) cap_tolerance_seed: bool,
    #[cfg(test)]
    pub(crate) hold_turning_seed: bool,
    /// Seed: a mesh capsule span keeps its ends without admission.
    #[cfg(test)]
    pub(crate) span_admission_seed: bool,
    #[cfg(test)]
    pub(crate) single_capsule_seed: bool,
    /// Mesh tree nodes a contact visited, and the triangles it tested.
    #[cfg(test)]
    pub(crate) node_visits: u64,
    #[cfg(test)]
    pub(crate) triangle_tests: u64,
    clip: Vec<V>,
    buffer: Vec<V>,
    points: Vec<Witness>,
    cluster: Vec<Witness>,
}
#[cfg(test)]
impl GeoScratch {
    pub(crate) fn held_bytes(&self) -> usize {
        use crate::work_laws::bytes;
        bytes(&self.clip) + bytes(&self.buffer) + bytes(&self.points) + bytes(&self.cluster)
    }
}
pub(crate) fn contact(a: &Part, b: &Part, last: V, slop: f32, s: &mut GeoScratch) -> Patch {
    let cap = 32;
    #[cfg(test)]
    let cap = s.iteration_limit.unwrap_or(cap);
    let patch = match (&a.0.kind, &b.0.kind) {
        (Kind::Empty, _) | (_, Kind::Empty) | (Kind::Mesh(_), Kind::Mesh(_)) => Patch::default(),
        (Kind::Mesh(m), _) => mesh::contact::<false>(a.0, m, a.1, b.0, (last, slop), s),
        (_, Kind::Mesh(m)) => mesh::contact::<false>(b.0, m, b.1, a.0, (-last, slop), s).flip(),
        (Kind::Round { .. }, Kind::Round { .. }) => rounded::pair(a.0, b.0, last),
        (Kind::Round { .. }, _) => rounded::against(a.0, b.0, cap),
        (_, Kind::Round { .. }) => rounded::against(b.0, a.0, cap).flip(),
        _ => poly::sat(a.0, b.0, s),
    };
    #[cfg(test)]
    let patch = if s.single_capsule_seed
        && [a.0, b.0]
            .iter()
            .any(|g| matches!(g.kind, Kind::Round { half, .. } if half > 0.))
    {
        Patch {
            count: patch.count.min(1),
            ..patch
        }
    } else {
        patch
    };
    patch
}

pub(crate) fn source_contact(
    end: Option<usize>,
    a: &Part,
    b: &Part,
    (last, slop): (V, f32),
    s: &mut GeoScratch,
) -> Patch {
    match (end, &a.0.kind, &b.0.kind) {
        (_, Kind::Mesh(_), Kind::Mesh(_)) => Patch::default(),
        (Some(0), Kind::Mesh(m), _) => mesh::contact::<true>(a.0, m, a.1, b.0, (last, slop), s),
        (Some(1), _, Kind::Mesh(m)) => {
            mesh::contact::<true>(b.0, m, b.1, a.0, (-last, slop), s).flip()
        }
        _ => contact(a, b, last, slop, s),
    }
}
pub(crate) fn sweep_patch(a: &Part, b: &Part, (last, slop): (V, f32), s: &mut GeoScratch) -> Patch {
    contact(a, b, last, slop, s)
}

/// For a pair with a mesh cluster, calls `f(n, sigma)` for each region of the
/// cluster the other shape can reach after `travel` more of relative motion,
/// `n` from `a` toward `b`; returns whether the pair has a mesh.
pub(crate) fn sweep_regions(
    a: &Part,
    b: &Part,
    (travel, last, slop): (f32, V, f32),
    witness_eps: Option<(f32, f32)>,
    s: &mut GeoScratch,
    rank: impl Fn(V, [V; 3], f32, f32) -> (f32, f32),
    mut f: impl FnMut(V, f32, f32, f32, Option<Witness>),
) -> bool {
    let reach = |other: &Geometry| {
        #[cfg(test)]
        if s.unbounded_regions_seed {
            return f32::INFINITY;
        }
        other.reach(other.centre) + travel
    };
    match (&a.0.kind, &b.0.kind) {
        (Kind::Mesh(_), Kind::Mesh(_)) => false,
        (Kind::Mesh(m), _) => {
            let reach = reach(b.0);
            let side = s.side.unwrap_or_else(|| b.0.interior());
            m.regions(
                a.0,
                a.1,
                b.0,
                (reach, last, slop, side),
                witness_eps.map(|eps| (eps, &mut *s)),
                rank,
                f,
            );
            true
        }
        (_, Kind::Mesh(m)) => {
            let reach = reach(a.0);
            let side = s.side.unwrap_or_else(|| a.0.interior());
            m.regions(
                b.0,
                b.1,
                a.0,
                (reach, -last, slop, side),
                witness_eps.map(|eps| (eps, &mut *s)),
                |n, sigma, eps, share| rank(-n, sigma, eps, share),
                |n, sigma, eps, share, pt| {
                    f(
                        -n,
                        sigma,
                        eps,
                        share,
                        pt.map(|p| Witness {
                            a: p.b,
                            b: p.a,
                            feature: [p.feature[1], p.feature[0]],
                        }),
                    )
                },
            );
            true
        }
        _ => false,
    }
}

#[cfg(physics_sweep_progress)]
#[path = "../../tests/unit/progress_shapes.rs"]
mod progress_shapes;

pub(crate) mod mesh_window;

impl Geometry {
    pub(super) fn source_offset(&self) -> V {
        self.centre
    }
    pub(super) fn source_patch(
        face: &[exact_game_physics_sources::Triangle],
    ) -> Result<Self, StepError> {
        Ok(Self {
            kind: Kind::Mesh(Shared::new(TriMesh3D::source_patch(face)?)),
            centre: V::ZERO,
            axes: [V::X, V::Y, V::Z],
        })
    }
}
