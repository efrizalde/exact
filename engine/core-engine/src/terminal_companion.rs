//! Revision-stamped companion metadata for `host/terminal` (LLP 1211 D3).
//!
//! Captured atomically alongside `take_revision()` and linked only when a host calls
//! [`CoreEngine::take_revision_with_terminal`], leaving `scene/tables/scene.json`
//! untouched and costing zero bytes in mobile and web builds (P9, P12).

use super::*;
use alloc::collections::BTreeMap;
use exact_core::scene_delta::StringProperty;
pub use exact_core_plan::terminal_surface::Sample as TerminalSurfaceSample;
use exact_core_plan::vocab::PropId;

/// Per-node presentation facts read by `host/terminal` alongside `exact_scene::Snapshot`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalNodeMeta {
    pub id: Option<String>,
    pub test_id: Option<String>,
    pub href: Option<String>,
    pub placeholder: Option<String>,
    pub value: Option<String>,
    pub image_source: Option<String>,
    pub semantic_tag: Option<String>,
    pub aria_keyshortcuts: Option<String>,
    pub secure: bool,
    pub role_log: bool,
    pub aria_busy: bool,
    pub markup_markdown: bool,
    pub has_press: bool,
    pub has_key: bool,
    pub negative_tab_index: bool,
    pub border_style: [u8; 4],
    pub opacity: f32,
    pub text_decoration_line: u8,
    pub font_slant: u8,
    pub white_space: u8,
    pub text_overflow: u8,
    pub content_bottom: Option<f32>,
}

impl TerminalNodeMeta {
    fn plain() -> Self {
        Self {
            opacity: 1.0,
            ..Default::default()
        }
    }
}

/// Companion snapshot locked to a specific `exact_scene::Revision` sequence number.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalCompanion {
    pub revision: u64,
    pub open_modals: Vec<String>,
    pub nodes: BTreeMap<u32, TerminalNodeMeta>,
}

fn carried_str(row: &exact_core::scene_delta::TextNode, prop: PropId) -> Option<String> {
    let set = row.properties.carried()?;
    match set.get(prop as u16)? {
        exact_core::scene_delta::columns::Value::Str(s) => s.try_string().ok(),
        _ => None,
    }
}

fn negative_tab_index(row: &exact_core::scene_delta::TextNode) -> bool {
    row.properties.carried().is_some_and(|set| {
        matches!(set.get(PropId::TabIndex as u16),
            Some(exact_core::scene_delta::columns::Value::Int(index)) if *index < 0)
    })
}

