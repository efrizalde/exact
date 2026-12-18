//! The generated device frames on the full device and on every model: each frame is served,
//! with the reference's bytes on the full device, or refused by name before any Vulkan call,
//! and nothing reaches the driver that the model does not support. A frame that draws with
//! indirect arguments is held as well to the same draw with its arguments inline.
use super::indirect_readback::{draws_indirect, inline};
use super::{device_frames::*, generated::collect, *};
use crate::model::{self, MODELS, Model};
use std::collections::BTreeMap;

/// What one selection did with the frames.
#[derive(Default)]
struct Outcome {
    served: usize,
    refused: BTreeMap<String, Vec<String>>,
    /// A refusal after a Vulkan call, a served frame whose bytes differ from the reference's,
    /// or a call the model does not support.
    failures: Vec<String>,
    /// Each frame's refusal, by name.
    refusals: BTreeMap<String, String>,
    /// Served frames whose bytes differ from the reference's, by name.
    differs: Vec<String>,
}

/// Frames the reference draws wrong on one driver, by the driver's device name and version.
/// Each draws with indirect arguments: there the reference's bytes differ from its own
/// direct draw's (16 of 16 pixels in the indirect fixture) and this executor's do not, so
/// the frame is held to the direct draw alone. The set is exact.
const REFERENCE_WRONG: [(&str, u32, &[&str]); 1] = [(
    "Adreno (TM) 722",
    0x8032_0038,
    &[
        "vertex Float32 indirect",
        "vertex Float32 indexed indirect u32",
        "vertex Float32x2 indirect",
        "vertex Float32x2 indexed indirect u32",
        "vertex Float32x3 indirect",
        "vertex Float32x3 indexed indirect u32",
        "vertex Float32x4 indirect",
        "vertex Float32x4 indexed indirect u32",
        "vertex Uint32 indirect",
        "vertex Uint32 indexed indirect u32",
        "vertex Unorm8x4 indirect",
        "vertex Unorm8x4 indexed indirect u32",
        "vertex Float32 indexed indirect u32, instance slot",
    ],
)];

/// The frames held wrong on the driver of this device name and version: none on any other.
fn reference_wrong(device: &str, version: u32) -> &'static [&'static str] {
    let held = REFERENCE_WRONG
        .iter()
        .find(|(name, driver, _)| (*name, *driver) == (device, version));
    held.map_or(&[], |(_, _, frames)| frames)
}

/// Holds the frames that differ from the reference to the set held wrong: a frame that
/// differs outside the set fails, and so does a frame of the set that matches.
fn hold(differs: &[String], held: &[&str]) -> Vec<String> {
    let more = differs
        .iter()
        .filter(|name| !held.contains(&name.as_str()))
        .map(|name| format!("{name}: bytes differ from the reference"));
    let fewer = held
        .iter()
        .filter(|name| !differs.iter().any(|d| d == *name))
        .map(|name| format!("{name}: held wrong on the reference here, and its bytes match"));
    more.chain(fewer).collect()
}

/// Refusals each selection must make, by frame and a word of the reason: each is a
/// check this executor once lacked.
fn expected(selection: Option<Model>) -> Vec<(&'static str, &'static str)> {
    use Model::*;
    let mut rows = vec![
        ("vertex attribute unaligned", "unaligned"),
        (
            "fragment input the vertex entry does not write",
            "stage interface mismatch",
        ),
    ];
    if let Some(m) = selection {
        if m != NarrowFormats {
            rows.push(("vertex slice prefix sentinel", "GPU-selected vertices"));
        }
        if matches!(m, Adreno620 | Minimum11) {
            rows.push(("fragment output at location 5", "stage interface exceeds"));
            rows.push(("texture over 2 GiB", "maxResourceSize"));
        }
        if m == Minimum11 {
            rows.push(("vertex Float32 indexed u32", "fullDrawIndexUint32"));
        }
        if matches!(m, Adreno620 | Minimum11 | NarrowFormats) {
            rows.push(("sample Depth32Float Linear", "linear filtering"));
        }
        if m == NarrowFormats {
            rows.push(("pipeline only R8Unorm", "COLOR_ATTACHMENT_BLEND"));
            rows.push(("pipeline only Rgba16Float", "COLOR_ATTACHMENT"));
            rows.push(("vertex Float32x3 direct", "vertex format"));
        }
    }
    rows
}

