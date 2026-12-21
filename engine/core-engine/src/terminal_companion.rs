//! Revision-stamped companion metadata for `host/terminal` (LLP 1211 D3).
//!
//! Captured atomically alongside `take_revision()` and linked only when a host calls
//! [`CoreEngine::take_revision_with_terminal`], leaving `scene/tables/scene.json`
//! untouched and costing zero bytes in mobile and web builds (P9, P12).

use super::*;
use alloc::collections::BTreeMap;
use exact_core::scene_delta::{StringProperty, TextNode};
pub use exact_core_plan::terminal_surface::Sample as TerminalSurfaceSample;
use exact_core_plan::vocab::PropId;

use super::terminal_decorations::DecorationSpan;

/// Input method preferences carried alongside a field's value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FieldPreferences {
    pub autofocus: bool,
    pub autocorrect: Option<String>,
    pub spellcheck: Option<bool>,
    pub text_replacement: Option<bool>,
    pub input_mode: Option<String>,
    pub max_length: Option<u32>,
    pub capitalization: Option<String>,
    pub completion: Option<String>,
    pub enter_key: Option<String>,
    pub read_only: bool,
    pub invalid: Option<String>,
    pub placeholder_colour: Option<[u32; 2]>,
}

fn preferences(row: &TextNode, colour: Option<[u32; 2]>) -> Option<Box<FieldPreferences>> {
    let prefs = FieldPreferences {
        autofocus: carried_bool(row, PropId::Autofocus),
        autocorrect: carried_str(row, PropId::Autocorrect),
        spellcheck: carried_str(row, PropId::Spellcheck).and_then(|v| v.parse().ok()),
        text_replacement: row.properties.flag(PropId::TextReplacement as u16),
        input_mode: carried_str(row, PropId::InputMode),
        max_length: row.properties.carried().and_then(|props| {
            match props.get(PropId::Maxlength as u16)? {
                exact_core::scene_delta::columns::Value::Int(length) => u32::try_from(*length).ok(),
                _ => None,
            }
        }),
        capitalization: carried_str(row, PropId::Autocapitalize),
        completion: carried_str(row, PropId::Autocomplete),
        enter_key: carried_str(row, PropId::EnterKeyHint),
        read_only: row.properties.flag(PropId::Editable as u16) == Some(false),
        invalid: carried_str(row, PropId::AccessibilityInvalid),
        placeholder_colour: colour,
    };
    (prefs != FieldPreferences::default()).then(|| Box::new(prefs))
}

/// Resolved paragraph facts for hosts using the compact scene catalogue.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ParagraphFacts {
    pub size: f32,
    pub family: u16,
    pub weight: u16,
    pub numeric: u8,
    pub line_height: Option<f32>,
    pub spacing: f32,
    pub clamp: u32,
    pub balance: bool,
    pub rtl: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavigationFacts {
    pub bar: String,
    pub scroll: Option<String>,
}

fn navigation(row: &TextNode) -> Option<Box<NavigationFacts>> {
    let bar = string(row, StringProperty::NavigationBar)?;
    let scroll = string(row, StringProperty::NavigationScroll);
    Some(Box::new(NavigationFacts { bar, scroll }))
}