fn carried_bool(row: &exact_core::scene_delta::TextNode, prop: PropId) -> bool {
    let Some(set) = row.properties.carried() else {
        return false;
    };
    match set.get(prop as u16) {
        Some(exact_core::scene_delta::columns::Value::Bool(b)) => *b,
        Some(exact_core::scene_delta::columns::Value::Str(s)) => {
            s.with_str(|t| t.eq_ignore_ascii_case("true"))
        }
        _ => false,
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// Construct a `CoreEngine` configured for a terminal plan using
    /// `exact_core_link::terminal()` (`StyleColumn::Terminal` + cell-quantized layout).
    pub fn open_terminal(
        plan: Plan,
        id: u64,
        platform: Box<dyn exact_scene::text::StyledPlatform>,
        viewport: Viewport,
        links: Links,
    ) -> Result<Self, String> {
        Self::product(
            plan,
            id,
            HostInputs {
                viewport,
                platform,
                column: exact_core_plan::StyleColumn::Terminal,
            },
            links,
        )
    }

    /// Bind a fixed population to the numbers issued to its mounted slots.
    pub fn project_positions(&mut self) -> Option<()> {
        self.session
            .as_mut()?
            .project_positions(|slot| self.view.numbers.held(slot))
    }

    pub fn presentation_offsets(&self) -> Option<(u64, &[(u32, i16, i16)])> {
        self.session.as_ref()?.presentation_offsets()
    }

    /// Dialog IDs currently opened via `showModal(...)`.
    pub fn open_modals(&self) -> Vec<String> {
        self.session
            .as_ref()
            .and_then(|s| s.open_modals())
            .map(|m| m.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Update the synchronous `exactSurface("terminal")` resource sample without triggering
    /// a layout resize (LLP 1211 D6).
    pub fn update_terminal_surface(
        &mut self,
        sample: TerminalSurfaceSample,
    ) -> Result<bool, String> {
        let Some(session) = self.session.as_mut() else {
            return Ok(false);
        };
        let changed = session
            .update_terminal_surface(sample)
            .map_err(|e| format!("terminal surface update failed: {e:?}"))?;
        if changed {
            self.view.status.changed(false);
        }
        Ok(changed)
    }

    /// Take the next pending scene revision paired atomically with its revision-stamped
    /// [`TerminalCompanion`] metadata (LLP 1211 D3).
    pub fn take_revision_with_terminal(
        &mut self,
        previous: Option<&TerminalCompanion>,
    ) -> Result<Option<(Revision, TerminalCompanion)>, String> {
        self.take_companion::<false>(previous)
    }

    /// The pixel painter reads plain, passive boxes directly from the scene.
    /// Their missing companion entry means opaque, with no extra properties.
    pub fn take_revision_with_display(
        &mut self,
        previous: Option<&TerminalCompanion>,
    ) -> Result<Option<(Revision, TerminalCompanion)>, String> {
        self.take_companion::<true>(previous)
    }

    fn take_companion<const SPARSE: bool>(
        &mut self,
        previous: Option<&TerminalCompanion>,
    ) -> Result<Option<(Revision, TerminalCompanion)>, String> {
        #[cfg(not(exact_native))]
        let was_ready = self
            .session
            .as_ref()
            .is_some_and(|s| self.view.status.ready(s.core()));
        if let Some(rev) = self.take_revision()? {
            let companion = self.extract_terminal_companion::<SPARSE>(rev.header.revision);
            return Ok(Some((rev, companion)));
        }
        #[cfg(not(exact_native))]
        if was_ready
            && previous.is_some_and(|prev| self.has_terminal_metadata_change::<SPARSE>(prev))
        {
            let roots = self
                .view
                .last
                .as_ref()
                .map(|proj| proj.tables.roots.clone())
                .unwrap_or_default();
            let rev = self.view.scene.empty_delta(&roots)?;
            let session = self.session.as_mut().expect("a booted session");
            session
                .taken(&mut self.view.status, Some(rev.header.revision))
                .map_err(|e| format!("freeze published core epoch: {e:?}"))?;
            let companion = self.extract_terminal_companion::<SPARSE>(rev.header.revision);
            return Ok(Some((rev, companion)));
        }
        Ok(None)
    }

    #[cfg(not(exact_native))]
    fn has_terminal_metadata_change<const SPARSE: bool>(
        &self,
        previous: &TerminalCompanion,
    ) -> bool {
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let reader = session.style_reader();
        let Some(updates) = reader
            .pending_updates()
            .or_else(|| reader.pending_change().map(|c| c.updated))
        else {
            return false;
        };
        let plain = TerminalNodeMeta::plain();
        for row in &updates {
            let Some(node_num) = self.view.numbers.held(row.id) else {
                continue;
            };
            let prev = match previous.nodes.get(&node_num) {
                Some(meta) => meta,
                None if SPARSE => &plain,
                None => continue,
            };
            if negative_tab_index(row) != prev.negative_tab_index {
                return true;
            }
            let Some((_, site)) = self.view.sites.site(session.core(), row.id) else {
                continue;
            };
            let frame = reader.host_frame(row);
            let next = reader
                .paint(site.declaration, row, [frame[2], frame[3]])
                .and_then(|paint| paint.opacity)
                .or_else(|| reader.computed_style(row.id).map(|style| style.opacity()))
                .unwrap_or(1.0);
            if next.to_bits() != prev.opacity.to_bits() {
                return true;
            }
        }
        false
    }

    /// Drain host commands emitted by committed actions (`close`, `openURL`,
    /// `scrollIntoView`, `scrollBy`, `focus`, `blur`, `setScheme`, `showModal`).
    pub fn drain_terminal_commands(&mut self) -> Vec<(String, Vec<exact_plan::Value>)> {
        let mut out = Vec::new();
        #[cfg(not(exact_core_no_std))]
        if const { SELECT & exact_core_plan::HOST_COMMANDS != 0 } {
            for cmd in core::mem::take(&mut self.window.pending_host_commands) {
                match cmd {
                    // The terminal collects its own scroll commands.
                    crate::state::PendingHostCommand::Share(_)
                    | crate::state::PendingHostCommand::RevealInsets(..)
                    | crate::state::PendingHostCommand::ScrollBy(..)
                    | crate::state::PendingHostCommand::SelectionRange(..)
                    | crate::state::PendingHostCommand::Reveal(..) => continue,
                    crate::state::PendingHostCommand::FocusWindow => {
                        out.push(("focus".into(), Vec::new()));
                    }
                    crate::state::PendingHostCommand::HideWindow => {
                        out.push(("hideWindow".into(), Vec::new()));
                    }
                    crate::state::PendingHostCommand::ExitFullscreen => {
                        out.push(("exitFullscreen".into(), Vec::new()));
                    }
                    crate::state::PendingHostCommand::SetWindowOpacity(bits) => {
                        let value = exact_plan::Value::Number(f32::from_bits(bits).into());
                        out.push(("setWindowOpacity".into(), alloc::vec![value]));
                    }
                    crate::state::PendingHostCommand::Focus(id) => {
                        out.push(("focus".into(), alloc::vec![exact_plan::Value::str(&id)]));
                    }
                    crate::state::PendingHostCommand::ReplaceText(..) => {
                        unreachable!("range replacement is only drained on Apple hosts")
                    }
                    crate::state::PendingHostCommand::SelectText(id) => {
                        out.push((
                            "selectText".into(),
                            alloc::vec![exact_plan::Value::str(&id)],
                        ));
                    }
                    crate::state::PendingHostCommand::Blur => {
                        out.push(("blur".into(), Vec::new()));
                    }
                    crate::state::PendingHostCommand::OpenUrl(url) => {
                        out.push(("openURL".into(), alloc::vec![exact_plan::Value::str(&url)]));
                    }
                    crate::state::PendingHostCommand::SetScheme(scheme) => {
                        let name = match scheme {
                            1 => "light",
                            2 => "dark",
                            _ => "system",
                        };
                        out.push((
                            "setScheme".into(),
                            alloc::vec![exact_plan::Value::str(name)],
                        ));
                    }
                }
            }
        }
        if let Some(s) = self.session.as_mut() {
            out.extend(s.drain_commands());
        }
        out
    }

    /// Dispatch a keyboard chord to `node` (bubbling through ancestors up to `modal_node`
    /// when a modal dialog is active). Returns `Ok(true)` only when a bound `key` handler
    /// actually mutated state, enqueued a host command, or changed open modals — so an
    /// unhandled chord falls through cleanly to host `Ctrl-C`, `Tab`, and `Escape`.
    pub fn dispatch_terminal_key(
        &mut self,
        node: Option<u32>,
        modal_node: Option<u32>,
        chord: &str,
    ) -> Result<bool, String> {
        let Some(session) = self.session.as_mut() else {
            return Ok(false);
        };
        let raw_reader = session.reader();
        let modal_slot = modal_node.and_then(|n| self.view.numbers.resolve(&raw_reader, n));
        let mut target_slot = node.and_then(|n| self.view.numbers.resolve(&raw_reader, n));
        let mut chosen = None;
        while let Some(slot) = target_slot {
            if session.handler(slot, exact_plan::EventKind::Key).is_some() {
                chosen = Some(slot);
                break;
            }
            if modal_slot == Some(slot) {
                break;
            }
            target_slot = raw_reader
                .get(slot)
                .and_then(|r| r.layout)
                .and_then(|l| l.parent);
        }
        // Fallback: when a modal is open, never bubble out to the page root; check only
        // the modal root itself. Otherwise fall back to root slots.
        if chosen.is_none() {
            if let Some(ms) = modal_slot {
                if session.handler(ms, exact_plan::EventKind::Key).is_some() {
                    chosen = Some(ms);
                }
            } else {
                for &root in &self.view.sites.roots {
                    if session.handler(root, exact_plan::EventKind::Key).is_some() {
                        chosen = Some(root);
                        break;
                    }
                }
            }
        }
        let Some(slot) = chosen else {
            return Ok(false);
        };
        let cmds_before = session.commands().len();
        let font_before = session.root_font_preference();
        let modals_before = session.open_modals().map(<[String]>::to_vec);
        let work_before = session.queued_terminal_work_count();
        let changed = session
            .dispatch_at(
                slot,
                exact_plan::EventKind::Key,
                Some(exact_plan::Value::str(chord)),
                None,
            )
            .map_err(|e| format!("key dispatch failed: {e:?}"))?;
        let routed = ROUTES && self.plan.router.is_some_and(|s| changed.contains(&s));
        if routed {
            routing::reproject::<DATA, ROUTES, SELECT>(
                &self.plan,
                session,
                self.window.split_geometry(),
                &mut self.url,
                &mut self.view.entries,
                &self.view.covered,
            );
        }
        let acted = !changed.is_empty()
            || session.root_font_preference() != font_before
            || session.commands().len() > cmds_before
            || session.open_modals().map(<[String]>::to_vec) != modals_before
            || session.queued_terminal_work_count() > work_before;
        if acted || routed {
            self.view.status.changed(routed);
        }
        Ok(acted)
    }

    /// Programmatically close an open modal `id` without firing `EventKind::Cancel`.
    pub fn close_terminal_modal_silently(&mut self, modal_id: &str) -> bool {
        let Some(session) = self.session.as_mut() else {
            return false;
        };
        let closed = session.close_modal(modal_id);
        if closed {
            self.view.status.changed(false);
        }
        closed
    }

    /// Close an open modal `id` on user dismissal (Escape / backdrop) and fire
    /// `EventKind::Cancel` on its dialog node only when it transitioned from open to closed.
    pub fn dismiss_terminal_modal(
        &mut self,
        modal_id: &str,
        dialog_node: Option<u32>,
    ) -> Result<bool, String> {
        let Some(session) = self.session.as_mut() else {
            return Ok(false);
        };
        let closed = session.close_modal(modal_id);
        if closed {
            self.view.status.changed(false);
            if let Some(node) = dialog_node {
                let raw_reader = session.reader();
                if let Some(slot) = self.view.numbers.resolve(&raw_reader, node) {
                    if session
                        .handler(slot, exact_plan::EventKind::Cancel)
                        .is_some()
                    {
                        let changed = session
                            .dispatch_at(slot, exact_plan::EventKind::Cancel, None, None)
                            .map_err(|e| format!("cancel dispatch failed: {e:?}"))?;
                        let routed =
                            ROUTES && self.plan.router.is_some_and(|s| changed.contains(&s));
                        if routed {
                            routing::reproject::<DATA, ROUTES, SELECT>(
                                &self.plan,
                                session,
                                self.window.split_geometry(),
                                &mut self.url,
                                &mut self.view.entries,
                                &self.view.covered,
                            );
                            self.view.status.changed(true);
                        }
                    }
                }
            }
        }
        Ok(closed)
    }

    fn extract_terminal_companion<const SPARSE: bool>(&self, revision: u64) -> TerminalCompanion {
        let Some(session) = self.session.as_ref() else {
            return TerminalCompanion {
                revision,
                ..Default::default()
            };
        };
        let open_modals = session
            .open_modals()
            .map(<[String]>::to_vec)
            .unwrap_or_default();
        let reader = session.style_reader();
        let raw_reader = session.reader();
        let mut nodes = BTreeMap::new();
        let plain = TerminalNodeMeta::plain();
        for item in self.view.last.iter().flat_map(|p| p.tables.items.iter()) {
            let node_num = item.node.node;
            let box_size = [item.node.width, item.node.height];
            let Some(slot_id) = self.view.numbers.resolve(&raw_reader, node_num) else {
                continue;
            };
            let Some(row) = raw_reader.get(slot_id) else {
                continue;
            };
            let site_info = self.view.sites.site(session.core(), slot_id);
            let mut meta = TerminalNodeMeta::plain();
            meta.id = row.properties.owned(StringProperty::Id).ok().flatten();
            meta.test_id = row
                .properties
                .owned(StringProperty::TestId)
                .ok()
                .flatten()
                .or_else(|| {
                    session
                        .role(slot_id)
                        .and_then(|(_, name)| name.map(str::to_owned))
                });
            meta.href = row
                .properties
                .owned(StringProperty::Href)
                .ok()
                .flatten()
                .filter(|s| !s.is_empty());
            meta.placeholder = row
                .properties
                .owned(StringProperty::Placeholder)
                .ok()
                .flatten();
            meta.value = row.properties.owned(StringProperty::Value).ok().flatten();
            meta.image_source = row
                .properties
                .owned(StringProperty::ImageSource)
                .ok()
                .flatten();
            meta.semantic_tag = row
                .properties
                .owned(StringProperty::SemanticTag)
                .ok()
                .flatten();
            meta.aria_keyshortcuts = carried_str(&row, PropId::AccessibilityKeyShortcuts);
            meta.negative_tab_index = negative_tab_index(&row);
            meta.aria_busy = carried_bool(&row, PropId::AccessibilityBusy);
            meta.markup_markdown = carried_str(&row, PropId::Markup)
                .is_some_and(|m| m.eq_ignore_ascii_case("markdown"));
            let role_tokens = row
                .properties
                .owned(StringProperty::RoleTokens)
                .ok()
                .flatten();
            meta.role_log = row.properties.role() == Some(exact_scene::Role::Log as u32)
                || role_tokens
                    .as_deref()
                    .is_some_and(|r| r.split_ascii_whitespace().any(|t| t == "log"));
            if let Some((_, site)) = site_info {
                let ctrl = self.view.sites.control(site);
                meta.secure = ctrl.is_some_and(|t| t.eq_ignore_ascii_case("password"));
                if site.declaration != exact_core_plan::lists::VIEW {
                    let decl = exact_plan::NodesId(site.declaration);
                    for h in self.plan.node(decl).handlers.iter() {
                        let hr = self.plan.handler(h);
                        match hr.event {
                            exact_plan::EventKind::Press => meta.has_press = true,
                            exact_plan::EventKind::Key => meta.has_key = true,
                            _ => {}
                        }
                    }
                }
            }
            if let Some(style) = reader.computed_style(slot_id) {
                meta.border_style = style.border_style;
                meta.font_slant = style.text.face.slant;
                meta.opacity = style.opacity();
                meta.text_decoration_line = style.text_decoration_line();
                meta.white_space = style.white_space();
                meta.text_overflow = style.text_overflow();
            }
            if let Some(opacity) = site_info
                .and_then(|(_, site)| reader.paint(site.declaration, &row, box_size))
                .and_then(|paint| paint.opacity)
            {
                meta.opacity = opacity;
            }
            if let Some(ext) = reader.reader_extended(slot_id) {
                if let Some(scroll) = ext.scroll() {
                    meta.content_bottom = Some(scroll.overflow_bottom as f32 / 64.0);
                }
            }
            use exact_scene::{flag, Kind};
            let active = flag::EDITABLE | flag::FOCUSABLE | flag::PRESSABLE | flag::SCROLLS;
            if SPARSE
                && Kind::of(item.node.kind) == Some(Kind::Box)
                && item.node.flags & active == 0
                && meta == plain
            {
                continue;
            }
            nodes.insert(node_num, meta);
        }
        TerminalCompanion {
            revision,
            open_modals,
            nodes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_engine_api::{Acknowledgement, Engine, Metrics, StyledPlatform, Verdict, Viewport};

    struct Cell;
    impl StyledPlatform for Cell {
        fn measure(&self, _r: &exact_scene::text::Measurement<'_>) -> Metrics {
            Metrics {
                width: 24.,
                height: 16.,
                baseline: 12.,
            }
        }
    }

    #[test]
    fn terminal_companion_emits_paint_opacity_and_boots_typography_with_grid() {
        let source = "\
component App
  state dim = true
  state lift = false
  action onKey(k: string)
    if k == \"t\"
      dim = !dim
    if k == \"z\"
      lift = !lift
  view
    column display=\"grid\" grid-template-columns=\"80px 1fr\" keydown=onKey
      text \"dim\" testId=\"dim\" opacity=(dim ? 0.5 : 0.9) white-space=\"nowrap\"
      view
        view z-index=(lift ? 2 : 1)
          text \"static\"
";
        let plan = contract::compile(source).unwrap();
        let mut engine: CoreEngine = CoreEngine::open_terminal(
            plan,
            1,
            Box::new(Cell),
            Viewport {
                width: 640.,
                height: 384.,
                font: 16.,
            },
            exact_core_link::terminal(),
        )
        .unwrap();
        engine.open("/").unwrap();
        let (rev1, comp1) = engine.take_revision_with_terminal(None).unwrap().unwrap();
        let dim1 = comp1
            .nodes
            .values()
            .find(|m| m.test_id.as_deref() == Some("dim"))
            .expect("dim node in terminal companion");
        assert!((dim1.opacity - 0.5).abs() < 1e-3, "got {}", dim1.opacity);
        assert_eq!(dim1.white_space, 1);

        let mut snapshot = exact_scene::Snapshot::default();
        snapshot.apply(&rev1).unwrap();
        assert_eq!(
            engine.acknowledge(Acknowledgement {
                session: rev1.header.session,
                generation: rev1.header.generation,
                revision: rev1.header.revision,
            }),
            Verdict::Accepted
        );

        // Changing only z-index on a statically positioned child leaves scene and opacity equal.
        assert!(engine.dispatch_terminal_key(None, None, "z").unwrap());
        assert!(engine
            .take_revision_with_terminal(Some(&comp1))
            .unwrap()
            .is_none());

        assert!(engine.dispatch_terminal_key(None, None, "t").unwrap());
        let (rev2, comp2) = engine
            .take_revision_with_terminal(Some(&comp1))
            .unwrap()
            .expect("computed opacity change must publish a terminal revision");
        assert!(rev2.header.revision > rev1.header.revision);
        assert_eq!(comp2.revision, rev2.header.revision);
        let dim2 = comp2
            .nodes
            .values()
            .find(|m| m.test_id.as_deref() == Some("dim"))
            .expect("dim node in second terminal companion");
        assert!((dim2.opacity - 0.9).abs() < 1e-3, "got {}", dim2.opacity);

        snapshot.apply(&rev2).unwrap();
        assert_eq!(
            engine.acknowledge(Acknowledgement {
                session: rev2.header.session,
                generation: rev2.header.generation,
                revision: rev2.header.revision,
            }),
            Verdict::Accepted
        );
        assert!(engine
            .take_revision_with_terminal(Some(&comp2))
            .unwrap()
            .is_none());
    }

    #[test]
    fn terminal_admission_refuses_ordinary_absolute_child_under_constrained_root() {
        let source = "\
component App
  view
    column width=\"100%\" height=\"100%\" max-height=\"10lh\"
      view position=\"absolute\" bottom=0
        text \"foot\"
";
        let plan = contract::compile(source).unwrap();
        let admission = exact_core_link::terminal().admit(&plan).unwrap();
        assert!(
            admission
                .missing
                .contains_key("layout.positioned-viewport-geometry"),
            "expected layout.positioned-viewport-geometry refusal, got {:?}",
            admission.missing
        );
    }

    #[test]
    fn terminal_companion_handles_virtualized_list_without_panicking() {
        let source = "\
component App
  state items = [1, 2, 3, 4, 5]
  view
    column width=300 height=120
      list virtualized=true height=100
        for item in items key=item
          row height=24
            text `Row ${item}` testId=`row-${item}`
";
        let plan = contract::compile(source).unwrap();
        let mut engine: CoreEngine = CoreEngine::open_terminal(
            plan,
            1,
            Box::new(Cell),
            Viewport {
                width: 300.,
                height: 120.,
                font: 16.,
            },
            exact_core_link::terminal(),
        )
        .unwrap();
        engine.open("/").unwrap();
        let (_rev, comp) = engine
            .take_revision_with_terminal(None)
            .unwrap()
            .expect("virtualized list publishes terminal companion without panicking");
        assert!(
            comp.nodes
                .values()
                .any(|m| m.test_id.as_deref() == Some("row-1")),
            "virtualized row must appear in terminal companion"
        );
    }
}
