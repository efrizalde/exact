use exact_gpu_device::{
    BindingKind, ShaderBindingReflection, ShaderEntryReflection, ShaderKey, ShaderReflection,
    Stages, VertexInput,
};
use naga::{
    AddressSpace, Binding, ImageClass, ImageDimension, Module, ScalarKind, ShaderStage,
    StorageAccess, StorageFormat, TypeInner,
    proc::Layouter,
    valid::{Capabilities, ModuleInfo, ValidationFlags, Validator},
};
use std::collections::BTreeSet;

pub(crate) const TRANSLATOR: &str = exact_gpu_manifest::SHADER_TRANSLATOR;

pub(crate) struct Shader {
    pub module: Module,
    pub info: ModuleInfo,
    pub reflection: ShaderReflection,
    pub workgroup_sizes: Vec<[u32; 3]>,
}

impl Shader {
    pub fn parse(wgsl: &str) -> Result<Self, String> {
        let module = naga::front::wgsl::parse_str(wgsl).map_err(|e| e.emit_to_string(wgsl))?;
        if let Some((_, constant)) = module.overrides.iter().next() {
            return Err(format!(
                "WGSL override {} is unsupported until pipeline constants are recorded",
                constant.name.as_deref().unwrap_or("<unnamed>")
            ));
        }
        let info = Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .map_err(|e| e.emit_to_string(wgsl))?;
        let mut layout = Layouter::default();
        layout.update(module.to_ctx()).map_err(|e| e.to_string())?;
        let mut entries = Vec::new();
        let mut workgroup_sizes = Vec::new();
        for (i, ep) in module.entry_points.iter().enumerate() {
            let (stage, workgroup_size) = match ep.stage {
                ShaderStage::Vertex => (Stages::Vertex, [0, 0, 0]),
                ShaderStage::Fragment => (Stages::Fragment, [0, 0, 0]),
                ShaderStage::Compute => {
                    if ep.workgroup_size.contains(&0) {
                        return Err(format!(
                            "{}: compute workgroup_size {:?} has a zero component; fix: supply positive x, y, z",
                            ep.name, ep.workgroup_size
                        ));
                    }
                    (Stages::Compute, ep.workgroup_size)
                }
                _ => continue,
            };
            let usage = info.get_entry_point(i);
            let filtered = filtered_texture_globals(&module, &ep.function);
            let mut bindings = Vec::new();
            for (h, var) in module.global_variables.iter() {
                let Some(br) = var.binding else { continue };
                if usage[h].is_empty() {
                    continue;
                }
                let (kind, min_binding_size) = binding_kind(
                    var.space,
                    &module.types[var.ty].inner,
                    layout[var.ty].size,
                    filtered.contains(&h),
                )
                .map_err(|reason| match reason {
                    Some(msg) => format!("{}: group {} binding {}: {msg}", ep.name, br.group, br.binding),
                    None => format!(
                        "{}: unsupported resource at group {} binding {}: {:?} {:?}; use a manifest binding kind",
                        ep.name, br.group, br.binding, var.space, module.types[var.ty].inner
                    ),
                })?;
                bindings.push(ShaderBindingReflection {
                    group: br.group,
                    binding: br.binding,
                    visibility: stage,
                    kind,
                    min_binding_size,
                });
            }
            bindings.sort_by_key(|b| (b.group, b.binding));
            let mut vertex_inputs = Vec::new();
            if stage == Stages::Vertex {
                for arg in &ep.function.arguments {
                    for_each_location(&module, &arg.binding, arg.ty, |v| {
                        vertex_inputs.push(VertexInput::new(v.location, v.kind));
                    })?;
                }
                vertex_inputs.sort_unstable();
                vertex_inputs.dedup();
            }
            entries.push(ShaderEntryReflection {
                name: ep.name.clone(),
                stage,
                bindings,
                vertex_inputs,
            });
            workgroup_sizes.push(workgroup_size);
        }
        let key = exact_gpu_manifest::shader_text_key(wgsl);
        Ok(Self {
            module,
            info,
            reflection: ShaderReflection { key, entries },
            workgroup_sizes,
        })
    }
}

fn resolve_image_global(
    func: &naga::Function,
    expr: naga::Handle<naga::Expression>,
    arg_globals: &[Option<naga::Handle<naga::GlobalVariable>>],
) -> Option<naga::Handle<naga::GlobalVariable>> {
    match func.expressions[expr] {
        naga::Expression::GlobalVariable(gv) => Some(gv),
        naga::Expression::FunctionArgument(idx) => arg_globals.get(idx as usize).copied().flatten(),
        naga::Expression::Load { pointer } => resolve_image_global(func, pointer, arg_globals),
        _ => None,
    }
}

type CallVisitKey = (
    naga::Handle<naga::Function>,
    Vec<Option<naga::Handle<naga::GlobalVariable>>>,
);

