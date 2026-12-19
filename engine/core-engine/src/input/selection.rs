use super::*;
use exact_core::scene_delta::StringProperty;
use exact_core_plan::{geometry_record, input_record};
use exact_scene::selection_payload::SelectionPayload;

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    pub(super) fn dispatch_selection(
        &mut self,
        target: Target,
        kind: EventKind,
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
        let Some(sample) =
            SelectionPayload::decode(raw, kind == EventKind::Input, field, secure, |rect| {
                geometry_record(Some(rect))
            })
        else {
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
        if !sample.changed || session.handler(slot, kind).is_none() {
            return Verdict::Accepted;
        }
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
