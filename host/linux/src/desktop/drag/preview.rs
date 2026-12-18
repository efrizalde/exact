//! A drag owns a frozen picture of the link, independent of the offered content.
use super::*;
use exact_core_engine::drag::LiftBackground;
use graphene::{Rect, Size};

fn fill(background: LiftBackground, palette: crate::paint::Palette) -> Option<u32> {
    use exact_scene::ColourRole;
    palette.role(match background {
        LiftBackground::Auto | LiftBackground::Transparent => return None,
        LiftBackground::Background => ColourRole::Background,
        LiftBackground::Grouped => ColourRole::GroupedBackground,
        LiftBackground::SecondaryGrouped => ColourRole::SecondaryGroupedBackground,
        LiftBackground::TertiaryGrouped => ColourRole::TertiaryGroupedBackground,
    })
}

// Keep the contiguous part containing the grab point when a later sibling
// (for example a pinned header) covers an edge of the link.
fn exposed(mut crop: Rect, above: Rect, point: Point) -> Option<Rect> {
    let Some(hide) = crop.intersection(&above) else {
        return Some(crop);
    };
    if hide.width() >= crop.width() {
        if point.y() < hide.y() {
            crop = Rect::new(crop.x(), crop.y(), crop.width(), hide.y() - crop.y());
        } else {
            let y = hide.y() + hide.height();
            crop = Rect::new(crop.x(), y, crop.width(), crop.y() + crop.height() - y);
        }
    } else if hide.height() >= crop.height() {
        if point.x() < hide.x() {
            crop = Rect::new(crop.x(), crop.y(), hide.x() - crop.x(), crop.height());
        } else {
            let x = hide.x() + hide.width();
            crop = Rect::new(x, crop.y(), crop.x() + crop.width() - x, crop.height());
        }
    } else {
        return None;
    }
    crop.contains_point(&point).then_some(crop)
}

fn visible(root: &Widget, widget: &Widget, mut crop: Rect, point: Point) -> Option<Rect> {
    let mut child = widget.clone();
    while child != *root {
        let parent = child.parent()?;
        if parent.overflow() == gtk4::Overflow::Hidden || parent.is::<gtk4::Viewport>() {
            crop = crop.intersection(&parent.compute_bounds(root)?)?;
        }
        if parent.is::<Fixed>() || parent.is::<gtk4::Overlay>() {
            for sibling in std::iter::successors(child.next_sibling(), WidgetExt::next_sibling) {
                if sibling.is_drawable() && sibling.opacity() > 0. {
                    crop = exposed(crop, sibling.compute_bounds(root)?, point)?;
                }
            }
        }
        child = parent;
    }
    crop.contains_point(&point).then_some(crop)
}

fn outline(
    bounds: Rect,
    crop: Rect,
    window: Rect,
    shape: Option<(f32, f32)>,
) -> Option<(gsk::RoundedRect, Rect)> {
    let (inset, radius) = shape
        .filter(|&(i, _)| {
            i > -window.width().max(window.height()) && 2. * i < bounds.width().min(bounds.height())
        })
        .unwrap_or_default();
    let plate = bounds.inset_r(inset, inset);
    let radius = radius.min(plate.width().min(plate.height()) / 2.);
    let mask = gsk::RoundedRect::from_rect(plate, radius);
    let pad = inset.min(0.);
    let frame = plate
        .intersection(&crop.inset_r(pad, pad))?
        .intersection(&window)?;
    Some((mask, frame))
}

type Icon = (gdk::Paintable, i32, i32);

pub(super) fn capture(
    root: &Widget,
    widget: &Widget,
    point: Point,
    lift: LiftStyle,
    palette: crate::paint::Palette,
) -> Option<Icon> {
    if !widget.is_drawable() || widget.native() != root.native() {
        return None;
    }
    let (xx, yx, xy, yy, _, _) = widget.compute_transform(root)?.to_2d()?;
    if (xx, yx, xy, yy) != (1., 0., 0., 1.) {
        return None;
    }
    let window = Rect::new(0., 0., root.width() as f32, root.height() as f32);
    let bounds = widget.compute_bounds(root)?;
    let crop = visible(root, widget, bounds.intersection(&window)?, point)?;

    // An undrawn widget can return an empty paintable with the right dimensions.
    let image = gtk4::WidgetPaintable::new(Some(widget)).current_image();
    let frozen = gtk4::Snapshot::new();
    image.snapshot(&frozen, bounds.width().into(), bounds.height().into());
    let node = frozen.to_node()?;
    let shape = if widget.display().is_composited() {
        lift.shape
    } else {
        None
    };
    compose(
        &node,
        bounds,
        crop,
        window,
        point,
        shape,
        fill(lift.background, palette),
    )
}

fn compose(
    node: &gsk::RenderNode,
    bounds: Rect,
    crop: Rect,
    window: Rect,
    point: Point,
    shape: Option<(f32, f32)>,
    color: Option<u32>,
) -> Option<Icon> {
    let ink = node
        .bounds()
        .offset_r(bounds.x(), bounds.y())
        .intersection(&crop)?;
    let (mask, clip, color) = match outline(bounds, crop, window, shape) {
        Some((mask, frame)) if mask.intersects_rect(ink) => (mask, frame, color),
        _ => (gsk::RoundedRect::from_rect(crop, 0.), crop, None),
    };
    // Positive insets may put the grab point outside the plate.
    let frame = clip
        .union(&Rect::new(point.x().floor(), point.y().floor(), 1., 1.))
        .round_extents();
    let snapshot = gtk4::Snapshot::new();
    snapshot.translate(&Point::new(-frame.x(), -frame.y()));
    snapshot.push_clip(&clip);
    snapshot.push_rounded_clip(&mask);
    if let Some(rgba) = color {
        let [r, g, b, a] = rgba.to_be_bytes().map(|c| f32::from(c) / 255.);
        snapshot.append_color(&gdk::RGBA::new(r, g, b, a), mask.bounds());
    }
    snapshot.push_clip(&crop);
    snapshot.translate(&Point::new(bounds.x(), bounds.y()));
    snapshot.append_node(node);
    snapshot.pop();
    snapshot.pop();
    snapshot.pop();
    let icon = snapshot.to_paintable(Some(&Size::new(frame.width(), frame.height())))?;
    Some((
        icon,
        (point.x() - frame.x()).floor() as i32,
        (point.y() - frame.y()).floor() as i32,
    ))
}

#[cfg(test)]
#[path = "../../../tests/desktop/preview.rs"]
mod tests;