/// Whether an indirect frame's bytes are those of the same draw with its arguments inline.
/// That draw has a device of its own: the frame's resources stay with the first.
fn direct(
    caps: Capabilities,
    shaders: &[(&str, BakedVulkanShader)],
    frame: &Frame,
    actual: &generated::Output,
) -> bool {
    let mut alone = native(caps);
    let registered = shaders.iter().map(|(_, s)| s.clone());
    alone.register(registered.collect()).unwrap();
    let id = SubmissionId(*actual.keys().next().map_or(&1, |(id, _)| id));
    collect(&mut alone, &[(id, inline(frame))]).as_ref() == Ok(actual)
}

fn reason(text: &str) -> String {
    let text = text.split("; fix").next().unwrap_or(text);
    text.split(" (")
        .next()
        .unwrap_or(text)
        .chars()
        .take(90)
        .collect()
}

/// `driver` stands in for the device's own name and driver version where it is given.
fn run(
    selection: Option<Model>,
    frames: &[(Generated, Frame)],
    driver: Option<(&str, u32)>,
) -> Outcome {
    model::select(selection);
    model::take_violations();
    // Each optional capability the frames use is asked for where the device grants it.
    let wanted = Capabilities::INDIRECT_FIRST_INSTANCE | Capabilities::SAMPLE_COUNT_TWO;
    let caps = [
        wanted,
        Capabilities::INDIRECT_FIRST_INSTANCE,
        Capabilities::SAMPLE_COUNT_TWO,
    ]
    .into_iter()
    .find(|&c| VulkanDevice::new(c).is_ok())
    .unwrap_or_default();
    let mut d = native(caps);
    let mut reference = oracle(caps);
    let shaders = baked();
    let device_shaders: Vec<_> = shaders
        .into_iter()
        .filter(|(wgsl, _)| [COLOR, UINT, SAMPLE, SAMPLE_DEPTH, COMPARE_DEPTH].contains(wgsl))
        .collect();
    d.register(device_shaders.iter().map(|(_, s)| s.clone()).collect())
        .unwrap();
    reference
        .register_shaders(device_shaders.iter().map(|(w, s)| source(w, s)).collect())
        .unwrap();
    let mut out = Outcome::default();
    let first = model::first_render_passes();
    for (n, (g, frame)) in frames.iter().enumerate() {
        if g.large && !matches!(selection, Some(Model::Adreno620 | Model::Minimum11)) {
            continue;
        }
        let id = SubmissionId(n as u64 + 1);
        let made = d.cx.trace.borrow().created;
        let actual = collect(&mut d, &[(id, frame.clone())]);
        let violations = model::take_violations();
        for message in d.take_validation_messages() {
            // Vulkan discards an output with no attachment; the layer warns of it.
            if !(g.name == "fragment output at location 5"
                && message.contains("ShaderOutputNotConsumed"))
            {
                out.failures
                    .push(format!("{}: diagnostic: {message}", g.name));
            }
        }
        if !violations.is_empty() {
            out.failures.push(format!(
                "{}: reached the driver unsupported: {violations:?}",
                g.name
            ));
        }
        match actual {
            Ok(actual) => {
                out.served += 1;
                if selection.is_none() {
                    if draws_indirect(&g.name) && !direct(caps, &device_shaders, frame, &actual) {
                        out.failures.push(format!(
                            "{}: bytes differ from the equivalent direct draw",
                            g.name
                        ));
                    }
                    match collect(&mut reference, &[(id, frame.clone())]) {
                        Ok(expected) if expected == actual => {}
                        Ok(_) => out.differs.push(g.name.clone()),
                        Err(e) => eprintln!(
                            "{}: served; the reference refused it: {}",
                            g.name,
                            reason(&e)
                        ),
                    }
                }
            }
            Err(e) => {
                if d.cx.trace.borrow().created != made {
                    out.failures
                        .push(format!("{}: refused after a Vulkan call: {e}", g.name));
                }
                out.refused
                    .entry(reason(&e))
                    .or_default()
                    .push(g.name.clone());
                out.refusals.insert(g.name.clone(), e);
            }
        }
    }
    let p = d.profile();
    let legacy = p.rendering == Path::Legacy && p.render_pass2 == Path::Legacy;
    let made = model::first_render_passes() - first;
    if legacy != (made > 0) {
        out.failures
            .push(format!("first-generation render passes {made} with {p:?}"));
    }
    eprintln!("{selection:?}: {made} first-generation render passes");
    for (frame, word) in expected(selection) {
        if !out.refusals.get(frame).is_some_and(|r| r.contains(word)) {
            out.failures.push(format!(
                "{frame}: not refused for {word}: {:?}",
                out.refusals.get(frame)
            ));
        }
    }
    for message in d.take_validation_messages() {
        out.failures.push(format!("diagnostic: {message}"));
    }
    // The held set is exact where the comparison that supplies it ran: a model's run
    // compared no frame with the reference, and is held to none.
    if selection.is_none() {
        let properties = d.cx.properties;
        let name = properties.device_name_as_c_str().unwrap().to_string_lossy();
        let (name, version) = driver.unwrap_or((&name, properties.driver_version));
        let held = reference_wrong(name, version);
        out.failures.extend(hold(&out.differs, held));
    }
    model::select(None);
    out
}

