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
    let source = Pattern::default();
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
            image.paint(&cr, &Pattern::default()).unwrap();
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
    assert!(image.pixels.lock().unwrap().is_none());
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
        let state = cache.decoded(Some(Decoded::new(api::Raster {
            width: 2048,
            height: 2048,
            rgba: vec![0; 2048 * 2048 * 4],
        })));
        let State::Ready(Asset::Pixels(image)) = &state else {
            panic!("four 16 MiB images fit");
        };
        image.pixels.lock().unwrap().take().unwrap();
        cache.current.insert(i.to_string(), state);
    }
    let more = |cache: &Cache| {
        cache.decoded(Some(Decoded::new(api::Raster {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        })))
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
    paint_pixels(&cr, &Pattern::default(), 1, 1, || {
        prepare(image.rgba.clone())
    })
    .unwrap();
    drop(cr);
    assert_eq!(image.rgba, [200, 0, 100, 128]);
    assert_eq!(*target.data().unwrap(), 0x80640032u32.to_ne_bytes());
    assert!(drawn.changed(&Photo::canvas(None)));
}

#[test]
fn seeded_equal_files_share_pixels_but_keep_their_sources() {
    let plan = contract::compile(
        r#"component App:
  state ready = false
  action loaded:
    ready = true
  view:
    column:
      image "assets/a.png" width=20 height=20 load=loaded
      image "assets/b.png" width=30 height=30 load=loaded
      image "assets/c.png" width=40 height=40 load=loaded
"#,
    )
    .unwrap();
    let mut host: crate::Host =
        crate::Host::boot_product(plan, "/", (), (), (360, 240), api::desktop_links()).unwrap();
    host.frame().unwrap();
    let rows = host.engine.image_and_vector_rows().unwrap().0;
    let scene = host.snapshot();
    let mut inputs = api::Images::default();
    for row in &rows {
        let mut bytes = Vec::new();
        let mut writer = png::Encoder::new(&mut bytes, 1, 1).write_header().unwrap();
        writer
            .write_image_data(&[u8::from(row.source == "assets/c.png")])
            .unwrap();
        writer.finish().unwrap();
        inputs.files.insert(row.source.clone(), bytes);
    }
    let mut cache = Cache::new(inputs, mpsc::channel().0);
    let (photos, sizes) = cache.resolve(&(), scene, &rows, 16.);
    let pixels = |i: usize| {
        let Some(Asset::Pixels(image)) = &photos[&rows[i].node].asset else {
            panic!("missing image")
        };
        image
    };
    assert!(Arc::ptr_eq(pixels(0), pixels(1)));
    assert!(!Arc::ptr_eq(pixels(0), pixels(2)));
    let changes = cache.outcomes(scene, &rows, &HashMap::new());
    assert_eq!(changes.len(), 3);
    assert_eq!(sizes.len(), 3);
    for ((change, size), row) in changes.iter().zip(sizes).zip(&rows) {
        assert!(change.loaded);
        assert_eq!(change.row.source, row.source);
        assert_eq!(size.source, row.source);
    }
    let (next, _) = cache.resolve(&(), scene, &rows[1..2], 16.);
    let Some(Asset::Pixels(remaining)) = &next[&rows[1].node].asset else {
        panic!("missing alias")
    };
    assert!(Arc::ptr_eq(pixels(0), remaining));
}

