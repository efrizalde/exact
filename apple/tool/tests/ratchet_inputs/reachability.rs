use exact_apple_tool::ledger::live_symbols;

type Comparison<T> = Result<T, String>;

pub(super) fn turn_record_readers(map: &[u8]) -> Comparison<Vec<&'static str>> {
    let entries = [
        "_exact_session_drive",
        "_exact_clock_shown_drive",
        "_exact_app_calls_exchange",
    ];
    Ok(live_symbols(map)
        .map_err(String::from)?
        .into_iter()
        .filter_map(|row| entries.into_iter().find(|name| row == name.as_bytes()))
        .collect())
}

pub(super) fn require_no_turn_record_readers(app: &str, map: &[u8]) -> Comparison<()> {
    let readers = turn_record_readers(map).map_err(|error| format!("{app}: {error}"))?;
    if !readers.is_empty() {
        return Err(format!(
            "{app}: device release links turn-record readers {}; keep inspection in simulator and development links",
            readers.join(", ")
        ));
    }
    Ok(())
}

/// Live symbols of the list window's measurement (`engine/core-plan/src/state/list/feedback.rs`).
pub(super) fn collection_window_symbols(map: &[u8]) -> Comparison<Vec<&[u8]>> {
    let needle = b"measure_window";
    Ok(live_symbols(map)
        .map_err(String::from)?
        .into_iter()
        .filter(|name| name.windows(needle.len()).any(|part| part == needle))
        .collect())
}

pub(super) fn require_collection_window_selection(
    app: &str,
    selects_lists: bool,
    windows: &[&[u8]],
) -> Comparison<()> {
    match (selects_lists, windows.first()) {
        (false, Some(first)) => Err(format!(
            "{app}: device release links {} live collection window symbols (first {}); a product that selects no lists entry must not link the collection window; find what takes its address at construction",
            windows.len(),
            String::from_utf8_lossy(first)
        )),
        (true, None) => Err(format!(
            "{app}: a product that selects the lists entry has no live collection window symbols; update the matcher"
        )),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAP_HEADER: &str = "# Symbols:\n# Address\tSize\tFile  Name\n";
    const MAIN_ROW: &str = "0x1000\t0x4\t[  1] _main\n";

    #[test]
    fn only_live_turn_record_readers_refuse_a_device_release() {
        let main = format!("{MAP_HEADER}{MAIN_ROW}");
        let readers = [
            "_exact_session_drive",
            "_exact_clock_shown_drive",
            "_exact_app_calls_exchange",
        ];
        for reader in readers {
            let live = format!("{main}0x1004\t0x2\t[  1] {reader}\n");
            let failure = require_no_turn_record_readers("Notes", live.as_bytes()).unwrap_err();
            assert!(failure.contains(&format!(
                "device release links turn-record readers {reader}"
            )));
            let dead = format!("{main}# Dead Stripped Symbols:\n<<dead>>\t0x2\t[  1] {reader}\n");
            require_no_turn_record_readers("Notes", dead.as_bytes()).unwrap();
        }
        assert!(require_no_turn_record_readers("Notes", b"").is_err());
    }

    #[test]
    fn live_collection_windows_follow_the_device_registry_selection() {
        let main = format!("{MAP_HEADER}{MAIN_ROW}");
        let window = "__RNvMNtNtNt15exact_core_plan5state4list8feedback7Session14measure_window";
        let live = format!("{main}0x1004\t0x2\t[  1] {window}\n0x1006\t0x2\t[  1] {window}.1\n");
        let windows = collection_window_symbols(live.as_bytes()).unwrap();
        require_collection_window_selection("List", true, &windows).unwrap();
        let failure = require_collection_window_selection("Hello", false, &windows).unwrap_err();
        assert_eq!(
        failure,
        format!("Hello: device release links 2 live collection window symbols (first {window}); a product that selects no lists entry must not link the collection window; find what takes its address at construction")
    );
        let dead = format!("{main}# Dead Stripped Symbols:\n<<dead>>\t0x2\t[  1] {window}\n");
        let windows = collection_window_symbols(dead.as_bytes()).unwrap();
        require_collection_window_selection("Hello", false, &windows).unwrap();
        let failure = require_collection_window_selection("List", true, &windows).unwrap_err();
        assert_eq!(
        failure,
        "List: a product that selects the lists entry has no live collection window symbols; update the matcher"
    );
        assert!(collection_window_symbols(b"").is_err());
    }
}
