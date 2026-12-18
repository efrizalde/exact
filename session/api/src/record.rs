//! The record's text form (LLP 1172.025 A3): one turn is one block of plain lines, and
//! `why` answers in the same words. `--json` carries these types; the text is their
//! `Display`, so the two cannot disagree. Nothing here holds an address or a time.
use exact_session_host::StyleChange;
use serde::{Deserialize, Serialize};
use std::fmt::{self, Display, Formatter};

/// Which turns `record` reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Range {
    /// The last turn.
    Last,
    /// The turn a checkpoint ends at.
    At(String),
    /// Every turn after a checkpoint; every turn, with none.
    Since(Option<String>),
}

/// One turn's record, or an edit's between turns: its `turn` is the count of turns before
/// it, and its block is its input, URL and revisions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recorded {
    pub turn: u64,
    /// The checkpoint the turn ends at.
    pub checkpoint: String,
    pub input: Input,
    /// The session clock reading carried by the posted input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrival: Option<exact_engine_api::Arrival>,
    pub handler: Handler,
    pub writes: Vec<Written>,
    pub issued: Vec<Issued>,
    pub cancelled: Vec<u64>,
    /// The request a delivery the door admitted completed.
    pub completed: Option<u64>,
    pub commit: Commit,
    pub url: String,
    pub revisions: Revisions,
    /// The nodes the turn added to the scene and took out of it, each named by the plan site
    /// that made it and its row keys.
    pub mounted: Vec<Mount>,
    pub unmounted: Vec<Mount>,
}

pub use exact_session_host::selection::Mount;

/// What caused a turn. A target is a node's test id, or `node <n>` for a node with none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    Studio(exact_studio_api::Op),
    Scroll {
        target: String,
        offset: Option<String>,
    },
    Clock {
        by_ms: Option<String>,
    },
    Open {
        url: String,
    },
    Enter {
        target: String,
    },
    Pick {
        target: String,
        cancel: bool,
    },
    ContextMenu {
        target: String,
    },
    KeyboardHeight {
        points: Option<String>,
    },
    Press {
        target: String,
    },
    Type {
        target: String,
        text: String,
    },
    Paste {
        target: String,
        text: String,
    },
    Back,
    /// A completion and the request it answers: `response <status>` or `failed <message>`.
    Deliver {
        ticket: u64,
        reply: String,
    },
    Edit {
        token: String,
    },
    /// A typed edit of the property the app's source writes on the element at `target`.
    Style {
        target: String,
        property: String,
        value: StyleChange,
    },
    /// An input the record names only by its kind (an observation, a shown input).
    Other {
        kind: String,
    },
}

/// What ran the input: an action the node's handler names, the resource or mutation a
/// delivery lands in, or the router. Each `at` is `file:line:col`, absent by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Handler {
    Action {
        name: String,
        at: Option<String>,
    },
    Lands {
        target: String,
        at: Option<String>,
    },
    Router,
    /// The node took this input with no handler of its own.
    Absent,
}

/// A state path's value before and after the turn, as the language prints them; `old` is
/// absent when the path had no value (at launch), `at` when no assignment made it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written {
    pub path: String,
    pub old: Option<String>,
    pub new: String,
    pub at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issued {
    pub ticket: u64,
    pub method: String,
    pub url: String,
    /// The resource or mutation that asked.
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Commit {
    Accepted,
    /// The commit was refused, with the engine's cause; nothing it proposed happened.
    Refused {
        cause: String,
    },
    /// The reply was invalid and its request ended as a failure.
    ReplyRefused {
        cause: String,
    },
    /// Refused before any commit, by the engine's verdict; nothing ran.
    Door {
        verdict: String,
    },
}

/// The revisions when the turn ended: the last the engine published to a client of the
/// session, and the last that client presented. The session's own engine has no applier
/// of its own, so its applied revision is absent.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revisions {
    pub engine: u64,
    pub presented: u64,
}

fn absent(at: &Option<String>) -> &str {
    at.as_deref().unwrap_or("absent")
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_default()
}

