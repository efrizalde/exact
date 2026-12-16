//! The Direct3D 12 shader record (LLP 1187 D3): one signed DXIL container per reflected entry.
use crate::{sha256, vulkan::StageInterface};
use exact_gpu_device::{ShaderEntryReflection, ShaderReflection, Stages};

/// Every register is fixed by the shader's reflection alone, so a pipeline layout that matches
/// the reflection reaches the same registers: WGSL group `g` is register space `g`, a uniform
/// at binding `b` is `b<b>`, a texture or read-only storage buffer `t<b>` and a sampler `s<b>`.
/// The first vertex and first instance a draw adds to `vertex_index` and `instance_index` are
/// three root constants at `b0` in [`SPECIAL_CONSTANTS_SPACE`]. The translator's per-group
/// sampler index buffers are rewritten to direct sampler registers before compiling.
pub const DXIL_SHADER_ABI: &str = "d3d12/shader-model-6.0/one-entry-point-containers/naga-30.0.2/hlsl-2018/dxc-1.8.2502.11/signed/space-group-register-binding/direct-samplers/special-constants-b0-space255/restrict-indexing/typed-vertex-inputs";

/// The register space of the root constants that carry a draw's first vertex and instance.
pub const SPECIAL_CONSTANTS_SPACE: u32 = 255;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BakedDxilShader {
    pub reflection: ShaderReflection,
    pub vertex_layouts: Vec<[u8; 32]>,
    pub manifest_sha256: [u8; 32],
    /// One DXIL container for each reflected entry, in the reflection's order. The compiler
    /// takes one entry point a compilation, and each container is signed by the validator the
    /// retail runtime requires: its digest is the container checksum of its bytes.
    pub containers: Vec<Vec<u8>>,
    /// Each entry's user-defined inputs and outputs between stages, as for Vulkan.
    pub interfaces: Vec<StageInterface>,
}

/// The container checksum the DXIL validator writes at bytes 4 to 20 when it signs a
/// container: MD5's compression function over the bytes after the digest, with the bit length
/// placed at the start of the last block and `(bits >> 2) | 1` at its end. The runtime
/// compares it with the stored digest before it accepts the bytecode.
pub fn container_checksum(container: &[u8]) -> [u8; 16] {
    let data = &container[20.min(container.len())..];
    let mut state = MD5_INIT;
    let mut blocks = data.chunks_exact(64);
    for block in &mut blocks {
        md5_compress(&mut state, block.try_into().expect("64-byte block"));
    }
    let tail = blocks.remainder();
    let bits = (data.len() as u32).wrapping_mul(8);
    let mut last = [0u8; 64];
    if tail.len() >= 56 {
        last[..tail.len()].copy_from_slice(tail);
        last[tail.len()] = 0x80;
        md5_compress(&mut state, &last);
        last = [0; 64];
    } else {
        last[4..4 + tail.len()].copy_from_slice(tail);
        last[4 + tail.len()] = 0x80;
    }
    last[..4].copy_from_slice(&bits.to_le_bytes());
    last[60..].copy_from_slice(&((bits >> 2) | 1).to_le_bytes());
    md5_compress(&mut state, &last);
    let mut digest = [0; 16];
    for (word, out) in state.iter().zip(digest.chunks_exact_mut(4)) {
        out.copy_from_slice(&word.to_le_bytes());
    }
    digest
}

const MD5_INIT: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];

/// RFC 1321's compression function.
fn md5_compress(state: &mut [u32; 4], block: &[u8; 64]) {
    const S: [u32; 16] = [7, 12, 17, 22, 5, 9, 14, 20, 4, 11, 16, 23, 6, 10, 15, 21];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let m: Vec<u32> = block
        .chunks_exact(4)
        .map(|w| u32::from_le_bytes(w.try_into().expect("four-byte word")))
        .collect();
    let [mut a, mut b, mut c, mut d] = *state;
    for i in 0..64 {
        let (f, g) = match i / 16 {
            0 => ((b & c) | (!b & d), i),
            1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
            2 => (b ^ c ^ d, (3 * i + 5) % 16),
            _ => (c ^ (b | !d), (7 * i) % 16),
        };
        let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
        a = d;
        d = c;
        c = b;
        b = b.wrapping_add(f.rotate_left(S[(i / 16) * 4 + i % 4]));
    }
    for (s, v) in state.iter_mut().zip([a, b, c, d]) {
        *s = s.wrapping_add(v);
    }
}

