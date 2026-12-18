//! Offline image results for authored tests (LLP 1172.025.000).
use super::*;
use exact_core::scene_delta::{Text, TextNode};
use exact_core::SlotId;

type Source = (u32, Text);

#[derive(Clone, Default)]
pub(super) struct Images {
    epoch: Option<u64>,
    reported: BTreeMap<SlotId, Source>,
}

pub(super) fn configured(plan: &Plan) -> Option<Box<Images>> {
    let offline = std::env::var_os("EXACT_TEST_OFFLINE_IMAGES").is_some_and(|v| v == "1");
    (offline && plan.handlers.iter().any(|h| h.event == EventKind::Error)).then(Box::default)
}

fn source(reader: &exact_core_plan::paint::Reader<'_>, row: &TextNode) -> Option<Source> {
    let url = row.properties.string(StringProperty::ImageSource)?;
    let generation = reader
        .list_generation(row.id)
        .unwrap_or(row.mount_generation);
    Some((generation, url))
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    fn pending_images(&mut self) -> Option<Vec<(SlotId, Source)>> {
        let images = self.inspect.dev.as_mut()?.offline_images.as_mut()?;
        let session = self.session.as_ref()?;
        let reader = session.reader();
        if images.epoch == Some(reader.epoch()) {
            return None;
        }
        images.epoch = Some(reader.epoch());
        let style = session.style_reader();
        let mut mounted = BTreeMap::new();
        let mut pending = Vec::new();
        for (row, _) in reader.preorder(&self.view.sites.roots).flatten() {
            let Some(key) = source(&style, &row) else {
                continue;
            };
            if images.reported.get(&row.id) != Some(&key) {
                if session.handler(row.id, EventKind::Error).is_none()
                    || !matches!(row.image(|s| s), Ok(Some(image)) if image.kind == 0)
                {
                    continue;
                }
                pending.push((row.id, key.clone()));
            }
            mounted.insert(row.id, key);
        }
        images.reported = mounted;
        (!pending.is_empty()).then_some(pending)
    }

    pub(super) fn settle_offline_images(&mut self) {
        let Some(pending) = self.pending_images() else {
            return;
        };
        // Complete the projecting input at its original journal index so that
        // handler writes, issued requests and refusals stay with that input.
        let mut turn = self.log.turns.pop().expect("recorded projection");
        turn.verdict = self.report_images(pending, &mut turn.writes);
        let effects = self.work_events();
        turn.released.extend(effects.released);
        turn.cancelled.extend(effects.cancelled);
        turn.url.clone_from(&self.url);
        self.log.turns.push(turn);
    }

    fn report_images(
        &mut self,
        mut pending: Vec<(SlotId, Source)>,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        // Bound chains of fallbacks independently of the number of images in a list.
        for _ in 0..64 {
            for (id, expected) in pending {
                // An earlier handler can retire or replace a later image.
                let session = self.session.as_ref().expect("open test");
                let current = session
                    .reader()
                    .get(id)
                    .and_then(|row| source(&session.style_reader(), &row));
                if current != Some(expected) {
                    continue;
                }
                let verdict = self.deliver_action(
                    id,
                    EventKind::Error,
                    Some(exact_plan::Value::str("error")),
                    writes,
                );
                if verdict != Verdict::Accepted {
                    return verdict;
                }
            }
            let Some(next) = self.pending_images() else {
                return Verdict::Accepted;
            };
            pending = next;
        }
        let message = "Image fallback did not settle. Break the chain of remote error handlers.";
        self.log
            .refused
            .push((self.recorded(), refusal::Reason::Message(message.into())));
        Verdict::CommitRefused
    }
}
