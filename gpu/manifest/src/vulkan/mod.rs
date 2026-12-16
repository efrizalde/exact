use crate::sha256;
pub use exact_gpu_device::ScalarKind;
use exact_gpu_device::{ShaderEntryReflection, ShaderReflection, Stages, VertexLayout};

/// Descriptor set and binding numbers are the reflected WGSL group and binding.
pub const VULKAN_SHADER_ABI: &str = "vulkan-1.1/spirv-1.3/one-entry-point-modules/naga-30.0.2/spirv-tools-2025.1/restrict/negative-viewport/wgsl-invariance/typed-vertex-inputs";

const MAGIC: u32 = 0x0723_0203;
const VERSION: u32 = 0x0001_0300;
/// SPIR-V capability IDs that require `Capabilities::SHADER_F16` (`Float16`,
/// `StorageBuffer16BitAccess`, `UniformAndStorageBuffer16BitAccess`).
pub const F16_CAPABILITIES: [u32; 3] = [9, 4433, 4434];
/// The capabilities the bake lets the translator declare.
const CAPABILITIES: [u32; 8] = [1, 9, 43, 44, 50, 51, 4433, 4434];

/// Returns `true` when `words` declares any F16 or 16-bit storage SPIR-V capability.
pub fn spirv_uses_f16(words: &[u32]) -> bool {
    let mut i = 5;
    while i < words.len() {
        let count = (words[i] >> 16) as usize;
        let opcode = words[i] & 0xffff;
        if count == 0 || count > words.len() - i {
            break;
        }
        if opcode == 17
            && words
                .get(i + 1)
                .is_some_and(|cap| F16_CAPABILITIES.contains(cap))
        {
            return true;
        }
        i += count;
    }
    false
}

/// Extracts `OpExecutionMode LocalSize` `[x, y, z]` for the `GLCompute` entry point in a
/// validated SPIR-V module, refusing modules without a non-zero local size.
pub fn spirv_compute_local_size(words: &[u32]) -> Result<[u32; 3], String> {
    if words.len() < 5 || words[..2] != [MAGIC, VERSION] {
        return Err("malformed SPIR-V header; fix: run the Vulkan bake".into());
    }
    let mut compute_id = None;
    let mut local_size = None;
    let mut i = 5;
    while i < words.len() {
        let count = (words[i] >> 16) as usize;
        let opcode = words[i] & 0xffff;
        if count == 0 || count > words.len() - i {
            return Err("malformed SPIR-V instruction word count; fix: run the Vulkan bake".into());
        }
        let operands = &words[i + 1..i + count];
        match opcode {
            15 if operands.len() >= 3 && operands[0] == 5 => {
                compute_id = Some(operands[1]);
            }
            16 if operands.len() == 5 && operands[1] == 17 => {
                local_size = Some((operands[0], [operands[2], operands[3], operands[4]]));
            }
            _ => {}
        }
        i += count;
    }
    let entry_id = compute_id.ok_or_else(|| {
        "SPIR-V compute module missing GLCompute entry point; fix: bake a compute entry".to_string()
    })?;
    match local_size {
        Some((id, size)) if id == entry_id && !size.contains(&0) => Ok(size),
        _ => Err(
            "SPIR-V compute module missing non-zero OpExecutionMode LocalSize; fix: rebake compute shader"
                .into(),
        ),
    }
}

