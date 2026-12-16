//! A stable field mount gets its initial text once. Delayed engine
//! frames may change the geometry but never overwrite a live draft.
mod admit;
#[cfg(test)]
#[path = "../tests/edits/mod.rs"]
mod edits;
pub use admit::{AppPlan, FormPlan, Keyboard};
use display::{Host, Painted, Rect};
use exact_scene::{flag, Font, Kind, Text, TextColour};
use exact_windows_editor::{Edit, Field};
use std::sync::Arc;

#[derive(Clone)]
pub struct Face {
    pub field: Field,
    pub area: Rect,
    pub label: String,
    pub placeholder: Option<(String, u32)>,
    pub read_only: bool,
    pub secure: bool,
    pub multiline: bool,
    pub submit: bool,
    pub max_length: Option<u32>,
    pub keyboard: Option<Keyboard>,
    pub initial: Arc<str>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ButtonId {
    pub session: u64,
    pub generation: u32,
    pub node: u32,
}

pub struct Button {
    pub id: ButtonId,
    pub index: usize,
    pub area: Rect,
    pub caption: String,
}

pub struct Label {
    pub area: Rect,
    pub text: String,
    pub size: f32,
    pub color: u32,
}

pub struct Page {
    pub painted: Painted,
    pub fields: Vec<Face>,
    pub buttons: Vec<Button>,
    pub labels: Vec<Label>,
    pub revision: u64,
}

struct Mount {
    field: Field,
    // End of the last accepted splice in UTF-16 units and UTF-8 bytes.
    // Admission guarantees that only this field writes its slot.
    cursor: (usize, usize),
    #[cfg(test)]
    visited: std::cell::Cell<usize>,
    accepted: u64,
    read_only: bool,
    secure: bool,
    multiline: bool,
    keyboard: Option<Keyboard>,
    initial: Arc<str>,
}

pub struct Form {
    host: Host<(), (), false, false, false>,
    fields: Vec<Mount>,
    buttons: Vec<(ButtonId, usize)>,
    initial: u64,
    shown: Option<u64>,
    desired: (u32, u32),
}

impl FormPlan {
    pub fn open(self, size: (u32, u32)) -> Result<Form, String> {
        let host: Host<(), (), false, false, false> =
            Host::boot_product(self.plan, "/", (), (), size, admit::LINKS)?;
        let snap = host.snapshot();
        let header = &snap.header;
        let mut fields = Vec::new();
        let mut buttons = Vec::new();
        for node in snap.reading_order() {
            let row = snap.item(node).unwrap().node;
            if Kind::of(row.kind) == Some(Kind::Button) {
                let id = ButtonId {
                    session: header.session,
                    generation: header.generation,
                    node,
                };
                buttons.push((id, fields.len() + buttons.len()));
            }
            if Kind::of(row.kind) != Some(Kind::Field) {
                continue;
            }
            let meta = &host.companion().nodes[&node];
            let secure = meta.secure;
            let read_only = meta.preferences.as_ref().is_some_and(|p| p.read_only);
            let keyboard = meta
                .preferences
                .as_ref()
                .and_then(|prefs| prefs.input_mode.as_deref())
                .map(Keyboard::parse)
                .transpose()?;
            if secure && meta.placeholder.is_some() {
                return Err("omit the placeholder on password fields".into());
            }
            if secure && keyboard.is_some() {
                return Err("omit inputmode on password fields".into());
            }
            let multiline = row.flags & flag::FIELDMULTILINE != 0;
            let value = host.field_text(node);
            if row.flags & (flag::EDITABLE | flag::DISABLED) != flag::EDITABLE
                || (secure && (read_only || !value.is_empty() || multiline))
                || (!multiline && value.contains(['\r', '\n']))
            {
                return Err("use enabled fields with valid initial text".into());
            }
            fields.push(Mount {
                cursor: (0, 0),
                #[cfg(test)]
                visited: Default::default(),
                field: Field {
                    session: header.session,
                    generation: header.generation.into(),
                    node,
                },
                accepted: 0,
                read_only,
                secure,
                multiline,
                keyboard,
                initial: Arc::from(value),
            });
        }
        if fields.len() != self.fields || buttons.len() != self.buttons {
            return Err("make every field and button visible at startup".into());
        }
        Ok(Form {
            initial: header.revision,
            host,
            fields,
            buttons,
            shown: None,
            desired: size,
        })
    }
}

impl Form {
    pub fn open(size: (u32, u32)) -> Result<Self, String> {
        FormPlan::profile()?.open(size)
    }

