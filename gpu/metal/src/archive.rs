use super::*;
use objc2_foundation::{NSArray, NSError, NSURL};
use std::{
    cell::RefCell,
    fs::{self, Metadata},
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

pub(super) enum Archive {
    Collect(Collection),
    Loaded(
        Obj<dyn MTLBinaryArchive>,
        RefCell<Restored>,
        MTLPipelineOption,
    ),
}

/// What a loaded archive keeps beside the native object.
pub(super) struct Restored {
    /// The staged payload Metal opened. Metal reads it again to serialize the archive, and
    /// consumes it when it does, so it is kept until then.
    backing: Scratch,
    /// The file the archive was read from, until it is discarded.
    origin: Option<Origin>,
    saved: Option<Saved>,
}

/// The file a loaded archive was read from: its path, and the device and inode read.
struct Origin {
    path: PathBuf,
    dev: u64,
    ino: u64,
}

impl Restored {
    /// Whether the staged payload Metal opened is gone, so Metal cannot serialize the archive.
    fn payload_gone(&self) -> bool {
        fs::symlink_metadata(self.backing.0.join("payload"))
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
    }
}

/// Holds `<path>.lock` exclusively until the file returned is dropped. Publishing at `path` and
/// discarding the file read from it both hold it, so in no process does a publication land
/// between a discard's check and its removal.
fn hold(path: &Path) -> std::io::Result<fs::File> {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    let file = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(name)?;
    file.lock()?;
    Ok(file)
}

/// Moves `staged` to `path` while holding `path`'s lock, answering the published file's
/// metadata, read before any other publication can replace it.
fn publish(staged: &Path, path: &Path) -> std::io::Result<Option<Metadata>> {
    let _held = hold(path)?;
    fs::rename(staged, path)?;
    // Rename can update ctime.
    Ok(fs::metadata(path).ok())
}

impl Origin {
    /// Removes the file read while its path still names it; a file that replaced it stays.
    fn discard(&self) -> Result<(), String> {
        self.discard_after(|| ())
    }

    /// As `discard`, running `checked` between the check and the removal.
    fn discard_after(&self, checked: impl FnOnce()) -> Result<(), String> {
        let fix = || format!("fix: delete {}", self.path.display());
        let _held = match hold(&self.path) {
            Ok(held) => held,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                return Err(format!("lock unserializable Metal archive: {e}; {}", fix()));
            }
        };
        let current = match fs::metadata(&self.path) {
            Ok(current) => current,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                return Err(format!(
                    "inspect unserializable Metal archive: {e}; {}",
                    fix()
                ));
            }
        };
        if (current.dev(), current.ino()) != (self.dev, self.ino) {
            return Ok(());
        }
        checked();
        match fs::remove_file(&self.path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!(
                "remove unserializable Metal archive: {e}; {}",
                fix()
            )),
            _ => Ok(()),
        }
    }
}

/// Why an archive was not saved.
enum Unsaved {
    /// Metal would not serialize the archive into a stage that takes files, with an error
    /// Foundation does not name a failed write.
    Refused(String),
    /// Staging, serializing, sealing or publishing failed.
    Failed(String),
}

impl Unsaved {
    fn text(self) -> String {
        match self {
            Self::Refused(text) | Self::Failed(text) => text,
        }
    }
}

#[derive(Default)]
pub(super) struct Collection {
    descriptors: BTreeMap<Seal, BTreeMap<PipelineKey, Retained<MTLRenderPipelineDescriptor>>>,
    export: RefCell<Option<Export>>,
}

type Seal = [u8; 32];
pub(super) type Entry = (Seal, PipelineKey, Retained<MTLRenderPipelineDescriptor>);

#[derive(PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct PipelineKey {
    vertex: String,
    fragment: Option<String>,
    samples: usize,
    depth: Option<usize>,
    targets: Vec<TargetKey>,
}

type TargetKey = (usize, u32, Option<([usize; 3], [usize; 3])>);

impl PipelineKey {
    pub fn new(stages: &[MetalStageSlots], d: &PipelineDesc) -> Self {
        let blend =
            |b: &BlendComponent| [factor(b.src).0, factor(b.dst).0, blend_op(b.operation).0];
        let entry = |stage| {
            stages
                .iter()
                .find(|s| s.stage == stage)
                .map(|s| s.entry_msl.clone())
        };
        // Only the native descriptor's inputs are used. Shader and layout handles,
        // arena offsets, and encoder-only state do not enter the archive.
        Self {
            vertex: entry(Stages::Vertex).expect("prepared vertex function"),
            fragment: entry(Stages::Fragment),
            samples: samples(d.samples),
            depth: d.depth.as_ref().map(|s| pixel_format(s.format).0),
            targets: d
                .targets
                .iter()
                .map(|t| {
                    (
                        pixel_format(t.format).0,
                        t.write_mask & 15,
                        t.blend.as_ref().map(|b| (blend(&b.color), blend(&b.alpha))),
                    )
                })
                .collect(),
        }
    }
}

