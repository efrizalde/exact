use super::{min_strict_acks, SIGKILL_CUTS};
use std::{
    collections::{BTreeMap, BTreeSet},
    env::VarError,
    path::{Path, PathBuf},
};

pub(crate) const IOS_SIM_TARGET: &str = "aarch64-apple-ios-sim";
pub(crate) const APPLE_FULLFSYNC_RECEIPT: &str =
    "apple fullfsync boundary verified: dev_null barrier refused with ENODEV";
pub(crate) const CUTS_TESTS: [&str; 4] = [
    "native::cuts_tests::cut_preserves_promised_prefix",
    "native::cuts_tests::the_reader_keeps_the_recovered_rows_through_a_second_cut",
    "native::cuts_tests::seeded_root_slot_before_its_appended_file_is_synced_is_refused",
    "native::names_tests::native_barrier_uses_apple_fullfsync_boundary",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CommandOutput {
    pub(crate) code: Option<i32>,
    pub(crate) success: bool,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum EnvError {
    Unavailable(String),
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SimulatorPin {
    pub(crate) runtime: String,
    pub(crate) device_type: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ValidatedPin {
    pub(crate) runtime_version: String,
    pub(crate) device_name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SigkillReceipt {
    pub(crate) udid: String,
    pub(crate) cuts: usize,
    pub(crate) strict_acks: usize,
}

pub(crate) fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    bytes.len() == 36
        && bytes.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

pub(crate) fn is_guard_refusal(out: &CommandOutput) -> bool {
    out.code == Some(125) || out.stderr.contains("simulator-unreserved")
}

pub(crate) fn is_operational_xcrun_failure(out: &CommandOutput) -> bool {
    let lower = format!("{} {}", out.stderr, out.stdout).to_ascii_lowercase();
    lower.contains("license")
        || lower.contains("xcodebuild -license")
        || lower.contains("permission denied")
        || lower.contains("not permitted")
        || lower.contains("corrupt")
        || lower.contains("cache")
        || lower.contains("input/output error")
        || lower.contains("i/o error")
        || lower.contains("exec format")
        || lower.contains("bad cpu")
        || lower.contains("read-only")
        || lower.contains("broken pipe")
        || lower.contains("timed out")
        || lower.contains("killed")
        || lower.contains("no space left")
        || lower.contains("disk full")
        || lower.contains("enospc")
        || lower.contains("posix_spawn")
        || lower.contains("resource temporarily unavailable")
        || lower.contains("eagain")
        || lower.contains("cannot allocate memory")
        || lower.contains("out of memory")
        || lower.contains("too many open files")
        || lower.contains("emfile")
        || lower.contains("enfile")
}

fn is_clean_abs_path(path: &str) -> bool {
    !path.is_empty()
        && path.starts_with('/')
        && path.trim() == path
        && !path.contains("--")
        && !path.bytes().any(|b| {
            matches!(
                b,
                b'(' | b')' | b';' | b':' | b'\'' | b'"' | b'\t' | b'\r' | b'\n'
            )
        })
}

fn is_recognized_xcode_select_hint(lower: &str) -> bool {
    if let Some(rest) = lower.strip_prefix("xcode-select: note: no developer tools were found at '")
    {
        if let Some(path) = rest.strip_suffix("', requesting install.") {
            return is_clean_abs_path(path);
        }
        return false;
    }
    matches!(
        lower,
        "xcode-select: note: no developer tools were found, requesting install."
            | "choose an option in the dialog to download the command line developer tools."
            | "if no developer tools are present, use `sudo xcode-select --switch path/to/xcode.app` to specify the xcode that you wish to use for command line developer tools, and cancel the installation dialog."
            | "if developer tools are located at a non-default location on disk, use `sudo xcode-select --switch path/to/xcode.app` to specify the xcode that you wish to use for command line developer tools, and cancel the installation dialog."
            | "use `sudo xcode-select --switch path/to/xcode.app` to specify the xcode that you wish to use for command line developer tools, and cancel the installation dialog."
            | "see `man xcode-select` for more details."
            | "see `man xcode-select` and the xcode developer tools documentation."
    )
}

fn is_recognized_missing_developer_dir_line(lower: &str) -> bool {
    if let Some(rest) = lower.strip_prefix("xcrun: error: invalid active developer path (") {
        if let Some(dev_path) = rest.strip_suffix(')') {
            return is_clean_abs_path(dev_path);
        }
        if let Some((dev_path, xcrun_path)) = rest.split_once("), missing xcrun at: ") {
            return is_clean_abs_path(dev_path)
                && is_clean_abs_path(xcrun_path)
                && xcrun_path.ends_with("/xcrun");
        }
        return false;
    }
    if let Some(rest) = lower.strip_prefix("xcrun: error: active developer path (") {
        if let Some(inner) = rest.strip_suffix(") does not exist") {
            let dev_path = inner
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .unwrap_or(inner);
            return is_clean_abs_path(dev_path);
        }
        return false;
    }
    if lower == "xcode-select: error: no developer tools were found, requesting install." {
        return true;
    }
    if let Some(rest) =
        lower.strip_prefix("xcode-select: error: no developer tools were found at '")
    {
        if let Some(dev_path) = rest.strip_suffix('\'') {
            return is_clean_abs_path(dev_path);
        }
        return false;
    }
    if let Some(rest) = lower.strip_prefix("xcode-select: error: invalid active developer path (") {
        if let Some(dev_path) = rest.strip_suffix(')') {
            return is_clean_abs_path(dev_path);
        }
        if let Some((dev_path, missing_tail)) = rest.split_once("), missing ") {
            if let Some((tool, tool_path)) = missing_tail.split_once(" at: ") {
                let valid_tool = !tool.is_empty()
                    && tool
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
                return is_clean_abs_path(dev_path)
                    && valid_tool
                    && is_clean_abs_path(tool_path)
                    && tool_path.ends_with(&format!("/{tool}"));
            }
        }
        return false;
    }
    if let Some(rest) = lower.strip_prefix("xcode-select: error: active developer directory (") {
        if let Some(dev_path) = rest.strip_suffix(") does not exist") {
            return is_clean_abs_path(dev_path);
        }
        return false;
    }
    false
}

pub(crate) fn validate_single_abs_path<'a>(raw: &'a str, label: &str) -> Result<&'a str, EnvError> {
    let stripped = raw
        .strip_suffix("\r\n")
        .or_else(|| raw.strip_suffix('\n'))
        .unwrap_or(raw);
    if stripped.is_empty()
        || stripped.contains(['\n', '\r'])
        || stripped.trim() != stripped
        || !Path::new(stripped).is_absolute()
    {
        return Err(EnvError::Failed(format!(
            "{label} returned an invalid path: {raw:?}"
        )));
    }
    Ok(stripped)
}

fn matches_solely_missing_lines(
    out: &CommandOutput,
    is_missing_line: impl Fn(&str) -> bool,
) -> bool {
    if out.code.is_none()
        || is_guard_refusal(out)
        || is_operational_xcrun_failure(out)
        || !out.stdout.is_empty()
    {
        return false;
    }
    let mut matched = false;
    for raw_line in out.stderr.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if is_missing_line(&lower) || is_recognized_missing_developer_dir_line(&lower) {
            matched = true;
        } else if !is_recognized_xcode_select_hint(&lower) {
            return false;
        }
    }
    matched
}

pub(crate) fn is_missing_xcrun_tool(out: &CommandOutput) -> bool {
    matches_solely_missing_lines(out, |lower| {
        lower == "xcrun: error: unable to find utility \"simctl\", not a developer tool or in path"
    })
}

pub(crate) fn is_missing_ios_sim_sdk(out: &CommandOutput) -> bool {
    matches_solely_missing_lines(out, |lower| {
        matches!(
            lower,
            "xcrun: error: sdk \"iphonesimulator\" cannot be located"
                | "xcrun: error: sdk \"iphonesimulator\" cannot be found"
                | "xcodebuild: error: sdk \"iphonesimulator\" cannot be located."
                | "xcrun: error: unable to lookup item 'path' in sdk 'iphonesimulator'"
        )
    })
}

fn is_valid_sim_error_header(line: &str) -> bool {
    let Some(rest) = line.strip_prefix(
        "An error was encountered processing the command (domain=com.apple.CoreSimulator.SimError, code=",
    ) else {
        return false;
    };
    let Some(code) = rest.strip_suffix("):") else {
        return false;
    };
    !code.is_empty() && code.bytes().all(|b| b.is_ascii_digit())
}

fn is_solely_already_in_state(out: &CommandOutput, expected_line: &str) -> bool {
    if out.code.is_none()
        || is_guard_refusal(out)
        || is_operational_xcrun_failure(out)
        || !out.stdout.is_empty()
    {
        return false;
    }
    let lines: Vec<&str> = out
        .stderr
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    match lines.as_slice() {
        [single] => *single == expected_line,
        [header, state] => is_valid_sim_error_header(header) && *state == expected_line,
        _ => false,
    }
}

pub(crate) fn simctl_boot_ok(out: &CommandOutput) -> bool {
    if out.success {
        return !is_guard_refusal(out);
    }
    is_solely_already_in_state(out, "Unable to boot device in current state: Booted")
}

pub(crate) fn simctl_shutdown_ok(out: &CommandOutput) -> bool {
    if out.success {
        return !is_guard_refusal(out);
    }
    is_solely_already_in_state(out, "Unable to shutdown device in current state: Shutdown")
}

fn expected_runtime_version(runtime_id: &str) -> Option<String> {
    let suffix = runtime_id.rsplit('.').next()?;
    let (_, version_part) = suffix.split_once('-')?;
    let parts: Vec<&str> = version_part.split('-').collect();
    if parts.is_empty()
        || parts
            .iter()
            .any(|p| p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    Some(parts.join("."))
}

fn runtime_version_matches(reported: &str, expected: &str) -> bool {
    if reported == expected {
        return true;
    }
    let Some(rest) = reported.strip_prefix(expected) else {
        return false;
    };
    let Some(patch) = rest.strip_prefix('.') else {
        return false;
    };
    !patch.is_empty()
        && patch
            .split('.')
            .all(|seg| !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()))
}

pub(crate) fn parse_json_unique_keys(raw: &str) -> Result<serde_json::Value, String> {
    let value: serde_json::Value = serde_json::from_str(raw).map_err(|e| e.to_string())?;
    enum Container {
        Object {
            expect_key: bool,
            keys: BTreeSet<String>,
        },
        Array,
    }
    let bytes = raw.as_bytes();
    let mut stack: Vec<Container> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                stack.push(Container::Object {
                    expect_key: true,
                    keys: BTreeSet::new(),
                });
                i += 1;
            }
            b'}' => {
                if !matches!(stack.pop(), Some(Container::Object { .. })) {
                    return Err("unbalanced JSON object".to_owned());
                }
                i += 1;
            }
            b'[' => {
                stack.push(Container::Array);
                i += 1;
            }
            b']' => {
                if !matches!(stack.pop(), Some(Container::Array)) {
                    return Err("unbalanced JSON array".to_owned());
                }
                i += 1;
            }
            b',' => {
                if let Some(Container::Object { expect_key, .. }) = stack.last_mut() {
                    *expect_key = true;
                }
                i += 1;
            }
            b':' => {
                if let Some(Container::Object { expect_key, .. }) = stack.last_mut() {
                    *expect_key = false;
                }
                i += 1;
            }
            b'"' => {
                let start = i;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' {
                        i += 2;
                    } else if bytes[i] == b'"' {
                        break;
                    } else {
                        i += 1;
                    }
                }
                if i >= bytes.len() {
                    return Err("unterminated JSON string".to_owned());
                }
                let end = i;
                i += 1;
                if let Some(Container::Object { expect_key, keys }) = stack.last_mut() {
                    if *expect_key {
                        let key: String = serde_json::from_str(&raw[start..=end])
                            .map_err(|e| format!("invalid JSON key: {e}"))?;
                        if !keys.insert(key.clone()) {
                            return Err(format!("duplicate JSON object key {key:?}"));
                        }
                        *expect_key = false;
                    }
                }
            }
            _ => {
                i += 1;
            }
        }
    }
    if !stack.is_empty() {
        return Err("unclosed JSON container".to_owned());
    }
    Ok(value)
}

