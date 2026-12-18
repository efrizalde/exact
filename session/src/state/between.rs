use crate::api::Op;
use exact_engine_api::{Arrival, SafeAreaInsets, Verdict};

pub(crate) enum Between {
    Call {
        op: Op,
        edit: Option<String>,
        source: Option<SourceEdit>,
    },
    Resize(Op, Option<Arrival>),
    ResetPresentation,
}

pub(crate) enum SourceEdit {
    Declaration(exact_session_host::selection::Place),
    Argument(crate::api::EditPlace, String),
}

impl Between {
    pub(crate) fn call(&self) -> Option<&Op> {
        match self {
            Self::Call { op, .. } | Self::Resize(op, _) => Some(op),
            Self::ResetPresentation => None,
        }
    }

    pub(super) fn edit(&self) -> Option<&str> {
        match self {
            Self::Call { edit, .. } => edit.as_deref(),
            Self::Resize(..) | Self::ResetPresentation => None,
        }
    }
}

pub(super) fn resize(
    engine: &mut impl crate::Carries,
    op: &Op,
    at: Option<Arrival>,
) -> (Verdict, Option<Arrival>) {
    match *op {
        Op::Resize(size) | Op::TestViewport(size, None) => engine.resize_recorded(size, at),
        Op::TestViewport(size, Some([top, right, bottom, left])) => {
            let edges = SafeAreaInsets {
                top,
                right,
                bottom,
                left,
            };
            // An unread inset may commit without publishing a scene.
            match engine.test_viewport(size, edges) {
                Verdict::Idle => (Verdict::Accepted, None),
                verdict => (verdict, None),
            }
        }
        _ => unreachable!("a viewport record"),
    }
}
