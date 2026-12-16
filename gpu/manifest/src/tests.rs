use super::*;
use exact_gpu_device::{
    ScalarKind, VertexAttribute, VertexFormat, VertexInput, VertexLayout, VertexStep,
};

#[test]
fn fips_180_4_vectors() {
    for (input, expected) in [
        (
            &b""[..],
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
        ),
        (
            b"abc",
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        ),
        (
            b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq",
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        ),
        (
            &vec![b'a'; 1_000_000],
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0",
        ),
    ] {
        let actual = sha256(input).map(|b| format!("{b:02x}")).concat();
        assert_eq!(actual, expected);
    }
}

#[test]
fn duplicate_locations_never_serve_a_vertex_entry() {
    let mut entry = variant().reflection.entries.remove(0);
    for slot in [0, 65] {
        let mut layouts = [location(slot), location(slot)];
        layouts[1].attributes[0].format = VertexFormat::Uint32;
        entry.vertex_inputs.clear();
        assert!(!serves(&entry, &layouts));
        entry
            .vertex_inputs
            .push(VertexInput::new(slot, ScalarKind::Float));
        assert!(serves(&entry, &layouts[..1]));
        assert!(!serves(&entry, &layouts));
        let err = check_vertex_layout(std::slice::from_ref(&entry), &layouts).unwrap_err();
        assert!(
            err.contains(&format!("duplicate vertex location {slot}")),
            "{err}"
        );
    }
}

#[test]
fn layout_key_tracks_the_complete_layout() {
    let mut layout = VertexLayout {
        stride: 8,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32,
            offset: 0,
            location: 0,
        }],
    };
    let digest = |layout: &VertexLayout| vertex_layouts_digest(std::slice::from_ref(layout));
    let base = digest(&layout);
    assert_eq!(base, digest(&layout.clone()));
    assert_ne!(base, vertex_layouts_digest(&[]));
    layout.attributes[0].offset = 4;
    assert_ne!(base, digest(&layout));
}

pub(super) fn variant() -> BakedMetalVariant {
    let key = ShaderKey([4; 32]);
    let stage = Stages::Vertex;
    let entry = "test";
    let data = crate::library::tests::listing(&[("test_", 0)]);
    let binding = MetalBindingSlot {
        group: 0,
        binding: 1,
        stage,
        buffer: Some(0),
        texture: None,
        sampler: None,
        binding_array_size: None,
    };
    BakedMetalVariant::new(
        vec![],
        MetalAbi {
            manifest_version: MANIFEST_VERSION,
            target: MetalTarget::MacOs,
            min_os: "14.0".into(),
            msl_version: (2, 4),
            math_mode: MetalMathMode::Safe,
            preserve_invariance: true,
            bounds_check_policy: "restrict".into(),
            translator_version: "naga-30.0.2".into(),
            compiler_version: "fixture".into(),
        },
        ShaderReflection {
            key,
            entries: vec![exact_gpu_device::ShaderEntryReflection {
                name: entry.into(),
                stage,
                bindings: vec![exact_gpu_device::ShaderBindingReflection {
                    group: 0,
                    binding: 1,
                    visibility: stage,
                    kind: exact_gpu_device::BindingKind::StorageRead,
                    min_binding_size: 4,
                }],
                vertex_inputs: vec![],
            }],
        },
        vec![MetalStageSlots {
            entry_wgsl: entry.into(),
            entry_msl: "test_".into(),
            stage,
            bindings: vec![binding],
            vertex_buffer_slots: vec![1],
            sizes_buffer_slot: Some(30),
            sizes_buffer_fields: vec![Some(0), Some(1)],
            needs_sizes_buffer: true,
            has_vertex_pulling: true,
            max_buffer_slot: 30,
            max_texture_slot: 0,
            max_sampler_slot: 0,
            workgroup_size: [0, 0, 0],
        }],
        vec![data],
    )
}
fn verify(v: &BakedMetalVariant) -> Result<(), String> {
    v.verify(MetalTarget::MacOs, 31, 31, 16)
}

#[test]
fn seeded_corrupted_metallib_digest_is_refused() {
    let mut v = variant();
    verify(&v).unwrap();
    v.libraries[0][4] ^= 1;
    assert!(verify(&v).unwrap_err().contains("SHA-256"));
    v.libraries[0][0] = 0;
    v.manifest_sha256 = v.digest();
    assert!(verify(&v).unwrap_err().contains("magic"));
}

#[test]
fn seeded_target_version_key_and_compiler_options_are_refused() {
    let mut v = variant();
    assert!(v.verify(MetalTarget::IosSimulator, 31, 31, 16).is_err());
    v.abi.manifest_version += 1;
    assert!(verify(&v).is_err());
    v.abi.manifest_version = MANIFEST_VERSION;
    v.abi.preserve_invariance = false;
    assert!(verify(&v).is_err());
    v.abi.preserve_invariance = true;
    v.key.0[0] ^= 1;
    assert!(verify(&v).is_err());
}

