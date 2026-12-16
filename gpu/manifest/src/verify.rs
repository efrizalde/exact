use super::*;
use std::collections::BTreeSet;

impl MetalStageSlots {
    /// Pack stage-local effective bound lengths for Naga's _mslBufferSizes.
    pub fn pack_sizes_buffer(&self, mut bound_bytes: impl FnMut(u8) -> u64) -> Vec<u32> {
        self.sizes_buffer_fields
            .iter()
            .map(|field| {
                field.map_or(0, |slot| {
                    u32::try_from(bound_bytes(slot)).unwrap_or(u32::MAX)
                })
            })
            .collect()
    }

    fn verify(&self, limits: [u8; 3]) -> Result<(), String> {
        let mut buffers = BTreeSet::new();
        let mut textures = BTreeSet::new();
        let mut samplers = BTreeSet::new();
        let insert = |slots: &mut BTreeSet<u8>, slot, limit, kind| {
            if slot >= limit || !slots.insert(slot) {
                Err(format!(
                    "{}: overlapping or out-of-range {kind} slot {slot} (limit {limit})",
                    self.entry_wgsl
                ))
            } else {
                Ok(())
            }
        };
        for binding in &self.bindings {
            if binding.stage != self.stage || binding.binding_array_size.is_some() {
                return Err("invalid binding stage or unsupported binding array".into());
            }
            if let Some(s) = binding.buffer {
                insert(&mut buffers, s, limits[0], "buffer")?;
            }
            if let Some(s) = binding.texture {
                insert(&mut textures, s, limits[1], "texture")?;
            }
            if let Some(s) = binding.sampler {
                insert(&mut samplers, s, limits[2], "sampler")?;
            }
        }
        for &s in &self.vertex_buffer_slots {
            insert(&mut buffers, s, limits[0], "vertex buffer")?;
        }
        if self
            .sizes_buffer_fields
            .iter()
            .flatten()
            .any(|s| !buffers.contains(s))
        {
            return Err("size field names an unbound buffer".into());
        }
        if let Some(s) = self.sizes_buffer_slot {
            insert(&mut buffers, s, limits[0], "sizes buffer")?;
        }
        if self.needs_sizes_buffer != self.sizes_buffer_slot.is_some()
            || self.needs_sizes_buffer == self.sizes_buffer_fields.is_empty()
            || self
                .sizes_buffer_slot
                .is_some_and(|s| s != SIZES_BUFFER_SLOT)
            || self.has_vertex_pulling == self.vertex_buffer_slots.is_empty()
            || (self.has_vertex_pulling
                && (self.stage != Stages::Vertex || !self.needs_sizes_buffer))
        {
            return Err("inconsistent Metal vertex or sizes buffer map".into());
        }
        let maxima = [buffers, textures, samplers].map(|slots| slots.last().copied().unwrap_or(0));
        if maxima
            != [
                self.max_buffer_slot,
                self.max_texture_slot,
                self.max_sampler_slot,
            ]
        {
            return Err("recorded Metal slot maxima disagree with bindings".into());
        }
        if self.stage == Stages::Compute {
            if self.workgroup_size.contains(&0) {
                return Err("compute Metal stage requires non-zero workgroup_size".into());
            }
        } else if self.workgroup_size != [0, 0, 0] {
            return Err("non-compute Metal stage must have zero workgroup_size".into());
        }
        Ok(())
    }
}