/// The held set is exact on its driver and empty on every other, and each frame in it is one
/// the direct draw holds.
#[test]
fn seeded_sets_one_frame_more_or_fewer_than_the_reference_s_wrong_frames_fail_by_name() {
    let held = reference_wrong("Adreno (TM) 722", 0x8032_0038);
    assert_eq!(held.len(), 13);
    let names: Vec<_> = device_frames::frames()
        .into_iter()
        .map(|g| g.name)
        .collect();
    for frame in held {
        assert!(
            draws_indirect(frame) && names.iter().any(|n| n == frame),
            "{frame}"
        );
    }
    let exact: Vec<String> = held.iter().map(|name| name.to_string()).collect();
    assert_eq!(hold(&exact, held), Vec::<String>::new());
    let mut more = exact.clone();
    more.push("vertex Float32 indirect, instance slot".into());
    assert_eq!(
        hold(&more, held),
        ["vertex Float32 indirect, instance slot: bytes differ from the reference"]
    );
    assert_eq!(
        hold(&exact[1..], held),
        ["vertex Float32 indirect: held wrong on the reference here, and its bytes match"]
    );
    // Another driver version, another device and the software driver hold nothing.
    for (device, version) in [
        ("Adreno (TM) 722", 0x8032_0039),
        ("Adreno (TM) 620", 0x8032_0038),
    ] {
        assert!(reference_wrong(device, version).is_empty());
        assert_eq!(hold(&exact[..1], reference_wrong(device, version)).len(), 1);
    }
}

/// An indirect frame drawn wrong is refused by the direct draw: with its arguments changed
/// to no vertices, the frame's bytes are not those of three vertices drawn inline.
#[test]
#[ignore = "requires a Vulkan device"]
fn seeded_indirect_arguments_that_draw_nothing_differ_from_the_direct_draw() {
    let shaders = baked();
    let g = device_frames::frames()
        .into_iter()
        .find(|g| g.name == "vertex Float32 indirect")
        .unwrap();
    let frame = rewrite(&g.frame, &shaders);
    let words = |args: [u32; 4]| {
        args.into_iter()
            .flat_map(u32::to_le_bytes)
            .collect::<Vec<_>>()
    };
    let at = frame
        .bytes
        .windows(16)
        .rposition(|w| w == words([3, 1, 0, 0]));
    let mut nothing = frame.clone();
    nothing.bytes[at.unwrap()..][..16].copy_from_slice(&words([0, 1, 0, 0]));
    let caps = Capabilities::INDIRECT_FIRST_INSTANCE;
    for (frame, same) in [(frame, true), (nothing, false)] {
        let mut d = native(caps);
        let registered = shaders.iter().map(|(_, s)| s.clone());
        d.register(registered.collect()).unwrap();
        let actual = collect(&mut d, &[(SubmissionId(1), frame.clone())]).unwrap();
        assert_eq!(direct(caps, &shaders, &frame, &actual), same);
    }
}