fn tint(
    row: &TextNode,
    paint: Option<&exact_core_plan::paint::PaintInputs<'_>>,
) -> Option<[u32; 2]> {
    use exact_core_plan::paint::Tint;
    match paint.and_then(|p| p.tint) {
        Some(Tint::Pair(pair)) => Some(pair),
        Some(Tint::Current) => {
            let l = row.layout?;
            (l.text.colour() && !l.text.role_ink()).then(|| l.text.ink(l.color, l.dark))
        }
        Some(Tint::Role(_)) => None,
        // A symbol is drawn in its `color`, authored or inherited,
        // whether or not a tint was authored beside it.
        None => row
            .image(|source| source)
            .ok()
            .flatten()
            .filter(|image| image.kind == 2)
            .and_then(|image| image.tint),
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SnapFacts {
    pub axes: (bool, bool, bool),
    pub align: [u8; 2],
    pub margin: [i32; 4],
    pub padding: [i32; 4],
}

fn presentation<const SPARSE: bool>(
    core: &exact_core::CoreSession,
    row: &TextNode,
    style: &exact_core::style_ir::ComputedStyle,
    meta: &mut TerminalNodeMeta,
    field: bool,
) {
    use exact_core::style_ir::literal::{scroll_snap_align_along, scroll_snap_type_axes};
    let snap = style.snap();
    if snap != 0 {
        meta.snap = Some(SnapFacts {
            axes: scroll_snap_type_axes(snap & 15),
            margin: exact_core_plan::native_tables::scroll_edges(core, row.id, true),
            padding: exact_core_plan::native_tables::scroll_edges(core, row.id, false),
            align: [false, true].map(|y| scroll_snap_align_along(snap >> 4, y)),
        });
    }
    meta.sticky = row
        .layout
        .is_some_and(|l| l.sticky() && l.sticky_top_edge());
    meta.pointer_ignored = style.interactive() == Some(false);
    meta.font_slant = style.text.face.slant;
    meta.text_decoration_line = style.text_decoration_line();
    meta.white_space = style.white_space();
    meta.text_overflow = style.text_overflow();
    // A field's face stands even while its value is empty: the
    // placeholder and the caret are painted in it.
    if let Some(layout) = row.layout.filter(|_| !SPARSE || field || row.text != "") {
        let text = layout.text;
        let size = text.size(layout.font_size);
        let typo = style.measurement_typography().unwrap_or_default();
        meta.paragraph = Some(ParagraphFacts {
            size,
            family: text.face.family,
            weight: text.weight,
            numeric: text.face.numeric,
            line_height: text.start.line_height(size),
            spacing: f32::from_bits(typo.spacing),
            clamp: typo.clamp,
            balance: typo.text_wrap_style != 0,
            rtl: text.directed().then_some(layout.direction as u32 != 0),
        });
    }
}

/// One styled span of a Markdown text: a UTF-16 range into its
/// displayed text and the styles that apply over it, nested styles
/// combined (fork slice, koko-windows-host). A span is carried
/// wherever the reader's piece differs from plain prose, so measure
/// and paint split the same runs: a heading's scale, a quote's
/// muted role, a link's target.
#[derive(Clone, Debug, PartialEq)]
pub struct MarkdownSpan {
    pub start: u32,
    pub end: u32,
    /// Inline code: the mono chip in prose, not a code block.
    pub code: bool,
    pub bold: bool,
    pub italic: bool,
    pub link: bool,
    /// Strikethrough (`~~gone~~`, a done task's text).
    pub strike: bool,
    /// Monospace: inline code, a code block's lines, a table.
    pub mono: bool,
    /// Quoted text: muted beside its `▎` bars.
    pub quote: bool,
    /// A marker glyph: quote bars, bullets, boxes, a rule, a
    /// footnote mark. Muted like a quote, never italic.
    pub marker: bool,
    /// Font size relative to the node's own: a heading's scale, the
    /// reader's 0.92 for inline code, a short block gap. One is
    /// the node's size.
    pub scale: f32,
    /// A link's target; empty for every other span. The host
    /// scheme-checks it before opening anything.
    pub href: Box<str>,
}

impl Default for MarkdownSpan {
    fn default() -> Self {
        Self {
            start: 0,
            end: 0,
            code: false,
            bold: false,
            italic: false,
            link: false,
            strike: false,
            mono: false,
            quote: false,
            marker: false,
            scale: 1.,
            href: Box::default(),
        }
    }
}

/// Per-node presentation facts read by `host/terminal` alongside `exact_scene::Snapshot`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TerminalNodeMeta {
    pub id: Option<String>,
    pub test_id: Option<String>,
    pub href: Option<String>,
    pub head_title: Option<String>,
    pub live: Option<String>,
    pub dataset: Option<String>,
    pub has_gesture: bool,
    pub height_drag: bool,
    pub height_owner: bool,
    pub translation: Option<[f32; 2]>,
    pub scale: Option<f32>,
    pub controls: Option<String>,
    pub navigation: Option<Box<NavigationFacts>>,
    pub background_material: Option<String>,
    pub glass_tint: Option<[u32; 2]>,
    pub tint: Option<[u32; 2]>,
    pub placeholder: Option<String>,
    pub preferences: Option<Box<FieldPreferences>>,
    pub destructive: bool,
    pub popover: Option<Box<terminal_menus::Popover>>,
    pub dialog_command: Option<(String, String)>,
    pub toggle: bool,
    pub value: Option<String>,
    pub image_source: Option<String>,
    pub object_fit: u32,
    pub semantic_tag: Option<String>,
    pub aria_keyshortcuts: Option<String>,
    pub secure: bool,
    pub role_log: bool,
    pub aria_busy: bool,
    pub markup_markdown: bool,
    /// Styled spans of a Markdown text, UTF-16 ranges into its
    /// displayed text (fork slice, koko-windows-host).
    pub markdown_spans: Vec<MarkdownSpan>,
    pub has_press: bool,
    pub has_hover: bool,
    pub has_pan: bool,
    pub has_drop: bool,
    pub has_drag: bool,
    pub sticky: bool,
    pub has_key: bool,
    pub has_submit: bool,
    pub negative_tab_index: bool,
    pub retain_focus: bool,
    pub border_style: [u8; 4],
    pub opacity: f32,
    pub text_decoration_line: u8,
    pub font_slant: u8,
    pub white_space: u8,
    pub text_overflow: u8,
    pub content_bottom: Option<f32>,
    /// A list declared `scroll-start="end"`: the host opens it at
    /// its end (fork slice, koko-windows-host).
    pub scroll_start_end: bool,
    /// A list declared `scrollFollowEnd=true`: growth keeps it
    /// at its end while it sits there.
    pub scroll_follow_end: bool,
    /// A field's decoration spans, resolved against the
    /// compiler's style table (fork slice, koko-windows-host).
    pub decorations: Vec<DecorationSpan>,
    pub pointer_ignored: bool,
    pub paragraph: Option<ParagraphFacts>,
    pub snap: Option<SnapFacts>,
}

/// A scene command and the chords this owner wins on one desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopCommand<K> {
    pub node: u32,
    pub generation: u32,
    pub placement: String,
    pub help: String,
    pub title: String,
    pub enabled: bool,
    pub checked: bool,
    /// The shortcuts this owner can actually use, in declaration order.
    pub keys: Vec<K>,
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
    pub scopes: BTreeMap<u32, exact_core_plan::paint::ColourScope>,
}

