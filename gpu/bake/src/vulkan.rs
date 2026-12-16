#[path = "coordinate_one.rs"]
mod coordinate_one;
use crate::reflect::{Shader, interfaces};
use exact_gpu_device::VertexLayout;
use exact_gpu_manifest::{check_vertex_layout, vertex_layouts_digest, vulkan::BakedVulkanShader};
use naga::{
    back::spv::{self, BindingInfo, Capability, WriterFlags},
    proc::{BoundsCheckPolicies, BoundsCheckPolicy},
};
use std::{
    collections::BTreeSet,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub struct SpirvValidator(PathBuf);

impl SpirvValidator {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let result = Command::new(path)
            .arg("--version")
            .output()
            .map_err(|err| {
                format!("cannot run spirv-val: {err}; fix: install the pinned SPIRV-Tools 2025.1")
            })?;
        if !result.status.success() || !result.stdout.starts_with(b"SPIRV-Tools v2025.1 ") {
            return Err("SPIR-V validator version mismatch; fix: use SPIRV-Tools 2025.1".into());
        }
        Ok(Self(path.into()))
    }

    /// Validates one compiled SPIR-V module against Vulkan 1.1 with the pinned validator.
    pub fn validate_module(&self, words: &[u32]) -> Result<(), String> {
        let mut child = Command::new(&self.0)
            .args(["--target-env", "vulkan1.1", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run spirv-val: {e}"))?;
        let bytes: Vec<_> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let write = child.stdin.take().expect("piped stdin").write_all(&bytes);
        let output = child
            .wait_with_output()
            .map_err(|e| format!("spirv-val: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "spirv-val rejected the shader: {}",
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        write.map_err(|e| format!("cannot send SPIR-V to spirv-val: {e}"))
    }
}

/// Bakes a module for each entry point, holding that entry point alone, and binds them to the
/// vertex layouts that may use them. `BakedVulkanShader::modules` says why.
pub fn bake_vulkan(
    wgsl: &str,
    layouts: &[&[VertexLayout]],
    validator: &SpirvValidator,
) -> Result<BakedVulkanShader, String> {
    let shader = Shader::parse(wgsl)?;
    if shader.reflection.entries.len() != shader.module.entry_points.len()
        || shader.reflection.entries.is_empty()
    {
        return Err(
            "Vulkan bake requires vertex, fragment, or compute entries; fix: supply valid shader entry points"
                .into(),
        );
    }
    for layout in layouts {
        check_vertex_layout(&shader.reflection.entries, layout)?;
    }
    let modules = translate_modules(&shader)?;
    for (entry, words) in shader.module.entry_points.iter().zip(&modules) {
        validator
            .validate_module(words)
            .map_err(|e| format!("{}: {e}", entry.name))?;
    }
    let mut artifact = BakedVulkanShader {
        reflection: shader.reflection,
        vertex_layouts: layouts
            .iter()
            .map(|layout| vertex_layouts_digest(layout))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        manifest_sha256: [0; 32],
        interfaces: interfaces(&shader.module)?,
        modules,
    };
    artifact.manifest_sha256 = artifact.digest();
    artifact.verify()?;
    Ok(artifact)
}

fn translate_modules(shader: &Shader) -> Result<Vec<Vec<u32>>, String> {
    let restrict = BoundsCheckPolicy::Restrict;
    let options = spv::Options {
        lang_version: (1, 3),
        flags: WriterFlags::FORCE_POINT_SIZE,
        fake_missing_bindings: false,
        binding_map: shader
            .module
            .global_variables
            .iter()
            .filter_map(|(_, v)| {
                let b = v.binding?;
                Some((
                    b,
                    BindingInfo {
                        descriptor_set: b.group,
                        binding: b.binding,
                        binding_array_size: None,
                        external_texture: false,
                    },
                ))
            })
            .collect(),
        capabilities: Some(
            [
                Capability::Shader,
                Capability::Float16,
                Capability::ImageQuery,
                Capability::DerivativeControl,
                Capability::Sampled1D,
                Capability::Image1D,
                Capability::StorageBuffer16BitAccess,
                Capability::UniformAndStorageBuffer16BitAccess,
            ]
            .into_iter()
            .collect(),
        ),
        bounds_check_policies: BoundsCheckPolicies {
            index: restrict,
            buffer: restrict,
            image_load: restrict,
            binding_array: restrict,
        },
        use_storage_input_output_16: false,
        ..Default::default()
    };
    let mut modules = Vec::new();
    for entry in &shader.module.entry_points {
        let pipeline = spv::PipelineOptions {
            shader_stage: entry.stage,
            entry_point: entry.name.clone(),
        };
        let mut words = spv::write_vec(&shader.module, &shader.info, &options, Some(&pipeline))
            .map_err(|e| format!("Vulkan shader translation of {}: {e}", entry.name))?;
        coordinate_one::match_coordinate_type(&mut words);
        modules.push(words);
    }
    Ok(modules)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHADER: &str = "@vertex fn vs() -> @builtin(position) vec4f { return vec4f(0.); }";

    fn pinned_validator() -> SpirvValidator {
        SpirvValidator::open(
            std::env::var_os("EXACT_SPIRV_VAL").unwrap_or_else(|| "spirv-val".into()),
        )
        .unwrap()
    }

    #[test]
    #[ignore = "requires the pinned SPIR-V validator"]
    fn vulkan_bake_passes_the_pinned_validator() {
        let validator = pinned_validator();
        let artifact = bake_vulkan(SHADER, &[&[]], &validator).unwrap();
        assert_eq!(artifact.modules[0][1], 0x0001_0300);
        artifact.verify().unwrap();
        // Verification admits each module only with its one reflected entry point.
        let two =
            format!("{SHADER} @fragment fn fs() -> @location(0) vec4f {{ return vec4f(1.); }}");
        let artifact = bake_vulkan(&two, &[&[]], &validator).unwrap();
        assert_eq!(artifact.modules.len(), 2);
        artifact.verify().unwrap();
    }

    #[test]
    #[ignore = "requires the pinned SPIR-V validator"]
    fn unsigned_texture_coordinates_keep_their_bounds_check() {
        let validator = pinned_validator();
        let source = "@group(0) @binding(0) var t: texture_2d<f32>;
            @fragment fn f(@builtin(position) p: vec4f) -> @location(0) vec4f {
                return textureLoad(t, vec2u(p.xy), 0);
            }";
        let shader = bake_vulkan(source, &[&[]], &validator).unwrap();
        // The coordinate's composite holds the unsigned constant 1.
        let words = &shader.modules[0];
        let (mut unsigned, mut vector) = (0, 0);
        let (mut ones, mut composites) = (Vec::new(), Vec::new());
        let mut at = 5;
        while at < words.len() {
            let n = (words[at] >> 16) as usize;
            let op = spirv::Op::from_u32(words[at] & 0xffff);
            match (op, &words[at + 1..at + n]) {
                (Some(spirv::Op::TypeInt), [id, 32, 0]) => unsigned = *id,
                (Some(spirv::Op::TypeVector), [id, t, 2]) if *t == unsigned => vector = *id,
                (Some(spirv::Op::Constant), [t, id, 1]) if *t == unsigned => ones.push(*id),
                (Some(spirv::Op::ConstantComposite), [t, _, parts @ ..]) if *t == vector => {
                    composites.push(parts.to_vec())
                }
                _ => (),
            }
            at += n;
        }
        assert_eq!(composites.len(), 1);
        assert!(
            composites[0].iter().all(|c| ones.contains(c)),
            "{composites:?}"
        );
        // Recreate the writer's signed constituent in the same validated module.
        let mut words = shader.modules[0].clone();
        let (mut signed, mut unsigned, mut vector, mut signed_one) = (0, 0, 0, 0);
        let mut changed = 0;
        let mut at = 5;
        while at < words.len() {
            let n = (words[at] >> 16) as usize;
            let op = spirv::Op::from_u32(words[at] & 0xffff);
            match (op, &mut words[at + 1..at + n]) {
                (Some(spirv::Op::TypeInt), [id, 32, 1]) => signed = *id,
                (Some(spirv::Op::TypeInt), [id, 32, 0]) => unsigned = *id,
                (Some(spirv::Op::TypeVector), [id, t, 2]) if *t == unsigned => vector = *id,
                (Some(spirv::Op::Constant), [t, id, 1]) if *t == signed => signed_one = *id,
                (Some(spirv::Op::ConstantComposite), [t, _, x, y])
                    if *t == vector && signed_one != 0 =>
                {
                    *x = signed_one;
                    *y = signed_one;
                    changed += 1;
                }
                _ => (),
            }
            at += n;
        }
        assert_eq!(changed, 1);
        assert!(
            validator
                .validate_module(&words)
                .unwrap_err()
                .contains("vector element type")
        );
    }

    #[test]
    fn a_vertex_layout_whose_types_disagree_with_the_shader_is_refused() {
        use exact_gpu_device::{VertexAttribute, VertexFormat, VertexStep};
        let wgsl = "@vertex fn vs(@location(0) i: u32, @location(1) p: vec2f) -> @builtin(position) vec4f { return vec4f(p, f32(i), 1.); }";
        let reflection = Shader::parse(wgsl).unwrap().reflection;
        let layout = |first| {
            vec![VertexLayout {
                stride: 12,
                step: VertexStep::Vertex,
                attributes: vec![
                    VertexAttribute {
                        format: first,
                        offset: 0,
                        location: 0,
                    },
                    VertexAttribute {
                        format: VertexFormat::Float32x2,
                        offset: 4,
                        location: 1,
                    },
                ],
            }]
        };
        check_vertex_layout(&reflection.entries, &layout(VertexFormat::Uint32)).unwrap();
        let error =
            check_vertex_layout(&reflection.entries, &layout(VertexFormat::Float32)).unwrap_err();
        assert!(error.contains("disagrees"), "{error}");
    }

    #[test]
    fn vulkan_f16_shader_emits_f16_capabilities_and_passes_manifest_verify() {
        let wgsl = "enable f16;
            struct Params { tint: vec4<f16> }
            @group(0) @binding(0) var<uniform> params: Params;
            @group(0) @binding(1) var<storage, read> weights: array<vec4<f16>>;
            @vertex fn vs() -> @builtin(position) vec4f { return vec4f(0., 0., 0., 1.); }
            @fragment fn fs() -> @location(0) vec4f {
                let c = params.tint + weights[0];
                return vec4f(f32(c.x), f32(c.y), f32(c.z), f32(c.w));
            }";
        let shader = Shader::parse(wgsl).expect("parse f16 WGSL");
        let modules = translate_modules(&shader).expect("translate f16 SPIR-V");
        let mut artifact = BakedVulkanShader {
            reflection: shader.reflection,
            vertex_layouts: vec![vertex_layouts_digest(&[])],
            manifest_sha256: [0; 32],
            interfaces: interfaces(&shader.module).expect("interfaces"),
            modules,
        };
        artifact.manifest_sha256 = artifact.digest();
        artifact
            .verify()
            .expect("f16 SPIR-V passes manifest verify");
        assert!(artifact.requires_shader_f16());

        let plain = Shader::parse(SHADER).expect("parse plain WGSL");
        let plain_words = translate_modules(&plain).expect("translate plain SPIR-V");
        assert!(!exact_gpu_manifest::vulkan::spirv_uses_f16(&plain_words[0]));
    }

    #[test]
    #[ignore = "requires the pinned SPIR-V validator"]
    fn seeded_vulkan_spirv_instruction_is_refused() {
        let validator = pinned_validator();
        let mut artifact = bake_vulkan(SHADER, &[&[]], &validator).unwrap();
        artifact.modules[0][5] &= 0xffff;
        let error = validator.validate_module(&artifact.modules[0]).unwrap_err();
        assert!(error.contains("word count"), "{error}");
    }
}
