//! A positive row means this format-6 construct has a lowering at boot.
//! Value, shape and ownership restrictions are checked per occurrence.
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use exact_core::{layout_seam::LayoutKind, style_ir::StylePropId as P};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Lower {
    Metadata,
    Literal,
    Property(Field),
    ControlType,
    PlaceholderColour,
    Paint(u16),
    Node(LayoutKind),
    Style(P),
    /// A property the node carries as a column: its ordinal in the kernel schema and
    /// the schema's kind for it.
    Column(u16, K),
}
impl Lower {
    pub(super) fn style(self) -> Option<P> {
        match self {
            Self::Style(p) => Some(p),
            _ => None,
        }
    }
    pub(super) fn column(self) -> bool {
        matches!(self, Self::Column(..))
    }
    pub(super) fn field(self, written: bool) -> Option<Field> {
        match self {
            Self::Style(p) => Some(Field::Style(p, written)),
            Self::Paint(id) => Some(Field::HostStyle(id)),
            Self::PlaceholderColour => Some(Field::HostStyle(
                crate::vocab::StyleId::PlaceholderColor as u16,
            )),
            Self::Property(f) => Some(f),
            Self::Column(id, kind) => Some(Field::Column(id, kind)),
            _ => None,
        }
    }
}
use exact_core::scene_delta::columns::Kind as K;
pub(super) use exact_core::scene_delta::Field;
use exact_core::scene_delta::StringProperty as S;
use Field::{Heading, Role, String as StrField};
use Lower::*;

// `SUPPORT` holds every row a product links whether or not its plan declares it. A row
// with no unit is not among them: `UNREAD` holds each with its style ordinal and its
// selection bit, `unread_key` answers for the rows a product's links select, and
// `unread_style` for the rows a walk over style bindings is told to pass by.
include!(concat!(env!("OUT_DIR"), "/admission.rs"));

/// Every key the table gives a row whatever a product selects: the rows of `SUPPORT` and
/// the rows with no unit.
#[cfg(test)]
pub(crate) fn keys() -> impl Iterator<Item = &'static str> {
    let unread = UNREAD.iter().map(|row| row.0);
    SUPPORT.iter().map(|row| row.0).chain(unread)
}

/// The selection bit of a style's row with no unit, of the whole table.
pub(crate) fn unread_row(style: u16) -> Option<u32> {
    let row = UNREAD.iter().find(|row| row.1 == style)?;
    Some(row.2)
}

/// The kind a property of this ordinal is carried as: each property of the kernel schema
/// without a row of its own. Reached through the columns' link alone.
pub(crate) fn carried(prop: u16) -> Option<K> {
    let at = CARRIED.binary_search_by_key(&prop, |row| row.0).ok()?;
    Some(match CARRIED[at].1 {
        0 => K::Str,
        1 => K::Bool,
        2 => K::Int,
        _ => K::Float,
    })
}

/// The wake request (LLP 1172.008.001 D1). It has no row of the table: a host admits it
/// only where a consumer of the wake result is linked ([`crate::WAKELOCK`]).
pub(crate) const WAKELOCK_KEY: &str = "prop.wakelock";
pub(crate) const WAKELOCK_COLUMN: Lower = Column(crate::vocab::PropId::Wakelock as u16, K::Str);

/// Whether this build can admit the wake request: a device or web archive only where its
/// plan binds it (`exact_wakelock`), and every host tool, check and hostless session. No
/// other product carries its row, column or grammar (P9).
pub(crate) const WAKE_ROWS: bool = cfg!(any(
    exact_wakelock,
    not(any(
        target_os = "ios",
        target_os = "android",
        target_family = "wasm",
        exact_host_appkit
    ))
));

/// The kind a column holds: a carried property's, or the admitted wake request's string.
pub(crate) fn held_kind(prop: u16) -> Option<K> {
    carried(prop).or_else(|| (prop == crate::vocab::PropId::Wakelock as u16).then_some(K::Str))
}

/// The name of the property a field of a node's own is lowered from.
pub(crate) fn named(field: Field) -> Option<&'static str> {
    let own = |row: &&(&str, Lower)| matches!(row.1, Lower::Property(f) if f == field);
    SUPPORT.iter().find(own)?.0.strip_prefix("prop.")
}

/// Both Apple hosts read property transitions. Android canvas also presents
/// layout transitions and planar rotations on painted leaves.
pub(crate) fn lookup_for(key: &str, uikit: bool, host: crate::AdmissionHost) -> Option<Lower> {
    let apple = uikit || host == crate::AdmissionHost::AppKit;
    match key {
        "style.transition" if !apple => Some(Metadata),
        "style.field_sizing" if !apple => None,
        "style.scroll_snap_stop" if !uikit => None,
        "style.resize" if host != crate::AdmissionHost::AppKit => None,
        "style.background_image" if !apple => None,
        "style.layout_transition" | "style.rotate" | "style.rotate_axis"
            if !apple && host != crate::AdmissionHost::AndroidCanvas =>
        {
            None
        }
        "style.press_haptic" if host != crate::AdmissionHost::UIKit => Some(Metadata),
        #[cfg(any(not(exact_core_product), exact_button_metrics))]
        "style.control_size" if !uikit => None,
        _ => lookup(key),
    }
}

pub(crate) fn binding(kind: exact_plan::BindingKind, id: u16) -> Option<Lower> {
    let rows = match kind {
        exact_plan::BindingKind::Prop => PROP_RULES,
        exact_plan::BindingKind::Style => STYLE_RULES,
    };
    SUPPORT.get(*rows.get(id as usize)? as usize).map(|r| r.1)
}

pub(crate) fn node(id: u8) -> Option<Lower> {
    SUPPORT
        .get(*NODE_RULES.get(id as usize)? as usize)
        .map(|r| r.1)
}

/// The table's row of a key. An opcode has no row: admission asks the links' names for it
/// where it counts the key.
pub(crate) fn lookup(key: &str) -> Option<Lower> {
    if let Some(name) = key.strip_prefix("stdlib.") {
        return exact_plan::Stdlib::from_name(name)
            .filter(|f| exact_core_eval::calls::supports(*f))
            .map(|_| Literal);
    }
    if key == "slots.init"
        || key
            .strip_prefix("types.kind.")
            .is_some_and(|name| exact_plan::TypeKind::from_name(name).is_some())
    {
        return Some(Metadata);
    }
    SUPPORT.iter().find(|(name, _)| *name == key).map(|r| r.1)
}