fn walk_block_for_calls(
    module: &Module,
    func: &naga::Function,
    block: &naga::Block,
    arg_globals: &[Option<naga::Handle<naga::GlobalVariable>>],
    visited: &mut BTreeSet<CallVisitKey>,
    filtered: &mut BTreeSet<naga::Handle<naga::GlobalVariable>>,
) {
    for stmt in block.iter() {
        match stmt {
            naga::Statement::Block(b) => {
                walk_block_for_calls(module, func, b, arg_globals, visited, filtered);
            }
            naga::Statement::If { accept, reject, .. } => {
                walk_block_for_calls(module, func, accept, arg_globals, visited, filtered);
                walk_block_for_calls(module, func, reject, arg_globals, visited, filtered);
            }
            naga::Statement::Switch { cases, .. } => {
                for case in cases {
                    walk_block_for_calls(module, func, &case.body, arg_globals, visited, filtered);
                }
            }
            naga::Statement::Loop {
                body, continuing, ..
            } => {
                walk_block_for_calls(module, func, body, arg_globals, visited, filtered);
                walk_block_for_calls(module, func, continuing, arg_globals, visited, filtered);
            }
            naga::Statement::Call {
                function,
                arguments,
                ..
            } => {
                let callee_args: Vec<_> = arguments
                    .iter()
                    .map(|&arg| resolve_image_global(func, arg, arg_globals))
                    .collect();
                if visited.insert((*function, callee_args.clone())) {
                    walk_function_for_sampling(
                        module,
                        &module.functions[*function],
                        &callee_args,
                        visited,
                        filtered,
                    );
                }
            }
            _ => {}
        }
    }
}

fn walk_function_for_sampling(
    module: &Module,
    func: &naga::Function,
    arg_globals: &[Option<naga::Handle<naga::GlobalVariable>>],
    visited: &mut BTreeSet<CallVisitKey>,
    filtered: &mut BTreeSet<naga::Handle<naga::GlobalVariable>>,
) {
    for (_, expr) in func.expressions.iter() {
        if let naga::Expression::ImageSample { image, .. } = expr
            && let Some(gv) = resolve_image_global(func, *image, arg_globals)
        {
            filtered.insert(gv);
        }
    }
    walk_block_for_calls(module, func, &func.body, arg_globals, visited, filtered);
}

fn filtered_texture_globals(
    module: &Module,
    entry: &naga::Function,
) -> BTreeSet<naga::Handle<naga::GlobalVariable>> {
    let mut filtered = BTreeSet::new();
    let mut visited = BTreeSet::new();
    walk_function_for_sampling(module, entry, &[], &mut visited, &mut filtered);
    filtered
}

pub(crate) fn binding_kind(
    space: AddressSpace,
    ty: &TypeInner,
    size: u32,
    filtered: bool,
) -> Result<(BindingKind, u64), Option<&'static str>> {
    use BindingKind::*;
    Ok(match (space, ty) {
        (AddressSpace::Uniform, _) => (Uniform, size.into()),
        (AddressSpace::Storage { access }, _) if access == StorageAccess::LOAD => {
            (StorageRead, size.into())
        }
        (AddressSpace::Storage { access }, _)
            if access == (StorageAccess::LOAD | StorageAccess::STORE) =>
        {
            (StorageReadWrite, size.into())
        }
        (
            AddressSpace::Handle,
            TypeInner::Image {
                dim: ImageDimension::D2,
                arrayed,
                class:
                    ImageClass::Sampled {
                        kind: ScalarKind::Float,
                        multi: false,
                    },
            },
        ) => (
            if *arrayed {
                TextureArray
            } else if filtered {
                Texture
            } else {
                TextureUnfilterable
            },
            0,
        ),
        (
            AddressSpace::Handle,
            TypeInner::Image {
                dim: ImageDimension::D2,
                arrayed: false,
                class:
                    ImageClass::Sampled {
                        kind: ScalarKind::Uint,
                        multi: false,
                    },
            },
        ) => (TextureUint, 0),
        (
            AddressSpace::Handle,
            TypeInner::Image {
                dim: ImageDimension::D2,
                arrayed: false,
                class: ImageClass::Depth { multi: false },
            },
        ) => (DepthTexture, 0),
        (
            AddressSpace::Handle,
            TypeInner::Image {
                dim: ImageDimension::D2,
                arrayed: false,
                class: ImageClass::Storage { format, access },
            },
        ) => {
            if access.contains(StorageAccess::LOAD) {
                return Err(Some(
                    "read-write storage texture is unsupported; use write-only storage texture",
                ));
            }
            if *access != StorageAccess::STORE {
                return Err(None);
            }
            let kind = match format {
                StorageFormat::Rgba16Float => StorageTextureWriteRgba16Float,
                StorageFormat::R32Float => StorageTextureWriteR32Float,
                StorageFormat::Rgba8Unorm => StorageTextureWriteRgba8Unorm,
                _ => return Err(None),
            };
            (kind, 0)
        }
        (AddressSpace::Handle, TypeInner::Sampler { comparison }) => (
            if *comparison {
                ComparisonSampler
            } else {
                Sampler
            },
            0,
        ),
        _ => return Err(None),
    })
}

pub fn reflect_wgsl(wgsl: &str) -> Result<(ShaderKey, ShaderReflection), String> {
    let reflection = Shader::parse(wgsl)?.reflection;
    Ok((reflection.key, reflection))
}

