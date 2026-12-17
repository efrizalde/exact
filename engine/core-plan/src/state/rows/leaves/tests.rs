use super::*;
use crate::state::work_tests::allocation_work;

#[test]
fn projected_numeric_updates_share_storage_across_rows() {
    fn sample(n: usize, seed: bool) -> (usize, usize) {
        let items = (1..=n)
            .map(|i| i.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let source = format!(
            r#"component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [{items}]
  view:
    column(width=800, height=600, position="relative", overflow="hidden"):
      for i in data key=i:
        box(position="absolute", left=i + t, top=i - t, width=i, height=14)
"#
        );
        let plan = Plan::decode(&contract::compile(&source).unwrap().encode()).unwrap();
        let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
        if !seed {
            s.project_positions(|id| Some(id.slot)).unwrap();
        }
        s.action(ActionsId(0), &[]).unwrap();
        let work = allocation_work(|| {
            s.action(ActionsId(0), &[]).unwrap();
        });
        if !seed {
            let (revision, offsets) = s.presentation_offsets().unwrap();
            assert_eq!(revision, 2);
            assert_eq!(offsets.len(), n);
            assert!(offsets.iter().all(|&(_, x, y)| (x, y) == (2, -2)));
        }
        work
    }
    for seed in [false, true] {
        let small = sample(8, seed);
        let large = sample(256, seed);
        eprintln!("seed={seed} allocations and bytes {small:?} {large:?}");
        assert_eq!(large.0 <= small.0 + 4, !seed);
        assert_eq!(large.1 <= small.1 + 32 * 248, !seed);
    }
}

#[test]
fn projected_single_axis_restores_every_row_on_a_late_overflow() {
    let source = r#"component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [1, 2, 3]
  view:
    column(width=160, height=100, position="relative", overflow="hidden"):
      for i in data key=i:
        box(position="absolute", left=i, top=(t == 2 && i == 3 ? 30000 : t - i * 1000), width=2, height=i)
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut s = crate::boot(&plan, 1, Default::default()).unwrap();
    let mut plain = crate::boot(&plan, 1, Default::default()).unwrap();
    s.project_positions(|id| Some(id.slot)).unwrap();
    for step in 1..=3 {
        s.action(ActionsId(0), &[]).unwrap();
        plain.action(ActionsId(0), &[]).unwrap();
        if step == 1 {
            let (_, offsets) = s.presentation_offsets().unwrap();
            assert_eq!(offsets.len(), 3);
            assert!(offsets.iter().all(|&(_, x, y)| (x, y) == (0, 1)));
        } else {
            assert!(s.presentation_offsets().is_none());
            for index in 1..=3 {
                let id = s.reader().node_at(index).unwrap().id;
                assert_eq!(s.row_fields(id), plain.row_fields(id));
                assert_eq!(
                    *s.core().computed_style(id).unwrap(),
                    *plain.core().computed_style(id).unwrap()
                );
            }
        }
    }
}

#[test]
fn seeded_projection_prepares_only_pure_arithmetic_and_drops_it_on_relayout() {
    let source = r#"type Row = { id: number, size: number }
fn shift(clock: number, size: number) -> number = clock > 2 ? 0.5 : floor((clock + size) * 2)
component App:
  state t = 0
  task animate mount:
    every(8, advance)
  action advance():
    t = t + 1
  derive data = [Row(id=1, size=2), Row(id=2, size=4)]
  view:
    column(width=160, height=100, position="relative", overflow="hidden"):
      for r in data key=r.id:
        box(position="absolute", left=shift(t, r.size), top=t, width=2, height=2)
"#;
    let plan = Plan::decode(&contract::compile(source).unwrap().encode()).unwrap();
    let mut session = crate::boot(&plan, 1, Default::default()).unwrap();
    let mut plain = crate::boot(&plan, 1, Default::default()).unwrap();
    session.project_positions(|id| Some(id.slot)).unwrap();
    let region = session.state.as_ref().unwrap().region.as_ref().unwrap();
    let rows = region
        .rows
        .as_ref()
        .unwrap()
        .1
        .downcast_ref::<Rows>()
        .unwrap();
    assert_eq!(rows.projection.as_ref().unwrap().numbers.len(), 1);
    for step in 1..=4 {
        session.action(ActionsId(0), &[]).unwrap();
        plain.action(ActionsId(0), &[]).unwrap();
        if step <= 2 {
            let offsets = session.presentation_offsets().unwrap().1;
            assert!(offsets.iter().all(|&(_, x, y)| (x, y) == (step * 2, step)));
        } else {
            assert!(session.presentation_offsets().is_none());
            for index in 1..=2 {
                let id = session.reader().node_at(index).unwrap().id;
                assert_eq!(session.row_fields(id), plain.row_fields(id));
            }
        }
    }
}
