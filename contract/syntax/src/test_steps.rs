//! Authored tests: a `test` block and its steps (LLP 1017 P7).
use crate::{Expr, Span, TapForm};

/// An assertion on HTTP releases since the first launch of a test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchAssertion {
    /// Prefix of the released request URL.
    pub prefix: String,
    /// Optional HTTP method restriction.
    pub method: Option<String>,
    /// The assertion on this filter.
    pub check: FetchCheck,
}

/// What to check on HTTP requests matching an `expect fetch` filter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchCheck {
    /// Total releases since the test began.
    Times(u32),
    /// Presence of a field on the last matching release.
    HasHeader(String),
}

/// The literal comparison in an authored `expect state` step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateComparison {
    /// Structural literal equality.
    Equal,
    /// A numeric lower bound, inclusive.
    AtLeast,
    /// A numeric upper bound, inclusive.
    AtMost,
    /// Membership in a list of literal alternatives.
    In,
}

// Each family has one vocabulary for parsing, diagnostics and printing.
macro_rules! failure_words {
    ($name:ident { $($kind:ident => $word:literal),+ $(,)? }) => {
        /// A typed failure the test driver can deliver at the engine's door.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $name { $(#[doc = $word] $kind),+ }

        impl $name {
            /// The choices named in a refusal.
            pub const WORDS: &'static str = concat_words!($($word),+);

            /// The spelling in a test.
            pub fn word(self) -> &'static str {
                match self { $(Self::$kind => $word),+ }
            }

            /// Read a word from this family's vocabulary.
            pub fn named(word: &str) -> Option<Self> {
                match word { $($word => Some(Self::$kind),)+ _ => None }
            }
        }
    };
}

macro_rules! concat_words {
    ($first:literal $(, $rest:literal)*) => { concat!($first $(, ", ", $rest)*) };
}

failure_words!(FetchFailure { Timeout => "timeout", Refused => "refused", Status => "status", Decode => "decode" });
failure_words!(CallFailure { UnknownSource => "unknown-source", BadArguments => "bad-arguments", Unavailable => "unavailable" });

/// `test "name"` with steps: the agent API's own operations (LLP 1012) and
/// `expect` lines that read their replies — compiled to a script the agent
/// driver runs against the real hosts; never a second evaluator (LLP 1017 P7).
#[derive(Debug, Clone, PartialEq)]
pub struct TestDecl {
    /// The name.
    pub name: String,
    /// `on web, macos`: the hosts the test is for; empty for every host.
    pub hosts: Vec<String>,
    /// The steps, in order.
    pub steps: Vec<Step>,
    /// Where.
    pub span: Span,
}
// Keep the census's vocabulary tied to the parser's exhaustive step enum.
macro_rules! steps {
    ($(#[$meta:meta])* pub enum Step { $($(#[$variant_meta:meta])* $kind:ident { $($fields:tt)* }),* $(,)? }) => {
        $(#[$meta])* pub enum Step { $($(#[$variant_meta])* $kind { $($fields)* }),* }
        impl Step {
            /// Every step kind the parser can produce.
            pub const KINDS: &[&str] = &[$(stringify!($kind)),*];
            /// This step's kind, from the parser's enum.
            pub fn kind(&self) -> &'static str {
                match self { $(Self::$kind { .. } => stringify!($kind)),* }
            }
        }
    };
}

impl Step {
    /// Separate the launch lines from later steps, including faults changed mid-test.
    pub fn split_launch(steps: &[Step]) -> (&[Step], &[Step]) {
        let leading = steps.iter().take_while(|s| crate::is_launch(s)).count();
        steps.split_at(leading)
    }
}

/// The right side of a comparison in viewport points.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutOperand {
    /// A viewport coordinate or length.
    Points(f64),
    /// A measurement on another node, optionally moved by a signed offset in points.
    BoxMeasure {
        /// The other node's testId.
        target: String,
        /// The coordinate or size to measure.
        dimension: String,
        /// Signed offset in viewport points (`+ <points>` or `- <points>`).
        offset: Option<f64>,
    },
}

