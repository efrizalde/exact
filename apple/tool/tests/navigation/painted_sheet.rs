use super::{
    build, fixture, json, last,
    painted_backing::{appearance, near, samples},
    prepare_native, walk, Options, Result, Simulator,
};

#[test]
#[ignore = "presents a commanded sheet and checks its routed UIKit subtree on an owned simulator"]
fn a_painted_stack_stays_inside_its_sheet() -> Result<()> {
    prepare_native()?;
    let source = fixture("painted-sheet", include_str!("painted_sheet.contract"));
    let mut device = Simulator::create()?;
    let steps = [json!({"press":"Open sheet"})];
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "painted-sheet",
            &source,
        )?;
        for style in ["light", "dark"] {
            appearance(&device, style)?;
            let record = walk(&mut device, &product, "/", &steps, "")?;
            let row = last(&record);
            let stack = &row["stack"];
            let checkpoint = format!("sheet development={development}, {style}");
            assert_eq!(row["refusal"], "", "{checkpoint}: refusal");
            assert_eq!(
                stack["insidePresentedController"], true,
                "{checkpoint}: stack inside presented controller"
            );
            assert_eq!(
                stack["ownedByPresentedController"], true,
                "{checkpoint}: stack owned by presented controller"
            );
            let shown = row["labels"]
                .as_array()
                .unwrap()
                .iter()
                .any(|label| label["text"] == "Sheet screen" && label["shown"] == true);
            assert!(
                shown,
                "{checkpoint}: Sheet screen visibility actual {shown}, expected true"
            );
            let f = &stack["frame"];
            let point = [
                f[0].as_f64().unwrap() + f[2].as_f64().unwrap() / 2.,
                f[1].as_f64().unwrap() + 42.,
            ];
            let colors = samples(&record, &[point]);
            assert!(
                near(colors[0], [22, 138, 205]),
                "{checkpoint}: actual pixel {:?}, expected near [22, 138, 205]",
                colors[0]
            );
            if development && style == "light" {
                let seed = walk(
                    &mut device,
                    &product,
                    "/",
                    &steps,
                    "lifts-stack-outside-wrapper",
                )?;
                assert_eq!(last(&seed)["refusal"], "");
                assert_eq!(last(&seed)["stack"]["insidePresentedController"], false);
                eprintln!("lifts-stack-outside-wrapper: refused for sheet containment");
            }
        }
    }
    transparent_fullscreen_keeps_the_presenting_page_visible(&mut device)?;
    device.delete()
}

fn transparent_fullscreen_keeps_the_presenting_page_visible(device: &mut Simulator) -> Result<()> {
    let source = fixture(
        "painted-fullscreen",
        include_str!("painted_fullscreen.contract"),
    );
    let product = build::build_app_from(
        Options {
            simulator: true,
            development: true,
            reference: false,
        },
        "painted-fullscreen",
        &source,
    )?;
    let record = walk(
        device,
        &product,
        "/",
        &[json!({"press":"Show overlay"})],
        "",
    )?;
    let row = last(&record);
    assert_eq!(row["refusal"], "");
    assert!(
        row["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|label| { label["text"] == "Dismiss" && label["shown"] == true }),
        "overlay did not open"
    );
    let pixel = samples(&record, &[[120., 210.]])[0];
    assert!(
        near(pixel, [20, 101, 187]),
        "expected blue behind overlay, saw {pixel:?}"
    );
    Ok(())
}
