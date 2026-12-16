//! LLP 1187 D3. One field order serves the bake seal, the file and its decoder.
use super::*;
use exact_gpu_device::{ShaderBindingReflection, VertexAttribute, VertexStep};

const MAGIC: [u8; 8] = *b"EXMTLMNF";
const FILE_VERSION: u32 = 5;
type Read<T> = Result<T, &'static str>;

#[derive(Default)]
struct Writer {
    bytes: Vec<u8>,
    #[cfg(test)]
    spans: Vec<std::ops::Range<usize>>,
    #[cfg(test)]
    counts: Vec<(usize, usize)>,
}
impl Writer {
    fn raw(&mut self, bytes: &[u8]) {
        #[cfg(test)]
        if !bytes.is_empty() {
            self.spans
                .push(self.bytes.len()..self.bytes.len() + bytes.len());
        }
        self.bytes.extend_from_slice(bytes);
    }
    fn elements<T: Field>(&mut self, values: &[T]) {
        #[cfg(test)]
        self.counts.push((self.bytes.len(), T::MIN));
        (values.len() as u64).put(self);
        for value in values {
            value.put(self);
        }
    }
    fn blob(&mut self, bytes: &[u8]) {
        (bytes.len() as u64).put(self);
        self.raw(bytes);
    }
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Read<&'a [u8]> {
        let (value, rest) = self
            .0
            .split_at_checked(len)
            .ok_or("invalid Metal manifest length")?;
        self.0 = rest;
        Ok(value)
    }
    fn count(&mut self) -> Read<usize> {
        let len = u64::get(self)?;
        usize::try_from(len)
            .ok()
            .filter(|n| *n <= self.0.len())
            .ok_or("invalid Metal manifest length")
    }
    fn blob(&mut self) -> Read<&'a [u8]> {
        let len = self.count()?;
        self.take(len)
    }
    fn list<T: Field>(&mut self) -> Read<Vec<T>> {
        self.list_of(T::MIN, T::get)
    }
    /// Each element is refused before it is decoded unless the bytes left can hold it and
    /// every element after it at `min` bytes each.
    fn list_of<T>(&mut self, min: usize, get: impl Fn(&mut Self) -> Read<T>) -> Read<Vec<T>> {
        let invalid = "invalid Metal manifest element count";
        let count = usize::try_from(u64::get(self)?).map_err(|_| invalid)?;
        let mut values = Vec::new();
        for left in (1..=count).rev() {
            if left > self.0.len() / min {
                return Err(invalid);
            }
            let value = get(self)?;
            values
                .try_reserve(1)
                .map_err(|_| "Metal manifest allocation failed")?;
            values.push(value);
        }
        Ok(values)
    }
}

