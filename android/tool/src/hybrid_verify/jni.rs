use super::{parse_nm_symbol_line, HashSet, Result};
use exact_plan::Plan;

pub(super) fn verify(plan: &Plan, calls: bool, dex: &HashSet<String>, symbols: &str) -> Result<()> {
    let open_url = exact_core_plan::open_url_required(plan);
    let settings = plan.root_settings_required();
    let wake = exact_core_plan::wakelock_required(plan);
    let date = exact_core_plan::needs_date_picker(plan);
    let wall_clock = exact_origin_state::time::reads_wall_clock(plan);
    for (name, required) in [
        ("exact.android.ExactPickerHost", date),
        ("exact.android.ExactPickerHostStubKt", false),
        ("exact.android.SettingsNative", settings),
        ("exact.android.LocalCalls", calls),
        ("exact.android.app.GeneratedLocalCalls", calls),
        ("exact.android.power.WakeNative", wake),
        ("exact.android.WallClockNative", wall_clock),
        ("exact.android.OpenUrlNative", open_url),
    ] {
        if dex.contains(name) != required {
            return Err(format!("DEX class {name} mismatch (required={required})"));
        }
    }
    for (name, required) in [
        ("Java_exact_android_SettingsNative_createApp", settings),
        ("Java_exact_android_LocalCalls_take", calls),
        ("Java_exact_android_LocalCalls_complete", calls),
        ("Java_exact_android_LocalCalls_sample", calls),
        ("Java_exact_android_power_WakeNative_takeDelta", wake),
        ("Java_exact_android_WallClockNative_create", wall_clock),
        ("Java_exact_android_WallClockNative_refresh", wall_clock),
        ("Java_exact_android_OpenUrlNative_take", open_url),
    ] {
        let exported = symbols
            .lines()
            .filter_map(parse_nm_symbol_line)
            .any(|(ty, symbol)| matches!(ty, 'T' | 'W') && symbol == name);
        if exported != required {
            return Err(format!("JNI export {name} mismatch (required={required})"));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "wake_tests.rs"]
mod tests;
