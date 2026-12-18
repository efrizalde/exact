#[cfg(feature = "queries")]
use super::live;
#[cfg(feature = "wall-clock")]
use super::services;
use super::{interactions, App, Interactions, Payload, Plan, Provider};

#[derive(Default)]
pub(super) struct Commands {
    pub editor: bool,
    pub open_window: bool,
}

pub(super) fn commands(plan: &Plan) -> Commands {
    let mut found = Commands::default();
    exact_core_plan::any_command(plan, |name, _| {
        found.editor |= exact_core_plan::text_method(name).is_some();
        found.open_window |= name == "openWindow";
        found.editor && found.open_window
    });
    found
}

pub(super) fn package_protocol(app: &App, plan: &Plan) -> String {
    let provider = app.provider(plan);
    let mut protocol = provider.protocol();
    if provider.collection() && super::origin::field_actions(plan) {
        protocol.push_str("-fields");
    }
    if provider != Provider::Plain && commands(plan).editor {
        protocol.push_str("-editor");
    }
    protocol
}

/// An older presenter must reject a bundle even when the listener mounts later.
pub fn field_groups(plan: &Plan) -> bool {
    use exact_plan::EventKind::{Focusin, Focusout};
    plan.handlers
        .iter()
        .any(|h| matches!(h.event, Focusin | Focusout))
}

/// Window services that can also own a gesture runtime (LLP 1231.000 D9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionWindow {
    Commands,
    Local,
    Reads,
    Sends,
    #[cfg(feature = "script")]
    Script,
    #[cfg(feature = "script")]
    Documents,
}

impl MotionWindow {
    fn identity(self) -> (Provider, &'static str, &'static str) {
        match self {
            Self::Commands => (
                Provider::Commands,
                "commands-motion-v4",
                "exact-linux-commands-motion",
            ),
            Self::Local => (
                Provider::LocalCommands,
                "local-motion-v4",
                "exact-linux-local-motion",
            ),
            Self::Reads => (
                Provider::ReadsCommands,
                "reads-motion-v4",
                "exact-linux-reads-motion",
            ),
            Self::Sends => (
                Provider::SendsCommands,
                "sends-motion-v4",
                "exact-linux-sends-motion",
            ),
            #[cfg(feature = "script")]
            Self::Script => (
                Provider::Script,
                "script-motion-v4",
                "exact-linux-script-motion",
            ),
            #[cfg(feature = "script")]
            Self::Documents => (
                Provider::Documents,
                "documents-motion-v4",
                "exact-linux-documents-motion",
            ),
        }
    }

    pub fn presenter(self, motion: bool) -> Provider {
        if motion {
            Provider::MotionWindow(self)
        } else {
            self.identity().0
        }
    }
}

/// A D15 window shares one service across its sessions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataWindow {
    Local,
    Reads,
    Sends,
}

impl DataWindow {
    fn identity(self) -> (MotionWindow, &'static str, &'static str) {
        match self {
            Self::Local => (
                MotionWindow::Local,
                "local-transfer-v3",
                "exact-linux-local-transfer",
            ),
            Self::Reads => (
                MotionWindow::Reads,
                "reads-transfer-v3",
                "exact-linux-reads-transfer",
            ),
            Self::Sends => (
                MotionWindow::Sends,
                "sends-transfer-v3",
                "exact-linux-sends-transfer",
            ),
        }
    }

    pub fn presenter(self, motion: bool, transfer: bool) -> Provider {
        if transfer && !motion {
            Provider::DataTransfer(self)
        } else {
            self.identity().0.presenter(motion)
        }
    }
}

impl Provider {
    #[cfg(feature = "transfers")]
    pub(super) fn transfers(self) -> bool {
        matches!(self, Self::Transfer | Self::DataTransfer(_))
    }

    pub fn base(self) -> Self {
        match self {
            #[cfg(feature = "script")]
            Self::OriginScript => Self::Origin,
            Self::OriginCommands => Self::Origin,
            #[cfg(all(feature = "account", feature = "script"))]
            Self::AccountScript => Self::Account,
            #[cfg(feature = "account")]
            Self::AccountCommands => Self::Account,
            Self::Transfer => Self::Commands,
            Self::DataTransfer(window) => window.identity().0.presenter(false),
            Self::MotionWindow(window) => window.identity().0,
            provider => provider,
        }
    }

    pub fn origin(commands: bool) -> Self {
        if commands {
            Self::OriginCommands
        } else {
            Self::Origin
        }
    }

    #[cfg(feature = "account")]
    pub fn account(commands: bool) -> Self {
        if commands {
            Self::AccountCommands
        } else {
            Self::Account
        }
    }

