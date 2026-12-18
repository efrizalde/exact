//! Beveled, architectural, terrain, and organic foliage [`Shape`] builders.
//!
//! Every builder produces finite unit normals and counter-clockwise outward
//! triangle winding so shapes validate directly in [`crate::Solids::shape`].
//! Single-piece [`Shape`] constructors live here; opt-in multi-part compound
//! mesh composition lives in `exact-game-mesh-gen::MeshBuilder` (`LLP 1233.000` D4.1).

mod architectural;
mod organic;

use crate::shapes::{sizes as check_positive, Shape, Vertex};
use exact_game_core::math::{floor, sin_cos, sqrt, Vec3};
use std::f32::consts::PI;

/// Maximum vertex count permitted by [`Shape::try_heightfield_bounds`] (`<= u32::MAX`).
pub const MAX_HEIGHTFIELD_VERTICES: usize = 1_048_576;

pub(crate) const MAX_ORGANIC_SIZE: f32 = 1e4;

pub(crate) fn check_bounded_positive(what: &str, values: &[f32]) {
    assert!(
        values
            .iter()
            .all(|v| v.is_finite() && *v > 0.0 && *v <= MAX_ORGANIC_SIZE),
        "{what}: every dimension must be finite and in (0, {MAX_ORGANIC_SIZE}]"
    );
}

pub(crate) fn check_segments(what: &str, segments: u32, min: u32, max: u32) {
    assert!(
        (min..=max).contains(&segments),
        "{what} must have between {min} and {max} segments"
    );
}

/// Pushes a flat-normal triangle whose CCW winding is guaranteed to agree with `normal`.
pub(crate) fn push_tri(shape: &mut Shape, a: Vec3, b: Vec3, c: Vec3, normal: Vec3) {
    let n = normal.normalize_or_zero();
    let base = shape.vertices.len() as u32;
    let flip = (b - a).cross(c - a).dot(n) < 0.0;
    let pts = if flip { [a, c, b] } else { [a, b, c] };
    for p in pts {
        shape.vertices.push(Vertex::new(p, n));
    }
    shape.indices.extend([base, base + 1, base + 2]);
}

