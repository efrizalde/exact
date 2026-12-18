//! The host and engine boundary (LLP 1172.005 E4, E11, E12).
#![cfg_attr(exact_core_no_std, no_std)]
#![forbid(unsafe_code)]
extern crate alloc;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use alloc::{
    borrow::ToOwned,
    boxed::Box,
    format,
    string::{String, ToString},
    vec,
    vec::Vec,
};
#[doc(hidden)]
pub mod reply_authority;

use core::num::NonZeroU64;
pub use exact_location::{location_of, Refusal};
pub use exact_model::{
    CapabilityInfo, Class, InstanceKey, Kind, Life, Owner, OwnerId, OwnerKind, Recovery, Source,
    Ticket, Verdict,
};
pub use exact_scene::text::{Measurement, StyledPlatform};
pub use exact_scene::{Acknowledgement, Metrics, Observation, Observed, Phase, Revision};
use serde::{Deserialize, Serialize};

/// A completed report carries the actual resting offset. Only intermediate
/// changes may be coalesced across frames by the engine worker.
pub fn scroll_observation(
    session: u64,
    generation: u32,
    target: exact_scene::Target,
    offset: f64,
    maximum: f64,
    completed: bool,
) -> (Observation, Vec<u8>) {
    // Keep the native range and its position in the same coalesced observation.
    let value = format!("{offset}/{maximum}").into_bytes();
    let record = Observation {
        session,
        generation,
        revision: target.revision,
        node: target.node,
        node_generation: target.generation,
        kind: Observed::Scroll as u32,
        phase: if completed {
            Phase::Completed
        } else {
            Phase::Changed
        } as u32,
        value_count: value.len() as u32,
        ..Observation::default()
    };
    (record, value)
}

/// A host's answer to a list's placement request, or with sequence 0 the input
/// epoch a gesture began (LLP 1172.002.001 D2). `applied` is the run's total the
/// host has applied, and `offset` its observed position.
#[cfg(exact_native)]
#[allow(clippy::too_many_arguments)]
pub fn placement_observation(
    session: u64,
    generation: u32,
    target: exact_scene::Target,
    [sequence, epoch, run]: [u32; 3],
    applied: f64,
    offset: f64,
    cancelled: bool,
) -> (Observation, Vec<u8>) {
    let value = format!(
        "{sequence} {epoch} {run} {applied} {offset} {}",
        u8::from(cancelled)
    )
    .into_bytes();
    let record = Observation {
        session,
        generation,
        revision: target.revision,
        node: target.node,
        node_generation: target.generation,
        kind: Observed::Placement as u32,
        phase: Phase::Completed as u32,
        value_count: value.len() as u32,
        ..Observation::default()
    };
    (record, value)
}

/// Slice and validate the UTF-8 text payload addressed by a scene [`Observation`].
#[inline(always)]
pub fn observation_text(record: Observation, value: &[u8]) -> Result<&str, Verdict> {
    value
        .get(record.value_offset as usize..)
        .and_then(|v| v.get(..record.value_count as usize))
        .and_then(|v| core::str::from_utf8(v).ok())
        .ok_or(Verdict::Dropped)
}
/// Viewport and body font size, in points.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub width: f32,
    pub height: f32,
    pub font: f32,
}
/// Default phone viewport used by hostless tests and cost harnesses.
pub const DEFAULT_VIEWPORT: Viewport = Viewport {
    width: 390.,
    height: 844.,
    font: 17.,
};
/// What only the platform can answer, asked synchronously during layout and only within a
/// call the host made.
pub trait Platform {
    /// The size of `text` in the platform's body font at `size` points. `width` is the widest a
    /// line may be: infinite means unwrapped, and `0.0` wraps at every opportunity.
    fn measure(&self, text: &str, size: f32, width: f32) -> Metrics;
}
pub type Node = u32;
/// Maximum UTF-8 bytes in a posted native keyboard record.
#[cfg(exact_native)]
pub const MAX_NATIVE_KEY_BYTES: usize = 256;

