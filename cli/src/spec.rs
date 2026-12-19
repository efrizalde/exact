//! The shape of a row of the operation table. The rows themselves are
//! generated from `tables/operations.toml` into [`crate::table`].

use exact_diag::Id;
use exact_op::Handler;

#[derive(Debug)]
pub struct Budget {
    pub verbs: usize,
    pub help_bytes: usize,
}

#[derive(Debug)]
pub struct FlagSpec {
    pub name: &'static str,
    pub help: &'static str,
}

/// A named argument that takes a value: `--name <value>` or `--name=<value>`.
#[derive(Debug)]
pub struct ArgSpec {
    pub name: &'static str,
    pub kind: ArgKind,
    pub positional: bool,
    pub required: bool,
    pub help: &'static str,
    /// An integer's inclusive bounds.
    pub range: Option<(i64, i64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    String,
    /// A file that exists, read from the current directory.
    Path,
    Integer,
}

impl ArgKind {
    pub fn word(self) -> &'static str {
        match self {
            ArgKind::String => "string",
            ArgKind::Path => "path",
            ArgKind::Integer => "integer",
        }
    }
}

#[derive(Debug)]
pub struct TargetSpec {
    pub name: &'static str,
    pub required: bool,
    pub help: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SideEffect {
    WritesFiles,
    Network,
    Spawns,
    Device,
}

impl SideEffect {
    pub fn word(self) -> &'static str {
        match self {
            SideEffect::WritesFiles => "writes-files",
            SideEffect::Network => "network",
            SideEffect::Spawns => "spawns",
            SideEffect::Device => "device",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// One envelope, at the end.
    None,
    /// Progress events before the envelope.
    Events,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cancellation {
    /// Nothing to undo.
    Instant,
    /// Interrupted, each file it writes is wholly old or wholly new; there
    /// is no promise across files.
    PerFile,
}

impl Progress {
    pub fn word(self) -> &'static str {
        match self {
            Progress::None => "none",
            Progress::Events => "events",
        }
    }
}

impl Cancellation {
    pub fn word(self) -> &'static str {
        match self {
            Cancellation::Instant => "instant",
            Cancellation::PerFile => "per-file",
        }
    }
}

/// A row of the operation table.
#[derive(Debug)]
pub struct OpSpec {
    pub verb: &'static str,
    pub summary: &'static str,
    pub description: &'static str,
    pub handler: Handler,
    /// The hosts it can be aimed at. Unless `engine`, empty means it takes no host and
    /// otherwise it needs one of these.
    pub hosts: &'static [&'static str],
    /// The host is optional: with none, the verb acts on the session's own engine.
    pub engine: bool,
    /// For a non-engine verb with an optional host, what the verb does when the host is omitted.
    pub without_host: Option<&'static str>,
    pub target: Option<TargetSpec>,
    pub flags: &'static [FlagSpec],
    pub args: &'static [ArgSpec],
    pub side_effects: &'static [SideEffect],
    pub progress: Progress,
    pub cancellation: Cancellation,
    /// The ids its handler emits, beyond the parser's.
    pub refusals: &'static [Id],
    /// The JSON schema of the envelope's `result` when it passes.
    pub output: &'static str,
    /// The schema of its `result` when it is refused after it began; else `null`.
    pub refused: Option<&'static str>,
}

impl OpSpec {
    pub fn writes(&self) -> bool {
        !self.side_effects.is_empty()
    }

    /// `exact <verb> [<host>] [<target>] [--arg <type>]... [--flag]...`
    pub fn usage(&self) -> String {
        let mut out = format!("exact {}", self.verb);
        if !self.hosts.is_empty() {
            out.push_str(
                [" <host>", " [host]"][(self.engine || self.without_host.is_some()) as usize],
            );
        }
        match &self.target {
            Some(t) if t.required => out.push_str(&format!(" <{}>", t.name)),
            Some(t) => out.push_str(&format!(" [{}]", t.name)),
            None => {}
        }
        for arg in self.args {
            let text = if arg.positional {
                format!("<{}>", arg.name)
            } else {
                format!("--{} <{}>", arg.name, arg.kind.word())
            };
            match arg.required {
                true => out.push_str(&format!(" {text}")),
                false => out.push_str(&format!(" [{text}]")),
            }
        }
        for flag in self.flags {
            out.push_str(&format!(" [--{}]", flag.name));
        }
        out
    }
}
