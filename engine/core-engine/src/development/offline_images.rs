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
    /// Enable simulated failures for this authored test before it opens the app.
    pub fn test_offline_images(&mut self) {
        let Some(dev) = self.inspect.dev.as_mut().filter(|dev| dev.authored) else {
            return;
        };
        let handlers = &self.plan.handlers;
        if handlers.iter().any(|h| h.event == EventKind::Error) {
            dev.offline_images.get_or_insert_default();
        }
    }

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

    pub(super) fn settle_offline_images(
        &mut self,
        writes: &mut Vec<Write>,
        rounds: &mut usize,
    ) -> Verdict {
        // A resize can mount another image. Count fallback rounds across the whole turn.
        while let Some(pending) = self.pending_images() {
            if *rounds == 64 {
                let message =
                    "Image fallback did not settle. Break the chain of remote error handlers.";
                self.log
                    .refused
                    .push((self.recorded(), refusal::Reason::Message(message.into())));
                return Verdict::CommitRefused;
            }
            *rounds += 1;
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
        }
        Verdict::Accepted
    }
}
