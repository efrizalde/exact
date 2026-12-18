//! Compact selector state and peer-shared inline style declarations.
use super::{Input, MalformedStyle, Selector, StyleOperand, StylePropId};
use crate::{slot::try_box, CoreFault};
use alloc::{boxed::Box, rc::Rc, vec::Vec};

const FLAG_HOVER: u8 = 1;
const FLAG_FOCUS: u8 = 2;
const FLAG_LAST: u8 = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SelectorState {
    flags: u8,
    attrs: Option<Box<[Vec<(u16, u16)>; 1]>>,
}

const _: () = assert!(core::mem::size_of::<SelectorState>() <= 16);

pub(super) fn copy_slice<T: Copy>(slice: &[T]) -> Result<Vec<T>, CoreFault> {
    let mut copy = Vec::new();
    copy.try_reserve_exact(slice.len())?;
    copy.extend_from_slice(slice);
    Ok(copy)
}

impl SelectorState {
    pub(crate) fn try_copy(&self) -> Result<Self, CoreFault> {
        let attrs = match &self.attrs {
            Some(boxed) => Some(try_box(copy_slice(&boxed[0])?)?),
            None => None,
        };
        Ok(Self {
            flags: self.flags,
            attrs,
        })
    }

    pub(super) fn matches(&self, s: Selector) -> bool {
        (!s.hover || self.flags & FLAG_HOVER != 0)
            && (!s.focus || self.flags & FLAG_FOCUS != 0)
            && (!s.last_child || self.flags & FLAG_LAST != 0)
            && s.attribute
                .is_none_or(|pair| self.attrs.as_deref().is_some_and(|[a]| a.contains(&pair)))
    }

    pub(super) fn set(&mut self, input: Input, value: Option<u16>) -> Result<bool, CoreFault> {
        let bit = match input {
            Input::Hover => FLAG_HOVER,
            Input::Focus => FLAG_FOCUS,
            Input::Last => FLAG_LAST,
            Input::Attribute(k) => {
                if let Some(boxed) = &mut self.attrs {
                    let attrs = &mut boxed[0];
                    if let Some(i) = attrs.iter().position(|p| p.0 == k) {
                        if value == Some(attrs[i].1) {
                            return Ok(false);
                        }
                        if let Some(v) = value {
                            attrs[i].1 = v;
                        } else {
                            attrs.swap_remove(i);
                            if attrs.is_empty() {
                                self.attrs = None;
                            }
                        }
                        return Ok(true);
                    }
                    if let Some(v) = value {
                        attrs.try_reserve(1)?;
                        attrs.push((k, v));
                        return Ok(true);
                    }
                    return Ok(false);
                } else if let Some(v) = value {
                    let mut attrs = Vec::new();
                    attrs.try_reserve_exact(1)?;
                    attrs.push((k, v));
                    self.attrs = Some(try_box(attrs)?);
                    return Ok(true);
                } else {
                    return Ok(false);
                }
            }
        };
        let was = self.flags & bit != 0;
        let now = value.is_some();
        if now {
            self.flags |= bit;
        } else {
            self.flags &= !bit;
        }
        Ok(was != now)
    }
}

/// Typed inline declarations supplied by live scalar bindings.
/// Identical repeated sibling styles share one `Rc` slice.
#[derive(Clone, Debug, Default)]
pub(crate) enum InlineStyle {
    #[default]
    Empty,
    Owned(Vec<(u16, StyleOperand)>),
    Shared(Rc<[(u16, StyleOperand)]>),
}

impl PartialEq for InlineStyle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Shared(a), Self::Shared(b)) if Rc::ptr_eq(a, b) => true,
            _ => self.as_slice() == other.as_slice(),
        }
    }
}
impl Eq for InlineStyle {}

impl InlineStyle {
    #[inline]
    pub(crate) fn as_slice(&self) -> &[(u16, StyleOperand)] {
        match self {
            Self::Empty => &[],
            Self::Owned(s) => s,
            Self::Shared(s) => s,
        }
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        matches!(self, Self::Empty)
    }