#[test]
fn seeded_thumbnail_matches_a_single_padded_draw_across_the_filter_threshold() {
    for (width, height, w, h) in [
        (128, 128, 31, 32),
        (128, 128, 32, 32),
        (512, 512, 64, 64),
        (513, 447, 113, 79),
        (983, 814, 93, 150),
        (528, 576, 132, 144),
        (256, 1088, 1, 68),
    ] {
        let image = Decoded::new(api::Raster {
            width,
            height,
            rgba: (0..width * height)
                .flat_map(|i| i.wrapping_mul(2654435761).to_le_bytes())
                .collect(),
        });
        let pattern = Pattern::default();
        let mut expected = ImageSurface::create(cairo::Format::ARgb32, w, h).unwrap();
        let cr = cairo::Context::new(&expected).unwrap();
        cr.scale(
            f64::from(w) / f64::from(width),
            f64::from(h) / f64::from(height),
        );
        let source = image.paint(&cr, &pattern).unwrap();
        drop(cr);
        let mut reduced = image.reduce(&pattern, w, h).unwrap();
        assert_eq!(source.extend(), cairo::Extend::Pad);
        let expected = expected.data().unwrap();
        let actual = reduced.data().unwrap();
        assert!(
            expected[..] == actual[..],
            "{width} × {height} to {w} × {h}"
        );
    }
}

#[test]
fn seeded_thumbnail_reuses_only_an_exact_reduction_of_shared_pixels() {
    thumbnail(true);
}

#[test]
fn seeded_thumbnail_keeps_the_original_for_a_single_view_resize() {
    thumbnail(false);
}

fn thumbnail(shared: bool) {
    let image = Decoded::new(api::Raster {
        width: 48,
        height: 32,
        rgba: (0..48 * 32)
            .flat_map(|i| [i as u8, 117, 213, (i / 7) as u8])
            .collect(),
    });
    let mut sources = Sources::default();
    let pattern = sources.for_image(&image);
    let size = (8, 6);
    let full = [0., 0., 8., 6.];
    let mut actual = cairo::ImageSurface::create(cairo::Format::ARgb32, 8, 6).unwrap();
    let cr = cairo::Context::new(&actual).unwrap();
    let other = shared.then(|| sources.for_image(&image));
    assert!(!image.thumbnail(&pattern, &cr, size, [0., -1., 8., 8.]));
    assert!(!image.thumbnail(&pattern, &cr, (16, 6), [0., 0., 16., 6.]));
    cr.scale(2., 2.);
    assert!(!image.thumbnail(&pattern, &cr, size, full));
    cr.identity_matrix();
    actual.set_device_scale(2., 2.);
    assert!(!image.thumbnail(&pattern, &cr, size, full));
    actual.set_device_scale(1., 1.);
    assert!(pattern.small.get().is_none());
    assert!(image.thumbnail(&pattern, &cr, size, full));
    let first = pattern.small.get().unwrap().as_ref().unwrap().to_raw_none();
    let original = || {
        pattern
            .original
            .get()
            .unwrap()
            .as_ref()
            .unwrap()
            .to_raw_none()
    };
    let before = original();
    let other = other.as_ref().unwrap_or(&pattern);
    // The first 48 pixels leave room for 48 more.
    assert!(!image.thumbnail(other, &cr, (9, 6), [0., 0., 9., 6.]));
    let mut smaller = ImageSurface::create(cairo::Format::ARgb32, 6, 8).unwrap();
    let resized = cairo::Context::new(&smaller).unwrap();
    assert!(image.thumbnail(other, &resized, (6, 8), [0., 0., 6., 8.]));
    let second = other.preview.take().unwrap();
    assert_eq!((second.width(), second.height()), (6, 8));
    let pointer = second.to_raw_none();
    other.preview.set(Some(second));
    assert!(!image.thumbnail(other, &cr, (7, 6), [0., 0., 7., 6.]));
    resized.set_operator(cairo::Operator::Source);
    assert!(image.thumbnail(other, &resized, (6, 8), [0., 0., 6., 8.]));
    drop(resized);
    assert_eq!(other.preview.take().unwrap().to_raw_none(), pointer);
    cr.set_operator(cairo::Operator::Source);
    assert!(image.thumbnail(other, &cr, size, full));
    assert_eq!(
        first,
        other.small.get().unwrap().as_ref().unwrap().to_raw_none()
    );
    drop(cr);

    for target in [&mut actual, &mut smaller] {
        let (w, h) = (target.width(), target.height());
        let mut direct = ImageSurface::create(cairo::Format::ARgb32, w, h).unwrap();
        let cr = cairo::Context::new(&direct).unwrap();
        cr.scale(f64::from(w) / 48., f64::from(h) / 32.);
        image.paint(&cr, &pattern).unwrap();
        assert_eq!(original(), before);
        drop(cr);
        assert_eq!(&*target.data().unwrap(), &*direct.data().unwrap());
    }
}

