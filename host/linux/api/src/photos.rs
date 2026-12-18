//! Original PNG and JPEG resources for native file and HTML transfers.
use super::{fs, BindingKind, Path, Plan, PropId};
use std::{collections::BTreeMap, io::Read, sync::Arc};

const MIB: usize = 1024 * 1024;
const MAX_COUNT: usize = 4096;
const MAX_BYTES: usize = 64 * MIB;

/// Outstanding offers retain their original resources across window updates.
#[derive(Clone, Default, Debug)]
pub struct Photos(Arc<BTreeMap<String, Arc<[u8]>>>);

fn requested(plan: &Plan) -> bool {
    plan.bindings.iter().any(|b| {
        b.kind == BindingKind::Prop
            && matches!(
                PropId::from_wire(b.id),
                Some(PropId::TransferFiles | PropId::TransferPictures)
            )
    })
}

pub fn mime(path: &str) -> Option<&'static str> {
    let (_, ext) = path.rsplit_once('.')?;
    if ext.eq_ignore_ascii_case("png") {
        Some("image/png")
    } else if ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg") {
        Some("image/jpeg")
    } else {
        None
    }
}

fn valid(path: &str, bytes: &[u8]) -> bool {
    if !path.starts_with("assets/")
        || path.len() > 4096
        || path.contains(['\\', '\0'])
        || path.split('/').any(|p| matches!(p, "" | "." | ".."))
    {
        return false;
    }
    let input = std::io::Cursor::new(bytes);
    match mime(path) {
        Some("image/png") => png::Decoder::new(input).read_info().is_ok(),
        Some("image/jpeg") => image::ImageReader::with_format(input, image::ImageFormat::Jpeg)
            .into_dimensions()
            .is_ok_and(|(w, h)| w > 0 && h > 0),
        _ => false,
    }
}

#[derive(Default)]
struct Album {
    files: BTreeMap<String, Arc<[u8]>>,
    bytes: usize,
}
impl Album {
    fn add(&mut self, name: String, data: &[u8]) -> Result<(), String> {
        if self.files.len() >= MAX_COUNT
            || data.len() > 32 * MIB
            || data.len() > MAX_BYTES - self.bytes
        {
            return Err(
                "Linux transfer assets exceed 4,096 files, 32 MiB per file or 64 MiB in total"
                    .into(),
            );
        }
        if !valid(&name, data) {
            return Err(format!("invalid Linux transfer photo {name:?}"));
        }
        self.bytes += data.len();
        self.files.insert(name, Arc::from(data));
        Ok(())
    }
    fn collect(&mut self, root: &Path, dir: &Path) -> Result<(), String> {
        for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let kind = entry.file_type().map_err(|e| e.to_string())?;
            if kind.is_symlink() {
                return Err("Linux transfer assets cannot contain symbolic links".into());
            }
            if kind.is_dir() {
                self.collect(root, &path)?;
                continue;
            }
            let key = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .ok_or("expected a UTF-8 asset name")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            if mime(&key).is_none() {
                continue;
            }
            if !kind.is_file() || path.canonicalize().map_err(|e| e.to_string())? != path {
                return Err(format!("expected a regular transfer photo at {key}"));
            }
            let mut bytes = Vec::new();
            fs::File::open(&path)
                .and_then(|f| f.take((32 * MIB + 1) as u64).read_to_end(&mut bytes))
                .map_err(|e| e.to_string())?;
            self.add(key, &bytes)?;
        }
        Ok(())
    }
}
impl Photos {
    pub fn get(&self, path: &str) -> Option<Arc<[u8]>> {
        self.0.get(path).cloned()
    }
    pub(super) fn collect(root: &Path, p: &Plan) -> Result<Self, String> {
        if !requested(p) {
            return Ok(Self::default());
        }
        let base = root.canonicalize().map_err(|e| e.to_string())?;
        let dir = base.join("assets");
        let mut album = Album::default();
        match dir.symlink_metadata() {
            Ok(m) if m.is_dir() => album.collect(&base, &dir)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err("expected a real assets directory for Linux transfers".into()),
        }
        Ok(Self(Arc::new(album.files)))
    }
    pub(super) fn check(&self, plan: &Plan) -> Result<(), String> {
        if !self.0.is_empty() && !requested(plan) {
            return Err("unexpected Linux transfer photos".into());
        }
        Ok(())
    }
    pub(super) fn index(&self) -> Vec<(String, usize)> {
        self.0
            .iter()
            .map(|(path, data)| (path.clone(), data.len()))
            .collect()
    }
    pub(super) fn append(&self, bytes: &mut Vec<u8>) {
        for data in self.0.values() {
            bytes.extend_from_slice(data)
        }
    }
    pub(super) fn install<'a>(
        &mut self,
        rows: Vec<(String, usize)>,
        mut payload: &'a [u8],
    ) -> Result<&'a [u8], String> {
        let mut album = Album::default();
        for (key, len) in rows {
            if album
                .files
                .last_key_value()
                .is_some_and(|(last, _)| *last >= key)
            {
                return Err("unordered Linux transfer photos".into());
            }
            let (data, tail) = payload
                .split_at_checked(len)
                .ok_or("truncated Linux transfer photo")?;
            album.add(key, data)?;
            payload = tail;
        }
        *self = Self(Arc::new(album.files));
        Ok(payload)
    }
}
