use super::*;
use crate::desktop::updates::tests::{bootstrap, common::Fixture, handoff::publish};
use exact_core_engine::{CoreEngine, HostInputs};
use exact_engine_api::{CanvasAcknowledgement, DrawSession, Draws};
use std::os::unix::fs::PermissionsExt;

const LOGO: &[u8] = include_bytes!("../../../../apps/caltrain/assets/caltrain.png");

fn drawing(label: &str, logo: &[u8]) -> (String, Vec<u8>) {
    release(label, logo, None).unwrap()
}

fn release(label: &str, logo: &[u8], endpoint: Option<&str>) -> Result<(String, Vec<u8>), String> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("assets")).unwrap();
    fs::write(root.join("assets/logo.png"), logo).unwrap();
    let manifest = include_str!("../../trials/gtk/departure/app.json")
        .replace("org.example.departure", "test.app")
        .replace(
            r#""live_activities":"#,
            r#""host":{"linux":{"updates":{"mode":"live","slots":{}}}},"live_activities":"#,
        );
    let mut manifest: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    if let Some(url) = endpoint {
        manifest["live_activities"][0]["push"] = true.into();
        manifest["host"]["linux"]["activityUpdates"] = serde_json::json!({"departure":url});
    }
    fs::write(root.join("app.json"), manifest.to_string()).unwrap();
    fs::write(
        root.join("activities.contract"),
        include_str!("../../trials/gtk/departure/activities.contract"),
    )
    .unwrap();
    let source = include_str!("../../trials/gtk/departure/app.contract")
        .replace(
            "component App:",
            r#"type Release = { staged: bool }
component App:
  resource info = exactDelivery() as shape Release
  resource train = twice(55) as shape number
  action dark:
    setScheme("dark")
  action apply:
    deliveryActivate()"#,
        )
        .replace(
            "      text \"Train 101 to San Francisco\"",
            r#"      image "assets/logo.png" width=96 aria-label="Train"
      text "Period" id="label"
      button "Dark" press=dark
      canvas surface=chart(train) width=160 height=90
      if info.staged:
        button "Update" press=apply"#,
        )
        .replace("Period", label);
    fs::write(root.join("app.contract"), source).unwrap();
    let plan = crate::desktop::activity::compile_plan(root).unwrap();
    let roles = api::activity::Drawing {
        drawers: vec![("chart".to_owned(), 1)],
        projector: None,
        artwork: None,
    };
    let app = roles.product(root, &plan, "schedule", None)?;
    linked::build(
        app,
        &plan,
        linked::Native {
            version: "1".into(),
            sources: [1; 32],
            presenter: [2; 32],
            worker: [3; 32],
        },
    )
}

