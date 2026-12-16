use crate::path::{add, arc, cross, dot, sub, times};
use crate::*;

fn normal([x, y]: Point) -> Point {
    [-y, x]
}
fn unit(v: Point) -> Point {
    times(v, 1. / dot(v, v).sqrt())
}

pub(crate) fn outline(path: &Path, style: StrokeStyle, t: Transform) -> Vec<Contour> {
    stroke_within(path.user_contours(t), style, t, &mut Allowance::unlimited())
        .expect("an unlimited allowance")
}

/// Expand user-space centerlines to a device-space outline whose nonzero
/// union is the stroke, taking each generated point from `left`.
pub fn stroke_within(
    cs: Vec<Contour>,
    style: StrokeStyle,
    t: Transform,
    left: &mut Allowance,
) -> Result<Vec<Contour>, Exhausted> {
    let half = style.width * 0.5;
    let mut contours = vec![];
    if !half.is_finite() || half <= 0. {
        return Ok(contours);
    }
    // All patches wind in the same direction; their nonzero union is the stroke.
    let mut patch = |mut pts: Vec<Point>, left: &mut Allowance| -> Result<(), Exhausted> {
        let origin = pts[0];
        let area: f32 = pts
            .windows(2)
            .map(|p| cross(sub(p[0], origin), sub(p[1], origin)))
            .sum();
        if area < 0. {
            pts.reverse()
        }
        let n = pts.len();
        let points = t.clip_to_device(pts);
        left.take(points.len().saturating_sub(n))?;
        contours.push(Contour {
            points,
            closed: true,
        });
        Ok(())
    };
    for mut c in cs {
        c.points.dedup();
        if c.closed && c.points.first() == c.points.last() {
            c.points.pop();
        }
        let n = c.points.len();
        if n < 2 {
            continue;
        }
        let segments = if c.closed { n } else { n - 1 };
        let mut dirs = Vec::with_capacity(segments);
        for i in 0..segments {
            let mut a = c.points[i];
            let mut b = c.points[(i + 1) % n];
            let dir = unit(sub(b, a));
            dirs.push(dir);
            let v = times(normal(dir), half);
            if !c.closed && style.cap == LineCap::Square {
                if i == 0 {
                    a = sub(a, times(dir, half))
                }
                if i + 1 == segments {
                    b = add(b, times(dir, half))
                }
            }
            left.take(4)?;
            patch(vec![add(a, v), add(b, v), sub(b, v), sub(a, v)], left)?;
            if !c.closed && style.cap == LineCap::Round {
                for (end, tip) in [(i == 0, (a, -half)), (i + 1 == segments, (b, half))] {
                    if end {
                        let (o, h) = tip;
                        let ahead = times(dir, h);
                        left.take(2)?;
                        let mut ps = vec![o, add(o, v)];
                        arc(&mut ps, o, v, ahead, t, 0, left)?;
                        arc(&mut ps, o, ahead, times(v, -1.), t, 0, left)?;
                        patch(ps, left)?
                    }
                }
            }
        }
        for i in (if c.closed { 0 } else { 1 })..segments {
            let (before, after) = (dirs[(i + segments - 1) % segments], dirs[i]);
            let turn = cross(before, after);
            if turn == 0. && dot(before, after) > 0. {
                continue;
            }
            let o = c.points[i];
            let side = if turn > 0. { -half } else { half };
            let (a, b) = (times(normal(before), side), times(normal(after), side));
            left.take(4)?;
            let mut ps = vec![o, add(o, a)];
            match style.join {
                LineJoin::Round if dot(add(a, b), add(a, b)) > 0. => {
                    arc(&mut ps, o, a, b, t, 0, left)?
                }
                LineJoin::Round => {
                    let tip = times(before, half);
                    arc(&mut ps, o, a, tip, t, 0, left)?;
                    arc(&mut ps, o, tip, b, t, 0, left)?
                }
                LineJoin::Miter => {
                    let sum = add(a, b);
                    let denom = dot(sum, sum);
                    if denom > 0. {
                        let m = times(sum, 2. * half * half / denom);
                        if dot(m, m) <= (half * style.miter_limit).powi(2) {
                            ps.push(add(o, m))
                        }
                    }
                    ps.push(add(o, b))
                }
                LineJoin::Bevel => ps.push(add(o, b)),
            }
            patch(ps, left)?
        }
    }
    Ok(contours)
}

pub(crate) fn coverage(
    path: &Path,
    style: StrokeStyle,
    t: Transform,
    width: u32,
    height: u32,
) -> SparseStripMask {
    raster_contours(&outline(path, style, t), FillRule::NonZero, width, height)
}

/// CPU coverage retained by one animation. Cache the unclipped shape so a
/// changing paint, clip or blend still runs through the ordinary replay.
#[derive(Default)]
pub(crate) struct StrokeCache {
    entries: std::collections::VecDeque<(Vec<u32>, SparseStripMask)>,
    bytes: usize,
    #[cfg(test)]
    misses: usize,
}
const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_SHAPES: usize = 32;
const MAX_VERBS: usize = 256;