/// Commit-drained outbound window intent emitted by a session (`LLP 1212.000` D3/D4).
/// Never stored in `scene/tables/scene.json` so whole-snapshot replay cannot double-fire it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowIntent {
    /// Request opening or focusing a window at canonical `url`.
    Open {
        url: String,
        target_id: Option<String>,
        reuse: bool,
        issued_epoch: u64,
    },
    /// Internal-only close request (emitted on secondary guarded windows when auth-fence fires).
    Close { force: bool, issued_epoch: u64 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Event {
    #[cfg(exact_native)]
    Native {
        target: exact_scene::Target,
        kind: exact_scene::NativeEvent,
        request: u64,
        value: String,
    },
    Press {
        node: Node,
    },
    Text {
        node: Node,
        text: String,
    },
    Back,
    /// Atomically dismiss the modal group rooted at `modal_root_visit` (`LLP 1212.000` D3).
    DismissModal {
        modal_root_visit: u64,
    },
    /// Scroll the addressed container; `position` is filled in the turn record.
    Scroll {
        node: Node,
        motion: ScrollMotion,
        position: Option<ScrollPosition>,
    },
    /// Trusted development input: move the seek clock by this interval or to its next
    /// deadline. A host that selects captured arms with [`Deadlines::armed_deadline`] cannot
    /// post this command on a live clock. Legacy live carriers can post intervals only.
    Clock {
        by_ms: Option<f64>,
    },
    /// What the platform did (LLP 1172.023.000 §5), posted like any input. The record's value
    /// range indexes `value`. One whose node or generation its revision no longer holds is
    /// recorded and writes nothing.
    Observed {
        record: Observation,
        value: Vec<u8>,
    },
    /// Compatibility input from a caller already bound to the current construction.
    /// A `Press` or `Text` aimed at a node as `revision` showed it (R14). It runs only if that
    /// identity was shown and the node still exists at that generation, is uncovered and takes
    /// input when dispatched; otherwise `Dropped`, with no handler and no write.
    Shown {
        revision: u64,
        generation: u32,
        input: Box<Event>,
    },
    /// A native field's Return, posted through `ShownInputs::post_shown` with the
    /// displayed target. Earlier text events in that queue apply before the handler.
    #[cfg(exact_native)]
    Submit {
        target: exact_scene::Target,
    },
    /// An authored Enter on a single-line field with a submit handler.
    Enter {
        node: Node,
    },
    /// An authored context gesture on the current test surface.
    ContextMenu {
        node: Node,
    },
    /// A resting keyboard measurement in an authored test, or release the override.
    KeyboardHeight {
        points: Option<f32>,
    },
    /// An authored file selection in the native metadata format. None cancels the picker.
    #[cfg(not(exact_core_no_std))]
    Pick {
        node: Node,
        wire: Option<String>,
    },
    /// A field action from a terminal presenter, addressed through post_shown.
    Field {
        node: Node,
        action: FieldAction,
    },
    /// Plain text supplied by an authored test for insertion at the end of a field.
    Paste {
        node: Node,
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum FieldAction {
    Focus,
    Change(String),
    Blur,
    Submit,
    Control(ControlEdit),
    Choose(Box<FieldChoice>),
    Files(Box<FileSelection>),
    Dialog(Box<DialogInput>),
    /// A pointer crossing on a shown control, including a non-pressable group.
    Hover(bool),
}

/// A displayed command button, or a dismissal request addressed to the
/// dialog itself when there is no button. The worker retains the visit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogInput {
    pub command: Option<String>,
    pub name: String,
    pub dialog: Node,
    pub generation: u32,
    pub top: Option<String>,
}

/// A shown file field's constraints and the session's Picked metadata.
/// Only the presenting window can resolve the handles in this record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSelection {
    pub accept: String,
    pub multiple: bool,
    pub wire: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ControlEdit {
    Toggle,
    Adjust { value: f64, commit: bool },
}

/// The displayed option. Equal titles or values need not identify the same child.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChoice {
    pub node: Node,
    pub generation: u32,
    pub title: String,
    pub value: String,
    pub enabled: bool,
}

/// Milliseconds on the session clock at input admission.
#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(try_from = "ArrivalRecord", into = "ArrivalRecord")]
pub struct Arrival {
    // Finite readings have nonzero complemented bits, leaving room for Option's tag.
    ingress_bits: NonZeroU64,
    observed_ms: f64,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum ArrivalRecord {
    Ingress(f64),
    Observed { ingress_ms: f64, observed_ms: f64 },
}

impl Arrival {
    pub fn ms(self) -> f64 {
        f64::from_bits(!self.ingress_bits.get())
    }

    #[doc(hidden)]
    pub fn observed_ms(self) -> Option<f64> {
        (!self.observed_ms.is_nan()).then_some(self.observed_ms)
    }

    #[doc(hidden)]
    pub fn with_observation(mut self, observed_ms: f64) -> Result<Self, &'static str> {
        Self::try_from(observed_ms)?;
        self.observed_ms = observed_ms;
        Ok(self)
    }
}

impl core::fmt::Debug for Arrival {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Arrival")
            .field("ingress_ms", &self.ms())
            .field("observed_ms", &self.observed_ms())
            .finish()
    }
}

