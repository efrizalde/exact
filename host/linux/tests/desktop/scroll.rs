use super::*;

#[test]
fn seeded_scroll_ports_keep_their_own_extents() {
    let plan = contract::compile(include_str!("../../trials/gtk/scroll.contract")).unwrap();
    let (dir, _) = app("hello");
    describe(&dir, &plan, false).unwrap();
    let mut h: exact_linux::Host = exact_linux::Host::boot(plan, "/", (), (), (540, 480)).unwrap();
    h.frame().unwrap();
    let port = |key| {
        let node = h.find(key).unwrap();
        let s = h.snapshot();
        let item = s.item(node).unwrap().node;
        assert_eq!(
            exact_scene::Kind::of(item.kind),
            Some(exact_scene::Kind::Scroll)
        );
        let (ext, _) = s.row::<exact_scene::ScrollExtent>(node).unwrap();
        ((item.width, item.height), (ext.width, ext.height))
    };
    assert_eq!(port("port"), ((340., 156.), (0., 456.)));
    assert_eq!(port("strip"), ((216., 56.), (368., 0.)));
    assert_eq!(port("list"), ((340., 108.), (0., 3520.)));
    let list = h.find("list").unwrap();
    let outer = h.find("port").unwrap();
    assert_eq!(h.scroll_quiet_interval(outer), None);
    assert_eq!(
        h.scroll_quiet_interval(h.find("strip").unwrap()),
        Some((f64::NEG_INFINITY, f64::INFINITY))
    );
    assert!(h.find("volume-79").is_none());
    h.report_scroll(
        list,
        exact_engine_api::ScrollPosition {
            offset: 3412.,
            maximum: 3412.,
        },
    )
    .unwrap();
    h.frame().unwrap();
    assert!(h.find("volume-0").is_none());
    h.press(h.find("volume-79").unwrap()).unwrap();
    h.frame().unwrap();
    assert_eq!(h.text("status").as_deref(), Some("Selected: 79"));
    h.report_scroll(
        outer,
        exact_engine_api::ScrollPosition {
            offset: 200.,
            maximum: 300.,
        },
    )
    .unwrap();
    h.frame().unwrap();
    assert_eq!(h.text("position").as_deref(), Some("Scrolled"));
    h.take_native_aim();
    h.press(h.find("jump").unwrap()).unwrap();
    assert_eq!(
        h.take_native_aim(),
        vec![(h.find("book-1").unwrap(), exact_linux::host::Aimed::Reveal)]
    );
    assert!(h.take_native_aim().is_empty());
}

#[test]
fn seeded_scroll_rechecks_a_queued_step_after_the_list_refills() {
    let plan = contract::compile(
        r#"component App:
  view:
    list listStyle="none" virtualized=true estimated-item-height=48 width=320 height=600 testId="list":
      for i in range(1000) key=i:
        view height=48 testId=`row-${i}`
"#,
    )
    .unwrap();
    let mut host: exact_linux::Host =
        exact_linux::Host::boot(plan, "/", (), (), (320, 600)).unwrap();
    host.frame().unwrap();
    let list = host.find("list").unwrap();
    let maximum = 47400.;
    let scroll = |host: &mut exact_linux::Host, offset| {
        host.report_scroll(list, exact_engine_api::ScrollPosition { offset, maximum })
            .unwrap();
        host.frame().unwrap();
    };
    for direction in [1., -1.] {
        let at = |y| if direction > 0. { y } else { maximum - y };
        scroll(&mut host, at(30731.));
        scroll(&mut host, at(31869.));
        let edge = if direction > 0. { "row-708" } else { "row-291" };
        let mounted = host.find(edge).unwrap();
        let queued = at(32439.);
        let (lo, hi) = host.scroll_quiet_interval(list).unwrap();
        assert!((lo..hi).contains(&queued));
        // The last step was queued before the larger refill became visible.
        // Rebuilding a smaller buffer here would drop a row still on screen.
        scroll(&mut host, queued);
        assert_eq!(host.find(edge), Some(mounted));
        scroll(&mut host, at(36000.));
        assert!(host.find(edge).is_none());
    }
}
