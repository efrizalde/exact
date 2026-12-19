use super::*;
use exact_core::scene_delta::StringProperty;
use exact_core_plan::{geometry_record, input_record};
use exact_scene::NativeEvent;

struct Selection<'a> {
    text: &'a str,
    replacement: Option<&'a str>,
    offsets: [u32; 2],
    direction: &'a str,
    kind: Option<EventKind>,
    bounds: Option<[f64; 4]>,
    fragments: Vec<Value>,
}

impl<'a> Selection<'a> {
    fn decode(raw: &'a str, event: NativeEvent, field: bool, secure: bool) -> Option<Self> {
        // Only the header is delimited. Both strings can contain newlines.
        let replacing = event == NativeEvent::RangeReplacement;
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
        let kind = match (replacing, words.next()?) {
            (true, "measure") if field => Some(EventKind::Input),
            (false, "change") => Some(EventKind::Selectionchange),
            (false, "measure") => None,
            _ => return None,
        };
        let len = text.encode_utf16().count();
        if end < start
            || !matches!(direction, "forward" | "backward" | "none")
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
            if !field && kind.is_some() && start != end {
                fragments.push(geometry_record(Some(rect)));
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
            kind,
            bounds,
            fragments,
        })
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn dispatch_selection(
        &mut self,
        target: Target,
        event: NativeEvent,
        revision: u64,
        raw: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        if target.revision != self.view.scene.snapshot().header.revision {
            return Verdict::Dropped;
        }
        let Some(slot) = self.live_native_slot(target, true) else {
            return Verdict::Dropped;
        };
        let session = self.session.as_ref().expect("mounted selection");
        let (field, secure) = match self.view.sites.site(session.core(), slot) {
            Some((Kind::Field, site)) => (true, self.is_secure_slot(session, slot, site)),
            Some((Kind::Text, _)) => (false, false),
            _ => return Verdict::Dropped,
        };
        let Some(sample) = Selection::decode(raw, event, field, secure) else {
            return Verdict::AppRefused;
        };
        let measurement = sample.bounds.and_then(|rect| {
            let row = session.reader().get(slot)?;
            let id = row.properties.owned(StringProperty::Id).ok()??;
            Some((id, sample.offsets, rect))
        });
        let session = self.session.as_mut().unwrap();
        if !session.observe_selection(revision, target.node, measurement) {
            return Verdict::Dropped;
        }
        let Some(kind) = sample.kind.filter(|&k| session.handler(slot, k).is_some()) else {
            return Verdict::Accepted;
        };
        let value = Value::str(sample.text);
        let record = if field {
            let input = sample.replacement.map_or("", |_| "insertReplacementText");
            input_record(
                &value,
                false,
                sample.offsets.map(|n| n as usize),
                sample.direction,
                input,
                sample.replacement,
            )
        } else {
            let [start, end] = sample.offsets.map(|v| Value::Number(v.into()));
            let fragments = Value::list(sample.fragments);
            Value::record(vec![value.clone(), start, end, fragments])
        };
        if kind == EventKind::Input {
            self.deliver_action_args(slot, kind, &[value, record], writes)
        } else {
            self.deliver_action_args(slot, kind, &[record], writes)
        }
    }
}