#[test]
fn seeded_activity_bulletin_requires_a_new_native_release_to_change_publishers() {
    let feed = |url| release("Morning", LOGO, Some(url));
    let (target, bytes) = feed("https://example.org/service").unwrap();
    linked::open(&bytes, "test.app", &target).unwrap();
    let (local, _) = drawing("Morning", LOGO);
    let (_, other) = feed("https://example.org/other").unwrap();
    assert!(linked::open(&bytes, "test.app", &local).is_err());
    assert!(linked::open(&other, "test.app", &target).is_err());
    for invalid in [
        "http://example.org/",
        "https://u@example.org/",
        "https://example.org/?id=1",
        "https://example.org/#id",
        "https://example.org:70000/",
    ] {
        assert!(feed(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn seeded_live_drawing_binds_the_packaged_image_to_its_target() {
    let (target, bytes) = drawing("Morning", LOGO);
    let other = include_bytes!("../../../../apps/apple-images/assets/sample.png");
    let (changed, swapped) = drawing("Morning", other);
    assert_ne!(target, changed);
    linked::open(&bytes, "test.app", &target).unwrap();
    assert!(linked::open(&swapped, "test.app", &target).is_err());
}

fn installed() -> (Fixture, Installation) {
    let (target, bytes) = drawing("Morning", LOGO);
    let mut f = Fixture::new();
    fs::set_permissions(f.dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    f.envelope.target = target;
    f.envelope.runtime_abi = 1;
    f.envelope.plan_format = exact_plan::FORMAT_VERSION;
    f.envelope.grants.clear();
    f.envelope.linked_capabilities.clear();
    let receipt = package::blob(&bytes);
    f.envelope.embedded_bundle_id = encode_hex(receipt.sha256);
    let directory = &f.embedded.directory;
    fs::write(directory.join(ASSET), bytes).unwrap();
    fs::write(directory.join(CONTRACT), EVOLUTION).unwrap();
    let (boot, _) = DeliveryBootstrap::parse_for_launch(&bootstrap(&f)).unwrap();
    let presenter = package::installed_profile(&boot, receipt).unwrap();
    let install = Installation {
        config: Installation::configuration(&boot, receipt, directory, presenter).unwrap(),
        entry: LaunchUrl::default(),
        installed: Default::default(),
        name: "Board".into(),
        online: false,
        origin: boot.origin,
        presenter,
    }
    .bind(f.dir.path())
    .unwrap();
    (f, install)
}

struct Board {
    engine: CoreDrawing,
    observed: bool,
    ready: bool,
    pending: Option<CanvasAcknowledgement>,
    request: Option<Request>,
}

impl Surface for Board {
    fn engine(&mut self) -> &mut CoreDrawing {
        &mut self.engine
    }
    fn request(&mut self) -> Option<Request> {
        self.request.take()
    }
    fn ready(&mut self) -> Result<bool, String> {
        Ok(self.ready)
    }
    fn refuse(&mut self) -> Result<(), String> {
        let ack = self.pending.take().unwrap();
        assert_eq!(self.engine.refuse_canvas(&ack), Verdict::Accepted);
        Ok(())
    }
    fn observed(&self) -> bool {
        self.observed
    }
    fn restart_observation(&mut self) {
        self.observed = false;
    }
    fn pump(&mut self) -> Result<(), String> {
        loop {
            match self.engine.run() {
                Verdict::Idle => return Ok(()),
                Verdict::Accepted => (),
                other => panic!("{other:?}"),
            }
        }
    }
}

#[test]
fn seeded_live_gtk_drawing_claims_the_visible_offer_and_recovers_its_pin() {
    let (f, install) = installed();
    let active = Active::new(install).unwrap();
    let (facts, content) = active.open().unwrap();
    let original = content.session.plan;
    let inputs = HostInputs {
        viewport: crate::host::viewport((400, 500)),
        platform: Box::new(crate::font::Measurer),
        column: exact_core_plan::StyleColumn::Neutral,
    };
    let mut core: CoreEngine =
        CoreEngine::product(original.clone(), 1, inputs, api::delivery::live_links()).unwrap();
    core.set_delivery(facts);
    let mut engine = CoreDrawing::new(core, DrawSession::new(1).advance(), &["chart"], 1.).unwrap();
    engine.open("/").unwrap();
    let mut host = Board {
        engine,
        observed: false,
        ready: false,
        pending: None,
        request: None,
    };
    let mut guard = active.0.lock().unwrap();
    let owner = &mut *guard;
    let mut boundary = Boundary::default();
    let start = Instant::now();
    let later = start + Duration::from_secs(30);
    let mut turn =
        |owner: &mut Drawing, host: &mut Board, event| boundary.turn(owner, host, event).unwrap();
    assert_eq!(turn(owner, &mut host, Event::Idle), Step::None);
    host.observed = true;
    assert_eq!(turn(owner, &mut host, Event::Idle), Step::Start);
    turn(owner, &mut host, Event::Painted(Step::Start, 1, start));
    let (_, second) = drawing("Evening", LOGO);
    let id = publish(&f, &owner.install, 1, &second);
    host.request = Some(Request::Check);
    turn(owner, &mut host, Event::Idle);
    assert!(owner.offer.is_none());
    turn(owner, &mut host, Event::Stable(1, later));
    turn(owner, &mut host, Event::Idle);
    assert_eq!(owner.offer, Some(id));
    assert!(owner.facts.staged);
    host.request = Some(Request::Activate);
    assert_eq!(turn(owner, &mut host, Event::Idle), Step::Freeze);
    assert_eq!(owner.session.active_release(), ActiveRelease::Embedded);
    turn(owner, &mut host, Event::Painted(Step::Freeze, 2, later));
    assert_eq!(turn(owner, &mut host, Event::Idle), Step::None);
    assert_eq!(owner.session.active_release(), ActiveRelease::Staged(id));
    assert!(!host.observed);
    assert_eq!(
        host.engine.plan().encode(),
        owner
            .install
            .drawing(&second)
            .unwrap()
            .session
            .plan
            .encode()
    );
    host.ready = true;
    assert_eq!(turn(owner, &mut host, Event::Idle), Step::Replace);
    turn(owner, &mut host, Event::Painted(Step::Replace, 3, later));
    turn(owner, &mut host, Event::Stable(1, later));
    assert!(!owner.stable);
    host.observed = true;
    assert_eq!(turn(owner, &mut host, Event::Idle), Step::Start);
    turn(owner, &mut host, Event::Painted(Step::Start, 4, later));
    drop(guard);
    let (input, _) = std::sync::mpsc::channel();
    active
        .control(input, Arc::new(AtomicBool::new(false)), |control| {
            assert_eq!(control(&mut host, Event::Idle)?, Step::Start);
            control(&mut host, Event::Painted(Step::Start, 9, later))?;
            Ok(())
        })
        .unwrap();
    let mut guard = active.0.lock().unwrap();
    let owner = &mut *guard;
    assert_eq!(owner.first.unwrap().0, 9);
    owner.healthy(4, later + Duration::from_secs(30)).unwrap();
    assert!(!owner.stable);
    let frame = host
        .engine
        .take_canvas_with_display(&mut Default::default())
        .unwrap()
        .unwrap();
    host.pending = Some(frame.acknowledgement);
    turn(owner, &mut host, Event::Failed(5));
    assert!(host.pending.is_none());
    assert_eq!(turn(owner, &mut host, Event::Idle), Step::Replace);
    assert_eq!(owner.session.active_release(), ActiveRelease::Embedded);
    assert_eq!(host.engine.plan().encode(), original.encode());
    drop(guard);
    assert_eq!(
        active.open().unwrap().1.session.plan.encode(),
        original.encode()
    );
    active.finish(Ok(())).unwrap();
}