/// Pushes a flat-normal quad (`p0..p3` in perimeter order) oriented to `normal`.
pub(crate) fn push_quad(shape: &mut Shape, p0: Vec3, p1: Vec3, p2: Vec3, p3: Vec3, normal: Vec3) {
    let n = normal.normalize_or_zero();
    let base = shape.vertices.len() as u32;
    let flip = (p1 - p0).cross(p2 - p0).dot(n) < 0.0;
    for p in [p0, p1, p2, p3] {
        shape.vertices.push(Vertex::new(p, n));
    }
    if flip {
        shape
            .indices
            .extend([base, base + 2, base + 1, base, base + 3, base + 2]);
    } else {
        shape
            .indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

pub(crate) fn ring_dir(s: u32, segments: u32) -> (f32, f32) {
    let angle = 2.0 * PI * (s % segments) as f32 / segments as f32;
    sin_cos(angle)
}

fn hash_u32(mut x: u32) -> u32 {
    x = x.wrapping_add(0x9e37_79b9);
    x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    x ^ (x >> 16)
}

/// Deterministic integer-hashed 3D lattice value in `[-1.0, 1.0]`.
pub(crate) fn hash3(ix: i32, iy: i32, iz: i32, seed: u32) -> f32 {
    let h = hash_u32(
        seed ^ (ix as u32).wrapping_mul(0x27d4_eb2d)
            ^ (iy as u32).wrapping_mul(0x1656_67b1)
            ^ (iz as u32).wrapping_mul(0x9e37_79b1),
    );
    ((h >> 8) as f32 / 16_777_215.0) * 2.0 - 1.0
}

/// Smooth trilinear value noise in `[-1.0, 1.0]` using `exact_game_core::math::floor`.
pub(crate) fn noise3(p: Vec3, seed: u32) -> f32 {
    let fx = floor(p.x);
    let fy = floor(p.y);
    let fz = floor(p.z);
    let (ix, iy, iz) = (fx as i32, fy as i32, fz as i32);
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (tx, ty, tz) = (smooth(p.x - fx), smooth(p.y - fy), smooth(p.z - fz));
    let c000 = hash3(ix, iy, iz, seed);
    let c100 = hash3(ix + 1, iy, iz, seed);
    let c010 = hash3(ix, iy + 1, iz, seed);
    let c110 = hash3(ix + 1, iy + 1, iz, seed);
    let c001 = hash3(ix, iy, iz + 1, seed);
    let c101 = hash3(ix + 1, iy, iz + 1, seed);
    let c011 = hash3(ix, iy + 1, iz + 1, seed);
    let c111 = hash3(ix + 1, iy + 1, iz + 1, seed);
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = mix(c000, c100, tx);
    let x10 = mix(c010, c110, tx);
    let x01 = mix(c001, c101, tx);
    let x11 = mix(c011, c111, tx);
    mix(mix(x00, x10, ty), mix(x01, x11, ty), tz).clamp(-1.0, 1.0)
}

/// Welded outward-CCW unit icosphere subdivided `detail` times (`1..=3`).
pub(crate) fn icosphere(detail: u32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let phi = (1.0 + sqrt(5.0)) * 0.5;
    let raw = [
        Vec3::new(-1.0, phi, 0.0),
        Vec3::new(1.0, phi, 0.0),
        Vec3::new(-1.0, -phi, 0.0),
        Vec3::new(1.0, -phi, 0.0),
        Vec3::new(0.0, -1.0, phi),
        Vec3::new(0.0, 1.0, phi),
        Vec3::new(0.0, -1.0, -phi),
        Vec3::new(0.0, 1.0, -phi),
        Vec3::new(phi, 0.0, -1.0),
        Vec3::new(phi, 0.0, 1.0),
        Vec3::new(-phi, 0.0, -1.0),
        Vec3::new(-phi, 0.0, 1.0),
    ];
    let mut dirs: Vec<Vec3> = raw.into_iter().map(|v| v.normalize_or_zero()).collect();
    let mut tris: Vec<[u32; 3]> = [
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ]
    .into_iter()
    .map(|[a, b, c]| {
        let (pa, pb, pc) = (dirs[a as usize], dirs[b as usize], dirs[c as usize]);
        if (pb - pa).cross(pc - pa).dot(pa + pb + pc) < 0.0 {
            [a, c, b]
        } else {
            [a, b, c]
        }
    })
    .collect();

    for _ in 0..detail {
        // Subdivision keeps the five edges at each original vertex. Every new
        // vertex has six, so one row holds all edges to higher-numbered neighbors.
        let mut midpoints = vec![[(u32::MAX, 0); 6]; dirs.len()];
        let mut next = Vec::with_capacity(tris.len() * 4);
        let mut mid = |a: u32, b: u32| -> u32 {
            let high = a.max(b);
            let slot = midpoints[a.min(b) as usize]
                .iter_mut()
                .find(|(other, _)| *other == high || *other == u32::MAX)
                .expect("an icosphere vertex has at most six neighbors");
            if slot.0 == high {
                return slot.1;
            }
            let idx = dirs.len() as u32;
            dirs.push((dirs[a as usize] + dirs[b as usize]).normalize_or_zero());
            *slot = (high, idx);
            idx
        };
        for [a, b, c] in tris {
            let ab = mid(a, b);
            let bc = mid(b, c);
            let ca = mid(c, a);
            next.extend([[a, ab, ca], [b, bc, ab], [c, ca, bc], [ab, bc, ca]]);
        }
        tris = next;
    }
    (dirs, tris)
}

/// Area-weighted smooth outward unit normals for a closed welded triangle mesh.
pub(crate) fn smooth_normals(positions: &[Vec3], dirs: &[Vec3], tris: &[[u32; 3]]) -> Vec<Vec3> {
    let mut acc = vec![Vec3::ZERO; positions.len()];
    for &[a, b, c] in tris {
        let (pa, pb, pc) = (
            positions[a as usize],
            positions[b as usize],
            positions[c as usize],
        );
        let face = (pb - pa).cross(pc - pa);
        acc[a as usize] += face;
        acc[b as usize] += face;
        acc[c as usize] += face;
    }
    acc.into_iter()
        .zip(dirs.iter().copied())
        .map(|(n, fallback)| {
            if n.length_squared() > 1e-12 {
                n.normalize_or_zero()
            } else {
                fallback
            }
        })
        .collect()
}

#[derive(Clone, Copy, Debug)]
enum HeightfieldError {
    BadBoundsOrSegments,
    BadMinSpan,
    CountOverflow,
    OverCap(usize),
    BadStepSize,
    OutOfMemory,
    NonFiniteHeight,
}

impl HeightfieldError {
    fn into_string(self) -> String {
        match self {
            Self::BadBoundsOrSegments => {
                "heightfield requires finite min < max and seg_x, seg_z >= 1".into()
            }
            Self::BadMinSpan => "heightfield min_span requires a finite non-negative value".into(),
            Self::CountOverflow => "heightfield vertex or index count overflow".into(),
            Self::OverCap(count) => {
                format!("heightfield vertex count {count} exceeds cap {MAX_HEIGHTFIELD_VERTICES}")
            }
            Self::BadStepSize => "heightfield step size requires a finite non-zero extent".into(),
            Self::OutOfMemory => "heightfield buffer allocation failed".into(),
            Self::NonFiniteHeight => "heightfield sampled a non-finite height".into(),
        }
    }
}

fn build_heightfield_inner(
    min_xz: [f32; 2],
    max_xz: [f32; 2],
    seg_x: u32,
    seg_z: u32,
    min_span: f32,
    mut height: impl FnMut(f32, f32) -> f32,
) -> Result<Shape, HeightfieldError> {
    if !(min_xz[0].is_finite()
        && min_xz[1].is_finite()
        && max_xz[0].is_finite()
        && max_xz[1].is_finite())
        || max_xz[0] <= min_xz[0]
        || max_xz[1] <= min_xz[1]
        || seg_x == 0
        || seg_z == 0
    {
        return Err(HeightfieldError::BadBoundsOrSegments);
    }
    if !min_span.is_finite() || min_span < 0.0 {
        return Err(HeightfieldError::BadMinSpan);
    }
    let vx = usize::try_from(seg_x)
        .ok()
        .and_then(|s| s.checked_add(1))
        .ok_or(HeightfieldError::CountOverflow)?;
    let vz = usize::try_from(seg_z)
        .ok()
        .and_then(|s| s.checked_add(1))
        .ok_or(HeightfieldError::CountOverflow)?;
    let vertex_count = vx.checked_mul(vz).ok_or(HeightfieldError::CountOverflow)?;
    if vertex_count > MAX_HEIGHTFIELD_VERTICES || vertex_count > u32::MAX as usize {
        return Err(HeightfieldError::OverCap(vertex_count));
    }
    let index_count = (seg_x as usize)
        .checked_mul(seg_z as usize)
        .and_then(|q| q.checked_mul(6))
        .ok_or(HeightfieldError::CountOverflow)?;

    let dx = (max_xz[0] - min_xz[0]) / seg_x as f32;
    let dz = (max_xz[1] - min_xz[1]) / seg_z as f32;
    if !(dx.is_finite() && dz.is_finite() && dx > 0.0 && dz > 0.0) {
        return Err(HeightfieldError::BadStepSize);
    }

    let mut hs = Vec::new();
    hs.try_reserve_exact(vertex_count)
        .map_err(|_| HeightfieldError::OutOfMemory)?;
    let mut vertices = Vec::new();
    vertices
        .try_reserve_exact(vertex_count)
        .map_err(|_| HeightfieldError::OutOfMemory)?;
    let mut indices = Vec::new();
    indices
        .try_reserve_exact(index_count)
        .map_err(|_| HeightfieldError::OutOfMemory)?;

    for iz in 0..vz {
        let z = min_xz[1] + iz as f32 * dz;
        for ix in 0..vx {
            let x = min_xz[0] + ix as f32 * dx;
            let y = height(x, z);
            if !y.is_finite() {
                return Err(HeightfieldError::NonFiniteHeight);
            }
            hs.push(y);
        }
    }

    for iz in 0..vz {
        let z = min_xz[1] + iz as f32 * dz;
        let iz_m = iz.saturating_sub(1);
        let iz_p = (iz + 1).min(vz - 1);
        let raw_z = (iz_p - iz_m) as f32 * dz;
        let span_z = if min_span > 0.0 {
            raw_z.max(min_span)
        } else {
            raw_z
        };
        for ix in 0..vx {
            let x = min_xz[0] + ix as f32 * dx;
            let ix_m = ix.saturating_sub(1);
            let ix_p = (ix + 1).min(vx - 1);
            let raw_x = (ix_p - ix_m) as f32 * dx;
            let span_x = if min_span > 0.0 {
                raw_x.max(min_span)
            } else {
                raw_x
            };
            let dh_dx = (hs[iz * vx + ix_p] - hs[iz * vx + ix_m]) / span_x;
            let dh_dz = (hs[iz_p * vx + ix] - hs[iz_m * vx + ix]) / span_z;
            let n = Vec3::new(-dh_dx, 1.0, -dh_dz).normalize_or_zero();
            vertices.push(Vertex::new(Vec3::new(x, hs[iz * vx + ix], z), n));
        }
    }

    let stride = vx as u32;
    for iz in 0..seg_z {
        for ix in 0..seg_x {
            let a = iz * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            // Upward (+Y) CCW winding: (a, c, b) and (b, c, d).
            indices.extend([a, c, b, b, c, d]);
        }
    }
    Ok(Shape { vertices, indices })
}

impl Shape {
    /// Bounded, fallible subdivided XZ height grid over explicit `[min_xz, max_xz]`
    /// bounds with central-difference unit normals and white `[255; 4]` vertex colours
    /// (`LLP 1233.000` D4.1).
    ///
    /// `min_span` floors each finite-difference denominator (`0.0` preserves exact
    /// arithmetic across all positive extents including `< 1e-5`; `1e-5` matches
    /// `MeshBuilder::add_height_grid`).
    pub fn try_heightfield_bounds(
        min_xz: [f32; 2],
        max_xz: [f32; 2],
        seg_x: u32,
        seg_z: u32,
        min_span: f32,
        height: impl FnMut(f32, f32) -> f32,
    ) -> Result<Shape, String> {
        build_heightfield_inner(min_xz, max_xz, seg_x, seg_z, min_span, height)
            .map_err(HeightfieldError::into_string)
    }

    /// A smooth terrain mesh centered on XZ (`size_x` by `size_z`) with `cols * rows`
    /// quads and exact central-difference unit normals sampled from `height(x, z)`.
    ///
    /// # Panics
    /// When `cols` or `rows` is not in `1..=256`, sizes are invalid, or any sampled
    /// height is non-finite.
    pub fn heightfield(
        cols: u32,
        rows: u32,
        size_x: f32,
        size_z: f32,
        height: impl Fn(f32, f32) -> f32,
    ) -> Shape {
        check_segments("a heightfield's columns", cols, 1, 256);
        check_segments("a heightfield's rows", rows, 1, 256);
        check_positive("a heightfield's extents", &[size_x, size_z]);
        let hx = size_x * 0.5;
        let hz = size_z * 0.5;
        build_heightfield_inner([-hx, -hz], [hx, hz], cols, rows, 0.0, |x, z| height(x, z))
            .unwrap_or_else(|e| panic!("{}", e.into_string()))
    }
}