impl Display for Input {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Input::Studio(op) => write!(
                f,
                "studio {}",
                serde_json::to_string(op).map_err(|_| fmt::Error)?
            ),
            Input::Open { url } => write!(f, "open {url}"),
            Input::KeyboardHeight { points } => {
                write!(
                    f,
                    "keyboard height {}",
                    points.as_deref().unwrap_or("clear")
                )
            }
            Input::Enter { target } => write!(f, "enter {target}"),
            Input::Pick { target, cancel } => {
                write!(f, "pick {target}{}", if *cancel { " cancel" } else { "" })
            }
            Input::ContextMenu { target } => write!(f, "contextmenu {target}"),
            Input::Press { target } => write!(f, "press {target}"),
            Input::Type { target, text } => write!(f, "type {target} {}", quoted(text)),
            Input::Paste { target, text } => write!(f, "type {target} paste {}", quoted(text)),
            Input::Back => write!(f, "back"),
            Input::Scroll { target, offset } => write!(
                f,
                "scroll {target} to {}",
                offset.as_deref().unwrap_or("refused")
            ),
            Input::Clock { by_ms } => write!(f, "clock +{}", by_ms.as_deref().unwrap_or("settle")),
            Input::Deliver { ticket, reply } => write!(f, "deliver {ticket} {reply}"),
            Input::Edit { token } => write!(f, "edit {token}"),
            Input::Style {
                target,
                property,
                value,
            } => match value {
                StyleChange::Set(value) => write!(f, "edit {target} {property} {value}"),
                StyleChange::Remove => write!(f, "remove {target} {property}"),
            },
            Input::Other { kind } => write!(f, "{kind}"),
        }
    }
}

impl Display for Handler {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Handler::Action { name, at } => write!(f, "{name} at {}", absent(at)),
            Handler::Lands { target, at } => write!(f, "lands {target} at {}", absent(at)),
            Handler::Router => write!(f, "router"),
            Handler::Absent => write!(f, "absent"),
        }
    }
}

impl Display for Written {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        write!(f, "{} {}", self.path, Change(self))
    }
}

impl Display for Commit {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Commit::Accepted => write!(f, "commit accepted"),
            Commit::Refused { cause } => write!(f, "commit refused: {cause}; nothing changed"),
            Commit::ReplyRefused { cause } => {
                write!(
                    f,
                    "reply refused as invalid: {cause}. Request settled as failed"
                )
            }
            Commit::Door { verdict } => write!(f, "refused at the door: {verdict}; nothing ran"),
        }
    }
}

impl Display for Recorded {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let (engine, presented) = (self.revisions.engine, self.revisions.presented);
        let revisions = format!("revisions engine {engine} applied absent presented {presented}");
        if let Input::Edit { .. } | Input::Style { .. } | Input::Studio(_) = self.input {
            writeln!(f, "edit at {}\n  input {}", self.checkpoint, self.input)?;
            return writeln!(f, "  url {}\n  {revisions}", self.url);
        }
        writeln!(f, "turn {} at {}", self.turn, self.checkpoint)?;
        writeln!(f, "  input {}\n  handler {}", self.input, self.handler)?;
        if let Some(arrival) = self.arrival {
            writeln!(f, "  arrival {} ms", arrival.ms())?;
        }
        for w in &self.writes {
            writeln!(f, "  write {w}")?;
        }
        for i in &self.issued {
            let (t, method, url, target) = (i.ticket, &i.method, &i.url, &i.target);
            writeln!(f, "  issued {t} {method} {url} for {target}")?;
        }
        for t in &self.cancelled {
            writeln!(f, "  cancelled {t}")?;
        }
        if let Some(t) = self.completed {
            writeln!(f, "  completed {t}")?;
        }
        for (word, mounts) in [("mounted", &self.mounted), ("unmounted", &self.unmounted)] {
            if !mounts.is_empty() {
                let mounts: Vec<String> = mounts.iter().map(Mount::to_string).collect();
                writeln!(f, "  {word} {}", mounts.join("; "))?;
            }
        }
        writeln!(f, "  {}\n  url {}\n  {revisions}", self.commit, self.url)
    }
}

