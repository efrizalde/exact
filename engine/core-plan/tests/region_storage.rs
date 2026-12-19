//! Measure the live storage of a cold branch independently of the decoded plan.
use exact_core_link::{boot, dynamic};
use exact_core_plan::{PlanRef, StyleColumn};
use exact_plan::{ActionsId, Plan};

#[path = "storage/allocations.rs"]
mod allocations;

fn held<T>(name: &str, build: impl FnOnce() -> T) -> (T, isize, isize) {
    let (n, size) = allocations::live();
    let result = build();
    let (now, bytes) = allocations::live();
    println!("{name} holds {} blocks and {} bytes", now - n, bytes - size);
    (result, now - n, bytes - size)
}

const ROWS: u32 = 2000;

fn plan() -> Plan {
    let mut source = String::from(
        "component App:
  state show = false
  state on = false
  action reveal:
    show = !show
  action toggle:
    on = !on
  view:
    column:
      if show:
",
    );
    for i in 0..ROWS {
        source.push_str(&format!(
            "        text \"row{i}\" background-color=(on ? \"#112233\" : \"#445566\") height=16\n"
        ));
    }
    source.push_str("      else:\n        text \"closed\"\n");
    let compiled = contract::compile(&source).unwrap();
    Plan::decode(&compiled.encode()).unwrap()
}

#[test]
fn cold_rows() {
    let p = PlanRef::new(plan());
    let links = dynamic(StyleColumn::Web);
    let regions = links.regions.unwrap();
    let (forest, forest_blocks, forest_bytes) = held("forest", || {
        (regions.lower)(&p, links.body.lower, links.styles, links.columns, None).unwrap()
    });
    drop(forest);
    let style = links.styles.unwrap();
    let (paint, paint_blocks, paint_bytes) = held("paint", || {
        (style.paint.unwrap().prepare)(&p, style.parse, style.metric, links.style_column).unwrap()
    });
    drop(paint);
    let (mut session, blocks, boot_bytes) = held("boot", || {
        boot(&p, 1, Default::default(), StyleColumn::Web).unwrap()
    });
    assert_eq!(session.reader().node_at(1).unwrap().text, "closed");
    for (action, color) in [
        (0, Some(0x445566ff)),
        (1, Some(0x112233ff)),
        (0, None),
        (0, Some(0x112233ff)),
    ] {
        session.action(ActionsId(action), &[]).unwrap();
        let reader = session.reader();
        let order = reader.child_order(reader.node_at(0).unwrap().id);
        if let Some(color) = color {
            assert_eq!(reader.len(), ROWS + 1);
            let style = session.style_reader();
            for i in 0..ROWS {
                let row = reader.get(order.get(i).unwrap()).unwrap();
                assert_eq!(row.text.try_string().unwrap(), format!("row{i}"));
                assert_eq!(
                    style.paint(i + 1, &row, [100., 16.]).unwrap().background,
                    [color; 2]
                );
            }
        } else {
            assert_eq!(reader.len(), 2);
            assert_eq!(reader.node_at(1).unwrap().text, "closed");
        }
    }
    assert!(
        forest_blocks < 30 && forest_bytes < 200_000,
        "forest held {forest_blocks} blocks and {forest_bytes} bytes"
    );
    assert!(
        paint_blocks < 500 && paint_bytes < 160_000,
        "paint held {paint_blocks} blocks and {paint_bytes} bytes"
    );
    assert!(
        blocks < 500 && boot_bytes < 300_000,
        "boot held {blocks} blocks and {boot_bytes} bytes"
    );
}

#[test]
fn hidden_derives_are_checked_at_boot_and_run_in_their_arm() {
    use exact_plan::{Code, DerivesRow, Opcode, TypeKind, TypesId};
    let mut p = contract::compile(
        r#"component App:
  state visible = false
  state label = "shown"
  action show:
    visible = true
  view:
    view:
      if visible:
        text label
      else:
        text "hidden"
"#,
    )
    .unwrap();
    let arm = p.regions[0].arms.iter().next().unwrap();
    let node = p.nodes.iter().find(|n| n.arm == Some(arm)).unwrap();
    let binding = node
        .bindings
        .iter()
        .find(|&b| p.binding(b).id == exact_kernel_style::PropId::Text as u16)
        .unwrap();
    let body = p.binding(binding).expr;
    let ty = TypesId(
        p.types
            .iter()
            .position(|r| r.kind == TypeKind::String)
            .unwrap() as u32,
    );
    for _ in 0..4096 {
        p.derives.push(DerivesRow {
            name: p.slots[0].name,
            ty,
            body,
            owner: Some(arm),
            unsettled: true,
        });
    }
    let offset = p.code.len() as u32;
    p.code.to_mut().push(Opcode::LoadDerive as u8);
    p.code.to_mut().extend(4095u32.to_le_bytes());
    p.code.to_mut().push(Opcode::Return as u8);
    p.bindings.to_mut()[binding.0 as usize].expr = Code { offset, len: 6 };
    let mut p = Plan::decode(&p.encode()).unwrap();
    let start = |p: &Plan| {
        boot(
            PlanRef::new(p.clone()),
            1,
            Default::default(),
            StyleColumn::Web,
        )
    };
    let shared = PlanRef::new(p.clone());
    let (mut session, n, bytes) = held("boot with 4096 hidden derives", || {
        boot(shared, 1, Default::default(), StyleColumn::Web).unwrap()
    });
    assert_eq!(session.reader().node_at(1).unwrap().text, "hidden");
    session.action(ActionsId(0), &[]).unwrap();
    assert_eq!(session.reader().node_at(1).unwrap().text, "shown");
    let invalid = Code {
        offset: p.code.len() as u32,
        len: 1,
    };
    p.code.to_mut().push(0xff);
    p.derives[0].body = invalid;
    let error = start(&p).err().unwrap();
    assert!(
        error.contains("derives") && error.contains("UnknownOpcode"),
        "{error}"
    );
    p.derives[0].body = body;
    p.bindings.to_mut()[binding.0 as usize].expr = invalid;
    let error = start(&p).err().unwrap();
    assert!(
        error.contains("bindings") && error.contains("UnknownOpcode"),
        "{error}"
    );
    assert!(
        n < 500 && bytes < 300_000,
        "boot held {n} blocks and {bytes} bytes"
    );
}
