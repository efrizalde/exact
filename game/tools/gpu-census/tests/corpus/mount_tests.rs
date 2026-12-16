//! Seeds for the rule that a pipeline set is one mount format's (`mounts.rs`).
use super::Census;
use super::mounts::{Held, MOUNTS, check, counted, prepares, stated};
use exact_gpu_device::*;
use std::collections::BTreeSet;

const TEXT: &str = "@vertex fn v() -> @builtin(position) vec4f { return vec4f(0.0); }\n\
                    @fragment fn f() -> @location(0) vec4f { return vec4f(0.0); }\n";

fn pipeline(frame: &mut Frame, target: Option<Format>) {
    let entry = |at: usize| ByteRange {
        offset: (TEXT.len() + at) as u32,
        length: 1,
    };
    let desc = PipelineDesc {
        layout: Handle::new(0, 1),
        shader: Handle::new(0, 1),
        vertex_entry: entry(0),
        fragment_entry: target.is_some().then(|| entry(1)),
        vertices: Vec::new(),
        targets: target
            .map(|format| ColorTarget {
                format,
                blend: None,
                write_mask: 15,
            })
            .into_iter()
            .collect(),
        depth: Some(DepthState {
            format: Format::Depth32Float,
            write: true,
            compare: Compare::GreaterEqual,
            stencil: StencilState::default(),
            bias_constant: 0,
            bias_slope: Scalar::new(0.0),
        }),
        topology: Topology::TriangleList,
        strip_index: None,
        samples: SampleCount::One,
        cull: Cull::None,
        front: FrontFace::Ccw,
    };
    let handle = Handle::new(frame.commands.len() as u32, 1);
    frame
        .commands
        .push(Command::CreateRenderPipeline(handle, desc));
}

/// One module's first frame on a mount that states `mount`: a pipeline that draws to the
/// mount's target, one that draws linear light and one that writes depth alone.
pub(super) fn first_frame(mount: &Format) -> Frame {
    let code = ByteRange {
        offset: 0,
        length: TEXT.len() as u32,
    };
    let uniform = BindingLayout {
        binding: 0,
        visibility: Stages::Fragment,
        kind: BindingKind::Uniform,
    };
    let mut frame = Frame {
        commands: vec![
            Command::CreateShaderModule(Handle::new(0, 1), code, Capabilities::default()),
            Command::CreateBindGroupLayout(Handle::new(0, 1), vec![uniform]),
            Command::CreatePipelineLayout(Handle::new(0, 1), vec![Handle::new(0, 1)]),
        ],
        bytes: [TEXT.as_bytes(), b"vf"].concat(),
    };
    let linear = exact_game_render_core::LINEAR_FORMAT;
    for target in [Some(*mount), Some(linear), None] {
        pipeline(&mut frame, target);
    }
    frame
}

fn launched(census: &mut Census, mount: &Format, frame: &Frame) -> Result<(), String> {
    census.launch("seeded", mount, &["meshes".to_string()], &["game"], frame)
}

/// Two launches of one module, one on each mount format, as a sweep of the mount's
/// format records them.
fn swept() -> Census {
    let mut census = Census::default();
    for mount in &MOUNTS {
        launched(&mut census, mount, &first_frame(mount)).unwrap();
    }
    census
}

/// Two descriptors that differ only in their mount's format are recorded in different
/// sets, and the set a mount of one format prepares does not hold the other's descriptor.
#[test]
fn twin_descriptors_are_recorded_in_their_own_mount_s_set() {
    let ledger = swept().ledgers();
    // The twins, and the two every mount's launch makes.
    assert_eq!(ledger.pipelines.lines().count(), 4, "{}", ledger.pipelines);
    let held = check(&ledger.sets, &ledger.pipelines).unwrap();
    let (rgba, bgra) = (&held["Rgba8Unorm"], &held["Bgra8Unorm"]);
    let only = |held: &Held| {
        let mut sets = held.sets.values();
        let set = sets.next().unwrap().clone();
        assert!(sets.next().is_none(), "one module has one set a mount");
        set
    };
    let (of_rgba, of_bgra) = (only(rgba), only(bgra));
    assert_eq!((rgba.encoded.len(), bgra.encoded.len()), (1, 1));
    assert!(of_rgba.is_disjoint(&bgra.encoded), "{}", ledger.sets);
    assert!(of_bgra.is_disjoint(&rgba.encoded), "{}", ledger.sets);
    // What every mount makes is in each mount's set, so a set is a whole launch.
    assert_eq!((rgba.common.len(), &rgba.common), (2, &bgra.common));
    assert_eq!((of_rgba.len(), of_bgra.len()), (3, 3));
    // The module's row names both sets; each mount's launch prepares its three of the four.
    let counts = counted(&ledger.shaders, &held).unwrap();
    let counted = ["Rgba8Unorm", "Bgra8Unorm", ""].map(|mount| counts[mount]);
    assert_eq!(counted, [3, 3, 4], "{}", ledger.shaders);
}

