use crate::{
    BindingKind, DecodeError, Stages,
    wire::{Reader, Wire},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShaderKey(pub [u8; 32]);

impl Wire for ShaderKey {
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn schema() -> String {
        <[u8; 32]>::schema()
    }
    fn put(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }
    fn get(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self(
            r.take(32)?.try_into().expect("fixed shader key width"),
        ))
    }
    #[cfg(any(test, not(target_arch = "wasm32")))]
    fn examples_for(_browser: bool) -> Vec<Self> {
        vec![Self([0; 32]), Self([0x5a; 32])]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderBindingReflection {
    pub group: u32,
    pub binding: u32,
    pub visibility: Stages,
    pub kind: BindingKind,
    pub min_binding_size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum ScalarKind {
    Float,
    Sint,
    Uint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct VertexInput {
    pub location: u32,
    pub kind: ScalarKind,
}

impl VertexInput {
    pub fn new(location: u32, kind: ScalarKind) -> Self {
        Self { location, kind }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderEntryReflection {
    pub name: String,
    pub stage: Stages,
    pub bindings: Vec<ShaderBindingReflection>,
    pub vertex_inputs: Vec<VertexInput>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderReflection {
    pub key: ShaderKey,
    pub entries: Vec<ShaderEntryReflection>,
}
