//! The installed presenter and the source trial admit the same first-party files.
use exact_plan::Plan;
use std::{fs, io::Read, path::Path};

const COUNT: usize = 64;
const BYTES: usize = 4 * 1024 * 1024;

/// Each text byte can expand to six JSON bytes. Allow room for names and the receipt.
#[cfg(feature = "page-activities")]
pub(crate) const RECEIPT_LIMIT: usize = 6 * BYTES + 1024 * 1024;

#[derive(Clone, Debug)]
#[cfg_attr(feature = "page-activities", derive(serde::Serialize))]
pub(crate) struct Files(Vec<(String, String)>);

#[cfg(feature = "page-activities")]
impl<'de> serde::Deserialize<'de> for Files {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Entries;
        impl<'de> serde::de::Visitor<'de> for Entries {
            type Value = Files;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("at most 64 bundled page files")
            }
            fn visit_seq<S: serde::de::SeqAccess<'de>>(
                self,
                mut seq: S,
            ) -> Result<Files, S::Error> {
                let mut files = Vec::new();
                while let Some(pair) = seq.next_element()? {
                    if files.len() == COUNT {
                        return Err(serde::de::Error::invalid_length(COUNT + 1, &self));
                    }
                    files.push(pair);
                }
                Ok(Files(files))
            }
        }
        decoder.deserialize_seq(Entries)
    }
}

pub struct Page {
    pub entry: String,
    files: Files,
}

impl Page {
    pub fn read(plan: &Plan, root: &Path, names: &[&str]) -> Result<(Vec<usize>, Self), String> {
        Files::read(plan, root, names, false)?.open(plan)
    }

    pub fn get(&self, source: &str) -> Option<(&[u8], &'static str)> {
        let path = source.strip_prefix('/')?;
        let i = self
            .files
            .0
            .binary_search_by(|(name, _)| name.as_str().cmp(path))
            .ok()?;
        Some((self.files.0[i].1.as_bytes(), mime(&self.entry, path)?))
    }
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 255
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn mime(entry: &str, path: &str) -> Option<&'static str> {
    let (folder, index) = entry.strip_prefix('/')?.split_once('/')?;
    let (dir, name) = path.split_once('/')?;
    if dir != folder || !valid(dir) || !valid(name) {
        return None;
    }
    match name.rsplit_once('.')?.1 {
        "html" if name == index => Some("text/html"),
        "js" | "mjs" => Some("text/javascript"),
        "css" => Some("text/css"),
        "json" => Some("application/json"),
        _ => None,
    }
}

impl Files {
    pub(crate) fn read(
        plan: &Plan,
        root: &Path,
        names: &[&str],
        signed_drawing: bool,
    ) -> Result<Self, String> {
        let (_, entry) = exact_core_link::reader::bundled_entry(plan)?;
        if !signed_drawing
            && root
                .join("delivery.json")
                .try_exists()
                .map_err(|e| e.to_string())?
        {
            return Err("A bundled page must ship with its plan. Remove delivery.json.".into());
        }
        if names.len() > COUNT {
            return Err("Select up to 64 files in the page directory.".into());
        }
        let kind = |path: &Path| {
            fs::symlink_metadata(path)
                .map(|m| m.file_type())
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        let mut files = Vec::new();
        let mut left = BYTES;
        for &name in names {
            if mime(entry, name).is_none() {
                return Err(format!("Unsupported page asset {name:?}."));
            }
            let path = root.join(name);
            if !kind(path.parent().unwrap())?.is_dir() || !kind(&path)?.is_file() {
                return Err(format!("Expected a regular page file at {name:?}."));
            }
            let mut text = String::new();
            fs::File::open(path)
                .and_then(|f| f.take(left as u64 + 1).read_to_string(&mut text))
                .map_err(|e| format!("{name}: {e}"))?;
            left = left
                .checked_sub(text.len())
                .ok_or("Bundled pages are limited to 4 MiB.")?;
            files.push((name.to_owned(), text));
        }
        files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let files = Self(files);
        files.check(entry)?;
        Ok(files)
    }

    fn check(&self, entry: &str) -> Result<(), String> {
        if !entry.ends_with(".html")
            || !self
                .0
                .iter()
                .any(|(key, _)| Some(key.as_str()) == entry.strip_prefix('/'))
        {
            return Err("Include the HTML entry in the selected files.".into());
        }
        let mut previous = "";
        let mut left = BYTES;
        for (name, body) in &self.0 {
            if previous >= name.as_str() || mime(entry, name).is_none() || body.contains('\0') {
                return Err(format!(
                    "Expected one UTF-8 asset per path in order at {name:?}."
                ));
            }
            previous = name;
            left = left
                .checked_sub(body.len())
                .ok_or("Bundled pages are limited to 4 MiB.")?;
        }
        Ok(())
    }

    pub(crate) fn open(self, plan: &Plan) -> Result<(Vec<usize>, Page), String> {
        let (sites, entry) = exact_core_link::reader::bundled_entry(plan)?;
        self.check(entry)?;
        Ok((
            sites,
            Page {
                entry: entry.to_owned(),
                files: self,
            },
        ))
    }
}