impl PartialEq for Arrival {
    fn eq(&self, other: &Self) -> bool {
        self.ms() == other.ms() && self.observed_ms() == other.observed_ms()
    }
}

impl Eq for Arrival {}

impl TryFrom<f64> for Arrival {
    type Error = &'static str;

    fn try_from(ms: f64) -> Result<Self, Self::Error> {
        if ms.is_finite() && ms >= 0. {
            Ok(Self {
                ingress_bits: NonZeroU64::new(!ms.to_bits()).expect("finite arrival"),
                observed_ms: f64::NAN,
            })
        } else {
            Err("supply a finite reading on the session clock")
        }
    }
}

impl TryFrom<ArrivalRecord> for Arrival {
    type Error = &'static str;

    fn try_from(record: ArrivalRecord) -> Result<Self, Self::Error> {
        match record {
            ArrivalRecord::Ingress(ms) => Self::try_from(ms),
            ArrivalRecord::Observed {
                ingress_ms,
                observed_ms,
            } => Self::try_from(ingress_ms)?.with_observation(observed_ms),
        }
    }
}

impl From<Arrival> for ArrivalRecord {
    fn from(arrival: Arrival) -> Self {
        match arrival.observed_ms() {
            Some(observed_ms) => Self::Observed {
                ingress_ms: arrival.ms(),
                observed_ms,
            },
            None => Self::Ingress(arrival.ms()),
        }
    }
}

impl From<Arrival> for f64 {
    fn from(arrival: Arrival) -> Self {
        arrival.ms()
    }
}

/// The main-axis movement of a scroll container, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ScrollMotion {
    Start,
    End,
    By(f64),
    Offset(f64),
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScrollPosition {
    pub offset: f64,
    pub maximum: f64,
}
/// Each synchronous question drains earlier posted input in order (LLP 1172.005 E4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Question {
    Find {
        test_id: String,
    },
    Text {
        node: Node,
    },
    Site {
        node: Node,
    },
    Sources,
    /// Set a design token, swap the plan in place, and return the changed lines.
    SetToken {
        name: String,
        value: String,
    },
    /// The session's committed wake result (LLP 1172.008.001 D1).
    Wakelock,
    Disabled {
        test_id: String,
    },
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answered {
    Node(Option<Node>),
    Texts(Vec<String>),
    Site(Site),
    Wakelock(Wakelock),
    Disabled(Option<bool>),
}
/// Whether a session wants the display kept awake: true while at least one element
/// displayed on a visible route says `wakelock="screen"` (LLP 1172.008.001 D2).
/// `incarnation` names the session's mount since it opened and `revision` counts the
/// changes of `held` within it, so a host can drop a stale or repeated delivery and
/// skip the ones between.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wakelock {
    pub incarnation: u64,
    pub revision: u64,
    pub held: bool,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Site {
    /// Mounted plan node ordinal. Expanded copies can share one source extent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub declaration: Option<u32>,
    pub source: Source,
    pub tokens: Vec<(String, String)>,
    /// The Contract files captured by the mounted development table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract_revision: Option<String>,
    /// The use site when this node comes from a shared component body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<ComponentUseSource>,
}

/// The authored call site of a mounted shared body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentUseSource {
    pub use_id: u32,
    pub source: Source,
    /// The caller's public path in the mounted development table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}