pub fn shader_key(wgsl: &str) -> Result<ShaderKey, String> {
    Ok(reflect_wgsl(wgsl)?.0)
}

fn for_each_location(
    module: &Module,
    binding: &Option<Binding>,
    ty: naga::Handle<naga::Type>,
    mut visit: impl FnMut(exact_gpu_manifest::vulkan::Varying),
) -> Result<(), String> {
    use exact_gpu_manifest::vulkan::{ScalarKind, Varying};
    let mut varying = |binding: &Option<Binding>, ty: naga::Handle<naga::Type>| {
        let Some(Binding::Location { location, .. }) = binding else {
            return Ok(());
        };
        let (scalar, components) = match module.types[ty].inner {
            TypeInner::Scalar(s) => (s, 1),
            TypeInner::Vector { scalar, size } => (scalar, size as u32),
            _ => {
                return Err(format!(
                    "unsupported stage interface type at location {location}"
                ));
            }
        };
        let kind = match scalar.kind {
            naga::ScalarKind::Float => ScalarKind::Float,
            naga::ScalarKind::Sint => ScalarKind::Sint,
            naga::ScalarKind::Uint => ScalarKind::Uint,
            _ => {
                return Err(format!(
                    "unsupported stage interface kind at location {location}"
                ));
            }
        };
        visit(Varying {
            location: *location,
            kind,
            components,
        });
        Ok(())
    };
    if let TypeInner::Struct { members, .. } = &module.types[ty].inner {
        for m in members {
            varying(&m.binding, m.ty)?;
        }
        Ok(())
    } else {
        varying(binding, ty)
    }
}

/// Each entry point's user-defined inputs and outputs between stages.
#[cfg(any(feature = "vulkan", target_os = "windows"))]
pub(crate) fn interfaces(
    module: &naga::Module,
) -> Result<Vec<exact_gpu_manifest::vulkan::StageInterface>, String> {
    use exact_gpu_manifest::vulkan::StageInterface;
    let mut all = Vec::new();
    for ep in &module.entry_points {
        let mut interface = StageInterface::default();
        if ep.stage == ShaderStage::Fragment {
            for arg in &ep.function.arguments {
                for_each_location(module, &arg.binding, arg.ty, |v| interface.inputs.push(v))?;
            }
        }
        if let Some(result) = &ep.function.result {
            for_each_location(module, &result.binding, result.ty, |v| {
                interface.outputs.push(v)
            })?;
        }
        interface.inputs.sort();
        interface.outputs.sort();
        all.push(interface);
    }
    Ok(all)
}

/// Validates a complete WGSL shader module at build time (`P18`).
pub fn validate_wgsl(name: &str, source: &str) -> Result<(), String> {
    let module = naga::front::wgsl::parse_str(source).map_err(|error| {
        format!(
            "shader `{name}`, WGSL diagnostic: {}",
            error.emit_to_string(source)
        )
    })?;
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .map_err(|error| format!("shader `{name}` has an invalid module: {error}"))?;
    Ok(())
}

/// Validates a post-effect fragment snippet signature and WGSL body at build time (`P18`).
pub fn validate_effect_snippet(name: &str, source: &str) -> Result<(), String> {
    let check = format!(
        "{source}\nfn exact_check_signature() {{ let exact_value: vec4f = effect(vec4f(0.0), vec4f(0.0), vec2f(0.0), vec2f(0.0), array<vec4f, 8>()); }}"
    );
    let module = naga::front::wgsl::parse_str(&check).map_err(|error| {
        format!(
            "effect `{name}`, WGSL diagnostic: {}",
            error.emit_to_string(&check)
        )
    })?;
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .map_err(|error| format!("effect `{name}` has an invalid signature or module: {error}"))?;
    Ok(())
}

#[cfg(test)]
mod validate_tests {
    use super::*;

    #[test]
    fn valid_effect_snippet_and_shader_pass() {
        let snippet = "fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f { return colour; }";
        validate_effect_snippet("identity", snippet).unwrap();
        validate_wgsl(
            "trivial",
            "@vertex fn v() -> @builtin(position) vec4f { return vec4f(0.0); }",
        )
        .unwrap();
    }

    #[test]
    fn seeded_broken_wgsl_and_wrong_signature_are_refused() {
        let broken = validate_effect_snippet("broken-lines", "fn effect( -> vec4f {").unwrap_err();
        assert!(
            broken.contains("broken-lines") && broken.contains("wgsl:1:"),
            "{broken}"
        );
        let wrong_sig = validate_effect_snippet(
            "wrong-signature",
            "fn effect() -> vec4f { return vec4f(1.0); }",
        )
        .unwrap_err();
        assert!(
            wrong_sig.contains("wrong-signature") && wrong_sig.contains("signature"),
            "{wrong_sig}"
        );
        let bad_shader =
            validate_wgsl("bad-shader", "@vertex fn v() -> vec4f { return missing; }").unwrap_err();
        assert!(bad_shader.contains("bad-shader"), "{bad_shader}");
    }
}
