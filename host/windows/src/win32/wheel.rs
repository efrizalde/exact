//! Sample queued wheel motion against a single displayed frame (LLP 1197 D1).
use crate::{position, Display, Input, Message};

impl Display {
    /// Consume at most 64 turns. Keep the first different message, including
    /// the identity it had before presenting the scroll.
    pub fn sample(
        &mut self,
        mut event: Message,
        pending: &mut Option<Message>,
        mut poll: impl FnMut() -> Option<Message>,
    ) -> Result<Message, String> {
        let Some(Input::Wheel(x, y, dy)) = self.view.accept(&event) else {
            return Ok(event);
        };
        if self.host.stale() || self.host.deadline().is_some() {
            return Ok(event);
        }
        let more = std::iter::from_fn(|| {
            let next = poll()?;
            match self.view.accept(&next) {
                Some(Input::Wheel(u, v, d))
                    if (x, y) == (u, v) && d.signum() == dy.signum() && d != 0. =>
                {
                    Some(d)
                }
                _ => {
                    *pending = Some(next);
                    None
                }
            }
        });
        let (x, y) = position(&self.host, Some(&self.view), x, y);
        self.host.wheel_series(x, y, dy, more.take(63))?;
        self.view.sampled = self.host.stale();
        event.input = Input::Tick;
        Ok(event)
    }
}
