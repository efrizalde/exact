//! Reuse only the native archive whose recipe and generated links match this build.
//! The pack comes from a trusted build directory supplied by the caller.
use super::{core_archive_recipe, SelectedPlan};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub(super) const DIRECTORY: &str = "MacHostPack";

#[derive(Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Record {
    format: u8,
    builder: String,
    recipe: String,
    archive: String,
}

pub(super) fn digest(file: &Path) -> Result<String, String> {
    let mut input = fs::File::open(file).map_err(|e| format!("read {}: {e}", file.display()))?;
    let mut sha = Sha256::new();
    std::io::copy(&mut input, &mut sha).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", sha.finalize()))
}

// Plan admission always runs. Only a published development archive can
// read a different layout from a new plan without relinking its engine.
fn pack_links<'a>(selected: &SelectedPlan, links: &'a str) -> Option<&'a str> {
    let plan = &selected.archive_plan;
    let dynamic = plan.development
        && plan.appkit_host
        && (plan.app_modules || plan.app_module_views)
        && plan.mac_store.is_none()
        && !plan.images
        && !plan.tier2
        && !plan.wakelock;
    (!dynamic).then_some(links)
}

pub(super) fn archive(
    work: &Path,
    stage: &Path,
    selected: &SelectedPlan,
    links: &str,
    release: &super::ReleaseOptions<'_>,
) -> Result<PathBuf, String> {
    let builder = || std::env::current_exe().map_err(|e| e.to_string());
    if let Some(pack) = release.host_pack {
        return import(&builder()?, pack, selected, links, stage)
            .map_err(|why| format!("{}{why}", super::HOST_PACK_ERROR));
    }
    let product = if release.export_host_pack {
        pack_links(selected, links)
    } else {
        Some(links)
    };
    let archive = super::build_target_core_archive(work, &selected.archive_plan, product)
        .map_err(|e| format!("build macOS Rust staticlib: {e:?}"))?;
    if release.export_host_pack {
        export(
            &builder()?,
            &stage.join(DIRECTORY),
            selected,
            links,
            &archive,
        )?;
    }
    Ok(archive)
}

fn recipe(selected: &SelectedPlan, links: &str) -> Result<String, String> {
    let plan = &selected.archive_plan;
    let links = pack_links(selected, links);
    let args = core_archive_recipe("target", plan, links.map(|_| "core-links.rs"))
        .map_err(|e| format!("Mac host recipe: {e:?}"))?;
    let store = plan.mac_store.as_deref().map(digest).transpose()?;
    let inputs = serde_json::to_vec(&(
        args,
        &plan.deployment_target,
        links,
        store,
        &plan.mac_store_sources,
    ))
    .map_err(|e| e.to_string())?;
    Ok(format!("{:x}", Sha256::digest(inputs)))
}

fn record(
    builder: &Path,
    selected: &SelectedPlan,
    links: &str,
    archive: &Path,
) -> Result<Record, String> {
    Ok(Record {
        format: 1,
        builder: digest(builder)?,
        recipe: recipe(selected, links)?,
        archive: digest(archive)?,
    })
}

pub(super) fn export(
    builder: &Path,
    dir: &Path,
    selected: &SelectedPlan,
    links: &str,
    archive: &Path,
) -> Result<(), String> {
    fs::create_dir(dir).map_err(|e| e.to_string())?;
    let copy = dir.join("host.a");
    fs::copy(archive, &copy).map_err(|e| format!("copy Mac host archive: {e}"))?;
    let manifest =
        serde_json::to_vec(&record(builder, selected, links, &copy)?).map_err(|e| e.to_string())?;
    fs::write(dir.join("host.json"), manifest).map_err(|e| e.to_string())
}

pub(super) fn import(
    builder: &Path,
    dir: &Path,
    selected: &SelectedPlan,
    links: &str,
    stage: &Path,
) -> Result<PathBuf, String> {
    let selected_dir;
    let dir = if dir.join("index.json").is_file() {
        let key = recipe(selected, links)?;
        let recipes: Vec<String> =
            serde_json::from_slice(&fs::read(dir.join("index.json")).map_err(|e| e.to_string())?)
                .map_err(|e| format!("invalid macOS host index: {e}"))?;
        if !recipes.contains(&key) {
            return Err(format!("This toolchain lacks macOS host {key}. Select a toolchain release that includes this feature set."));
        }
        selected_dir = dir.join(key);
        selected_dir.as_path()
    } else {
        dir
    };
    let manifest = fs::read(dir.join("host.json")).map_err(|e| format!("read host.json: {e}"))?;
    let expected: Record =
        serde_json::from_slice(&manifest).map_err(|e| format!("invalid host.json: {e}"))?;
    let copy = stage.join("host.a");
    fs::copy(dir.join("host.a"), &copy).map_err(|e| format!("read Mac host archive: {e}"))?;
    if record(builder, selected, links, &copy)? != expected {
        return Err(
            "Mac host archive, CLI or app links changed. Rebuild with --export-host-pack".into(),
        );
    }
    Ok(copy)
}

#[cfg(test)]
#[path = "prebuilt_tests.rs"]
mod tests;