/// A launch that makes a pipeline for another mount's format is refused, and so is a
/// target no mount states that is not the linear one, and a capture that states no mount.
#[test]
fn seeded_launch_for_another_mount_s_format_is_refused() {
    let [rgba, bgra] = MOUNTS;
    let mut census = Census::default();
    let mut both = first_frame(&rgba);
    pipeline(&mut both, Some(bgra));
    let refusal = launched(&mut census, &rgba, &both).unwrap_err();
    let named = "a launch on a Rgba8Unorm mount makes a pipeline for Bgra8Unorm";
    assert!(refusal.contains(named), "{refusal}");
    assert!(census.0.is_empty(), "a refused launch was recorded");
    launched(&mut census, &bgra, &first_frame(&bgra)).unwrap();

    let mut unclassified = first_frame(&rgba);
    pipeline(&mut unclassified, Some(Format::R8Unorm));
    let refusal = launched(&mut census, &rgba, &unclassified).unwrap_err();
    assert!(refusal.contains("draws to R8Unorm, neither"), "{refusal}");

    assert_eq!(stated("case", "Bgra8Unorm\n"), Ok(bgra));
    for unstated in ["", "Rgba16Float", "Rgba8UnormSrgb"] {
        let refusal = stated("case", unstated).unwrap_err();
        assert!(refusal.contains("as the case's `.mount`"), "{refusal}");
    }
}

/// A game's launch makes what its mount's sets hold for it: the other mount's set, a
/// pipeline left unmade, one beyond the set and the twin itself are each refused.
#[test]
fn seeded_launch_outside_its_mount_s_set_is_refused() {
    let [rgba, bgra] = MOUNTS;
    let census = swept();
    let (of_rgba, of_bgra) = (
        census.prepared("game", &rgba),
        census.prepared("game", &bgra),
    );
    let frame = first_frame(&rgba);
    assert_eq!(prepares("game", &rgba, &frame, &of_rgba), Ok(3));
    assert_eq!(
        prepares("game", &bgra, &first_frame(&bgra), &of_bgra),
        Ok(3)
    );
    assert!(census.prepared("another game", &rgba).is_empty());

    let refusal = prepares("game", &rgba, &frame, &of_bgra).unwrap_err();
    let counts = "makes 3 pipelines where its mount's sets hold 3";
    assert!(refusal.contains(counts), "{refusal}");
    let mut fewer = frame.clone();
    fewer.commands.pop();
    let refusal = prepares("game", &rgba, &fewer, &of_rgba).unwrap_err();
    assert!(refusal.contains("makes 2 pipelines"), "{refusal}");
    assert!(refusal.contains("beyond them [], unmade [\""), "{refusal}");
    let mut twin = frame.clone();
    pipeline(&mut twin, Some(bgra));
    let refusal = prepares("game", &rgba, &twin, &of_rgba).unwrap_err();
    assert!(
        refusal.contains("makes a pipeline for Bgra8Unorm"),
        "{refusal}"
    );
}

/// A twin recorded in the other mount's set, or in none, is refused by the check of the
/// recorded sets; so is a set that names no mount format.
#[test]
fn seeded_twin_in_the_wrong_mount_s_set_is_refused() {
    let ledger = swept().ledgers();
    let held = check(&ledger.sets, &ledger.pipelines).unwrap();
    let twin = held["Bgra8Unorm"].encoded.first().unwrap();
    let sibling = held["Rgba8Unorm"].encoded.first().unwrap();
    // The twin beside its sibling, in the RGBA mount's set.
    let moved = ledger
        .sets
        .lines()
        .map(|row| match row.starts_with("pipelines\tRgba8Unorm\t") {
            true => row.replace(sibling, &format!("{sibling} {twin}")) + "\n",
            false => row.to_string() + "\n",
        })
        .collect::<String>();
    assert_ne!(moved, ledger.sets);
    let refusal = check(&moved, &ledger.pipelines).unwrap_err();
    let named = format!("holds {twin}, which draws to Bgra8Unorm");
    assert!(
        refusal.contains("the Rgba8Unorm set") && refusal.contains(&named),
        "{refusal}"
    );
    // The twin's own set removed: a recorded descriptor no launch prepares.
    let dropped = ledger
        .sets
        .lines()
        .filter(|row| !row.starts_with("pipelines\tBgra8Unorm\t"))
        .map(|row| row.to_string() + "\n")
        .collect::<String>();
    let refusal = check(&dropped, &ledger.pipelines).unwrap_err();
    assert!(
        refusal.contains(&format!("{twin} is in no mount's set")),
        "{refusal}"
    );
    // A set identified by its members alone, as before a set named its mount.
    let unnamed = ledger
        .sets
        .replace("pipelines\tRgba8Unorm\t", "pipelines\t");
    let refusal = check(&unnamed, &ledger.pipelines).unwrap_err();
    assert!(refusal.contains("names no mount format"), "{refusal}");
}