/// A node of the current scene, named across turns by the plan site that made it and the
/// keys of the rows it is in, outermost first; development only. `node` is the engine's
/// number for it, and `keys` absent where a host's page does not carry them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mounted {
    pub site: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_id: Option<u32>,
    pub keys: Option<Vec<String>>,
    pub node: Option<Node>,
    pub test_id: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Work<C> {
    pub capability: C,
    pub target: String,
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub forced: bool,
    /// Explicitly true when the engine proved this request is safe to coalesce and cache
    /// (e.g., `GET` with empty body or a verified query-only GraphQL `POST`, `LLP 1240.004` D1).
    /// Always `false` for mutations and arbitrary `POST`/`PUT`/`PATCH`/`DELETE`.
    #[serde(default)]
    pub cacheable: bool,
}
/// How a request failed before a usable reply. `Status` and `Decode` give the app `error`;
/// the others give `offline`, `timeout` and `refused`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FailureKind {
    Network,
    Timeout,
    Refused,
    Status,
    Decode,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Response {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    Failed {
        kind: FailureKind,
        message: String,
    },
    /// The answer to a [`Call`]: the function's value in the plan's value encoding, or why it
    /// gave none. The data layer checks the value against the source row's type.
    /// When the interim engine's data layer rejects a value of another type or a call answer for
    /// HTTP work, delivery spends the capability and reports `ReplyRefused`.
    Called(Result<Vec<u8>, CallFailure>),
    /// The terminal answer to a [`DurableWork`] item, delivered to a `Kind::Durable(Recovery)`
    /// capability. Delivered to one-shot HTTP or app-call work, it is refused as `Called` is for
    /// HTTP work: `ReplyRefused` where the interim engine's data layer rejects it on a one-shot
    /// capability.
    Durable(DurableCompletion),
    /// A Canvas 2D result, delivered to the capability released with its draw request.
    #[cfg(exact_canvas_draw)]
    Drawn(Result<DrawList, DrawFailure>),
}
/// An app source asked as work (LLP 1172.005 E20): a function of the app's own data module,
/// named by a `plan.sources` row that no `fetches` or `modules` row answers and the runner does
/// not own. A carrier runs it off the engine's thread and answers through [`Engine::deliver`]
/// with [`Reply::Called`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call<C> {
    pub capability: C,
    /// The resource or mutation it answers.
    pub target: String,
    /// The source's name, as its `plan.sources` row spells it.
    pub source: String,
    /// The arguments, as one list value in the plan's value encoding.
    pub args: Vec<u8>,
}
/// Why an app source's function gave no value; what the app's resource or send then shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CallFailureKind {
    UnknownSource,
    BadArguments,
    Unavailable,
}
/// Maximum byte length of an explicit application error code on [`CallFailure`].
pub const MAX_CALL_FAILURE_CODE_BYTES: usize = 64;

/// Returns `Some(code)` when `code` is a bounded, non-empty, printable non-whitespace ASCII
/// application error code, or `None` otherwise.
pub fn valid_call_failure_code(code: &str) -> Option<&str> {
    if code.is_empty()
        || code.len() > MAX_CALL_FAILURE_CODE_BYTES
        || !code.bytes().all(|b| b.is_ascii_graphic())
    {
        None
    } else {
        Some(code)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallFailure {
    pub kind: CallFailureKind,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_code: Option<String>,
}

impl CallFailure {
    /// Construct a failure carrying no explicit application error code.
    pub fn new(kind: CallFailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            source_code: None,
        }
    }

    /// Construct a failure carrying an optional explicit application error code, dropping any
    /// code that fails [`valid_call_failure_code`].
    pub fn with_source_code(
        kind: CallFailureKind,
        message: impl Into<String>,
        source_code: Option<String>,
    ) -> Self {
        let source_code = source_code.filter(|code| valid_call_failure_code(code).is_some());
        Self {
            kind,
            message: message.into(),
            source_code,
        }
    }

    /// Returns the Contract `Failure.code` exposed for this call failure: the validated explicit
    /// application error code when present, otherwise `"error"`.
    pub fn failure_code(&self) -> &str {
        self.source_code
            .as_deref()
            .and_then(valid_call_failure_code)
            .unwrap_or("error")
    }
}
/// A durable capability's logical work item (LLP 1177 §5, LLP 1172.008 E9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DurableWork<C> {
    pub capability: C,
    /// The logical operation id, distinct from any single transport attempt.
    pub operation: u64,
    /// The attempt sequence issued for this logical operation.
    pub attempt: u64,
    /// Crash-recovery contract (`Idempotent` or `Unknown`, LLP 1172.009 E15).
    pub recovery: Recovery,
    pub target: String,
    pub source: String,
    pub payload: Vec<u8>,
}
/// Why durable work failed to complete.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DurableFailureKind {
    Unavailable,
    Refused,
    Aborted,
    RecoveryRequired,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DurableFailure {
    pub kind: DurableFailureKind,
    pub message: String,
}
/// The terminal completion of a [`DurableWork`] item, delivered through [`Engine::deliver`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DurableCompletion {
    pub operation: u64,
    pub attempt: u64,
    pub recovery: Recovery,
    pub outcome: Result<Vec<u8>, DurableFailure>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cause<F = Box<ClockFiring>> {
    Open(String),
    Event(Event),
    Deliver(Ticket),
    Edit(String),
    /// One step of a native wake, with the arm captured when scheduling it.
    ClockFired(F),
}