/// On the recorded driver the held set is checked where the frames were compared with the
/// reference, which is on the unrestricted device alone. This device draws every frame as
/// the reference does, so under the recorded driver's name and version the unrestricted run
/// fails for each held frame, by name, and for an unheld frame that differs; a model's run
/// compared nothing and is held to nothing.
#[test]
#[ignore = "requires a Vulkan device"]
fn seeded_recorded_driver_holds_its_wrong_frames_only_where_the_reference_was_compared() {
    let recorded = REFERENCE_WRONG[0];
    let shaders = baked();
    let unheld = "vertex Float32 indirect, instance slot";
    // The held frames and one beside them.
    let frames: Vec<_> = device_frames::frames()
        .into_iter()
        .filter(|g| recorded.2.contains(&g.name.as_str()) || g.name == unheld)
        .map(|g| {
            let frame = rewrite(&g.frame, &shaders);
            (g, frame)
        })
        .collect();
    assert_eq!(frames.len(), recorded.2.len() + 1);
    let held = |out: &Outcome| -> Vec<String> {
        let of_the_set = |f: &&String| f.contains("reference");
        out.failures.iter().filter(of_the_set).cloned().collect()
    };
    let driver = Some((recorded.0, recorded.1));
    for selection in MODELS.map(Some) {
        let out = run(selection, &frames, driver);
        // A model serves what it supports of them, and compares none with the reference.
        assert!(out.differs.is_empty(), "{selection:?}");
        assert_eq!(held(&out), Vec::<String>::new(), "{selection:?}");
    }
    let out = run(None, &frames, driver);
    // It serves what its profile supports of them, each with the reference's bytes.
    assert!(out.served > 0 && out.differs.is_empty());
    assert_eq!(held(&out), hold(&[], recorded.2));
    assert_eq!(held(&out).len(), 13);
    // Its own driver holds nothing, and neither run fails for the set.
    assert_eq!(held(&run(None, &frames, None)), Vec::<String>::new());
    let mut more = out.differs.clone();
    more.push(unheld.to_owned());
    assert_eq!(
        hold(&more, recorded.2)[0],
        format!("{unheld}: bytes differ from the reference")
    );
}

/// The full device, then each model, over every generated frame.
#[test]
fn every_generated_frame_is_served_or_refused_before_the_driver_on_every_model() {
    let shaders = baked();
    let frames: Vec<_> = device_frames::frames()
        .into_iter()
        .map(|g| {
            let frame = rewrite(&g.frame, &shaders);
            (g, frame)
        })
        .collect();
    assert!(
        frames
            .iter()
            .any(|(g, _)| g.name == SHADOW_FRAME && !g.large)
    );
    let mut failures = Vec::new();
    for selection in [None].into_iter().chain(MODELS.map(Some)) {
        let out = run(selection, &frames, None);
        let refused: usize = out.refused.values().map(Vec::len).sum();
        eprintln!(
            "{selection:?}: {} frames, {} served, {refused} refused",
            frames.len(),
            out.served
        );
        for (why, names) in &out.refused {
            eprintln!("  {:3} {why}: {}", names.len(), names.join(", "));
        }
        if let Some(why) = out.refusals.get(SHADOW_FRAME) {
            failures.push(format!("{selection:?}: shadow comparison refused: {why}"));
        }
        failures.extend(
            out.failures
                .into_iter()
                .map(|f| format!("{selection:?}: {f}")),
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
