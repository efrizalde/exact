use super::*;

const INVENTORY: &str = include_str!("../../tests/fixtures/simctl-inventory.json");

#[test]
fn booted_override_requires_the_pinned_device_type() {
    let pin = pin();
    let tablet = "com.apple.CoreSimulator.SimDeviceType.iPad-Pro-13-inch-M5";
    let inventory = serde_json::json!({"devices": {(pin.runtime): [
        {"udid": "phone", "state": "Booted", "deviceTypeIdentifier": pin.device_type},
        {"udid": "tablet", "state": "Booted", "deviceTypeIdentifier": tablet},
    ]}});
    pin.validate_booted(&inventory, "phone").unwrap();
    let error = pin
        .validate_booted(&inventory, "tablet")
        .expect_err("a booted tablet does not satisfy the phone pin")
        .to_string();
    assert!(
        error.contains("tablet") && error.contains(pin.device_type),
        "{error}"
    );
}

#[test]
fn selects_the_pinned_runtime_and_device_from_the_recorded_inventory() {
    let expected =
        "Simulator iOS 26.5 (23F77) on com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro";
    let pin = pin();
    assert_eq!(pin.validate(INVENTORY).unwrap(), expected);

    let list = inventory();
    let first = SimulatorPin {
        runtime: list["runtimes"][0]["identifier"].as_str().unwrap(),
        ..pin
    };
    assert_ne!(first.validate(INVENTORY).unwrap(), expected);
}

fn inventory() -> Value {
    serde_json::from_str(INVENTORY).unwrap()
}

fn pinned_runtime(list: &mut Value) -> &mut Value {
    let pin = pin();
    list["runtimes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|row| row["identifier"] == pin.runtime)
        .unwrap()
}

fn requires_install(list: &Value, missing: &str) {
    let error = pin().validate(&list.to_string()).unwrap_err();
    assert!(
        matches!(error, Failure::Environment(ref message)
        if message.contains(missing) && message.contains("install")),
        "{error}"
    );
}

#[test]
fn missing_or_unavailable_runtime_is_an_environment_refusal_by_name() {
    let pin = pin();
    let mut list = inventory();
    pinned_runtime(&mut list)["isAvailable"] = false.into();
    requires_install(&list, pin.runtime);
    list["runtimes"]
        .as_array_mut()
        .unwrap()
        .retain(|row| row["identifier"] != pin.runtime);
    requires_install(&list, pin.runtime);
}

#[test]
fn missing_or_unsupported_device_type_is_an_environment_refusal_by_name() {
    let device = pin().device_type;
    let remove = |types: &mut Value| {
        types
            .as_array_mut()
            .unwrap()
            .retain(|row| row["identifier"] != device);
    };
    let mut unsupported = inventory();
    remove(&mut pinned_runtime(&mut unsupported)["supportedDeviceTypes"]);
    requires_install(&unsupported, device);
    let mut missing = inventory();
    remove(&mut missing["devicetypes"]);
    requires_install(&missing, device);
}

#[test]
fn distinct_builds_of_the_pin_must_agree_on_version_and_device_support() {
    let pin = pin();
    let mut list = inventory();
    let runtime = pinned_runtime(&mut list);
    let mut other = runtime.clone();
    other["buildversion"] = "23F73".into();
    list["runtimes"] = serde_json::json!([runtime, other]);
    let selection = pin.validate(&list.to_string()).unwrap();
    assert!(selection.contains("(23F73, 23F77)"), "{selection}");
    for (key, value) in [
        ("buildversion", list["runtimes"][0]["buildversion"].clone()),
        ("version", "26.4".into()),
        ("supportedDeviceTypes", serde_json::json!([])),
    ] {
        let mut conflict = list.clone();
        conflict["runtimes"][1][key] = value;
        let error = pin.validate(&conflict.to_string()).unwrap_err();
        assert!(matches!(error, Failure::Internal(_)), "{key}: {error}");
    }
    list["runtimes"][1]["isAvailable"] = false.into();
    assert_eq!(
        pin.validate(&list.to_string()).unwrap(),
        pin.validate(INVENTORY).unwrap()
    );
}
