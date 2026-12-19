use super::{parse_nm_symbol_line, HashSet, Result};
use exact_plan::Plan;

pub(super) fn verify(plan: &Plan, calls: bool, dex: &HashSet<String>, symbols: &str) -> Result<()> {
    let open_url = exact_core_plan::open_url_required(plan);
    let settings = plan.root_settings_required();
    let placement = exact_core_plan::lists::places(plan);
    let wake = exact_core_plan::wakelock_required(plan);
    let date = exact_core_plan::needs_date_picker(plan);
    let wall_clock = exact_origin_state::time::reads_wall_clock(plan);
    // These bridges use the JNI short name. No identifier needs escaping.
    let classes: &[(&str, bool, &[&str])] = &[
        ("ExactPickerHost", date, &[]),
        ("ExactPickerHostStubKt", false, &[]),
        ("PlacementNative", placement, &["scale", "answer", "scroll"]),
        ("SettingsNative", settings, &["createApp"]),
        ("LocalCalls", calls, &["take", "complete", "sample"]),
        ("app.GeneratedLocalCalls", calls, &[]),
        ("power.WakeNative", wake, &["takeDelta"]),
        ("WallClockNative", wall_clock, &["create", "refresh"]),
        ("OpenUrlNative", open_url, &["take"]),
    ];
    let exports: HashSet<_> = symbols
        .lines()
        .filter_map(parse_nm_symbol_line)
        .filter_map(|(ty, name)| matches!(ty, 'T' | 'W').then_some(name))
        .collect();
    for &(class, required, methods) in classes {
        let name = format!("exact.android.{class}");
        if dex.contains(&name) != required {
            return Err(format!("DEX class {name} mismatch (required={required})"));
        }
        for method in methods {
            let symbol = format!("Java_{}_{method}", name.replace('.', "_"));
            if exports.contains(symbol.as_str()) != required {
                return Err(format!(
                    "JNI export {symbol} mismatch (required={required})"
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;