    pub fn resize(&mut self, size: (u32, u32)) -> Result<(), String> {
        self.desired = size;
        // Each published scene still needs a frame at its original dimensions.
        if size != self.host.size() && self.shown == Some(self.host.snapshot().header.revision) {
            self.host.resize(size)?;
        }
        Ok(())
    }

    pub fn size(&self) -> (u32, u32) {
        self.host.size()
    }

    fn displayed(&self, revision: u64) -> bool {
        revision >= self.initial && self.shown.is_some_and(|shown| revision <= shown)
    }

    pub fn press(&mut self, id: ButtonId, displayed: u64) -> Result<(), String> {
        if !self.displayed(displayed) || !self.buttons.iter().any(|&(button, _)| button == id) {
            return Err("press requires a displayed button".into());
        }
        self.host.press(id.node)
    }

    pub fn submit(&mut self, field: Field, displayed: u64, revision: u64) -> Result<(), String> {
        if !self.displayed(displayed)
            || !self
                .fields
                .iter()
                .any(|m| m.field == field && !m.multiline && !m.secure && m.accepted == revision)
            || !self.host.companion().nodes[&field.node].has_submit
        {
            return Err("submit requires the current single-line draft".into());
        }
        self.host.submit(field.node)
    }

    pub fn edit(&mut self, edit: Edit) -> Result<(), String> {
        if !self.displayed(edit.displayed) {
            return Err("unseen field edit".into());
        }
        let mount = self
            .fields
            .iter_mut()
            .find(|m| m.field == edit.field)
            .ok_or("wrong field mount")?;
        if mount.read_only {
            return Err("cannot edit a read-only field".into());
        }
        if edit.revision != mount.accepted + 1 {
            return Err("out of order field edit".into());
        }
        let draft = self.host.field_text(mount.field.node);
        #[cfg(test)]
        mount.visited.set(0);
        let (from, to) = (edit.replaced.start, edit.replaced.end);
        if from > to {
            return Err("reversed UTF-16 range".into());
        }
        // Anchor the second walk at the nearer of the last splice and
        // the start we just checked. Either walk can cross a surrogate.
        let byte_at = |target: usize, other| {
            let (units, byte) = [mount.cursor, other]
                .into_iter()
                .min_by_key(|&(at, _)| at.abs_diff(target))?;
            let (left, right) = draft.split_at_checked(byte)?;
            let back = units > target;
            let mut chars = if back { left } else { right }.chars();
            let mut distance = units.abs_diff(target);
            while distance > 0 {
                let ch = if back {
                    chars.next_back()
                } else {
                    chars.next()
                }?;
                distance = distance.checked_sub(ch.len_utf16())?;
                #[cfg(test)]
                mount.visited.set(mount.visited.get() + 1);
            }
            let rest = chars.as_str().len();
            Some(if back { rest } else { draft.len() - rest })
        };
        let start = byte_at(from, (0, 0)).ok_or("invalid UTF-16 start")?;
        let end = byte_at(to, (from, start)).ok_or("invalid UTF-16 end")?;
        let value = [&draft[..start], &edit.inserted, &draft[end..]].concat();
        self.host.enter(mount.field.node, value)?;
        mount.cursor = (
            from + edit.inserted.encode_utf16().count(),
            start + edit.inserted.len(),
        );
        mount.accepted = edit.revision;
        Ok(())
    }

