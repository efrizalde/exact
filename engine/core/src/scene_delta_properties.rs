//! Authored fields retained with one node. A text-only node has no field allocation.
use super::{columns, CoreFault, Handle, Pool, Text};
use alloc::{rc::Rc, vec::Vec};
#[path = "scene_delta_styles.rs"]
mod styles;
pub(crate) use styles::{Part, Retained};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum StringProperty {
    TestId,
    SemanticTag,
    NavigationKey,
    NavigationBack,
    Label,
    Value,
    RoleTokens,
    NavigationBar,
    NavigationScroll,
    Id,
    ImageSource,
    Href,
    Placeholder,
}

/// A node's own fields: the record a node holds when its plan sets a property with a
/// field of its own. It has no member for carried columns.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub(crate) struct Fields {
    role: Option<u32>,
    level: Option<u32>,
    strings: [Option<Text>; 13],
}

impl Fields {
    #[inline]
    fn bytes(&self) -> usize {
        2 + 4 * (usize::from(self.role.is_some()) + usize::from(self.level.is_some()))
            + self
                .strings
                .iter()
                .flatten()
                .map(|s| 4 + s.len())
                .sum::<usize>()
    }
    /// The mask, the role and level, then each string; `more` is the mask's other bits.
    #[inline]
    fn encode(&self, more: u16, bytes: &mut Vec<u8>) {
        let mask = more | u16::from(self.role.is_some()) | u16::from(self.level.is_some()) << 1;
        bytes.extend(
            self.strings
                .iter()
                .enumerate()
                .fold(mask, |bits, (i, s)| {
                    bits | u16::from(s.is_some()) << (i + 2)
                })
                .to_le_bytes(),
        );
        for value in [self.role, self.level].into_iter().flatten() {
            bytes.extend(value.to_le_bytes());
        }
        for text in self.strings.iter().flatten() {
            bytes.extend((text.len() as u32).to_le_bytes());
            text.0.read(|s| bytes.extend_from_slice(s.as_bytes()));
        }
    }
}

#[derive(Clone, Default)]
pub struct Properties(Option<Handle<Retained>>);
impl Properties {
    #[cfg(test)]
    pub(crate) fn identical(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => a.identical(b),
            (None, None) => true,
            _ => false,
        }
    }
    fn matches_retained(&self, fields: &Retained) -> bool {
        self.0.as_ref().is_some_and(|h| h.read(|old| old == fields))
    }
    pub(super) fn present(&self) -> bool {
        self.0.is_some()
    }
    pub fn role(&self) -> Option<u32> {
        self.0.as_ref()?.read(|f| f.role)
    }
    pub fn heading_level(&self) -> Option<u32> {
        self.0.as_ref()?.read(|f| f.level)
    }
    pub fn navigation_mode(text: &str) -> Result<u32, CoreFault> {
        match text {
            "auto" => Ok(0),
            "none" => Ok(1),
            "transparent" => Ok(2),
            _ => Err(CoreFault::TypeMismatch),
        }
    }
    pub fn owned(&self, field: StringProperty) -> Result<Option<alloc::string::String>, CoreFault> {
        self.string(field).map(|t| t.try_string()).transpose()
    }
    pub fn string(&self, field: StringProperty) -> Option<Text> {
        self.0.as_ref()?.read(|f| f.strings[field as usize].clone())
    }
    pub(crate) fn with_string<R>(
        &self,
        field: StringProperty,
        read: impl FnOnce(&str) -> R,
    ) -> Option<R> {
        self.0
            .as_ref()?
            .read(|f| f.strings[field as usize].as_ref().map(|t| t.with_str(read)))
    }
    pub(crate) fn has_string(&self, field: StringProperty) -> bool {
        self.0
            .as_ref()
            .is_some_and(|h| h.read(|f| f.strings[field as usize].is_some()))
    }
    pub(crate) fn string_eq(&self, field: StringProperty, expected: &str) -> bool {
        self.with_string(field, |s| s == expected) == Some(true)
    }
    /// Optional wire sections are reached through the pooled field record. An
    /// ordinary property reader always takes the same path to its field.
    pub fn style_choice(&self, field: u16) -> Option<u32> {
        self.0.as_ref()?.read(|f| f.choice(field))
    }
    pub fn style_choice_pair(&self, field: u16) -> Option<[u32; 2]> {
        self.0.as_ref()?.read(|f| f.choice_pair(field))
    }
    pub fn carried(&self) -> Option<Rc<dyn columns::Set>> {
        self.0.as_ref()?.read(columns::held)
    }
    pub fn flag(&self, column: u16) -> Option<bool> {
        match self.carried()?.get(column)? {
            columns::Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
    pub(super) fn bytes(&self) -> usize {
        self.0.as_ref().map_or(0, |h| {
            h.read(|f| {
                let parts = f.parts();
                f.bytes()
                    + usize::from(!parts.is_empty())
                    + parts.iter().map(|p| p.bytes()).sum::<usize>()
            })
        })
    }
    pub(super) fn encode(&self, bytes: &mut Vec<u8>) {
        if let Some(record) = &self.0 {
            record.read(|f| {
                let parts = f.parts();
                f.encode(u16::from(!parts.is_empty()) << 15, bytes);
                if !parts.is_empty() {
                    bytes.push(parts.iter().fold(0, |bits, part| bits | part.bit()));
                    for part in parts {
                        part.encode(bytes);
                    }
                }
            });
        }
    }
}
impl PartialEq for Properties {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => a.identical(b) || a.read(|x| b.read(|y| x == y)),
            (None, None) => true,
            _ => false,
        }
    }
}
impl Eq for Properties {}
impl core::fmt::Debug for Properties {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match &self.0 {
            Some(h) => h.read(|fields| core::fmt::Debug::fmt(fields, f)),
            None => f.write_str("{}"),
        }
    }
}
pub(crate) enum PropertyWrite {
    Role(Option<u32>),
    Heading(Option<u32>),
    String(StringProperty, Option<Text>),
    Choice(u16, u32),
    ClearChoice(u16),
    ChoicePair(u16, [u32; 2]),
    ClearChoicePair(u16),
    Section(alloc::boxed::Box<dyn Change>),
}

