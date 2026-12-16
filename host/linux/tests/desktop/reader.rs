use exact_linux_api::describe;
use std::fs;

fn frame(src: &str, sandbox: &str) -> exact_plan::Plan {
    contract::compile(&format!(
        "component App:\n  view:\n    iframe \"{src}\" sandbox=\"{sandbox}\" width=480\n"
    ))
    .unwrap()
}

#[test]
fn seeded_reader_requires_an_offline_document_and_a_qualified_provider() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let refuse = |plan: &exact_plan::Plan| describe(root, plan, false).unwrap_err();
    let file = frame("/note.html", "");
    assert!(refuse(&file).contains("cannot read"));
    fs::write(root.join("note.html"), [0xff]).unwrap();
    assert!(refuse(&file).contains("UTF-8"));
    fs::write(root.join("note.html"), "<p>Draft</p>").unwrap();
    let unavailable = |p: &exact_plan::Plan| {
        let message = refuse(p);
        assert!(
            message.contains("reader") && message.contains("unqualified"),
            "{message}"
        );
    };
    unavailable(&file);
    unavailable(&frame("data:text/html;charset=utf-8;base64,SGk=", ""));
    assert!(refuse(&frame("note.html", "allow-scripts")).contains("empty sandbox"));
    for src in [
        "../note.html",
        "https://example.invalid/note.html",
        "data:text/plain,Hi",
    ] {
        assert!(refuse(&frame(src, "")).contains("local HTML"));
    }
    fs::write(root.join("delivery.json"), "{}").unwrap();
    assert!(refuse(&file).contains("delivery.json"));
}
