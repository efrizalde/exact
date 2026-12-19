//! Field and document selection on the native event wire (LLP 1258.001 D3.1).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum RangeMode {
    None,
    Forward,
    Backward,
}

impl RangeMode {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "none" => Some(Self::None),
            "forward" => Some(Self::Forward),
            "backward" => Some(Self::Backward),
            _ => None,
        }
    }
}

/// Borrow the text and replacement from one record. Construct document
/// fragments directly in the consumer's format while computing their union.
pub struct SelectionPayload<'a, Fragment> {
    pub text: &'a str,
    pub replacement: Option<&'a str>,
    pub offsets: [u32; 2],
    pub direction: &'a str,
    pub changed: bool,
    pub bounds: Option<[f64; 4]>,
    pub fragments: Vec<Fragment>,
}

impl<'a, Fragment> SelectionPayload<'a, Fragment> {
    pub fn decode(
        raw: &'a str,
        replacing: bool,
        field: bool,
        secure: bool,
        fragment: impl Fn([f64; 4]) -> Fragment,
    ) -> Option<Self> {
        // Only the header is delimited. Both strings can contain newlines.
        let (replacement, raw) = if replacing {
            let (size, text) = raw.split_once('\n')?;
            let (data, record) = text.split_at_checked(size.parse().ok()?)?;
            (Some(data), record)
        } else {
            (None, raw)
        };
        let (header, text) = raw.split_once('\n')?;
        let mut words = header.split_ascii_whitespace();
        let start = words.next()?.parse::<u32>().ok()?;
        let end = words.next()?.parse::<u32>().ok()?;
        let direction = words.next()?;
        RangeMode::parse(direction)?;
        let changed = match (replacing, words.next()?) {
            (true, "measure") if field => true,
            (false, "change") => true,
            (false, "measure") => false,
            _ => return None,
        };
        let len = text.encode_utf16().count();
        if end < start
            || secure && !replacing && !text.is_empty()
            || field && (!secure || replacing) && end as usize > len
            || !field && (end - start) as usize != len
        {
            return None;
        }
        let mut bounds: Option<[f64; 4]> = None;
        let mut fragments = Vec::new();
        for index in 0.. {
            let Some(x) = words.next() else { break };
            let mut number = || words.next()?.parse::<f64>().ok();
            let rect @ [x, y, w, h] = [x.parse().ok()?, number()?, number()?, number()?];
            if secure || replacing || index == 256 {
                return None;
            }
            if w < 0. || h <= 0. || !rect.iter().all(|v| v.is_finite()) {
                return None;
            }
            if !field && changed && start != end {
                fragments.push(fragment(rect));
            }
            bounds = Some(bounds.map_or(rect, |[a, b, c, d]| {
                let (left, top) = (x.min(a), y.min(b));
                let right = (x + w).max(a + c);
                let bottom = (y + h).max(b + d);
                [left, top, right - left, bottom - top]
            }));
        }
        Some(Self {
            text,
            replacement,
            offsets: [start, end],
            direction,
            changed,
            bounds,
            fragments,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_rectangles_are_bounded_and_keep_document_order() {
        let read = |raw| SelectionPayload::decode(raw, false, false, false, |r| r);
        let sample = read("1 3 forward change 4 2 3 5 0 7 2 2\n🌊").unwrap();
        assert_eq!(sample.bounds, Some([0., 2., 7., 7.]));
        assert_eq!(sample.fragments, [[4., 2., 3., 5.], [0., 7., 2., 2.]]);
        for raw in [
            "1 2 forward change\n🌊",
            "1 3 left change\n🌊",
            "1 3 forward change NaN 0 1 1\n🌊",
            "1 3 forward change 0 0 1\n🌊",
        ] {
            assert!(read(raw).is_none());
        }
        let many = format!("1 3 none change{}\n🌊", " 0 0 1 1".repeat(257));
        assert!(read(&many).is_none());
    }

    #[test]
    fn secure_selection_discloses_neither_text_nor_rectangles() {
        let read = |raw| SelectionPayload::decode(raw, false, true, true, |r| r);
        assert!(read("1 3 none change\n").is_some());
        assert!(read("1 3 none change\nabc").is_none());
        assert!(read("1 3 none change 0 0 1 1\n").is_none());
    }
}
