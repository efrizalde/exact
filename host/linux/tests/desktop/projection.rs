use super::*;

#[test]
fn seeded_modal_suspend_keeps_the_page_and_retires_the_dialog() {
    let mut visits = Visits::default();
    visits.change(true, false);
    let page = visits.active;
    visits.change(false, true);
    let dialog = visits.active;
    assert_eq!(visits.page, page);
    assert_ne!(dialog, page);
    visits.change(false, false);
    assert_eq!(visits.active, page);
    visits.change(false, true);
    assert_ne!(visits.active, dialog);
    visits.change(true, true);
    assert_ne!(visits.page, page);
    assert_ne!(visits.page, visits.active);
}

#[test]
fn seeded_button_owns_its_swatch_and_leaves_the_canvas_clear() {
    let plan = contract::compile(
        r##"component App:
  state count = 0
  action copy:
    count = count + 1
  view:
    button(testId="copy", appearance="none", press=copy, display="flex", width=150, height=50, background-color="#222420"):
      view(testId="swatch", width=24, height=24, background-color="#FF4F27")
      text("Copy")
"##,
    )
    .unwrap();
    let mut host: Host = Host::boot(plan, "/", (), (), (200, 64)).unwrap();
    host.frame().unwrap();
    let (base, controls, _) = project(
        &host.surface(),
        None,
        Visits::default(),
        false,
        &HashMap::new(),
        Pictures::default(),
        #[cfg(feature = "world-trial")]
        &mut Receipt::default(),
    )
    .unwrap();
    let button = host.find("copy").unwrap();
    let dot = host.find("swatch").unwrap();
    let swatch = controls.iter().find(|c| c.target.node == dot).unwrap();
    assert_eq!(swatch.parent.unwrap().node, button);
    assert_eq!(swatch.background.unwrap().background_light, 0xff4f27ff);
    assert_eq!(base.frame.pixel(10, 10), base.frame.pixel(190, 10));
}