#[test]
fn seeded_overlapping_and_out_of_range_slots_are_refused() {
    for slot in [0, 30, 31] {
        let mut v = variant();
        v.stages[0].vertex_buffer_slots[0] = slot;
        v.stages[0].sizes_buffer_fields[1] = Some(slot);
        assert!(verify(&v).unwrap_err().contains("slot"));
    }
    for (texture, sampler) in [(Some(31), None), (None, Some(16))] {
        let mut v = variant();
        v.stages[0].bindings[0].texture = texture;
        v.stages[0].bindings[0].sampler = sampler;
        assert!(verify(&v).unwrap_err().contains("slot"));
    }
}

#[test]
fn seeded_swapped_valid_size_fields_are_refused() {
    let mut v = variant();
    verify(&v).unwrap();
    v.stages[0].sizes_buffer_fields.swap(0, 1);
    assert_eq!(verify(&v).unwrap_err(), "Metal manifest SHA-256 mismatch");
}

#[test]
fn seeded_valid_metadata_edits_are_refused() {
    let edits: [fn(&mut BakedMetalVariant); 4] = [
        |v| v.abi.translator_version.push('_'),
        |v| v.abi.min_os.push_str(".1"),
        |v| v.reflection.entries[0].bindings[0].min_binding_size += 4,
        |v| v.stages[0].entry_msl.push('_'),
    ];
    for edit in edits {
        let mut v = variant();
        edit(&mut v);
        assert_eq!(verify(&v).unwrap_err(), "Metal manifest SHA-256 mismatch");
    }
}

#[test]
fn seeded_manifest_file_smoke() {
    let v = variant();
    let bytes = encode_metal_manifest(std::slice::from_ref(&v)).unwrap();
    assert_eq!(decode_metal_manifest(&bytes).unwrap(), [v]);
    let mut extended = bytes.clone();
    extended.push(0);
    assert_eq!(
        decode_metal_manifest(&extended).unwrap_err(),
        "extended Metal manifest file"
    );
    assert!(
        decode_metal_manifest(&bytes[..bytes.len() - 1])
            .unwrap_err()
            .contains("length")
    );
    let mut flipped = bytes;
    *flipped.last_mut().unwrap() ^= 1;
    assert_eq!(
        decode_metal_manifest(&flipped).unwrap_err(),
        "invalid Metal manifest entry: Metal manifest SHA-256 mismatch"
    );
}

fn location(location: u32) -> VertexLayout {
    VertexLayout {
        stride: 4,
        step: VertexStep::Vertex,
        attributes: vec![VertexAttribute {
            format: VertexFormat::Float32,
            offset: 0,
            location,
        }],
    }
}

/// Three reflected entries, all served by a layout supplying location 3: the fixture's
/// vertex entry (no inputs), another vertex entry reading location 3 and a fragment entry,
/// each with its slots and a library listing its function alone.
fn three_entries() -> BakedMetalVariant {
    let mut v = variant();
    let mut other = v.reflection.entries[0].clone();
    other.name = "other".into();
    other.vertex_inputs = vec![VertexInput::new(3, ScalarKind::Float)];
    let mut fragment = other.clone();
    fragment.name = "fragment".into();
    fragment.stage = Stages::Fragment;
    fragment.vertex_inputs.clear();
    fragment.bindings[0].visibility = Stages::Fragment;
    let mut other_slots = v.stages[0].clone();
    other_slots.entry_wgsl = "other".into();
    other_slots.entry_msl = "other_".into();
    let mut fragment_slots = MetalStageSlots {
        entry_wgsl: "fragment".into(),
        entry_msl: "fragment_".into(),
        stage: Stages::Fragment,
        vertex_buffer_slots: vec![],
        has_vertex_pulling: false,
        sizes_buffer_fields: vec![Some(0)],
        ..v.stages[0].clone()
    };
    fragment_slots.bindings[0].stage = Stages::Fragment;
    v.reflection.entries.extend([other, fragment]);
    v.stages.extend([other_slots, fragment_slots]);
    v.libraries.extend([
        crate::library::tests::listing(&[("other_", 0)]),
        crate::library::tests::listing(&[("fragment_", 1)]),
    ]);
    reseal(v, vec![location(3)])
}

fn reseal(v: BakedMetalVariant, layouts: Vec<VertexLayout>) -> BakedMetalVariant {
    BakedMetalVariant::new(layouts, v.abi, v.reflection, v.stages, v.libraries)
}

