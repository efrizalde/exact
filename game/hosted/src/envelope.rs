use crate::{command, refusal, session_refusal, DeviceEvent, HostedWorld};
use exact_game_host::{HostTime, InputQueue, Message, Origin, Refusal, WallTime};
use exact_game_session::{
    core::data::{Reader, Writer},
    PlayerSettings,
};

const MAGIC: &[u8] = b"EXACT3HW\x02";

fn malformed() -> Refusal {
    refusal("invalid hosted save envelope; keep the original aside and start fresh")
}

pub(super) fn write(
    mark: WallTime,
    returning: Option<u64>,
    origin: Origin,
    focused: bool,
    sections: [&[u8]; 4],
) -> Result<Vec<u8>, Refusal> {
    if sections
        .iter()
        .any(|section| u32::try_from(section.len()).is_err())
    {
        return Err(refusal(
            "save section is too large; reduce saved state or content",
        ));
    }
    let mut out = Writer::new();
    out.raw(MAGIC);
    out.u64(mark.0);
    out.u64(returning.unwrap_or(0));
    out.u8(match origin {
        Origin::Device => 0,
        Origin::Wake => 1,
        Origin::Tool => 2,
        Origin::App => 3,
    });
    out.u8(u8::from(focused));
    for section in sections {
        out.bytes(section);
    }
    Ok(out.into_bytes())
}

impl HostedWorld {
    /// Restore a newly constructed world before its first view. On refusal
    /// keep the original bytes and discard this mount (LLP 1187.000 A14).
    pub fn load_on_mount(&mut self, bytes: &[u8], now: WallTime) -> Result<(), Refusal> {
        let mut read = Reader::new(bytes.strip_prefix(MAGIC).ok_or_else(malformed)?);
        let mark = read.u64().map_err(|_| malformed())?;
        let returning = read.u64().map_err(|_| malformed())?;
        let origin = match read.u8().map_err(|_| malformed())? {
            0 => Origin::Device,
            1 => Origin::Wake,
            2 => Origin::Tool,
            3 => Origin::App,
            _ => return Err(malformed()),
        };
        let focused = match read.u8().map_err(|_| malformed())? {
            0 => false,
            1 => true,
            _ => return Err(malformed()),
        };
        let sim = read.bytes().map_err(|_| malformed())?;
        let settings = PlayerSettings::decode(read.bytes().map_err(|_| malformed())?)
            .map_err(session_refusal)?;
        let pending = read.bytes().map_err(|_| malformed())?;
        let queue = InputQueue::<DeviceEvent>::restore(pending)?;
        self.check_posts(pending)?;
        let record = self
            .publications
            .read_snapshot(read.bytes().map_err(|_| malformed())?)?;
        read.finish().map_err(|_| malformed())?;
        self.session.load(sim).map_err(session_refusal)?;
        self.session
            .restore_settings(settings)
            .map_err(session_refusal)?;
        self.session.resume_live().map_err(session_refusal)?;
        if !focused {
            self.session
                .device(DeviceEvent::Focus(false))
                .map_err(session_refusal)?;
        }
        if !self.session.reading() {
            self.session.discard_confirmed().map_err(session_refusal)?;
        }
        #[cfg(all(debug_assertions, feature = "dev-observer"))]
        self.dev.restored(queue.occupancy().entries);
        self.queue = queue;
        self.pending_haptics.clear();
        self.focused = focused;
        self.least_origin = origin;
        self.returning = Some(returning.saturating_add(now.0.saturating_sub(mark)));
        self.publications.restore(record);
        Ok(())
    }

    /// Every saved post, an empty one included, is one this world's handler
    /// takes, or the envelope is set aside before anything is loaded. A scratch
    /// copy of the queue hands them over in order as the first tick would.
    fn check_posts(&self, pending: &[u8]) -> Result<(), Refusal> {
        let post = self.post;
        let mut scratch = InputQueue::<DeviceEvent>::restore(pending)?;
        let check = |_, batch: &[(HostTime, Message<DeviceEvent>)]| {
            batch.iter().try_for_each(|(_, message)| match message {
                Message::Post(text) => command(post, text).map(drop),
                _ => Ok(()),
            })
        };
        scratch
            .run(HostTime(0), self.hz, 1, check)
            .map_err(|failed| failed.why)?;
        Ok(())
    }
}