impl<F> Cause<F> {
    #[doc(hidden)]
    pub fn map_firing<G>(self, map: impl FnOnce(F) -> G) -> Cause<G> {
        match self {
            Self::Open(url) => Cause::Open(url),
            Self::Event(event) => Cause::Event(event),
            Self::Deliver(ticket) => Cause::Deliver(ticket),
            Self::Edit(edit) => Cause::Edit(edit),
            Self::ClockFired(firing) => Cause::ClockFired(map(firing)),
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Write {
    pub slot: String,
    pub value: String,
    pub source: Option<Source>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReadKind {
    State,
    Derive,
    Resource,
    /// A mutation status loaded by the turn.
    Mutation,
    Param,
}
/// A value read during a turn. A turn lists its reads in first-read order, each once.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    pub kind: ReadKind,
    pub name: String,
    /// Owning instance keys joined by `/`, empty at the root.
    pub scope: String,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound(
    serialize = "F: Serialize, A: Serialize + Default + PartialEq",
    deserialize = "F: Deserialize<'de>, A: Deserialize<'de> + Default"
))]
pub struct Turn<F = Box<ClockFiring>, A = Option<Arrival>> {
    pub index: u64,
    pub cause: Cause<F>,
    pub reads: Vec<Read>,
    pub writes: Vec<Write>,
    pub verdict: Verdict,
    pub released: Vec<Ticket>,
    pub cancelled: Vec<Ticket>,
    pub url: String,
    /// The ingress reading carried by the posted input that ran.
    #[serde(default, skip_serializing_if = "absent_arrival")]
    pub arrival: A,
}
fn absent_arrival<A: Default + PartialEq>(arrival: &A) -> bool {
    *arrival == A::default()
}
impl<F, A> Turn<F, A> {
    #[doc(hidden)]
    pub fn map_record<G, B>(
        self,
        firing: impl FnOnce(F) -> G,
        arrival: impl FnOnce(A) -> B,
    ) -> Turn<G, B> {
        Turn {
            index: self.index,
            cause: self.cause.map_firing(firing),
            reads: self.reads,
            writes: self.writes,
            verdict: self.verdict,
            released: self.released,
            cancelled: self.cancelled,
            url: self.url,
            arrival: arrival(self.arrival),
        }
    }
}
pub trait Engine {
    type Capability: Clone + core::fmt::Debug;
    fn info(capability: &Self::Capability) -> CapabilityInfo;
    /// Queue input. A refusal leaves the queue unchanged.
    fn post(&mut self, event: Event) -> Verdict;
    /// Queue a worker input with its enqueue time or with no worker clock.
    /// An engine without a separate worker receiver returns the event to its adapter.
    #[doc(hidden)]
    fn post_worker(&mut self, event: Event, _arrival: Option<Arrival>) -> Result<Verdict, Event> {
        Err(event)
    }
    /// Run due live work within the queued head's time and the live clock, then dispatch the head.
    /// Return `Idle` when none waits.
    fn run(&mut self) -> Verdict;
    fn sync(&mut self, question: Question) -> Result<Answered, Verdict>;
    /// Whether the carrier must retain ready replies for this session.
    #[doc(hidden)]
    fn completions_held(&self) -> bool {
        false
    }
    /// The completion door: `Accepted` commits; `Cancelled`, `Consumed`, `UnknownCapability`
    /// and `WrongSession` commit nothing.
    fn deliver(&mut self, capability: &Self::Capability, reply: Reply) -> Verdict;
    /// Replay the admitted reply at its recorded arrival and observation.
    #[doc(hidden)]
    fn replay_delivery(
        &mut self,
        capability: &Self::Capability,
        reply: Reply,
        arrival: Option<Arrival>,
    ) -> Verdict {
        if arrival.is_some() {
            Verdict::AppRefused
        } else {
            self.deliver(capability, reply)
        }
    }
    /// Drain released HTTP work, in order. Other protocols drain apart ([`Calls`]).
    fn take_work(&mut self) -> Vec<Work<Self::Capability>>;
    /// Drain cancellations: stop carrying these tickets.
    fn take_cancelled(&mut self) -> Vec<Ticket>;
    /// Drain earlier input, then lay out at `viewport` for the next revision. A nonpositive or
    /// nonfinite component is `AppRefused`, with no layout and nothing published.
    fn resize(&mut self, viewport: Viewport) -> Verdict;
    /// Resize and return the scheduling key. When replaying, supply the recorded key.
    #[doc(hidden)]
    fn resize_recorded(
        &mut self,
        viewport: Viewport,
        recorded: Option<Arrival>,
    ) -> (Verdict, Option<Arrival>) {
        if recorded.is_some() {
            (Verdict::AppRefused, None)
        } else {
            (self.resize(viewport), None)
        }
    }
    /// The host presented this revision (R13): the next change is against it. Until then
    /// `take_revision` returns nothing and changes coalesce. A revision that was not taken, or
    /// another session or generation: `OutOfOrder`, `WrongSession`, `StaleGeneration`.
    fn acknowledge(&mut self, shown: Acknowledgement) -> Verdict;
    /// The host could not apply the revision in flight: the next take is a whole snapshot,
    /// even if nothing changed. Refusals as for `acknowledge`; a revision already settled is
    /// `OutOfOrder`.
    fn refuse(&mut self, shown: Acknowledgement) -> Verdict;
    /// The next revision to present, if one is published and none is in flight.
    fn take_revision(&mut self) -> Result<Option<Revision>, String>;
    /// Boot or navigate to a URL, returning its canonical form; an unmatched URL selects the
    /// not-found route when the app declares one.
    fn open(&mut self, url: &str) -> Result<String, Refusal>;
    fn url(&self) -> String;
    fn turns(&self, from: u64) -> Vec<Turn>;
    /// The index the next finished turn will take: the number of turns
    /// finished, whatever has been forgotten.
    fn next_turn_index(&self) -> u64 {
        self.turns(0).len() as u64
    }
    /// Records before `before` will not be read again. The newest record is kept
    /// even if `before` is past it. A reader requesting a forgotten index starts
    /// at the oldest record still kept.
    fn forget_turns(&mut self, _before: u64) {}
    /// Poll one bounded step of closing and releasing retained layout storage.
    /// Returns `true` when nothing remains to release, leaving the engine ready
    /// to drop in bounded work.
    fn retire_step(&mut self) -> bool {
        true
    }
}
/// The time and tolerance of the session clock's earliest deadline (LLP 1172.005 E1, E13).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Deadline {
    /// When it is due, on the session clock, in milliseconds.
    pub at_ms: f64,
    /// The session clock as the last turn left it.
    pub now_ms: f64,
    /// How late a wake may come: the timers' declared tolerance.
    pub tolerance_ms: f64,
}

/// An authored seek keeps its cutoff and fire count across fixture deliveries.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum TestClock {
    Advance(f64),
    Resume { until_ms: f64, fired: usize },
    RealSlice(f64),
}