pub(crate) fn validate_pin_inventory(
    pin: &SimulatorPin,
    inventory_json: &str,
) -> Result<ValidatedPin, EnvError> {
    let list = parse_json_unique_keys(inventory_json)
        .map_err(|e| EnvError::Failed(format!("simctl inventory is not valid JSON: {e}")))?;
    let runtimes = list["runtimes"]
        .as_array()
        .ok_or_else(|| EnvError::Failed("simctl inventory has no runtimes array".to_owned()))?;
    let devicetypes = list["devicetypes"]
        .as_array()
        .ok_or_else(|| EnvError::Failed("simctl inventory has no devicetypes array".to_owned()))?;
    // Validate every inventory entry before deciding availability or selecting the pin.
    let mut matched_runtime = None;
    let mut builds = BTreeSet::new();
    for row in runtimes {
        let obj = row.as_object().ok_or_else(|| {
            EnvError::Failed("simctl runtimes entry is not a JSON object".to_owned())
        })?;
        let id = obj
            .get("identifier")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                EnvError::Failed("simctl runtime entry is missing string identifier".to_owned())
            })?;
        let available = obj
            .get("isAvailable")
            .and_then(serde_json::Value::as_bool)
            .ok_or_else(|| {
                EnvError::Failed(format!(
                    "simctl runtime {id} is missing boolean isAvailable"
                ))
            })?;
        if id == pin.runtime && available {
            // CoreSimulator can install several builds of one runtime. The pin
            // selects no build, so all available builds must agree on it.
            let details = runtime_details(pin, row)?;
            let build = row["buildversion"]
                .as_str()
                .filter(|s| !s.trim().is_empty());
            if !builds.insert(build)
                || (builds.len() > 1 && builds.contains(&None))
                || matched_runtime
                    .as_ref()
                    .is_some_and(|prev| prev != &details)
            {
                return Err(EnvError::Failed(format!(
                    "duplicate or conflicting builds for {}",
                    pin.runtime
                )));
            }
            matched_runtime = Some(details);
        }
    }
    let mut devicetype_matches = 0usize;
    let mut device_name = pin.device_type.clone();
    for row in devicetypes {
        let obj = row.as_object().ok_or_else(|| {
            EnvError::Failed("simctl devicetypes entry is not a JSON object".to_owned())
        })?;
        let id = obj
            .get("identifier")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                EnvError::Failed("simctl devicetypes entry is missing string identifier".to_owned())
            })?;
        if id == pin.device_type {
            devicetype_matches += 1;
            if let Some(name) = obj.get("name").and_then(serde_json::Value::as_str) {
                if !name.is_empty() {
                    device_name = name.to_owned();
                }
            }
        }
    }
    if devicetype_matches > 1 {
        return Err(EnvError::Failed(format!(
            "simctl inventory contains {devicetype_matches} duplicate entries for device type {}",
            pin.device_type
        )));
    }
    let (runtime_version, supported_on_runtime) = matched_runtime.ok_or_else(|| {
        EnvError::Unavailable(format!(
            "pinned simulator runtime {} is unavailable",
            pin.runtime
        ))
    })?;
    if devicetype_matches == 0 || !supported_on_runtime {
        return Err(EnvError::Unavailable(format!(
            "pinned simulator device type {} is unavailable on {}",
            pin.device_type, pin.runtime
        )));
    }
    Ok(ValidatedPin {
        runtime_version,
        device_name,
    })
}

