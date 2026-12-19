const _: &str = include_str!("../ratchets/root_submit.toml");
#[allow(dead_code)]
#[path = "support/records.rs"]
mod recorded;
use std::path::{Path, PathBuf};
fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}
#[test]
fn submit_uses_a_native_form_and_keeps_input_delivery() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::copy(
        root().join("apps/hello/app.json"),
        dir.path().join("app.json"),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("app.contract"),
        include_str!("root-submit.contract"),
    )
    .unwrap();
    let out = dir.path().join("site");
    let built = exact_static_web::build(&exact_static_web::Build {
        app: dir.path().into(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    if include_str!("root-awaited.json").contains("native submit") {
        assert_ne!(built.exit_code, 0);
        assert!(built.findings[0].message.contains("submit"));
        return;
    }
    assert_eq!(built.exit_code, 0, "{:?}", built.findings);
    let html = std::fs::read_to_string(out.join("index.html")).unwrap();
    assert!(html.contains("<form"));
    let plan = contract::compile_path(&dir.path().join("app.contract")).unwrap();
    #[path = "support/core_engine.rs"]
    mod core_engine;
    let mut runner = core_engine::TestRunner::boot(plan, (), Default::default(), "/").unwrap();
    let mut frames = vec![];
    for event in [
        None,
        Some(core_engine::TestEvent::Input("invalid".into())),
        Some(core_engine::TestEvent::Submit),
        Some(core_engine::TestEvent::Input(
            "valid@example.invalid".into(),
        )),
        Some(core_engine::TestEvent::Submit),
        Some(core_engine::TestEvent::Submit),
    ] {
        if let Some(event) = event {
            let k = runner.kernel().find_by_test_id("field")[0];
            let id = runner.kernel().node_by_key(k).unwrap().id;
            runner.dispatch(id, event).unwrap();
        }
        let mut row = serde_json::Map::new();
        for id in ["trace", "value"] {
            let k = runner.kernel().find_by_test_id(id)[0];
            row.insert(
                id.into(),
                runner
                    .kernel()
                    .node_by_key(k)
                    .unwrap()
                    .props
                    .str(exact_kernel_style::PropId::Text)
                    .unwrap()
                    .into(),
            );
        }
        frames.push(row);
    }
    let helper = html
        .split_once("r.addEventListener('submit'")
        .unwrap()
        .1
        .split_once("function patch(")
        .unwrap()
        .0;
    let hook="if(row.events){for(const event of row.events)attachEvent(node,event);node.onclick=null;node._press=null;}else ";
    assert!(html.contains(hook));
    let caret = "if(fresh&&row.tag==='input'&&node.selectionEnd)node.selectionEnd=0;";
    assert_eq!(html.matches(caret).count(), 1);
    let helper = format!("r.addEventListener('submit'{helper}{hook}&&!row.events{caret}");
    use std::io::Write;
    let mut compressed = vec![];
    {
        let mut c = brotli::CompressorWriter::new(&mut compressed, 4096, 11, 22);
        c.write_all(helper.as_bytes()).unwrap();
    }
    let limits: toml::Value = recorded::ratchets();
    for (key, n) in [("raw", helper.len()), ("brotli", compressed.len())] {
        let cap = limits["root_submit"][key].as_integer().unwrap() as usize;
        assert!(n <= cap, "submit {key}={n}/{cap}");
    }
    println!(
        "SUBMIT_HELPER={}/{} raw/Brotli",
        helper.len(),
        compressed.len()
    );
    if let Ok(path) = std::env::var("EXACT_ROOT_SUBMIT") {
        std::fs::write(
            path,
            serde_json::to_vec(&serde_json::json!({"html":html,"frames":frames})).unwrap(),
        )
        .unwrap();
    }
}