/// The issuing engine checked by the reply, clock and shown-input doors.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Construction {
    pub session: u64,
    pub generation: u64,
    pub stamp: reply_authority::ReplyStamp,
}

/// A native arm: retain it from scheduling through firing.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ArmedDeadline {
    pub time: Deadline,
    #[doc(hidden)]
    pub construction: Construction,
    #[doc(hidden)]
    pub owner: u64,
}

/// The wake and its reading. A turn record also names the scheduled work it reached.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClockFiring {
    pub arm: ArmedDeadline,
    /// The time settled by the firing.
    pub now_ms: f64,
    #[doc(hidden)]
    pub step: Option<ClockStep>,
    #[doc(hidden)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live: Option<LiveClockStep>,
    /// The host's session-clock reading when it posted this wake.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrival: Option<Arrival>,
}

/// The cutoff and every observation a live callback made, in order.
#[doc(hidden)]
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LiveClockStep {
    pub cutoff_ms: f64,
    pub samples: Vec<f64>,
}

/// The portion of a wake that ran as one turn.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClockStep {
    pub scheduled_ms: Option<f64>,
    pub by_ms: f64,
}

/// Hold this beside a target from the issuing presentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownIdentity {
    #[doc(hidden)]
    pub construction: Construction,
}

/// Input posted by the trusted host against a displayed target.
pub struct ShownInput {
    event: Event,
    secure_at_capture: bool,
}

impl ShownInput {
    /// Keep the editor's capture-time privacy policy with delayed native text.
    /// The engine also checks the field at posting and at delivery.
    #[cfg(exact_native)]
    pub fn text(node: Node, text: String, secure_at_capture: bool) -> Self {
        Self {
            event: Event::Text { node, text },
            secure_at_capture,
        }
    }

    /// Keep the capture-time privacy policy with a delayed native key record.
    #[cfg(exact_native)]
    pub fn key(target: exact_scene::Target, value: String, secure_at_capture: bool) -> Self {
        Self {
            event: Event::Native {
                target,
                kind: exact_scene::NativeEvent::Key,
                request: 0,
                value,
            },
            secure_at_capture,
        }
    }

    /// Keep the capture-time privacy policy with a value or composition observation.
    #[cfg(exact_native)]
    pub fn observation(record: Observation, value: Vec<u8>, secure_at_capture: bool) -> Self {
        Self {
            event: Event::Observed { record, value },
            secure_at_capture,
        }
    }

