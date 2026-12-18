#[cfg(feature = "queries")]
use super::live;
#[cfg(feature = "wall-clock")]
use super::services;
use super::{interactions, App, Payload, Plan, Provider};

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
                "commands-motion-v2",
                "exact-linux-commands-motion",
            ),
            Self::Local => (
                Provider::LocalCommands,
                "local-motion-v2",
                "exact-linux-local-motion",
            ),
            Self::Reads => (
                Provider::ReadsCommands,
                "reads-motion-v2",
                "exact-linux-reads-motion",
            ),
            Self::Sends => (
                Provider::SendsCommands,
                "sends-motion-v2",
                "exact-linux-sends-motion",
            ),
            #[cfg(feature = "script")]
            Self::Script => (
                Provider::Script,
                "script-motion-v2",
                "exact-linux-script-motion",
            ),
            #[cfg(feature = "script")]
            Self::Documents => (
                Provider::Documents,
                "documents-motion-v2",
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
                "local-transfer-v1",
                "exact-linux-local-transfer",
            ),
            Self::Reads => (
                MotionWindow::Reads,
                "reads-transfer-v1",
                "exact-linux-reads-transfer",
            ),
            Self::Sends => (
                MotionWindow::Sends,
                "sends-transfer-v1",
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
            Self::Transfer => Self::Commands,
            Self::DataTransfer(window) => window.identity().0.presenter(false),
            Self::MotionWindow(window) => window.identity().0,
            provider => provider,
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
            #[cfg(feature = "account")]
            Self::Account => "account-v1",
            #[cfg(feature = "script")]
            Self::Script => "script-v5",
            #[cfg(feature = "script")]
            Self::Documents => "documents-v3",
            Self::Motion => "motion-v3",
            Self::MotionWindow(window) => window.identity().1,
            Self::Transfer => "transfer-v3",
            Self::DataTransfer(window) => window.identity().1,
            Self::Plain => "plain-v2",
            Self::Commands => "commands-v6",
            Self::Local => "local-v1",
            Self::Reads => "reads-v1",
            Self::Sends => "sends-v1",
            Self::LocalCommands => "local-commands-v3",
            Self::ReadsCommands => "reads-commands-v3",
            Self::SendsCommands => "sends-commands-v3",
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
            #[cfg(feature = "account")]
            Self::Account => "exact-linux-account",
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
                return MotionWindow::Script.presenter(interactions(plan).0)
            }
            #[cfg(feature = "script")]
            Some(Payload::Documents(..)) => {
                return MotionWindow::Documents.presenter(interactions(plan).0)
            }
            Some(Payload::Device(_)) => return Provider::Origin,
            #[cfg(feature = "account")]
            Some(Payload::Account(_)) => return Provider::Account,
            None => {}
        }
        let (motion, commands) = interactions(plan);
        let window = commands || self.workspace.is_some();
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