/// Checks the shape of a SPIR-V module before any driver sees it: the header, that every
/// instruction's word count is positive and within the module, that it declares only the
/// bake's capabilities and extended instruction set, and that its one entry point is the
/// reflected entry, with its stage. The pinned validator's other rules are established by the
/// bake.
fn instructions(words: &[u32], entry: &ShaderEntryReflection) -> Result<(), String> {
    let malformed = |what: &str| {
        Err(format!(
            "malformed SPIR-V: {what}; fix: run the Vulkan bake"
        ))
    };
    if words.len() < 5 || words[..2] != [MAGIC, VERSION] || words[3] == 0 || words[4] != 0 {
        return malformed("header");
    }
    let mut entries = Vec::new();
    let mut i = 5;
    while i < words.len() {
        let count = (words[i] >> 16) as usize;
        let opcode = words[i] & 0xffff;
        if count == 0 || count > words.len() - i {
            return malformed("instruction word count");
        }
        let operands = &words[i + 1..i + count];
        let text = |words: &[u32]| {
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let end = bytes.iter().position(|&b| b == 0)?;
            String::from_utf8(bytes[..end].to_vec()).ok()
        };
        match opcode {
            17 if !operands.first().is_some_and(|c| CAPABILITIES.contains(c)) => {
                return malformed("capability");
            }
            11 if operands.len() < 2 || text(&operands[1..]).as_deref() != Some("GLSL.std.450") => {
                return malformed("extended instruction set");
            }
            15 if operands.len() < 3 || ![0, 4, 5].contains(&operands[0]) => {
                return malformed("entry point");
            }
            15 => entries.push((operands[0], text(&operands[2..]))),
            _ => {}
        }
        i += count;
    }
    // Execution models: vertex 0, fragment 4, compute 5.
    let model = match entry.stage {
        Stages::Vertex => 0,
        Stages::Fragment => 4,
        Stages::Compute => 5,
        Stages::VertexFragment => return malformed("combined entry stage"),
    };
    if entries.len() > 1 {
        return malformed("more than one entry point in a module");
    }
    if entries != [(model, Some(entry.name.clone()))] {
        return malformed("the entry point the reflection names is missing");
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BakedVulkanShader {
    pub reflection: ShaderReflection,
    pub vertex_layouts: Vec<[u8; 32]>,
    pub manifest_sha256: [u8; 32],
    /// One SPIR-V module for each reflected entry, in the reflection's order, declaring only
    /// that entry point and the globals it uses, as the reference executor's translator gives
    /// a driver. Qualcomm's Adreno 620 driver build 4783c89 (Vulkan 1.1.128) fails on modules
    /// with several entry points: its compiler recurses until the stack is gone on a vertex
    /// and a fragment entry point named `vs` and `fs` (or `v` and `f`) in one module, and it
    /// fails to link a module that declares a built-in variable more than once, as each
    /// vertex entry point declares its own.
    pub modules: Vec<Vec<u32>>,
    /// Each entry's user-defined inputs and outputs between stages, in the reflection's order:
    /// a vertex entry's outputs and a fragment entry's inputs and outputs. Vertex inputs are
    /// the reflection's.
    pub interfaces: Vec<StageInterface>,
}

/// One user-defined input or output: its location, scalar kind and component count.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Varying {
    pub location: u32,
    pub kind: ScalarKind,
    pub components: u32,
}

/// The stage's inputs and outputs, each ordered by location.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageInterface {
    pub inputs: Vec<Varying>,
    pub outputs: Vec<Varying>,
}

impl StageInterface {
    /// Refuses a vertex entry (`self`) and fragment entry whose interface does not match
    /// (`feeds`), or exceeds a device's `[maxVertexOutputComponents,
    /// maxFragmentInputComponents, maxFragmentOutputAttachments]`, or writes a float target
    /// with an integer output, before any driver sees the pair.
    pub fn pair(
        &self,
        fragment: Option<&Self>,
        limits: [u32; 3],
        targets: usize,
    ) -> Result<(), String> {
        let components = |list: &[Varying]| list.last().map_or(0, |v| (v.location + 1) * 4);
        let fragment = fragment.map_or(Ok(None), |f| self.feeds(f).map(|()| Some(f)))?;
        let outputs = fragment.map_or(&[][..], |f| &f.outputs);
        if components(&self.outputs) > limits[0]
            || fragment.is_some_and(|f| components(&f.inputs) > limits[1])
            || outputs.iter().any(|o| {
                o.location >= limits[2]
                    || ((o.location as usize) < targets && o.kind != ScalarKind::Float)
            })
        {
            return Err("Vulkan stage interface exceeds the device's limits or a target's type; fix: use fewer locations or float outputs".into());
        }
        Ok(())
    }

    /// Refuses a fragment entry that reads a location the vertex entry does not write, with
    /// another kind or more components.
    pub fn feeds(&self, fragment: &Self) -> Result<(), String> {
        for input in &fragment.inputs {
            let written = self.outputs.iter().find(|o| o.location == input.location);
            if !written.is_some_and(|o| o.kind == input.kind && o.components >= input.components) {
                return Err(format!(
                    "Vulkan stage interface mismatch at location {}; fix: write every fragment input from the vertex entry with its type",
                    input.location
                ));
            }
        }
        Ok(())
    }
}