fn runtime_details(
    pin: &SimulatorPin,
    runtime: &serde_json::Value,
) -> Result<(String, bool), EnvError> {
    let supported = runtime["supportedDeviceTypes"].as_array().ok_or_else(|| {
        EnvError::Failed(format!(
            "simulator runtime {} has no supportedDeviceTypes array",
            pin.runtime
        ))
    })?;
    let mut supported_on_runtime = false;
    for row in supported {
        let obj = row.as_object().ok_or_else(|| {
            EnvError::Failed(format!(
                "simulator runtime {} supportedDeviceTypes entry is not a JSON object",
                pin.runtime
            ))
        })?;
        let id = obj
            .get("identifier")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                EnvError::Failed(format!(
                    "simulator runtime {} supportedDeviceTypes entry is missing string identifier",
                    pin.runtime
                ))
            })?;
        if id == pin.device_type {
            supported_on_runtime = true;
        }
    }
    let runtime_version = runtime["version"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            EnvError::Failed(format!("simulator runtime {} has no version", pin.runtime))
        })?
        .to_owned();
    if let Some(expected_version) = expected_runtime_version(&pin.runtime) {
        if !runtime_version_matches(&runtime_version, &expected_version) {
            return Err(EnvError::Failed(format!(
                "simulator runtime {} reported version {runtime_version:?}, expected {expected_version:?}",
                pin.runtime
            )));
        }
    }
    Ok((runtime_version, supported_on_runtime))
}

