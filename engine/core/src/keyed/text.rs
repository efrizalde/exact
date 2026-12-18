//! The row schema of a repeated text node and its optional published identifier.
use super::*;
use crate::codec::FieldDesc;
#[derive(Clone)]
pub struct Row<V> {
    pub key: String,
    pub text: Option<V>,
    pub test_id: Option<V>,
}
pub(super) const fn field(id: u16, wire_kind: WireKind) -> FieldDesc {
    FieldDesc {
        id,
        wire_kind,
        offset: 0,
        max_len: u32::MAX,
    }
}
const ROW: RowSchema = RowSchema {
    desc: TypeDesc {
        tag: 1,
        version: 1,
        fields: &[
            field(0, WireKind::Utf8),
            field(1, WireKind::Utf8),
            field(2, WireKind::Bool),
            field(3, WireKind::Utf8),
            field(4, WireKind::Bool),
        ],
    },
    key_field: 0,
};
impl<V> Row<V> {
    pub(super) fn fields<const N: usize>(
        self,
        text: fn(&V) -> &str,
        extra: [Scalar; N],
    ) -> Vec<Scalar> {
        let mut fields = Vec::with_capacity(ROW.desc.fields.len() + N);
        fields.extend([
            Scalar::Utf8(self.key),
            Scalar::Utf8(self.text.as_ref().map_or("", text).into()),
            Scalar::Bool(self.test_id.is_some()),
            Scalar::Utf8(self.test_id.as_ref().map_or("", text).into()),
            Scalar::Bool(self.text.is_some()),
        ]);
        fields.extend(extra);
        fields
    }
}
pub fn mount<V>(
    turn: &mut Turn<'_>,
    space: Constraints,
    rows: Vec<Row<V>>,
    text: fn(&V) -> &str,
) -> Result<SlotId, CoreFault> {
    let parent = turn.layout_node("", None, LayoutKind::Container, space, StyleSite::default())?;
    attach(turn, parent)?;
    reconcile(turn, parent, rows, text)?;
    Ok(parent)
}
pub fn attach(turn: &mut Turn<'_>, parent: SlotId) -> Result<(), CoreFault> {
    turn.mount_collection(
        parent,
        ROW,
        RowBinding {
            text_field: 1,
            render_with_position: None,
            named_text: true,
            declared_kind: None,
        },
    )
}
pub fn reconcile<V>(
    turn: &mut Turn<'_>,
    parent: SlotId,
    rows: Vec<Row<V>>,
    text: fn(&V) -> &str,
) -> Result<(), CoreFault> {
    turn.replace_keyed(
        parent,
        rows.into_iter().map(|r| r.fields(text, [])).collect(),
    )
}
pub fn role(core: &CoreSession, parent: SlotId, id: SlotId) -> Option<(bool, Option<&str>)> {
    core.collection(parent)?.row(id)?.text_role()
}
impl KeyedRow {
    pub fn text_role(&self) -> Option<(bool, Option<&str>)> {
        match &self.fields {
            RowFields::Declared(d) => {
                Some((d.has_text(), d.has_test_id().then(|| d.test_id_str())))
            }
            RowFields::Generic(s) => match s.as_ref() {
                [_, _, Scalar::Bool(named), Scalar::Utf8(name), Scalar::Bool(shown), ..] => {
                    Some((*shown, named.then_some(name.as_str())))
                }
                _ => None,
            },
        }
    }
}
pub fn named(core: &CoreSession, parent: SlotId) -> impl Iterator<Item = (SlotId, &str, bool)> {
    named_except(core, parent, |_| false)
}

/// Skip a collection whose descendants have no identifiers. Its parent may
/// still have one, as may the next sibling in the same collection.
pub fn named_except(
    core: &CoreSession,
    parent: SlotId,
    skip: impl Fn(SlotId) -> bool,
) -> impl Iterator<Item = (SlotId, &str, bool)> {
    let children = move |id| {
        if skip(id) {
            return None;
        }
        core.collection(id).map(|c| (c, c.iter()))
    };
    let mut stack: Vec<_> = children(parent).into_iter().collect();
    core::iter::from_fn(move || loop {
        let (c, cursor) = stack.last_mut()?;
        let Some(id) = cursor.next() else {
            stack.pop();
            continue;
        };
        let row = c.row(id)?;
        if let Some(next) = children(id) {
            stack.push(next);
        }
        if let Some((shown, Some(name))) = row.text_role() {
            return Some((id, name, shown));
        }
    })
}
pub fn views(
    core: &CoreSession,
    parent: SlotId,
) -> impl Iterator<Item = (&str, Option<crate::scene_delta::Text>)> {
    let scene = core.reader();
    named(core, parent).map(move |(id, name, shown)| {
        (
            name,
            shown.then(|| scene.get(id).expect("mounted row").text),
        )
    })
}
pub fn find(core: &CoreSession, parent: SlotId, test_id: &str) -> Option<SlotId> {
    named(core, parent)
        .find(|(_, name, _)| *name == test_id)
        .map(|(id, ..)| id)
}

impl Turn<'_> {
    pub(super) fn stage_row_name<const FRESH: bool>(
        &mut self,
        id: SlotId,
        fields: &[Scalar],
    ) -> Result<(), CoreFault> {
        use crate::scene_delta::StringProperty::TestId;
        let Some(Scalar::Bool(shown)) = fields.get(4) else {
            return Err(CoreFault::TypeMismatch);
        };
        if let Some(Scalar::U32(declaration)) = fields.get(5) {
            self.body_paint(id, Some(*declaration))?;
        }
        self.text_present(id, *shown)?;
        match fields {
            [_, _, Scalar::Bool(true), Scalar::Utf8(name), _, ..] => {
                self.set_string_property(id, TestId, name)
            }
            [_, _, Scalar::Bool(false), _, _, ..] if FRESH => Ok(()),
            [_, _, Scalar::Bool(false), _, _, ..] => self.clear_string_property(id, TestId),
            _ => Err(CoreFault::TypeMismatch),
        }
    }
}
