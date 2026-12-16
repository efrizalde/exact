//! Exercise the local reader beside the GTK virtual list (LLP 1231.000 D20).
#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    use exact_linux::desktop::{present, reader::Documents};
    let Some(dir) = std::env::args_os().nth(1) else {
        return Err("usage: gtk-reader path/to/project".into());
    };
    let root = std::path::Path::new(&dir);
    let plan = contract::compile_path(&root.join("app.contract")).map_err(|e| format!("{e:?}"))?;
    if !plan.sources.is_empty() || !exact_core_link::reader::selected(&plan) {
        return Err("the trial requires a local document".into());
    }
    let docs = Documents::read(&plan, root)?;
    let app = exact_linux_api::App {
        id: "org.exact.reader".into(),
        name: "Exact Reader".into(),
        dev: false,
        regions: None,
        workspace: None,
        binding: None,
        payload: None,
        world: None,
        images: Default::default(),
        vectors: Default::default(),
    };
    present(app, plan, false, move |_| Ok(docs))
}
#[cfg(not(target_os = "linux"))]
fn main() {}