    pub fn stage(&self) -> Result<Page, String> {
        let snap = self.host.snapshot();
        let mut fields = Vec::new();
        let mut labels = Vec::new();
        let mut buttons = Vec::new();
        let mut mounts = self.fields.iter();
        let painted = self.host.stage_with(|node, kind, area| {
            match kind {
                Kind::Button => buttons.push(Button {
                    id: ButtonId {
                        session: snap.header.session,
                        generation: snap.header.generation,
                        node,
                    },
                    index: fields.len() + buttons.len(),
                    area,
                    caption: snap.name(node).unwrap_or_default(),
                }),
                Kind::Field => {
                    let field = Field {
                        session: snap.header.session,
                        generation: snap.header.generation.into(),
                        node,
                    };
                    let mount = mounts.next();
                    let companion = self.host.companion();
                    let meta = &companion.nodes[&node];
                    fields.push(Face {
                        field,
                        initial: mount.map(|m| m.initial.clone()).unwrap_or_default(),
                        keyboard: mount.and_then(|m| m.keyboard),
                        area,
                        label: snap.name(node).unwrap_or_default(),
                        placeholder: meta
                            .placeholder
                            .as_ref()
                            .filter(|text| !text.is_empty())
                            .map(|hint| {
                                let color = meta
                                    .preferences
                                    .as_ref()
                                    .and_then(|prefs| prefs.placeholder_colour)
                                    .map_or(0x58697aff, |pair| pair[0]);
                                (hint.clone(), color)
                            }),
                        read_only: meta.preferences.as_ref().is_some_and(|p| p.read_only),
                        secure: meta.secure,
                        submit: meta.has_submit,
                        max_length: meta.preferences.as_ref().and_then(|prefs| prefs.max_length),
                        multiline: snap.item(node).unwrap().node.flags & flag::FIELDMULTILINE != 0,
                    });
                }
                Kind::Text => {
                    if let Some((_, text)) = snap.row::<Text>(node) {
                        let size = snap.row::<Font>(node).map_or(16., |(f, _)| f.size);
                        // A role stores zero in the literal color slot. A literal
                        // transparent color must still draw no ink.
                        let color = snap
                            .row::<exact_scene::ColourRoles>(node)
                            .and_then(|(roles, _)| (roles.text as u8).checked_sub(1))
                            .and_then(exact_schema::metrics::role_of)
                            .map(|role| role.neutral_light)
                            .or_else(|| snap.row::<TextColour>(node).map(|(c, _)| c.light))
                            .unwrap_or(0x000000ff);
                        labels.push(Label {
                            area,
                            text: text.clone(),
                            size,
                            color,
                        });
                    }
                }
                _ => return false,
            }
            true
        });
        if fields.len() != self.fields.len()
            || fields.iter().zip(&self.fields).any(|(f, m)| {
                f.field != m.field
                    || f.secure != m.secure
                    || f.read_only != m.read_only
                    || f.multiline != m.multiline
            })
        {
            return Err("the form changed its field mounts".into());
        }
        if buttons
            .iter()
            .map(|b| (b.id, b.index))
            .ne(self.buttons.iter().copied())
            || buttons.iter().any(|b| b.caption.is_empty())
            || painted.controls.len() != fields.len() + buttons.len()
        {
            return Err("the form changed its controls".into());
        }
        let (width, height) = self.size();
        for (i, control) in painted.controls.iter().enumerate() {
            let r = control.rect;
            if r.w <= 20
                || r.h <= 16
                || r.x < 0
                || r.y < 0
                || r.x.saturating_add(r.w) > width as i32
                || r.y.saturating_add(r.h) > height as i32
                || r.intersect(control.clip) != r
                || painted.controls[..i]
                    .iter()
                    .any(|other| !other.rect.intersect(r).is_empty())
            {
                return Err(
                    "give each field and button room inside the window without overlap".into(),
                );
            }
        }
        Ok(Page {
            painted,
            fields,
            buttons,
            labels,
            revision: snap.header.revision,
        })
    }

    /// Acknowledging this frame can release another revision immediately.
    /// Return true when the presenter owes the app another frame.
    pub fn present(&mut self, painted: Painted) -> Result<bool, String> {
        self.shown = Some(self.host.snapshot().header.revision);
        self.host.present(painted)?;
        self.resize(self.desired)?;
        Ok(self.host.stale())
    }
}
