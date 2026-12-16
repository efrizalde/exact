use super::*;
use exact_engine_api::{Answered, Engine, Question, Viewport};

fn boot_engine(src: &str) -> (CoreEngine, exact_scene::Snapshot) {
    let plan = alloc::rc::Rc::new(
        contract::compile(src).unwrap_or_else(|e| panic!("compile failed: {e}\n{src}")),
    );
    let mut engine = CoreEngine::new(
        &plan,
        1,
        crate::failure_tests::test_host(Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        }),
    )
    .expect("core engine");
    assert_eq!(engine.open("/").expect("open"), "/");
    let rev = engine
        .take_revision()
        .expect("take_revision")
        .expect("initial revision");
    let mut snap = exact_scene::Snapshot::default();
    snap.apply(&rev).expect("apply revision");
    (engine, snap)
}

fn material_for_test_id(
    engine: &mut CoreEngine,
    snap: &exact_scene::Snapshot,
    test_id: &str,
) -> exact_scene::Material {
    let Answered::Node(Some(id)) = engine
        .sync(Question::Find {
            test_id: test_id.into(),
        })
        .expect("find testId")
    else {
        panic!("node with testId `{test_id}` not found");
    };
    snap.row::<exact_scene::Material>(id)
        .map(|(row, _)| *row)
        .unwrap_or_else(|| panic!("missing Material row for testId `{test_id}`"))
}

#[test]
fn auto_glass_spacing_selects_gap_by_display_for_grid_block_and_flex() {
    let src = r#"component App:
  view:
    column:
      box testId="grid-rc" display="grid" row-gap=4 column-gap=12 glassGroup="auto":
        box width=40 height=20
        box width=40 height=20
      box testId="grid-cr" display="grid" row-gap=12 column-gap=4 glassGroup="auto":
        box width=40 height=20
        box width=40 height=20
      box testId="blk" display="block" gap=14 glassGroup="auto":
        box width=40 height=20
      row testId="flex-row" row-gap=4 column-gap=12 glassGroup="auto":
        box width=40 height=20
      column testId="flex-col" row-gap=4 column-gap=12 glassGroup="auto":
        box width=40 height=20
      row testId="back-row" flex-direction="row-reverse" row-gap=4 column-gap=12 glassGroup="auto":
        box width=40 height=20
      column testId="back-col" flex-direction="column-reverse" row-gap=4 column-gap=12 glassGroup="auto":
        box width=40 height=20
"#;
    let (mut engine, snap) = boot_engine(src);

    let grid_rc = material_for_test_id(&mut engine, &snap, "grid-rc");
    assert_eq!(grid_rc.group, 1);
    assert_eq!(
        grid_rc.group_spacing, 4.0,
        "grid(row-gap=4, column-gap=12) must publish min=4"
    );

    let grid_cr = material_for_test_id(&mut engine, &snap, "grid-cr");
    assert_eq!(grid_cr.group, 1);
    assert_eq!(
        grid_cr.group_spacing, 4.0,
        "grid(row-gap=12, column-gap=4) must publish min=4"
    );

    let blk = material_for_test_id(&mut engine, &snap, "blk");
    assert_eq!(blk.group, 1);
    assert_eq!(
        blk.group_spacing, 0.0,
        "block with gap=14 must publish automatic spacing 0"
    );

    for (id, spacing) in [
        ("flex-row", 12.),
        ("back-row", 12.),
        ("flex-col", 4.),
        ("back-col", 4.),
    ] {
        let material = material_for_test_id(&mut engine, &snap, id);
        assert_eq!(material.group, 1);
        assert_eq!(material.group_spacing, spacing, "{id}");
    }
}

#[test]
fn bound_negative_glass_spacing_treats_only_minus_one_as_auto() {
    let src = r#"component App:
  state sNegTwo = -2
  state sMinusOne = -1
  state sZero = 0
  state sPos = 8
  view:
    column:
      row testId="g-neg2" gap=14 glassGroup=sNegTwo:
        box width=20 height=20
      row testId="g-auto" gap=14 glassGroup=sMinusOne:
        box width=20 height=20
      row testId="g-zero" gap=14 glassGroup=sZero:
        box width=20 height=20
      row testId="g-pos" gap=14 glassGroup=sPos:
        box width=20 height=20
"#;
    let (mut engine, snap) = boot_engine(src);

    let neg2 = material_for_test_id(&mut engine, &snap, "g-neg2");
    assert_eq!(neg2.group, 2, "bound -2 must be explicit, not auto");
    assert_eq!(neg2.group_spacing, 0.0, "bound -2 must clamp to 0");

    let auto = material_for_test_id(&mut engine, &snap, "g-auto");
    assert_eq!(auto.group, 1, "reserved -1 must select auto spacing");
    assert_eq!(auto.group_spacing, 14.0, "reserved -1 must resolve gap=14");

    let zero = material_for_test_id(&mut engine, &snap, "g-zero");
    assert_eq!(zero.group, 2, "bound 0 must be explicit");
    assert_eq!(zero.group_spacing, 0.0);

    let pos = material_for_test_id(&mut engine, &snap, "g-pos");
    assert_eq!(pos.group, 2, "bound 8 must be explicit");
    assert_eq!(pos.group_spacing, 8.0);
}
