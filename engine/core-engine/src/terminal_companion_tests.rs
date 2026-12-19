#[path = "terminal_companion/tests/carried.rs"]
mod carried;
use super::*;
use exact_engine_api::{Acknowledgement, Engine, Metrics, StyledPlatform, Verdict, Viewport};

struct Cell;
impl StyledPlatform for Cell {
    fn measure(&self, _r: &exact_scene::text::Measurement<'_>) -> Metrics {
        Metrics {
            width: 24.,
            height: 16.,
            baseline: 12.,
        }
    }
}

#[test]
fn terminal_companion_emits_paint_opacity_and_boots_typography_with_grid() {
    let source = "\
component App
  state dim = true
  state lift = false
  action onKey(k: string)
    if k == \"t\"
      dim = !dim
    if k == \"z\"
      lift = !lift
  view
    column display=\"grid\" grid-template-columns=\"80px 1fr\" keydown=onKey
      text \"dim\" testId=\"dim\" opacity=(dim ? 0.5 : 0.9) white-space=\"nowrap\"
      view
        view z-index=(lift ? 2 : 1)
          text \"static\"
";
    let plan = contract::compile(source).unwrap();
    let mut engine: CoreEngine = CoreEngine::open_terminal(
        plan,
        1,
        Box::new(Cell),
        Viewport {
            width: 640.,
            height: 384.,
            font: 16.,
        },
        exact_core_link::terminal(),
    )
    .unwrap();
    engine.open("/").unwrap();
    let (rev1, comp1) = engine.take_revision_with_terminal(None).unwrap().unwrap();
    let dim1 = comp1
        .nodes
        .values()
        .find(|m| m.test_id.as_deref() == Some("dim"))
        .expect("dim node in terminal companion");
    assert!((dim1.opacity - 0.5).abs() < 1e-3, "got {}", dim1.opacity);
    assert_eq!(dim1.white_space, 1);

    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&rev1).unwrap();
    assert_eq!(
        engine.acknowledge(Acknowledgement {
            session: rev1.header.session,
            generation: rev1.header.generation,
            revision: rev1.header.revision,
        }),
        Verdict::Accepted
    );

    // Changing only z-index on a statically positioned child leaves scene and opacity equal.
    assert!(engine.dispatch_terminal_key(None, None, "z").unwrap());
    assert!(engine
        .take_revision_with_terminal(Some(&comp1))
        .unwrap()
        .is_none());

    assert!(engine.dispatch_terminal_key(None, None, "t").unwrap());
    let (rev2, comp2) = engine
        .take_revision_with_terminal(Some(&comp1))
        .unwrap()
        .expect("computed opacity change must publish a terminal revision");
    assert!(rev2.header.revision > rev1.header.revision);
    assert_eq!(comp2.revision, rev2.header.revision);
    let dim2 = comp2
        .nodes
        .values()
        .find(|m| m.test_id.as_deref() == Some("dim"))
        .expect("dim node in second terminal companion");
    assert!((dim2.opacity - 0.9).abs() < 1e-3, "got {}", dim2.opacity);

    snapshot.apply(&rev2).unwrap();
    assert_eq!(
        engine.acknowledge(Acknowledgement {
            session: rev2.header.session,
            generation: rev2.header.generation,
            revision: rev2.header.revision,
        }),
        Verdict::Accepted
    );
    assert!(engine
        .take_revision_with_terminal(Some(&comp2))
        .unwrap()
        .is_none());
}

#[test]
fn terminal_admission_refuses_ordinary_absolute_child_under_constrained_root() {
    let source = "\
component App
  view
    column width=\"100%\" height=\"100%\" max-height=\"10lh\"
      view position=\"absolute\" bottom=0
        text \"foot\"
";
    let plan = contract::compile(source).unwrap();
    let admission = exact_core_link::terminal().admit(&plan).unwrap();
    assert!(
        admission
            .missing
            .contains_key("layout.positioned-viewport-geometry"),
        "expected layout.positioned-viewport-geometry refusal, got {:?}",
        admission.missing
    );
}

#[test]
fn terminal_companion_handles_virtualized_list_without_panicking() {
    let source = "\
component App
  state items = [1, 2, 3, 4, 5]
  view
    column width=300 height=120
      list virtualized=true height=100
        for item in items key=item
          row height=24
            text `Row ${item}` testId=`row-${item}`
";
    let plan = contract::compile(source).unwrap();
    let mut engine: CoreEngine = CoreEngine::open_terminal(
        plan,
        1,
        Box::new(Cell),
        Viewport {
            width: 300.,
            height: 120.,
            font: 16.,
        },
        exact_core_link::terminal(),
    )
    .unwrap();
    engine.open("/").unwrap();
    let (_rev, comp) = engine
        .take_revision_with_terminal(None)
        .unwrap()
        .expect("virtualized list publishes terminal companion without panicking");
    assert!(
        comp.nodes
            .values()
            .any(|m| m.test_id.as_deref() == Some("row-1")),
        "virtualized row must appear in terminal companion"
    );
}
