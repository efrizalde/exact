use super::*;

pub(super) fn plane(poly: &mut Vec<V>, buffer: &mut Vec<V>, origin: V, inward: V) {
    if let &[a, b, c, d] = poly.as_slice() {
        let points = [a, b, c, d];
        let distances = points.map(|p| inward.dot(p - origin));
        if distances.iter().all(|&d| d >= 0.) {
            return;
        }
        buffer.clear();
        let mut last = 3;
        for i in 0..4 {
            let (before, now) = (distances[last], distances[i]);
            if (now < 0.) != (before < 0.) {
                buffer.push(points[last] + (points[i] - points[last]) * (before / (before - now)));
            }
            if now >= 0. {
                buffer.push(points[i]);
            }
            last = i;
        }
        std::mem::swap(poly, buffer);
        return;
    }
    buffer.clear();
    let Some(&mut_last) = poly.last() else { return };
    let mut last = mut_last;
    let mut d = inward.dot(last - origin);
    for &p in poly.iter() {
        let now = inward.dot(p - origin);
        if (now < 0.) != (d < 0.) {
            buffer.push(last + (p - last) * (d / (d - now)));
        }
        if now >= 0. {
            buffer.push(p)
        }
        last = p;
        d = now;
    }
    std::mem::swap(poly, buffer);
}
/// The two free coordinates decide a clipped box witness's feature. All
/// witnesses on the face share its projection axes and fixed vertex bit.
struct BoxFace {
    centre: V,
    axes: [V; 2],
    half: [f32; 2],
    bits: [u32; 2],
    face: u32,
}

impl BoxFace {
    fn new(g: &Geometry, h: V, face: usize) -> Self {
        let [i, j] = [[1, 2], [0, 2], [0, 1]][face / 2];
        let half = array(h);
        Self {
            centre: g.centre,
            axes: [g.axes[i], g.axes[j]],
            half: [half[i], half[j]],
            bits: [1 << i, 1 << j],
            face: face as u32,
        }
    }

    #[inline]
    fn feature(&self, p: V) -> u32 {
        let d = p - self.centre;
        let normal_bit = 1 << (self.face / 2);
        let mut fixed = normal_bit;
        let mut vertex = (self.face % 2) * normal_bit;
        for i in 0..2 {
            let coord = self.axes[i].dot(d);
            if (coord.abs() - self.half[i]).abs() <= 1e-5 {
                fixed |= self.bits[i];
                if coord > 0. {
                    vertex |= self.bits[i];
                }
            }
        }
        match fixed {
            7 => vertex,
            6 => 0x40000000 | (vertex >> 1),
            5 => 0x40000004 | ((vertex & 1) | ((vertex & 4) >> 1)),
            3 => 0x40000008 | (vertex & 3),
            _ => 0x80000000 | self.face,
        }
    }
}

pub(super) fn feature(g: &Geometry, face: usize, p: V) -> u32 {
    if let Kind::Box(h) = g.kind {
        return BoxFace::new(g, h, face).feature(p);
    }
    let ids = g.face(face);
    let eps = 1e-10;
    for &i in ids {
        if (g.point(i) - p).length_squared() <= eps {
            return i;
        }
    }
    for (j, &i) in ids.iter().enumerate() {
        let k = ids[(j + 1) % ids.len()];
        let (a, b) = (g.point(i), g.point(k));
        if (b - a).cross(p - a).length_squared() <= eps * (b - a).length_squared() {
            let id = g
                .edges()
                .iter()
                .position(|e| (e[0] == i && e[1] == k) || (e[0] == k && e[1] == i))
                .unwrap();
            return 0x40000000 | id as u32;
        }
    }
    0x80000000 | face as u32
}
#[inline]
fn box_face_pts(g: &Geometry, h: V, face: usize) -> [V; 4] {
    let (ex, ey, ez) = (g.axes[0] * h.x, g.axes[1] * h.y, g.axes[2] * h.z);
    let ids = g.face(face);
    let mut out = [V::ZERO; 4];
    for (i, &id) in ids.iter().enumerate() {
        let vx = if id & 1 == 0 { -ex } else { ex };
        let vy = if id & 2 == 0 { -ey } else { ey };
        let vz = if id & 4 == 0 { -ez } else { ez };
        out[i] = g.centre + (vx + vy + vz);
    }
    out
}