fn walk_devices_inventory(
    devices_json: &str,
    mut visit: impl FnMut(&str, &str, &serde_json::Map<String, serde_json::Value>),
) -> Result<(), String> {
    let inventory = parse_json_unique_keys(devices_json)
        .map_err(|e| format!("simctl devices inventory is not valid JSON: {e}"))?;
    let runtimes = inventory["devices"]
        .as_object()
        .ok_or_else(|| "simctl devices inventory has no devices map".to_owned())?;
    let mut seen_udids = BTreeSet::new();
    for (runtime, devices) in runtimes {
        let rows = devices
            .as_array()
            .ok_or_else(|| format!("simctl devices entry for {runtime} is not a JSON array"))?;
        for row in rows {
            let obj = row.as_object().ok_or_else(|| {
                format!("simctl device entry under {runtime} is not a JSON object")
            })?;
            let row_udid = obj
                .get("udid")
                .and_then(serde_json::Value::as_str)
                .filter(|s| is_uuid(s))
                .ok_or_else(|| {
                    format!("simctl device entry under {runtime} has missing or invalid udid")
                })?;
            if let Some(avail) = obj.get("isAvailable") {
                if avail.as_bool().is_none() {
                    return Err(format!(
                        "simctl device {row_udid} under {runtime} has non-boolean isAvailable"
                    ));
                }
            }
            if !seen_udids.insert(row_udid.to_ascii_lowercase()) {
                return Err(format!(
                    "duplicate simulator UUID {row_udid} across simctl devices inventory"
                ));
            }
            visit(runtime, row_udid, obj);
        }
    }
    Ok(())
}

pub(crate) fn collect_inventory_udids(devices_json: &str) -> Result<BTreeSet<String>, String> {
    let mut udids = BTreeSet::new();
    walk_devices_inventory(devices_json, |_runtime, row_udid, _obj| {
        udids.insert(row_udid.to_ascii_lowercase());
    })?;
    Ok(udids)
}

fn device_is_available(obj: &serde_json::Map<String, serde_json::Value>) -> bool {
    obj.get("isAvailable")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true)
}

