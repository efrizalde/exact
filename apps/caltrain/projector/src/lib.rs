//! Linux drawing surfaces for the timetable (LLP 1231.000 D30).

mod stack;

use exact_core_engine::CanvasBinding;
use exact_data_seam::Value;
use exact_linux::desktop::canvas::{Artwork, Compositor, Light, Motion, Placement, Projector};
use stack::{Card, Focus};
use std::time::Duration;

pub struct Projection;

impl Projector<Motion> for Projection {
    fn surface(&self) -> (&str, usize) {
        ("stack", 4)
    }

    fn project(
        &self,
        binding: &CanvasBinding,
        canvas: &exact_scene::Item,
        children: &[&exact_scene::Item],
    ) -> Result<Vec<Motion>, String> {
        let [Value::List(board), Value::Option(focus), Value::Bool(open), Value::Number(now)] =
            binding.values.as_slice()
        else {
            return Err("Expected departures, selection, deck state and time.".into());
        };
        if board.len() != children.len() {
            return Err("Expected one card per departure.".into());
        }
        let focus = focus
            .as_deref()
            .map(|id| id.as_str().ok_or("Expected a focused train ID."))
            .transpose()?;
        let open = *open;
        let now = *now;
        let view = [canvas.node.width, canvas.node.height];
        let mut motions = Vec::new();
        let mut shown = 0;
        for (index, (row, child)) in board.iter().zip(children).enumerate() {
            let Value::Record(fields) = row else {
                return Err("Expected a departure record.".into());
            };
            let [id, _, _, _, Value::Number(at)] = &fields[..] else {
                return Err("Expected a departure with a departure time.".into());
            };
            let id = id.as_str().ok_or("Expected a departure ID.")?;
            let slot = if *at < now {
                None
            } else {
                shown += 1;
                Some(shown - 1)
            };
            let selection = match focus {
                None => Focus::None,
                Some(f) if f == id => Focus::This,
                Some(_) => Focus::Other,
            };
            let size = [child.node.width, child.node.height];
            let mut first = true;
            motions.push(Motion::new(move |state: &mut Option<Card>, dt| {
                let card = state.get_or_insert_with(|| Card::new(index));
                if first {
                    card.retarget(slot, size[1], open, selection);
                    first = false;
                }
                let moving = card.advance(dt.unwrap_or(Duration::from_secs(2)));
                let placement = card.fitted(view, size).map(|p| Placement {
                    depth: p.depth,
                    opacity: p.opacity,
                    homography: p.homography,
                });
                (placement, moving)
            }));
        }
        Ok(motions)
    }
}

pub struct Composition;

impl Compositor for Composition {
    fn surface(&self) -> (&str, usize) {
        ("glass", 2)
    }

    fn compose(&self, binding: &CanvasBinding) -> Result<Artwork, String> {
        let [material, station] = binding.values.as_slice() else {
            return Err("Expected a material and a station.".into());
        };
        let stop = station.as_str().ok_or("Missing station identifier.")?;
        let x = (stop
            .bytes()
            .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)))
            % 23) as f32
            / 22.;
        let glow = |color, center, radius, travel, seconds| Light {
            color,
            center,
            radius,
            travel,
            period: Duration::from_secs(seconds),
        };
        Ok(match material.as_str() {
            Some("glass") => Artwork {
                base: 0x060e2aff,
                lights: vec![
                    glow(0x0b497acc, [0.26, 0.6], [0.93, 0.75], [0.08, 0.06], 17),
                    glow(0x3834b9bb, [0.95, 0.37], [0.77, 0.65], [-0.11, 0.12], 12),
                    glow(
                        0x03b6b66e,
                        [0.12 + x * 0.6, 0.27],
                        [0.55, 0.21],
                        [0.24, 0.17],
                        8,
                    ),
                    glow(0x9185ff73, [0.5, 0.96], [0.9, 0.29], [-0.22, 0.13], 11),
                    glow(0x4edab17a, [0.97, 0.74], [0.55, 0.21], [-0.11, 0.14], 9),
                ],
                duotone: None,
                lines: None,
            },
            Some("ink") => Artwork {
                base: 0xf4e7ceff,
                lights: vec![
                    glow(0xfffbf1ff, [x, 0.38], [1.1, 0.76], [0., 0.], 1),
                    glow(0xc7a56854, [0.7, 0.99], [0.8, 0.56], [0., 0.], 1),
                ],
                duotone: None,
                lines: None,
            },
            Some("crt") => Artwork {
                base: 0x031816ff,
                lights: vec![glow(0x1cb7744a, [0.5, 0.4], [0.9, 0.04], [0., 0.6], 7)],
                duotone: Some([0x8affb1ff, 0x031815ff]),
                lines: Some(0x0018102c),
            },
            _ => return Err("Expected glass, ink or crt.".into()),
        })
    }
}
