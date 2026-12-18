//! Wasm adapter for the inert reader and the optional source editor.
use std::cell::RefCell;
thread_local! {
    static INPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}
#[no_mangle]
pub extern "C" fn prepare(size: usize) -> *mut u8 {
    if size > if cfg!(editor) { 131072 } else { 16384 } {
        return std::ptr::null_mut();
    }
    INPUT.with_borrow_mut(|input| {
        input.resize(size, 0);
        input.as_mut_ptr()
    })
}
#[no_mangle]
pub extern "C" fn parse(#[cfg(editor)] links: u32) -> *const u8 {
    #[cfg(not(editor))]
    let links = 0;
    OUTPUT.with_borrow_mut(|out| {
        INPUT.with_borrow(|input| {
            out.clear();
            let Ok(text) = std::str::from_utf8(input) else {
                return std::ptr::null();
            };
            if links == 0
                && text.contains('[')
                && !exact_markdown::style(text, None).links.is_empty()
            {
                return std::ptr::null();
            }
            let pieces = exact_markdown::pieces(text);
            if pieces.len() > 512
                || pieces.iter().any(|p| {
                    p.atom.is_some()
                        || links == 0
                            && (!p.href.is_empty() || p.role == exact_markdown::Role::Link)
                })
            {
                return std::ptr::null();
            }
            for p in pieces {
                out.push(p.italic as u8 | (p.mono as u8) << 1 | (p.strike as u8) << 2);
                out.extend_from_slice(&p.weight.to_le_bytes());
                out.extend_from_slice(&p.scale.to_le_bytes());
                out.extend_from_slice(&(p.text.len() as u32).to_le_bytes());
                #[cfg(editor)]
                {
                    out.extend_from_slice(&p.source.map_or(u32::MAX, |r| r.start).to_le_bytes());
                    out.extend_from_slice(&p.source.map_or(u32::MAX, |r| r.end).to_le_bytes());
                    if links == 2 {
                        let href = if p.role == exact_markdown::Role::Link {
                            p.href.as_str()
                        } else {
                            ""
                        };
                        out.extend_from_slice(&(href.len() as u32).to_le_bytes());
                        out.extend_from_slice(href.as_bytes());
                    }
                }
                out.extend_from_slice(p.text.as_bytes());
            }
            out.as_ptr()
        })
    })
}
#[no_mangle]
pub extern "C" fn size() -> usize {
    OUTPUT.with_borrow(Vec::len)
}

// The input buffer holds source, command and argument in UTF-8. Selection
// and replacement offsets use the browser's UTF-16 units.
#[cfg(editor)]
#[no_mangle]
pub extern "C" fn edit(start: u32, end: u32, split: usize, argument: usize) -> *const u8 {
    INPUT.with_borrow(|bytes| {
        let Ok(data) = std::str::from_utf8(bytes) else {
            return std::ptr::null();
        };
        let (Some(source), Some(name), Some(arg)) = (
            data.get(..split),
            data.get(split..argument),
            data.get(argument..),
        ) else {
            return std::ptr::null();
        };
        let range = exact_markdown::Range { start, end };
        let result = if name == "projection" {
            let styled = exact_markdown::style(source, None);
            let mut pairs: Vec<_> = styled
                .delimiters
                .iter()
                .copied()
                .chain(styled.links.iter().map(|link| (link.open, link.close)))
                .map(|(a, b)| [a.start, a.end, b.start, b.end])
                .collect();
            pairs.sort_unstable_by_key(|p| p[3] - p[0]);
            format!("[{},{pairs:?}]", exact_markdown::wire::styled(&styled))
        } else if name.is_empty() {
            exact_markdown::wire::selection(source, range)
        } else {
            exact_markdown::wire::edit(source, range, name, arg)
        };
        OUTPUT.with_borrow_mut(|out| {
            *out = result.into_bytes();
            out.as_ptr()
        })
    })
}

// Table cells and the surrounding prose borrow slices of the source. Emit
// their UTF-16 ranges so the client can use the same reader for each one.
#[cfg(editor)]
#[no_mangle]
pub extern "C" fn tables() -> *const u8 {
    use exact_markdown::Segment;
    INPUT.with_borrow(|bytes| {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return std::ptr::null();
        };
        let parts = exact_markdown::table_segments(text);
        if !parts.iter().any(|p| matches!(p, Segment::Table { .. })) {
            return std::ptr::null();
        }
        let mut offset = 0;
        let mut units = 0u32;
        let mut range = |s: &str| {
            let at = s.as_ptr() as usize - text.as_ptr() as usize;
            units += text[offset..at].encode_utf16().count() as u32;
            let start = units;
            units += s.encode_utf16().count() as u32;
            offset = at + s.len();
            [start, units]
        };
        let mut ranges = Vec::new();
        for p in parts {
            match p {
                Segment::Text(s) => {
                    ranges.push(0u32);
                    ranges.extend(range(s));
                }
                Segment::Table { rows } => {
                    ranges.push(rows.len() as u32);
                    for row in rows {
                        ranges.push(row.len() as u32);
                        for cell in row {
                            ranges.extend(range(cell));
                        }
                    }
                }
                _ => return std::ptr::null(),
            }
        }
        OUTPUT.with_borrow_mut(|out| {
            out.clear();
            out.extend(ranges.iter().flat_map(|n| n.to_le_bytes()));
            out.as_ptr()
        })
    })
}