pub(crate) fn verify_created_device(
    pin: &SimulatorPin,
    devices_json: &str,
    udid: &str,
    expected_name: &str,
) -> Result<(), String> {
    if !is_uuid(udid) {
        return Err(format!(
            "simctl create returned non-UUID identifier {udid:?}"
        ));
    }
    let mut uuid_matches = 0usize;
    let mut name_matches = 0usize;
    let mut pinned_match = false;
    walk_devices_inventory(devices_json, |runtime, row_udid, obj| {
        let row_name = obj.get("name").and_then(serde_json::Value::as_str);
        if row_name == Some(expected_name) {
            name_matches += 1;
        }
        if row_udid.eq_ignore_ascii_case(udid) {
            uuid_matches += 1;
            if runtime == pin.runtime
                && row_name == Some(expected_name)
                && device_is_available(obj)
                && obj
                    .get("deviceTypeIdentifier")
                    .and_then(serde_json::Value::as_str)
                    == Some(pin.device_type.as_str())
            {
                pinned_match = true;
            }
        }
    })?;
    if uuid_matches != 1 || name_matches != 1 || !pinned_match {
        return Err(format!(
            "candidate simulator {udid} did not uniquely match name {expected_name:?} and pin {} / {} (uuid_matches={uuid_matches}, name_matches={name_matches})",
            pin.device_type, pin.runtime
        ));
    }
    Ok(())
}

pub(crate) fn find_unique_created_device_by_name(
    pin: &SimulatorPin,
    devices_json: &str,
    expected_name: &str,
) -> Result<Option<String>, String> {
    let mut name_matches = 0usize;
    let mut matched_udid: Option<String> = None;
    walk_devices_inventory(devices_json, |runtime, row_udid, obj| {
        let row_name = obj.get("name").and_then(serde_json::Value::as_str);
        if row_name == Some(expected_name) {
            name_matches += 1;
            if runtime == pin.runtime
                && obj
                    .get("deviceTypeIdentifier")
                    .and_then(serde_json::Value::as_str)
                    == Some(pin.device_type.as_str())
            {
                matched_udid = Some(row_udid.to_owned());
            }
        }
    })?;
    if name_matches == 0 {
        return Ok(None);
    }
    let Some(udid) = matched_udid else {
        return Err(format!(
            "simulator named {expected_name:?} did not match pin {} / {}",
            pin.device_type, pin.runtime
        ));
    };
    if name_matches != 1 {
        return Err(format!(
            "multiple simulators ({name_matches}) matched name {expected_name:?}"
        ));
    }
    verify_created_device(pin, devices_json, &udid, expected_name)?;
    Ok(Some(udid))
}

pub(crate) fn extract_candidate_create_udid(stdout: &str) -> Option<&str> {
    let mut found: Option<&str> = None;
    for token in stdout.split_whitespace() {
        if is_uuid(token) {
            if let Some(prev) = found {
                if !prev.eq_ignore_ascii_case(token) {
                    return None;
                }
            } else {
                found = Some(token);
            }
        }
    }
    found
}

pub(crate) fn device_exists_in_inventory(devices_json: &str, udid: &str) -> Result<bool, String> {
    if !is_uuid(udid) {
        return Err(format!("expected valid simulator UUID, got {udid:?}"));
    }
    let mut found = false;
    walk_devices_inventory(devices_json, |_runtime, row_udid, _obj| {
        if row_udid.eq_ignore_ascii_case(udid) {
            found = true;
        }
    })?;
    Ok(found)
}

pub(crate) fn find_booted_device_data_path(
    pin: &SimulatorPin,
    devices_json: &str,
    udid: &str,
) -> Result<PathBuf, String> {
    if !is_uuid(udid) {
        return Err(format!("expected valid simulator UUID, got {udid:?}"));
    }
    let mut total_uuid_matches = 0usize;
    let mut matched_booted = false;
    let mut matched_data_path: Option<String> = None;
    walk_devices_inventory(devices_json, |runtime, row_udid, obj| {
        if row_udid.eq_ignore_ascii_case(udid) {
            total_uuid_matches += 1;
            if runtime == pin.runtime
                && device_is_available(obj)
                && obj.get("state").and_then(serde_json::Value::as_str) == Some("Booted")
                && obj
                    .get("deviceTypeIdentifier")
                    .and_then(serde_json::Value::as_str)
                    == Some(pin.device_type.as_str())
            {
                matched_booted = true;
                matched_data_path = obj
                    .get("dataPath")
                    .and_then(serde_json::Value::as_str)
                    .filter(|s| !s.is_empty() && Path::new(s).is_absolute())
                    .map(str::to_owned);
            }
        }
    })?;
    if total_uuid_matches > 1 {
        return Err(format!(
            "duplicate simulator entries ({total_uuid_matches}) for {udid} across inventory"
        ));
    }
    if total_uuid_matches == 0 || !matched_booted {
        return Err(format!(
            "simulator {udid} is not a booted {} on {}",
            pin.device_type, pin.runtime
        ));
    }
    let data_path = matched_data_path.ok_or_else(|| format!("simulator {udid} has no dataPath"))?;
    Ok(PathBuf::from(data_path))
}