impl BakedVulkanShader {
    /// Resolve the named stage for render preflight. A module can admit two layouts
    /// that serve different vertex entries.
    pub fn render_entry(
        &self,
        stage: Stages,
        name: &[u8],
        layouts: &[VertexLayout],
    ) -> Result<(&ShaderEntryReflection, &StageInterface), String> {
        if stage == Stages::Vertex
            && self
                .vertex_layouts
                .binary_search(&crate::vertex_layouts_digest(layouts))
                .is_err()
        {
            return Err(
                "missing Vulkan vertex layout; fix: bake this shader with its vertex layout".into(),
            );
        }
        let (entry, interface) = self
            .reflection
            .entries
            .iter()
            .zip(&self.interfaces)
            .find(|(e, _)| {
                matches!(e.stage, Stages::Vertex | Stages::Fragment)
                    && e.stage == stage
                    && e.name.as_bytes() == name
            })
            .ok_or("Vulkan shader entry mismatch; fix: name a baked entry of the correct stage")?;
        if !crate::serves(entry, layouts) {
            return Err(format!(
                "Vulkan vertex entry `{}` has incompatible attributes; fix: supply each location once with its reflected numeric kind",
                entry.name
            ));
        }
        Ok((entry, interface))
    }

    /// Returns `true` when any SPIR-V module in this artifact declares an F16/16-bit capability.
    pub fn requires_shader_f16(&self) -> bool {
        self.modules.iter().any(|words| spirv_uses_f16(words))
    }

    pub fn digest(&self) -> [u8; 32] {
        crate::file::shader_digest(
            b"exact-vulkan-shader-v4\0",
            VULKAN_SHADER_ABI,
            &self.reflection,
            self.modules.iter().map(|module| {
                let words: Vec<u8> = module.iter().flat_map(|w| w.to_le_bytes()).collect();
                sha256(&words)
            }),
            &self.vertex_layouts,
            &self.interfaces,
        )
    }

    pub fn verify(&self) -> Result<(), String> {
        let ordered = |list: &[Varying]| {
            list.windows(2).all(|w| w[0].location < w[1].location)
                && list.iter().all(|v| (1..=4).contains(&v.components))
        };
        if self.interfaces.len() != self.reflection.entries.len()
            || self
                .interfaces
                .iter()
                .zip(&self.reflection.entries)
                .any(|(i, e)| {
                    !ordered(&i.inputs)
                        || !ordered(&i.outputs)
                        || (e.stage == Stages::Vertex && !i.inputs.is_empty())
                        || (e.stage == Stages::Compute
                            && (!i.inputs.is_empty() || !i.outputs.is_empty()))
                })
        {
            return Err("invalid Vulkan stage interface; fix: rebake".into());
        }
        if self.modules.len() != self.reflection.entries.len() {
            return Err(
                "malformed SPIR-V: one module per reflected entry; fix: run the Vulkan bake".into(),
            );
        }
        for (words, entry) in self.modules.iter().zip(&self.reflection.entries) {
            instructions(words, entry)?;
        }
        let compute_only = !self.reflection.entries.is_empty()
            && self
                .reflection
                .entries
                .iter()
                .all(|e| e.stage == Stages::Compute);
        if (!compute_only && self.vertex_layouts.is_empty())
            || !self.vertex_layouts.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err("unordered or empty Vulkan vertex layouts; fix: rebake".into());
        }
        for entry in &self.reflection.entries {
            let slot = |b: &exact_gpu_device::ShaderBindingReflection| (b.group, b.binding);
            if entry.name.is_empty()
                || entry.name.as_bytes().contains(&0)
                || entry.stage == Stages::VertexFragment
                || entry.bindings.iter().any(|b| b.visibility != entry.stage)
                || !entry.bindings.windows(2).all(|w| slot(&w[0]) < slot(&w[1]))
            {
                return Err("invalid Vulkan stage map; fix: rebake".into());
            }
        }
        if self.manifest_sha256 != self.digest() {
            return Err("Vulkan manifest SHA-256 mismatch; fix: load the matching bake".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
