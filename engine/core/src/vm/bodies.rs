//! Exact release body membership (LLP 1172.008.002 D1).
use alloc::{collections::BTreeSet, vec::Vec};

fn offset(data: &[u8]) -> Result<u32, &'static str> {
    u32::try_from(data.len()).map_err(|_| "linked body index exceeds 4 GiB")
}

fn key(wire: &[u8]) -> [u8; 16] {
    crate::sha256(wire)[..16].try_into().unwrap()
}

fn number(bytes: &mut &[u8]) -> usize {
    u32::from_le_bytes(bytes.split_off(..4).unwrap().try_into().unwrap()) as usize
}

pub struct Index {
    pub directory: Vec<[u32; 2]>,
    pub data: Vec<u8>,
    pub hashed: bool,
}

/// Equal-length bodies often vary only in one operand. Store that window
/// directly when it is no wider than a digest. Keep the common ends once.
pub fn encode(bodies: &BTreeSet<impl core::borrow::Borrow<[u8]>>) -> Result<Index, &'static str> {
    // A stable sort keeps the binary-search order within each length.
    let mut sorted: Vec<_> = bodies.iter().map(|body| body.borrow()).collect();
    sorted.sort_by_key(|w| w.len());
    let mut hashed = false;
    let mut directory = Vec::new();
    let mut data = Vec::new();
    for group in sorted.chunk_by(|a, b| a.len() == b.len()) {
        let first = group[0];
        directory.push([offset(first)?, offset(&data)?]);
        if group.len() == 1 {
            data.extend_from_slice(first);
            continue;
        }
        let mut lo = first.len();
        let mut hi = 0;
        for wire in &group[1..] {
            let mut pairs = first.iter().zip(*wire);
            lo = lo.min(pairs.position(|(a, b)| a != b).unwrap());
            hi = hi.max(first.iter().zip(*wire).rposition(|(a, b)| a != b).unwrap() + 1);
            if lo == 0 && hi == first.len() {
                break;
            }
        }
        let width = hi - lo;
        if width > 16 {
            let start = data.len();
            data.extend_from_slice(&u32::MAX.to_le_bytes());
            indexed(group, &mut data)?;
            // Both formats have an eight-byte header. Compare the actual payloads.
            let literal = (first.len() - width).saturating_add(width.saturating_mul(group.len()));
            if data.len() - start - 8 < literal {
                hashed = true;
                continue;
            }
            data.truncate(start);
        }
        data.extend_from_slice(&(lo as u32).to_le_bytes());
        data.extend_from_slice(&(hi as u32).to_le_bytes());
        data.extend_from_slice(&first[..lo]);
        data.extend_from_slice(&first[hi..]);
        for wire in group {
            data.extend_from_slice(&wire[lo..hi]);
        }
    }
    offset(&data)?;
    Ok(Index {
        directory,
        data,
        hashed,
    })
}

// A digest selects a row. Even a colliding candidate must match every byte.
// A row stores a template offset and the runs where it differs from that template.
fn indexed(group: &[&[u8]], data: &mut Vec<u8>) -> Result<(), &'static str> {
    let mut rows = Vec::with_capacity(group.len());
    data.extend_from_slice(
        &u32::try_from(group.len())
            .map_err(|_| "too many linked bodies")?
            .to_le_bytes(),
    );

    let mut template = &[][..];
    let mut base = 0u32;
    for &wire in group {
        let at = offset(data)?;
        data.extend_from_slice(&base.to_le_bytes());
        let mut i = 0;
        while i < template.len() {
            let same = wire[i..]
                .iter()
                .zip(&template[i..])
                .take_while(|(a, b)| a == b)
                .count();
            i += same;
            let diff = wire[i..]
                .iter()
                .zip(&template[i..])
                .take_while(|(a, b)| a != b)
                .count();
            put(data, same);
            put(data, diff);
            data.extend_from_slice(&wire[i..i + diff]);
            i += diff;
        }
        if template.is_empty() || data.len() - at as usize >= wire.len() / 2 {
            data.truncate(at as usize);
            base = at.checked_add(4).ok_or("linked body index exceeds 4 GiB")?;
            template = wire;
            data.extend_from_slice(&base.to_le_bytes());
            data.extend_from_slice(wire);
        }
        rows.push((key(wire), at));
    }
    rows.sort_unstable();
    for (_, at) in &rows {
        data.extend_from_slice(&at.to_le_bytes());
    }
    for (digest, _) in rows {
        data.extend_from_slice(&digest);
    }
    Ok(())
}

