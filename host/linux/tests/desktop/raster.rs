use super::*;

#[test]
fn seeded_only_the_same_raster_and_fit_keep_the_drawing() {
    let image = || {
        Arc::new(api::Raster {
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
