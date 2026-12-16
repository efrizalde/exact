//! The showcase service only speaks over inherited pipes to its own window.
use exact_sdui_server::{compile_tex_to_wire, demo};
use std::io::{self, Read, Write};
use std::sync::Arc;
use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::Command,
    time::Duration,
};

const SECTIONS: [&str; 3] = ["overview", "finance", "study"];
const LIMIT: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy)]
pub enum Request {
    Section(u8),
    Refresh,
    Increment,
    Toggle,
}

impl Request {
    pub fn action(name: &str) -> Option<Self> {
        match name {
            "refresh_feed" => Some(Self::Refresh),
            "bump_counter" => Some(Self::Increment),
            "toggle_unknown" => Some(Self::Toggle),
            _ => None,
        }
    }
    fn byte(self) -> u8 {
        match self {
            Self::Section(id @ 0..=2) => id,
            Self::Section(_) => u8::MAX,
            Self::Refresh => 3,
            Self::Increment => 4,
            Self::Toggle => 5,
        }
    }
}

pub struct Leaves {
    pub loan: Arc<[u8]>,
    pub quiz: Arc<[u8]>,
    pub equation: Vec<u8>,
    pub diagram: Vec<u8>,
    pub labels: Vec<u8>,
}

#[derive(Default)]
struct Feed {
    revision: u32,
    section: usize,
    clicks: u32,
    unknown: bool,
}

impl Feed {
    fn update(&mut self, code: u8, skeleton: u64) -> io::Result<Vec<u8>> {
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or(io::ErrorKind::InvalidInput)?;
        match code {
            0..=2 => self.section = code as usize,
            3 => (),
            4 => self.clicks += 1,
            5 => self.unknown = !self.unknown,
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }
        Ok(demo::build_screen_x3rs_stream(
            SECTIONS[self.section],
            self.revision,
            self.clicks,
            self.unknown,
            (skeleton != 0).then_some(skeleton),
            self.revision.into(),
        ))
    }
}

pub(super) fn write_frame(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > LIMIT {
        return Err(io::ErrorKind::InvalidData.into());
    }
    out.write_all(&(bytes.len() as u32).to_le_bytes())?;
    out.write_all(bytes)
}

pub(super) fn read_frame(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if !(1..=LIMIT).contains(&len) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes)?;
    Ok(bytes)
}

pub fn serve() -> io::Result<()> {
    let mut out = io::stdout().lock();
    let mut input = io::stdin().lock();
    let flow = demo::demo_diagram();
    let labels = flow
        .encode_labels_wire()
        .map_err(|_| io::ErrorKind::InvalidData)?;
    let equation = compile_tex_to_wire(demo::MORTGAGE_TEX).map_err(io::Error::other)?;
    for frame in [
        demo::build_mortgage_x3wd(),
        demo::build_quiz_x3wd(),
        equation,
        flow.wire,
        labels,
    ] {
        write_frame(&mut out, &frame)?;
    }
    out.flush()?;
    let mut feed = Feed::default();
    let mut command = [0];
    while input.read(&mut command)? != 0 {
        let mut skeleton = [0; 8];
        input.read_exact(&mut skeleton)?;
        let data = feed.update(command[0], u64::from_le_bytes(skeleton))?;
        write_frame(&mut out, &data)?;
        out.flush()?;
    }
    Ok(())
}

type SendRequest<'a> = dyn FnMut(Request, u64) -> io::Result<Vec<u8>> + 'a;

pub(super) fn with_service(
    drive: impl FnOnce(Leaves, &mut SendRequest<'_>) -> io::Result<()>,
) -> io::Result<()> {
    connected("--frames", |mut tx, mut rx| {
        let leaves = Leaves {
            loan: read_frame(&mut rx)?.into(),
            quiz: read_frame(&mut rx)?.into(),
            equation: read_frame(&mut rx)?,
            diagram: read_frame(&mut rx)?,
            labels: read_frame(&mut rx)?,
        };
        drive(leaves, &mut |request, skeleton| {
            tx.write_all(&[request.byte()])?;
            tx.write_all(&skeleton.to_le_bytes())?;
            tx.flush()?;
            read_frame(&mut rx)
        })
    })
}

fn configure(socket: &UnixStream, timeout: Duration) -> io::Result<()> {
    socket.set_read_timeout(Some(timeout))?;
    socket.set_write_timeout(Some(timeout))
}

// Keep both directions private and bounded. A stalled child must not
// hold a pending engine reply or keep a closing window alive.
pub(super) fn connected(
    arg: &str,
    drive: impl FnOnce(UnixStream, UnixStream) -> io::Result<()>,
) -> io::Result<()> {
    let (client, peer) = UnixStream::pair()?;
    configure(&client, Duration::from_secs(4))?;
    let output = client.try_clone()?;
    let mut child = Command::new(std::env::current_exe()?)
        .arg(arg)
        .stdin(OwnedFd::from(peer.try_clone()?))
        .stdout(OwnedFd::from(peer))
        .spawn()?;
    let result = drive(output, client);
    if result.is_err() {
        let _ = child.kill();
    }
    let status = child.wait()?;
    result?;
    if !status.success() {
        return Err(io::Error::other("Private sample service stopped"));
    }
    Ok(())
}

#[test]
fn seeded_stream_updates_counter_and_rejects_unknown_commands_and_invalid_lengths() {
    use exact_core::sub_arena::SubArenaId;
    use exact_sdui_host::{RemoteRegion, WidgetHost};
    let manifest = demo::demo_manifest();
    let mut screen = RemoteRegion::new(
        SubArenaId(7),
        manifest.envelope_digest(),
        manifest.components.into_iter().map(|c| c.name),
        manifest.server_actions,
    );
    let mut host = WidgetHost::new(19);
    let mut feed = Feed::default();
    let data = feed.update(0, 0).unwrap();
    host.feed_screen(&mut screen, 1, &data).unwrap();
    host.acknowledge_committed_revision().unwrap();
    let delta = feed.update(4, screen.skeleton_id).unwrap();
    let text = host.feed_screen(&mut screen, 2, &delta).unwrap();
    assert!(text.iter().any(|s| s.contains("clicks: 1")), "{text:?}");
    assert!(feed.update(6, 0).is_err());
    assert!(read_frame(&mut &u32::MAX.to_le_bytes()[..]).is_err());
    assert!(read_frame(&mut &data[..3]).is_err());
}

#[test]
fn seeded_private_service_must_finish_the_frame_or_fail() {
    let (mut client, mut peer) = UnixStream::pair().unwrap();
    let timeout = Duration::from_millis(40);
    // Keep the peer open after announcing a frame that never arrives.

    configure(&client, timeout).unwrap();
    assert_eq!(client.read_timeout().unwrap(), Some(timeout));
    assert_eq!(client.write_timeout().unwrap(), Some(timeout));
    peer.write_all(&1u32.to_le_bytes()).unwrap();
    assert!(matches!(
        read_frame(&mut client).unwrap_err().kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    ));
}