fn parse_test_header(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim();
    if trimmed.starts_with("test result:") {
        return None;
    }
    let after_test = trimmed.strip_prefix("test ")?;
    let (name, tail) = after_test.split_once(" ...")?;
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    if tail.is_empty() {
        Some((name, ""))
    } else if let Some(rest) = tail.strip_prefix(' ') {
        Some((name, rest.trim()))
    } else {
        None
    }
}

fn strip_libtest_prefix(line: &str) -> &str {
    let trimmed = line.trim();
    if let Some((_, rest)) = parse_test_header(trimmed) {
        rest
    } else {
        trimmed
    }
}

fn is_result_summary_line(line: &str) -> bool {
    let trimmed = line.trim();
    trimmed.starts_with("test result:") || strip_libtest_prefix(trimmed).starts_with("test result:")
}

fn count_result_summaries(output: &str) -> usize {
    output
        .lines()
        .filter(|line| is_result_summary_line(line))
        .count()
}

fn parse_ascii_usize(s: &str) -> Option<usize> {
    (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn is_valid_finished_duration(s: &str) -> bool {
    let Some(num) = s.strip_suffix('s') else {
        return false;
    };
    let Some((whole, frac)) = num.split_once('.') else {
        return false;
    };
    !whole.is_empty()
        && whole.bytes().all(|b| b.is_ascii_digit())
        && !frac.is_empty()
        && frac.bytes().all(|b| b.is_ascii_digit())
}

fn is_valid_passing_summary(trimmed: &str, expected_count: usize) -> bool {
    let Some(rest) = trimmed.strip_prefix("test result: ok. ") else {
        return false;
    };
    let mut parts = rest.split(';').map(str::trim);
    let Some(passed) = parts
        .next()
        .and_then(|p| p.strip_suffix(" passed"))
        .and_then(parse_ascii_usize)
    else {
        return false;
    };
    let Some(failed) = parts
        .next()
        .and_then(|p| p.strip_suffix(" failed"))
        .and_then(parse_ascii_usize)
    else {
        return false;
    };
    let Some(ignored) = parts
        .next()
        .and_then(|p| p.strip_suffix(" ignored"))
        .and_then(parse_ascii_usize)
    else {
        return false;
    };
    let Some(measured) = parts
        .next()
        .and_then(|p| p.strip_suffix(" measured"))
        .and_then(parse_ascii_usize)
    else {
        return false;
    };
    let Some(_filtered) = parts
        .next()
        .and_then(|p| p.strip_suffix(" filtered out"))
        .and_then(parse_ascii_usize)
    else {
        return false;
    };
    match parts.next() {
        None => {}
        Some(tail) => {
            if let Some(dur) = tail.strip_prefix("finished in ") {
                if !is_valid_finished_duration(dur) || parts.next().is_some() {
                    return false;
                }
            } else {
                return false;
            }
        }
    }
    passed == expected_count && failed == 0 && ignored == 0 && measured == 0
}

fn parse_running_header(trimmed: &str) -> Option<usize> {
    let rest = trimmed.strip_prefix("running ")?;
    if let Some(count_str) = rest.strip_suffix(" test") {
        let count = parse_ascii_usize(count_str)?;
        return (count == 1).then_some(count);
    }
    if let Some(count_str) = rest.strip_suffix(" tests") {
        let count = parse_ascii_usize(count_str)?;
        return (count != 1).then_some(count);
    }
    None
}

fn is_forbidden_body_line(trimmed: &str) -> bool {
    trimmed == "FAILED"
        || trimmed.starts_with("FAILED ")
        || trimmed.starts_with("FAILED:")
        || trimmed.starts_with("FAILED\t")
        || trimmed.ends_with(" FAILED")
        || trimmed.contains(" ... FAILED")
        || trimmed == "failures:"
        || trimmed == "ignored"
        || trimmed.starts_with("ignored ")
        || trimmed.starts_with("ignored,")
        || trimmed.starts_with("ignored:")
        || trimmed.ends_with(" ignored")
        || trimmed.contains(" ... ignored")
        || trimmed.starts_with("test ")
        || trimmed.starts_with("running ")
        || trimmed.contains("panicked at ")
        || is_result_summary_line(trimmed)
        || parse_test_header(trimmed).is_some()
        || parse_running_header(trimmed).is_some()
}

fn parse_test_sections<'a>(
    stdout: &'a str,
    stderr: &str,
    expected_names: &[&str],
) -> Option<BTreeMap<&'a str, Vec<&'a str>>> {
    if count_result_summaries(stdout) != 1 || count_result_summaries(stderr) != 0 {
        return None;
    }
    if stderr
        .lines()
        .any(|line| is_forbidden_body_line(line.trim()))
    {
        return None;
    }
    let passed_summaries = stdout
        .lines()
        .filter(|line| is_valid_passing_summary(line.trim(), expected_names.len()))
        .count();
    if passed_summaries != 1 {
        return None;
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Phase {
        BeforeRunning,
        Running,
        AfterResult,
    }

    let mut phase = Phase::BeforeRunning;
    let mut current: Option<(&'a str, Vec<&'a str>)> = None;
    let mut completed: BTreeMap<&'a str, Vec<&'a str>> = BTreeMap::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if phase == Phase::AfterResult {
            if !trimmed.is_empty() {
                return None;
            }
            continue;
        }
        if is_result_summary_line(trimmed) {
            if phase != Phase::Running
                || current.is_some()
                || completed.len() != expected_names.len()
            {
                return None;
            }
            phase = Phase::AfterResult;
            continue;
        }
        if let Some((name, first)) = parse_test_header(trimmed) {
            if phase != Phase::Running
                || current.is_some()
                || !expected_names.contains(&name)
                || completed.contains_key(name)
            {
                return None;
            }
            if first == "ok" {
                completed.insert(name, Vec::new());
            } else if is_forbidden_body_line(first) {
                return None;
            } else {
                let mut body = Vec::new();
                if !first.is_empty() {
                    body.push(first);
                }
                current = Some((name, body));
            }
            continue;
        }
        if let Some((name, mut body)) = current.take() {
            if trimmed == "ok" {
                completed.insert(name, body);
            } else if is_forbidden_body_line(trimmed) {
                return None;
            } else {
                body.push(trimmed);
                current = Some((name, body));
            }
            continue;
        }
        if let Some(count) = parse_running_header(trimmed) {
            if phase != Phase::BeforeRunning || count != expected_names.len() {
                return None;
            }
            phase = Phase::Running;
        } else if !trimmed.is_empty() {
            return None;
        }
    }
    if phase != Phase::AfterResult
        || current.is_some()
        || completed.len() != expected_names.len()
        || !expected_names
            .iter()
            .all(|name| completed.contains_key(name))
    {
        return None;
    }
    Some(completed)
}

pub(crate) fn parse_sigkill_receipt(
    succeeded: bool,
    stdout: &str,
    stderr: &str,
    expected_udid: &str,
) -> Option<SigkillReceipt> {
    if !succeeded || !is_uuid(expected_udid) {
        return None;
    }
    const NAME: &str = "ios_sim_device::ios_sim_native_store_sigkill_durability";
    let sections = parse_test_sections(stdout, stderr, &[NAME])?;
    let body = sections.get(NAME)?;
    if body.len() != 1 {
        return None;
    }
    let total_summaries = stdout
        .lines()
        .chain(stderr.lines())
        .filter(|line| strip_libtest_prefix(line).contains("sigkill_verified "))
        .count();
    let summary_tail = body[0].strip_prefix("sigkill_verified ")?;
    if total_summaries != 1 {
        return None;
    }
    let mut udid = None;
    let mut cuts = None;
    let mut strict_acks = None;
    for token in summary_tail.split_whitespace() {
        if let Some(val) = token.strip_prefix("udid=") {
            if udid.is_some() || !is_uuid(val) {
                return None;
            }
            udid = Some(val.to_owned());
        } else if let Some(val) = token.strip_prefix("cuts=") {
            if cuts.is_some() {
                return None;
            }
            cuts = Some(parse_ascii_usize(val)?);
        } else {
            let val = token.strip_prefix("strict_acks=")?;
            if strict_acks.is_some() {
                return None;
            }
            strict_acks = Some(parse_ascii_usize(val)?);
        }
    }
    let udid = udid?;
    let cuts = cuts?;
    let strict_acks = strict_acks?;
    (udid.eq_ignore_ascii_case(expected_udid)
        && cuts == SIGKILL_CUTS
        && strict_acks >= (0..SIGKILL_CUTS).map(min_strict_acks).sum::<usize>())
    .then_some(SigkillReceipt {
        udid,
        cuts,
        strict_acks,
    })
}

pub(crate) fn parse_cuts_receipt<'a>(
    succeeded: bool,
    stdout: &'a str,
    stderr: &str,
) -> Option<&'a str> {
    if !succeeded {
        return None;
    }
    let sections = parse_test_sections(stdout, stderr, &CUTS_TESTS)?;
    let cut_body = sections.get(CUTS_TESTS[0])?;
    let second_cut_body = sections.get(CUTS_TESTS[1])?;
    let slot_seed_body = sections.get(CUTS_TESTS[2])?;
    let fullfsync_body = sections.get(CUTS_TESTS[3])?;
    if cut_body.len() != 5
        || !second_cut_body.is_empty()
        || slot_seed_body.as_slice() != ["HostFailure(\"invalid data\")"]
        || fullfsync_body.as_slice() != [APPLE_FULLFSYNC_RECEIPT]
    {
        return None;
    }
    let second_group_cuts = cut_body[0]
        .strip_suffix(" cuts of a second group retained the first strict reply")
        .and_then(parse_ascii_usize)?;
    if second_group_cuts == 0
        || cut_body[1] != "root before durable files: published root names unavailable bytes"
        || cut_body[2] != "retired file before root sync: published root names unavailable bytes"
        || cut_body[3] != "host never syncs a directory: published root names unavailable bytes"
    {
        return None;
    }
    let barrier_line = cut_body[4];
    let counts =
        barrier_line.strip_prefix("reply before barrier: reply preceded its log barrier; ")?;
    let (commit_part, recovery_part) = counts.split_once(" commit cuts, ")?;
    let recovery_part = recovery_part.strip_suffix(" restarted recovery cuts")?;
    let commit_cuts = parse_ascii_usize(commit_part)?;
    let recovery_cuts = parse_ascii_usize(recovery_part)?;
    if commit_cuts == 0 || recovery_cuts == 0 {
        return None;
    }
    let all_lines = || {
        stdout
            .lines()
            .chain(stderr.lines())
            .map(strip_libtest_prefix)
    };
    let total_barrier_lines = all_lines()
        .filter(|line| line.contains("reply before barrier:"))
        .count();
    let total_dir_sync = all_lines()
        .filter(|line| line.contains("host never syncs a directory:"))
        .count();
    let total_slot_refusals = all_lines()
        .filter(|line| line.contains("HostFailure("))
        .count();
    let total_fullfsync = all_lines()
        .filter(|line| line.contains("apple fullfsync boundary verified:"))
        .count();
    (total_barrier_lines == 1
        && total_dir_sync == 1
        && total_slot_refusals == 1
        && total_fullfsync == 1)
        .then_some(barrier_line)
}