impl BakedMetalVariant {
    pub fn verify(
        &self,
        expected_target: MetalTarget,
        max_buffers: u8,
        max_textures: u8,
        max_samplers: u8,
    ) -> Result<(), String> {
        if self.abi.manifest_version != MANIFEST_VERSION {
            return Err("unsupported Metal manifest version".into());
        }
        if self.abi.target != expected_target {
            return Err("Metal library target mismatch".into());
        }
        if self.key != self.reflection.key {
            return Err("stale Metal reflection key".into());
        }
        if !self.abi.preserve_invariance
            || self.abi.bounds_check_policy != "restrict"
            || self.abi.compiler_version.is_empty()
        {
            return Err("incomplete or unsupported Metal compiler options".into());
        }
        // Each (name, stage) once across the whole reflection, before any entry is matched:
        // preflight and the stage maps must find the same entry.
        if self.reflection.entries.is_empty() {
            return Err("empty Metal shader reflection".into());
        }
        let mut identities = BTreeSet::new();
        for entry in &self.reflection.entries {
            if entry.stage == Stages::VertexFragment {
                return Err("combined Metal shader entry stage".into());
            }
            if !identities.insert((entry.stage as u8, &entry.name)) {
                return Err("duplicate Metal shader entry".into());
            }
        }
        if vertex_layouts_digest(&self.vertex_layouts) != self.vertex_layouts_hash {
            return Err("Metal vertex layouts disagree with their digest".into());
        }
        check_vertex_layout(&self.reflection.entries, &self.vertex_layouts)?;
        // The stage maps are exactly the entries the layouts serve, in the reflection's order.
        let served = self
            .reflection
            .entries
            .iter()
            .filter(|e| crate::serves(e, &self.vertex_layouts))
            .collect::<Vec<_>>();
        if served.len() != self.stages.len()
            || served
                .iter()
                .zip(&self.stages)
                .any(|(e, s)| s.entry_wgsl != e.name || s.stage != e.stage)
        {
            return Err(format!(
                "Metal entry map holds {:?} where its vertex layouts serve {:?}",
                self.stages
                    .iter()
                    .map(|s| &s.entry_wgsl)
                    .collect::<Vec<_>>(),
                served.iter().map(|e| &e.name).collect::<Vec<_>>(),
            ));
        }
        if self.libraries.len() != self.stages.len() {
            return Err("a Metal stage without its library".into());
        }
        let mut functions = BTreeSet::new();
        for (stage, entry) in self.stages.iter().zip(served) {
            if stage.entry_msl.is_empty() {
                return Err("Metal entry disagrees with reflection".into());
            }
            if !functions.insert(&stage.entry_msl) {
                return Err("duplicate Metal function name".into());
            }
            stage.verify([max_buffers, max_textures, max_samplers])?;
            if stage.bindings.len() != entry.bindings.len() {
                return Err("incomplete Metal binding map".into());
            }
            for (slot, binding) in stage.bindings.iter().zip(&entry.bindings) {
                use exact_gpu_device::BindingKind::*;
                let namespaces = match binding.kind {
                    Uniform | StorageRead | StorageReadWrite => [true, false, false],
                    Texture
                    | TextureArray
                    | DepthTexture
                    | TextureUnfilterable
                    | TextureUint
                    | StorageTextureWriteRgba16Float
                    | StorageTextureWriteR32Float
                    | StorageTextureWriteRgba8Unorm => [false, true, false],
                    Sampler | ComparisonSampler => [false, false, true],
                };
                if (slot.group, slot.binding) != (binding.group, binding.binding)
                    || namespaces
                        != [
                            slot.buffer.is_some(),
                            slot.texture.is_some(),
                            slot.sampler.is_some(),
                        ]
                {
                    return Err("Metal binding slot disagrees with reflection".into());
                }
            }
        }
        if self.manifest_sha256 != self.digest() {
            return Err("Metal manifest SHA-256 mismatch".into());
        }
        // Each library lists its stage's function and no other, read without loading it.
        for (stage, library) in self.stages.iter().zip(&self.libraries) {
            let listed = crate::library::functions(library)?;
            if listed != [(stage.entry_msl.as_str(), Some(stage.stage))] {
                return Err(format!(
                    "the library of Metal entry `{}` lists {listed:?}, not its {:?} function `{}` alone",
                    stage.entry_wgsl, stage.stage, stage.entry_msl
                ));
            }
        }
        Ok(())
    }
}
