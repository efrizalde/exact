use super::*;

pub(in super::super) const SOURCE: &str = r#"type Status = { seq: number, staged: bool, version: string, buildNumber: string }
component App:
  resource status = exactDelivery() as shape Status
  state count = 0
  action increment:
    count = count + 1
  action check:
    deliveryCheck()
  action apply:
    deliveryActivate()
  view:
    column:
      text "Morning" testId="period"
      text `Count ${count}` testId="value"
      text `Content ${status.seq}` testId="release"
      button "Increment" press=increment testId="more"
      button "Check" press=check testId="check"
      if status.staged:
        button "Update now" press=apply testId="apply"
"#;

pub(in super::super) fn package(source: &str, slots: &[(&str, &str)]) -> Result<Vec<u8>, String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"test.app","name":"Board"}}"#,
    )
    .unwrap();
    let entry = root.join("app.contract");
    std::fs::write(&entry, source).unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let release = api::delivery::Release {
        version: "1.0",
        build_number: Some("009"),
    };
    assert!(api::delivery::product(root, &plan, false, Some(release)).is_err());
    let app = api::delivery::live_product(root, &plan, release, slots)?;
    let bytes = api::encode(&app, &plan)?;
    assert!(api::delivery::decode(&bytes).is_err());
    Ok(bytes)
}

pub(in super::super) const SLOTS: &[(&str, &str)] = &[("count", "board.passengers.v1")];

#[test]
fn seeded_live_gtk_only_admits_declared_state_and_owned_commands() {
    package(SOURCE, SLOTS).unwrap();
    package(
        &SOURCE.replace("deliveryCheck()", r#"setScheme("light")"#),
        SLOTS,
    )
    .unwrap();
    assert!(package(&SOURCE.replace("deliveryCheck()", "setScheme()"), SLOTS).is_err());
    assert!(package(SOURCE, &[]).is_err());
    assert!(package(SOURCE, &[("count", "")]).is_err());
    assert!(package(
        &SOURCE.replace("deliveryActivate()", "deliveryActivate(1)"),
        SLOTS
    )
    .is_err());
}

pub(in super::super) fn publish(
    f: &Fixture,
    app: &Installation,
    seq: u64,
    data: &[u8],
) -> ReleaseId {
    let meta = metadata(
        f,
        seq,
        &[("app.exact", data), ("evolution.json", EVOLUTION)],
    );
    app.install_at(&meta, data, || Some(NOW)).unwrap()
}

#[test]
fn seeded_live_gtk_requires_a_healthy_owner_and_the_signed_state_contract() {
    let first = package(SOURCE, SLOTS).unwrap();
    let (f, install) = app(api::Provider::Live, first.clone());
    let mut running = install.launch().unwrap();
    assert!(install.load(&running).is_ok());
    let wrong = metadata(&f, 1, &[("app.exact", &first), ("evolution.json", b"{}")]);
    assert!(install.install_at(&wrong, &first, || Some(NOW)).is_err());
    let second = package(&SOURCE.replace("Morning", "Evening"), SLOTS).unwrap();
    let id = publish(&f, &install, 2, &second);
    assert!(running.live_offer().unwrap().is_none());
    running.mark_first_pixel(0).unwrap();
    assert!(running.live_offer().unwrap().is_none());
    running.mark_healthy(30_000).unwrap();
    let (offer, generation) = running.live_offer().unwrap().unwrap();
    assert_eq!(offer, id);
    assert!(generation.open_asset("app.exact").is_ok());
    let mut other = install.launch().unwrap();
    assert_eq!(other.active_release(), ActiveRelease::Staged(id));
    assert!(running.live_offer().unwrap().is_none());
    assert!(running
        .adopt_live(id, &mut (), |_, _| panic!("already claimed"))
        .is_err());
    other.mark_clean_exit().unwrap();
}
