use super::*;

fn panel(style: &str, inset: &str) -> Plan {
    compile(&format!(
        r#"
routes nav:
  home "/"
component App:
  view:
    main width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${{e.id}}` position="absolute" inset=0 testId="owner":
          row width=669 height=600:
            list listStyle="{style}" {inset} flex=1 min-width=1 margin-left=16 margin-right=16 testId="list":
              section testId="section":
                header testId="header":
                  text "Amount" testId="heading"
                row:
                  text "One serving" testId="label"
                row:
                  text "Two servings"
                footer testId="footer":
                  text "Per person" testId="note"
              section:
                header padding-left=7 testId="custom":
                  text "Choices" testId="override"
                row:
                  text "More"
            column flex=1 min-width=1
"#
    ))
}

#[test]
fn fixed_card_insets_survive_controller_reports_and_withdrawal() {
    for style in ["inset-grouped", "grouped"] {
        for fixed in [None, Some(0.), Some(8.5)] {
            let attr = fixed.map_or(String::new(), |n| format!("cardInset={n}"));
            let plan = panel(style, &attr);
            let mut inputs = host(sample_at(669., 600.).viewport());
            inputs.column = Column::Ios;
            let mut engine = CoreEngine::product(&plan, 1, inputs, uikit_links()).unwrap();
            engine.open("/").unwrap();
            let mut scene = Snapshot::default();
            sync_snapshot(&mut engine, &mut scene);
            let owner = mounted(&mut engine, &scene, "owner");
            let section = node_id(&mut engine, "section");
            let card = scene.item(section).unwrap().children[1];
            let report = OwnerSample {
                width: 669.,
                height: 600.,
                ..Default::default()
            };
            for (step, sides) in [None, Some([20.; 2]), Some([0.; 2]), None]
                .into_iter()
                .enumerate()
            {
                if let Some(margins) = sides {
                    assert!(matches!(
                        engine.update_controller(owner, report, None, margins),
                        Verdict::Accepted | Verdict::Idle
                    ));
                } else if step > 0 {
                    assert!(matches!(
                        engine.update_owner(owner, None),
                        Verdict::Accepted | Verdict::Idle
                    ));
                }
                sync_snapshot(&mut engine, &mut scene);
                let (edge, padding, radius) = if style == "grouped" {
                    (0., 16., 0.)
                } else {
                    let gutter = fixed.unwrap_or(sides.unwrap_or([16.; 2])[0]);
                    (gutter, gutter + 20., 26.)
                };
                let frame = |id| scene.window_frame(id).unwrap();
                let (x, _, width, _) = frame(node_id(&mut engine, "list"));
                let (cx, _, cw, _) = frame(card);
                let case = format!("{style} {attr} step {step}");
                assert_eq!(x, 16., "{case}");
                assert_eq!([cx - x, x + width - cx - cw], [edge; 2], "{case}");
                assert_eq!(frame(node_id(&mut engine, "label")).0, cx + 20., "{case}");
                let paint = scene.row::<exact_scene::Paint>(card).unwrap().0;
                assert_eq!(
                    [
                        paint.top_left_x,
                        paint.top_right_x,
                        paint.bottom_left_x,
                        paint.bottom_right_x
                    ],
                    [radius; 4],
                    "{case}"
                );
                for (parent, text, left) in [
                    ("header", "heading", padding),
                    ("footer", "note", padding),
                    ("custom", "override", 7.),
                ] {
                    let (px, _, pw, _) = frame(node_id(&mut engine, parent));
                    let (tx, _, tw, _) = frame(node_id(&mut engine, text));
                    assert_eq!([px, pw], [x, width], "{case} {parent}");
                    assert_eq!(
                        [tx - px, px + pw - tx - tw],
                        [left, padding],
                        "{case} {text}"
                    );
                }
            }
        }
    }
}

#[test]
fn fixed_card_labels_use_the_row_metric_in_each_column() {
    let plan = panel("inset-grouped", "cardInset=8");
    for (column, row) in [
        (Column::Web, 16.),
        (Column::Ios, 20.),
        (Column::Mac, 10.),
        (Column::Neutral, 16.),
        (Column::Material, 16.),
        (Column::Terminal, 16.),
    ] {
        let mut inputs = host(sample_at(669., 600.).viewport());
        inputs.column = column;
        let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
        engine.open("/").unwrap();
        let mut scene = Snapshot::default();
        sync_snapshot(&mut engine, &mut scene);
        // Only the neutral card has a one-pixel border inside its margins.
        let border = if column == Column::Neutral { 1. } else { 0. };
        for (text, extra) in [("heading", 0.), ("note", 0.), ("label", border)] {
            assert_eq!(
                scene.window_frame(node_id(&mut engine, text)).unwrap().0,
                16. + 8. + row + extra,
                "{column:?} {text}"
            );
        }
    }
}
