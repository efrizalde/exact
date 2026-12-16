//! WGSL to signed DXIL, one container per entry point (LLP 1187 D3). The translator writes
//! HLSL with the canonical registers of `DXIL_SHADER_ABI`, and the Windows SDK's compiler
//! compiles and its validator signs each entry.
use crate::reflect::{Shader, interfaces};
use exact_gpu_device::VertexLayout;
use exact_gpu_manifest::{
    check_vertex_layout,
    dxil::{BakedDxilShader, SPECIAL_CONSTANTS_SPACE, check_container},
    vertex_layouts_digest,
};
use naga::back::hlsl;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

/// The compiler and signing library the ABI names, as `dxc --version` reports them.
const DXC_VERSION: &str = "dxcompiler.dll: 1.8 - 1.8.2502.11 ";
const DXIL_VERSION: &str = "dxil.dll: 1.8(1.8.2502.11)";
/// Where the Windows SDK 10.0.26100 installs them.
const SDK_DXC: &str = r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\dxc.exe";
/// The space of the translator's per-group sampler index buffers, which the bake removes.
const SAMPLER_INDEX_SPACE: u8 = 254;

pub struct DxilCompiler(PathBuf);

impl DxilCompiler {
    /// The compiler `EXACT_DXC` names, else `dxc.exe` on `PATH`, else the Windows SDK's.
    pub fn find() -> Result<Self, String> {
        if let Some(path) = std::env::var_os("EXACT_DXC") {
            return Self::open(path);
        }
        let on_path = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .map(|p| p.join("dxc.exe"))
            .find(|p| p.is_file());
        Self::open(on_path.unwrap_or_else(|| SDK_DXC.into()))
    }

    /// Opens the pinned compiler, refusing one that is missing, another version, or without
    /// the validator that signs its output.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let output = Command::new(path).arg("--version").output().map_err(|e| {
            format!(
                "cannot run dxc at {}: {e}; fix: install the Windows SDK 10.0.26100 or set EXACT_DXC to its dxc.exe",
                path.display()
            )
        })?;
        let version = String::from_utf8_lossy(&output.stdout);
        if !output.status.success() || !version.starts_with(DXC_VERSION) {
            return Err(format!(
                "dxc version {:?} is not the pinned 1.8.2502.11; fix: use the Windows SDK 10.0.26100 compiler",
                version.trim()
            ));
        }
        if !version.contains(DXIL_VERSION) {
            return Err(
                "dxc found no DXIL validator (dxil.dll 1.8.2502.11) to sign its output; fix: keep the SDK's dxil.dll beside dxc.exe"
                    .into(),
            );
        }
        Ok(Self(path.into()))
    }

    /// Compiles one entry and returns its signed container.
    fn compile(&self, source: &str, entry: &str, profile: &str) -> Result<Vec<u8>, String> {
        self.run(source, entry, profile, &[])
    }

    fn run(
        &self,
        source: &str,
        entry: &str,
        profile: &str,
        extra: &[&str],
    ) -> Result<Vec<u8>, String> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stem = std::env::temp_dir().join(format!(
            "exact-dxil-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let (input, output) = (stem.with_extension("hlsl"), stem.with_extension("dxil"));
        std::fs::write(&input, source).map_err(|e| format!("cannot write HLSL: {e}"))?;
        let run = Command::new(&self.0)
            .args([
                "-T",
                profile,
                "-E",
                entry,
                "-HV",
                "2018",
                "-Ges",
                "-no-warnings",
            ])
            .args(["-Qstrip_debug", "-Qstrip_reflect"])
            .args(extra)
            .arg("-Fo")
            .arg(&output)
            .arg(&input)
            .output();
        let _ = std::fs::remove_file(&input);
        let run = run.map_err(|e| format!("cannot run dxc: {e}"))?;
        let bytes = std::fs::read(&output);
        let _ = std::fs::remove_file(&output);
        if !run.status.success() {
            return Err(format!(
                "dxc refused {entry}: {}",
                String::from_utf8_lossy(&run.stderr)
            ));
        }
        bytes.map_err(|e| format!("dxc wrote no container for {entry}: {e}"))
    }
}

