use super::Provider;

impl Provider {
    pub fn data_commands(self) -> bool {
        matches!(
            self,
            Self::LocalCommands | Self::ReadsCommands | Self::SendsCommands
        )
    }

    pub(super) fn submits(self) -> bool {
        matches!(self, Self::Sends | Self::SendsCommands)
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
            Self::Script => "script-v4",
            #[cfg(feature = "script")]
            Self::Documents => "documents-v2",
            Self::Motion => "motion-v3",
            Self::Plain => "plain-v2",
            Self::Commands => "commands-v5",
            Self::Local => "local-v1",
            Self::Reads => "reads-v1",
            Self::Sends => "sends-v1",
            Self::LocalCommands => "local-commands-v1",
            Self::ReadsCommands => "reads-commands-v1",
            Self::SendsCommands => "sends-commands-v1",
        };
        format!(
            "linux-x86_64/gtk4-v12/{}/{:016x}/{:016x}/{flavor}",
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