/// A change to an optional wire section. Only its writer links its representation.
pub(crate) trait Change {
    fn apply(&self, record: &mut Retained) -> Result<(), CoreFault>;
    fn refused(&self) -> Option<alloc::string::String>;
    fn column(&self) -> Option<(u16, Option<&columns::Value>)> {
        None
    }
}

#[derive(Default)]
pub(crate) struct RecentProperties {
    slots: [Option<Properties>; 8],
    next: usize,
}
impl RecentProperties {
    fn find(&self, fields: &Retained) -> Option<Properties> {
        self.slots
            .iter()
            .flatten()
            .find(|cached| cached.matches_retained(fields))
            .cloned()
    }
    fn remember(&mut self, props: &Properties) {
        self.slots[self.next] = Some(props.clone());
        self.next = (self.next + 1) & 7;
    }
    fn dedup(&mut self, props: &mut Properties) {
        for cached in self.slots.iter().flatten() {
            if *cached == *props {
                *props = cached.clone();
                return;
            }
        }
        self.remember(props);
    }
}

#[derive(Default)]
pub(crate) struct PropertyStorage {
    pool: Option<Pool<Retained>>,
}
impl PropertyStorage {
    fn is_noop(current: &Properties, write: &PropertyWrite) -> bool {
        match write {
            PropertyWrite::Choice(field, choice) => current.style_choice(*field) == Some(*choice),
            PropertyWrite::ClearChoice(field) => current.style_choice(*field).is_none(),
            PropertyWrite::ChoicePair(field, pair) => {
                current.style_choice_pair(*field) == Some(*pair)
            }
            PropertyWrite::ClearChoicePair(field) => current.style_choice_pair(*field).is_none(),
            PropertyWrite::Role(role) => current.role() == *role,
            PropertyWrite::Heading(level) => current.heading_level() == *level,
            PropertyWrite::String(kind, text) => match &current.0 {
                None => text.is_none(),
                Some(h) => h.read(|f| f.strings[*kind as usize] == *text),
            },
            PropertyWrite::Section(_) => false,
        }
    }

