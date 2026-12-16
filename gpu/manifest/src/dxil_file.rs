//! One sealed DXIL record per module key, framed as the Vulkan file is.
use super::*;
use crate::dxil::{BakedDxilShader, DXIL_SHADER_ABI};

const DXIL_MAGIC: [u8; 8] = *b"EXDXMNF1";
fields!(BakedDxilShader {
    manifest_sha256,
    reflection,
    vertex_layouts,
    interfaces,
    containers
});

fn ordered(entries: &[BakedDxilShader]) -> Result<(), String> {
    if entries
        .windows(2)
        .any(|p| p[0].reflection.key >= p[1].reflection.key)
    {
        return Err("duplicate or reordered DXIL shader key; fix: rebuild the bundle".into());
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
                "duplicate or empty DXIL shader entry identity; fix: rebuild the bundle".into(),
            );
        }
        e.verify()?;
    }
    Ok(())
}

pub fn encode_dxil_manifest(entries: &[BakedDxilShader]) -> Result<Vec<u8>, String> {
    ordered(entries)?;
    let mut w = Writer::default();
    DXIL_MAGIC.put(&mut w);
    w.blob(DXIL_SHADER_ABI.as_bytes());
    w.elements(entries);
    Ok(w.bytes)
}

/// Verifies framing, order, seals and each container's signature digest.
pub fn decode_dxil_manifest(bytes: &[u8]) -> Result<Vec<BakedDxilShader>, String> {
    fn read(r: &mut Reader<'_>) -> Read<Vec<BakedDxilShader>> {
        if <[u8; 8]>::get(r)? != DXIL_MAGIC {
            return Err("invalid DXIL manifest magic");
        }
        if r.blob()? != DXIL_SHADER_ABI.as_bytes() {
            return Err("unsupported DXIL shader ABI; fix: rebake the shader bundle");
        }
        let entries = r.list()?;
        if !r.0.is_empty() {
            return Err("extended DXIL manifest file");
        }
        Ok(entries)
    }
    let entries =
        read(&mut Reader(bytes)).map_err(|e| e.replace("Metal manifest", "DXIL manifest"))?;
    ordered(&entries)?;
    Ok(entries)
}