#[test]
fn seeded_library_entry_maps_are_held_to_the_reflection() {
    let full = three_entries();
    verify(&full).unwrap();
    let edited = |edit: fn(&mut BakedMetalVariant)| {
        let mut v = three_entries();
        edit(&mut v);
        let layouts = v.vertex_layouts.clone();
        verify(&reseal(v, layouts))
    };
    // A vertex entry the layouts do not serve is left out, with its library.
    let mut unserved = three_entries();
    unserved.stages.remove(1);
    unserved.libraries.remove(1);
    verify(&reseal(unserved.clone(), vec![location(2)])).unwrap();
    assert_eq!(
        verify(&reseal(unserved, vec![location(3)])).unwrap_err(),
        r#"Metal entry map holds ["test", "fragment"] where its vertex layouts serve ["test", "other", "fragment"]"#
    );
    for (edit, refusal) in [
        (
            (|v| v.libraries.truncate(2)) as fn(&mut BakedMetalVariant),
            "a Metal stage without its library",
        ),
        (
            |v| drop((v.stages.remove(0), v.libraries.remove(0))),
            r#"Metal entry map holds ["other", "fragment"] where its vertex layouts serve ["test", "other", "fragment"]"#,
        ),
        (
            |v| drop((v.stages.remove(2), v.libraries.remove(2))),
            r#"Metal entry map holds ["test", "other"] where its vertex layouts serve ["test", "other", "fragment"]"#,
        ),
        (
            |v| v.stages.swap(0, 1),
            r#"Metal entry map holds ["other", "test", "fragment"] where its vertex layouts serve ["test", "other", "fragment"]"#,
        ),
        (
            |v| v.stages[1].entry_msl = "test_".into(),
            "duplicate Metal function name",
        ),
        (
            |v| v.libraries.swap(0, 1),
            r#"the library of Metal entry `test` lists [("other_", Some(Vertex))], not its Vertex function `test_` alone"#,
        ),
        (
            |v| v.libraries[1] = crate::library::tests::listing(&[("other_", 1)]),
            r#"the library of Metal entry `other` lists [("other_", Some(Fragment))], not its Vertex function `other_` alone"#,
        ),
        (
            |v| v.libraries[1] = crate::library::tests::listing(&[("other_", 0), ("test_", 0)]),
            r#"the library of Metal entry `other` lists [("other_", Some(Vertex)), ("test_", Some(Vertex))], not its Vertex function `other_` alone"#,
        ),
        (
            |v| v.libraries[1] = crate::library::tests::listing(&[]),
            "the library of Metal entry `other` lists [], not its Vertex function `other_` alone",
        ),
        (
            |v| {
                let entry = v.reflection.entries[1].clone();
                v.reflection.entries.push(entry);
            },
            "duplicate Metal shader entry",
        ),
        (
            |v| {
                v.reflection.entries.clear();
                v.stages.clear();
                v.libraries.clear();
            },
            "empty Metal shader reflection",
        ),
    ] {
        assert_eq!(edited(edit).unwrap_err(), refusal);
    }
    let mut stale = three_entries();
    stale.vertex_layouts[0].stride += 4;
    stale.manifest_sha256 = stale.digest();
    assert_eq!(
        verify(&stale).unwrap_err(),
        "Metal vertex layouts disagree with their digest"
    );
}

#[test]
fn compute_stage_workgroup_size_and_binding_compatibility() {
    let mut compute = variant();
    compute.reflection.entries[0].stage = Stages::Compute;
    compute.reflection.entries[0].bindings[0].visibility = Stages::Compute;
    compute.reflection.entries[0].bindings[0].kind = BindingKind::StorageReadWrite;
    compute.stages[0].stage = Stages::Compute;
    compute.stages[0].bindings[0].stage = Stages::Compute;
    compute.stages[0].vertex_buffer_slots.clear();
    compute.stages[0].has_vertex_pulling = false;
    compute.stages[0].sizes_buffer_fields = vec![Some(0)];
    compute.stages[0].workgroup_size = [8, 8, 1];
    compute.libraries = vec![crate::library::tests::listing(&[("test_", 2)])];
    let sealed = reseal(compute.clone(), vec![]);
    verify(&sealed).unwrap();

    let mut zero_axis = sealed.clone();
    zero_axis.stages[0].workgroup_size = [8, 0, 1];
    let zero_axis = reseal(zero_axis, vec![]);
    assert!(
        verify(&zero_axis)
            .unwrap_err()
            .contains("non-zero workgroup_size")
    );

    let mut non_compute = variant();
    non_compute.stages[0].workgroup_size = [1, 1, 1];
    let non_compute = reseal(non_compute, vec![]);
    assert!(
        verify(&non_compute)
            .unwrap_err()
            .contains("zero workgroup_size")
    );

    assert!(binding_kind_compatible(
        BindingKind::Texture,
        BindingKind::Texture
    ));
    assert!(binding_kind_compatible(
        BindingKind::Texture,
        BindingKind::TextureUnfilterable
    ));
    assert!(binding_kind_compatible(
        BindingKind::TextureUnfilterable,
        BindingKind::TextureUnfilterable
    ));
    assert!(!binding_kind_compatible(
        BindingKind::TextureUnfilterable,
        BindingKind::Texture
    ));
    assert!(!binding_kind_compatible(
        BindingKind::TextureUint,
        BindingKind::Texture
    ));
}