    fn apply_one(fields: &mut Retained, write: &PropertyWrite) -> Result<(), CoreFault> {
        use PropertyWrite::*;
        match write {
            String(kind, text) => {
                if fields.strings[*kind as usize] != *text {
                    fields.strings[*kind as usize] = text.clone();
                }
            }
            Role(role) => {
                if fields.role != *role {
                    fields.role = *role;
                }
            }
            Heading(level) => {
                if fields.level != *level {
                    fields.level = *level;
                }
            }
            Choice(field, choice) => styles::Choice(*field, *choice).apply(fields)?,
            ClearChoice(field) => styles::ClearChoice(*field).apply(fields)?,
            ChoicePair(field, pair) => styles::ChoicePair(*field, *pair).apply(fields)?,
            ClearChoicePair(field) => styles::ClearChoicePair(*field).apply(fields)?,
            Section(change) => change.apply(fields)?,
        }
        Ok(())
    }

    #[cfg(test)]
    fn update(
        &mut self,
        current: &Properties,
        write: &PropertyWrite,
    ) -> Result<Properties, CoreFault> {
        let mut next = current.clone();
        self.update_run_in_place(&mut next, core::iter::once(write), None)?;
        Ok(next)
    }

    pub(crate) fn update_run_in_place<'a>(
        &mut self,
        current: &mut Properties,
        mut writes: impl Iterator<Item = &'a PropertyWrite>,
        mut recent: Option<&mut RecentProperties>,
    ) -> Result<(), CoreFault> {
        // Skip equal assignments before copying or mutating a retained optional section.
        let Some(first) = writes.find(|write| !Self::is_noop(current, write)) else {
            return Ok(());
        };
        if let Some(handle) = current.0.as_ref().filter(|h| h.sole()) {
            let empty = handle.write(|fields| {
                for write in core::iter::once(first).chain(writes) {
                    Self::apply_one(fields, write)?;
                }
                fields.compact();
                Ok::<bool, CoreFault>(*fields == Retained::default())
            })?;
            if empty {
                *current = Properties::default();
            } else if let Some(cache) = recent.as_deref_mut() {
                cache.dedup(current);
            }
            return Ok(());
        }
        let mut fields = current
            .0
            .as_ref()
            .map_or_else(Retained::default, |h| h.read(Clone::clone));
        for write in core::iter::once(first).chain(writes) {
            Self::apply_one(&mut fields, write)?;
        }
        fields.compact();
        if fields == Retained::default() {
            *current = Properties::default();
            return Ok(());
        }
        if current.matches_retained(&fields) {
            return Ok(());
        }
        if let Some(cache) = recent.as_deref_mut() {
            if let Some(cached) = cache.find(&fields) {
                *current = cached;
                return Ok(());
            }
        }
        let pool = self.pool.get_or_insert_with(Pool::default);
        let next = Properties(Some(pool.put(fields)?));
        if let Some(cache) = recent {
            cache.remember(&next);
        }
        *current = next;
        Ok(())
    }
}

/// A property binding lowered by the plan, with its committed scene representation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Field {
    HostStyle(u16),
    /// One bound border on a repeated node. The high bit carries its written bit.
    Border {
        ordinal: u16,
        property: u8,
    },
    Text,
    Role,
    Heading,
    Style(crate::style_ir::StylePropId, bool),
    String(StringProperty),
    /// A carried column: its property ordinal in the kernel schema and its kind.
    Column(u16, columns::Kind),
}

const _: () = assert!(core::mem::size_of::<Field>() == 4);

impl Field {
    /// A controlled editor projects its value and placeholder into layout only
    /// after its literal sizing mode is known, in both static and keyed mounts.
    pub fn push_binding<T>(self, fields: &mut Vec<T>, binding: T) {
        if cfg!(exact_native)
            && matches!(
                self,
                Self::Style(crate::style_ir::StylePropId::FIELD_SIZING, _)
            )
        {
            fields.insert(0, binding);
        } else {
            fields.push(binding);
        }
    }

    pub fn border(ordinal: u16, p: crate::style_ir::StylePropId, written: bool) -> Option<Self> {
        if p.border_width_side().is_none() && p.border_style_side().is_none() {
            return None;
        }
        Some(Self::Border {
            ordinal,
            property: u8::try_from(p.0).ok()? | u8::from(written) << 7,
        })
    }

    /// A refused text or lookup-name binding clears the value. Any other
    /// binding refusal must abort the transaction.
    pub fn unsets_on_refusal(self) -> bool {
        matches!(self, Self::Text | Self::String(StringProperty::TestId))
    }