pub(super) fn faces(a: &Geometry, face: usize, b: &Geometry, n: V, s: &mut GeoScratch) -> Patch {
    let inc = b.incident(n);
    s.points.clear();
    for i in a.facets(face) {
        for j in b.facets(inc) {
            clip_pair(a, i, b, j, n, s);
        }
    }
    if s.points.is_empty() {
        let i = a.support(n);
        let j = b.support(-n);
        return Patch::single(n, a.point(i), b.point(j), [i, j]);
    }
    reduce(n, &mut s.points)
}

fn clip_pair(a: &Geometry, face: usize, b: &Geometry, inc: usize, n: V, s: &mut GeoScratch) {
    s.clip.clear();
    if let Kind::Box(hb) = &b.kind {
        s.clip.extend_from_slice(&box_face_pts(b, *hb, inc));
    } else {
        s.clip.extend(b.face(inc).iter().map(|&id| b.point(id)));
    }
    let a_box = match a.kind {
        Kind::Box(ha) => Some(box_face_pts(a, ha, face)),
        _ => None,
    };
    let ids = a.face(face);
    let len = ids.len();
    let corner = |k: usize| match &a_box {
        Some(pts) => pts[k],
        None => a.point(ids[k]),
    };
    for j in 0..len {
        let p = corner(j);
        plane(
            &mut s.clip,
            &mut s.buffer,
            p,
            n.cross(corner((j + 1) % len) - p),
        );
    }
    let origin = corner(0);
    let boxes = match (&a.kind, &b.kind) {
        (Kind::Box(ha), Kind::Box(hb)) => {
            Some((BoxFace::new(a, *ha, face), BoxFace::new(b, *hb, inc)))
        }
        _ => None,
    };
    for &q in &s.clip {
        let p = q - n * n.dot(q - origin);
        let feature = match &boxes {
            Some((first, second)) => [first.feature(p), second.feature(q)],
            None => [feature(a, face, p), feature(b, inc, q)],
        };
        s.points.push(Witness {
            a: p,
            b: q,
            feature,
        });
    }
}
pub(super) fn reduce(n: V, v: &mut Vec<Witness>) -> Patch {
    let convex_quad = v.len() == 4 && {
        let turns = std::array::from_fn::<_, 4, _>(|i| {
            let [a, b, c] = [i, (i + 1) % 4, (i + 2) % 4].map(|j| v[j].a);
            (b - a).cross(c - b).dot(n)
        });
        turns.iter().all(|&t| t > 1e-12) || turns.iter().all(|&t| t < -1e-12)
    };
    let depth = |p: &Witness| (p.b - p.a).dot(n);
    insertion_sort(v, |a, b| {
        a.feature
            .cmp(&b.feature)
            .then_with(|| norm_zero(depth(a)).total_cmp(&norm_zero(depth(b))))
            .then_with(|| norm_zero(a.a.x).total_cmp(&norm_zero(b.a.x)))
            .then_with(|| norm_zero(a.a.y).total_cmp(&norm_zero(b.a.y)))
            .then_with(|| norm_zero(a.a.z).total_cmp(&norm_zero(b.a.z)))
            .is_lt()
    });
    v.dedup_by_key(|p| p.feature);
    let mut p = Patch {
        n,
        ..Default::default()
    };
    if convex_quad && v.len() == 4 {
        p.points.copy_from_slice(v);
        p.count = 4;
        return p;
    }
    if v.is_empty() {
        return p;
    }
    let choose = |score: &dyn Fn(&Witness) -> f32| {
        v.iter()
            .rev()
            .max_by(|a, b| norm_zero(score(a)).total_cmp(&norm_zero(score(b))))
            .copied()
            .unwrap()
    };
    let a = choose(&|p| -depth(p));
    p.points[0] = a;
    p.count = 1;
    let d = |q: &Witness| (q.a - a.a).cross(n).length_squared();
    let b = choose(&d);
    if d(&b) <= 1e-14 {
        return p;
    }
    p.points[1] = b;
    p.count = 2;
    let area = |a: V, b: V, c: V| (b - a).cross(c - a).dot(n);
    let c = choose(&|p| area(a.a, b.a, p.a).abs());
    let sign = area(a.a, b.a, c.a);
    if sign.abs() > 1e-12 {
        p.points[2] = c;
        p.count = 3;
        let gain = |q: &Witness| {
            [(a, b), (b, c), (c, a)]
                .iter()
                .map(|(i, j)| (-sign.signum() * area(i.a, j.a, q.a)).max(0.))
                .sum::<f32>()
        };
        let d = choose(&gain);
        if gain(&d) > 1e-12 && !p.points[..3].iter().any(|p| p.feature == d.feature) {
            p.points[3] = d;
            p.count = 4;
        }
    }
    by_feature(&mut p.points[..p.count]);
    p
}