#[test]
fn seeded_installed_pixels_reach_the_window_in_native_order() {
    use png::ColorType::*;
    for (color, bytes, expected) in [
        (Rgb, &[17, 31, 89][..], 0xff111f59u32),
        (Rgba, &[200, 0, 100, 128], 0x80640032),
        (Grayscale, &[41], 0xff292929),
        (GrayscaleAlpha, &[200, 128], 0x80646464),
    ] {
        let mut data = Vec::new();
        let mut encoder = png::Encoder::new(&mut data, 1, 2);
        encoder.set_color(color);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&bytes.repeat(2)).unwrap();
        writer.finish().unwrap();
        let mut inputs = api::Images::default();
        let path = "assets/a.png";
        inputs.files.insert(path.into(), data.clone());
        let mut cache = Cache::new(inputs, mpsc::channel().0);
        cache.start(&(), path, &mut None);
        let State::Ready(Asset::Pixels(image)) = &cache.current[path] else {
            panic!("missing {color:?}")
        };
        let native = expected.to_ne_bytes().repeat(2);
        assert_eq!(
            image.pixels.lock().unwrap().as_ref(),
            Some(&native),
            "{color:?}"
        );
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 2).unwrap();
        image
            .paint(&cairo::Context::new(&surface).unwrap(), &Pattern::default())
            .unwrap();
        assert_eq!(&surface.data().unwrap()[..], native);
        cache.current.clear();
        data.truncate(data.len() - 12);
        cache.opening.inputs.files.insert(path.into(), data);
        cache.start(&(), path, &mut None);
        assert!(matches!(cache.current[path], State::Failed));
    }
}

