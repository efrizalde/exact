//! Public activity bulletins (LLP 1231.000 D30).
use super::{super::worker::Action, Active, Event, Render, Service};
use serde_json::Value;
use std::sync::mpsc::{self, Sender};

type Position = (u64, u64);

#[derive(Clone, Copy)]
pub(super) struct Cursor {
    position: Position,
    ended: bool,
}

pub(super) struct Update {
    position: Position,
    state: Option<Value>,
}

pub(in crate::desktop) struct Reply {
    pub(super) kind: String,
    pub(super) result: Result<Option<Update>, ()>,
}

pub(super) struct Feed {
    input: Sender<Action>,
    pub(super) worker: Option<Sender<Option<Position>>>,
    pub(super) due: f64,
    retry: f64,
    pub(super) stale: bool,
    // Capture membership before the GET. A new window needs its own baseline.
    waiting: Vec<String>,
}

pub(super) fn parse(bytes: &[u8]) -> Result<Update, ()> {
    let mut doc: Value = serde_json::from_slice(bytes).map_err(|_| ())?;
    let object = doc.as_object_mut().ok_or(())?;
    let positive = |v: &Value| v.as_u64().filter(|n| *n > 0).ok_or(());
    let position = (
        positive(object.get("generation").ok_or(())?)?,
        positive(object.get("revision").ok_or(())?)?,
    );
    if object.len() != 3 {
        return Err(());
    }
    let state = match object.remove("state") {
        Some(value @ Value::Object(_)) => Some(value),
        None if object.get("end") == Some(&Value::Bool(true)) => None,
        _ => return Err(()),
    };
    Ok(Update { position, state })
}

fn get(
    agent: &ureq::Agent,
    endpoint: &str,
    cursor: Option<Position>,
) -> Result<Option<Update>, ()> {
    let url = match cursor {
        Some((generation, revision)) => {
            format!("{endpoint}?generation={generation}&after={revision}")
        }
        None => endpoint.to_owned(),
    };
    let mut response = agent
        .get(&url)
        .header("Accept", "application/json")
        .header("Accept-Encoding", "identity")
        .header("Cache-Control", "no-cache")
        .call()
        .map_err(|_| ())?;
    if response.status() == 204 && cursor.is_some() {
        return Ok(None);
    }
    if response.status() != 200
        || response
            .headers()
            .get_all("content-encoding")
            .iter()
            .any(|v| !v.as_bytes().eq_ignore_ascii_case(b"identity"))
    {
        return Err(());
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(8192)
        .read_to_vec()
        .map_err(|_| ())?;
    parse(&bytes).map(Some)
}

impl Feed {
    fn request(
        &mut self,
        kind: &str,
        endpoint: &str,
        after: Option<Position>,
    ) -> Result<(), String> {
        if self.worker.is_none() {
            let kind = kind.to_owned();
            let url = endpoint.to_owned();
            let input = self.input.clone();
            let (tx, rx) = mpsc::channel();
            std::thread::Builder::new()
                .name("activity".into())
                .spawn(move || {
                    let agent = crate::http_agent::agent();
                    for cursor in rx {
                        let result = get(&agent, &url, cursor);
                        let reply = Reply {
                            kind: kind.clone(),
                            result,
                        };
                        if input
                            .send(Action::Activity(Event::Bulletin(reply)))
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .map_err(|e| e.to_string())?;
            self.worker = Some(tx);
        }
        self.worker
            .as_ref()
            .unwrap()
            .send(after)
            .map_err(|_| "Activity worker stopped".into())
    }
}

impl Service {
    pub(in crate::desktop) fn subscribe(&mut self, input: Sender<Action>) {
        for entry in self.entries.values().filter(|e| e.publisher.is_some()) {
            self.feeds.insert(
                entry.kind.clone(),
                Feed {
                    input: input.clone(),
                    worker: None,
                    due: 0.,
                    retry: 1000.,
                    stale: false,
                    waiting: Vec::new(),
                },
            );
        }
    }

    pub(super) fn feed_deadline(&self) -> Option<f64> {
        self.feeds
            .iter()
            .filter(|(kind, f)| {
                f.waiting.is_empty()
                    && self
                        .active
                        .iter()
                        .any(|(id, a)| a.entry.kind == **kind && !self.pending.contains_key(id))
            })
            .map(|(_, f)| f.due)
            .reduce(f64::min)
    }

    pub(super) fn poll(&mut self, now: f64) -> Result<(), String> {
        for (kind, feed) in &mut self.feeds {
            if now < feed.due || !feed.waiting.is_empty() {
                continue;
            }
            let after = self
                .active
                .iter()
                .filter(|(id, a)| a.entry.kind == *kind && !self.pending.contains_key(*id))
                .map(|(id, a)| {
                    feed.waiting.push(id.clone());
                    a.cursor.map(|c| c.position)
                })
                .min();
            if let Some(cursor) = after {
                let endpoint = self.entries[kind].publisher.as_deref().unwrap();
                feed.request(kind, endpoint, cursor)?;
            }
        }
        Ok(())
    }

    pub(super) fn receive(&mut self, reply: Reply) -> Result<(), String> {
        let Some(feed) = self.feeds.get_mut(&reply.kind) else {
            return Ok(());
        };
        let waiting = std::mem::take(&mut feed.waiting);
        if !waiting
            .iter()
            .any(|id| self.active.contains_key(id) && !self.pending.contains_key(id))
        {
            return Ok(());
        }
        let now = self.origin.elapsed().as_secs_f64() * 1000.;
        let entry = &self.entries[&reply.kind];
        let checked = reply.result.and_then(|doc| {
            let Some(doc) = doc else { return Ok(None) };
            let state = doc
                .state
                .map(|json| {
                    let value = entry.replacement(&json).ok_or(())?;
                    let text = entry.encode(&value).map_err(|_| ())?;
                    Ok::<_, ()>((value, text))
                })
                .transpose()?;
            Ok(Some((doc.position, state)))
        });
        feed.stale = checked.is_err();
        feed.retry = if feed.stale {
            (feed.retry * 2.).min(30000.)
        } else {
            1000.
        };
        feed.due = now + feed.retry;
        let Ok(Some((position, state))) = checked else {
            return Ok(());
        };
        for id in waiting {
            let Some(active) = self.active.get_mut(&id) else {
                continue;
            };
            if self.pending.contains_key(&id)
                || active.cursor.is_some_and(|c| {
                    position <= c.position || (c.ended && position.0 == c.position.0)
                })
            {
                continue;
            }
            let cursor = Cursor {
                position,
                ended: state.is_none(),
            };
            let next = if let Some((value, text)) = &state {
                let entry = active.entry.clone();
                let clock = super::super::wall::Clock::new(&entry.plan)?;
                let Ok(render) = Render::new(&entry, value, clock) else {
                    continue;
                };
                Some(Active {
                    entry,
                    state: text.clone(),
                    render,
                    cursor: Some(cursor),
                })
            } else if active.cursor.is_none_or(|c| c.ended) {
                active.cursor = Some(cursor);
                continue;
            } else {
                None
            };
            self.stage(id, next, None);
        }
        Ok(())
    }
}
