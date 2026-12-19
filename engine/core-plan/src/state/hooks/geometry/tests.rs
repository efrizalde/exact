use super::*;

#[test]
fn only_the_measured_owner_and_offsets_have_bounds() {
    let mut cache = Geometry::default();
    let read = |cache: &Geometry, id: &str, end| {
        cache
            .read(
                Stdlib::RangeFrame,
                &[Value::str(id), Value::Number(1.), Value::Number(end)],
                0,
            )
            .unwrap()
    };
    let rect = [8., 9., 12., 14.];
    let sample = || Some(("draft".into(), [1, 3], rect));
    let empty = geometry_record(None);
    assert_eq!(read(&cache, "draft", 3.), empty);
    assert!(cache.observe(2, 7, sample()));
    assert_eq!(read(&cache, "draft", 3.), geometry_record(Some(rect)));
    assert_eq!(read(&cache, "draft", 3.9), geometry_record(Some(rect)));
    assert_eq!(read(&cache, "draft", -0.1), empty);
    assert_eq!(read(&cache, "draft", 2.), empty);
    assert_eq!(read(&cache, "other", 3.), empty);
    let caret = [2., 4., 0., 16.];
    assert!(cache.observe(3, 7, Some(("draft".into(), [1, 1], caret))));
    assert_eq!(read(&cache, "draft", 1.), geometry_record(Some(caret)));
    // The next host sample scrolled outside the measured viewport.
    assert!(cache.observe(4, 7, None));
    assert_eq!(read(&cache, "draft", 1.), empty);
    assert!(!cache.observe(2, 7, sample()));
    assert_eq!(read(&cache, "draft", 3.), empty);
}
