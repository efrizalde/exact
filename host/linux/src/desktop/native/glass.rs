//! GTK side of the backdrop comparison in LLP 1185.003 E1.
use super::*;
use graphene::{Rect, Size};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Surface {
    #[default]
    Plain,
    Section(u32),
    Heading(Option<[f32; 4]>),
}

impl Surface {
    fn of(c: &Control) -> Self {
        let corners = c.background.map_or([0.; 4], |p| {
            [
                p.top_left_x,
                p.top_right_x,
                p.bottom_right_x,
                p.bottom_left_x,
            ]
        });
        if c.sticky.is_some() {
            let translucent = c.material.is_some_and(|fill| matches!(fill & 255, 1..=254));
            let covered = c.background.is_some_and(|p| p.background_light & 255 != 0);
            return Self::Heading(
                (translucent && !covered && c.meta.opacity == 1.).then_some(corners),
            );
        }
        if let Some(p) = c.background {
            if p.background_light & 255 == 255
                && corners == [0.; 4]
                && p.top + p.right + p.bottom + p.left == 0.
                && c.material.is_none()
            {
                return Self::Section(p.background_light);
            }
        }
        Self::Plain
    }
}

pub(super) fn apply(group: &Group, c: &Control) {
    let surface = Surface::of(c);
    if group.imp().surface.replace(surface) != surface {
        group.queue_draw();
    }
}

// Exclude other headings, nested sections with children and external surfaces.
fn row(w: &Widget) -> bool {
    if let Some(group) = w.downcast_ref::<Group>() {
        return group.first_child().is_none()
            && !matches!(group.imp().surface.get(), Surface::Heading(_));
    }
    w.is::<Label>()
        || w.is::<Entry>()
        || w.downcast_ref::<ScrolledWindow>()
            .and_then(|port| port.child())
            .is_some_and(|w| w.is::<TextView>())
}

pub(super) fn snapshot(owner: &Group, frame: &gtk4::Snapshot) -> Option<()> {
    let Surface::Section(base) = owner.imp().surface.get() else {
        return None;
    };
    let header = owner.last_child()?.downcast::<Group>().ok()?;
    let Surface::Heading(Some(corners)) = header.imp().surface.get() else {
        return None;
    };
    if !header.should_layout()
        || !header.is_child_visible()
        || header.opacity() != 1.
        || owner.child_transform(&header).is_some_and(|t| {
            !matches!(
                t.category(),
                gsk::TransformCategory::_2dTranslate | gsk::TransformCategory::Identity
            )
        })
    {
        return None;
    }
    let bounds = header.compute_bounds(owner)?;
    let rows = gtk4::Snapshot::new();
    let mut child = owner.first_child()?;
    let mut eligible = true;
    while child != header {
        if child.should_layout() {
            eligible = eligible && row(&child);
            owner.snapshot_child(&child, &rows);
        }
        child = child.next_sibling()?;
    }
    if let Some(node) = rows.to_node() {
        frame.append_node(&node);
        if eligible {
            wash(frame, &node, base, bounds, corners, owner.scale_factor());
        }
    }
    owner.snapshot_child(&header, frame);
    Some(())
}

fn wash(
    frame: &gtk4::Snapshot,
    rows: &gsk::RenderNode,
    base: u32,
    bounds: Rect,
    corners: [f32; 4],
    scale: i32,
) {
    const RADIUS: f32 = 8.;
    let sample = bounds.inset_r(-2. * RADIUS, -2. * RADIUS);
    let pixels = sample.width() * sample.height() * (scale as f32).powi(2);
    if pixels > 524_288. || rows.bounds().intersection(&bounds).is_none() {
        return;
    }
    let [tl, tr, br, bl] = corners.map(|r| Size::new(r, r));
    let mut shape = gsk::RoundedRect::new(bounds, tl, tr, br, bl);
    shape.normalize();
    frame.push_rounded_clip(&shape);
    // Blurred glyphs alone would still show the sharp glyphs underneath.
    let [r, g, b, a] = base.to_be_bytes().map(|v| f32::from(v) / 255.);
    frame.append_color(&gdk::RGBA::new(r, g, b, a), &bounds);
    frame.push_blur(RADIUS.into());
    frame.push_clip(&sample);
    frame.append_node(rows);
    frame.pop();
    frame.pop();
    frame.pop();
}