trait Field: Sized {
    const MIN: usize;
    fn put(&self, w: &mut Writer);
    fn get(r: &mut Reader<'_>) -> Read<Self>;
}
macro_rules! integers {
    ($($t:ty),+) => {$(
        impl Field for $t {
            const MIN: usize = std::mem::size_of::<Self>();
            fn put(&self, w: &mut Writer) { w.raw(&self.to_le_bytes()); }
            fn get(r: &mut Reader<'_>) -> Read<Self> { Ok(Self::from_le_bytes(Field::get(r)?)) }
        }
    )+};
}
integers!(u8, u32, u64);
impl<const N: usize> Field for [u8; N] {
    const MIN: usize = N;
    fn put(&self, w: &mut Writer) {
        w.raw(self);
    }
    fn get(r: &mut Reader<'_>) -> Read<Self> {
        Ok(r.take(N)?.try_into().expect("checked fixed width"))
    }
}
impl Field for [u32; 3] {
    const MIN: usize = 12;
    fn put(&self, w: &mut Writer) {
        for v in self {
            v.put(w);
        }
    }
    fn get(r: &mut Reader<'_>) -> Read<Self> {
        Ok([u32::get(r)?, u32::get(r)?, u32::get(r)?])
    }
}
impl Field for (u8, u8) {
    const MIN: usize = 2;
    fn put(&self, w: &mut Writer) {
        [self.0, self.1].put(w);
    }
    fn get(r: &mut Reader<'_>) -> Read<Self> {
        Ok(<[u8; 2]>::get(r)?.into())
    }
}
impl Field for ShaderKey {
    const MIN: usize = 32;
    fn put(&self, w: &mut Writer) {
        self.0.put(w);
    }
    fn get(r: &mut Reader<'_>) -> Read<Self> {
        Ok(Self(Field::get(r)?))
    }
}
impl Field for String {
    const MIN: usize = <u64 as Field>::MIN;
    fn put(&self, w: &mut Writer) {
        w.blob(self.as_bytes());
    }
    fn get(r: &mut Reader<'_>) -> Read<Self> {
        Ok(std::str::from_utf8(r.blob()?)
            .map_err(|_| "invalid UTF-8 in Metal manifest")?
            .into())
    }
}
impl<T: Field> Field for Vec<T> {
    const MIN: usize = <u64 as Field>::MIN;
    fn put(&self, w: &mut Writer) {
        w.elements(self);
    }
    fn get(r: &mut Reader<'_>) -> Read<Self> {
        r.list()
    }
}
impl<T: Field> Field for Option<T> {
    const MIN: usize = 1;
    fn put(&self, w: &mut Writer) {
        self.is_some().put(w);
        if let Some(value) = self {
            value.put(w);
        }
    }
    fn get(r: &mut Reader<'_>) -> Read<Self> {
        if bool::get(r)? {
            Ok(Some(T::get(r)?))
        } else {
            Ok(None)
        }
    }
}

macro_rules! tags {
    ($ty:ty, $($tag:literal => $choice:path),+) => {
        impl Field for $ty {
    const MIN: usize = 1;
            fn put(&self, w: &mut Writer) {
                let tag: u8 = match self { $($choice => $tag,)+ };
                tag.put(w);
            }
            fn get(r: &mut Reader<'_>) -> Read<Self> {
                match u8::get(r)? {
                    $($tag => Ok($choice),)+
                    _ => Err(concat!("invalid Metal manifest ", stringify!($ty), " tag")),
                }
            }
        }
    };
}
impl Field for bool {
    const MIN: usize = 1;
    fn put(&self, w: &mut Writer) {
        u8::from(*self).put(w);
    }
    fn get(r: &mut Reader<'_>) -> Read<Self> {
        match u8::get(r)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid Metal manifest boolean tag"),
        }
    }
}
tags!(MetalMathMode, 0 => MetalMathMode::DefaultFast, 1 => MetalMathMode::Safe);
tags!(MetalTarget, 0 => MetalTarget::MacOs, 1 => MetalTarget::Ios, 2 => MetalTarget::IosSimulator,
    3 => MetalTarget::Tvos, 4 => MetalTarget::TvosSimulator, 5 => MetalTarget::VisionOs,
    6 => MetalTarget::VisionOsSimulator);
tags!(Stages, 0 => Stages::Vertex, 1 => Stages::Fragment, 2 => Stages::VertexFragment, 3 => Stages::Compute);
tags!(VertexStep, 0 => VertexStep::Vertex, 1 => VertexStep::Instance);
tags!(ScalarKind, 0 => ScalarKind::Float, 1 => ScalarKind::Sint, 2 => ScalarKind::Uint);
tags!(VertexFormat, 0 => VertexFormat::Float32, 1 => VertexFormat::Float32x2,
    2 => VertexFormat::Float32x3, 3 => VertexFormat::Float32x4, 4 => VertexFormat::Uint32,
    5 => VertexFormat::Unorm8x4);
tags!(BindingKind, 0 => BindingKind::Uniform, 1 => BindingKind::StorageRead, 2 => BindingKind::Texture,
    3 => BindingKind::Sampler, 4 => BindingKind::DepthTexture, 5 => BindingKind::ComparisonSampler,
    6 => BindingKind::TextureArray, 7 => BindingKind::StorageReadWrite,
    8 => BindingKind::StorageTextureWriteRgba16Float, 9 => BindingKind::StorageTextureWriteR32Float,
    10 => BindingKind::StorageTextureWriteRgba8Unorm, 11 => BindingKind::TextureUnfilterable,
    12 => BindingKind::TextureUint);

const fn width<S, T: Field>(_: fn(&S) -> &T) -> usize {
    T::MIN
}

// Exhaustive in both directions. New fields must be encoded and thus traced in the corruption check.
macro_rules! fields {
    ($ty:ident { $($field:ident),+ }) => {
        impl Field for $ty {
            const MIN: usize = 0 $(+ width(|v: &Self| &v.$field))+;
            fn put(&self, w: &mut Writer) {
                let Self { $($field),+ } = self;
                $($field.put(w);)+
            }
            fn get(r: &mut Reader<'_>) -> Read<Self> {
                Ok(Self { $($field: Field::get(r)?,)+ })
            }
        }
    };
}
fields!(MetalAbi {
    manifest_version,
    target,
    min_os,
    msl_version,
    math_mode,
    preserve_invariance,
    bounds_check_policy,
    translator_version,
    compiler_version
});
fields!(ShaderReflection { key, entries });
fields!(VertexInput { location, kind });
fields!(VertexLayout {
    stride,
    step,
    attributes
});
fields!(VertexAttribute {
    format,
    offset,
    location
});
fields!(ShaderEntryReflection {
    name,
    stage,
    bindings,
    vertex_inputs
});
fields!(ShaderBindingReflection {
    group,
    binding,
    visibility,
    kind,
    min_binding_size
});
fields!(MetalStageSlots {
    entry_wgsl,
    entry_msl,
    stage,
    bindings,
    vertex_buffer_slots,
    sizes_buffer_slot,
    sizes_buffer_fields,
    needs_sizes_buffer,
    has_vertex_pulling,
    max_buffer_slot,
    max_texture_slot,
    max_sampler_slot,
    workgroup_size
});
fields!(MetalBindingSlot {
    group,
    binding,
    stage,
    buffer,
    texture,
    sampler,
    binding_array_size
});

/// The Vulkan and DXIL seals use the file codec for all reflected fields.
pub(super) fn shader_digest(
    tag: &[u8],
    abi: &str,
    reflection: &ShaderReflection,
    binaries: impl ExactSizeIterator<Item = [u8; 32]>,
    layouts: &[[u8; 32]],
    interfaces: &[vulkan::StageInterface],
) -> [u8; 32] {
    let mut w = Writer::default();
    w.raw(tag);
    w.blob(abi.as_bytes());
    reflection.put(&mut w);
    (binaries.len() as u64).put(&mut w);
    for hash in binaries {
        hash.put(&mut w);
    }
    w.elements(layouts);
    w.elements(interfaces);
    sha256(&w.bytes)
}

macro_rules! entry_fields {
    ($($field:ident),+) => {
        impl BakedMetalVariant {
            fn put_metadata(&self, w: &mut Writer) {
                let Self { manifest_sha256: _, libraries: _, $($field),+ } = self;
                $($field.put(w);)+
            }
        }
        impl Field for BakedMetalVariant {
    const MIN: usize = 32 + <u64 as Field>::MIN $(+ width(|v: &Self| &v.$field))+;
            fn put(&self, w: &mut Writer) {
                self.manifest_sha256.put(w);
                self.put_metadata(w);
                #[cfg(test)]
                w.counts.push((w.bytes.len(), <u64 as Field>::MIN));
                (self.libraries.len() as u64).put(w);
                for library in &self.libraries {
                    w.blob(library);
                }
            }
            fn get(r: &mut Reader<'_>) -> Read<Self> {
                Ok(Self {
                    manifest_sha256: Field::get(r)?,
                    $($field: Field::get(r)?,)+
                    libraries: r.list_of(<u64 as Field>::MIN, |r| Ok(r.blob()?.to_vec()))?,
                })
            }
        }
    };
}
entry_fields!(
    key,
    vertex_layouts_hash,
    vertex_layouts,
    abi,
    reflection,
    stages
);

impl BakedMetalVariant {
    /// Records the compiled artifact and the metadata produced by its bake.
    pub fn new(
        vertex_layouts: Vec<VertexLayout>,
        abi: MetalAbi,
        reflection: ShaderReflection,
        stages: Vec<MetalStageSlots>,
        libraries: Vec<Vec<u8>>,
    ) -> Self {
        let mut entry = Self {
            key: reflection.key,
            vertex_layouts_hash: vertex_layouts_digest(&vertex_layouts),
            vertex_layouts,
            abi,
            reflection,
            stages,
            libraries,
            manifest_sha256: [0; 32],
        };
        entry.manifest_sha256 = entry.digest();
        entry
    }

