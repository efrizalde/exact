//! One sealed shader per module key; layouts and stage words are part of its seal.
use super::*;
use crate::vulkan::{BakedVulkanShader, StageInterface, VULKAN_SHADER_ABI, Varying};

const VK_MAGIC: [u8; 8] = *b"EXVKMNF1";
fields!(Varying {
    location,
    kind,
    components
});
fields!(StageInterface { inputs, outputs });
fields!(BakedVulkanShader {
    manifest_sha256,
    reflection,
    vertex_layouts,
    interfaces,
    modules
});

fn ordered(entries: &[BakedVulkanShader]) -> Result<(), String> {
    if entries
        .windows(2)
        .any(|p| p[0].reflection.key >= p[1].reflection.key)
    {
        return Err("duplicate or reordered Vulkan shader key; fix: rebuild the bundle".into());
    }
    for e in entries {
        let mut identities = std::collections::BTreeSet::new();
        if e.reflection.entries.is_empty()
            || e.reflection
                .entries
                .iter()
                .any(|entry| !identities.insert((entry.stage as u8, &entry.name)))
        {
            return Err(
                "duplicate or empty Vulkan shader entry identity; fix: rebuild the bundle".into(),
            );
        }
        e.verify()?;
    }
    Ok(())
}

pub fn encode_vulkan_manifest(entries: &[BakedVulkanShader]) -> Result<Vec<u8>, String> {
    ordered(entries)?;
    let mut w = Writer::default();
    VK_MAGIC.put(&mut w);
    w.blob(VULKAN_SHADER_ABI.as_bytes());
    w.elements(entries);
    Ok(w.bytes)
}

/// Verifies framing, order and seals. An executable bundle still needs trusted bake provenance.
pub fn decode_vulkan_manifest(bytes: &[u8]) -> Result<Vec<BakedVulkanShader>, String> {
    fn read(r: &mut Reader<'_>) -> Read<Vec<BakedVulkanShader>> {
        if <[u8; 8]>::get(r)? != VK_MAGIC {
            return Err("invalid Vulkan manifest magic");
        }
        if r.blob()? != VULKAN_SHADER_ABI.as_bytes() {
            return Err("unsupported Vulkan shader ABI; fix: rebake the shader bundle");
        }
        let entries = r.list()?;
        if !r.0.is_empty() {
            return Err("extended Vulkan manifest file");
        }
        Ok(entries)
    }
    let entries =
        read(&mut Reader(bytes)).map_err(|e| e.replace("Metal manifest", "Vulkan manifest"))?;
    ordered(&entries)?;
    Ok(entries)
}