struct Export {
    raw: Obj<dyn MTLBinaryArchive>,
    descriptors: usize,
    saved: Saved,
}

pub(super) struct Saved {
    path: PathBuf,
    file: Metadata,
    key: [u8; 32],
}

impl Saved {
    fn matches(&self, path: &Path, key: [u8; 32]) -> bool {
        self.key == key
            && self.path == path
            && fs::metadata(path).is_ok_and(|current| {
                let previous = &self.file;
                current.dev() == previous.dev()
                    && current.ino() == previous.ino()
                    && current.len() == previous.len()
                    && current.modified().ok() == previous.modified().ok()
                    && current.ctime() == previous.ctime()
                    && current.ctime_nsec() == previous.ctime_nsec()
            })
    }
}

impl Archive {
    pub fn registration_changed(&mut self, replaced: Option<Seal>) {
        match self {
            Self::Loaded(..) => *self = Self::Collect(Collection::default()),
            Self::Collect(collection) => {
                if let Some(seal) = replaced {
                    collection.descriptors.remove(&seal);
                }
                *collection.export.get_mut() = None;
            }
        }
    }
}

impl Collection {
    pub fn extend(&mut self, entries: Vec<Entry>) {
        for (seal, key, descriptor) in entries {
            self.descriptors
                .entry(seal)
                .or_default()
                .entry(key)
                .or_insert(descriptor);
        }
    }
    fn descriptor_count(&self) -> usize {
        self.descriptors.values().map(BTreeMap::len).sum()
    }

    fn save(
        &self,
        device: &ProtocolObject<dyn MTLDevice>,
        key: [u8; 32],
        path: &Path,
    ) -> Result<(), String> {
        let mut cached = self.export.borrow_mut();
        let count = self.descriptor_count();
        if let Some(export) = cached.as_mut().filter(|export| {
            export.descriptors == count && export.saved.matches(&export.saved.path, key)
        }) {
            if export.saved.path != path {
                export.saved = save(&export.raw, key, path, &serialize).map_err(Unsaved::text)?;
            }
            return Ok(());
        }
        // Metal archives are exported at one descriptor revision. Extending an
        // already serialized native object is not reliable across SDKs.
        let raw = open(device, None)?;
        for desc in self.descriptors.values().flat_map(BTreeMap::values) {
            raw.addRenderPipelineFunctionsWithDescriptor_error(desc)
                .map_err(|e| ffi::error_text(Some(&e)))?;
        }
        let saved = save(&raw, key, path, &serialize).map_err(Unsaved::text)?;
        *cached = Some(Export {
            raw,
            descriptors: count,
            saved,
        });
        Ok(())
    }
}

const MAGIC: &[u8; 8] = b"EXMTLAR2";

fn key_for(
    build: &[u8],
    gpu: &str,
    families: u16,
    artifacts: impl Iterator<Item = [u8; 32]>,
) -> [u8; 32] {
    let mut record = MAGIC.to_vec();
    record.extend(sha256(build));
    record.extend(sha256(gpu.as_bytes()));
    record.extend(families.to_le_bytes());
    for seal in artifacts {
        record.extend(seal);
    }
    sha256(&record)
}

struct Scratch(PathBuf);

