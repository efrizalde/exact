use super::require;
use crate::*;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Live {
    Buffer(BufferDesc),
    Texture(TextureDesc, u32),
    View(Handle<Texture>, u32, u32, bool),
    Sampler,
    Shader,
    /// The kinds by binding number, and the entries as declared.
    Layout(BTreeMap<u32, BindingKind>, Vec<BindingLayout>),
    Group(Handle<BindGroupLayout>, Vec<Binding>),
    PipelineLayout(Vec<Handle<BindGroupLayout>>),
    Pipeline(Arc<PipelineDesc>),
    ComputePipeline(Arc<ComputePipelineDesc>),
}
/// Retained metadata, owned by a device generation. Ended generations have no live handles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResourceTable {
    pub generation: u32,
    pub capabilities: Capabilities,
    pub(super) adapter: Option<AdapterIdentity>,
    pub(super) surfaces: BTreeSet<SurfaceId>,
    pub(super) live: BTreeMap<(u32, u32), Live>,
    pub(super) retired: BTreeSet<(u32, u32)>,
}
impl ResourceTable {
    pub fn new(generation: u32, capabilities: Capabilities) -> Self {
        Self {
            generation,
            capabilities,
            adapter: None,
            surfaces: BTreeSet::new(),
            live: BTreeMap::new(),
            retired: BTreeSet::new(),
        }
    }
    /// Discards live and retired handles without detaching surfaces.
    pub fn reset(&mut self, generation: u32) {
        self.generation = generation;
        self.live.clear();
        self.retired.clear();
    }
    /// Supplies the producer adapter identity required by completed-image presentation.
    pub fn with_adapter(mut self, adapter: AdapterIdentity) -> Self {
        self.adapter = Some(adapter);
        self
    }
    /// Records a host attachment; the host drives this from Lifecycle actions.
    pub fn attach(&mut self, surface: SurfaceId) {
        self.surfaces.insert(surface);
    }
    /// Removes a host attachment; subsequent presentation names the missing surface.
    pub fn detach(&mut self, surface: SurfaceId) {
        self.surfaces.remove(&surface);
    }
    /// Commits only the validated frame's changes. Apply before validating the next frame.
    pub fn commit(&mut self, changes: ResourceChanges) {
        assert_eq!(
            self.generation, changes.generation,
            "commit in the validated generation"
        );
        for (key, value) in changes.entries {
            if let Some(value) = value {
                self.live.insert(key, value);
            } else {
                self.live.remove(&key);
                self.retired.insert(key);
            }
        }
    }
}
/// A frame's metadata changes; dropping it commits nothing. Retained entries are borrowed.
#[derive(Debug)]
pub struct ResourceChanges {
    pub(super) generation: u32,
    pub(super) entries: BTreeMap<(u32, u32), Option<Live>>,
    #[cfg(debug_assertions)]
    pub(super) visited: std::cell::Cell<u64>,
    #[cfg(debug_assertions)]
    pub(super) kept: std::cell::Cell<u64>,
}
impl ResourceChanges {
    /// Development-only count of the metadata entries the frame's checks read or copied,
    /// excluding tree key comparisons. A draw or a bind that a run answers counts the
    /// entries its answer read.
    #[cfg(debug_assertions)]
    pub fn entries_visited(&self) -> u64 {
        self.visited.get()
    }
    /// Development-only: of those, the entries a run's answer stood for, read once.
    #[cfg(debug_assertions)]
    pub fn entries_kept(&self) -> u64 {
        self.kept.get()
    }
}
/// The same commit and, in development, the same count of entries visited.
impl PartialEq for ResourceChanges {
    fn eq(&self, other: &Self) -> bool {
        #[cfg(debug_assertions)]
        if self.visited != other.visited {
            return false;
        }
        self.generation == other.generation && self.entries == other.entries
    }
}
pub(crate) struct TableView<'a> {
    pub(super) base: &'a ResourceTable,
    pub(super) changes: ResourceChanges,
    #[cfg(test)]
    pub(super) skip_bounds: bool,
}
impl std::ops::Deref for TableView<'_> {
    type Target = ResourceTable;
    fn deref(&self) -> &ResourceTable {
        self.base
    }
}
impl TableView<'_> {
    /// A layer's bound; the seeded validator skips it as it skips buffer bounds.
    pub(super) fn layer(&self, yes: bool, reason: &str) -> Result<(), String> {
        #[cfg(test)]
        if self.skip_bounds {
            return Ok(());
        }
        require(yes, reason)
    }
    fn visit(&self) {
        #[cfg(debug_assertions)]
        self.changes.visited.set(self.changes.visited.get() + 1);
    }
    /// The entries visited so far, where they are counted.
    pub(super) fn visited(&self) -> u64 {
        #[cfg(debug_assertions)]
        return self.changes.visited.get();
        #[cfg(not(debug_assertions))]
        0
    }
    /// Counts the entries a run's answer read, which nothing reads again.
    pub(super) fn keep(&self, _entries: u64) {
        #[cfg(debug_assertions)]
        {
            self.changes
                .visited
                .set(self.changes.visited.get() + _entries);
            self.changes.kept.set(self.changes.kept.get() + _entries);
        }
    }
    pub(crate) fn get<K>(&self, kind: Kind, h: &Handle<K>) -> Result<&Live, String> {
        if h.generation != self.generation {
            return Err(format!(
                "stale generation {} for {kind:?}; fix: rebuild in generation {}",
                h.generation, self.generation
            ));
        }
        self.visit();
        let key = (kind as u32, h.index);
        self.changes
            .entries
            .get(&key)
            .map(|v| v.as_ref())
            .unwrap_or_else(|| self.base.live.get(&key))
            .ok_or_else(|| {
                format!(
                    "unknown {kind:?} handle {}; fix: create it before use",
                    h.index
                )
            })
    }
    pub(crate) fn add<K>(&mut self, kind: Kind, h: &Handle<K>, value: Live) -> Result<(), String> {
        if h.generation != self.generation {
            return Err(format!(
                "stale generation {}; fix: rebuild in generation {}",
                h.generation, self.generation
            ));
        }
        let key = (kind as u32, h.index);
        self.visit();
        if self.changes.entries.contains_key(&key)
            || self.live.contains_key(&key)
            || self.retired.contains(&key)
        {
            return Err("duplicate or retired handle; fix: allocate a fresh index".into());
        }
        self.changes.entries.insert(key, Some(value));
        Ok(())
    }
    pub(crate) fn texture(&self, h: &Handle<Texture>) -> Result<&TextureDesc, String> {
        match self.get(Kind::Texture, h)? {
            Live::Texture(d, _) => Ok(d),
            _ => unreachable!(),
        }
    }
    pub(crate) fn texture_levels(
        &self,
        h: &Handle<Texture>,
    ) -> Result<(&TextureDesc, u32), String> {
        match self.get(Kind::Texture, h)? {
            Live::Texture(d, levels) => Ok((d, *levels)),
            _ => unreachable!(),
        }
    }
    pub(crate) fn view(&self, h: &Handle<TextureView>) -> Result<Handle<Texture>, String> {
        self.view_mip(h).map(|(t, _, _)| t)
    }
    pub(crate) fn view_mip(
        &self,
        h: &Handle<TextureView>,
    ) -> Result<(Handle<Texture>, u32, u32), String> {
        self.view_info(h)
            .map(|(t, base, count, _)| (t, base, count))
    }
    pub(crate) fn view_info(
        &self,
        h: &Handle<TextureView>,
    ) -> Result<(Handle<Texture>, u32, u32, bool), String> {
        match self.get(Kind::TextureView, h)? {
            Live::View(t, base, count, explicit_mip) => {
                self.texture(t)?;
                Ok((*t, *base, *count, *explicit_mip))
            }
            _ => unreachable!(),
        }
    }
    pub(crate) fn buffer(
        &self,
        h: &Handle<Buffer>,
        usage: BufferUsage,
        offset: u64,
        size: u64,
    ) -> Result<(), String> {
        #[cfg(test)]
        if self.skip_bounds {
            return Ok(());
        }
        let Live::Buffer(d) = self.get(Kind::Buffer, h)? else {
            unreachable!()
        };
        if d.usage.contains(usage) && offset.checked_add(size).is_some_and(|end| end <= d.size) {
            return Ok(());
        }
        Err(format!(
            "buffer usage or bounds for handle {} in generation {}: requested usage {:#x}, declared usage {:#x}, \
             offset {offset}, length {size}, capacity {}; fix: declare usage and keep the range inside the buffer",
            h.index, h.generation, usage.0, d.usage.0, d.size
        ))
    }
}