pub(crate) fn parse_cargo_artifact_binaries(stdout: &str) -> Result<(PathBuf, PathBuf), String> {
    let mut lib_tests = None;
    let mut sigkill_tests = None;
    let mut finished = false;
    for line in stdout.lines() {
        if finished {
            return Err("unexpected Cargo output after build-finished".to_owned());
        }
        let value = parse_json_unique_keys(line)
            .map_err(|e| format!("cargo --message-format=json line is invalid: {e}"))?;
        match value["reason"].as_str() {
            Some("build-finished") if value["success"] == true => {
                finished = true;
                continue;
            }
            Some("compiler-message" | "build-script-executed") => continue,
            Some("compiler-artifact") => {}
            _ => return Err(format!("unexpected Cargo message: {line}")),
        }
        if value["profile"]["test"] != true {
            continue;
        }
        let target = &value["target"];
        let (slot, kind) = match target["name"].as_str() {
            Some("exact_store_file_host") => (&mut lib_tests, "lib"),
            Some("defect_store_durability_ios_simulator") => (&mut sigkill_tests, "test"),
            _ => continue,
        };
        if target["kind"] != serde_json::json!([kind]) {
            return Err(format!(
                "unexpected Cargo target kind for {kind} test binary"
            ));
        }
        let path = value["executable"]
            .as_str()
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .ok_or_else(|| format!("missing absolute path for {kind} test binary"))?;
        if slot.replace(path).is_some() {
            return Err(format!("duplicate {kind} test binary in Cargo output"));
        }
    }
    if !finished {
        return Err("missing successful Cargo build-finished message".to_owned());
    }
    let lib_tests = lib_tests
        .ok_or_else(|| "missing exact-store-file-host iOS Simulator lib test binary".to_owned())?;
    let sigkill_tests = sigkill_tests.ok_or_else(|| {
        "missing defect_store_durability_ios_simulator iOS Simulator test binary".to_owned()
    })?;
    if lib_tests == sigkill_tests {
        return Err("Cargo returned one executable for both test binaries".to_owned());
    }
    Ok((lib_tests, sigkill_tests))
}