impl Scratch {
    fn create(parent: &Path) -> std::io::Result<Self> {
        for suffix in 0.. {
            let dir = parent.join(format!(".metal-archive-{}-{suffix}", std::process::id()));
            match fs::create_dir(&dir) {
                Ok(()) => return Ok(Self(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        unreachable!()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn envelope(key: [u8; 32], data: Vec<u8>) -> Vec<u8> {
    let mut bytes = MAGIC.to_vec();
    bytes.extend(key);
    bytes.extend(data);
    bytes.extend(sha256(&bytes));
    bytes
}

fn payload(bytes: &[u8], key: [u8; 32]) -> Option<&[u8]> {
    let (record, seal) = bytes.split_at_checked(bytes.len().checked_sub(32)?)?;
    let data = record.strip_prefix(MAGIC)?.strip_prefix(&key)?;
    (seal == sha256(record)).then_some(data)
}

/// A loaded archive and what it keeps beside it.
type Loaded = (Obj<dyn MTLBinaryArchive>, Restored);

fn load(
    path: &Path,
    key: [u8; 32],
    open_cached: impl FnOnce(&Path) -> Result<Obj<dyn MTLBinaryArchive>, String>,
) -> Result<Option<Loaded>, String> {
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("read Metal archive: {e}")),
    };
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|e| format!("read Metal archive: {e}"))?;
    let read = file
        .metadata()
        .map_err(|e| format!("read Metal archive: {e}"))?;
    let Some(data) = payload(&bytes, key) else {
        return Ok(None);
    };
    let backing =
        Scratch::create(&std::env::temp_dir()).map_err(|e| format!("stage Metal archive: {e}"))?;
    let staged = backing.0.join("payload");
    fs::write(&staged, data).map_err(|e| format!("write staged Metal archive: {e}"))?;
    let Some(raw) = ffi::native("open cached archive", || open_cached(&staged))
        .ok()
        .and_then(Result::ok)
    else {
        return Ok(None);
    };
    let origin = Origin {
        path: path.into(),
        dev: read.dev(),
        ino: read.ino(),
    };
    Ok(Some((
        raw,
        Restored {
            backing,
            origin: Some(origin),
            saved: None,
        },
    )))
}

type Serialize<'a> =
    &'a dyn Fn(&ProtocolObject<dyn MTLBinaryArchive>, &NSURL) -> Result<(), Retained<NSError>>;

fn serialize(
    raw: &ProtocolObject<dyn MTLBinaryArchive>,
    url: &NSURL,
) -> Result<(), Retained<NSError>> {
    raw.serializeToURL_error(url)
}

fn save(
    raw: &ProtocolObject<dyn MTLBinaryArchive>,
    key: [u8; 32],
    path: &Path,
    serialize: Serialize,
) -> Result<Saved, Unsaved> {
    let failed = |text: String| Unsaved::Failed(text);
    if path.is_dir() {
        return Err(failed(
            "publish Metal archive: destination is a directory; fix: name a file".into(),
        ));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let scratch =
        Scratch::create(parent).map_err(|e| failed(format!("stage Metal archive: {e}")))?;
    let payload = scratch.0.join("payload");
    let url = NSURL::from_file_path(&payload).ok_or(failed("invalid Metal archive path".into()))?;
    if let Err(error) = serialize(raw, &url) {
        let text = format!("serialize Metal archive: {}", ffi::error_text(Some(&error)));
        // Metal answers a stage it cannot write with errors that overlap its serializer refusals.
        // Only the recognized consumed-payload refusal (with no underlying write error), from a
        // stage that takes a file of ours, can be a refusal.
        return Err(match fs::write(scratch.0.join("probe"), MAGIC) {
            Ok(()) if ffi::consumed_payload_refusal(&error) => Unsaved::Refused(text),
            Ok(()) => failed(text),
            Err(e) => failed(format!("{text}; stage Metal archive: {e}")),
        });
    }
    let data = fs::read(payload).map_err(|e| failed(format!("read native Metal archive: {e}")))?;
    let bytes = envelope(key, data);
    let envelope = scratch.0.join("archive");
    fs::write(&envelope, bytes).map_err(|e| failed(format!("seal Metal archive: {e}")))?;
    let file =
        fs::metadata(&envelope).map_err(|e| failed(format!("read sealed Metal archive: {e}")))?;
    let file = publish(&envelope, path)
        .map_err(|e| failed(format!("publish Metal archive: {e}")))?
        .unwrap_or(file);
    Ok(Saved {
        path: path.into(),
        file,
        key,
    })
}

impl MetalDevice {
    fn archive_key(&self) -> Result<[u8; 32], String> {
        let build = ffi::os_build()?;
        // MTLGPUFamilyMetal4 exists from macOS 26, iOS 26 and tvOS 26; before
        // them its bit stays zero and the value is never passed.
        let metal4 = objc2::available!(macos = 26.0, ios = 26.0, tvos = 26.0, visionos = 26.0, ..);
        let families = (1001..=1010)
            .map(MTLGPUFamily)
            .chain([MTLGPUFamily::Mac2, MTLGPUFamily::Metal3])
            .chain(metal4.then_some(MTLGPUFamily::Metal4))
            .enumerate()
            .fold(0, |bits, (i, family)| {
                bits | (u16::from(self.raw.supportsFamily(family)) << i)
            });
        Ok(key_for(
            &build,
            &ffi::device_name(&self.raw)?,
            families,
            self.shaders
                .values()
                .map(|(variant, _)| variant.manifest_sha256),
        ))
    }

    /// Use a previous run as a cache. Metal builds missing pipelines from the
    /// registered libraries. A true result only means the archive loaded.
    pub fn install_pipeline_cache(&mut self, path: &Path) -> Result<bool, String> {
        self.install_archive(Some(path), MTLPipelineOption::empty(), open)
    }

    /// Require each pipeline to hit a loaded archive for warm launch measurement.
    /// Returns true for a compatible loaded archive, false when collecting new descriptors.
    pub fn install_binary_archive(&mut self, path: Option<&Path>) -> Result<bool, String> {
        self.install_archive(path, MTLPipelineOption::FailOnBinaryArchiveMiss, open)
    }

    fn install_archive(
        &mut self,
        path: Option<&Path>,
        options: MTLPipelineOption,
        open_cached: impl FnOnce(
            &ProtocolObject<dyn MTLDevice>,
            Option<&Path>,
        ) -> Result<Obj<dyn MTLBinaryArchive>, String>,
    ) -> Result<bool, String> {
        let archive = ffi::native("install binary archive", || -> Result<Archive, String> {
            if cfg!(target_env = "sim") || !self.raw.supportsFamily(MTLGPUFamily::Metal3) {
                return Err("binary archives require a Metal 3 device".into());
            }
            if let Some(path) = path {
                if self.shaders.is_empty() {
                    return Err(
                        "Metal archive has no registered libraries; fix: register shaders first"
                            .into(),
                    );
                }
                if let Some((raw, restored)) = load(path, self.archive_key()?, |file| {
                    open_cached(&self.raw, Some(file))
                })? {
                    return Ok(Archive::Loaded(raw, RefCell::new(restored), options));
                }
            }
            Ok(Archive::Collect(Collection::default()))
        })??;
        let loaded = matches!(archive, Archive::Loaded(..));
        self.archive = Some(archive);
        Ok(loaded)
    }

    pub fn save_binary_archive(&self, path: &Path) -> Result<(), String> {
        self.save_archive(path, &serialize)
    }

    fn save_archive(&self, path: &Path, serialize: Serialize) -> Result<(), String> {
        ffi::native("save binary archive", || {
            let key = self.archive_key()?;
            match self.archive.as_ref().ok_or("no binary archive installed")? {
                Archive::Loaded(raw, restored, _) => {
                    let mut restored = restored.borrow_mut();
                    if restored
                        .saved
                        .as_ref()
                        .is_some_and(|saved| saved.matches(path, key))
                    {
                        return Ok(());
                    }
                    match save(raw, key, path, serialize) {
                        Ok(published) => restored.saved = Some(published),
                        // Metal refuses to serialize an archive restored from a file once
                        // the staged payload it opened is gone, and then refuses every
                        // time. The file it was read from goes while its path still names
                        // it, so the next launch collects an archive afresh; another
                        // destination, and a file that replaced the one read, stay. Any
                        // other error fails the save and keeps that file.
                        Err(Unsaved::Refused(_)) if restored.payload_gone() => {
                            restored.saved = None;
                            if let Some(origin) = &restored.origin {
                                origin.discard()?;
                            }
                            restored.origin = None;
                        }
                        Err(unsaved) => return Err(unsaved.text()),
                    }
                    Ok(())
                }
                Archive::Collect(collection) => collection.save(&self.raw, key, path),
            }
        })?
    }
}

fn open(
    device: &ProtocolObject<dyn MTLDevice>,
    path: Option<&Path>,
) -> Result<Obj<dyn MTLBinaryArchive>, String> {
    let desc = ffi::archive_descriptor()?;
    if let Some(path) = path {
        let url = NSURL::from_file_path(path).ok_or("invalid archive path")?;
        desc.setUrl(Some(&url));
    }
    device
        .newBinaryArchiveWithDescriptor_error(&desc)
        .map_err(|e| ffi::error_text(Some(&e)))
}

pub(super) fn pipeline(
    archive: Option<&Archive>,
    device: &ProtocolObject<dyn MTLDevice>,
    desc: &MTLRenderPipelineDescriptor,
) -> Result<Obj<dyn MTLRenderPipelineState>, Retained<NSError>> {
    if let Some(Archive::Loaded(raw, _, options)) = archive {
        desc.setBinaryArchives(Some(&NSArray::from_slice(&[&**raw])));
        device.newRenderPipelineStateWithDescriptor_options_reflection_error(desc, *options, None)
    } else {
        device.newRenderPipelineStateWithDescriptor_error(desc)
    }
}

#[cfg(all(test, any(target_os = "macos", target_env = "sim")))]
#[path = "archive_tests.rs"]
mod tests;