    pub fn set_string(
        self,
        turn: &mut crate::Turn<'_>,
        id: crate::SlotId,
        text: &str,
        roles: &[(&str, u32)],
    ) -> Result<(), CoreFault> {
        match self {
            Self::Text => turn.set_text(id, text),
            Self::String(kind) => turn.set_string_property(id, kind, text),
            Self::Role if text.trim().is_empty() => {
                turn.clear_string_property(id, StringProperty::RoleTokens)?;
                turn.set_role(id, None)
            }
            // Keep an unknown token list so the scene reader can refuse it by its spelling.
            Self::Role => {
                let role = text.split_ascii_whitespace().find_map(|word| {
                    roles
                        .iter()
                        .find(|(token, _)| token.eq_ignore_ascii_case(word))
                });
                turn.set_string_property(id, StringProperty::RoleTokens, text)?;
                turn.set_role(id, role.map(|r| r.1))
            }
            // A column is written through its link, never here.
            Self::HostStyle(_)
            | Self::Border { .. }
            | Self::Style(..)
            | Self::Heading
            | Self::Column(..) => Err(CoreFault::TypeMismatch),
        }
    }
}

/// The evaluated operand of a published field. An absent operand clears it.
#[derive(Clone, Copy)]
pub enum Operand<'a> {
    Text(&'a str),
    Bool(bool),
    Level(u32),
    Number(f64),
    /// A value that is no boolean, number or string: of no property's kind.
    Other,
}
impl Field {
    pub fn publish(
        self,
        turn: &mut crate::Turn<'_>,
        names: &mut crate::scene_names::Names,
        id: crate::SlotId,
        value: Option<Operand<'_>>,
        roles: &[(&str, u32)],
    ) -> Result<(), CoreFault> {
        self.publish_selected::<true>(turn, names, id, value, roles)
    }
    pub fn publish_selected<const STYLES: bool>(
        self,
        turn: &mut crate::Turn<'_>,
        names: &mut crate::scene_names::Names,
        id: crate::SlotId,
        value: Option<Operand<'_>>,
        roles: &[(&str, u32)],
    ) -> Result<(), CoreFault> {
        // The name index changes only after the property write has accepted the node.
        let (field, edge) = match self {
            Self::Border { ordinal, property } if STYLES => (
                Self::Style(
                    crate::style_ir::StylePropId(u16::from(property & 127)),
                    property & 128 != 0,
                ),
                Some(ordinal),
            ),
            field => (field, None),
        };
        match (field, value) {
            (Self::HostStyle(ordinal), Some(value)) if STYLES => {
                use crate::style_ir::literal::Literal;
                let value = match value {
                    Operand::Number(n) => Literal::Number(n),
                    Operand::Text(s) => Literal::Str(s),
                    _ => return Err(CoreFault::TypeMismatch),
                };
                let choice = turn
                    .session
                    .declaration(id)
                    .and_then(|declaration| turn.baked?.paint(declaration, ordinal, value))
                    .ok_or(CoreFault::MalformedStyle)?;
                turn.set_style_choice(id, ordinal, choice)
            }
            (Self::Border { .. } | Self::HostStyle(_), _) => Err(CoreFault::TypeMismatch),
            (Self::Heading, Some(Operand::Level(n))) => turn.set_heading_level(id, n),
            (Self::Style(property, written), Some(operand)) if STYLES => {
                use crate::style_ir::{
                    literal::{self, Literal},
                    StyleOperand,
                };
                let value = match operand {
                    Operand::Number(n) => Literal::Number(n),
                    Operand::Bool(b) => Literal::Bool(b),
                    Operand::Text(s) => Literal::Str(s),
                    _ => return Err(CoreFault::TypeMismatch),
                };
                let names = turn.session.layout.names();
                let scalar = literal::value_in(property, value, names);
                let declaration = if scalar.is_none() && turn.baked.is_some() {
                    turn.declaration(id)
                } else {
                    None
                };
                match scalar.or_else(|| turn.baked_style(declaration, property, written, value)) {
                    Some(typed) => {
                        if let Some(ordinal) = edge {
                            turn.set_style_choice(
                                id,
                                ordinal,
                                typed.edge_scalar().ok_or(CoreFault::TypeMismatch)?,
                            )?;
                        }
                        turn.set_style_value(
                            id,
                            property,
                            Some(StyleOperand::binding(typed, written)),
                        )
                    }
                    None if matches!(value, Literal::Str(s) if literal::clears(s))
                        || turn
                            .baked
                            .is_some_and(|b| b.clears(declaration, property, written, value)) =>
                    {
                        if let Some(ordinal) = edge {
                            turn.set_style_choice(id, ordinal, u32::MAX)?;
                        }
                        turn.set_style_value(id, property, None)
                    }
                    None => Err(CoreFault::MalformedStyle),
                }
            }
            (Self::Style(property, _), None) if STYLES => {
                if let Some(ordinal) = edge {
                    turn.set_style_choice(id, ordinal, u32::MAX)?;
                }
                turn.set_style_value(id, property, None)
            }
            (Self::Style(..), _)
            | (Self::Column(..), None)
            | (
                _,
                Some(Operand::Number(_) | Operand::Level(_) | Operand::Bool(_) | Operand::Other),
            ) => Err(CoreFault::TypeMismatch),
            (_, Some(Operand::Text(text))) => self.set_string(turn, id, text, roles),
            (Self::Heading, None) => turn.clear_heading_level(id),
            (Self::String(k), None) => turn.clear_string_property(id, k),
            (Self::Text | Self::Role, None) => self.set_string(turn, id, "", roles),
        }?;
        match (field, value) {
            (Self::HostStyle(_), _) => Ok(()),
            (Self::Border { .. }, _) => Err(CoreFault::TypeMismatch),
            (Self::Text, text) => {
                turn.text_present(id, text.is_some())?;
                names.show(id, text.is_some())
            }
            (Self::String(StringProperty::TestId), Some(Operand::Text(name))) => {
                names.rename(id, Some(name.into()))
            }
            (Self::String(StringProperty::TestId), None) => names.rename(id, None),
            _ => Ok(()),
        }
    }
}

