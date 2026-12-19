use super::*;
use exact_core_engine::Compiled;
use exact_engine_api::Engine;
use std::path::Path;

#[test]
fn image_roles_names_and_boxes_come_from_the_scene() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/apps/image-routes/app.contract");
    let compiled = Compiled::new(&fixture).unwrap();
    let mut engine = CoreEngine::compiled(&compiled, 1).unwrap();
    engine.open("/").unwrap();
    let shown = Schema::of(compiled.plan()).read(&mut engine).unwrap();
    let mut text = String::new();
    let surface = shown.project::<false>("/", &mut text, vec![], |_| {}).unwrap();
    assert!(text.contains("image Some(\"Station\")"), "{text}");
    assert!(
        text.lines().any(|line| line.starts_with("image box ") && line.ends_with(" 24 16")),
        "{text}"
    );
    let controls = surface.controls.iter().map(|c| (c.role.as_str(), c.name.as_str()));
    assert_eq!(
        controls.collect::<Vec<_>>(),
        [("button", "Increment"), ("button", "Photo"), ("link", "Album")]
    );
    assert!(surface.presses.iter().copied().eq(surface.controls.iter().map(|c| c.node)));
}

fn scene_read_law<const REVISIT: bool>() -> Result<(), String> {
    use crate::replay::{fresh, Dir};
    use std::time::Instant;

    let dir = Dir(fresh()?);
    let app = dir.0.join("app.contract");
    let mut failures = vec![];
    for row in ["text `${i}`", "image \"symbol:home\" width=24 height=16 aria-label=`Station ${i}`"]
    {
        let image = row.starts_with("image");
        for n in [1, 64] {
            let rows = (0..n).map(|i| i.to_string()).collect::<Vec<_>>().join(",");
            let source = format!(
                "routes nav\n  home \"/\"\n  details \"/details\"\n\ncomponent App\n  view\n    column\n      for i in [{rows}] key=i\n        {row}\n"
            );
            std::fs::write(&app, source).map_err(|e| e.to_string())?;
            let compiled = Compiled::new(&app)?;
            let schema = Schema::of(compiled.plan());
            assert_eq!(matches!(schema, Schema::Images), image);
            let mut engine = CoreEngine::compiled(&compiled, 1)?;
            for (url, entries) in [("/", 1), ("/details", 2)] {
                engine.open(url).map_err(|e| e.detail)?;
                let start = Instant::now();
                let shown = schema.read(&mut engine)?;
                let surface = shown.project::<REVISIT>(url, &mut String::new(), vec![], |_| {})?;
                // The live open retains the first visit. Only the current entry has
                // nodes: the column and one per row, with image boxes inline.
                let expected = Reads { entries, nodes: 1 + n, image_boxes: usize::from(image) * n };
                let actual = surface.reads;
                println!("{image} images, {n} rows at {url}: {actual:?}, {:?}", start.elapsed());
                if actual != expected {
                    failures
                        .push(format!("{url}: record visits {actual:?}, expected {expected:?}"));
                }
            }
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

#[test]
fn the_scene_projection_reads_each_record_once() {
    scene_read_law::<false>().unwrap();
}

#[test]
fn seeded_an_extra_scene_record_visit_is_refused() {
    let refusal = scene_read_law::<true>().unwrap_err();
    assert_eq!(refusal.matches("record visits").count(), 8, "{refusal}");
    println!("seed refused: {refusal}");
}
