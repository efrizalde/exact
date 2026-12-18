//! Only the shared device owns the target between paints. Field bitmaps
//! remember which target painted them without keeping a lost one alive.
use std::rc::{Rc, Weak};

#[derive(Default)]
pub(super) enum Device<T> {
    #[default]
    Cold,
    Ready {
        target: Rc<T>,
        painted: bool,
    },
    Software,
    Disconnected,
}

impl<T> Device<T> {
    pub(super) fn display_changed(&mut self) {
        if !matches!(self, Self::Disconnected) {
            *self = Self::Cold;
        }
    }

    pub(super) fn session_changed(&mut self, connected: bool) {
        *self = if connected {
            Self::Cold
        } else {
            Self::Disconnected
        };
    }

    pub(super) fn current(&self) -> Option<&T> {
        match self {
            Self::Ready { target, .. } => Some(target),
            _ => None,
        }
    }

    pub(super) fn acquire(&mut self, open: impl FnOnce() -> Option<T>) -> Weak<T> {
        if matches!(self, Self::Cold) {
            *self = match open() {
                Some(target) => Self::Ready {
                    target: Rc::new(target),
                    painted: false,
                },
                None => Self::Software,
            };
        }
        match self {
            Self::Ready { target, .. } => Rc::downgrade(target),
            _ => Weak::new(),
        }
    }

    pub(super) fn finish(&mut self, owner: &Weak<T>, success: bool) -> bool {
        let Self::Ready { target, painted } = self else {
            return false;
        };
        if !owner.ptr_eq(&Rc::downgrade(target)) {
            return false;
        }
        if success {
            *painted = true;
        } else {
            // Retry once after losing a working target. Keep typing on
            // software if its replacement cannot complete even one draw.
            *self = if *painted { Self::Cold } else { Self::Software };
        }
        success
    }
}
