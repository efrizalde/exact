use crate::{
    Counters, ffi,
    hazards::{Access, Scope, Stage, buffer_barrier},
};
use ash::vk;
use exact_gpu_device::*;
use std::{collections::BTreeMap, rc::Rc};

const CHUNK: usize = 1 << 20;

/// Idle staging chunks by size. Each size keeps at most three times its count in the last
/// accepted upload frame (LLP 1187 D2); a chunk returns only after its submission completed.
#[derive(Default)]
pub(super) struct Belt {
    pub readback: bool,
    idle: BTreeMap<u64, Vec<ffi::Buffer>>,
    pub quota: BTreeMap<u64, usize>,
}

#[derive(Default)]
pub(super) struct Transfers {
    chunks: Vec<Chunk>,
    pub reads: Vec<Read>,
}

struct Chunk {
    buffer: ffi::Buffer,
    used: usize,
    recycled: bool,
    prepared: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub chunk: usize,
    pub offset: usize,
    len: usize,
}

pub(super) enum Read {
    Texture {
        slice: Span,
        id: ReadbackId,
        size: Size,
        format: Format,
    },
    Buffer {
        slice: Span,
        id: ReadbackId,
    },
}

impl Read {
    fn slice(&self) -> Span {
        match self {
            Self::Texture { slice, .. } | Self::Buffer { slice, .. } => *slice,
        }
    }
}

impl Belt {
    pub fn readback() -> Self {
        Self {
            readback: true,
            ..Self::default()
        }
    }

    fn location(&self) -> ffi::MemoryLocation {
        if self.readback {
            ffi::MemoryLocation::GpuToCpu
        } else {
            ffi::MemoryLocation::CpuToGpu
        }
    }

    pub fn finish(&mut self, mut transfers: Transfers) -> Vec<ReplyBody> {
        let replies = transfers
            .reads
            .drain(..)
            .map(|r| match r {
                Read::Texture {
                    slice,
                    id,
                    size,
                    format,
                } => {
                    let bytes = transfers.chunks[slice.chunk]
                        .buffer
                        .read(slice.offset, slice.len)
                        .to_vec();
                    ReplyBody::Readback {
                        id,
                        width: size.width,
                        height: size.height,
                        format,
                        bytes,
                    }
                }
                Read::Buffer { slice, id } => {
                    let bytes = transfers.chunks[slice.chunk]
                        .buffer
                        .read(slice.offset, slice.len)
                        .to_vec();
                    ReplyBody::BufferReadback { id, bytes }
                }
            })
            .collect();
        for chunk in transfers.chunks {
            self.idle
                .entry(chunk.buffer.size)
                .or_default()
                .push(chunk.buffer);
        }
        self.trim();
        replies
    }

    /// Sets each size's quota from a frame the queue accepted.
    pub fn accepted(&mut self, transfers: &Transfers) {
        if transfers.chunks.is_empty() {
            return;
        }
        self.quota.clear();
        for chunk in &transfers.chunks {
            *self.quota.entry(chunk.buffer.size).or_default() += 3;
        }
        self.trim();
    }

    fn trim(&mut self) {
        let quota = &self.quota;
        self.idle.retain(|size, idle| {
            idle.truncate(quota.get(size).copied().unwrap_or(0));
            !idle.is_empty()
        });
    }

    pub fn abort(&mut self, transfers: Transfers) {
        for chunk in transfers.chunks.into_iter().filter(|c| c.recycled) {
            self.idle
                .entry(chunk.buffer.size)
                .or_default()
                .push(chunk.buffer);
        }
    }
}

impl Transfers {
    pub fn reserve(
        &mut self,
        cx: &Rc<ffi::Context>,
        belt: &mut Belt,
        len: usize,
        align: usize,
        counts: &mut Counters,
    ) -> Result<Span, ffi::Error> {
        let tail = self.chunks.last().and_then(|chunk| {
            let offset = chunk.used.checked_next_multiple_of(align)?;
            (offset.checked_add(len)? as u64 <= chunk.buffer.size).then_some(offset)
        });
        let offset = match tail {
            Some(offset) => offset,
            None => {
                let size = len
                    .max(CHUNK)
                    .checked_next_power_of_two()
                    .filter(|&size| size as u64 <= cx.max_buffer_size)
                    .ok_or_else(|| {
                        "Vulkan staging size limit; fix: split large uploads".to_string()
                    })?;
                let candidate = belt.idle.get_mut(&(size as u64)).and_then(Vec::pop);
                let recycled = candidate.is_some();
                let buffer = match candidate {
                    Some(buffer) => buffer,
                    None => {
                        let buffer = cx.buffer(
                            size as u64,
                            vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST,
                            belt.location(),
                        )?;
                        counts.staging_allocations(1);
                        buffer
                    }
                };
                self.chunks.push(Chunk {
                    buffer,
                    used: 0,
                    recycled,
                    prepared: !recycled,
                });
                0
            }
        };
        self.chunks.last_mut().unwrap().used = offset + len;
        Ok(Span {
            chunk: self.chunks.len() - 1,
            offset,
            len,
        })
    }

    pub fn prepare(&mut self, span: Span, encoder: &ffi::Encoder, count: &mut Counters) {
        let chunk = &mut self.chunks[span.chunk];
        if !chunk.prepared {
            let both = Scope(
                Stage::ALL_TRANSFER,
                Access::TRANSFER_READ | Access::TRANSFER_WRITE,
            );
            let barrier = buffer_barrier(&chunk.buffer, both, both);
            encoder.barrier(&[barrier], &[]);
            count.barrier_calls(1);
            count.buffer_barriers(1);
            chunk.prepared = true;
        }
    }

    /// The chunks that readbacks copy into, once each.
    pub fn read_chunks(&self) -> impl Iterator<Item = &ffi::Buffer> {
        let mut chunks: Vec<_> = self.reads.iter().map(|r| r.slice().chunk).collect();
        chunks.sort_unstable();
        chunks.dedup();
        chunks.into_iter().map(|c| &self.chunks[c].buffer)
    }

    pub fn buffer(&self, span: Span) -> &ffi::Buffer {
        &self.chunks[span.chunk].buffer
    }

    pub fn write(&mut self, span: Span) -> &mut [u8] {
        self.chunks[span.chunk].buffer.write(span.offset, span.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check_staging_preference(belt: Belt) {
        assert_eq!(Belt::default().location(), ffi::MemoryLocation::CpuToGpu);
        assert_eq!(
            belt.location(),
            ffi::MemoryLocation::GpuToCpu,
            "readback queue needs cached staging"
        );
    }
    #[test]
    fn staging_preference_distinguishes_readback_from_upload() {
        check_staging_preference(Belt::readback());
    }
    #[test]
    #[should_panic(expected = "readback queue needs cached staging")]
    fn staging_preference_rejects_an_upload_belt() {
        check_staging_preference(Belt::default());
    }
}
