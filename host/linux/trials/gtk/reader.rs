//! Exercise the local reader beside the GTK virtual list (LLP 1231.000 D20).
#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    use exact_linux::desktop::{present, reader::Documents};
    let mut args = std::env::args_os().skip(1);
    let Some(dir) = args.next() else {
        return Err("usage: gtk-reader path/to/project".into());
    };
    let root = std::path::Path::new(&dir);
    let plan = contract::compile_path(&root.join("app.contract")).map_err(|e| format!("{e:?}"))?;
    if !plan.sources.is_empty() || !exact_core_link::reader::selected(&plan) {
        return Err("the trial requires a local document".into());
    }
    let docs = match args.next() {
        None => Documents::read(&plan, root)?,
        #[cfg(feature = "guest-trial")]
        Some(flag) if flag == "--bundle" => {
            let paths: Vec<_> = args.collect();
            let names: Option<Vec<_>> = paths.iter().map(|p| p.to_str()).collect();
            Documents::bundled(&plan, root, &names.ok_or("Use UTF-8 page asset names.")?)?
        }
        _ => return Err("Unexpected reader arguments. Build guest-trial for --bundle.".into()),
    };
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