#[test]
fn seeded_conditional_thumbnails_release_full_pixels_and_restore_each_source() {
    let dir = tempfile::tempdir().unwrap();
    let assets = dir.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    for (file, blue) in [("a.png", 54), ("b.png", 190)] {
        let mut encoder =
            png::Encoder::new(std::fs::File::create(assets.join(file)).unwrap(), 512, 512);
        encoder.set_color(png::ColorType::Rgb);
        let mut writer = encoder.write_header().unwrap();
        let rgb: Vec<u8> = (0..512 * 512)
            .flat_map(|i| [i as u8, (i / 512) as u8, blue])
            .collect();
        writer.write_image_data(&rgb).unwrap();
        writer.finish().unwrap();
    }
    let plan = contract::compile(
        r#"component App:
  state on = false
  action change:
    on = !on
  view:
    column:
      button "Change" press=change testId="change"
      if on:
        image "assets/a.png" width=96 height=96
        image "assets/b.png" width=80 height=80
"#,
    )
    .unwrap();
    let app = api::describe(dir.path(), &plan, false).unwrap();
    let bundle = api::encode(&app, &plan).unwrap();
    for scale in [1, 2] {
        let (app, plan) = api::open_window::<false, false>(&bundle).unwrap();
        let original = &app.images.files["assets/a.png"];
        let rgb = &Arc::new(original.clone());
        let truncated = &Arc::new(rgb[..rgb.len() - 12].to_vec());
        let mut scratch = None;
        assert!(Decoded::conditional(truncated, (96, 96), &mut scratch).is_none());
        assert!(Decoded::conditional(rgb, (96, 80), &mut scratch).is_none());
        assert!(Decoded::conditional(rgb, (129, 129), &mut scratch).is_none());
        assert!(Decoded::conditional(rgb, (96, 96), &mut scratch).is_some());
        drop(scratch);
        let opening = Opening::prepare(app.images, &plan, scale);
        assert!(opening.items.is_empty());
        let mut cache = Cache::new(opening, mpsc::channel().0);
        let mut host: crate::Host =
            crate::Host::boot_product(plan, "/", (), (), (360, 480), api::desktop_links()).unwrap();
        for show in [false, true, false, true] {
            host.frame().unwrap();
            let rows = host.engine.image_and_vector_rows().unwrap().0;
            let (_, sizes) = cache.resolve(&(), host.snapshot(), &rows, 16.);
            assert_eq!(sizes.len(), if show { 2 } else { 0 });
            assert_eq!(cache.current.len(), sizes.len());
            for (path, n) in [("assets/a.png", 96), ("assets/b.png", 80)] {
                let file = cache
                    .opening
                    .conditional
                    .get(path)
                    .map(|(_, data)| data.as_ref())
                    .unwrap_or_else(|| &cache.opening.inputs.files[path]);
                if !show {
                    continue;
                }
                let State::Ready(Asset::Pixels(image)) = &cache.current[path] else {
                    panic!("expected decoded pixels");
                };
                assert_eq!(
                    (image.width, image.height, image.bytes),
                    (512, 512, 512 * 512 * 4)
                );
                let pattern = image.pattern();
                let prepared = scale == 1 && !cfg!(feature = "commands");
                let preview = pattern.preview.take();
                assert_eq!(preview.is_some(), prepared);
                if let Some(surface) = preview {
                    assert!(std::ptr::eq(image.encoded.as_deref().unwrap(), file));
                    let reference = Decoded::new(api::png(file).unwrap());
                    let expected = reference.reduce(&Pattern::default(), n, n).unwrap();
                    assert_eq!(
                        surface.take_data().unwrap().as_ref(),
                        expected.take_data().unwrap().as_ref()
                    );
                }
                let target = ImageSurface::create(Format::ARgb32, 512, 512).unwrap();
                let cr = Context::new(&target).unwrap();
                image.paint(&cr, &pattern).unwrap();
                drop(cr);
                let expected = prepare(api::png(file).unwrap().rgba);
                target
                    .with_data(|pixels| assert_eq!(pixels, expected))
                    .unwrap();
            }
            host.press(host.find("change").unwrap()).unwrap();
        }
    }
}