/// Authored fields interpreted on a displayed text or input node.
pub struct DisplayFields {
    pub typography: Option<Typography>,
    pub role: Option<u32>,
    pub heading: Option<(u32, f32, u32)>,
    pub label: Option<alloc::string::String>,
    pub text: Option<alloc::string::String>,
}
impl super::TextNode {
    pub fn display_fields(&self, text: bool, input: bool) -> Result<DisplayFields, CoreFault> {
        let props = &self.properties;
        let heading = props
            .string(StringProperty::RoleTokens)
            .filter(|s| *s == "heading")
            .map(|_| {
                (
                    props.heading_level().unwrap_or(2),
                    self.layout.map_or(16., |l| l.text.size(l.font_size)),
                    self.layout
                        .filter(|l| l.text.start.weight != 0)
                        .map_or(400, |l| u32::from(l.text.start.weight)),
                )
            });
        let value = if text {
            Some(self.text.clone())
        } else if input {
            props.string(StringProperty::Value)
        } else {
            None
        };
        Ok(DisplayFields {
            typography: if text || input {
                self.typography(heading.is_some())
            } else {
                None
            },
            role: props.role(),
            heading,
            label: props.owned(StringProperty::Label)?,
            text: value
                .filter(|s| *s != "")
                .map(|s| s.try_string())
                .transpose()?,
        })
    }
    pub fn frame(&self) -> [f32; 4] {
        let [x, y, w, h, _] = self.layout.map_or([0.; 5], |l| l.points());
        [x, y, w, h]
    }
}

