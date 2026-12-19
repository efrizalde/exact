use super::*;
use exact_core::scene_delta::StringProperty;
use exact_core_plan::geometry_record;
use exact_plan::EventKind;

struct Selection<'a> {
    text: &'a str,
    replacement: Option<&'a str>,
    offsets: [u32; 2],
    direction: &'a str,
    notify: bool,
    rects: Vec<[f64; 4]>,
}

impl<'a> Selection<'a> {
    // Only the header is delimited. The remainder can contain any field text.
    fn decode(raw: &'a str, event: exact_scene::NativeEvent) -> Option<Self> {
        let (replacement, raw) = if event == exact_scene::NativeEvent::RangeReplacement {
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
        let notify = match words.next()? {
            "change" => true,
            "measure" => false,
            _ => return None,
        };
        if end < start || !matches!(direction, "forward" | "backward" | "none") {
            return None;
        }
        let mut rects = Vec::new();
        while let Some(x) = words.next() {
            let mut number = || words.next()?.parse::<f64>().ok();
            let rect = [x.parse().ok()?, number()?, number()?, number()?];
            if !rect.iter().all(|v| v.is_finite())
                || rect[2] < 0.
                || rect[3] <= 0.
                || rects.len() == 256
            {
                return None;
            }
            rects.push(rect);
        }
        Some(Self {
            text,
            replacement,
            offsets: [start, end],
            direction,
            notify,
            rects,
        })
    }

    fn bounds(&self) -> Option<[f64; 4]> {
        self.rects
            .iter()
            .copied()
            .reduce(|[x, y, w, h], [a, b, c, d]| {
                let (left, top) = (x.min(a), y.min(b));
                [
                    left,
                    top,
                    (x + w).max(a + c) - left,
                    (y + h).max(b + d) - top,
                ]
            })
    }

    fn payload(&self, field: bool) -> Value {
        let text = Value::str(self.text);
        if field {
            field_input(text, self.offsets, self.direction, self.replacement)
        } else {
            let [start, end] = self.offsets.map(|v| Value::Number(v.into()));
            let rects = self
                .rects
                .iter()
                .filter(|_| self.offsets[0] != self.offsets[1])
                .map(|r| geometry_record(Some(*r)))
                .collect();
            Value::record(vec![text, start, end, Value::list(rects)])
        }
    }
}

pub(super) fn field_input(
    text: Value,
    offsets: [u32; 2],
    direction: &str,
    replacement: Option<&str>,
) -> Value {
    let [start, end] = offsets.map(|v| Value::Number(v.into()));
    Value::record(vec![
        text,
        Value::Bool(false),
        start,
        end,
        Value::str(direction),
        Value::str(replacement.map_or("", |_| "insertReplacementText")),
        Value::Option(replacement.map(|data| Value::str(data).into())),
        Value::Bool(false),
        Value::Bool(false),
    ])
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn dispatch_selection(
        &mut self,
        target: Target,
        event: exact_scene::NativeEvent,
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
        let Some((kind @ (Kind::Field | Kind::Text), site)) =
            self.view.sites.site(session.core(), slot)
        else {
            return Verdict::Dropped;
        };
        let Some(sample) = Selection::decode(raw, event) else {
            return Verdict::AppRefused;
        };
        let replacing = sample.replacement.is_some();
        let field = kind == Kind::Field;
        let secure = field && self.is_secure_slot(session, slot, site);
        let [start, end] = sample.offsets;
        let length = sample.text.encode_utf16().count();
        if replacing && (!field || sample.notify || !sample.rects.is_empty())
            || secure && !replacing && (!sample.text.is_empty() || !sample.rects.is_empty())
            || (!secure || replacing) && field && end as usize > length
            || !field && (end - start) as usize != length
        {
            return Verdict::AppRefused;
        }
        let measurement = sample.bounds().and_then(|rect| {
            let row = session.reader().get(slot)?;
            let id = row.properties.owned(StringProperty::Id).ok()??;
            Some((id, sample.offsets, rect))
        });
        let session = self.session.as_mut().unwrap();
        if !session.observe_selection(revision, target.node, measurement) {
            return Verdict::Dropped;
        }
        if replacing {
            if session.handler(slot, EventKind::Input).is_none() {
                return Verdict::Accepted;
            }
            return self.deliver_control_event(
                slot,
                EventKind::Input,
                Value::str(sample.text),
                sample.payload(true),
                writes,
            );
        }
        let event = EventKind::Selectionchange;
        let Some(handler) = session.handler_row(slot, event).filter(|_| sample.notify) else {
            return Verdict::Accepted;
        };
        let wants_record = self.plan.action(handler.action).params.len > handler.args.len;
        self.deliver_action(
            slot,
            event,
            wants_record.then(|| sample.payload(field)),
            writes,
        )
    }
}
