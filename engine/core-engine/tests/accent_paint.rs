#![cfg(all(exact_native, exact_no_scene_colours))]
//! A literal-colour engine flattens a colour role to its pair, as an iOS product does.
//! The native Paint row still says which pairs a role drawn in the accent supplied, and the
//! same pair written as a literal says nothing.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn;
use exact_engine_api::{Answered, Engine, Question, StyledPlatform, Verdict, Viewport};
use exact_scene::{Acknowledgement, Metrics, Paint, Snapshot};

struct FixedMeasure;
impl StyledPlatform for FixedMeasure {
    fn measure(&self, _: &exact_scene::text::Measurement<'_>) -> Metrics {
        Metrics::new(8.0, 20.0, 15.0)
    }
}

#[test]
fn an_accent_role_marks_its_paint_and_the_same_literal_pair_does_not() {
    let border = r#"border-width=2 border-style="solid""#;
    let plan = contract::compile(&format!(
        r##"component App:
  view:
    column:
      view testId="role" width=80 height=40 background-color="AccentColor" {border} border-color="AccentColor"
      view testId="fill" width=80 height=40 background-color="AccentColor" {border} border-color="#112233"
      view testId="literal" width=80 height=40 background-color="light-dark(#0088ff, #0091ff)" {border} border-color="#0088ff"
"##
    ))
    .unwrap();
    let host = HostInputs {
        column: StyleColumn::Ios,
        platform: Box::new(FixedMeasure),
        viewport: Viewport {
            width: 390.,
            height: 844.,
            font: 16.,
        },
    };
    let mut engine = CoreEngine::new(plan, 1, host).unwrap();
    engine.open("/").unwrap();
    let mut scene = Snapshot::default();
    let revision = engine.take_revision().unwrap().unwrap();
    scene.apply(&revision).unwrap();
    let acknowledged = engine.acknowledge(Acknowledgement {
        session: revision.header.session,
        generation: revision.header.generation,
        revision: revision.header.revision,
    });
    assert_eq!(acknowledged, Verdict::Accepted);
    let mut paint = |name: &str| {
        let question = Question::Find {
            test_id: name.into(),
        };
        let Answered::Node(Some(id)) = engine.sync(question).unwrap() else {
            panic!("missing {name}")
        };
        scene.row::<Paint>(id).unwrap().0
    };
    let (role, fill, literal) = (paint("role"), paint("fill"), paint("literal"));
    assert_eq!((role.accent, fill.accent, literal.accent), (0b11111, 1, 0));
    assert_eq!(
        (literal.background_light, literal.background_dark),
        (role.background_light, role.background_dark)
    );
    assert_eq!(literal.top_light, role.top_light);
}
