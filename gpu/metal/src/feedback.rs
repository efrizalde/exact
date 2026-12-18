//! A drawable can answer before commit, out of order, or after its slot was retired.
use super::*;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// At 120 Hz a display target can be five turns ahead of the sample.
/// Retain those receipts and three more for callback delivery.
pub(super) const LIMIT: usize = 8;
const HANDLER_WAIT: Duration = Duration::from_secs(2);

struct Entry {
    key: u64,
    submission: Option<(SubmissionId, u32)>,
    since: Instant,
    answer: Option<Presentation>,
}
struct Slots {
    next: u64,
    entries: VecDeque<Entry>,
    evictions: u64,
}
impl Default for Slots {
    fn default() -> Self {
        Self {
            next: 0,
            entries: VecDeque::with_capacity(LIMIT + 1),
            evictions: 0,
        }
    }
}
type Shared = Arc<Mutex<Slots>>;

/// During encoding one provisional slot can receive a callback. A failed
/// encode drops it. Only commit gives it a submission id.
pub(super) struct Ticket {
    shared: Shared,
    key: u64,
    committed: bool,
}
impl Ticket {
    pub fn callback(&self) -> impl Fn(Option<f64>) + Send + Sync + 'static {
        let slots = Arc::downgrade(&self.shared);
        let key = self.key;
        move |seconds| {
            let Some(shared) = slots.upgrade() else {
                return;
            };
            let mut slots = shared.lock().unwrap_or_else(|e| e.into_inner());
            let Some(index) = slots
                .entries
                .iter()
                .position(|p| p.key == key && p.answer.is_none())
            else {
                return;
            };
            let mut entry = slots.entries.remove(index).unwrap();
            let at = seconds
                .and_then(|s| Duration::try_from_secs_f64(s).ok())
                .and_then(|d| u64::try_from(d.as_nanos()).ok());
            entry.answer = Some(match at {
                Some(at) if at > 0 => Presentation::Presented { at },
                _ if seconds.is_none() => Presentation::NotReported,
                _ => Presentation::PresentSkipped,
            });
            // Ready entries follow callback order. Unanswered entries retain submission order.
            slots.entries.push_back(entry);
        }
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        let mut slots = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        slots
            .entries
            .retain(|p| p.key != self.key || p.submission.is_some());
    }
}

#[derive(Default)]
pub(super) struct Feedback(Option<Shared>);
impl Feedback {
    pub fn ticket(&mut self) -> Ticket {
        let shared = self.0.get_or_insert_default().clone();
        let mut slots = shared.lock().unwrap_or_else(|e| e.into_inner());
        let key = slots.next;
        slots.next = key.checked_add(1).expect("presentation sequence exhausted");
        slots.entries.push_back(Entry {
            key,
            submission: None,
            since: Instant::now(),
            answer: None,
        });
        drop(slots);
        Ticket {
            shared,
            key,
            committed: false,
        }
    }
    pub fn commit(
        &mut self,
        id: SubmissionId,
        generation: u32,
        mut ticket: Ticket,
        replies: &mut Vec<Reply>,
    ) {
        let mut slots = ticket.shared.lock().unwrap_or_else(|e| e.into_inner());
        slots
            .entries
            .iter_mut()
            .find(|p| p.key == ticket.key)
            .expect("encoding slot")
            .submission = Some((id, generation));
        ticket.committed = true;
        slots.collect(replies, false);
    }
    pub fn collect(&mut self, replies: &mut Vec<Reply>, closing: bool) {
        if let Some(shared) = &self.0 {
            shared
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .collect(replies, closing);
        }
    }
    pub fn evicted(&self) -> u64 {
        self.0
            .as_ref()
            .map_or(0, |s| s.lock().unwrap_or_else(|e| e.into_inner()).evictions)
    }
    pub fn has_pending(&self) -> bool {
        self.0.as_ref().is_some_and(|s| {
            !s.lock()
                .unwrap_or_else(|e| e.into_inner())
                .entries
                .is_empty()
        })
    }
    pub fn has_pending_submission(&self, id: SubmissionId) -> bool {
        self.0.as_ref().is_some_and(|s| {
            s.lock()
                .unwrap_or_else(|e| e.into_inner())
                .entries
                .iter()
                .any(|e| e.submission.is_some_and(|(sub, _)| sub == id))
        })
    }
    #[cfg(test)]
    pub fn capacity(&self) -> usize {
        self.0.as_ref().unwrap().lock().unwrap().entries.capacity()
    }
}
impl Slots {
    fn collect(&mut self, replies: &mut Vec<Reply>, closing: bool) {
        self.entries.retain(|p| {
            if let (Some((submission, generation)), Some(outcome)) = (p.submission, &p.answer) {
                replies.push(Reply {
                    submission,
                    generation,
                    body: ReplyBody::Presentation(outcome.clone()),
                });
                false
            } else {
                true
            }
        });
        while let Some(p) = self.entries.front() {
            let full = self.entries.len() > LIMIT;
            if !closing && !full && p.since.elapsed() < HANDLER_WAIT {
                break;
            }
            let (submission, generation) = p.submission.expect("committed picture");
            replies.push(Reply {
                submission,
                generation,
                body: ReplyBody::Presentation(Presentation::PresentSkipped),
            });
            self.evictions += u64::from(full);
            self.entries.pop_front();
        }
    }
}