#[cfg(test)]
pub(crate) fn md5(data: &[u8]) -> [u8; 16] {
    let mut state = MD5_INIT;
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&((data.len() as u64) * 8).to_le_bytes());
    for block in padded.chunks_exact(64) {
        md5_compress(&mut state, block.try_into().unwrap());
    }
    let mut digest = [0; 16];
    for (word, out) in state.iter().zip(digest.chunks_exact_mut(4)) {
        out.copy_from_slice(&word.to_le_bytes());
    }
    digest
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Checks a container before any driver sees it: its header, that every part lies inside it,
/// that it holds a DXIL program for shader model 6.0 of the entry's stage, and that it is
/// signed, its digest being the checksum of its bytes.
pub fn check_container(bytes: &[u8], entry: &ShaderEntryReflection) -> Result<(), String> {
    let malformed = |what: &str| {
        Err(format!(
            "malformed DXIL container: {what}; fix: run the DXIL bake"
        ))
    };
    if bytes.len() < 32 || &bytes[..4] != b"DXBC" || word(bytes, 20) != Some(1) {
        return malformed("header");
    }
    if word(bytes, 24) != Some(bytes.len() as u32) {
        return malformed("size");
    }
    let parts = word(bytes, 28).unwrap_or(0) as usize;
    if parts == 0 || parts > (bytes.len() - 32) / 4 {
        return malformed("part count");
    }
    let mut program = None;
    for i in 0..parts {
        let at = word(bytes, 32 + 4 * i).unwrap_or(u32::MAX) as usize;
        let (Some(name), Some(size)) = (bytes.get(at..at + 4), word(bytes, at + 4)) else {
            return malformed("part offset");
        };
        let body = at + 8;
        if body
            .checked_add(size as usize)
            .is_none_or(|end| end > bytes.len())
        {
            return malformed("part size");
        }
        if name == b"DXIL" {
            program = word(bytes, body);
        }
    }
    // The program version: shader kind in the high half (pixel 0, vertex 1), model 6.0 below.
    // Direct3D 12 compute stays deferred (rules/DEFERRED.md).
    let kind = match entry.stage {
        Stages::Vertex => 1,
        Stages::Fragment => 0,
        Stages::Compute | Stages::VertexFragment => {
            return malformed("unsupported or deferred DXIL stage");
        }
    };
    if program != Some((kind << 16) | 0x60) {
        return malformed("program kind or shader model");
    }
    if bytes[4..20] == [0; 16] {
        return Err(
            "unsigned DXIL container; fix: bake with the DXIL validator beside the compiler".into(),
        );
    }
    if bytes[4..20] != container_checksum(bytes) {
        return malformed("digest");
    }
    Ok(())
}

impl BakedDxilShader {
    pub fn digest(&self) -> [u8; 32] {
        crate::file::shader_digest(
            b"exact-dxil-shader-v2\0",
            DXIL_SHADER_ABI,
            &self.reflection,
            self.containers.iter().map(|container| sha256(container)),
            &self.vertex_layouts,
            &self.interfaces,
        )
    }

