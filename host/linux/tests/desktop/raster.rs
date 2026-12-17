use super::*;

#[test]
fn seeded_only_the_same_raster_and_fit_keep_the_drawing() {
    let image = || {
        Decoded::new(api::Raster {
            width: 1,
            height: 1,
            rgba: vec![0, 0, 0, 255],
        })
    };
    let mut drawn = Drawing::default();
    let mut photo = Photo {
        asset: Some(Asset::Pixels(image())),
        failed: false,
        fit: 0,
    };
    assert!(drawn.changed(&photo));
    assert!(!drawn.changed(&photo));
    photo.fit = 2;
    assert!(drawn.changed(&photo));
    photo.asset = Some(Asset::Pixels(image()));
    assert!(drawn.changed(&photo));
    assert!(!drawn.changed(&photo));
    let saved = photo.asset.take();
    assert!(drawn.changed(&photo));
    photo.failed = true;
    assert!(drawn.changed(&photo));
    photo.asset = saved;
    assert!(drawn.changed(&photo));
}

#[test]
fn seeded_source_follows_the_new_context_without_converting_again() {
    let image = Decoded::new(api::Raster {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 128, 0, 0, 255, 255],
    });
    let source = std::cell::OnceCell::new();
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 6, 1).unwrap();
    let draw = |left, scale| {
        let cr = cairo::Context::new(&surface).unwrap();
        cr.translate(left, 0.);
        cr.scale(scale, 1.);
        cr.rectangle(0., 0., 2., 1.);
        cr.clip();
        image.paint(&cr, &source).unwrap();
        cr.source()
    };
    let first = draw(0., 1.);
    let second = draw(2., 2.);
    assert_eq!(first.to_raw_none(), second.to_raw_none());
    let bytes = surface.data().unwrap();
    let pixels = bytes.as_chunks::<4>().0;
    assert_eq!(u32::from_ne_bytes(pixels[0]), 0x80800000);
    assert_eq!(u32::from_ne_bytes(pixels[1]), 0xff0000ff);
    assert_eq!(pixels[2], pixels[0]);
    assert_eq!(pixels[5], pixels[1]);
}

#[test]
fn seeded_cairo_pixels_match_the_native_conversion_at_every_alpha() {
    let rgba = (0..=255u8)
        .flat_map(|a| (0..=255u8).flat_map(move |v| [v, 255 - v, v.rotate_left(3), a]))
        .collect::<Vec<_>>();
    let original = gtk4::gdk_pixbuf::Pixbuf::from_bytes(
        &glib::Bytes::from_owned(rgba.clone()),
        gtk4::gdk_pixbuf::Colorspace::Rgb,
        true,
        8,
        256,
        256,
        1024,
    );
    let image = Decoded::new(api::Raster {
        width: 256,
        height: 256,
        rgba,
    });
    let render = |native| {
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 256, 256).unwrap();
        let cr = cairo::Context::new(&surface).unwrap();
        if native {
            cr.set_source_pixbuf(&original, 0., 0.);
            cr.paint().unwrap();
        } else {
            image.paint(&cr, &std::cell::OnceCell::new()).unwrap();
        }
        drop(cr);
        let result = surface.data().unwrap().to_vec();
        result
    };
    let expected = render(true);
    let actual = render(false);
    for (i, (a, b)) in actual
        .chunks_exact(4)
        .zip(expected.chunks_exact(4))
        .enumerate()
    {
        assert_eq!(a, b, "channel {}, alpha {}", i % 256, i / 256);
    }
}

#[test]
fn seeded_shared_pixels_are_handed_off_once_and_retired_with_the_image() {
    let mut sources = Sources::default();
    let image = Decoded::new(api::Raster {
        width: 2,
        height: 1,
        rgba: vec![255, 0, 0, 128, 0, 0, 255, 255],
    });
    let other = image.clone();
    let left = sources.for_image(&image);
    let right = sources.for_image(&other);
    assert!(Rc::ptr_eq(&left, &right));
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 3, 1).unwrap();
    let draw = |image: &Decoded, source: &Pattern, offset| {
        let cr = cairo::Context::new(&surface).unwrap();
        cr.rectangle(offset, 0., 1., 1.);
        cr.clip();
        cr.translate(offset, 0.);
        image.paint(&cr, source).unwrap();
    };
    draw(&image, &left, 0.);
    assert!(image.rgba.lock().unwrap().is_none());
    assert_eq!(image.bytes, 8);
    drop(image);
    drop(left);
    sources.retire();
    draw(&other, &right, 1.);
    drop(right);
    let again = sources.for_image(&other);
    draw(&other, &again, 2.);
    let weak = Rc::downgrade(&again);
    drop(again);
    drop(other);
    sources.retire();
    assert!(weak.upgrade().is_none());
    for pixel in surface.data().unwrap().as_chunks::<4>().0 {
        assert_eq!(u32::from_ne_bytes(*pixel), 0x80800000);
    }
}

#[test]
fn seeded_handing_pixels_to_the_window_keeps_the_session_charge() {
    let mut cache = Cache::new(api::Images::default(), mpsc::channel().0);
    for i in 0..4 {
        let state = cache.decoded(Some(api::Raster {
            width: 2048,
            height: 2048,
            rgba: vec![0; 2048 * 2048 * 4],
        }));
        let State::Ready(Asset::Pixels(image)) = &state else {
            panic!("four 16 MiB images fit");
        };
        image.rgba.lock().unwrap().take().unwrap();
        cache.current.insert(i.to_string(), state);
    }
    let more = |cache: &Cache| {
        cache.decoded(Some(api::Raster {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        }))
    };
    assert!(matches!(more(&cache), State::Failed));
    cache.current.remove("1");
    assert!(matches!(more(&cache), State::Ready(_)));
}

#[cfg(feature = "canvas-trial")]
#[test]
fn seeded_canvas_backings_keep_their_own_identity_and_pixels() {
    let image = Arc::new(api::Raster {
        width: 1,
        height: 1,
        rgba: vec![200, 0, 100, 128],
    });
    let mut drawn = Drawing::default();
    assert!(drawn.changed(&Photo::canvas(Some(image.clone()))));
    assert!(!drawn.changed(&Photo::canvas(Some(image.clone()))));
    let mut target = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1).unwrap();
    let cr = cairo::Context::new(&target).unwrap();
    paint_pixels(&cr, &Pattern::new(), 1, 1, || image.rgba.clone()).unwrap();
    drop(cr);
    assert_eq!(image.rgba, [200, 0, 100, 128]);
    assert_eq!(*target.data().unwrap(), 0x80640032u32.to_ne_bytes());
    assert!(drawn.changed(&Photo::canvas(None)));
}