/// The translator's options for the canonical registers. Each sampler's register is its
/// binding, read back by `direct_samplers`.
fn options(module: &naga::Module) -> Result<hlsl::Options, String> {
    let mut binding_map = hlsl::BindingMap::default();
    let mut sampler_buffer_binding_map = hlsl::SamplerIndexBufferBindingMap::default();
    for (_, global) in module.global_variables.iter() {
        let Some(binding) = global.binding else {
            continue;
        };
        let space = u8::try_from(binding.group)
            .ok()
            .filter(|g| u32::from(*g) < SAMPLER_INDEX_SPACE.into())
            .ok_or("DXIL bind group above 253; fix: use lower group numbers")?;
        // The translator clamps an index into a uniform only when both this target and the
        // options restrict indexing.
        binding_map.insert(
            binding,
            hlsl::BindTarget {
                space,
                register: binding.binding,
                restrict_indexing: true,
                ..Default::default()
            },
        );
        if matches!(
            module.types[global.ty].inner,
            naga::TypeInner::Sampler { .. }
        ) {
            sampler_buffer_binding_map.insert(
                hlsl::SamplerIndexBufferKey {
                    group: binding.group,
                },
                hlsl::BindTarget {
                    space: SAMPLER_INDEX_SPACE,
                    register: binding.group,
                    ..Default::default()
                },
            );
        }
    }
    Ok(hlsl::Options {
        shader_model: hlsl::ShaderModel::V6_0,
        binding_map,
        fake_missing_bindings: false,
        special_constants_binding: Some(hlsl::BindTarget {
            space: SPECIAL_CONSTANTS_SPACE as u8,
            register: 0,
            ..Default::default()
        }),
        sampler_buffer_binding_map,
        restrict_indexing: true,
        force_loop_bounding: true,
        ..Default::default()
    })
}

