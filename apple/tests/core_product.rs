//! Check the first scene, press and resize through both Apple session
//! constructors with the product's links (LLP 1190 C8, C10).
#![cfg(exact_core_product)]
use exact_apple_session::Session;
use exact_engine_api::*;
use exact_scene::text::{AxisOffer, Measurement, StyledPlatform};
use exact_scene::Snapshot;

/// A plain measurer whose answer depends on the size and the offered width: half the size
/// a character, broken into lines at the offer.
struct Measured;
impl Platform for Measured {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        let advance = size / 2.;
        let wrap = ((width / advance).floor() as usize).max(1);
        let n = text.chars().count();
        Metrics::new(
            (advance * n.min(wrap) as f32).min(width),
            size * n.max(1).div_ceil(wrap) as f32,
            size * 0.8,
        )
    }
}

fn viewport(width: f32) -> Viewport {
    Viewport {
        width,
        height: 844.,
        font: 17.,
    }
}

/// Hello's plan as the Apple tool compiles it for the product.
fn plan() -> Vec<u8> {
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../apps/hello/app.contract");
    contract::compile_path_mapped(&source).unwrap().0.encode()
}

/// Each session has its own document generation. Compare the other rows
/// and the scene the host holds after applying them.
fn present<E: Engine>(e: &mut E, scene: &mut Snapshot, seen: &mut Vec<String>) -> Acknowledgement {
    let revision = e.take_revision().unwrap().expect("a revision");
    let h = revision.header;
    let mut rows = serde_json::to_value(&revision).unwrap();
    rows["header"]["generation"] = 0.into();
    seen.push(rows.to_string());
    scene.apply(&revision).unwrap();
    seen.push(format!("{:?}", scene.tables()));
    let receipt = Acknowledgement::new(h.session, h.revision, h.generation);
    seen.push(format!("acknowledge {:?}", e.acknowledge(receipt)));
    receipt
}

/// What a host sees of an opened engine: the first frame, a press on the root as the host
/// shows it, a narrow offer that breaks the label, and the first offer again.
fn script<E: Engine>(e: &mut E) -> Vec<String> {
    let (mut scene, mut seen) = (Snapshot::default(), vec![e.url()]);
    let shown = present(e, &mut scene, &mut seen);
    let root = scene.tables().roots[0];
    let press = Event::Shown {
        revision: shown.revision,
        generation: scene.item(root).unwrap().node.generation,
        input: Box::new(Event::Press { node: root }),
    };
    seen.push(format!("post {:?}", e.post(press)));
    seen.push(format!("run {:?}", e.run()));
    seen.push(format!(
        "after the press {:?}",
        e.take_revision().unwrap().is_none()
    ));
    for width in [60., 390.] {
        seen.push(format!("resize {:?}", e.resize(viewport(width))));
        present(e, &mut scene, &mut seen);
    }
    seen
}

/// The script on the core, through the session a core product's host creates.
fn on_core(measure: Box<dyn Platform>) -> Vec<String> {
    let mut session = Session::boot_core(&plan(), 1, viewport(390.), measure, true).unwrap();
    script(session.engine().unwrap())
}

#[test]
fn hello_on_the_core_presents_its_scene_and_resize() {
    let core = on_core(Box::new(Measured));
    // The first frame holds the label, the press reaches no handler, and the narrow offer
    // breaks the label into another scene.
    assert!(core[2].contains("Hello world"), "{}", core[2]);
    assert_eq!(
        core[4..7],
        ["post Queued", "run Dropped", "after the press true"]
    );
    assert_ne!(core[2], core[9], "the narrow offer's scene");
}

/// A session whose first open is its host's publishes nothing until that open, and then
/// presents what a session opened at creation presents.
#[test]
fn a_session_its_host_opens_presents_the_same_after_that_one_open() {
    let mut session =
        Session::boot_core(&plan(), 1, viewport(390.), Box::new(Measured), false).unwrap();
    let engine = session.engine().unwrap();
    assert!(matches!(engine.take_revision(), Ok(None)));
    assert_eq!(engine.open("/").unwrap(), "/");
    assert_eq!(script(engine), on_core(Box::new(Measured)));
}

/// A measurer that answers twice the advance, behind the session's plain measurer.
struct Wide;
impl Platform for Wide {
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics {
        Measured.measure(text, size * 2., width)
    }
}

struct StyledHello;

impl StyledPlatform for StyledHello {
    fn measure(&self, request: &Measurement<'_>) -> Metrics {
        let [run] = request.runs else {
            panic!("Hello has a single text run");
        };
        let width = match request.width {
            AxisOffer::Definite(width) => width,
            AxisOffer::MinContent => 0.,
            AxisOffer::MaxContent => f32::INFINITY,
        };
        Measured.measure(&run.text, run.style.font_size, width)
    }
}

#[test]
fn hello_plain_and_styled_sessions_agree_and_use_the_supplied_measurement() {
    let mut styled =
        Session::boot_core_styled(&plan(), 1, viewport(390.), Box::new(StyledHello), true).unwrap();
    let observed = script(styled.engine().unwrap());
    assert_eq!(on_core(Box::new(Measured)), observed);
    assert_ne!(on_core(Box::new(Wide))[1], observed[1]);
}

/// The stampable `dev-device` dynamic-core host (`exact_core_dynamic`, `StyleColumn::Web`)
/// boots `apps/notes` (including queuing its HTTPS `allNotes` fetch through `URLSession`)
/// and `apps/apple-tabs` / `apps/product-tabs` cleanly without per-app link generation
/// (`LLP 1242` D2.2, `P11`).
#[cfg(exact_core_dynamic)]
#[test]
fn dev_device_dynamic_core_boots_admitted_apps_and_queues_https_fetches() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    for app in ["hello", "notes", "apple-tabs", "product-tabs"] {
        let source = manifest_dir.join(format!("../apps/{app}/app.contract"));
        let bytes = contract::compile_path_mapped(&source).unwrap().0.encode();
        let mut session =
            Session::boot_core(&bytes, 1, viewport(390.), Box::new(Measured), false).unwrap();
        let engine = session.engine().unwrap();
        // Mirror `App.swift` + `Applier.swift`: lend the live clock before the first `open`.
        assert_eq!(
            engine.engine.live_clock(Box::new(|| 1000.0)),
            Verdict::Accepted
        );
        assert_eq!(engine.open("/").unwrap(), "/");
        let rev = engine
            .take_revision()
            .unwrap()
            .expect("opening revision from dynamic core");
        let mut scene = Snapshot::default();
        scene.apply(&rev).unwrap();
        assert!(
            !scene.tables().roots.is_empty(),
            "{app} rendered empty root"
        );
        if app == "notes" {
            let work = engine.take_work();
            assert!(
                work.iter().any(|w| w.url == "https://notes.example/notes"),
                "notes must queue its HTTPS fetch on dev-device: {work:?}"
            );
        }
    }
}