/// The recorded ledgers: each set is one mount format's, every descriptor is in one, and
/// the modules' launches on a mount prepare the pipelines both preflights create.
#[test]
fn the_recorded_sets_are_one_mount_s_launches() {
    let read = |file: &str| std::fs::read_to_string(file).unwrap();
    let pipelines = read("pipelines.tsv");
    let held = check(&read("sets.tsv"), &pipelines).unwrap();
    let shaders = read("shaders.tsv");
    let counts = counted(&shaders, &held).unwrap();
    for (mount, of_mount) in &held {
        println!(
            "{mount}: {} sets hold {} descriptors, {} of the mount's format and {} every \
             mount makes; the modules' launches prepare {}",
            of_mount.sets.len(),
            of_mount.encoded.len() + of_mount.common.len(),
            of_mount.encoded.len(),
            of_mount.common.len(),
            counts[mount]
        );
        // A mount's launch makes every pipeline no mount's format names.
        assert_eq!(of_mount.common, held.values().next().unwrap().common);
    }
    let encoded = held.values().map(|h| h.encoded.len()).sum::<usize>();
    let common = held.values().next().unwrap().common.len();
    assert_eq!(encoded + common, pipelines.lines().count());
    // The engine's target has one format on this tree, so one mount's sets are every
    // module's pipelines: what each preflight creates, module by module.
    assert_eq!(held.keys().collect::<Vec<_>>(), ["Rgba8Unorm"]);
    assert_eq!(counts["Rgba8Unorm"], counts[""]);
    let metal = read("metal-parity.tsv");
    let recorded_metal = |parity: &str| -> Result<(), String> {
        let mut keys = BTreeSet::new();
        for row in parity.lines() {
            let (key, _) = row.split_once('\t').unwrap();
            if !keys.insert(key) {
                return Err(format!("Metal parity repeats shader {key}"));
            }
        }
        for row in shaders.lines() {
            let key = &row.split('\t').next().unwrap()[..8];
            if !keys.remove(key) {
                return Err(format!("Metal parity omits shader {key}"));
            }
        }
        if !keys.is_empty() {
            return Err(format!("Metal parity names unknown shaders {keys:?}"));
        }
        Ok(())
    };
    recorded_metal(&metal).unwrap();
    let clear = shaders
        .lines()
        .find(|row| row.split('\t').nth(2) == Some("pixel-clear"))
        .unwrap();
    let animated = shaders
        .lines()
        .find(|row| {
            row.split('\t')
                .nth(3)
                .is_some_and(|cases| cases.split('+').any(|c| c.ends_with("-animated-effects")))
        })
        .unwrap();
    let socketed = shaders
        .lines()
        .find(|row| {
            row.split('\t')
                .nth(3)
                .is_some_and(|cases| cases.split('+').any(|c| c.ends_with("-socketed-effects")))
        })
        .unwrap();
    for omitted in [clear, animated, socketed] {
        let key = &omitted[..8];
        let missing = metal
            .lines()
            .filter(|row| !row.starts_with(key))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            recorded_metal(&missing),
            Err(format!("Metal parity omits shader {key}"))
        );
    }
    for ledger in ["preflight.tsv", "metal-preflight.tsv"] {
        let text = read(ledger);
        let count = |label: &str| {
            let row = text.lines().find_map(|l| l.strip_prefix(label));
            row.unwrap().trim().parse::<usize>().unwrap()
        };
        let created = count("accepted") + count("refused");
        assert_eq!(created, counts[""], "{ledger}");
    }
}
