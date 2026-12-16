use super::{drawing, frames, region::label};
use exact_core::sub_arena::{SubArenaId, SubArenaQuota};
use exact_sdui_host::{RemoteRegion, WidgetHost, WidgetRegion, WidgetRenderState};
use exact_sdui_server::demo;
use exact_sdui_wire::ScalarValue;
use gtk4::prelude::*;
use sha2::{Digest, Sha256};
pub(super) fn error(e: impl std::fmt::Debug) -> String {
    format!("{e:?}")
}

pub(super) fn mounted(
    host: &mut WidgetHost,
    arena: u32,
    bytes: &[u8],
) -> Result<WidgetRegion, String> {
    let hash = u64::from_le_bytes(Sha256::digest(bytes)[..8].try_into().unwrap());
    let id = u64::from(arena);
    let mut widget = WidgetRegion::new(SubArenaId(arena), id, hash, "This widget is unavailable");
    widget
        .mount_skeleton_frame(host, bytes, SubArenaQuota::SANDBOXED_DEFAULT)
        .map_err(error)?;
    if matches!(widget.state, WidgetRenderState::Mounted { .. }) {
        host.acknowledge_and_bless(id, hash)
            .ok_or("no committed widget")?;
    } else {
        host.acknowledge_committed_revision();
    }
    Ok(widget)
}

pub(super) fn screen() -> RemoteRegion {
    let manifest = demo::demo_manifest();
    RemoteRegion::new(
        SubArenaId(1),
        manifest.envelope_digest(),
        manifest.components.into_iter().map(|c| c.name),
        manifest.server_actions,
    )
}

pub(super) fn clicks(feed: &RemoteRegion, component: &str, slot: &str) -> f64 {
    match feed
        .islands
        .get(&(component.to_owned(), slot.to_owned()))
        .and_then(|i| i.local_state.get("clicks"))
    {
        Some(ScalarValue::Number(n)) => *n,
        _ => 0.,
    }
}

pub(super) fn press_quiz(
    host: &mut WidgetHost,
    quiz: &mut WidgetRegion,
    node: u16,
    rev: u32,
) -> Result<Option<String>, String> {
    if rev != quiz.projected.revision {
        return Ok(None);
    }
    let outcome = quiz.press_node(host, node.into(), true).map_err(error)?;
    host.acknowledge_committed_revision();
    if let Some((name, value)) = outcome.emitted_event {
        let data = exact_sdui_wire::encode_length_prefixed_event(&name, &value).map_err(error)?;
        return Ok(Some(format!("Local event · {name} · {} bytes", data.len())));
    }
    Ok(None)
}
pub(super) fn show_diagrams(diagrams: &gtk4::Box, leaves: &frames::Leaves) -> Result<(), String> {
    diagrams.append(&label("Monthly payment", "lead"));
    let math = exact_sdui_host::lower_math_leaf(&leaves.equation, 24., false).map_err(error)?;
    diagrams.append(&drawing::leaf(&math, "Monthly payment formula")?);
    diagrams.append(&label("From server to screen", "lead"));
    let flow = exact_sdui_host::lower_diagram_leaf(&leaves.diagram, Some(&leaves.labels))
        .map_err(error)?;
    diagrams.append(&drawing::leaf(
        &flow,
        "How a server screen or widget reaches the app",
    )?);

    Ok(())
}

pub(super) fn show_preview(preview: &gtk4::Box) {
    preview.append(&label("Orbital double pendulum", "lead"));
    preview.append(&drawing::preview());
    preview.append(&label(
        "Interactive browser artifacts are unavailable in this build. No browser or remote script runs here.",
        "",
    ));
}