#[test]
fn seeded_opening_paints_a_single_thumbnail_and_restores_the_exact_original() {
    let dir = tempfile::tempdir().unwrap();
    let assets = dir.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    let path = "assets/a.png";
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, 512, 512);
    encoder.set_color(png::ColorType::Rgba);
    let mut writer = encoder.write_header().unwrap();
    let rgba: Vec<u8> = (0..512 * 512)
        .flat_map(|i| [i as u8, (i / 13) as u8, 32, (i / 37) as u8])
        .collect();
    writer.write_image_data(&rgba).unwrap();
    writer.finish().unwrap();
    std::fs::write(assets.join("a.png"), &bytes).unwrap();
    std::fs::write(assets.join("copy.png"), &bytes).unwrap();
    let open = |suffix: &str| {
        let text = format!(
            r#"component App:
  state on = false
  action change:
    on = !on
  view:
    column:
      button "Change" press=change
      image "assets/a.png" width=96 height=96{suffix}
"#
        );
        let plan = contract::compile(&text).unwrap();
        let package = api::describe(dir.path(), &plan, false).unwrap();
        let bundle = api::encode(&package, &plan).unwrap();
        let (package, plan) = api::open_window::<false, false>(&bundle).unwrap();
        Opening::prepare(package.images, &plan, 1)
    };
    for suffix in [
        " min-width=0 flex-shrink=1",
        "\n      image \"assets/a.png\" width=80 height=80",
        "\n      image \"assets/copy.png\" width=80 height=80",
        "\n      image (on ? \"assets/copy.png\" : \"assets/a.png\") width=80 height=80",
    ] {
        let opening = open(suffix);
        assert_eq!(opening.items.len(), 1, "{suffix}");
        assert_eq!(opening.inputs.files.len(), 1, "{suffix}");
        assert!(
            opening.items[path].pattern().original.get().is_some(),
            "{suffix}"
        );
    }
    // A first frame can skip the prepared node entirely.
    let mut late = Cache::new(open(""), mpsc::channel().0);
    late.opening.items.clear();
    late.opening.inputs.finish_initial();
    late.start(&(), path, &mut None);
    assert!(matches!(late.current[path], State::Ready(Asset::Pixels(_))));

    let mut cache = Cache::new(open(""), mpsc::channel().0);
    let checked = cache.opening.inputs.files[path].as_ptr();
    cache.start(&(), path, &mut None);
    let State::Ready(Asset::Pixels(image)) = &cache.current[path] else {
        panic!("expected a prepared picture");
    };
    if !cfg!(feature = "commands") {
        let original = image.pixels.lock().unwrap();
        assert_eq!(original.as_ref().unwrap().as_ptr(), checked);
        assert!(!cache.opening.inputs.files.contains_key(path));
    }
    let pattern = image.pattern();
    let target = ImageSurface::create(Format::ARgb32, 512, 512).unwrap();
    let cr = Context::new(&target).unwrap();
    assert!(image.thumbnail(&pattern, &cr, (96, 96), [0., 0., 96., 96.]));
    assert_eq!(pattern.original.get().is_some(), cfg!(feature = "commands"));
    assert_eq!(image.bytes, rgba.len());
    cr.set_operator(cairo::Operator::Source);
    image.paint(&cr, &pattern).unwrap();
    drop(cr);
    let expected = prepare(rgba);
    target
        .with_data(|pixels| assert_eq!(pixels, expected))
        .unwrap();
}

