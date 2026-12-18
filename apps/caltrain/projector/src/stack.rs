//! Departure card motion in canvas points (LLP 1231.000 D30).

use std::time::Duration;

/// Eye distance from the canvas plane in points.
const FOCAL: f32 = 900.0;
const STIFFNESS: f32 = 170.0;
const DECK_DEPTH: usize = 6;
const FAN_DEPTH: usize = 7;
/// Bound the integration step even when a frame arrives late.
const STEP: f32 = 1.0 / 120.0;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Pose {
    y: f32,
    z: f32,
    tilt: f32,
    scale: f32,
    alpha: f32,
}

impl Pose {
    fn fields(&self) -> [f32; 5] {
        [self.y, self.z, self.tilt, self.scale, self.alpha]
    }
    fn from_fields(f: [f32; 5]) -> Pose {
        Pose {
            y: f[0],
            z: f[1],
            tilt: f[2],
            scale: f[3],
            alpha: f[4],
        }
    }
}

/// Selection relative to one departure.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The fan has no selection.
    None,
    /// Bring this departure forward.
    This,
    /// Dim this departure.
    Other,
}

/// The same projection places a card and its hit target.
pub struct Placement {
    /// Row-major map from card coordinates to canvas coordinates.
    pub homography: [f32; 9],
    /// Larger values paint closer to the viewer.
    pub depth: f32,
    /// Multiplier for the card's authored opacity.
    pub opacity: f32,
}

/// Keep one spring per mounted departure across board updates.
pub struct Card {
    pose: Pose,
    velocity: [f32; 5],
    target: Pose,
}

impl Card {
    /// Start a new mount at its position in the closed deck.
    pub fn new(index: usize) -> Self {
        let pose = Self::stacked(index);
        Self {
            pose,
            target: pose,
            velocity: [0.; 5],
        }
    }

    fn stacked(n: usize) -> Pose {
        let visible = n < DECK_DEPTH;
        let n = n as f32;
        Pose {
            y: 12.0 * n,
            z: -46.0 * n,
            tilt: 0.0,
            scale: 1.0,
            alpha: if visible { 1.0 } else { 0.0 },
        }
    }

    /// Set the zero-based slot among upcoming departures. Pass `None`
    /// once the train has left so the card fades from its current pose.
    pub fn retarget(&mut self, slot: Option<usize>, height: f32, open: bool, focus: Focus) {
        self.target = match slot {
            None => Pose {
                alpha: 0.,
                z: -400.,
                ..self.pose
            },
            Some(i) if !open => Self::stacked(i),
            Some(i) if i >= FAN_DEPTH => Pose {
                alpha: 0.,
                z: -400.,
                ..Self::stacked(i)
            },
            Some(i) => {
                let n = i as f32;
                let mut p = Pose {
                    y: 8. + (FAN_DEPTH as f32 - 1. - n) * (height.max(1.) * 0.56),
                    z: -34. * n,
                    tilt: -0.30,
                    scale: 1.,
                    alpha: 1.,
                };
                if focus == Focus::This {
                    p.z += 120.;
                    p.tilt = 0.;
                    p.scale = 1.04;
                } else if focus == Focus::Other {
                    p.alpha = 0.82;
                }
                p
            }
        };
    }

    /// Advance by the frame interval. Return whether another frame is needed.
    pub fn advance(&mut self, elapsed: Duration) -> bool {
        let mut remaining = elapsed.as_secs_f32().min(2.);
        let damping = 2. * STIFFNESS.sqrt();
        let mut p = self.pose.fields();
        let t = self.target.fields();
        while remaining > 0. {
            let dt = remaining.min(STEP);
            for k in 0..5 {
                let a = STIFFNESS * (t[k] - p[k]) - damping * self.velocity[k];
                self.velocity[k] += a * dt;
                p[k] += self.velocity[k] * dt;
            }
            remaining -= dt;
        }
        self.pose = Pose::from_fields(p);
        (0..5).any(|k| (t[k] - p[k]).abs() > 0.01 || self.velocity[k].abs() > 0.5)
    }

    /// Project a card of the given size, omitting it once it fades out.
    pub fn placement(&self, canvas: [f32; 2], size: [f32; 2]) -> Option<Placement> {
        let p = self.pose;
        if p.alpha < 0.01 {
            return None;
        }
        // Tilt and scale about the card centre, then project about the
        // canvas centre. The flat card has no local depth coordinate.
        let [cx, cy] = canvas.map(|x| x / 2.);
        let [w, h] = size.map(|x| x / 2.);
        let (sin, cos) = p.tilt.sin_cos();
        let dy = cos * p.scale;
        let dz = sin * p.scale;
        let z = p.z - dz * h;
        let homography = [
            p.scale,
            -cx / FOCAL * dz,
            (1. - p.scale) * w - cx / FOCAL * z,
            0.,
            dy - cy / FOCAL * dz,
            p.y + h - dy * h - cy / FOCAL * z,
            0.,
            -dz / FOCAL,
            1. - z / FOCAL,
        ];
        Some(Placement {
            homography,
            depth: p.z,
            opacity: p.alpha,
        })
    }

    /// Keep a four-point margin inside the canvas, even at full zoom.
    pub fn fitted(&self, view: [f32; 2], size: [f32; 2]) -> Option<Placement> {
        if view.iter().any(|&v| v <= 8.) || size.iter().any(|&s| s <= 0.) {
            return None;
        }
        let mut placement = self.placement(view, size)?;
        let m = &mut placement.homography;
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for x in [0., size[0]] {
            for y in [0., size[1]] {
                let d = m[6] * x + m[7] * y + m[8];
                for i in 0..2 {
                    let a = 3 * i;
                    let v = (m[a] * x + m[a + 1] * y + m[a + 2]) / d;
                    lo[i] = lo[i].min(v);
                    hi[i] = hi[i].max(v);
                }
            }
        }
        let mut scale = 1.0_f32;
        for i in 0..2 {
            scale = scale.min((view[i] - 8.) / (hi[i] - lo[i]));
        }
        // Scale about the canvas center, then translate only as far as needed.
        for i in 0..2 {
            let offset = (view[i] * (1. - scale) / 2.).clamp(
                4. - lo[i] * scale,
                (view[i] - 4. - hi[i] * scale).max(4. - lo[i] * scale),
            );
            for j in 0..3 {
                let k = 3 * i + j;
                m[k] = m[k] * scale + m[6 + j] * offset;
            }
        }

        placement.opacity = placement.opacity.min(1.);
        Some(placement)
    }
}