    pub fn collection(self) -> bool {
        match self.base() {
            Self::Origin => true,
            #[cfg(feature = "account")]
            Self::Account => true,
            _ => false,
        }
    }

    pub fn data_commands(self) -> bool {
        matches!(
            self.base(),
            Self::LocalCommands | Self::ReadsCommands | Self::SendsCommands
        )
    }

    pub(super) fn submits(self) -> bool {
        matches!(self.base(), Self::Sends | Self::SendsCommands)
    }

    #[cfg(feature = "facts")]
    pub fn is_facts(self) -> bool {
        match self {
            Self::Facts => true,
            #[cfg(feature = "wall-clock")]
            Self::TimedFacts => true,
            _ => false,
        }
    }

    #[cfg(feature = "activity-queries")]
    pub fn has_activities(self) -> bool {
        self.has_drawing() || matches!(self, Self::Activities | Self::ActivityQueries)
    }

    #[cfg(feature = "activity-queries")]
    pub(super) fn has_drawing(self) -> bool {
        #[cfg(feature = "drawing-activities")]
        if self == Self::DrawingActivities {
            return true;
        }
        false
    }

    pub fn protocol(self) -> String {
        let flavor = match self {
            #[cfg(feature = "providers")]
            Self::Providers => "rust-module-v2",
            #[cfg(feature = "activities")]
            Self::Activities => "local-activities-v1",
            #[cfg(feature = "activity-queries")]
            Self::ActivityQueries => "activity-queries-v1",
            #[cfg(feature = "drawing-activities")]
            Self::DrawingActivities => "drawing-activities-v1",
            #[cfg(feature = "wall-clock")]
            Self::TimedFacts => "timed-facts-v1",
            #[cfg(feature = "facts")]
            Self::Facts => "embedded-facts-v1",
            #[cfg(feature = "signed-live")]
            Self::Live => "signed-live-v1",
            #[cfg(feature = "queries")]
            Self::Queries => "rust-queries-v1",
            #[cfg(feature = "query-clock")]
            Self::TimedQueries => "timed-rust-queries-v1",
            Self::Regions => "private-regions-v1",
            Self::World(world) => &world.protocol(),
            Self::Origin => "origin-v1",
            #[cfg(feature = "script")]
            Self::OriginScript => "origin-script-v1",
            Self::OriginCommands => "origin-commands-v6",
            #[cfg(feature = "account")]
            Self::Account => "account-v1",
            #[cfg(all(feature = "account", feature = "script"))]
            Self::AccountScript => "account-script-v1",
            #[cfg(feature = "account")]
            Self::AccountCommands => "account-commands-v6",
            #[cfg(feature = "script")]
            Self::Script => "script-v7",
            #[cfg(feature = "script")]
            Self::Documents => "documents-v5",
            Self::Motion => "motion-v3",
            Self::MotionWindow(window) => window.identity().1,
            Self::Transfer => "transfer-v5",
            Self::DataTransfer(window) => window.identity().1,
            Self::Plain => "plain-v2",
            Self::Commands => "commands-v8",
            Self::Local => "local-v1",
            Self::Reads => "reads-v1",
            Self::Sends => "sends-v1",
            Self::LocalCommands => "local-commands-v5",
            Self::ReadsCommands => "reads-commands-v5",
            Self::SendsCommands => "sends-commands-v5",
        };
        format!(
            "linux-x86_64/gtk4-v13/{}/{:016x}/{:016x}/{flavor}",
            env!("CARGO_PKG_VERSION"),
            exact_plan::FORMAT_DIGEST,
            exact_schema::SCHEMA_DIGEST
        )
    }

