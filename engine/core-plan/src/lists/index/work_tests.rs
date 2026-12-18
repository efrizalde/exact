#[test]
fn confirming_an_estimate_stops_at_the_first_unchanged_minimum() {
    let mut index = super::SizeIndex::new(48.).unwrap();
    index
        .replace_keys((0..1024).map(|i| i.to_string().into()).collect(), None)
        .unwrap();
    let token = index.measurement_token_at(0).unwrap();
    index.arm();
    let before = entries();
    assert!(index.set_measured_height_at(0, token, 48.).unwrap());
    let visits = entries() - before;
    assert!(
        visits <= 12,
        "{visits} entries for a single leaf and its parent"
    );
    assert!(index.range_measured(0..1));
    assert!(!index.range_measured(0..2));
    index.rollback();
    assert!(!index.range_measured(0..1));

    for i in 0..index.len() {
        let token = index.measurement_token_at(i).unwrap();
        index.set_measured_height_at(i, token, 48.).unwrap();
    }
    assert!(index.range_measured(0..1024));
    let fresh = index.invalidate_row("0").unwrap();
    assert!(!index.range_measured(0..1024));
    assert!(!index.set_measured_height_at(0, token, 0.).unwrap());
    assert!(index.set_measured_height_at(0, fresh, 0.).unwrap());
    assert_eq!(index.total_height(), 1023. * 48.);
    assert!(index.range_measured(0..1024));
}

#[test]
fn window_pins_merge_through_empty_rows() {
    let mut index = super::SizeIndex::new(48.).unwrap();
    index
        .replace_keys((0..7).map(|i| i.to_string().into()).collect(), None)
        .unwrap();
    for i in [1, 3, 4] {
        let token = index.measurement_token_at(i).unwrap();
        index.set_measured_height_at(i, token, 0.).unwrap();
    }
    let segments = |a, b| index.window(0., 400., [a, b]).unwrap().segments;
    assert_eq!(segments(None, None), [0..1, 2..3, 5..7]);
    assert_eq!(segments(Some("4"), Some("3")), [0..1, 2..7]);
    assert_eq!(segments(Some("1"), Some("1")), [0..3, 5..7]);
    assert_eq!(segments(Some("2"), Some("unknown")), [0..1, 2..3, 5..7]);
}
