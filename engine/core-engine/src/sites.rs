//! Development site table reader for `hello.sites` (format `XST\x01`).
//! Validates plan digest and table checksum without linking the compiler.
use exact_core::sha256;
use exact_engine_api::{Site, Source};
use std::collections::BTreeMap;

pub(super) struct DevelopmentSites {
    entries: BTreeMap<(u8, u64), (String, [u32; 2])>,
    files: Vec<String>,
}

impl DevelopmentSites {
    pub(super) fn read(bytes: &[u8], plan: &[u8]) -> Result<Self, String> {
        let invalid = "development sites: corrupt table; rebuild the development bundle";
        if bytes.len() < 68 || &bytes[..4] != b"XST\x01" {
            return Err(invalid.into());
        }
        if bytes[4..36] != sha256(plan) {
            return Err(
                "development sites: plan digest mismatch; rebuild the development bundle".into(),
            );
        }
        let (mut input, checksum) = bytes.split_at(bytes.len() - 32);
        if sha256(input) != *checksum {
            return Err(invalid.into());
        }
        input = &input[36..];
        let mut entries = BTreeMap::new();
        while let Some(&kind) = input.first() {
            if kind == 9 {
                if input.len() != 33 {
                    return Err(invalid.into());
                }
                break;
            }
            let (key, value) = read_entry(&mut input).ok_or(invalid)?;
            if entries.insert(key, value).is_some() {
                return Err(invalid.into());
            }
        }
        Ok(Self {
            entries,
            files: Vec::new(),
        })
    }

    pub(super) fn sources(&self) -> Vec<String> {
        self.files.clone()
    }

    pub(super) fn node_site(&mut self, declaration: u32) -> Option<Site> {
        let (path, range) = self.entries.get(&(0, u64::from(declaration)))?;
        let index = self
            .files
            .iter()
            .position(|file| file == path)
            .unwrap_or_else(|| {
                let index = self.files.len();
                self.files.push(path.clone());
                index
            });
        Some(Site {
            declaration: Some(declaration),
            source: Source {
                file: index as u32,
                start: range[0],
                end: range[1],
            },
            tokens: Vec::new(),
            contract_revision: None,
            instance: None,
        })
    }
}

fn take<'a>(input: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let out = input.get(..n)?;
    *input = &input[n..];
    Some(out)
}

fn public_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.split('/').any(|part| part.is_empty() || part == "..")
}

fn read_entry(input: &mut &[u8]) -> Option<((u8, u64), (String, [u32; 2]))> {
    let kind = take(input, 1)?[0];
    let id = u64::from_le_bytes(take(input, 8)?.try_into().ok()?);
    let len = u32::from_le_bytes(take(input, 4)?.try_into().ok()?) as usize;
    let path = core::str::from_utf8(take(input, len)?).ok()?.to_owned();
    let mut n = [0u32; 6];
    for value in &mut n {
        *value = u32::from_le_bytes(take(input, 4)?.try_into().ok()?);
    }
    if kind > 8
        || !public_path(&path)
        || n[0] > n[1]
        || n[2..].contains(&0)
        || (n[2], n[3]) > (n[4], n[5])
    {
        return None;
    }
    Some(((kind, id), (path, [n[0], n[1]])))
}

#[cfg(test)]
mod tests {
    use super::sha256;

    #[test]
    fn sha256_matches_standard_vector() {
        let digest = sha256(b"abc");
        let expected = [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ];
        assert_eq!(digest, expected);
    }
}