pub(crate) fn format_cargo_json_errors(stdout: &str, stderr: &str) -> String {
    let rendered: Vec<String> = stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|v| v.get("reason").and_then(serde_json::Value::as_str) == Some("compiler-message"))
        .filter_map(|v| {
            v.get("message")
                .and_then(|m| m.get("rendered"))
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    if !rendered.is_empty() {
        format!("{}\n{stderr}", rendered.join("\n"))
    } else if !stdout.trim().is_empty() {
        format!("{stdout}\n{stderr}")
    } else {
        stderr.to_owned()
    }
}

pub(crate) fn parse_borrowed_simulator_value(
    raw: Result<String, VarError>,
) -> Result<Option<String>, String> {
    match raw {
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => {
            Err("EXACT_TEST_BOOTED_SIMULATOR is not valid UTF-8".to_owned())
        }
        Ok(raw) => {
            let trimmed = raw.trim().to_owned();
            if trimmed.is_empty() {
                Err("EXACT_TEST_BOOTED_SIMULATOR is set but empty".to_owned())
            } else if !is_uuid(&trimmed) {
                Err(format!(
                    "EXACT_TEST_BOOTED_SIMULATOR must be a simulator UUID, got {trimmed:?}"
                ))
            } else {
                Ok(Some(trimmed))
            }
        }
    }
}