#[test]
fn seeded_opening_paints_only_checked_fixed_images_at_unit_scale() {
    let dir = tempfile::tempdir().unwrap();
    let assets = dir.path().join("assets");
    std::fs::create_dir(&assets).unwrap();
    for (n, name) in ["a", "b", "c", "d"].iter().enumerate() {
        let file = std::fs::File::create(assets.join(format!("{name}.png"))).unwrap();
        let mut encoder = png::Encoder::new(file, 512, 512);
        encoder.set_color(png::ColorType::Rgba);
        let mut writer = encoder.write_header().unwrap();
        let pixels: Vec<u8> = (0..512 * 512)
            .flat_map(|i| [i as u8, (i / 13) as u8, n as u8, (i / 37) as u8])
            .collect();
        writer.write_image_data(&pixels).unwrap();
        writer.finish().unwrap();
    }
    let plan = contract::compile(
        r#"component App:
  state on = false
  view:
    column:
      image "assets/a.png" width=96 height=96
      image "assets/b.png" width=(on ? 88 : 96) height=96
      image "assets/c.png" width=129 height=129
      if on:
        image "assets/d.png" width=96 height=96
"#,
    )
    .unwrap();
    let mut app = api::describe(dir.path(), &plan, false).unwrap();
    let bytes = api::encode(&app, &plan).unwrap();
    let open = |scale| {
        let (app, plan) = api::open_window::<false, false>(&bytes).unwrap();
        Opening::prepare(app.images, &plan, scale)
    };
    assert!(open(2).items.is_empty());
    assert!(Opening::prepare(app.images.clone(), &plan, 1)
        .items
        .is_empty());
    let fixed = contract::compile(
        r#"component App:
  state on = false
  action change:
    on = !on
  view:
    column:
      button "Change" press=change testId="change"
      column display=(on ? "none" : "flex"):
        image "assets/a.png" width=96 height=96
      image "assets/b.png" width=(on ? 192 : 96) height=96
      image (on ? "assets/c.png" : "assets/d.png") width=96 height=96
"#,
    )
    .unwrap();
    let fixed_bytes = api::encode(&app, &fixed).unwrap();
    for scale in [1, 2] {
        let (app, plan) = api::open_window::<false, false>(&fixed_bytes).unwrap();
        let opening = Opening::prepare(app.images, &plan, scale);
        let mut cache = Cache::new(opening, mpsc::channel().0);
        let mut host: crate::Host =
            crate::Host::boot_product(plan, "/", (), (), (360, 480), api::desktop_links()).unwrap();
        for active in [false, true, false] {
            host.frame().unwrap();
            let rows = host.engine.image_and_vector_rows().unwrap().0;
            let (_, sizes) = cache.resolve(&(), host.snapshot(), &rows, 16.);
            assert_eq!(sizes.len(), 3);
            let changing = if active {
                "assets/c.png"
            } else {
                "assets/d.png"
            };
            assert!(sizes.iter().any(|size| size.source == changing));
            for path in ["assets/a.png", "assets/b.png"] {
                assert_eq!(
                    cache.opening.inputs.files.contains_key(path),
                    cfg!(feature = "commands")
                );
            }
            for path in ["assets/c.png", "assets/d.png"] {
                assert!(cache.opening.inputs.files.contains_key(path));
            }
            host.press(host.find("change").unwrap()).unwrap();
        }
    }
    let original_bytes = app.images.files.remove("assets/a.png").unwrap();
    for size in [96, 80, 88] {
        let opening = open(1);
        assert_eq!(opening.items.len(), 1);
        let mut cache = Cache::new(opening, mpsc::channel().0);
        let path = "assets/a.png";
        cache.start(&(), path, &mut None);
        assert!(cache.opening.items.is_empty());
        assert!(cache.opening.inputs.files.contains_key(path));
        let State::Ready(Asset::Pixels(prepared)) = &cache.current[path] else {
            panic!("missing checked image");
        };
        let source = Sources::default().for_image(prepared);
        let preview = source.preview.take().unwrap();
        assert_eq!((preview.width(), preview.height()), (96, 96));
        let first = preview.to_raw_none();
        source.preview.replace(Some(preview));
        let paint = |image: &Decoded, pattern: &Pattern, n| {
            let mut target = cairo::ImageSurface::create(cairo::Format::ARgb32, n, n).unwrap();
            let cr = cairo::Context::new(&target).unwrap();
            let bounds = [0., 0., n as f64, n as f64];
            if !image.thumbnail(pattern, &cr, (n, n), bounds) {
                cr.scale(n as f64 / 512., n as f64 / 512.);
                image.paint(&cr, pattern).unwrap();
            }
            drop(cr);
            let pixels = target.data().unwrap().to_vec();
            pixels
        };
        let reference = Decoded::new(api::png(&original_bytes).unwrap());
        let original = Sources::default().for_image(&reference);
        for n in [size, 192] {
            assert_eq!(paint(prepared, &source, n), paint(&reference, &original, n));
        }
        let small = source.small.get().unwrap().as_ref().unwrap();
        assert_eq!(small.width(), size);
        if size == 96 {
            assert_eq!(small.to_raw_none(), first);
        } else if size == 80 {
            let preview = source.preview.take().unwrap();
            assert_eq!(preview.to_raw_none(), first);
            source.preview.set(Some(preview));
        } else {
            // The two reductions together would exceed one sixteenth of 512 x 512.
            assert!(source.preview.take().is_none());
            continue;
        }
        let target = cairo::ImageSurface::create(cairo::Format::ARgb32, 96, 96).unwrap();
        let cr = cairo::Context::new(&target).unwrap();
        assert!(prepared.thumbnail(&source, &cr, (96, 96), [0., 0., 96., 96.]));
        assert_eq!(
            paint(prepared, &source, 96),
            paint(&reference, &original, 96)
        );
    }
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_files_ignore_retired_decodes_even_for_reused_handles() {
    let (send, _events) = std::sync::mpsc::channel();
    let mut cache = Cache::new(api::Images::default(), send);
    let url = "app:/tmp/picked/test/0".to_string();
    cache.current.insert(url.clone(), State::Pending(1));
    cache.displayed.insert((1, 0), url.clone());
    cache.pending = 1;
    cache.serial = 1;
    cache.revoke();
    assert_eq!(cache.serial, 1);
    assert!(cache.displayed.is_empty());
    assert!(cache.current.is_empty());
    cache.start(&(), &url, &mut None);
    assert!(matches!(cache.current[&url], State::Failed));
    cache.current.insert(url.clone(), State::Pending(2));
    cache.pending += 1;
    cache.finish(url.clone(), 1, None);
    assert_eq!(cache.pending, 1);
    assert!(matches!(cache.current[&url], State::Pending(2)));
    cache.finish(url.clone(), 2, None);
    assert_eq!(cache.pending, 0);
    assert!(matches!(cache.current[&url], State::Failed));
}

#[cfg(all(feature = "account", feature = "commands"))]
impl Photo {
    pub(in crate::desktop) fn ready(&self) -> bool {
        self.asset.is_some()
    }
}

#[test]
fn seeded_checked_pngs_expand_opaque_pixels_in_window_order() {
    use png::ColorType::{Rgb, Rgba};
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    let paths = ["assets/opaque.png", "assets/alpha.png"];
    let samples = [[17, 31, 89, 255], [200, 0, 100, 128]];
    for (i, path) in paths.iter().enumerate() {
        let file = std::fs::File::create(dir.path().join(path)).unwrap();
        let mut encoder = png::Encoder::new(file, 512, 512);
        encoder.set_color([Rgb, Rgba][i]);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&samples[i][..3 + i].repeat(512 * 512))
            .unwrap();
        writer.finish().unwrap();
    }
    for (view, visible) in [
        (r#"image "assets/opaque.png" width=96 height=96"#, true),
        ("if on:\n        image \"assets/opaque.png\"", false),
    ] {
        let plan = contract::compile(&format!(
            "component App:\n  state on = false\n  view:\n    column:\n      {view}\n"
        ))
        .unwrap();
        let app = api::describe(dir.path(), &plan, false).unwrap();
        let bytes = api::encode(&app, &plan).unwrap();
        let (app, _) = api::open_window::<false, false>(&bytes).unwrap();
        let mut images = app.images;
        assert_eq!(images.take_initial(paths[0]).is_some(), visible);
    }
    let plan = contract::compile(
        r#"component App:
  view:
    column:
      image "assets/opaque.png" width=96 height=96
      image "assets/alpha.png" width=96 height=96
"#,
    )
    .unwrap();
    let app = api::describe(dir.path(), &plan, false).unwrap();
    let bytes = api::encode(&app, &plan).unwrap();
    let (app, _) = api::open_window::<false, false>(&bytes).unwrap();
    let mut images = app.images;
    for (i, path) in paths.iter().enumerate() {
        let mut copy = images.clone();
        assert!(copy.take_initial(path).unwrap().rgba == samples[i].repeat(512 * 512));
        let mut changed = images.clone();
        changed.files.get_mut(*path).unwrap()[34] ^= 1;
        assert!(changed.take_initial_pixels(path, None, prepare).is_none());
        assert!(images
            .take_initial_pixels(path, Some((256, 256)), prepare)
            .is_none());
        let mut converted = false;
        let (w, h, data) = images
            .take_initial_pixels(path, Some((96, 96)), |rgba| {
                converted = true;
                prepare(rgba)
            })
            .unwrap();
        assert_eq!(converted, i == 1, "only rows with alpha need conversion");
        assert_eq!((w, h), (512, 512));
        let expected = [0xff111f59u32, 0x80640032][i].to_ne_bytes();
        assert!(data == expected.repeat(512 * 512));
        assert!(images.take_initial(path).is_none());
    }
}