// Choose the higher-contrast ink after compositing translucent accents on the canvas.
#[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
fn contrast_ink(accent: u32, dark: bool) -> u32 {
    let [r, g, b, a] = accent.to_be_bytes();
    let alpha = f32::from(a) / 255.;
    let linear = |v: u8| {
        let c = f32::from(v) / 255. * alpha + if dark { 0. } else { 1. - alpha };
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let y = 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b);
    if (y + 0.05) / 0.05 >= 1.05 / (y + 0.05) {
        0x0000_00ff
    } else {
        0xffff_ffff
    }
}

impl TerminalCompanion {
    /// Resolve neutral scene roles identically for a host and its drawing requests.
    #[cfg(not(any(target_os = "ios", exact_no_scene_colours)))]
    pub fn neutral_role(
        role: exact_scene::ColourRole,
        dark: bool,
        accent: Option<u32>,
    ) -> Option<u32> {
        let id = (role as u8).checked_sub(1)?;
        let r = exact_schema::metrics::role_of(id)?;
        let neutral = if dark {
            r.neutral_dark
        } else {
            r.neutral_light
        };
        if let Some(accent) = accent {
            use exact_scene::ColourRole::*;
            match role {
                AccentColor | LinkText | Link | Symbol | ButtonText => return Some(accent),
                Highlight => {
                    return Some((accent & !255) | ((accent & 255) * (neutral & 255) + 127) / 255)
                }
                AccentColorText => return Some(contrast_ink(accent, dark)),
                _ => {}
            }
        }
        Some(neutral)
    }

    pub fn retains_focus(&self, scene: &exact_scene::Snapshot, node: u32) -> bool {
        core::iter::successors(Some(node), |&n| scene.parent(n))
            .any(|n| self.nodes.get(&n).is_some_and(|meta| meta.retain_focus))
    }
}

fn string(row: &TextNode, field: StringProperty) -> Option<String> {
    row.properties.owned(field).ok().flatten()
}

fn href(row: &TextNode) -> Option<String> {
    string(row, StringProperty::Href).filter(|s| !s.is_empty())
}

fn carried_str(row: &TextNode, prop: PropId) -> Option<String> {
    let set = row.properties.carried()?;
    match set.get(prop as u16)? {
        exact_core::scene_delta::columns::Value::Str(s) => s.try_string().ok(),
        _ => None,
    }
}

fn negative_tab_index(row: &TextNode) -> bool {
    row.properties.carried().is_some_and(|set| {
        matches!(set.get(PropId::TabIndex as u16),
            Some(exact_core::scene_delta::columns::Value::Int(index)) if *index < 0)
    })
}

