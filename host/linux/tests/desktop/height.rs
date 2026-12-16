use super::*;
use exact_linux::{host::height::Input::*, Host};

const SOURCE: &str = r##"component App:
  state tall = 240
  state calls = 0
  state last = 0
  state speed = 0
  state shown = true
  state ticks = 0
  action change:
    ticks = ticks + 1
  action remove:
    shown = !shown
  action released(height: number, velocity: number):
    calls = calls + 1
    last = height
    speed = velocity
    tall = height + velocity * 0.15 < 200 ? 130 : 240
  view:
    column width="100%" height="100%" position="relative":
      button "Unrelated" press=change testId="tick" width=120
      button "Replace" press=remove testId="replace" width=120
      text `Released ${calls} at ${last} speed ${speed}` testId="result"
      text `Ticks ${ticks}`
      if shown:
        column id="box" position="absolute" bottom=0 left=0 right=0 height=tall max-height="80%" box-sizing="border-box" background-color="#cccccc" transition="height -exact-spring(300, 30, 1)":
          column heightDragFor="box" heightrelease=released touch-action="none" testId="handle" height=46:
            text "Resize"
          column testId="body" flex=1 min-height=0:
            text "Body"
          button "Done" testId="footer" height=40
"##;

fn boot(source: &str) -> Host {
    let plan = contract::compile(source).unwrap();
    let mut host: Host = Host::boot_product(
        plan,
        "/",
        (),
        (),
        (360, 440),
        exact_linux_api::desktop_links(),
    )
    .unwrap();
    host.frame().unwrap();
    host
}

fn height(host: &Host, name: &str) -> f32 {
    host.snapshot()
        .item(host.find(name).unwrap())
        .unwrap()
        .node
        .height
}

#[test]
fn seeded_height_handle_reflows_before_a_single_release() {
    let mut host = boot(SOURCE);
    let binding = host.height_binding(host.find("handle").unwrap()).unwrap();
    let body = height(&host, "body");
    host.height_input(&binding, 1, Begin).unwrap();
    host.height_input(&binding, 1, Drag(170.)).unwrap();
    host.frame().unwrap();
    assert_eq!(height(&host, "box"), 170.);
    assert_eq!(height(&host, "body"), body - 70.);
    assert_eq!(
        host.snapshot()
            .item(host.find("box").unwrap())
            .unwrap()
            .node
            .y,
        270.
    );
    host.press(host.find("tick").unwrap()).unwrap();
    host.frame().unwrap();
    assert_eq!(height(&host, "box"), 170.);
    assert_eq!(host.text("result").unwrap(), "Released 0 at 0 speed 0");
    let release = Release {
        height: 170.,
        velocity: 20.,
        reduced: false,
    };
    host.height_input(&binding, 1, release).unwrap();
    host.frame().unwrap();
    host.height_input(&binding, 1, release).unwrap();
    assert_eq!(host.text("result").unwrap(), "Released 1 at 170 speed 20");
    assert_eq!(height(&host, "box"), 170.);
    for now in [0., 80., 2000.] {
        host.advance_height(now).unwrap();
        host.frame().unwrap();
        let h = height(&host, "box");
        match now as u32 {
            0 => assert_eq!(h, 170.),
            80 => assert!((130.0..170.0).contains(&h), "{h}"),
            _ => assert_eq!(h, 130.),
        }
    }
}

#[test]
fn seeded_height_package_keeps_the_motion_capability() {
    let plan = contract::compile(SOURCE).unwrap();
    let root = tempfile::tempdir().unwrap();
    let app = describe(root.path(), &plan, false).unwrap();
    assert_eq!(app.provider(&plan), Provider::Motion);
    let bytes = encode(&app, &plan).unwrap();
    assert!(exact_linux_api::decode_desktop::<false, false>(&bytes).is_err());
    exact_linux_api::decode_desktop::<true, false>(&bytes).unwrap();
}

#[test]
fn seeded_sheet_preview_expires_with_the_handle() {
    let mut host = boot(SOURCE);
    let binding = host.height_binding(host.find("handle").unwrap()).unwrap();
    let release = Release {
        height: 145.,
        velocity: 0.,
        reduced: true,
    };
    for sequence in 1..=4 {
        host.height_input(&binding, sequence, Begin).unwrap();
        host.height_input(&binding, sequence, Drag(145.)).unwrap();
        host.frame().unwrap();
        assert_eq!(height(&host, "box"), 145.);
        match sequence {
            1 => host.height_input(&binding, sequence, Cancel).unwrap(),
            2 => host
                .height_input(
                    &binding,
                    sequence,
                    Release {
                        height: 145.,
                        velocity: f64::NAN,
                        reduced: false,
                    },
                )
                .unwrap(),
            3 => host.resize((400, 500)).unwrap(),
            4 => {
                for _ in 0..2 {
                    host.press(host.find("replace").unwrap()).unwrap();
                    host.frame().unwrap();
                }
            }
            _ => unreachable!(),
        }
        host.frame().unwrap();
        host.height_input(&binding, sequence, release).unwrap();
        host.frame().unwrap();
        assert_eq!(height(&host, "box"), 240.);
        assert_eq!(host.text("result").unwrap(), "Released 0 at 0 speed 0");
    }
    let live = host.height_binding(host.find("handle").unwrap()).unwrap();
    assert_ne!(live, binding);
    host.height_input(&live, 5, Begin).unwrap();
    host.height_input(&live, 4, release).unwrap();
    host.height_input(&live, 5, release).unwrap();
    host.frame().unwrap();
    assert_eq!(height(&host, "box"), 130.);
    assert_eq!(host.text("result").unwrap(), "Released 1 at 145 speed 0");
}

#[test]
fn seeded_sheet_only_accepts_its_owners_height_transition() {
    let root = tempfile::tempdir().unwrap();
    for (from, to) in [
        ("heightDragFor=\"box\"", "heightDragFor=\"missing\""),
        ("height -exact-spring", "opacity -exact-spring"),
        ("300, 30, 1", "300, 0, 1"),
        (
            "testId=\"body\"",
            "testId=\"body\" transition=\"height 1s\"",
        ),
        ("box-sizing=\"border-box\"", "box-sizing=\"content-box\""),
    ] {
        let source = SOURCE.replace(from, to);
        assert_ne!(source, SOURCE);
        if let Ok(plan) = contract::compile(&source) {
            assert!(describe(root.path(), &plan, false).is_err(), "{to}");
        }
    }
}

#[test]
fn seeded_sheet_keeps_the_semantic_background() {
    let source = SOURCE.replace("#cccccc", "-exact-secondary-background");
    for (source, expected) in [(source.as_str(), 0xfff5f5f5), (SOURCE, 0xffcccccc)] {
        let mut host = boot(source);
        assert_eq!(host.frame().unwrap().pixel(280, 320), Some(expected));
    }
}
