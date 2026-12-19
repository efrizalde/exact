//! Standalone sessions that need code outside the prebuilt catalogues.
use super::{catalogue_flags, core_product, push_rustflags, rust_archive_in, swift_hooks};
use crate::{run, Failure, Result};
use std::path::PathBuf;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SessionArchive {
    pub gestures: bool,
    pub ibex_carrier: bool,
    pub select_control: bool,
    pub switch_control: bool,
    pub key_routes: bool,
    pub wall_clock: bool,
}

/// Opt-in pre-warm of the `ibex-carrier` staticlibs for full-stack apps (`LLP 1208`, `P9`).
/// Never run during default `prebuild` so pure Contract+Rust users pay zero Ibex build cost.
pub fn prebuild_ibex_carrier(simulator: bool) -> Result<()> {
    let target = super::catalogue::target(simulator);
    for piece in ["session", "shown", "images_shown"] {
        SessionArchive {
            ibex_carrier: true,
            ..Default::default()
        }
        .build(target, "rust-native", piece)?;
    }
    Ok(())
}

impl SessionArchive {
    pub(super) fn for_plan(plan: &exact_plan::Plan, ibex_carrier: bool) -> Option<Self> {
        let archive = Self {
            gestures: swift_hooks::needs_gesture_bridge(plan),
            ibex_carrier,
            select_control: crate::selection::select_control(plan, false, false),
            switch_control: crate::selection::switch_control(plan, false, false),
            key_routes: crate::selection::window_keys(plan),
            wall_clock: exact_origin_state::time::reads_wall_clock(plan),
        };
        (archive != Self::default()).then_some(archive)
    }

    fn recipe(self, target: &str, catalogue: &str, piece: &str) -> (String, String, Vec<String>) {
        let mut dir = format!("target/skelios/{catalogue}");
        let mut features = Vec::new();
        let prefix = match piece {
            "session" | "image_reports" => "",
            _ => "exact-apple-session/",
        };
        if self.gestures {
            dir.push_str("-gestures");
            features.push(format!("{prefix}gestures"));
        }
        if self.ibex_carrier {
            dir.push_str("-ibex");
            features.push(format!("{prefix}ibex-carrier"));
        }

        let mut flags = Vec::new();
        catalogue_flags(&mut flags, catalogue, false);
        for (needed, suffix, flag) in [
            (catalogue.ends_with("-images"), "", "exact_vector_images"),
            (self.key_routes, "-keys", "exact_key_routes"),
            (self.select_control, "-select", "exact_select_control"),
            (self.switch_control, "-switch", "exact_switch_control"),
            (self.wall_clock, "-wall-clock", "exact_wall_clock"),
        ] {
            if needed {
                dir.push_str(suffix);
                flags.extend(["--cfg", flag]);
            }
        }
        let package = format!("exact-apple-{}", piece.replace('_', "-"));
        let mut args = rust_archive_in(target, &dir, &package);
        if !features.is_empty() {
            args.extend(["--features".into(), features.join(",")]);
        }
        push_rustflags(&mut args, &flags);
        args.push("--message-format=json-render-diagnostics".into());
        (package, format!("exact_apple_{piece}"), args)
    }

    pub(super) fn build(self, target: &str, catalogue: &str, piece: &str) -> Result<PathBuf> {
        let (package, library, args) = self.recipe(target, catalogue, piece);
        let messages = run("cargo", &args)?;
        core_product::artifact_archive(&messages, &library)
            .ok_or_else(|| Failure::Internal(format!("Cargo did not report the {package} archive")))
    }
}

#[cfg(test)]
#[path = "session_archive_tests.rs"]
mod tests;