    pub fn runner(self) -> &'static str {
        match self {
            #[cfg(feature = "providers")]
            Self::Providers => "exact-linux-provider",
            #[cfg(feature = "activities")]
            Self::Activities => "exact-linux-activities",
            #[cfg(feature = "activity-queries")]
            Self::ActivityQueries => "exact-linux-activity-queries",
            #[cfg(feature = "drawing-activities")]
            Self::DrawingActivities => "exact-linux-drawing-activities",
            #[cfg(feature = "wall-clock")]
            Self::TimedFacts => "exact-linux-timed-facts",
            #[cfg(feature = "facts")]
            Self::Facts => "exact-linux-facts",
            #[cfg(feature = "signed-live")]
            Self::Live => "exact-linux-updates",
            #[cfg(feature = "queries")]
            Self::Queries => "exact-linux-queries",
            #[cfg(feature = "query-clock")]
            Self::TimedQueries => "exact-linux-timed-queries",
            Self::Regions => "exact-linux-regions",
            Self::World(world) => world.runner(),
            Self::Origin => "exact-linux-origin",
            #[cfg(feature = "script")]
            Self::OriginScript => "exact-linux-origin-script",
            Self::OriginCommands => "exact-linux-origin-commands",
            #[cfg(feature = "account")]
            Self::Account => "exact-linux-account",
            #[cfg(all(feature = "account", feature = "script"))]
            Self::AccountScript => "exact-linux-account-script",
            #[cfg(feature = "account")]
            Self::AccountCommands => "exact-linux-account-commands",
            #[cfg(feature = "script")]
            Self::Script => "exact-linux-script",
            #[cfg(feature = "script")]
            Self::Documents => "exact-linux-documents",
            Self::Motion => "exact-linux-motion",
            Self::MotionWindow(window) => window.identity().2,
            Self::Transfer => "exact-linux-transfer",
            Self::DataTransfer(window) => window.identity().2,
            Self::Plain => "exact-linux-desktop",
            Self::Commands => "exact-linux-commands",
            Self::Local => "exact-linux-local",
            Self::Reads => "exact-linux-reads",
            Self::Sends => "exact-linux-sends",
            Self::LocalCommands => "exact-linux-local-commands",
            Self::ReadsCommands => "exact-linux-reads-commands",
            Self::SendsCommands => "exact-linux-sends-commands",
        }
    }
}

impl App {
    pub fn provider(&self, plan: &Plan) -> Provider {
        if self.regions.is_some() {
            return Provider::Regions;
        }
        if let Some(world) = self.world {
            return Provider::World(world);
        }
        match &self.payload {
            #[cfg(feature = "providers")]
            Some(Payload::Providers(_)) => return Provider::Providers,
            #[cfg(feature = "activities")]
            Some(Payload::Activities(_)) => return Provider::Activities,
            #[cfg(feature = "drawing-activities")]
            Some(Payload::ActivityQueries(_, r)) if r.drawing.is_some() => {
                return Provider::DrawingActivities
            }
            #[cfg(feature = "activity-queries")]
            Some(Payload::ActivityQueries(..)) => return Provider::ActivityQueries,
            #[cfg(feature = "wall-clock")]
            Some(Payload::Facts(_)) if services::needs_clock(plan) => return Provider::TimedFacts,
            #[cfg(feature = "facts")]
            Some(Payload::Facts(_)) => return Provider::Facts,
            #[cfg(feature = "signed-live")]
            Some(Payload::Live(_)) => return Provider::Live,
            #[cfg(feature = "queries")]
            Some(Payload::Queries(_)) => return live::provider(plan),
            #[cfg(feature = "script")]
            Some(Payload::Script(_)) => {
                return MotionWindow::Script.presenter(interactions(plan, false).motion)
            }
            #[cfg(feature = "script")]
            Some(Payload::Documents(..)) => {
                return MotionWindow::Documents.presenter(interactions(plan, false).motion)
            }
            #[cfg(feature = "script")]
            Some(Payload::DeviceScript(..)) => return Provider::OriginScript,
            Some(Payload::Device(_)) => return Provider::origin(super::origin::commands(plan)),
            #[cfg(all(feature = "account", feature = "script"))]
            Some(Payload::Account(a)) if a.module.is_some() => return Provider::AccountScript,
            #[cfg(feature = "account")]
            Some(Payload::Account(_)) => return Provider::account(super::origin::commands(plan)),
            None => {}
        }
        let Interactions {
            motion,
            collection_commands,
            other_commands,
        } = interactions(plan, false);
        let window = collection_commands || other_commands || self.workspace.is_some();
        let mut self_contained =
            self.binding.is_none() && !self.images.remote() && plan.fetches.is_empty();
        let mut viewport = false;
        for source in plan.sources.iter() {
            match plan.str(source.name) {
                "exactViewport" => viewport = true,
                "exactPage" => {}
                _ => self_contained = false,
            }
        }
        let transfer = super::transfers::requested(plan);
        if self_contained {
            if !motion && transfer {
                return Provider::Transfer;
            }
            return if window {
                MotionWindow::Commands.presenter(motion)
            } else if motion {
                Provider::Motion
            } else {
                Provider::Plain
            };
        }
        let select = |base, service: DataWindow| {
            if window || viewport || motion || transfer {
                service.presenter(motion, transfer)
            } else {
                base
            }
        };
        if self.binding.is_some() {
            select(Provider::Local, DataWindow::Local)
        } else if plan.fetches.iter().any(|f| plan.str(f.method) != "GET") {
            select(Provider::Sends, DataWindow::Sends)
        } else {
            select(Provider::Reads, DataWindow::Reads)
        }
    }
}
