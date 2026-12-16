//! A platform can take the faces without changing layout or input (LLP 1231).
use exact_linux::Host;
use exact_scene::text::{Measurement, StyledPlatform};
use exact_scene::Kind;

const FORM: &str = r##"component App
  state saved = false
  action save
    saved = true
  view
    column padding=10 gap=10 background-color="#336699"
      input testId="name" aria-label="Name" height=40
      button "Save" testId="save" press=save height=40
      text (saved ? "Saved" : "Ready") testId="status"
"##;

#[test]
fn seeded_panel_metrics_overlap_native_rows() {
    struct Desktop;
    impl StyledPlatform for Desktop {
        fn measure(&self, _: &Measurement<'_>) -> exact_scene::Metrics {
            exact_scene::Metrics::new(70.0, 38.0, 22.0)
        }
    }
    let source = r#"component App:
  action tap:
    close()
  view:
    column:
      button press=tap appearance="none" testId="first":
        text "One"
      button press=tap appearance="none" testId="second":
        text "Two"
"#;
    let spacing = |platform: Box<dyn StyledPlatform>| {
        let plan = contract::compile(source).unwrap();
        let links = exact_core_link::dynamic_images(exact_core_plan::StyleColumn::Neutral);
        let host: Host =
            Host::boot_measured(plan, "/", (), (), (320, 200), links, platform).unwrap();
        let painted = host.stage();
        let top = |name| {
            let id = host.find(name).unwrap();
            painted
                .controls
                .iter()
                .find(|c| c.node == id)
                .unwrap()
                .rect
                .y
        };
        top("second") - top("first")
    };
    assert!(spacing(Box::new(exact_linux::font::Measurer)) < 38);
    assert_eq!(spacing(Box::new(Desktop)), 38);
}

#[test]
fn native_faces_leave_the_ground_and_the_presented_targets() {
    let mut host = Host::boot(contract::compile(FORM).unwrap(), "/", (), (), (250, 200)).unwrap();
    let button = host.find("save").unwrap();
    let field = host.find("name").unwrap();
    let normal = host.stage();
    let mut leaves = Vec::new();
    let native = host.stage_with(|id, kind, rect| {
        if kind == Kind::Box {
            return false;
        }
        leaves.push((id, kind, rect));
        true
    });
    assert_eq!(normal.visited, native.visited);
    assert_eq!(normal.controls, native.controls);
    assert_eq!(leaves.len(), 3, "the button's text belongs to its face");
    let save = normal.controls.iter().find(|c| c.node == button).unwrap();
    assert!(leaves.contains(&(button, Kind::Button, save.rect)));
    let (x, y) = (save.rect.x + 6, save.rect.y + 6);
    let at = (y * 250 + x) as usize;
    assert_eq!(native.frame.pixels[at], 0xff336699);
    assert_ne!(normal.frame.pixels[at], native.frame.pixels[at]);
    host.present(native).unwrap();
    host.pointer_down(x as f32, y as f32).unwrap();
    host.pointer_up(x as f32, y as f32).unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").as_deref(), Some("Saved"));
    host.enter(field, "Café".into()).unwrap();
    assert_eq!(host.field_text(field), "Café");
}

#[test]
fn seeded_double_drawing_leaves_ink_in_a_native_button() {
    let host = Host::boot(contract::compile(FORM).unwrap(), "/", (), (), (250, 200)).unwrap();
    let seeded = host.stage_with(|_, kind, _| kind != Kind::Button);
    let save = host.find("save").unwrap();
    let rect = seeded
        .controls
        .iter()
        .find(|c| c.node == save)
        .unwrap()
        .rect;
    let blank = |x: i32| seeded.frame.pixels[((rect.y + 6) * 250 + x) as usize] == 0xff336699;
    assert!(blank(rect.x - 1));
    assert!(!blank(rect.x + 6));
}