    #[doc(hidden)]
    pub fn into_parts(self) -> (Event, bool) {
        (self.event, self.secure_at_capture)
    }
}

impl From<Event> for ShownInput {
    fn from(event: Event) -> Self {
        Self {
            event,
            secure_at_capture: false,
        }
    }
}

/// A presentation carrier that captures the engine construction with its displayed target.
pub trait ShownInputs: Engine {
    /// Capture the construction before handing out displayed targets. The first capture
    /// retires the legacy receiver on this engine.
    fn shown_identity(&mut self) -> ShownIdentity;
    /// Check the issuing construction before posting. Captured input stays in that
    /// engine's queue. Dispatch checks the displayed revision and live node generation.
    fn post_shown(
        &mut self,
        identity: ShownIdentity,
        revision: u64,
        generation: u32,
        input: impl Into<ShownInput>,
    ) -> Verdict;
}

/// An engine whose plan has a timer. The host owns the wake-up: after each turn it reads
/// [`Deadlines::armed_deadline`] and keeps one native timer armed for that identity, or
/// none. The timer calls [`Deadlines::post_deadline`] with the host's monotonic reading. A host
/// whose plan has no timer names this trait nowhere and links no wake.
pub trait Deadlines: Engine {
    /// Make the session clock the host's monotonic clock, in milliseconds: every turn reads it
    /// as it starts. Without one (development, where the agent's `clock` moves time) the
    /// session clock is a seek clock that moves only on `Clock`. A session with the captured
    /// clock receiver selected holds a clock lent before `open` and uses it from the first
    /// turn. Other sessions refuse a lend before `open`.
    fn live_clock(&mut self, now_ms: Box<dyn FnMut() -> f64>) -> Verdict;
    /// Timing query for display and tooling. A callback carries [`ArmedDeadline`].
    fn deadline(&self) -> Option<Deadline>;
    /// Read the current arm, or `None` when no wake may be armed or the engine has no captured
    /// receiver. The first read on a captured live clock retires the legacy interval receiver.
    fn armed_deadline(&mut self) -> Option<ArmedDeadline>;
    /// Post a captured wake in input order. A full queue returns `QueueFull` without
    /// consuming the arm. A receiver that has never selected captured arms refuses at
    /// posting. Otherwise, the oldest queued wake is checked before it runs.
    fn post_deadline(&mut self, arm: ArmedDeadline, now_ms: f64) -> Verdict;
}
/// An engine whose plan has an app source (LLP 1172.005 E20). A host drains calls only when its
/// plan has one, so a host whose plan has none names this trait nowhere and links no carrier.
/// A carrier answers each call once, in any order, through [`Engine::deliver`] and nothing else;
/// a call in [`Engine::take_cancelled`] needs no answer, and a late one applies nothing.
pub trait Calls: Engine {
    /// Drain released calls, in order. Each has its own capability, even for equal arguments.
    fn take_calls(&mut self) -> Vec<Call<Self::Capability>>;
}
/// An engine whose plan issues durable work outliving a single UI owner or restart
/// (LLP 1177 §5, LLP 1172.008 E9). A host whose plan has none names this trait nowhere
/// and links no durable carrier.
pub trait Durable: Engine {
    /// Drain released durable work in issue order. Each capability carries
    /// `Kind::Durable(Recovery)` and `(session, generation, owner)` authority.
    fn take_durable(&mut self) -> Vec<DurableWork<Self::Capability>>;
}

pub use exact_scene::DialogAction;

/// A dialog action for the node in the revision the host just applied (LLP 1172.023.000 §9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DialogCommand {
    /// The dialog's node, with the same identity as a scene invocation target.
    pub target: Node,
    /// The invocation action, either `ShowModal` or `Close`.
    pub action: DialogAction,
}

/// The native dialog carrier, selected by the plan's dialog command calls.
pub trait DialogCommands: Engine {
    /// After applying the revision, acknowledge it and take its commands once, in order.
    /// A host rebuilding from a journal uses `Engine::acknowledge` to consume them silently.
    fn acknowledge_dialogs(
        &mut self,
        shown: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict>;

    /// Report open dialogs back to front after a command or a pressed invoker changes them.
    fn set_presented_dialogs(&mut self, open: &[Node]);
}

#[cfg(exact_canvas_draw)]
mod drawing;
#[cfg(exact_canvas_draw)]
pub use drawing::*;
mod viewport;
pub use viewport::{
    ContentOwnerId, EnvViewport, LayoutEnv, LayoutRegions, NavigationClearance, OwnerSample,
    ScrollClearance, ScrollTerms, SegmentRect, ViewportFold, ViewportSample,
};

/// The host's safe area, in points. The default is zero on all four edges.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SafeAreaInsets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

/// AppKit's mounted session, content view and display in window points, with
/// the physical safe area of the content view before any layout clearance.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowFrames {
    pub session: SegmentRect,
    pub content: SegmentRect,
    pub display: SegmentRect,
    pub content_safe: SafeAreaInsets,
}