impl DisplayFields {
    pub fn authored_role(&self, default: u32, decorative: bool, none: u32) -> Option<u32> {
        if decorative
            && self.role.is_none_or(|r| r == default)
            && self.label.as_deref().is_none_or(str::is_empty)
        {
            Some(none)
        } else {
            self.role.filter(|r| *r != default)
        }
    }
}
pub struct ImageFields {
    pub kind: u32,
    pub source: alloc::string::String,
    pub tint: Option<[u32; 2]>,
}
impl super::TextNode {
    pub fn image(&self, resolve: fn(&str) -> &str) -> Result<Option<ImageFields>, CoreFault> {
        let Some(source) = self.properties.owned(StringProperty::ImageSource)? else {
            return Ok(None);
        };
        let symbol = source.strip_prefix("symbol:");
        let kind = if symbol.is_some() {
            2
        } else if source.starts_with("https://") || source.starts_with("http://") {
            0
        } else {
            1
        };
        let tint = symbol
            .and(self.layout)
            .filter(|l| l.text.colour())
            .map(|l| l.text.ink(l.color, l.dark));
        let source = symbol
            .map(resolve)
            .map(alloc::string::String::from)
            .unwrap_or(source);
        Ok(Some(ImageFields { kind, source, tint }))
    }
    fn typography(&self, heading: bool) -> Option<Typography> {
        let layout = self.layout?;
        let font = layout.text.size(layout.font_size);
        let leading = layout.text.start.line_height(font);
        Some(Typography {
            font: (layout.text.font() && !heading).then_some(font),
            color: layout
                .text
                .colour()
                .then(|| layout.text.ink(layout.color, layout.dark)),
            weight: layout.text.scene_weight(heading).into(),
            own_weight: layout.text.own_weight().into(),
            alignment: layout.text.alignment(layout.direction),
            direction: if layout.text.directed() {
                layout.direction as u32 + 1
            } else {
                0
            },
            #[cfg(exact_typography)]
            baseline: f32::from_bits(layout.content_baseline),
            #[cfg(not(exact_typography))]
            baseline: layout.points()[4],
            line_height: leading.unwrap_or_default(),
            has_line_height: leading.is_some(),
            #[cfg(exact_typography)]
            face: layout.text.face,
        })
    }
    pub fn paint_position(&self) -> Option<(bool, bool)> {
        self.paint_position_with_tint(false)
    }
    pub fn paint_position_with_tint(&self, tinted_image: bool) -> Option<(bool, bool)> {
        self.paint_position_for(tinted_image, true)
    }
    #[inline]
    pub fn paint_position_for(
        &self,
        host_policy: bool,
        authored_tag: bool,
    ) -> Option<(bool, bool)> {
        let l = self.layout?;
        l.parent?;
        if authored_tag
            && self
                .properties
                .string(StringProperty::SemanticTag)
                .is_some_and(|tag| tag == "dialog")
        {
            return None;
        }
        let policy = !l.sticky()
            && (host_policy
                || self
                    .properties
                    .string(StringProperty::ImageSource)
                    .is_some_and(|s| s.starts_with("symbol:")));
        (l.relative || policy).then_some((l.relative, policy))
    }
}

/// The resolved typography of one text row in point units.
pub struct Typography {
    pub font: Option<f32>,
    pub color: Option<[u32; 2]>,
    pub weight: u32,
    pub own_weight: u32,
    pub alignment: u32,
    pub direction: u32,
    pub baseline: f32,
    pub line_height: f32,
    pub has_line_height: bool,
    #[cfg(exact_typography)]
    pub face: crate::style_ir::TextFace,
}

