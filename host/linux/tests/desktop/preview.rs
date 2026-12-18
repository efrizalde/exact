use super::*;
use gtk4::cairo::{Context, Format, ImageSurface};

#[test]
#[ignore = "requires a GTK display"]
fn seeded_transfer_lift_preserves_visible_pixels_and_the_grab_point() {
    gtk4::init().unwrap();
    let window = Rect::new(0., 0., 200., 100.);
    let card = Rect::new(10., 10., 80., 40.);
    let point = Point::new(12.5, 21.);
    let picture = gtk4::Snapshot::new();
    picture.append_color(&gdk::RGBA::RED, &Rect::new(0., 0., 80., 40.));
    let node = picture.to_node().unwrap();
    let dark = crate::paint::Palette {
        dark: true,
        ..Default::default()
    };
    let ground = fill(LiftBackground::SecondaryGrouped, dark).unwrap();
    for role in [LiftBackground::Auto, LiftBackground::Transparent] {
        assert_eq!(fill(role, dark), None);
    }
    let render =
        |crop, shape| compose(&node, card, crop, window, point, shape, Some(ground)).unwrap();
    let crop = exposed(card, Rect::new(0., 0., 120., 20.), point).unwrap();
    assert_eq!(crop, Rect::new(10., 20., 80., 30.));
    let (icon, x, y) = render(crop, Some((-6., 200.)));
    let (width, height) = (icon.intrinsic_width(), icon.intrinsic_height());
    assert_eq!((width, height, x, y), (92, 42, 8, 7));
    for scale in [1, 2] {
        let snap = gtk4::Snapshot::new();
        icon.snapshot(&snap, (width * scale).into(), (height * scale).into());
        let mut image =
            ImageSurface::create(Format::ARgb32, width * scale, height * scale).unwrap();
        snap.to_node().unwrap().draw(&Context::new(&image).unwrap());
        let stride = image.stride();
        let data = image.data().unwrap();
        let pixel = |x: i32, y: i32| {
            let i = ((y * stride + 4 * x) * scale) as usize;
            u32::from_ne_bytes(data[i..i + 4].try_into().unwrap()).rotate_left(8)
        };
        assert_eq!(pixel(0, 41), 0);
        assert_eq!(pixel(40, 3), ground);
        assert_eq!(pixel(40, 7), 0xff00_00ff);
        assert_eq!(pixel(40, 39), ground);
    }
    let (inset, x, y) = render(card, Some((8., 0.)));
    assert_eq!((inset.intrinsic_width(), x, y), (70, 0, 3));
    for shape in [None, Some((-200., 0.)), Some((20., 0.))] {
        assert_eq!(render(card, shape).0.intrinsic_width(), 80);
    }
    let strip = Rect::new(10., 10., 6., 40.);
    assert_eq!(render(strip, Some((8., 0.))).0.intrinsic_width(), 6);
    assert!(exposed(card, Rect::new(10., 10., 25., 25.), point).is_none());
    assert!(exposed(card, card, point).is_none());
}
