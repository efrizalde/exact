//! One rule for which vertex entries a layout set serves (LLP 1187 D3), read the same by
//! the bake's translation, the record's verifier and frame preflight, over a generated set
//! of entries and layouts.
use super::*;
use exact_gpu_manifest::serves;

/// Entries reading locations 0 and 1 as floats, in every combination, and one reading none.
const FLOATS: &str = "
@vertex fn pair(@location(0) p: vec2f) -> @builtin(position) vec4f { return vec4f(p, 0., 1.); }
@vertex fn one(@location(1) x: f32) -> @builtin(position) vec4f { return vec4f(x); }
@vertex fn both(@location(0) p: vec2f, @location(1) x: f32) -> @builtin(position) vec4f {
    return vec4f(p, x, 1.);
}
@vertex fn none(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i)); }
@fragment fn fs() -> @location(0) vec4f { return vec4f(1.); }";

/// An entry reading location 0 as an integer beside one reading it as a float.
const KINDS: &str = "
@vertex fn whole(@location(0) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i)); }
@vertex fn real(@location(0) x: f32) -> @builtin(position) vec4f { return vec4f(x); }
@vertex fn none(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f { return vec4f(f32(i)); }
@fragment fn fs() -> @location(0) vec4f { return vec4f(1.); }";

fn layout(attributes: &[(VertexFormat, u32)]) -> VertexLayout {
    VertexLayout {
        stride: 16,
        step: VertexStep::Vertex,
        attributes: attributes
            .iter()
            .map(|&(format, location)| VertexAttribute {
                format,
                offset: 0,
                location,
            })
            .collect(),
    }
}

/// A library container listing one function, as `metallib` writes its function list.
fn listing(name: &str, stage: Stages) -> Vec<u8> {
    let mut group = b"NAME".to_vec();
    group.extend((name.len() as u16 + 1).to_le_bytes());
    group.extend(name.as_bytes());
    group.extend(b"\0TYPE\x01\x00");
    group.push(u8::from(stage == Stages::Fragment));
    group.extend(b"ENDT");
    let mut bytes = b"MTLB".to_vec();
    bytes.resize(24, 0);
    bytes.extend(40u64.to_le_bytes());
    bytes.extend((group.len() as u64 + 4).to_le_bytes());
    bytes.extend(1u32.to_le_bytes());
    bytes.extend((group.len() as u32 + 4).to_le_bytes());
    bytes.extend(group);
    bytes
}

fn preflight(
    variant: &BakedMetalVariant,
    vertex: &str,
    layouts: &[VertexLayout],
) -> Result<(), Refusal> {
    let desc = PipelineDesc {
        layout: Handle::new(0, 1),
        shader: Handle::new(0, 1),
        vertex_entry: ByteRange {
            offset: 0,
            length: vertex.len() as u32,
        },
        fragment_entry: Some(ByteRange {
            offset: vertex.len() as u32,
            length: 2,
        }),
        vertices: layouts.to_vec(),
        targets: vec![ColorTarget {
            format: Format::Rgba8Unorm,
            blend: None,
            write_mask: 15,
        }],
        depth: None,
        topology: Topology::TriangleList,
        strip_index: None,
        samples: SampleCount::One,
        cull: Cull::None,
        front: FrontFace::Ccw,
    };
    let frame = Frame {
        commands: vec![
            Command::CreateBakedShaderModule(Handle::new(0, 1), variant.key, Default::default()),
            Command::CreatePipelineLayout(Handle::new(0, 1), vec![]),
            Command::CreateRenderPipeline(Handle::new(0, 1), desc),
        ],
        bytes: format!("{vertex}fs").into_bytes(),
    };
    let empty = Map::default();
    let checks = || {
        Checks::new(&frame, &empty, |key, layouts| {
            Some(variant)
                .filter(|v| v.key == key && layouts.is_none_or(|l| *l == v.vertex_layouts_hash))
        })
    };
    let table = ResourceTable::new(1, Capabilities::default());
    super::tests::held(&frame, &table, checks).map(drop)
}

fn record(
    reflection: &ShaderReflection,
    layouts: &[VertexLayout],
    stages: Vec<MetalStageSlots>,
) -> BakedMetalVariant {
    let libraries = stages
        .iter()
        .map(|s| listing(&s.entry_msl, s.stage))
        .collect();
    BakedMetalVariant::new(
        layouts.to_vec(),
        abi(),
        reflection.clone(),
        stages,
        libraries,
    )
}

fn verify(v: &BakedMetalVariant) -> Result<(), String> {
    v.verify(crate::target(), BUFFER_LIMIT, TEXTURE_LIMIT, SAMPLER_LIMIT)
}

#[test]
fn bake_verifier_and_preflight_agree_on_served_entries() {
    use VertexFormat::*;
    // Expected names come from the WGSL above, independently of reflection and serves.
    let none = &["none"][..];
    let pair = &["pair", "none"][..];
    let both = &["pair", "one", "both", "none"][..];
    let real = &["real", "none"][..];
    let sets = [
        (vec![], none, none),
        (vec![layout(&[(Float32x2, 0)])], pair, real),
        (vec![layout(&[(Unorm8x4, 0)])], pair, real),
        (vec![layout(&[(Uint32, 0)])], none, &["whole", "none"]),
        (vec![layout(&[(Float32, 1)])], &["one", "none"], none),
        (vec![layout(&[(Uint32, 1)])], none, none),
        (vec![layout(&[(Float32x2, 0), (Float32, 1)])], both, real),
        (
            vec![layout(&[(Float32x2, 0)]), layout(&[(Float32, 1)])],
            both,
            real,
        ),
        (vec![layout(&[(Float32x4, 0), (Float32x3, 1)])], both, real),
        (vec![layout(&[(Float32, 2)])], none, none),
    ];
    let (mut agreed, mut overheld) = (0, 0);
    for (column, wgsl) in [FLOATS, KINDS].into_iter().enumerate() {
        // Collect a genuine stage for each entry across the two kinds of location 0.
        let all: Vec<_> = [&sets[6].0, &sets[3].0]
            .into_iter()
            .flat_map(|layouts| {
                exact_gpu_bake::translate_metal(wgsl, layouts)
                    .unwrap()
                    .stages
            })
            .collect();
        for (layouts, floats, kinds) in &sets {
            let expected = [floats, kinds][column];
            let t = exact_gpu_bake::translate_metal(wgsl, layouts).unwrap();
            let v = record(&t.reflection, layouts, t.stages);
            let bytes = encode_metal_manifest(&[v]).unwrap();
            let variants = decode_metal_manifest(&bytes).unwrap();
            let v = &variants[0];
            for e in v
                .reflection
                .entries
                .iter()
                .filter(|e| e.stage == Stages::Vertex)
            {
                let wanted = expected.contains(&e.name.as_str());
                assert_eq!(serves(e, layouts), wanted, "{} over {layouts:?}", e.name);
                assert_eq!(v.stage(e.name.as_bytes(), e.stage).is_some(), wanted);
                let admitted = preflight(v, &e.name, layouts);
                if wanted {
                    admitted.unwrap();
                } else {
                    let refusal = admitted.unwrap_err();
                    assert_eq!(refusal.command_index, 2, "{refusal:?}");
                    assert!(refusal.reason.contains(&e.name), "{refusal:?}");
                    // Reseal the record with the incompatible entry inserted in source order.
                    let mut stages = v.stages.clone();
                    stages.push(all.iter().find(|s| s.entry_wgsl == e.name).unwrap().clone());
                    stages.sort_by_key(|s| {
                        v.reflection
                            .entries
                            .iter()
                            .position(|a| a.name == s.entry_wgsl)
                    });
                    let refusal = verify(&record(&v.reflection, layouts, stages)).unwrap_err();
                    assert!(refusal.starts_with("Metal entry map holds"), "{refusal}");
                    overheld += 1;
                }
                agreed += 1;
            }
        }
    }
    assert_eq!((agreed, overheld), (70, 32));
}

fn abi() -> MetalAbi {
    MetalAbi {
        manifest_version: MANIFEST_VERSION,
        target: crate::target(),
        min_os: "14.0".into(),
        msl_version: (2, 4),
        math_mode: MetalMathMode::DefaultFast,
        preserve_invariance: true,
        bounds_check_policy: "restrict".into(),
        translator_version: "naga-30.0.2".into(),
        compiler_version: "listing".into(),
    }
}