impl crate::Turn<'_> {
    /// Collect mounted and in-turn staged split-pane sites (`NavigationKey` panes,
    /// `navigationSplit="placeholder"` boxes, and `NavigationBack` outlets) before
    /// `flush_layout()` so per-column width constraints apply in one layout turn
    /// (`LLP 1212.003` D1, `P1`).
    pub fn split_sites(&self, split_prop: u16, presentation: u16) -> crate::SplitSites {
        use crate::{journal::Write, SlotId};
        use alloc::collections::{BTreeMap, BTreeSet};
        use columns::Value as ColValue;
        let mut keyed = BTreeMap::<SlotId, u64>::new();
        let mut presentations = BTreeMap::new();
        let mut placeholders = BTreeSet::<SlotId>::new();
        let mut outlets = BTreeSet::<SlotId>::new();
        self.session.scene.reader.for_each_node(|node| {
            if let Some(Ok(visit)) = node
                .properties
                .with_string(StringProperty::NavigationKey, str::parse::<u64>)
            {
                keyed.insert(node.id, visit);
            }
            if node.properties.has_string(StringProperty::NavigationBack) {
                outlets.insert(node.id);
            }
            if let Some(set) = node.properties.carried() {
                if matches!(set.get(split_prop), Some(ColValue::Str(t)) if *t == "placeholder") {
                    placeholders.insert(node.id);
                }
                if let Some(ColValue::Str(text)) = set.get(presentation) {
                    presentations.insert(node.id, text.clone());
                }
            }
            true
        });
        for write in &self.session.scratch.writes {
            match write {
                Write::Remove(id) => {
                    keyed.remove(id);
                    presentations.remove(id);
                    placeholders.remove(id);
                    outlets.remove(id);
                }
                Write::Property(id, PropertyWrite::String(StringProperty::NavigationKey, text)) => {
                    match text
                        .as_ref()
                        .and_then(|t| t.with_str(|s| s.parse::<u64>().ok()))
                    {
                        Some(visit) => {
                            keyed.insert(*id, visit);
                        }
                        None => {
                            keyed.remove(id);
                        }
                    }
                }
                Write::Property(
                    id,
                    PropertyWrite::String(StringProperty::NavigationBack, text),
                ) => {
                    if text.is_some() {
                        outlets.insert(*id);
                    } else {
                        outlets.remove(id);
                    }
                }
                Write::Property(id, PropertyWrite::Section(change)) => {
                    if let Some((col, value)) = change.column() {
                        if col == presentation {
                            if let Some(ColValue::Str(text)) = value {
                                presentations.insert(*id, text.clone());
                            } else {
                                presentations.remove(id);
                            }
                        } else if col == split_prop {
                            if matches!(value, Some(ColValue::Str(t)) if *t == "placeholder") {
                                placeholders.insert(*id);
                            } else {
                                placeholders.remove(id);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        crate::SplitSites {
            keyed: keyed.into_iter().collect(),
            presentations,
            placeholders: placeholders.into_iter().collect(),
            outlets: outlets.into_iter().collect(),
        }
    }

    /// Resolve the first matching ID in document order before checking its role.
    pub fn has_dialog_target(
        &self,
        target_id: &str,
        popover_prop: u16,
        kind: crate::DialogTarget,
    ) -> bool {
        use crate::{journal::Write, DialogTarget};
        use alloc::collections::BTreeSet;
        if target_id.is_empty() {
            return false;
        }
        let reader = &self.session.scene.reader;
        let writes = &self.session.scratch.writes;
        let mut ids = BTreeSet::new();
        reader.for_each_node(|node| {
            if node.properties.string_eq(StringProperty::Id, target_id) {
                ids.insert(node.id);
            }
            true
        });
        for write in writes {
            match write {
                Write::Remove(slot) => {
                    ids.remove(slot);
                }
                Write::Property(slot, PropertyWrite::String(StringProperty::Id, value)) => {
                    if value.as_ref().is_some_and(|s| *s == target_id) {
                        ids.insert(*slot);
                    } else {
                        ids.remove(slot);
                    }
                }
                _ => {}
            }
        }
        let Some(slot) = ids
            .into_iter()
            .min_by_key(|&id| self.document_order(id).ok())
        else {
            return false;
        };
        if matches!(kind, DialogTarget::Anchor) {
            return true;
        }
        let props = reader.get(slot).map(|n| n.properties).unwrap_or_default();
        let mut dialog = props.string_eq(StringProperty::SemanticTag, "dialog");
        let mut alert = props.string_eq(StringProperty::RoleTokens, "alertdialog");
        let mut popover = props
            .carried()
            .is_some_and(|set| set.get(popover_prop).is_some());
        for write in writes {
            let Write::Property(id, field) = write else {
                continue;
            };
            if *id != slot {
                continue;
            }
            match field {
                PropertyWrite::String(StringProperty::SemanticTag, value) => {
                    dialog = value.as_ref().is_some_and(|s| *s == "dialog");
                }
                PropertyWrite::String(StringProperty::RoleTokens, value) => {
                    alert = value.as_ref().is_some_and(|s| *s == "alertdialog");
                }
                PropertyWrite::Section(change) => {
                    if let Some((_, value)) =
                        change.column().filter(|(col, _)| *col == popover_prop)
                    {
                        popover = value.is_some();
                    }
                }
                _ => {}
            }
        }
        match kind {
            DialogTarget::Modal => dialog || (popover && alert),
            DialogTarget::Popover => popover && !alert,
            DialogTarget::Anchor => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adjacent_properties_keep_one_record_per_node() {
        let mut session = crate::CoreSession::new(1);
        let (a, b) = session
            .turn(|t| {
                let a = t.create_text("a")?;
                let b = t.create_text("b")?;
                t.set_role(a, Some(2))?;
                t.set_style_choice(a, 5, 7)?;
                t.set_role(a, Some(3))?;
                t.set_heading_level(b, 4)?;
                t.clear_heading_level(b)?;
                Ok((a, b))
            })
            .unwrap();
        let before = session.reader();
        let fields = before.get(a).unwrap().properties;
        assert_eq!(fields.role(), Some(3));
        assert_eq!(fields.style_choice(5), Some(7));
        assert!(!before.get(b).unwrap().properties.present());
        assert_eq!(
            session.properties.pool.as_ref().unwrap().allocated_slots(),
            1
        );

        let mut stale = a;
        stale.generation += 1;
        assert!(session
            .turn(|t| {
                t.set_role(a, None)?;
                t.clear_style_choice(a, 5)?;
                t.set_role(stale, Some(9))
            })
            .is_err());
        assert_eq!(session.reader().get(a).unwrap().properties, fields);
        session
            .turn(|t| {
                t.set_role(a, None)?;
                t.clear_style_choice(a, 5)?;
                t.set_heading_level(b, 2)
            })
            .unwrap();
        assert!(!session.reader().get(a).unwrap().properties.present());
        assert_eq!(
            session.reader().get(b).unwrap().properties.heading_level(),
            Some(2)
        );
        assert_eq!(before.get(a).unwrap().properties, fields);
    }

    #[test]
    fn seeded_optional_sections_do_not_duplicate_empty_fields() {
        use PropertyWrite::*;
        let mut storage = PropertyStorage::default();
        let initial = Properties::default();
        let mut styled = storage.update(&initial, &Choice(7, 4)).unwrap();
        styled = storage.update(&styled, &ChoicePair(3, [2, 5])).unwrap();
        let both = storage.update(&styled, &Role(Some(9))).unwrap();
        assert_eq!(both.role(), Some(9));
        assert_eq!(both.style_choice(7), Some(4));
        let ordinary = storage.update(&both, &ClearChoice(7)).unwrap();
        let ordinary = storage.update(&ordinary, &ClearChoicePair(3)).unwrap();
        assert_eq!(ordinary, storage.update(&initial, &Role(Some(9))).unwrap());
        let reversed = storage.update(&ordinary, &ChoicePair(3, [2, 5])).unwrap();
        let reversed = storage.update(&reversed, &Choice(7, 4)).unwrap();
        assert_eq!(reversed, both);
        let mut bytes = Vec::new();
        both.encode(&mut bytes);
        assert_eq!(&bytes[..6], &[1, 128, 9, 0, 0, 0]);
        let cleared = storage.update(&both, &Role(None)).unwrap();
        assert_eq!(cleared, styled);
        for record in [&styled, &cleared] {
            let mut bytes = Vec::new();
            record.encode(&mut bytes);
            assert_eq!(bytes.len(), record.bytes());
            assert_eq!(&bytes[..2], &[0, 128]);
            assert_eq!(record.style_choice_pair(3), Some([2, 5]));
            assert!(record.0.as_ref().unwrap().read(|r| r.own().is_none()));
        }
        let cleared = storage.update(&cleared, &ClearChoicePair(3)).unwrap();
        assert_eq!(storage.update(&cleared, &ClearChoice(7)).unwrap(), initial);
    }

    /// A node that sets only a property with a field of its own holds no word for carried
    /// columns: its record is its role, its level and its strings, and what the node
    /// holds of a record is one pooled handle, as before a node could carry a column.
    #[test]
    fn a_field_record_holds_no_word_for_columns() {
        use core::mem::size_of;
        let own = size_of::<(Option<u32>, Option<u32>, [Option<Text>; 13])>();
        assert_eq!(size_of::<Fields>(), own);
        assert_eq!(size_of::<Retained>(), own);
        assert_eq!(
            size_of::<Properties>(),
            size_of::<Option<Handle<Retained>>>()
        );
        // A session's storage is its pool alone, as before a node could carry a column,
        // and a staged write is no larger for the column it may be.
        assert_eq!(
            size_of::<PropertyStorage>(),
            size_of::<Option<Pool<Retained>>>()
        );
        let string = size_of::<(StringProperty, Option<Text>)>();
        assert!(size_of::<PropertyWrite>() <= string + size_of::<u64>());
    }
}