steps! {
/// One step of a `test`.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// `tap "testId"`, or one of the driver's other forms of it
    /// (`modifiers "Shift"` for a press with keys held).
    Tap {
        /// The node, by `testId`.
        target: String,
        /// Which input: a press, unless the step names another.
        form: TapForm,
        /// `modifiers "Shift+Meta"`: the keys held through a press; the empty string means none.
        modifiers: String,
        /// Where.
        span: Span,
    },
    /// `tap "testId" … expect refusal`: a tap that must be refused or dropped by the engine.
    TapRefusal {
        /// The node, by `testId`.
        target: String,
        /// Which input: a press, unless the step names another.
        form: TapForm,
        /// `modifiers "Shift+Meta"`: the keys held through a press; the empty string means none.
        modifiers: String,
        /// Where.
        span: Span,
    },
    /// `tap "testId" drag dx dy [from x y] [mouse] [press ms] [over ms] [hold ms] [into
    /// keyboard] [during "op" …]`: one whole drag from the node's middle, or from `from` in
    /// its box, a finger's or the left button's; the driver's `tap … drag`. `tap "A" drag to
    /// "B" [at x y] …` ends at B's middle, or at `at` from its top left (LLP 1094 D12).
    /// `during` is last: quoted reads or `clock` while the finger is down, after the move and
    /// before the hold.
    Drag {
        /// The node, by `testId`.
        target: String,
        /// Points across (0 for a drag `to` a node).
        dx: f64,
        /// Points down (0 for a drag `to` a node).
        dy: f64,
        /// The node it ends on, by `testId`, and where in its box.
        to: Option<(String, Option<(f64, f64)>)>,
        /// Where it starts, an offset from the node's top left; its middle when `None`.
        from: Option<(f64, f64)>,
        /// The left button rather than a finger, where a carrier has both.
        mouse: bool,
        /// Extend the end below the viewport, above the screen's bottom safe area.
        into: Option<String>,
        /// Milliseconds held before the move.
        press: Option<f64>,
        /// Milliseconds the move takes.
        over: Option<f64>,
        /// Milliseconds held after the move.
        hold: Option<f64>,
        /// Quoted ops run while the finger is down, after the move, before
        /// the hold. Empty when the step names none.
        during: Vec<DuringOp>,
        /// Additional moves relative to the previous position, before release.
        path: Vec<DragLeg>,
        /// Where.
        span: Span,
    },
    /// `size 1200x800`: the viewport the test's session opens at, its first
    /// step.
    Size {
        /// Points across.
        width: f64,
        /// Points down.
        height: f64,
        /// Where.
        span: Span,
    },
    /// `stored draft "old note"` supplies a persisted root value at first launch.
    Stored {
        /// The root state's name.
        name: String,
        /// The setting as JSON text.
        value: String,
        /// Where.
        span: Span,
    },
    /// `epoch "2026-09-21T12:00:00Z"` (or Unix milliseconds, or `now`): the
    /// date at the session clock's zero, the driver's `--epoch`.
    Epoch {
        /// An ISO date, whole milliseconds or `now`, as the driver takes it.
        value: String,
        /// Where.
        span: Span,
    },
    /// `time-zone "America/New_York"`: the session's IANA zone, `--time-zone`.
    TimeZone {
        /// The zone.
        zone: String,
        /// Where.
        span: Span,
    },
    /// `at "/item/7#moves"`: the location the app opens at, its fragment
    /// included, the driver's `--url` with a path (LLP 1153 D5).
    At {
        /// The location, a path with its query and fragment.
        location: String,
        /// Where.
        span: Span,
    },
    /// `locale "fr-FR"`: the session's BCP 47 locale, `--locale`.
    Locale {
        /// The tag.
        tag: String,
        /// Where.
        span: Span,
    },
    /// A media preference or a module's permission, before observations or
    /// between steps.
    Prefer {
        /// A CSS media feature, or `permission.` and the module's name.
        name: String,
        /// The driver's value.
        value: String,
        /// Where.
        span: Span,
    },
    /// `before data` skips the initial `clock data` wait. A native app runs
    /// on real time before the driver connects; the web uses the agent's.
    BeforeData {
        /// Where.
        span: Span,
    },
    /// An immediate HTTP response supplied by the test at request delivery.
    AnswerFetch {
        /// Prefix of the released request URL.
        prefix: String,
        /// Optional method restriction.
        method: Option<String>,
        /// Final HTTP status the data source receives.
        status: u16,
        /// Ordered header fields, including the body's content type.
        headers: Vec<(String, String)>,
        /// UTF-8 text or serialized JSON.
        body: String,
        /// Where.
        span: Span,
    },
    /// `fail fetch "https://api.example.com/" [times 2]` (LLP 1103): every
    /// later fetch whose URL starts with the prefix fails as a refused
    /// connection does, or the next `times` of them. Leading a test's steps
    /// (or at a file's top level) it is armed before the app's first data
    /// load, as a launch line; later it is a step.
    FailFetch {
        /// What a matching fetch's URL starts with.
        prefix: String,
        /// The failure at the door; omission keeps the network failure.
        kind: Option<FetchFailure>,
        /// How many matching fetches fail; `None`, every one until `pass`.
        times: Option<u32>,
        /// Where.
        span: Span,
    },
    /// Fail the next calls to a declared app source at the delivery door.
    FailCall {
        /// The declared app source's name.
        source: String,
        /// Which typed failure the source receives.
        kind: CallFailure,
        /// How many matching calls fail.
        times: u32,
        /// Where.
        span: Span,
    },
    /// `pass fetch "…"`: the prefix stops failing (LLP 1103).
    PassFetch {
        /// The prefix a `fail fetch` armed.
        prefix: String,
        /// Where.
        span: Span,
    },
    /// `request POST "/items" {"title": "Bread"} as grace [expect 409]` (LLP 1116.006
    /// D8): the driver writes through the app's server as another person.
    Request {
        /// `GET`, `POST`, `PUT`, `PATCH` or `DELETE`.
        method: String,
        /// Under the server URL the app calls (`/items`), or a whole URL.
        path: String,
        /// The body, as JSON text.
        body: Option<String>,
        /// Whose bearer token it carries.
        persona: Option<String>,
        /// `expect 409` (LLP 1116.010 D3): the refusal's status; `None`: any 2xx.
        status: Option<u16>,
        /// Where.
        span: Span,
    },
    /// `fresh` or `fresh "seed.json"`: before the test opens, the data service dev server the
    /// app fetches is emptied (`POST /dev/reset`), and seeded with the file's `[{table,
    /// row}]` when one is named (a path from the test file). At a file's top level, before
    /// every test in it.
    Fresh {
        /// The seed file, as written.
        seed: Option<String>,
        /// Where.
        span: Span,
    },
    /// `seed 7`: the session's `exactTime().seed`, `--seed`.
    Seed {
        /// A whole number from 0 through 2^32 − 1.
        seed: f64,
        /// Where.
        span: Span,
    },
    /// `type "testId" "text"`, or `… append`.
    Type {
        /// The field, by `testId`.
        target: String,
        /// The text.
        text: String,
        /// `append`: after the field's value, not in place of it.
        append: bool,
        /// Where.
        span: Span,
    },
    /// `type "testId" "text" [append] expect refusal`: a write that must be refused or dropped.
    TypeRefusal {
        /// The field, by `testId`.
        target: String,
        /// The text.
        text: String,
        /// `append`: after the field's value, not in place of it.
        append: bool,
        /// Where.
        span: Span,
    },
    /// `type "testId" key "Enter"`, or `down`, `up`, or `for <ms>`.
    Key {
        /// The field, by `testId`.
        target: String,
        /// The key's web name.
        key: String,
        /// `down` or `up`; `None` is a press (down and up).
        phase: Option<String>,
        /// Milliseconds the key stays down, on the virtual clock. Not with `phase`.
        duration: Option<f64>,
        /// Where.
        span: Span,
    },
    /// `pick "id" "path"…` / `pick "id" cancel`: answer the device request
    /// held at the node whose `id` (or `testId`) a picker named, or the one
    /// hold with that capability (`open-directory`, `pick`, `export`, …),
    /// whatever its ticket. Paths are the test file's.
    Pick {
        /// The node the answer arrives at, or a capability.
        target: String,
        /// The files or folders chosen; empty for `cancel`.
        paths: Vec<String>,
        /// Where.
        span: Span,
    },
    /// `authorize` / `authorize cancel`: complete the held sign-in (LLP 1146
    /// D4). The driver requests its authorization URL from the app's
    /// declared fixture server, redirects not followed, and answers the hold
    /// with the `Location` it returns; `cancel` answers 499.
    Authorize {
        /// `authorize cancel`.
        cancel: bool,
        /// Where.
        span: Span,
    },
    /// `type "testId" copy`, `… cut`, `… paste "text"`: the clipboard's
    /// event at the node, a paste carrying `text` as the clipboard's.
    Clipboard {
        /// The node, by `testId`.
        target: String,
        /// `copy`, `cut` or `paste`.
        edit: String,
        /// A paste's text; empty for copy and cut.
        text: String,
        /// Where.
        span: Span,
    },
    /// `clock settle`, `clock data`, `clock held …`, `clock until state …`,
    /// `clock +ms`, `clock +ms real`, `clock ms`.
    Clock {
        /// The argument as the agent takes it.
        arg: String,
        /// Where.
        span: Span,
    },
    /// Turn an iOS simulator and wait for the scene.
    Rotate {
        /// The requested interface orientation, as reported by `layout`.
        orientation: String,
        /// Where.
        span: Span,
    },
    /// Move the iOS simulator's hinge and wait for its angle.
    Fold {
        /// Hinge angle from closed (0) to fully open (180).
        degrees: f64,
        /// Where.
        span: Span,
    },
    /// Commit a resting keyboard overlap in an authored test.
    KeyboardHeight {
        /// Logical points, or None to release the test override.
        points: Option<f64>,
        /// Where.
        span: Span,
    },
    /// `await keyboard overlap` / `await keyboard no overlap` (LLP 1039 D11):
    /// wait on iOS simulator or Android API 31+ for the current generation's
    /// accepted resting overlap to be > 0 or == 0.
    AwaitKeyboard {
        /// `true` for `overlap` (> 0), `false` for `no overlap` (== 0).
        overlap: bool,
        /// Where.
        span: Span,
    },
    /// `resize 800x600`: the window (a desktop's, the browser's), mid-test,
    /// as the driver's `resize` (reader: repagination on resize).
    Resize {
        /// Points.
        width: f64,
        /// Points.
        height: f64,
        /// Where.
        span: Span,
    },
    /// `screenshot "file.png"`.
    Screenshot {
        /// The file.
        path: String,
        /// Where.
        span: Span,
    },
    /// `expect refusal "mutation"`: the named send must be refused.
    ExpectRefusal {
        /// Mutation name, as reported by the runner.
        target: String,
        /// Where.
        span: Span,
    },
    /// `expect tree has "testId"` / `expect tree missing "testId"`.
    ExpectTree {
        /// The node, by `testId`.
        target: String,
        /// Present, or absent.
        present: bool,
        /// Where.
        span: Span,
    },
    /// `expect disabled "testId"` / `expect enabled "testId"` (LLP 1116.010 D3): whether
    /// the control the node names is disabled (its `disabled` attribute).
    ExpectDisabled {
        /// The node, by `testId`.
        target: String,
        /// `disabled`, or `enabled`.
        disabled: bool,
        /// Where.
        span: Span,
    },
    /// `expect focused "testId"`: the node holds the keyboard focus, as each host's tree
    /// reports it (the web's `document.activeElement`, the platform's first responder).
    ExpectFocused {
        /// The node, by `testId`.
        target: String,
        /// Where.
        span: Span,
    },
    /// A comparison between measurements of presented boxes in viewport points (LLP 1012).
    ExpectLayout {
        /// The node, by `testId`.
        target: String,
        /// The measurement to read from the box.
        dimension: String,
        /// `Equal`, `AtLeast` or `AtMost`.
        comparison: StateComparison,
        /// The expected measurement.
        value: LayoutOperand,
        /// The allowed difference, in viewport points.
        tolerance: Option<f64>,
        /// Where.
        span: Span,
    },
    /// `expect text "testId" == "value"`: the node's text — its `text` prop,
    /// else its descendants' text in order (the web's `textContent`), else a
    /// field's value.
    ExpectText {
        /// The node, by `testId`.
        target: String,
        /// The text.
        value: String,
        /// Where.
        span: Span,
    },
    /// `expect name "testId" == "value"` reads a control's accessible name.
    ExpectName {
        /// The control's test ID.
        target: String,
        /// The whole nonblank name.
        value: String,
        /// Source extent.
        span: Span,
    },
    /// Inspect a mounted source without starting a drag (LLP 1263.003 D1).
    ExpectDrag {
        /// Source test ID.
        target: String,
        /// A missing kind asks for the complete absence of an offer.
        kind: Option<String>,
        /// A required representation, or a forbidden one.
        present: bool,
        /// Optional exact text or app-local value.
        value: Option<String>,
        /// Optional exported file name.
        name: Option<String>,
        /// Source extent.
        span: Span,
    },
    /// `reload`: the app restarts on the scratch store it had, so what it
    /// kept is what it reads.
    Reload {
        /// Where.
        span: Span,
    },
    /// `close`: the window's close button, as ⌘W or the red button press it, asking its
    /// `beforeunload` first; a window a handler keeps stays, and the test goes on.
    Close {
        /// Where.
        span: Span,
    },
    /// `back`: the platform's Back, as a person takes it (LLP 1116.006 D4):
    /// an open dialog's cancel (Escape), else the top sheet dismissed (its
    /// swipe down), else the pushed route popped (iOS's Back button, the
    /// browser's Back, ⌘[). With nothing to go back from, the step fails.
    Back {
        /// Where.
        span: Span,
    },
    /// `expect state name <comparison> literal`: a slot, derive, or resource from the
    /// `state` reply, or a field of one (`name.field.field`), or a
    /// list index (`rows.0`), compared to a number (negative
    /// included), string, bool, or `none`.
    ExpectState {
        /// The declaration's name, then fields and list indexes, joined by `.`.
        name: String,
        /// The comparison.
        comparison: StateComparison,
        /// The literal, or a list of alternatives for `in`.
        value: Expr,
        /// Where.
        span: Span,
    },
    /// `expect mediasession FIELD == "value"` (LLP 1098 D10): a field of
    /// `state.mediaSession`, the owner by its testId; `none` for no owner.
    ExpectMediaSession {
        /// `owner`, `title`, `artist`, `album`, `artwork` or `playbackState`.
        field: String,
        /// The value; `None` is `none`.
        value: Option<String>,
        /// Where.
        span: Span,
    },
    /// `expect mediasession has|missing "action"` (LLP 1098 D10): whether
    /// the session's owner offers it to the platform.
    ExpectMediaSessionAction {
        /// `play`, `pause`, or one of the six.
        action: String,
        /// `has`, or `missing`.
        present: bool,
        /// Where.
        span: Span,
    },
    /// `expect sound has|missing "src" [at N] [gain N] [ends N]
    /// [playbackRate N] [pan N] [by word]`
    /// (LLP 1096 D10): a voice in the runner's record of that source that
    /// matches every clause given, or none that does.
    ExpectSound {
        /// The declared sound, by its path.
        src: String,
        /// `has`, or `missing`.
        present: bool,
        /// Its effective start, in runner milliseconds.
        at: Option<f64>,
        /// Its gain.
        gain: Option<f64>,
        /// Its end, in runner milliseconds.
        ends: Option<f64>,
        /// Its playback rate (LLP 1125 D10); a voice without one has 1.
        playback_rate: Option<f64>,
        /// Its pan; a voice without one has 0.
        pan: Option<f64>,
        /// How it ended: `end`, `group`, `cut`, `stop` or `cancelled` (D4).
        by: Option<String>,
        /// Where.
        span: Span,
    },
    /// `expect wakelock held|released`: the displayed elements requesting
    /// the lock, not whether the OS granted it (LLP 1125 D11).
    ExpectWakelock {
        /// Whether the holder record is nonempty.
        held: bool,
        /// Where.
        span: Span,
    },
    /// MIDI's steps (LLP 1125 §4): `prefer midi.…`, `tap midi`, `expect midi`.
    Midi {
        /// Which.
        step: crate::MidiStep,
        /// Where.
        span: Span,
    },
    /// `perf` with an indented block of steps: their work, counted as one
    /// window that the `expect perf` lines after it read (LLP 1146 D3).
    Perf {
        /// The measured steps.
        steps: Vec<Step>,
        /// Where.
        span: Span,
    },
    /// `expect perf query <resource> == n`, `built "<name>" <= n` or
    /// `evaluated "<name>" == n`: a count of the last `perf` block's window.
    ExpectPerf {
        /// `query`, `built` or `evaluated`.
        subject: String,
        /// The resource, or a `testId` or component name.
        target: String,
        /// `<=` rather than `==`.
        at_most: bool,
        /// The count.
        value: u32,
        /// Where.
        span: Span,
    },
    /// Check matching HTTP releases since the test began, including earlier launches.
    ExpectFetch {
        /// The filter and what it must match.
        assertion: FetchAssertion,
        /// Where.
        span: Span,
    },
    /// The final tap released exactly this HTTP request (and optional JSON body).
    ExpectRequest {
        /// HTTP method.
        method: String,
        /// Complete request URL.
        url: String,
        /// Expected JSON value, or `None` for a bodiless request (such as `GET`).
        body: Option<String>,
        /// Where.
        span: Span,
    },
    /// `expect no requests`: the preceding input released no HTTP work.
    ExpectNoRequests {
        /// Where.
        span: Span,
    },
    /// `expect no failures`: no resource or send failed, and the runner
    /// raised no alert, that the test did not arrange (LLP 1146 D4).
    ExpectNoFailures {
        /// Where.
        span: Span,
    },
}

}