/// A turn `why` cites: its index, the checkpoint it ends at, and its input.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cited {
    pub turn: u64,
    pub checkpoint: String,
    pub input: Input,
}

impl Cited {
    pub fn of(t: &Recorded) -> Self {
        let (turn, checkpoint, input) = (t.turn, t.checkpoint.clone(), t.input.clone());
        Self {
            turn,
            checkpoint,
            input,
        }
    }
}

impl Display for Cited {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let (turn, checkpoint, input) = (self.turn, &self.checkpoint, &self.input);
        write!(f, "turn {turn} at {checkpoint}: input {input}")
    }
}

/// How a request settled, by a turn or a restore checkpoint; none while it is outstanding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settled {
    pub how: How,
    pub by: Cited,
    /// The commit's verdict, why it was cancelled (left the route, superseded by a
    /// request, a refused turn), or the door's verdict.
    pub because: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Completed,
    Cancelled,
    RefusedAtDoor,
}

/// `why <ticket>`: the turn that issued the request, its handler, the declaration of the
/// resource or mutation that asked, and how it settled.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requested {
    pub ticket: u64,
    pub issued: Cited,
    pub handler: Handler,
    pub from: Option<String>,
    pub settled: Option<Settled>,
}

/// `why <path>`: the last write and the turn that made it, or the value at launch when
/// nothing has written it since; the earlier writes, newest first; its declaration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stated {
    pub path: String,
    pub written: Option<(Cited, Written)>,
    pub launched: Option<String>,
    pub earlier: Vec<Cited>,
    pub declared: Option<String>,
}

/// `why <test id | node n>` for a node in the scene: its identity, its declaration, and the
/// turn that mounted it, the first turn when it has been there since launch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Noded {
    pub subject: String,
    pub node: u64,
    pub mount: Mount,
    pub declared: Option<String>,
    pub mounted: Option<Cited>,
    pub handler: Option<Handler>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abandoned_request: Option<String>,
}

/// `why <test id>` for a test id the plan declares and the scene lacks: each declaration of
/// it and the region that keeps it out now, with what that region's subject reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Absent {
    pub subject: String,
    pub declarations: Vec<Excluded>,
}

/// One declaration of an absent test id, and the region that excludes it; none when every
/// region on its path is in the scene.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Excluded {
    pub declared: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub use_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<exact_session_host::selection::Place>,
    /// `condition`, `list` or `match`.
    pub kind: Option<String>,
    pub at: Option<String>,
    /// `false` or `true` for a condition, `empty` for a list, `none` or `some` for a match.
    pub now: Option<String>,
    /// Each state path the region's subject reads, answered as `why <state path>` answers.
    pub reads: Vec<Stated>,
}

/// Returned by `why <ticket>[@<gen>]` when an abandoned ticket's provenance
/// rotated past the bounded on-disk ring cap (LLP 1194 D3.2).
/// `uncertain` is `true` when membership came from a fixed-size Bloom filter
/// after disk rotation rather than an exact retained tombstone on disk.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvenanceExpired {
    pub ticket: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation: Option<u64>,
    pub cap_bytes: u64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub uncertain: bool,
}

/// `why`'s answer, from the record and the session's restore history.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Build(exact_session_host::BuildRecord),
    Request(Requested),
    ProvenanceExpired(ProvenanceExpired),
    State(Stated),
    Node(Noded),
    Absent(Absent),
}

