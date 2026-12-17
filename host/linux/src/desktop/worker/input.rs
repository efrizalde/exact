use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(in crate::desktop) struct Target {
    pub visit: u64,
    pub node: u32,
    pub generation: u32,
}

#[derive(Clone, Copy, Default)]
pub(in crate::desktop) struct Receipt {
    pub id: u64,
    pub deliveries: u64,
    #[cfg(feature = "world-trial")]
    pub canvas: Option<world::Key>,
    pub(super) hold: Option<(Target, u64)>,
}

impl Receipt {
    pub fn accepts(self, target: Target, origin: u64) -> bool {
        origin == self.id || self.hold == Some((target, origin))
    }
}

pub(in crate::desktop) enum Action {
    #[cfg(feature = "signed-live")]
    Live(Update),
    #[cfg(feature = "activities")]
    Activity(activity::Event),
    #[cfg(feature = "providers")]
    Child(Target, views::Message),
    #[cfg(feature = "drag-trial")]
    Transfer(Box<drag::Event>),
    #[cfg(feature = "world-trial")]
    Canvas(world::Event),
    #[cfg(feature = "reader-trial")]
    Approve(Box<reader::Grant>, futures_channel::oneshot::Sender<bool>),
    #[cfg(feature = "reader-trial")]
    Measured(Box<reader::Measurement>),
    #[cfg(feature = "guest-trial")]
    Message(Box<reader::Message>),
    #[cfg(feature = "commands")]
    Active(bool),
    #[cfg(feature = "commands")]
    Open(u64, String),
    Presented(u64),
    Appearance(appearance::System),
    Image(String, u64, Option<api::Raster>),
    Wake,
    Size(i32, i32),
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    CanvasSize(canvas::WindowSample),
    Back(u64),
    Scroll(Target, exact_engine_api::ScrollPosition),
    Press(Target),
    Menu(Target, Box<layers::Command>),
    Dismiss(u64, u64, usize),
    #[cfg(feature = "commands")]
    Choose(Target, u64, Box<exact_core_engine::forms::Choice>),
    #[cfg(feature = "commands")]
    Control(Target, exact_core_engine::forms::ControlEdit),
    #[cfg(feature = "commands")]
    Command(Target, Option<commands::Chord>),
    Submit(Target),
    Hover(Target, bool),
    Height(Target, Box<height::Event>),
    Gesture(Target, u64, exact_motion::gesture::GestureCommitKind),
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    FieldKey(Target, String),
    Editor(Target, u64, bool),
    Edit(Target, u64, String),
    RefreshField(Target),
    End,
}