    pub(crate) fn try_copy(&self) -> Result<Self, CoreFault> {
        Ok(match self {
            Self::Empty => Self::Empty,
            Self::Shared(rc) => Self::Shared(rc.clone()),
            Self::Owned(s) => Self::Owned(copy_slice(s)?),
        })
    }

    pub(crate) fn get(&self, p: StylePropId) -> Option<StyleOperand> {
        let slice = self.as_slice();
        slice
            .binary_search_by_key(&p.0, |pair| pair.0)
            .ok()
            .map(|i| slice[i].1)
    }

    pub(crate) fn set(
        &mut self,
        p: StylePropId,
        value: Option<StyleOperand>,
        initial: u8,
    ) -> Result<bool, CoreFault> {
        if let Some(v) = value {
            p.validate_operand(v)?;
        } else if !(StylePropId::WIDTH.0..=StylePropId::LAST.0).contains(&p.0) && p.0 < 0x8000 {
            return Err(MalformedStyle);
        }
        let slice = self.as_slice();
        match (slice.binary_search_by_key(&p.0, |pair| pair.0), value) {
            (Ok(i), Some(v)) => {
                if slice[i].1 == v {
                    return Ok(false);
                }
                match self {
                    Self::Owned(s) => {
                        s[i].1 = v;
                    }
                    Self::Shared(s) => {
                        let mut next = copy_slice(s)?;
                        next[i].1 = v;
                        *self = Self::Owned(next);
                    }
                    Self::Empty => unreachable!(),
                }
                Ok(true)
            }
            (Ok(i), None) => {
                if slice.len() == 1 {
                    *self = Self::Empty;
                } else {
                    let mut next = Vec::new();
                    next.try_reserve_exact(slice.len() - 1)?;
                    next.extend_from_slice(&slice[..i]);
                    next.extend_from_slice(&slice[i + 1..]);
                    *self = Self::Owned(next);
                }
                Ok(true)
            }
            (Err(i), Some(v)) => {
                if let Self::Owned(entries) = self {
                    entries.try_reserve_exact(1)?;
                    entries.insert(i, (p.0, v));
                } else {
                    let mut next = Vec::new();
                    let count = if slice.is_empty() {
                        usize::from(initial)
                    } else {
                        slice.len() + 1
                    };
                    next.try_reserve_exact(count)?;
                    next.extend_from_slice(&slice[..i]);
                    next.push((p.0, v));
                    next.extend_from_slice(&slice[i..]);
                    *self = Self::Owned(next);
                }
                Ok(true)
            }
            (Err(_), None) => Ok(false),
        }
    }

    /// Share equal non-empty inline declarations with a peer row, dropping duplicate storage.
    pub(crate) fn share_with(&mut self, peer: &mut Self) {
        if self.is_empty() || *self != *peer {
            return;
        }
        if let Self::Shared(rc) = peer {
            if !matches!(self, Self::Shared(mine) if Rc::ptr_eq(mine, rc)) {
                *self = Self::Shared(rc.clone());
            }
            return;
        }
        let rc: Rc<[(u16, StyleOperand)]> = Rc::from(peer.as_slice());
        *peer = Self::Shared(rc.clone());
        *self = Self::Shared(rc);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_selector_state_tracks_flags_and_boxed_attributes() {
        let mut sel = SelectorState::default();
        assert_eq!(sel, sel.try_copy().unwrap());
        assert!(sel.set(Input::Hover, Some(1)).unwrap());
        assert!(sel.set(Input::Attribute(3), Some(9)).unwrap());
        assert!(!sel.set(Input::Attribute(3), Some(9)).unwrap());
        let cloned = sel.try_copy().unwrap();
        assert!(sel.set(Input::Attribute(3), None).unwrap());
        assert_ne!(sel, cloned);
        assert!(cloned.matches(Selector {
            hover: true,
            focus: false,
            last_child: false,
            attribute: Some((3, 9)),
        }));
        assert!(!sel.matches(Selector {
            hover: true,
            focus: false,
            last_child: false,
            attribute: Some((3, 9)),
        }));
    }
}