impl Display for Why {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Why::Build(b) => Display::fmt(b, f),
            Why::ProvenanceExpired(e) => {
                let status = if e.uncertain {
                    "provenance unavailable under the {} byte bounded-retention cap (may have rotated out, or never existed); stale capability refusal remains enforced"
                } else {
                    "provenance expired under the {} byte bounded-retention cap (exceeded segment limit); stale capability refusal remains enforced"
                };
                match e.generation {
                    Some(gen) => writeln!(
                        f,
                        "request {}@{}: {}",
                        e.ticket,
                        gen,
                        status.replace("{}", &e.cap_bytes.to_string())
                    ),
                    None => writeln!(
                        f,
                        "request {}: {}",
                        e.ticket,
                        status.replace("{}", &e.cap_bytes.to_string())
                    ),
                }
            }
            Why::Request(r) => {
                writeln!(f, "request {}\n  issued by {}", r.ticket, r.issued)?;
                writeln!(f, "  handler {}; asked from {}", r.handler, absent(&r.from))?;
                match &r.settled {
                    None => writeln!(f, "  outstanding"),
                    Some(Settled {
                        how: How::Cancelled,
                        by,
                        because,
                    }) if matches!(&by.input, Input::Other { kind } if kind == "restore") => {
                        writeln!(f, "  restore to {} {because}", by.checkpoint)
                    }
                    Some(Settled { how, by, because }) => {
                        let how = match how {
                            How::Completed => "completed",
                            How::Cancelled => "cancelled",
                            How::RefusedAtDoor => "refused at the door",
                        };
                        writeln!(f, "  {how} by {by}; {because}")
                    }
                }
            }
            Why::State(s) => s.lines(f, ""),
            Why::Node(n) => {
                let (node, mount) = (n.node, &n.mount);
                match n.subject.strip_prefix("node ") {
                    Some(_) => writeln!(f, "{} ({mount})", n.subject)?,
                    None => writeln!(f, "node {} (node {node}, {mount})", n.subject)?,
                }
                writeln!(f, "  declared at {}", absent(&n.declared))?;
                match (&n.mounted, &n.handler) {
                    (Some(by), _) if by.turn == 0 => writeln!(f, "  there since launch: {by}"),
                    (Some(by), Some(h)) => writeln!(f, "  mounted by {by}; handler {h}"),
                    _ => writeln!(f, "  mounted by absent"),
                }?;
                if let Some(reference) = &n.abandoned_request {
                    writeln!(
                        f,
                        "  an abandoned request has this spelling. Ask `why {reference}`"
                    )?;
                }
                Ok(())
            }
            Why::Absent(a) => {
                writeln!(f, "absent {}", a.subject)?;
                for d in &a.declarations {
                    writeln!(f, "  declared at {}", absent(&d.declared))?;
                    if let Some(id) = d.use_id {
                        if let Some(caller) = &d.caller {
                            writeln!(
                                f,
                                "  use {id} at {} bytes {}–{}",
                                caller.file, caller.start, caller.end
                            )?;
                        } else {
                            writeln!(f, "  use {id}")?;
                        }
                    }
                    let Some(kind) = &d.kind else {
                        writeln!(f, "  excluded by absent: every region on its path is shown")?;
                        continue;
                    };
                    let now = absent(&d.now);
                    writeln!(
                        f,
                        "  excluded by the {kind} at {}, {now} now",
                        absent(&d.at)
                    )?;
                    for s in &d.reads {
                        s.lines(f, "    ")?;
                    }
                }
                Ok(())
            }
        }
    }
}

impl Stated {
    /// `why <path>`'s lines, each after `indent`.
    fn lines(&self, f: &mut Formatter, indent: &str) -> fmt::Result {
        writeln!(f, "{indent}state {}", self.path)?;
        match &self.written {
            Some((by, w)) => writeln!(f, "{indent}  written by {by}\n{indent}  {}", Change(w))?,
            None => writeln!(
                f,
                "{indent}  not written since launch: {}",
                absent(&self.launched)
            )?,
        }
        for e in &self.earlier {
            writeln!(f, "{indent}  earlier {e}")?;
        }
        writeln!(f, "{indent}  declared at {}", absent(&self.declared))
    }
}

/// A write without its path: `<old> -> <new> at <place>`.
struct Change<'w>(&'w Written);

impl Display for Change<'_> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let w = self.0;
        write!(f, "{} -> {} at {}", absent(&w.old), w.new, absent(&w.at))
    }
}