/// Rewrites the translator's sampler heap reads, `static const SamplerState s =
/// nagaSamplerHeap[nagaGroupNSamplerIndexArray[b]];`, to direct registers, `SamplerState s :
/// register(sb, spaceN);`, and drops the heaps and index buffers. A text that still names
/// either afterwards is refused.
fn direct_samplers(source: &str) -> Result<String, String> {
    let mut groups = BTreeMap::new();
    let mut out = String::with_capacity(source.len());
    let refused = |line: &str| format!("unrecognized sampler declaration in HLSL: {line}");
    for line in source.lines() {
        if line.starts_with("SamplerState nagaSamplerHeap[2048]:")
            || line.starts_with("SamplerComparisonState nagaComparisonSamplerHeap[2048]:")
        {
            continue;
        }
        if let Some(rest) = line.strip_prefix("StructuredBuffer<uint> ") {
            let suffix = format!(", space{SAMPLER_INDEX_SPACE});");
            if let Some((name, register)) = rest.split_once(" : register(t")
                && let Some(group) = register.strip_suffix(&suffix)
            {
                let group: u32 = group.parse().map_err(|_| refused(line))?;
                groups.insert(name.to_string(), group);
                continue;
            }
        }
        let typed = [
            (
                "static const SamplerState ",
                "SamplerState",
                "nagaSamplerHeap",
            ),
            (
                "static const SamplerComparisonState ",
                "SamplerComparisonState",
                "nagaComparisonSamplerHeap",
            ),
        ]
        .into_iter()
        .find_map(|(prefix, ty, heap)| Some((line.strip_prefix(prefix)?, ty, heap)));
        if let Some((rest, ty, heap)) = typed {
            let (name, read) = rest.split_once(" = ").ok_or_else(|| refused(line))?;
            let (index, register) = read
                .strip_prefix(heap)
                .and_then(|r| r.strip_prefix('['))
                .and_then(|r| r.strip_suffix("]];"))
                .and_then(|r| r.split_once('['))
                .ok_or_else(|| refused(line))?;
            let group = groups.get(index).ok_or_else(|| refused(line))?;
            let register: u32 = register.parse().map_err(|_| refused(line))?;
            out.push_str(&format!(
                "{ty} {name} : register(s{register}, space{group});\n"
            ));
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    if [
        "nagaSamplerHeap",
        "nagaComparisonSamplerHeap",
        "SamplerIndexArray",
    ]
    .iter()
    .any(|name| out.contains(name))
    {
        return Err("sampler heap access left in HLSL; fix: bind samplers directly".into());
    }
    Ok(out)
}

/// Translates one entry to HLSL with the canonical registers. Returns the text and the
/// entry's HLSL name.
fn translate(shader: &Shader, index: usize) -> Result<(String, String), String> {
    let entry = &shader.module.entry_points[index];
    let options = options(&shader.module)?;
    let pipeline = hlsl::PipelineOptions {
        entry_point: Some((entry.stage, entry.name.clone())),
        // A baked entry is reused across sample counts. Preserve the pixel-center
        // position when a multisampled pipeline uses conservative depth.
        multisampled: true,
    };
    let mut text = String::new();
    let reflection = hlsl::Writer::new(&mut text, &options, &pipeline)
        .write(&shader.module, &shader.info, None)
        .map_err(|e| format!("HLSL translation of {}: {e}", entry.name))?;
    let name = match reflection.entry_point_names.as_slice() {
        [Ok(name)] => name.clone(),
        other => return Err(format!("HLSL translation of {}: {other:?}", entry.name)),
    };
    Ok((direct_samplers(&text)?, name))
}

/// Bakes a signed container for each entry point and binds them to the vertex layouts that
/// may use them.
pub fn bake_dxil(
    wgsl: &str,
    layouts: &[&[VertexLayout]],
    compiler: &DxilCompiler,
) -> Result<BakedDxilShader, String> {
    let shader = Shader::parse(wgsl)?;
    if shader.reflection.entries.len() != shader.module.entry_points.len()
        || shader.reflection.entries.is_empty()
        || shader
            .reflection
            .entries
            .iter()
            .any(|e| e.stage == exact_gpu_device::Stages::Compute)
    {
        return Err(
            "DXIL bake requires vertex or fragment entries; fix: use render shaders".into(),
        );
    }
    for layout in layouts {
        check_vertex_layout(&shader.reflection.entries, layout)?;
    }
    let mut containers = Vec::new();
    for (index, entry) in shader.reflection.entries.iter().enumerate() {
        let (text, name) = translate(&shader, index)?;
        let profile = match entry.stage {
            exact_gpu_device::Stages::Vertex => "vs_6_0",
            _ => "ps_6_0",
        };
        let container = compiler.compile(&text, &name, profile)?;
        check_container(&container, entry).map_err(|e| format!("{}: {e}", entry.name))?;
        containers.push(container);
    }
    let mut artifact = BakedDxilShader {
        reflection: shader.reflection,
        vertex_layouts: layouts
            .iter()
            .map(|layout| vertex_layouts_digest(layout))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        manifest_sha256: [0; 32],
        interfaces: interfaces(&shader.module)?,
        containers,
    };
    artifact.manifest_sha256 = artifact.digest();
    artifact.verify()?;
    Ok(artifact)
}

/// The HLSL the bake compiles for each entry, for inspection.
pub fn translate_dxil(wgsl: &str) -> Result<Vec<String>, String> {
    let shader = Shader::parse(wgsl)?;
    if shader
        .reflection
        .entries
        .iter()
        .any(|e| e.stage == exact_gpu_device::Stages::Compute)
    {
        return Err(
            "DXIL bake requires vertex or fragment entries; fix: use render shaders".into(),
        );
    }
    (0..shader.module.entry_points.len())
        .map(|i| translate(&shader, i).map(|(text, _)| text))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn baked_fragment_depth_preserves_pixel_center_at_any_sample_count() {
        let source = "@fragment @early_depth_test(greater_equal)
            fn depth(@builtin(position) p: vec4f) -> @builtin(frag_depth) f32 { return p.z; }";
        let text = translate_dxil(source).unwrap().pop().unwrap();
        assert!(text.contains("SV_Depth"), "{text}");
        assert!(!text.contains("SV_DepthGreaterEqual"), "{text}");
        assert!(!text.contains("centroid"), "{text}");
    }

    const SAMPLED: &str = "@group(1) @binding(3) var t: texture_2d<f32>;
        @group(1) @binding(5) var s: sampler;
        @group(0) @binding(0) var<uniform> u: vec4f;
        @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
            return vec4f(f32(i), 0., 0., 1.) + u;
        }
        @fragment fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
            return textureSample(t, s, p.xy);
        }";

    #[test]
    fn samplers_reach_direct_registers() {
        let texts = translate_dxil(SAMPLED).unwrap();
        assert!(
            texts[1].contains("SamplerState s : register(s5, space1);"),
            "{}",
            texts[1]
        );
        assert!(texts[1].contains("register(t3, space1)"), "{}", texts[1]);
        assert!(
            texts[0].contains("cbuffer u : register(b0)"),
            "{}",
            texts[0]
        );
        assert!(texts[0].contains("space255"), "{}", texts[0]);
    }

    /// The restricting policy reaches the HLSL for uniforms: an index into a uniform array
    /// is clamped to the array, as it is for function, private and workgroup arrays.
    #[test]
    fn uniform_indices_are_clamped() {
        let source = "@group(0) @binding(0) var<uniform> u: array<vec4f, 2>;
            @fragment fn f(@builtin(position) p: vec4f) -> @location(0) vec4f {
                return u[u32(p.x)];
            }";
        let text = translate_dxil(source).unwrap().remove(0);
        assert!(text.contains("u[min(uint("), "{text}");
    }

    /// Seeded: a sampler line in a shape the rewrite does not know is refused, not passed on.
    #[test]
    fn seeded_unrecognized_sampler_heap_read_is_refused() {
        let text = translate_dxil(SAMPLED).unwrap().remove(1);
        let heap = "SamplerState nagaSamplerHeap[2048]: register(s0, space0);\n\
            StructuredBuffer<uint> nagaGroup1SamplerIndexArray : register(t1, space254);\n\
            static const SamplerState s = nagaSamplerHeap[nagaGroup1SamplerIndexArray[5]]";
        let error = direct_samplers(&format!("{heap}\n{text}")).unwrap_err();
        assert!(error.contains("unrecognized sampler"), "{error}");
        let error = direct_samplers("float4 f() { return nagaSamplerHeap[0]; }").unwrap_err();
        assert!(error.contains("left in HLSL"), "{error}");
    }

    #[test]
    #[ignore = "requires the Windows SDK's dxc and dxil.dll"]
    fn dxil_bake_signs_each_entry() {
        let compiler = DxilCompiler::find().unwrap();
        let artifact = bake_dxil(SAMPLED, &[&[]], &compiler).unwrap();
        assert_eq!(artifact.containers.len(), 2);
        artifact.verify().unwrap();
        let encoded =
            exact_gpu_manifest::encode_dxil_manifest(std::slice::from_ref(&artifact)).unwrap();
        assert_eq!(
            exact_gpu_manifest::decode_dxil_manifest(&encoded).unwrap(),
            vec![artifact.clone()]
        );
        // Seeded: a container altered after signing, and one whose digest is cleared.
        let mut altered = artifact.clone();
        let last = altered.containers[0].len() - 1;
        altered.containers[0][last] ^= 1;
        let error =
            check_container(&altered.containers[0], &altered.reflection.entries[0]).unwrap_err();
        assert!(error.contains("digest"), "{error}");
        altered.containers[0][last] ^= 1;
        altered.containers[0][4..20].fill(0);
        let error =
            check_container(&altered.containers[0], &altered.reflection.entries[0]).unwrap_err();
        assert!(error.contains("unsigned"), "{error}");
    }

    /// LLP 1187 §6, question 3: the validator adds only the digest. A container compiled
    /// without validation (`-Vd`) has the signed one's bytes after the digest, and the
    /// checksum of those bytes is the digest the validator writes.
    #[test]
    #[ignore = "requires the Windows SDK's dxc and dxil.dll"]
    fn the_signature_is_the_checksum_of_the_unvalidated_bytes() {
        let compiler = DxilCompiler::find().unwrap();
        let shader = Shader::parse(SAMPLED).unwrap();
        for (index, profile) in [(0, "vs_6_0"), (1, "ps_6_0")] {
            let (text, name) = translate(&shader, index).unwrap();
            let signed = compiler.compile(&text, &name, profile).unwrap();
            let unvalidated = compiler.run(&text, &name, profile, &["-Vd"]).unwrap();
            assert_eq!(unvalidated[4..20], [0; 16]);
            assert_eq!(signed[20..], unvalidated[20..]);
            assert_eq!(
                signed[4..20],
                exact_gpu_manifest::dxil::container_checksum(&unvalidated)
            );
        }
    }

    #[test]
    fn missing_compiler_is_refused_by_name() {
        let error = DxilCompiler::open(r"C:\nowhere\dxc.exe").err().unwrap();
        assert!(
            error.contains("cannot run dxc") && error.contains("EXACT_DXC"),
            "{error}"
        );
    }
}