fn carried_bool(row: &TextNode, prop: PropId) -> bool {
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
            if negative_tab_index(row) != prev.negative_tab_index
                || carried_bool(row, PropId::RetainFocus) != prev.retain_focus
                || carried_str(row, PropId::Dataset) != prev.dataset
                || carried_str(row, PropId::Popovertarget).as_deref()
                    != prev.popover.as_ref().and_then(|p| p.target.as_deref())
                || string(row, StringProperty::Id) != prev.id
            {
                return true;
            }
            let Some((_, site)) = self.view.sites.site(session.core(), row.id) else {
                continue;
            };
            let frame = reader.host_frame(row);
            let paint = reader.paint(site.declaration, row, [frame[2], frame[3]]);
            if preferences(row, paint.as_ref().and_then(|p| p.placeholder)) != prev.preferences
                || carried_str(row, PropId::Markup).is_some_and(|m| m.eq_ignore_ascii_case("markdown")) != prev.markup_markdown
                || navigation(row) != prev.navigation
                || carried_str(row, PropId::HeadTitle) != prev.head_title
                || carried_str(row, PropId::AccessibilityKeyShortcuts) != prev.aria_keyshortcuts
                // Advisory titles are read on demand by command presenters.
                || carried_str(row, PropId::Title).is_some()
                || carried_str(row, PropId::AccessibilityLive) != prev.live
                || carried_str(row, PropId::AccessibilityControls) != prev.controls
                || href(row) != prev.href
                || string(row, StringProperty::ImageSource)
                    != prev.image_source
                || paint.as_ref().map_or(0, |p| p.object_fit) != prev.object_fit
                || carried_str(row, PropId::BackgroundMaterial) != prev.background_material
                || paint.as_ref().and_then(|p| p.glass_tint) != prev.glass_tint
                || tint(row, paint.as_ref()) != prev.tint
                || paint.as_ref().and_then(|p| p.colour_scope()) != previous.scopes.get(&node_num).copied()
                || carried_bool(row, PropId::Destructive) != prev.destructive
            {
                return true;
            }
            if let Some(style) = reader.computed_style(row.id) {
                let mut next = TerminalNodeMeta::default();
                // A field keeps its paragraph facts while empty, as
                // the previous companion recorded them.
                presentation::<SPARSE>(
                    session.core(),
                    row,
                    &style,
                    &mut next,
                    prev.paragraph.is_some(),
                );
                if next.paragraph != prev.paragraph
                    || next.snap != prev.snap
                    || next.sticky != prev.sticky
                    || next.pointer_ignored != prev.pointer_ignored
                    || next.font_slant != prev.font_slant
                    || next.text_decoration_line != prev.text_decoration_line
                    || next.white_space != prev.white_space
                    || next.text_overflow != prev.text_overflow
                {
                    return true;
                }
            }
            let next = paint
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

    /// The Linux host sends Cancel before dismissing and Close only after a transition.
    pub fn terminal_dialog_event(&mut self, node: u32, cancel: bool) -> Result<(), String> {
        let kind = if cancel {
            exact_plan::EventKind::Cancel
        } else {
            exact_plan::EventKind::Close
        };
        self.companion_event(node, kind, None)
    }

    pub fn terminal_handles_field(
        &self,
        node: u32,
        action: &exact_engine_api::FieldAction,
    ) -> bool {
        use exact_engine_api::FieldAction::{Blur, Focus};
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let reader = session.reader();
        let Some(id) = self.view.numbers.resolve(&reader, node) else {
            return false;
        };
        if session
            .handler(id, crate::input::field_kind(action))
            .is_some()
        {
            return true;
        }
        if !self.view.sites.focus_bubbles || !matches!(action, Focus | Blur) {
            return false;
        }
        let (_, bubble) = submit::focus_events(matches!(action, Focus));
        reader
            .ancestor(id, |slot| session.handler(slot, bubble).is_some())
            .is_some()
    }

    pub fn terminal_submit(&mut self, node: u32) -> Result<(), String> {
        self.companion_event(node, exact_plan::EventKind::Submit, None)
    }

    /// Read command properties on demand for presenters without native side
    /// tables. Resolve aliases before choosing the first enabled owner.
    pub fn desktop_commands<K: Clone + Ord>(
        &self,
        scene: &exact_scene::Snapshot,
        eligible: impl Fn(u32) -> bool,
        normalize: impl Fn(&str) -> Option<K>,
    ) -> Vec<DesktopCommand<K>> {
        use exact_scene::{flag, state, Authored};
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let reader = session.reader();
        let mut claimed = alloc::collections::BTreeSet::new();
        scene
            .reading_order()
            .into_iter()
            .filter_map(|node| {
                let slot = self.view.numbers.resolve(&reader, node)?;
                let row = reader.get(slot)?;
                let placement = carried_str(&row, PropId::MenuPlacement);
                let shortcuts = carried_str(&row, PropId::AccessibilityKeyShortcuts);
                let help = carried_str(&row, PropId::Title);
                if placement.is_none() && shortcuts.is_none() && help.is_none() {
                    return None;
                }
                if !eligible(node) {
                    return None;
                }
                let item = scene.item(node)?.node;
                let flags = scene.row::<Authored>(node).map_or(0, |(a, _)| a.state);
                let enabled = item.flags & flag::DISABLED == 0;
                let mut keys = Vec::new();
                if enabled {
                    for key in shortcuts
                        .as_deref()
                        .unwrap_or_default()
                        .split_ascii_whitespace()
                        .filter_map(&normalize)
                    {
                        if claimed.insert(key.clone()) {
                            keys.push(key);
                        }
                    }
                }
                Some(DesktopCommand {
                    node,
                    generation: item.generation,
                    placement: placement.unwrap_or_default(),
                    help: help.unwrap_or_default(),
                    title: scene.name(node).unwrap_or_default(),
                    enabled,
                    checked: flags & (state::CHECKED | state::PRESSED | state::SELECTED) != 0,
                    keys,
                })
            })
            .collect()
    }

    /// Resolve one current scene node through its compiled declaration.
    pub fn terminal_region(
        &self,
        node: u32,
        sites: &[exact_core_plan::remote::Site],
    ) -> Option<(usize, exact_core_plan::remote::Content<'_>)> {
        let session = self.session.as_ref()?;
        let slot = self.view.numbers.resolve(&session.reader(), node)?;
        exact_core_plan::remote::mounted(session, slot, sites)
    }

    pub fn terminal_reorders(&self) -> Vec<ReorderPart> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        reorder::collect_reorder(
            &session.style_reader(),
            &session.reader(),
            &self.view.numbers,
            |slot| {
                self.view
                    .sites
                    .site(session.core(), slot)
                    .is_some_and(|(_, s)| {
                        s.node_type == exact_core_plan::vocab::NodeType::List as u8
                    })
            },
            |part| out.push(part),
        );
        out
    }

    pub fn terminal_reorder(
        &mut self,
        node: u32,
        generation: u32,
        payload: &str,
    ) -> Result<(), String> {
        let Some(p) = exact_scene::parse_reorder_drop_payload(payload) else {
            return Ok(());
        };
        let Some((target, item, before, record)) = self.prepare_drop(node, generation, p) else {
            return Ok(());
        };
        let Some(session) = self.session.as_mut() else {
            return Ok(());
        };
        let changed = session
            .dispatch_reorder_drop(target, item, before, record, None)
            .map_err(|e| format!("reorder dispatch failed: {e:?}"))?;
        self.after_companion_event(&changed);
        Ok(())
    }

    pub fn terminal_gesture(
        &mut self,
        node: u32,
        event: exact_plan::EventKind,
        args: &[exact_plan::Value],
    ) -> Result<(), String> {
        use exact_plan::EventKind::*;
        match (event, args) {
            (Swipeleft | Swiperight | Longpress | Dblclick, [])
            | (Transformrelease, [_, _, _, _, _, _])
            | (Detentrelease | Heightrelease | Panrelease, [_, _]) => {
                self.companion_dispatch(node, event, None, args)
            }
            _ => Err("invalid companion gesture".into()),
        }
    }

    // Text delivery already falls back to change when there is no input
    // handler. Only a field with both handlers needs a separate commit.
    pub fn terminal_needs_commit(&self, node: u32) -> bool {
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let Some(slot) = self.view.numbers.resolve(&session.reader(), node) else {
            return false;
        };
        [exact_plan::EventKind::Input, exact_plan::EventKind::Change]
            .into_iter()
            .all(|kind| session.handler(slot, kind).is_some())
    }

    pub fn terminal_change(&mut self, node: u32, text: &str) -> Result<(), String> {
        self.companion_event(
            node,
            exact_plan::EventKind::Change,
            Some(exact_plan::Value::str(text)),
        )
    }

    pub fn terminal_focus(&mut self, node: u32, entered: bool) -> Result<(), String> {
        let Some(session) = self.session.as_ref() else {
            return Ok(());
        };
        let Some(id) = self.view.numbers.resolve(&session.reader(), node) else {
            return Ok(());
        };
        let route = self
            .focus_route(id, entered)
            .map_err(|e| format!("invalid focus target: {e:?}"))?;
        for (slot, event, payload) in route {
            if self.focus_listener_live(slot) {
                self.companion_dispatch_at(slot, event, payload, &[])?;
            }
        }
        Ok(())
    }

    /// A paste at a field: the plan's paste handler hears the
    /// ClipboardEvent (plain text plus any file handles); no
    /// handler is a no-op and the host inserts the text itself.
    pub fn terminal_paste(
        &mut self,
        node: u32,
        text: &str,
        files: &[String],
    ) -> Result<bool, String> {
        let Some(session) = self.session.as_ref() else {
            return Ok(false);
        };
        let Some(slot) = self.view.numbers.resolve(&session.reader(), node) else {
            return Ok(false);
        };
        if session
            .handler(slot, exact_plan::EventKind::Paste)
            .is_none()
        {
            return Ok(false);
        }
        let record = exact_plan::Value::record(vec![
            exact_plan::Value::str(text),
            exact_plan::Value::list(files.iter().map(|f| exact_plan::Value::str(f)).collect()),
        ]);
        self.companion_dispatch_at(slot, exact_plan::EventKind::Paste, Some(record), &[])?;
        Ok(true)
    }

    /// A field's selection moved: its selectionchange handler
    /// hears the InputEvent the field now shows.
    pub fn terminal_selection_change(
        &mut self,
        node: u32,
        value: &str,
        start: u32,
        end: u32,
    ) -> Result<(), String> {
        let record = exact_plan::Value::record(vec![
            exact_plan::Value::str(value),
            exact_plan::Value::Bool(false),
            exact_plan::Value::Number(start as f64),
            exact_plan::Value::Number(end as f64),
            exact_plan::Value::str("forward"),
            exact_plan::Value::str(""),
            exact_plan::Value::Option(None),
            exact_plan::Value::Bool(false),
            exact_plan::Value::Bool(false),
        ]);
        self.companion_event(node, exact_plan::EventKind::Selectionchange, Some(record))
    }

    /// A pan drag moved over a node: its pan handler hears the
    /// travel since the last report, in layout pixels.
    pub fn terminal_pan(&mut self, node: u32, dx: f64, dy: f64) -> Result<(), String> {
        self.companion_dispatch(
            node,
            exact_plan::EventKind::Pan,
            None,
            &[exact_plan::Value::Number(dx), exact_plan::Value::Number(dy)],
        )
    }

    /// Files dropped on a node: its drop handler hears the
    /// DragEvent with the dropped paths as file handles.
    pub fn terminal_drop(
        &mut self,
        node: u32,
        x: f64,
        y: f64,
        files: &[String],
    ) -> Result<(), String> {
        self.terminal_drag(node, x, y, files, exact_plan::EventKind::Drop)
    }

    /// A file drag entered, moved over, or left a node (or dropped
    /// on it): the matching handler hears the DragEvent with the
    /// dragged paths as file handles.
    pub fn terminal_drag(
        &mut self,
        node: u32,
        x: f64,
        y: f64,
        files: &[String],
        event: exact_plan::EventKind,
    ) -> Result<(), String> {
        use exact_plan::Value;
        let record = Value::record(vec![
            Value::Number(x),
            Value::Number(y),
            Value::list(files.iter().map(|f| Value::str(f)).collect()),
            Value::Bool(false),
            Value::Bool(false),
            Value::Bool(false),
            Value::Bool(false),
            Value::Number(x),
            Value::Number(y),
            Value::list(vec![Value::str("Files")]),
            Value::list(Vec::new()),
        ]);
        self.companion_event(node, event, Some(record))
    }

    pub fn terminal_hover(&mut self, node: u32, entered: bool) -> Result<(), String> {
        self.companion_event(
            node,
            exact_plan::EventKind::Hover,
            Some(exact_plan::Value::Bool(entered)),
        )
    }

    pub(super) fn companion_event(
        &mut self,
        node: u32,
        event: exact_plan::EventKind,
        payload: Option<exact_plan::Value>,
    ) -> Result<(), String> {
        self.companion_dispatch(node, event, payload, &[])
    }

    fn companion_dispatch(
        &mut self,
        node: u32,
        event: exact_plan::EventKind,
        payload: Option<exact_plan::Value>,
        args: &[exact_plan::Value],
    ) -> Result<(), String> {
        let Some(session) = self.session.as_ref() else {
            return Ok(());
        };
        let Some(slot) = self.view.numbers.resolve(&session.reader(), node) else {
            return Ok(());
        };
        if session.handler(slot, event).is_none() {
            return Ok(());
        }
        self.companion_dispatch_at(slot, event, payload, args)
    }

    fn companion_dispatch_at(
        &mut self,
        slot: exact_core::SlotId,
        event: exact_plan::EventKind,
        payload: Option<exact_plan::Value>,
        args: &[exact_plan::Value],
    ) -> Result<(), String> {
        self.sync_geometry_frames();
        let session = self.session.as_mut().expect("mounted target");
        let changed = if args.is_empty() {
            session.dispatch_at(slot, event, payload, None)
        } else {
            session.dispatch_at_args(slot, event, args, None)
        }
        .map_err(|e| format!("companion dispatch failed: {e:?}"))?;
        self.after_companion_event(&changed);
        Ok(())
    }

    pub(super) fn after_companion_event(&mut self, changed: &[exact_plan::SlotsId]) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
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
        self.view.status.changed(routed);
    }

    /// Drain only editor requests. Dialog effects still belong to the modal presenter.
    pub fn take_editor_commands(&mut self) -> Vec<(String, crate::EditorCommand)> {
        let Some(session) = self.session.as_mut() else {
            return Vec::new();
        };
        session
            .drain_matching_commands(|name| exact_core_plan::text_method(name).is_some())
            .into_iter()
            .filter_map(|(name, args)| crate::EditorCommand::read(&name, &args))
            .collect()
    }

    /// Consume desktop modal effects after the presentation catches up.
    /// A close and reopen can leave the stack and scene looking unchanged.
    pub fn take_terminal_dialog_change(&mut self) -> bool {
        self.session.as_mut().is_some_and(|s| {
            !s.drain_matching_commands(|name| matches!(name, "showModal" | "close"))
                .is_empty()
        })
    }

    pub fn show_terminal_modal(&mut self, id: &str) {
        if let Some(session) = self.session.as_mut() {
            session.open_modal(id);
            self.view.status.changed(false);
        }
    }

    /// The terminal host sends Cancel on dismissal.
    pub fn dismiss_terminal_modal(
        &mut self,
        modal_id: &str,
        dialog_node: Option<u32>,
    ) -> Result<bool, String> {
        let closed = self.close_terminal_modal_silently(modal_id);
        if let (true, Some(node)) = (closed, dialog_node) {
            self.terminal_dialog_event(node, true)?;
        }
        Ok(closed)
    }

    pub(super) fn extract_terminal_companion<const SPARSE: bool>(
        &self,
        revision: u64,
    ) -> TerminalCompanion {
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
        let mut scopes = BTreeMap::new();
        let mut sheets = Vec::new();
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
            meta.id = string(&row, StringProperty::Id);
            meta.test_id = string(&row, StringProperty::TestId).or_else(|| {
                session
                    .role(slot_id)
                    .and_then(|(_, name)| name.map(str::to_owned))
            });
            meta.href = href(&row);
            meta.controls = carried_str(&row, PropId::AccessibilityControls);
            meta.live = carried_str(&row, PropId::AccessibilityLive);
            meta.dataset = carried_str(&row, PropId::Dataset);
            meta.height_drag = carried_str(&row, PropId::HeightDragFor).is_some();
            meta.head_title = carried_str(&row, PropId::HeadTitle);
            meta.placeholder = string(&row, StringProperty::Placeholder);
            meta.value = string(&row, StringProperty::Value);
            meta.decorations = super::terminal_decorations::decorations(
                carried_str(&row, PropId::Decorations),
                carried_str(&row, PropId::DecorationStyles),
            );
            meta.image_source = string(&row, StringProperty::ImageSource);
            meta.semantic_tag = string(&row, StringProperty::SemanticTag);
            meta.aria_keyshortcuts = carried_str(&row, PropId::AccessibilityKeyShortcuts);
            meta.negative_tab_index = negative_tab_index(&row);
            meta.retain_focus = carried_bool(&row, PropId::RetainFocus);
            meta.aria_busy = carried_bool(&row, PropId::AccessibilityBusy);
            meta.markup_markdown = carried_str(&row, PropId::Markup)
                .is_some_and(|m| m.eq_ignore_ascii_case("markdown"));
            #[cfg(not(exact_core_no_std))]
            if meta.markup_markdown {
                meta.markdown_spans = row.text.with_str(crate::carried::markdown_spans);
            }
            let role_tokens = string(&row, StringProperty::RoleTokens);
            meta.role_log = row.properties.role() == Some(exact_scene::Role::Log as u32)
                || role_tokens
                    .as_deref()
                    .is_some_and(|r| r.split_ascii_whitespace().any(|t| t == "log"));
            if let Some((_, site)) = site_info {
                let ctrl = self.view.sites.control(site);
                meta.secure = ctrl.is_some_and(|t| t.eq_ignore_ascii_case("password"));
                if site.declaration != exact_core_plan::lists::VIEW {
                    let decl = exact_plan::NodesId(site.declaration);
                    let declaration = self.plan.node(decl);
                    let target = carried_str(&row, PropId::Popovertarget);
                    if target.is_some() || carried_str(&row, PropId::Popover).is_some() {
                        meta.popover = Some(Box::new(terminal_menus::Popover {
                            site: site.declaration,
                            target,
                            hide: carried_str(&row, PropId::Popovertargetaction).as_deref()
                                == Some("hide"),
                            right: declaration.bindings.iter().any(|id| {
                                let b = self.plan.binding(id);
                                b.kind == exact_plan::BindingKind::Style
                                    && b.id == exact_schema::StyleId::PositionArea as u16
                            }),
                        }));
                    }
                    meta.has_gesture = meta.dataset.is_some()
                        && exact_core_plan::presentation::has_gesture(&self.plan, &declaration);
                    for id in declaration.bindings.iter() {
                        let b = self.plan.binding(id);
                        if b.kind != exact_plan::BindingKind::Prop {
                            continue;
                        }
                        let literal = exact_core_plan::literal_value(&self.plan, &b);
                        if b.id == PropId::ScrollStart as u16 {
                            meta.scroll_start_end =
                                literal.as_ref().and_then(|v| v.as_str()) == Some("end");
                        } else if b.id == PropId::ScrollFollowEnd as u16 {
                            meta.scroll_follow_end =
                                literal.as_ref().and_then(|v| v.as_bool()) == Some(true);
                        }
                    }
                    for h in declaration.handlers.iter() {
                        let hr = self.plan.handler(h);
                        match hr.event {
                            exact_plan::EventKind::Press => meta.has_press = true,
                            exact_plan::EventKind::Hover => meta.has_hover = true,
                            exact_plan::EventKind::Pan => meta.has_pan = true,
                            exact_plan::EventKind::Drop => meta.has_drop = true,
                            exact_plan::EventKind::Dragenter
                            | exact_plan::EventKind::Dragover
                            | exact_plan::EventKind::Dragleave => meta.has_drag = true,
                            exact_plan::EventKind::Key => meta.has_key = true,
                            exact_plan::EventKind::Submit => meta.has_submit = true,
                            _ => {}
                        }
                    }
                }
            }
            if let Some(style) = reader.computed_style(slot_id) {
                meta.border_style = style.border_style;
                meta.opacity = style.opacity();
                presentation::<SPARSE>(
                    session.core(),
                    &row,
                    &style,
                    &mut meta,
                    exact_scene::Kind::of(item.node.kind) == Some(exact_scene::Kind::Field),
                );
            }
            let paint =
                site_info.and_then(|(_, site)| reader.paint(site.declaration, &row, box_size));
            if let Some(scope) = paint.as_ref().and_then(|p| p.colour_scope()) {
                scopes.insert(node_num, scope);
            }
            meta.navigation = navigation(&row);
            if meta.has_gesture {
                meta.scale = paint.as_ref().and_then(|p| p.scale);
                let pixel_translation = paint.as_ref().is_none_or(|p| {
                    p.translate_percent.unwrap_or_default() == [0., 0.]
                        && p.translate_z.unwrap_or_default() == 0.
                });
                if pixel_translation {
                    meta.translation =
                        Some(paint.as_ref().and_then(|p| p.translate).unwrap_or_default());
                }
            }
            meta.object_fit = paint.as_ref().map_or(0, |p| p.object_fit);
            meta.background_material = carried_str(&row, PropId::BackgroundMaterial);
            meta.glass_tint = paint.as_ref().and_then(|p| p.glass_tint);
            meta.tint = tint(&row, paint.as_ref());
            meta.preferences = preferences(&row, paint.as_ref().and_then(|p| p.placeholder));
            meta.dialog_command =
                carried_str(&row, PropId::Command).zip(carried_str(&row, PropId::Commandfor));
            meta.destructive = carried_bool(&row, PropId::Destructive);
            meta.toggle = row
                .properties
                .carried()
                .is_some_and(|set| set.get(PropId::AccessibilityPressed as u16).is_some());
            if let Some(opacity) = paint.and_then(|p| p.opacity) {
                meta.opacity = opacity;
            }
            if let Some(ext) = reader.reader_extended(slot_id) {
                if let Some(scroll) = ext.scroll() {
                    meta.content_bottom = Some(scroll.overflow_bottom as f32 / 64.0);
                }
            }
            if meta.height_drag {
                if let Some(owner) = session
                    .height_owner(slot_id)
                    .and_then(|s| self.view.numbers.held(s))
                {
                    sheets.push(owner);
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
        for owner in sheets {
            if let Some(meta) = nodes.get_mut(&owner) {
                meta.height_owner = true;
            }
        }
        TerminalCompanion {
            revision,
            open_modals,
            nodes,
            scopes,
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

    #[test]
    fn markdown_spans_carry_heading_strike_quote_and_link_target() {
        // One Markdown node, every block the reader flattens: the
        // companion spans must carry the heading's scale, the
        // strike, the quote and its bars, and the link's target,
        // or the host paints them flat and the link is paint only.
        let source = "\
component App
  state prose = \"# Title\\n\\n~~gone~~ and [docs](https://example.test/x) and [bad](file:///etc/passwd)\\n\\n> quoted words\"
  view
    column
      text prose markup=\"markdown\" testId=\"prose\"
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
        let (_rev, comp) = engine.take_revision_with_terminal(None).unwrap().unwrap();
        let prose = comp
            .nodes
            .values()
            .find(|m| m.test_id.as_deref() == Some("prose"))
            .expect("prose node in terminal companion");
        let spans = &prose.markdown_spans;
        let heading = spans
            .iter()
            .find(|s| s.scale > 1.)
            .expect("heading span carries its scale");
        assert_eq!((heading.start, heading.end), (0, 5));
        assert!((heading.scale - 1.6).abs() < 0.001 && heading.bold);
        assert!(
            spans.iter().any(|s| s.strike),
            "struck span carried: {spans:?}"
        );
        let docs = spans
            .iter()
            .find(|s| &*s.href == "https://example.test/x")
            .expect("link span carries its target");
        assert!(docs.link);
        assert!(
            spans.iter().any(|s| &*s.href == "file:///etc/passwd"),
            "a refused scheme still rides the span; the host refuses it"
        );
        assert!(
            spans.iter().any(|s| s.quote),
            "quoted span carried: {spans:?}"
        );
        assert!(
            spans.iter().any(|s| s.marker),
            "quote bars carried as a marker: {spans:?}"
        );
        // Neighbours that paint alike merge, but two links over
        // different targets never merge into one span.
        assert_eq!(
            spans.iter().filter(|s| s.link).count(),
            2,
            "two links, two spans: {spans:?}"
        );
    }
}
