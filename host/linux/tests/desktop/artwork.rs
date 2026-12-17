use super::*;

fn example() -> Artwork {
    Artwork {
        base: 0x142842ff,
        lights: vec![Light {
            color: 0x3080b0ff,
            center: [0.5, 0.4],
            radius: [0.2, 0.3],
            travel: [0.25, 0.1],
            period: Duration::from_secs(4),
        }],
        duotone: Some([0x88ffccff, 0x0a241aff]),
        lines: None,
    }
}

#[test]
fn seeded_artwork_bounds_motion_and_uses_a_fixed_rest_frame() {
    let mut art = example();
    art.check().unwrap();
    let light = &mut art.lights[0];
    assert_eq!(light.position(Duration::ZERO), [0.5, 0.5]);
    assert_eq!(light.position(Duration::from_secs(1)), [0.75, 0.4]);
    assert_eq!(light.position(light.period), light.position(Duration::ZERO));
    light.travel = [0., 0.];
    assert!(!art.moving());
    for mutate in [
        |a: &mut Artwork| a.lights[0].radius[0] = f32::NAN,
        |a: &mut Artwork| a.lights[0].radius[1] = 0.,
        |a: &mut Artwork| a.lights[0].center[1] = f32::INFINITY,
        |a: &mut Artwork| a.lights[0].period = Duration::ZERO,
        |a: &mut Artwork| a.lights[0].travel[1] = -2.,
        |a: &mut Artwork| a.lights.resize(9, a.lights[0].clone()),
        |a: &mut Artwork| a.duotone.as_mut().unwrap()[1] = 0,
        |a: &mut Artwork| a.base = 0,
    ] {
        let mut invalid = example();
        mutate(&mut invalid);
        assert!(invalid.check().is_err());
    }
}

#[gtk4::test]
#[ignore = "requires a GTK display"]
fn seeded_artwork_filters_live_children_and_stops_at_unmap() {
    let stage = container().downcast::<Stage>().unwrap();
    let area = DrawingArea::new();
    area.set_size_request(24, 24);
    stage.put(&area, 4., 4.);
    let window = Window::new();
    window.set_default_size(100, 60);
    window.set_child(Some(&stage));
    let settings = stage.settings();
    let prior = settings.is_gtk_enable_animations();
    settings.set_gtk_enable_animations(true);
    stage.commit(Some(example()));
    assert!(stage.imp().tick.borrow().is_none());
    window.present();
    assert!(stage.imp().tick.borrow().is_some());
    stage.allocate(100, 60, -1, None);
    let capture = |value: f64| {
        area.set_draw_func(move |_, cr, _, _| {
            cr.set_source_rgb(value, value, value);
            cr.paint().unwrap();
        });
        let out = gtk4::Snapshot::new();
        stage.imp().snapshot(&out);
        let mut image = cairo::ImageSurface::create(cairo::Format::ARgb32, 100, 60).unwrap();
        out.to_node()
            .unwrap()
            .draw(&cairo::Context::new(&image).unwrap());
        let mut pixel = |x: usize, y: usize| {
            let i: usize = (y * 100 + x) * 4;
            u32::from_ne_bytes(image.data().unwrap()[i..i + 4].try_into().unwrap())
        };
        assert_eq!(pixel(90, 55), 0xff142842);
        pixel(12, 12)
    };
    assert_eq!(capture(0.), 0xff88ffcc);
    assert_eq!(capture(1.), 0xff0a241a);
    assert_eq!(
        stage.pick(12., 12., gtk4::PickFlags::DEFAULT),
        Some(area.upcast())
    );
    stage.imp().elapsed.set(Duration::from_secs(1));
    settings.set_gtk_enable_animations(false);
    assert!(stage.imp().tick.borrow().is_none());
    assert_eq!(stage.imp().elapsed.get(), Duration::ZERO);
    settings.set_gtk_enable_animations(true);
    assert!(stage.imp().tick.borrow().is_some());
    window.set_visible(false);
    assert!(stage.imp().tick.borrow().is_none());
    assert!(stage.imp().signals.borrow().is_none());
    stage.commit(None);
    window.present();
    assert!(stage.imp().tick.borrow().is_none());
    window.close();
    settings.set_gtk_enable_animations(prior);
}