    pub(crate) fn digest(&self) -> [u8; 32] {
        let mut w = Writer::default();
        w.raw(b"exact-metal-manifest-v6\0");
        let libraries = self.libraries.iter().map(|l| sha256(l)).collect::<Vec<_>>();
        libraries.put(&mut w);
        self.put_metadata(&mut w);
        sha256(&w.bytes)
    }
}
fn ordered(entries: &[BakedMetalVariant]) -> Result<(), String> {
    let key = |v: &BakedMetalVariant| (v.key, v.vertex_layouts_hash);
    for pair in entries.windows(2) {
        let (a, b) = (&pair[0], &pair[1]);
        if key(a) >= key(b) {
            return Err("duplicate or reordered Metal manifest entries".into());
        }
        if a.key == b.key && a.reflection != b.reflection {
            return Err(
                "conflicting Metal shader reflection; fix: rebake all layouts from the same WGSL"
                    .into(),
            );
        }
    }
    for entry in entries {
        entry
            .verify(entry.abi.target, BUFFER_LIMIT, TEXTURE_LIMIT, SAMPLER_LIMIT)
            .map_err(|reason| format!("invalid Metal manifest entry: {reason}"))?;
    }
    Ok(())
}

fn write(entries: &[BakedMetalVariant], w: &mut Writer) -> Result<(), String> {
    ordered(entries)?;
    MAGIC.put(w);
    FILE_VERSION.put(w);
    w.elements(entries);
    Ok(())
}

/// Encodes entries in strictly increasing (shader key, layout digest) order.
pub fn encode_metal_manifest(entries: &[BakedMetalVariant]) -> Result<Vec<u8>, String> {
    let mut w = Writer::default();
    write(entries, &mut w)?;
    Ok(w.bytes)
}

/// Refuses malformed files before returning any entry. Registration checks the host's target.
pub fn decode_metal_manifest(bytes: &[u8]) -> Result<Vec<BakedMetalVariant>, String> {
    let mut r = Reader(bytes);
    if <[u8; 8]>::get(&mut r)? != MAGIC {
        return Err("invalid Metal manifest file magic".into());
    }
    if u32::get(&mut r)? != FILE_VERSION {
        return Err(
            "unsupported Metal manifest file version; fix: rebake the shader bundle".into(),
        );
    }
    let entries = r.list()?;
    if !r.0.is_empty() {
        return Err("extended Metal manifest file".into());
    }
    ordered(&entries)?;
    Ok(entries)
}

#[cfg(test)]
#[path = "file_tests.rs"]
mod tests;

#[path = "vulkan_file.rs"]
mod vulkan_file;
pub use vulkan_file::{decode_vulkan_manifest, encode_vulkan_manifest};

#[path = "dxil_file.rs"]
mod dxil_file;
pub use dxil_file::{decode_dxil_manifest, encode_dxil_manifest};
