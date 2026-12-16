use super::{
    build, fs, json, prepare_native, root, walk, walk_capturing, Options, PathBuf, Result,
    Simulator, Value,
};
#[path = "painted_back_transition.rs"]
mod painted_back_transition;
#[path = "painted_backing.rs"]
mod painted_backing;
#[path = "painted_focus.rs"]
mod painted_focus;
#[path = "painted_margins.rs"]
mod painted_margins;
#[path = "painted_sheet.rs"]
mod painted_sheet;
#[path = "painted_updates.rs"]
mod painted_updates;

fn fixture(name: &str, contract: &str) -> PathBuf {
    let dir = root().join("target/navigation-phase").join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("app.contract"), contract).unwrap();
    fs::copy(root().join("apps/hello/app.json"), dir.join("app.json")).unwrap();
    dir.join("app.contract")
}

fn last(record: &Value) -> &Value {
    record["walk"].as_array().unwrap().last().unwrap()
}

#[test]
fn painted_scroll_fixture_compiles() {
    let source = fixture("painted-scroll", include_str!("painted_scroll.contract"));
    let plan = contract::compile_path(&source).unwrap();
    assert_eq!(plan.routes.len(), 1);
    assert!(exact_apple_tool::selection::appearance(&plan));
}

#[test]
#[ignore = "checks the scroll's native containment, clipping and sibling hit order on an owned simulator"]
fn painted_root_keeps_the_outlet_in_its_scroll_view() -> Result<()> {
    prepare_native()?;
    let source = fixture("painted-scroll", include_str!("painted_scroll.contract"));
    let mut device = Simulator::create()?;
    for development in [true, false] {
        let product = build::build_app_from(
            Options {
                simulator: true,
                development,
                reference: false,
            },
            "painted-scroll",
            &source,
        )?;
        let before = walk(&mut device, &product, "/", &[], "")?;
        let after = walk(&mut device, &product, "/", &[json!({"scroll":"56"})], "")?;
        let before = last(&before);
        let after = last(&after);
        eprintln!("painted scroll development={development}: {before} -> {after}");
        assert_eq!(before["refusal"], "");
        assert_eq!(after["refusal"], "");
        for state in [before, after] {
            assert!(
                state["stack"]["parent"]
                    .as_str()
                    .unwrap()
                    .contains("Scroll"),
                "{state}"
            );
        }
        let y = |record: &Value, key: &str| record["stack"][key][1].as_f64().unwrap();
        assert_eq!(y(before, "frame") - y(after, "frame"), 56.);
        assert_eq!(before["hits"]["Clipped"], "Clipped");
        assert_eq!(after["hits"]["Clipped"], "");
        assert_eq!(before["hits"]["Behind"], "Overlap");
        assert_eq!(after["hits"]["Overlap"], "Overlap");
        if development {
            assert_eq!(after["work"]["navigation-insert"].as_u64().unwrap_or(0), 0);
            let seed = walk(&mut device, &product, "/", &[], "root-paint-lifts-scroll")?;
            assert_eq!(last(&seed)["refusal"], "");
            assert_eq!(last(&seed)["stack"]["parent"], "SceneBox");
            eprintln!("root-paint-lifts-scroll: refused for native scroll parent");
        }
    }
    device.delete()
}

#[test]
#[ignore = "hit-tests a newly inserted link after go returns to a retained scroll view on UIKit"]
fn a_new_scroll_link_opens_on_the_first_press_after_go() -> Result<()> {
    let source = fixture("return-scroll", include_str!("return_scroll.contract"));
    let product = build::build_app_core_from(
        Options {
            simulator: true,
            development: false,
            reference: false,
        },
        "return-scroll",
        &source,
    )?;
    let mut device = Simulator::create()?;
    let steps = [
        json!({"press": "Edit", "wait-for-label": "Save"}),
        json!({"press": "Save", "wait-for-label": "Detail"}),
        json!({"press": "Detail", "wait-for-label": "Details"}),
    ];
    let record = walk_capturing(&mut device, &product, "/", &steps, "", |_| false)?;
    let states = &record["walk"];
    assert!(states[0]["hits"].get("Detail").is_none(), "{record}");
    assert_eq!(states[1]["url"], "/edit", "{record}");
    assert_eq!(states[2]["url"], "/", "{record}");
    assert_eq!(states[2]["hits"]["Detail"], "Detail", "{record}");
    assert_eq!(states[3]["url"], "/detail", "{record}");
    assert!(
        states[3]["labels"]
            .as_array()
            .unwrap()
            .iter()
            .any(|label| label["text"] == "Details" && label["shown"] == true),
        "{record}"
    );
    device.delete()
}
