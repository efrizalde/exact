//! Open one user-selected library per process and a store per window.
use super::*;
use std::path::PathBuf;

#[cfg(test)]
#[path = "../../tests/desktop/stores.rs"]
mod tests;

pub fn run<const MOTION: bool>() -> Result<(), String> {
    let provider = api::MotionWindow::Documents.presenter(MOTION);
    let Some((bundle, dev, entry)) = entry::package_for::<MOTION>(provider)? else {
        return Ok(());
    };
    let (mut app, plan) =
        bundle.decode(|data| api::script::decode_window::<MOTION>(data, provider))?;
    entry.check(&plan)?;
    let Some(api::Payload::Documents(binding, module)) = app.payload.take() else {
        return Err("Missing document binding".into());
    };
    if app.dev != dev {
        return Err("Start development libraries with exact dev linux".into());
    }
    let library = if dev {
        let project = std::env::current_dir().map_err(|e| e.to_string())?;
        development(data_root()?, &project)?
    } else {
        let Some(path) = select_folder()? else {
            return Ok(());
        };
        path
    };
    windows::run::<MOTION, _>(app, plan, entry, dev, move |plan| {
        open(
            library.clone(),
            plan.clone(),
            module.clone(),
            (*binding).clone(),
        )
    })
}

fn development(data: PathBuf, project: &std::path::Path) -> Result<PathBuf, String> {
    use sha2::{Digest, Sha256};
    let project = project.canonicalize().map_err(|e| e.to_string())?;
    let key = Sha256::digest(project.as_os_str().as_encoded_bytes());
    Ok(data.join("development-libraries").join(format!("{key:x}")))
}

fn select_folder() -> Result<Option<PathBuf>, String> {
    gtk4::init().map_err(|e| e.to_string())?;
    let dialog = gtk4::FileDialog::builder()
        .title("Choose a folder for the document library")
        .accept_label("Open Library")
        .build();
    let selection =
        glib::MainContext::default().block_on(dialog.select_folder_future(None::<&Window>));
    match selection {
        Ok(folder) => folder
            .path()
            .map(Some)
            .ok_or_else(|| "Choose a local library folder".into()),
        Err(e)
            if e.matches(gtk4::DialogError::Dismissed)
                || e.matches(gtk4::DialogError::Cancelled) =>
        {
            Ok(None)
        }
        Err(e) => Err(e.to_string()),
    }
}

mod fieldbook {
    include!("../../../../apps/fieldbook/store.rs");
}

struct Linked {
    spec: api::documents::Adapter,
    mount: fn(PathBuf) -> Result<script::Store, String>,
}

const LIBRARIES: &[Linked] = &[Linked {
    spec: api::documents::FIELDBOOK,
    mount: |path| {
        let mut store = fieldbook::Store::open(path)?;
        Ok(Box::new(move |source, args| store.call(source, args)))
    },
}];

fn open(
    root: PathBuf,
    plan: exact_plan::Plan,
    module: Vec<u8>,
    binding: api::documents::Binding,
) -> Result<impl crate::Calls, String> {
    open_linked(root, plan, module, binding, LIBRARIES)
}

fn open_linked(
    root: PathBuf,
    plan: exact_plan::Plan,
    module: Vec<u8>,
    binding: api::documents::Binding,
    linked: &[Linked],
) -> Result<impl crate::Calls + use<>, String> {
    let entry = linked
        .iter()
        .find(|e| e.spec.name == binding.adapter && e.spec.version == binding.version)
        .ok_or("Install a Linux toolchain with the requested document adapter")?;
    binding.check(&plan, std::slice::from_ref(&entry.spec))?;
    let path = root.join(format!("{}-v{}", entry.spec.name, entry.spec.version));
    let call = (entry.mount)(path)?;
    script::Worker::<true>::open(plan, module, Some((binding.sources, call)))
}