impl Step {
    /// Print a failure injection in the test language.
    pub fn failure_line(&self) -> Option<String> {
        let quote = |text: &str| {
            let mut quoted = String::from("\"");
            for c in text.chars() {
                match c {
                    '"' => quoted.push_str("\\\""),
                    '\\' => quoted.push_str("\\\\"),
                    '\n' => quoted.push_str("\\n"),
                    '\t' => quoted.push_str("\\t"),
                    c if c.is_control() => quoted.push_str(&format!("\\u{{{:x}}}", c as u32)),
                    c => quoted.push(c),
                }
            }
            quoted.push('"');
            quoted
        };
        match self {
            Self::FailFetch {
                prefix,
                kind,
                times,
                ..
            } => {
                let mut line = format!("fail fetch {}", quote(prefix));
                if let Some(kind) = kind {
                    line.push_str(&format!(" as {}", kind.word()));
                }
                if let Some(times) = times {
                    line.push_str(&format!(" times {times}"));
                }
                Some(line)
            }
            Self::FailCall {
                source,
                kind,
                times,
                ..
            } => Some(format!(
                "fail call {} as {} times {times}",
                quote(source),
                kind.word()
            )),
            _ => None,
        }
    }
}

/// One move with the original pointer still down.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DragLeg {
    /// Horizontal displacement in points.
    pub dx: f64,
    /// Vertical displacement in points.
    pub dy: f64,
    /// Move duration in milliseconds.
    pub over: Option<f64>,
    /// Delay before continuing in milliseconds.
    pub hold: Option<f64>,
    /// Observations at the end of the move.
    pub during: Vec<DuringOp>,
}

/// A quoted operation while the pointer is down.
#[derive(Debug, Clone, PartialEq)]
pub enum DuringOp {
    /// A driver read or clock command.
    Read(String),
    /// A parsed assertion at the quoted command's source position.
    Expect(Box<Step>),
}
