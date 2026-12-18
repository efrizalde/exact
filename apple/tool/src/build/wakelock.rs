//! Link the UIKit wake reader for a plan that binds `wakelock` (LLP 1172.008.001 D2).

use std::fmt::Write;
use std::path::PathBuf;

/// Link `Wakelock.swift` and the session's reader where the archive holds the wake result.
/// Elsewhere the views' empty hooks stand, so a product whose plan binds no `wakelock`
/// links nothing of it.
pub(super) fn link(
    selected: bool,
    prefix: &str,
    header: &mut String,
    registry: &mut String,
    sources: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if !selected {
        return Ok(());
    }
    if prefix == "exact_worker_" {
        return Err(
            "wakelock is read on the main thread; set apple.workerEngine to false in app.json"
                .into(),
        );
    }
    register(prefix, header, registry);
    let dir = crate::root().join("apple/wakelock");
    sources.push(dir.join("WakeCombiner.swift"));
    sources.push(dir.join("Wakelock.swift"));
    Ok(())
}

/// Both Apple hosts read the same committed record, including from an AppKit worker.
pub fn register(prefix: &str, header: &mut String, registry: &mut String) {
    header.push_str(
        "typedef struct { uint64_t incarnation; uint64_t revision; bool held; } ExactWakeRecord;\n",
    );
    writeln!(header, "bool {prefix}wakelock(void *, ExactWakeRecord *);").unwrap();
    writeln!(registry, "let readWakelock = {prefix}wakelock").unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linked(selected: bool, prefix: &str) -> Result<(String, String, Vec<String>), String> {
        let (mut header, mut registry, mut sources) = (String::new(), String::new(), Vec::new());
        link(selected, prefix, &mut header, &mut registry, &mut sources)?;
        let names = sources
            .iter()
            .map(|p| p.file_name().unwrap().to_str().unwrap().to_owned())
            .collect();
        Ok((header, registry, names))
    }

    #[test]
    fn the_reader_links_only_where_the_plan_binds_wakelock() {
        assert_eq!(linked(false, "exact_session_").unwrap(), Default::default());
        let (header, registry, sources) = linked(true, "exact_clock_shown_").unwrap();
        assert!(header.contains("bool exact_clock_shown_wakelock(void *, ExactWakeRecord *);"));
        assert!(registry.contains("let readWakelock = exact_clock_shown_wakelock"));
        assert_eq!(sources, ["WakeCombiner.swift", "Wakelock.swift"]);
        let error = linked(true, "exact_worker_").unwrap_err();
        assert!(error.contains("workerEngine"), "{error}");
    }

    #[test]
    fn selection_follows_a_bound_wakelock() {
        for (property, bound) in [
            (r#"wakelock="screen""#, true),
            (r#"wakelock="none""#, true),
            (r#"wakelock=(on ? "screen" : "none")"#, true),
            ("", false),
        ] {
            let plan = contract::compile(&format!(
                "component App\n  state on = true\n  view\n    column {property}\n      text \"a\"\n"
            ))
            .unwrap();
            assert_eq!(
                exact_core_plan::wakelock_required(&plan),
                bound,
                "{property}"
            );
        }
    }
    /// P9: hello binds no `wakelock`, so it selects neither the holders nor the reader.
    #[test]
    fn hello_links_nothing_of_the_wake_result() {
        use super::super::{core_product, BuildAction};
        let hello = contract::compile_path(&crate::root().join("apps/hello/app.contract")).unwrap();
        let player = contract::compile(
            "component App\n  view\n    column wakelock=\"screen\"\n      text \"a\"\n",
        )
        .unwrap();
        for (plan, selected) in [(&hello, false), (&player, true)] {
            let mut product =
                core_product::Selected::of(&BuildAction::LinkOwn(core_product::Own::Core));
            product
                .select_app_providers(plan, &serde_json::Value::Null, true)
                .unwrap();
            assert_eq!(product.wakelock, selected);
            let (header, registry, sources) = linked(product.wakelock, "exact_session_").unwrap();
            assert_eq!(sources.is_empty(), !selected);
            assert_eq!(header.is_empty() && registry.is_empty(), !selected);
        }
        // An ordinary product is promoted to a per-app core; a shared archive refuses.
        let mut ordinary = core_product::Selected::of(&BuildAction::Link);
        ordinary
            .select_app_providers(&player, &serde_json::Value::Null, true)
            .unwrap();
        assert!(ordinary.is_core() && ordinary.wakelock);
        let mut seed = core_product::Selected::of(&BuildAction::LinkOwn(core_product::Own::Seed));
        assert!(seed
            .select_app_providers(&player, &serde_json::Value::Null, true)
            .is_err());
        let mut resident = core_product::Selected::of(&BuildAction::Link);
        assert!(resident
            .select_app_providers(&player, &serde_json::Value::Null, false)
            .is_err());
    }

    #[test]
    fn resident_refuses_a_bound_wakelock_before_launch() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path();
        std::fs::write(
            app.join("app.json"),
            r#"{"app":{"id":"dev.exact.wake","name":"Wake"}}"#,
        )
        .unwrap();
        std::fs::write(
            app.join("app.contract"),
            "component App\n  view\n    column wakelock=\"screen\"\n      text \"a\"\n",
        )
        .unwrap();
        let error = super::super::resident::Resident::preflight("wake", app).unwrap_err();
        assert!(error.to_string().contains("wakelock"), "{error}");
    }

    /// The iOS check refuses `wakelock` exactly where the build would: a world or
    /// account-origin product, and refuses `orientationlock` there too.
    #[test]
    fn the_check_refuses_wakelock_where_the_build_links_no_reader() {
        let keys = |manifest: &str, is_origin: bool, property: &str| {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("app.json"), manifest).unwrap();
            let plan = contract::compile(&format!(
                "component App\n  view\n    column {property}\n      text \"a\"\n"
            ))
            .unwrap();
            let refusals = crate::admit::check_ios_plan(&plan, dir.path(), is_origin, true)
                .err()
                .unwrap_or_default();
            refusals
                .into_iter()
                .filter_map(|r| r.key)
                .filter(|k| k.starts_with("prop."))
                .collect::<Vec<_>>()
        };
        let plain = r#"{"app":{"id":"dev.exact.wake","name":"Wake"}}"#;
        let world = r#"{"app":{"id":"dev.exact.wake","name":"Wake"},"worlds":{"world":"exact-game-vector-swarm"}}"#;
        assert!(keys(plain, false, r#"wakelock="screen""#).is_empty());
        assert_eq!(
            keys(world, false, r#"wakelock="screen""#),
            ["prop.wakelock"]
        );
        assert_eq!(keys(plain, true, r#"wakelock="screen""#), ["prop.wakelock"]);
        assert_eq!(
            keys(plain, true, r#"orientationlock="portrait""#),
            ["prop.orientationlock"]
        );
        // Selection says the same for a product that is not standalone.
        let plan = contract::compile(
            "component App\n  view\n    column wakelock=\"screen\"\n      text \"a\"\n",
        )
        .unwrap();
        let mut product =
            super::super::core_product::Selected::of(&super::super::BuildAction::Link);
        assert_eq!(
            product
                .select_app_providers(&plan, &serde_json::Value::Null, false)
                .unwrap_err(),
            exact_apple_stamp::classify::unlinked_wakelock(&plan)
                .unwrap()
                .1
        );
    }
}