fn put(data: &mut Vec<u8>, n: usize) {
    if n < 255 {
        data.push(n as u8);
    } else {
        data.push(255);
        data.extend_from_slice(&(n as u32).to_le_bytes());
    }
}

fn size(bytes: &mut &[u8]) -> usize {
    match *bytes.split_off_first().unwrap() {
        255 => number(bytes),
        n => n as usize,
    }
}

fn matches(data: &[u8], at: usize, mut wire: &[u8]) -> bool {
    let mut row = &data[at..];
    let base = number(&mut row);
    let mut template = &data[base..][..wire.len()];
    if base == at + 4 {
        return template == wire;
    }
    while !wire.is_empty() {
        let same = size(&mut row);
        let diff = size(&mut row);
        if wire[..same] != template[..same]
            || &wire[same..same + diff] != row.split_off(..diff).unwrap()
        {
            return false;
        }
        wire = &wire[same + diff..];
        template = &template[same + diff..];
    }
    true
}

// All offsets and lengths come from the linked index. Only the wire is untrusted.
pub fn contains<const HASHED: bool>(groups: &[[u32; 2]], data: &[u8], wire: &[u8]) -> bool {
    let Ok(i) = groups.binary_search_by_key(&wire.len(), |g| g[0] as usize) else {
        return false;
    };
    let end = groups.get(i + 1).map_or(data.len(), |g| g[1] as usize);
    let mut bytes = &data[groups[i][1] as usize..end];
    if bytes.len() == wire.len() {
        return bytes == wire;
    }
    let lo = number(&mut bytes);
    if lo == u32::MAX as usize {
        if !HASHED {
            return false;
        }
        let count = number(&mut bytes);
        let (rows, keys) = bytes.split_at(bytes.len() - count * 16);
        let offsets = &rows[rows.len() - count * 4..];
        let (keys, _) = keys.as_chunks::<16>();
        let digest = key(wire);
        let first = keys.partition_point(|k| k < &digest);
        return keys[first..]
            .iter()
            .take_while(|k| **k == digest)
            .enumerate()
            .any(|(i, _)| {
                let at = number(&mut &offsets[(first + i) * 4..]);
                matches(data, at, wire)
            });
    }
    let hi = number(&mut bytes);
    if !wire.starts_with(bytes.split_off(..lo).unwrap())
        || !wire.ends_with(bytes.split_off(..wire.len() - hi).unwrap())
    {
        return false;
    }
    let width = hi - lo;

    let mut start = 0;
    let mut end = bytes.len() / width;
    while start < end {
        let mid = (start + end) / 2;
        match bytes[mid * width..][..width].cmp(&wire[lo..hi]) {
            core::cmp::Ordering::Less => start = mid + 1,
            core::cmp::Ordering::Greater => end = mid,
            core::cmp::Ordering::Equal => return true,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_operands_keep_literals_when_templates_would_grow_the_index() {
        let wires = [[1; 64], [2; 64], [3; 64]];
        let set = wires.iter().map(|w| w.as_slice()).collect();
        let Index {
            directory,
            data,
            hashed,
        } = encode(&set).unwrap();
        assert!(!hashed);
        assert!(
            data.len() <= core::mem::size_of_val(&wires) + 8,
            "{} bytes",
            data.len()
        );
        for wire in &wires {
            assert!(contains::<false>(&directory, &data, wire));
        }
        assert!(!contains::<false>(&directory, &data, &[4; 64]));
    }

    #[test]
    fn colliding_keys_still_require_the_entire_wire() {
        let mut wires = [[0; 1024]; 3];
        wires[1][0] = 1;
        wires[1][800] = 1;
        wires[2][300..600].fill(2);
        let set = wires.iter().map(|w| w.as_slice()).collect();
        let Index {
            directory,
            mut data,
            hashed,
        } = encode(&set).unwrap();
        assert!(hashed);
        let start = data.len() - wires.len() * 16;
        let mut foreign = wires[1];
        foreign[799] ^= 1;
        // Force one search range for every query, including the foreign wire.
        for wire in wires.iter().chain([&foreign]) {
            for digest in data[start..].chunks_exact_mut(16) {
                digest.copy_from_slice(&key(wire));
            }
            assert_eq!(
                contains::<true>(&directory, &data, wire),
                set.contains(wire.as_slice())
            );
        }
    }
}