fn key(path: &Path, style: StrokeStyle, t: Transform, width: u32, height: u32) -> Vec<u32> {
    use PathVerb::*;
    let mut words = Vec::with_capacity(12 + 7 * path.verbs().len());
    words.extend([
        width,
        height,
        style.width.to_bits(),
        style.cap as u32,
        style.join as u32,
        style.miter_limit.to_bits(),
    ]);
    words.extend(t.0.map(f32::to_bits));
    for verb in path.verbs() {
        // Each tag fixes its operand count. Preserve the input bits, including
        // signed zero, before flattening, clipping or quantizing any coordinate.
        let mut push = |tag, points: &[Point]| {
            words.push(tag);
            words.extend(points.iter().flatten().map(|x| x.to_bits()));
        };
        match *verb {
            Move(a) => push(0, &[a]),
            Line(a) => push(1, &[a]),
            Quad(a, b) => push(2, &[a, b]),
            Cubic(a, b, c) => push(3, &[a, b, c]),
            QuarterArc(a, b, c) => push(4, &[a, b, c]),
            Close => push(5, &[]),
        }
    }
    words
}

fn bytes(key: &Vec<u32>, mask: &SparseStripMask) -> usize {
    key.capacity() * size_of::<u32>()
        + mask.spans.capacity() * size_of::<RowSpan>()
        + mask.spans.iter().map(|s| s.bytes.capacity()).sum::<usize>()
}

impl StrokeCache {
    pub(crate) fn coverage(
        &mut self,
        path: &Path,
        style: StrokeStyle,
        t: Transform,
        width: u32,
        height: u32,
    ) -> SparseStripMask {
        if path.verbs().len() > MAX_VERBS {
            return coverage(path, style, t, width, height);
        }
        let key = key(path, style, t, width, height);
        if let Some(i) = self.entries.iter().position(|e| e.0 == key) {
            let entry = self.entries.remove(i).unwrap();
            let mask = entry.1.clone();
            self.entries.push_front(entry);
            return mask;
        }
        #[cfg(test)]
        {
            self.misses += 1;
        }
        let mask = coverage(path, style, t, width, height);
        self.retain(key, mask)
    }

    fn retain(&mut self, key: Vec<u32>, mask: SparseStripMask) -> SparseStripMask {
        let charge = bytes(&key, &mask);
        if charge <= MAX_BYTES {
            while self.entries.len() == MAX_SHAPES || self.bytes + charge > MAX_BYTES {
                let (old, shape) = self.entries.pop_back().unwrap();
                self.bytes -= bytes(&old, &shape);
            }
            self.bytes += charge;
            let out = mask.clone();
            self.entries.push_front((key, mask));
            return out;
        }
        mask
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(mask: &SparseStripMask) -> Vec<(u32, u32, u32, &[u8])> {
        mask.spans
            .iter()
            .map(|s| (s.x, s.y, s.width, s.bytes.as_slice()))
            .collect()
    }

    #[test]
    fn bounded_stroke_payload_and_entry_count() {
        let mut cache = StrokeCache::default();
        for i in 0..=MAX_SHAPES {
            cache.retain(vec![i as u32], SparseStripMask::default());
        }
        assert_eq!(cache.entries.len(), MAX_SHAPES);
        assert_eq!(cache.entries.back().unwrap().0, [1]);
        let large = |n| SparseStripMask {
            spans: vec![RowSpan {
                x: 0,
                y: 0,
                width: n as u32,
                bytes: vec![127; n],
            }],
            ..Default::default()
        };
        for id in 50..52 {
            cache.retain(vec![id], large(MAX_BYTES / 2));
        }
        assert_eq!(cache.entries.len(), 1);
        let retained = cache.bytes;
        let oversized = cache.retain(vec![99], large(MAX_BYTES));
        assert_eq!(oversized.spans[0].bytes.len(), MAX_BYTES);
        assert_eq!(cache.entries[0].0, [51]);
        assert_eq!(cache.bytes, retained);
        assert!(retained < MAX_BYTES);
    }

    #[test]
    fn repeated_strokes_reuse_only_identical_coverage() {
        let mut cache = StrokeCache::default();
        let path = Path::round_rect(2., 2., 21., 20., [4.; 4]);
        let mut style = StrokeStyle::default();
        let id = Transform::identity();
        let first = cache.coverage(&path, style, id, 32, 32);
        assert!(!first.spans.is_empty());
        let second = cache.coverage(&path, style, id, 32, 32);
        assert_eq!(rows(&first), rows(&second));
        assert_eq!(cache.misses, 1);
        let check = |cache: &mut StrokeCache, path: &Path, style, t, w, h| {
            let changed = cache.coverage(path, style, t, w, h);
            let expected = coverage(path, style, t, w, h);
            assert_eq!(rows(&changed), rows(&expected));
            assert_ne!(rows(&changed), rows(&first));
        };
        check(&mut cache, &path, style, id, 18, 32);
        check(&mut cache, &path, style, id, 32, 18);
        let mut moved = id;
        moved.0[4] = 0.125;
        check(&mut cache, &path, style, moved, 32, 32);
        check(
            &mut cache,
            &Path::round_rect(3., 2., 21., 20., [4.; 4]),
            style,
            id,
            32,
            32,
        );
        style.width = 1.25;
        check(&mut cache, &path, style, id, 32, 32);
        assert_eq!(cache.misses, 6);
        style.width = 1.;
        assert_eq!(
            rows(&cache.coverage(&path, style, id, 32, 32)),
            rows(&first)
        );
        assert_eq!(cache.misses, 6);
    }
}