    pub fn verify(&self) -> Result<(), String> {
        if self.interfaces.len() != self.reflection.entries.len()
            || self.containers.len() != self.reflection.entries.len()
        {
            return Err("DXIL record shape: one container and interface per reflected entry; fix: run the DXIL bake".into());
        }
        if self.vertex_layouts.is_empty()
            || !self.vertex_layouts.windows(2).all(|pair| pair[0] < pair[1])
        {
            return Err("unordered or empty DXIL vertex layouts; fix: rebake".into());
        }
        for (container, entry) in self.containers.iter().zip(&self.reflection.entries) {
            let slot = |b: &exact_gpu_device::ShaderBindingReflection| (b.group, b.binding);
            if entry.name.is_empty()
                || matches!(entry.stage, Stages::VertexFragment | Stages::Compute)
                || entry
                    .bindings
                    .iter()
                    .any(|b| b.visibility != entry.stage || b.group >= SPECIAL_CONSTANTS_SPACE)
                || !entry.bindings.windows(2).all(|w| slot(&w[0]) < slot(&w[1]))
            {
                return Err("invalid DXIL stage map; fix: rebake".into());
            }
            check_container(container, entry)?;
        }
        if self.manifest_sha256 != self.digest() {
            return Err("DXIL manifest SHA-256 mismatch; fix: load the matching bake".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_compression_matches_rfc_1321() {
        let hex = |d: [u8; 16]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(md5(b"")), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(hex(md5(b"abc")), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            hex(md5(b"abcdefghijklmnopqrstuvwxyz")),
            "c3fcd3d76192e4007dfb496cca67e13b"
        );
        assert_eq!(
            hex(md5("1234567890".repeat(8).as_bytes())),
            "57edf4a22be3c955ac49da2e2107b67a"
        );
    }

    fn unsigned_vertex() -> (ShaderEntryReflection, Vec<u8>) {
        use exact_gpu_device::{ScalarKind, VertexInput};
        let entry = ShaderEntryReflection {
            name: "v".into(),
            stage: Stages::Vertex,
            bindings: vec![],
            vertex_inputs: vec![VertexInput::new(0, ScalarKind::Float)],
        };
        // A minimal container: header, one DXIL part holding a vertex 6.0 program version.
        let mut c = b"DXBC".to_vec();
        c.extend_from_slice(&[0; 16]);
        c.extend_from_slice(&1u32.to_le_bytes());
        c.extend_from_slice(&0u32.to_le_bytes());
        c.extend_from_slice(&1u32.to_le_bytes());
        c.extend_from_slice(&36u32.to_le_bytes());
        c.extend_from_slice(b"DXIL");
        c.extend_from_slice(&4u32.to_le_bytes());
        c.extend_from_slice(&((1u32 << 16) | 0x60).to_le_bytes());
        let len = c.len() as u32;
        c[24..28].copy_from_slice(&len.to_le_bytes());
        (entry, c)
    }

    #[test]
    fn seeded_vertex_kind_change_breaks_the_dxil_seal() {
        use crate::{decode_dxil_manifest, encode_dxil_manifest};
        use exact_gpu_device::{ScalarKind, ShaderKey};
        let (entry, mut container) = unsigned_vertex();
        let digest = container_checksum(&container);
        container[4..20].copy_from_slice(&digest);
        let mut shader = BakedDxilShader {
            reflection: ShaderReflection {
                key: ShaderKey([1; 32]),
                entries: vec![entry],
            },
            vertex_layouts: vec![[2; 32]],
            manifest_sha256: [0; 32],
            containers: vec![container],
            interfaces: vec![StageInterface::default()],
        };
        shader.manifest_sha256 = shader.digest();
        let bytes = encode_dxil_manifest(std::slice::from_ref(&shader)).unwrap();
        let mut decoded = decode_dxil_manifest(&bytes).unwrap();
        assert_eq!(decoded, [shader]);
        decoded[0].reflection.entries[0].vertex_inputs[0].kind = ScalarKind::Uint;
        let err = decoded[0].verify().unwrap_err();
        assert!(err.contains("DXIL manifest SHA-256 mismatch"), "{err}");
    }

    #[test]
    fn seeded_unsigned_or_altered_container_is_refused() {
        let (entry, mut c) = unsigned_vertex();
        let error = check_container(&c, &entry).unwrap_err();
        assert!(error.contains("unsigned"), "{error}");
        let digest = container_checksum(&c);
        c[4..20].copy_from_slice(&digest);
        check_container(&c, &entry).unwrap();
        c[4] ^= 1;
        let error = check_container(&c, &entry).unwrap_err();
        assert!(error.contains("digest"), "{error}");
        c[4] ^= 1;
        c[30] ^= 1;
        let error = check_container(&c, &entry).unwrap_err();
        assert!(error.contains("malformed"), "{error}");
        c[30] ^= 1;

        let compute_entry = ShaderEntryReflection {
            name: "cs".into(),
            stage: Stages::Compute,
            bindings: vec![],
            vertex_inputs: vec![],
        };
        let error = check_container(&c, &compute_entry).unwrap_err();
        assert!(error.contains("deferred"), "{error}");
    }
}