/// Raw AppKit sheet measurements. All frames are in the sheet window's
/// coordinates. The allocation supplies the pane's own safe area.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SheetGeometry {
    pub pane: SegmentRect,
    pub presenter: SegmentRect,
    pub session: SegmentRect,
    pub display: SegmentRect,
    pub presenter_safe: SafeAreaInsets,
    pub session_safe: SafeAreaInsets,
    pub content: SafeAreaInsets,
    pub screen: SafeAreaInsets,
    pub has_screen: u32,
}

/// Extra document measurements in their own coordinate spaces. A missing
/// source uses the authored fallback. A measured zero is authoritative.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WindowInsets {
    pub content: Option<SafeAreaInsets>,
    pub screen: Option<SafeAreaInsets>,
    pub frames: Option<WindowFrames>,
    /// Geometry-only reports retain the last system scheme.
    pub system_dark: Option<bool>,
}

/// A native host reports all four insets with the viewport before opening the
/// first covered layout and together on each change. The browser resolves CSS
/// `env()` itself and uses the existing viewport path.
pub trait InsetViewport: Engine {
    /// Accept a complete viewport sample. Invalid sizes or nonfinite or
    /// negative insets are refused before any work. An inset-only change
    /// lays out the styles that read an inset in one pass. With no visible
    /// reader it needs no layout or publication. An equal sample does no
    /// work. `Idle` means the host has no revision to take for this sample.
    fn resize_with_insets(&mut self, viewport: Viewport, insets: SafeAreaInsets) -> Verdict;
    /// Replace the view, window content and display edges in one layout transaction.
    fn resize_with_window_insets(
        &mut self,
        viewport: Viewport,
        insets: SafeAreaInsets,
        window: WindowInsets,
    ) -> Verdict;
}

/// The host's activity for a session, applied between turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum SessionActivity {
    #[default]
    Running,
    Suspended,
}

/// The optional session activity receiver. While suspended, posted input waits and
/// the carrier retains each completion the door refuses as `Suspended`.
pub trait SessionLifecycle: Engine {
    /// Before the first publication is acknowledged, suspension returns
    /// `OutOfOrder`. During suspension, the host can take and settle committed
    /// revisions through their publisher without running a turn or issuing effects.
    fn post_session_activity(&mut self, activity: SessionActivity) -> Verdict;
    /// Post one viewport sample in input order. Invalid samples are `AppRefused`,
    /// a full viewport queue is `QueueFull`, and admitted samples are `Queued`.
    fn post_viewport(&mut self, viewport: Viewport) -> Verdict;
}

/// An input handled by the selected session activity receiver.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum SessionInput {
    Activity(SessionActivity),
    Reply(Ticket),
    Wake { arm: ArmedDeadline, now_ms: f64 },
}

/// An activity or admission refusal between regular turns. Merge these records in
/// order before the turn with index `after_turns` when replaying the session.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionRecord {
    pub after_turns: u64,
    pub input: SessionInput,
    pub verdict: Verdict,
}

/// An engine whose plan has a declared resource that says `keep` (LLP 1162.000 D2, LLP
/// 1172.009 E1). The host stores one image and hands it back at the next launch; the image is
/// opaque to it. A host whose plan keeps nothing names this trait nowhere and links no image.
pub trait KeptAnswers: Engine {
    /// Boot as [`Engine::open`] does, with the image `take_kept` last gave. An unreadable image
    /// is an empty one, and an image whose boot is refused is left out; each is said in the
    /// journal, and no image makes this refuse what `open` would open. On an open session:
    /// `Refusal` (fix: call `open`).
    fn open_kept(&mut self, url: &str, kept: &[u8]) -> Result<String, Refusal>;
    /// The whole image to store in place of the last, once a committed turn since the last
    /// take changed a kept answer; `None` otherwise. Never per frame.
    fn take_kept(&mut self) -> Option<Vec<u8>>;
}

#[cfg(all(test, not(exact_core_no_std)))]
mod call_failure_tests;
