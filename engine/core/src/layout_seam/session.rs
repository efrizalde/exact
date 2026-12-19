use super::*;
use crate::{demand::ViewQuery, journal::Write, CoreSession, Turn};
use alloc::{boxed::Box, collections::LinkedList, rc::Rc};

#[inline]
fn style_val_hash(v: StyleValue) -> u64 {
    match v {
        StyleValue::Length(n) => 1u64 | (u64::from(n as u32) << 8),
        StyleValue::Percent(n) => 2u64 | (u64::from(n as u32) << 8),
        StyleValue::Auto => 3,
        StyleValue::Points(b) => 4u64 | (u64::from(b) << 8),
        StyleValue::Factor(b) => 5u64 | (u64::from(b) << 8),
        StyleValue::Keyword(k) => 6u64 | (u64::from(k) << 8),
        StyleValue::Color(c) => 7u64 | (u64::from(c) << 8),
        StyleValue::Calc(c) => {
            8u64 | (u64::from(c.length as u32) << 8) ^ (u64::from(c.basis_points as u32) << 32)
        }
        StyleValue::Em(b) => 9u64 | (u64::from(b) << 8),
        StyleValue::Rem(b) => 10u64 | (u64::from(b) << 8),
        StyleValue::Inset(i) => {
            11u64 | (u64::from(i.edge) << 8) | (u64::from(i.adjustment as u32) << 16)
        }
        _ => 15,
    }
}

#[inline]
pub(super) fn style_hash(s: &ComputedStyle) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mix = |h: &mut u64, v: u64| {
        *h ^= v;
        *h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let flags = u64::from(s.display as u8)
        | (u64::from(s.flex_direction as u8) << 4)
        | (u64::from(s.align as u8) << 8)
        | (u64::from(s.direction as u8) << 12)
        | (u64::from(s.position) << 16)
        | (u64::from(s.appearance) << 24)
        | (u64::from(s.relative) << 32)
        | (u64::from(s.border_box) << 33)
        | (u64::from(s.named) << 34)
        | (u64::from(s.inherits) << 40);
    mix(&mut h, flags);
    mix(&mut h, u64::from(s.color) | (u64::from(s.dark) << 32));
    mix(
        &mut h,
        u64::from(s.font_size as u32)
            | (u64::from(s.text.weight) << 32)
            | (u64::from(s.text.flags()) << 48)
            | (u64::from(s.text.alignment) << 56),
    );
    mix(
        &mut h,
        u64::from(s.grow_bits) | (u64::from(s.shrink_bits) << 32),
    );
    mix(
        &mut h,
        u64::from(s.justify)
            | (u64::from(s.overflow[0]) << 16)
            | (u64::from(s.overflow[1]) << 32)
            | (u64::from(u32::from_ne_bytes(s.border_style)) << 48),
    );
    mix(&mut h, style_val_hash(s.width));
    mix(&mut h, style_val_hash(s.height));
    mix(&mut h, style_val_hash(s.padding[0]));
    mix(&mut h, style_val_hash(s.margin[0]));
    mix(&mut h, style_val_hash(s.gap[0]));
    mix(
        &mut h,
        u64::from(s.border_width[0]) ^ (u64::from(s.border_width[2]) << 32),
    );
    h
}

/// Each pool entry owns a fallibly allocated value or shares the driver's immutable
/// copy. The driver can omit paint fields, so compare the entire style first.
pub(super) enum StoredStyle {
    Local(Vec<ComputedStyle>),
    Driver(Rc<ComputedStyle>),
}

impl StoredStyle {
    pub(super) fn new(
        style: ComputedStyle,
        retained: Option<Rc<ComputedStyle>>,
    ) -> Result<Self, CoreFault> {
        if let Some(copy) = retained.filter(|copy| **copy == style) {
            return Ok(Self::Driver(copy));
        }
        let mut local = Vec::new();
        local.try_reserve_exact(1)?;
        local.push(style);
        Ok(Self::Local(local))
    }

    pub(super) fn get(&self) -> &ComputedStyle {
        match self {
            Self::Local(value) => &value[0],
            Self::Driver(value) => value,
        }
    }
}

impl LayoutRow {
    #[inline]
    pub(crate) fn try_copy(&self) -> Result<Self, CoreFault> {
        Ok(Self {
            text: self.text.clone(),
            site: self.site.clone(),
            state: self.state.try_copy()?,
            style: self.style.clone(),
            subscribers: self.subscribers.try_copy()?,
            inline: self.inline.try_copy()?,
            interior: self
                .interior
                .as_deref()
                .map(|[v]| try_box(*v))
                .transpose()?,
            ..*self
        })
    }
    pub(super) fn output(&self) -> LayoutOutput {
        self.output_with_style(&self.style.get())
    }
    pub(super) fn output_with_style(&self, style: &ComputedStyle) -> LayoutOutput {
        use crate::style_ir::StyleValue::{Auto, Length};
        let sticky_top = style.position == 3
            && matches!(style.insets, [Length(0), Auto, Auto, Auto])
            && matches!(style.margin, [Length(0), _, Length(0), _]);
        let pinned_bottom = cfg!(exact_native)
            && style.position == 2
            && style.insets[0] == Auto
            && style.insets[2] != Auto;
        LayoutOutput {
            precise: None,
            #[cfg(exact_typography)]
            content_baseline: self.content_baseline,
            text: style.text,
            appearance: style.appearance
                | (u8::from(style.appearance != 0 && style.written(StylePropId::APPEARANCE)) << 3)
                | (u8::from(style.position == 3) << 4)
                | (u8::from(sticky_top) << 5)
                | if pinned_bottom {
                    LayoutOutput::PINNED_BOTTOM
                } else {
                    0
                },
            relative: style.relative,
            parent: self.parent,
            rect: self.rect,
            baseline: self.baseline,
            color: style.color,
            dark: style.dark,
            font_size: style.font_size,
            direction: style.direction,
            display: style.display,
        }
    }
    pub(super) fn extended(
        &self,
        borders: Option<BorderReader>,
        body: BodyFont,
    ) -> Option<Extended> {
        self.extended_with_style(&self.style.get(), borders, body)
    }
    pub(super) fn extended_with_style(
        &self,
        style: &ComputedStyle,
        borders: Option<BorderReader>,
        body: BodyFont,
    ) -> Option<Extended> {
        let e = Extended {
            paint_body: if self.reads_body {
                body.points().to_bits()
            } else {
                0
            },
            border: borders.map_or_else(Default::default, |read| read(style)),
            #[cfg(exact_native)]
            field_insets: match self.interior.as_deref() {
                Some([LayoutInterior::FieldInsets(edges)]) => *edges,
                _ => [0; 4],
            },
            scroll_bounds: match self.interior.as_deref() {
                Some([LayoutInterior::Scroll(bounds)]) => *bounds,
                _ => ScrollBounds::default(),
            },
            typography: style.typography(),
            interactive: style.interactive(),
            #[cfg(exact_typography)]
            decoration: style.effective_decoration(),
            snap: style.snap(),
            scroll_flags: self.scroll_flags(),
        };
        (e.bits() != 0 || e.has_extra()).then_some(e)
    }
}

/// Only replacing a winning inline pixel length by another preserves
/// the cascade, including its authored bits and inheritance subscriptions.
#[derive(Clone, Copy)]
pub(crate) enum InlineChanges {
    Clean,
    Offsets(u8),
    Cascade,
}

impl InlineChanges {
    fn merge(self, next: Self) -> Self {
        match (self, next) {
            (Self::Clean, x) | (x, Self::Clean) => x,
            (Self::Offsets(a), Self::Offsets(b)) => Self::Offsets(a | b),
            _ => Self::Cascade,
        }
    }
}

impl LayoutSeam {
    fn shifted(
        &mut self,
        id: SlotId,
        mask: u8,
        journal: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        let row = self.row(id)?;
        let mut style = row.style.get().try_copy()?;
        for (index, property) in [
            StylePropId::TOP,
            StylePropId::RIGHT,
            StylePropId::BOTTOM,
            StylePropId::LEFT,
        ]
        .into_iter()
        .enumerate()
        {
            if mask & (1 << index) != 0 {
                let Some(StyleOperand::Value(value)) = row.inline.get(property) else {
                    return Err(CoreFault::MalformedStyle);
                };
                style.apply(property, value, 0.)?;
            }
        }
        if style.insets == row.style.get().insets {
            return Ok(());
        }
        // These four lengths neither inherit nor feed another property.
        // Store the new style on the box and leave its subscribers alone.
        self.clear_mount_memo();
        let retained = match driver.as_mut() {
            Some(d) => d.set_and_retain_style(id, &style)?,
            None => None,
        };
        let ready = Shared(self.pool.put(StoredStyle::new(style, retained)?)?);
        self.edit(id, journal)?.style = ready;
        self.needs_flush = true;
        self.sync_paragraph_runs(id, None, driver)
    }

    /// Share identical non-empty inline declarations between a repeated row and its peer.
    pub(crate) fn share_inline_style(&mut self, id: SlotId, peer: SlotId) {
        if id == peer || id.slot == peer.slot {
            return;
        }
        let equal = match (self.rows.get(id), self.rows.get(peer)) {
            (Some(a), Some(b)) => !a.inline.is_empty() && a.inline == b.inline,
            _ => false,
        };
        if !equal {
            return;
        }
        let mut peer_inline = {
            let Some((_, row)) = self.rows.rows.get_mut(peer.slot).and_then(Option::as_mut) else {
                return;
            };
            core::mem::take(&mut row.inline)
        };
        if let Some((_, row)) = self.rows.rows.get_mut(id.slot).and_then(Option::as_mut) {
            row.inline.share_with(&mut peer_inline);
        }
        if let Some((_, row)) = self.rows.rows.get_mut(peer.slot).and_then(Option::as_mut) {
            row.inline = peer_inline;
        }
    }

    /// Only a completed peer with the same cascade inputs can supply a result.
    /// Both rows are live in this session and use its current fonts and environment.
    fn matching_style(&self, id: SlotId, peer: SlotId) -> Option<Shared> {
        if id == peer {
            return None;
        }
        let (row, other) = (self.rows.get(id)?, self.rows.get(peer)?);
        if row.kind != other.kind
            || row.site.ptr_key() != other.site.ptr_key()
            || row.state != other.state
            || row.inline != other.inline
        {
            return None;
        }
        if row.parent != other.parent {
            let parent = self.rows.get(row.parent?)?;
            let previous = self.rows.get(other.parent?)?;
            if !parent.style.0.identical(&previous.style.0) {
                return None;
            }
        }
        Some(other.style.clone())
    }
}

impl CoreSession {
    /// Apply a viewport to every root in one layout turn.
    pub fn resize_roots(
        &mut self,
        roots: &[crate::SlotId],
        space: Constraints,
    ) -> Result<(), crate::CoreVerdict> {
        let body = self.layout.body;
        self.resize_session(roots, space, body)
    }
    /// Apply a viewport and a body font to every root in one layout turn.
    pub fn resize_session(
        &mut self,
        roots: &[crate::SlotId],
        space: Constraints,
        body: BodyFont,
    ) -> Result<(), crate::CoreVerdict> {
        self.turn(|turn| {
            turn.set_font_viewport([space.width as f32 / 64., space.height as f32 / 64.])?;
            turn.set_body_font(roots, body)?;
            roots
                .iter()
                .try_for_each(|&id| turn.constrain_root(id, space))
        })
    }
}

enum HostText {
    Platform(points::PlatformText),
    Custom(Box<dyn TextMeasurer>),
}

/// Host measurements shared by the session's layout leaves.
#[derive(Default, Clone)]
pub struct TextSource {
    host: Option<Rc<HostText>>,
    #[cfg(exact_button_metrics)]
    buttons: Option<Rc<ButtonMetrics>>,
    #[cfg(exact_switch_control)]
    pub switch_size: Option<[i32; 2]>,
}

impl TextSource {
    #[cfg(exact_button_metrics)]
    pub fn buttons(&self) -> Option<&Rc<ButtonMetrics>> {
        self.buttons.as_ref()
    }

    /// The session uses the built-in hostless grid.
    pub fn uses_default_grid(&self) -> bool {
        self.host.is_none()
    }

    /// The session uses a custom host `TextMeasurer` rather than the built-in grid or platform host.
    pub fn uses_custom_measurer(&self) -> bool {
        matches!(self.host.as_deref(), Some(HostText::Custom(_)))
    }
}

impl core::ops::Deref for TextSource {
    type Target = dyn TextMeasurer;

    fn deref(&self) -> &Self::Target {
        match self.host.as_deref() {
            Some(HostText::Platform(host)) => host,
            Some(HostText::Custom(host)) => host.as_ref(),
            None => &MONOSPACE,
        }
    }
}

/// The text source and per-session layout driver owned by `CoreSession`.
#[derive(Default)]
pub(crate) struct LayoutLinks {
    pub(super) text: TextSource,
    pub(crate) borders: Option<BorderReader>,
    pub(crate) driver: Option<Box<dyn LayoutDriver>>,
    native_button_sizing: bool,
    retiring: Option<Box<LinkedList<LayoutRetirement>>>,
}

impl LayoutLinks {
    pub(crate) fn poll_retired(&mut self) {
        if self
            .retiring
            .as_mut()
            .is_some_and(|owners| Self::poll_queue(owners))
        {
            self.retiring = None;
        }
    }

    fn poll_queue(owners: &mut LinkedList<LayoutRetirement>) -> bool {
        if owners.front_mut().is_some_and(|poll| poll()) {
            owners.pop_front();
        }
        owners.is_empty()
    }

    pub(crate) fn with_borders(borders: Option<BorderReader>) -> Self {
        Self {
            borders,
            ..Default::default()
        }
    }
}

/// Late-binding Tier-2 shaper attachment hook passed into layout driver construction.
#[cfg(exact_tier2_text)]
pub type ShaperAttachHook =
    Box<dyn FnOnce(Box<dyn LayoutDriver>) -> Result<Box<dyn LayoutDriver>, alloc::string::String>>;

/// Inputs consumed when booting a fresh layout session.
pub struct SessionInputs {
    #[cfg(exact_mac_markdown)]
    pub markdown_runs: Option<MarkdownRuns>,
    /// Host dimensions before rounding the layout constraints.
    pub viewport_points: Option<[f32; 2]>,
    pub insets: [i32; 4],
    /// Optional full document layout environment for boot (`LLP 1245.000` S1).
    pub layout_env: Option<LayoutEnv>,
    /// Preferences for the first exactViewport record, independent of geometry.
    pub viewport_preferences: u32,
    pub id: u64,
    pub measure: Option<MeasurePoints>,
    #[cfg(exact_button_metrics)]
    pub buttons: Option<Rc<ButtonMetrics>>,
    #[cfg(exact_switch_control)]
    pub switch_size: Option<[i32; 2]>,
    pub column: named::FontColumn,
    pub body: BodyFont,
    pub border_grid: Option<BorderGrid>,
    pub driver: Option<LayoutDriverFactory>,
    /// Opt-in native button caption sizing policy (`LLP 1258.003` D1).
    pub native_button_sizing: bool,
    #[cfg(exact_tier2_text)]
    pub driver_instance: Option<Box<dyn LayoutDriver>>,
    #[cfg(exact_tier2_text)]
    pub shaper_attach: Option<ShaperAttachHook>,
}
impl From<u64> for SessionInputs {
    fn from(id: u64) -> Self {
        Self {
            id,
            #[cfg(exact_mac_markdown)]
            markdown_runs: None,
            viewport_points: None,
            insets: [0; 4],
            layout_env: None,
            viewport_preferences: 0,
            measure: None,
            #[cfg(exact_button_metrics)]
            buttons: None,
            #[cfg(exact_switch_control)]
            switch_size: None,
            column: Default::default(),
            body: Default::default(),
            border_grid: None,
            driver: None,
            native_button_sizing: false,
            #[cfg(exact_tier2_text)]
            driver_instance: None,
            #[cfg(exact_tier2_text)]
            shaper_attach: None,
        }
    }
}
impl SessionInputs {
    pub fn with_column(id: u64, index: usize) -> Option<Self> {
        Some(Self {
            column: named::FontColumn::from_index(index)?,
            ..Self::from(id)
        })
    }
    /// A session with every link: the border reader and the named styles' reader.
    pub fn session(self) -> CoreSession {
        self.with_links(Some(read_border), Some(named::NAMED_STYLES))
    }
    /// A session with the links its product selected: the border reader where its plan
    /// declares a border style, and the named styles' reader where it can name a text
    /// style.
    pub fn with_links(
        self,
        borders: Option<BorderReader>,
        styles: Option<named::NamedStyles>,
    ) -> CoreSession {
        let mut result = CoreSession::with_borders(self.id, borders);
        result.layout.link(self.column, styles);
        result.layout.body = self.body;
        #[cfg(exact_mac_markdown)]
        {
            result.layout.markdown_runs = self.markdown_runs;
        }
        result.layout.border_grid = self.border_grid;
        result.layout_links.text = TextSource {
            host: self
                .measure
                .map(|f| Rc::new(HostText::Platform(points::PlatformText(f)))),
            #[cfg(exact_button_metrics)]
            buttons: self.buttons,
            #[cfg(exact_switch_control)]
            switch_size: self.switch_size,
        };
        result.layout_links.native_button_sizing = self.native_button_sizing;
        result.set_layout_factory(self.driver);
        result
    }
}
impl CoreSession {
    /// Link the declarations whose paint reads the body, including repeated mounts.
    pub fn link_body_paint(&mut self, reads: impl Fn(u32, Option<u32>) -> bool + 'static) {
        let held = self
            .layout
            .named
            .get_or_insert_with(|| named::BODY_READERS.hold());
        held.paint = Some(Box::new(reads));
    }

    /// Drop the previous design's lookup after its live mounts have been rebound.
    pub fn clear_body_paint(&mut self) {
        if let Some(held) = self.layout.named.as_mut() {
            held.paint = None;
        }
    }

    /// Set native button caption sizing for current and future layout drivers (`LLP 1258.003` D1).
    pub fn set_native_button_sizing(&mut self, enabled: bool) {
        self.layout_links.native_button_sizing = enabled;
        if let Some(driver) = self.layout_links.driver.as_mut() {
            driver.set_native_button_sizing(enabled);
        }
    }

    /// Detach the current and displaced layout drivers so a closing host can poll their storage.
    pub fn take_layout_retirement(&mut self) -> Option<LayoutRetirement> {
        let links = &mut self.layout_links;
        let current = links.driver.take().map(|driver| driver.retire());
        let Some(mut owners) = links.retiring.take() else {
            return current;
        };
        owners.extend(current);
        Some(Box::new(move || LayoutLinks::poll_queue(&mut owners)))
    }

    /// The installed solver, for comparing a retained layout with a fresh job.
    pub fn layout_driver(&self) -> Option<&dyn LayoutDriver> {
        self.layout_links.driver.as_deref()
    }
    pub fn set_layout_driver(&mut self, mut driver: Option<Box<dyn LayoutDriver>>) {
        if let Some(driver) = &mut driver {
            driver.set_native_button_sizing(self.layout_links.native_button_sizing);
            driver.set_text_source(&self.layout_links.text);
            driver
                .set_root_font(self.layout.body)
                .expect("an empty layout driver accepts the session root font");
            if let Some(insets) = self.layout.insets.as_deref() {
                let _ = driver.set_env(&insets.env);
            }
        }
        if let Some(previous) = core::mem::replace(&mut self.layout_links.driver, driver) {
            self.layout_links
                .retiring
                .get_or_insert_default()
                .push_back(previous.retire());
        }
    }
    /// A keyed region's parent is a container: a live slot laid out as a text, or not laid
    /// out at all, is the wrong type (`1190/mount-container`).
    pub(crate) fn require_region_parent(&self, id: SlotId) -> Result<(), CoreFault> {
        #[cfg(test)]
        if self.seeds.any_mount {
            return Ok(());
        }
        self.layout
            .require_container(id)
            .map_err(|_| CoreFault::TypeMismatch)
    }
    pub fn set_layout_factory(&mut self, factory: Option<LayoutDriverFactory>) {
        self.set_layout_driver(factory.map(|make| make()));
    }
    pub fn with_text_measurer(session_id: u64, measurer: Box<dyn TextMeasurer>) -> Self {
        let mut s = Self::new(session_id);
        s.layout_links.text.host = Some(Rc::new(HostText::Custom(measurer)));
        s
    }
    /// The layout driver reported scrollport bounds on flush. A scroll reads only the settled row.
    pub fn scroll_port(&self, id: SlotId) -> Option<ScrollPort> {
        let output = self.layout.output(id)?;
        Some(output.scroll_port(self.layout.extended_with(id, self.layout_links.borders)))
    }
    /// A node's settled layout record, as the next revision would publish it.
    pub fn layout_output(&self, id: SlotId) -> Option<LayoutOutput> {
        self.layout.output(id)
    }
    /// The border paint and scroll bounds settled beside a node's layout record, where it
    /// has either.
    pub fn layout_extended(&self, id: SlotId) -> Option<crate::layout_seam::Extended> {
        self.layout.extended_with(id, self.layout_links.borders)
    }
    /// The body font the session's styles are computed at.
    pub fn body_font(&self) -> BodyFont {
        self.layout.body
    }
    /// Current session-owned document layout environment, when enabled.
    pub fn layout_env(&self) -> Option<&LayoutEnv> {
        self.layout.layout_env()
    }
    pub fn layout_counters(&self) -> LayoutCounters {
        self.layout.counters()
    }
    pub fn computed_style(&self, id: SlotId) -> Option<core::cell::Ref<'_, ComputedStyle>> {
        self.layout.style(id)
    }
    /// Encoded Tier-2 glyph lines from the installed layout driver, when present.
    pub fn glyph_lines(&self, id: SlotId) -> Option<alloc::string::String> {
        let driver = self.layout_links.driver.as_deref()?;
        let deco = self
            .layout
            .style(id)
            .map(|s| {
                #[cfg(exact_typography)]
                {
                    s.effective_decoration()
                }
                #[cfg(not(exact_typography))]
                {
                    s.text_decoration_line()
                }
            })
            .unwrap_or(0);
        driver.glyph_lines_styled(id, deco)
    }
    /// Advance the layout driver's host environment revision (Dynamic Type / Bold
    /// Text / locale / registered fonts) and immediately re-shape & flush settled
    /// layout so subsequent scene publication sees the updated glyph lines even at
    /// an unchanged viewport (`LLP 1236.000` D4).
    pub fn set_layout_env_revision(&mut self, rev: u64) {
        if let Some(driver) = self.layout_links.driver.as_deref_mut() {
            driver.set_env_revision(rev);
            let _ = self.turn(|turn| {
                turn.session.layout.needs_flush = true;
                Ok(())
            });
        }
    }
    #[cfg(exact_button_metrics)]
    pub fn replace_button_metrics(
        &mut self,
        next: Rc<ButtonMetrics>,
    ) -> Result<(), crate::CoreVerdict> {
        let old = self.layout_links.text.buttons.replace(next);
        if let Err(fault) = self.remeasure_text() {
            self.layout_links.text.buttons = old;
            return Err(fault);
        }
        Ok(())
    }

    /// A backing scale change can alter intrinsic widths at a fixed viewport.
    #[cfg(any(exact_host_appkit, exact_button_metrics))]
    pub fn remeasure_text(&mut self) -> Result<(), crate::CoreVerdict> {
        self.turn(|turn| {
            let session = &mut *turn.session;
            if let Some(driver) = session.layout_links.driver.as_deref_mut() {
                driver.remeasure_text();
                session.layout.needs_flush = true;
            }
            Ok(())
        })
    }

    /// Exact shrink-wrap width (in 1/64 px) for a Tier-2 text slot (`LLP 1186.004` D4).
    pub fn tight_text_width(&mut self, id: SlotId, max_width: i32, precision: i32) -> Option<i32> {
        self.layout_links
            .driver
            .as_deref_mut()?
            .tight_text_width(id, max_width, precision)
    }

    #[cfg(exact_native)]
    pub(crate) fn project_control_content(
        &mut self,
        id: SlotId,
        field: crate::scene_delta::StringProperty,
        value: Option<&Text>,
    ) -> Result<(), CoreFault> {
        use crate::scene_delta::StringProperty::{Placeholder, Value};
        #[cfg(exact_button_metrics)]
        if field == crate::scene_delta::StringProperty::ImageSource
            && self.layout_links.text.buttons().is_some()
        {
            if let Some(driver) = self.layout_links.driver.as_mut() {
                self.layout.needs_flush |= match value {
                    Some(text) => text.with_str(|s| driver.set_button_symbol(id, s))?,
                    None => driver.set_button_symbol(id, "")?,
                };
            }
            return Ok(());
        }
        if !matches!(field, Value | Placeholder)
            || !self.layout.rows.get(id).is_some_and(|row| {
                matches!(row.kind, LayoutKind::Field | LayoutKind::TextArea)
                    && row.style.get().content_sized_field()
            })
        {
            return Ok(());
        }
        if field == Value {
            let text = match value {
                Some(value) => value.clone(),
                None => self.text("")?,
            };
            self.layout.set_text(
                id,
                &text,
                &mut self.scratch.journal,
                &mut self.layout_links.driver,
            )?;
        } else if let Some(driver) = self.layout_links.driver.as_mut() {
            match value {
                Some(text) => text.with_str(|s| driver.set_text_reservation(id, Some(s)))?,
                None => driver.set_text_reservation(id, None)?,
            }
            self.layout.needs_flush = true;
        }
        Ok(())
    }

    /// The menu shows a value when an option lacks a label or the selection has no match.
    #[cfg(exact_select_control)]
    pub(crate) fn reserve_select_value(
        &mut self,
        id: SlotId,
        value: Option<&Text>,
    ) -> Result<(), CoreFault> {
        if !self.layout_links.native_button_sizing {
            return Ok(());
        }
        let Some(row) = self.layout.rows.get(id) else {
            return Ok(());
        };
        let parent = row.parent.and_then(|p| self.layout.rows.get(p));
        if row.kind != LayoutKind::Select && !parent.is_some_and(|p| p.kind == LayoutKind::Select) {
            return Ok(());
        }
        if let Some(driver) = self.layout_links.driver.as_mut() {
            match value {
                Some(text) => text.with_str(|s| driver.set_text_reservation(id, Some(s)))?,
                None => driver.set_text_reservation(id, None)?,
            }
            self.layout.needs_flush = true;
        }
        Ok(())
    }

    pub(crate) fn flush_layout(&mut self) -> Result<(), CoreFault> {
        self.layout
            .flush(&mut self.scratch.journal, &mut self.layout_links)
    }
}
impl Turn<'_> {
    /// Lay out a transient height without changing the cascade. The driver
    /// journals the box like any other style update. Clearing the sample
    /// uses the current application style, including edits during a drag.
    pub fn present_height(&mut self, id: SlotId, height: Option<f32>) -> Result<(), CoreFault> {
        self.stage(|s| {
            let mut style = s.layout.style(id).ok_or(CoreFault::StaleSlot)?.try_copy()?;
            if let Some(h) = height {
                if !h.is_finite() || h < 0. || !style.border_box {
                    return Err(CoreFault::InvalidPlan);
                }
                style.height = StyleValue::Points(h.to_bits());
            }
            s.layout_links
                .driver
                .as_mut()
                .ok_or(CoreFault::InvalidPlan)?
                .set_style(id, &style)?;
            s.layout.needs_flush = true;
            Ok(())
        })
    }

    /// A missing text binding contributes no run. An authored empty run still has metrics.
    pub fn text_present(&mut self, id: SlotId, present: bool) -> Result<(), CoreFault> {
        self.change_kind(id, LayoutKind::AbsentText, LayoutKind::Text, present)
    }
    /// An invalid interval has no value and measures as an activity indicator.
    pub fn progress_present(&mut self, id: SlotId, present: bool) -> Result<(), CoreFault> {
        self.change_kind(id, LayoutKind::Progress, LayoutKind::ProgressBar, present)
    }
    pub(crate) fn field_multiline(&mut self, id: SlotId, multiline: bool) -> Result<(), CoreFault> {
        self.change_kind(id, LayoutKind::Field, LayoutKind::TextArea, multiline)
    }
    pub(crate) fn pressable_link(&mut self, id: SlotId, linked: bool) -> Result<(), CoreFault> {
        self.change_kind(id, LayoutKind::ButtonBox, LayoutKind::Link, linked)
    }
    /// Switch a container between ordinary flow and an out-of-flow modal dialog block.
    pub fn dialog_block(&mut self, id: SlotId, modal: bool) -> Result<(), CoreFault> {
        self.change_kind(id, LayoutKind::Container, LayoutKind::Dialog, modal)
    }
    pub fn set_intrinsic_size(
        &mut self,
        id: SlotId,
        size: Option<(f32, f32)>,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            let Some(row) = s.layout.rows.get(id) else {
                return Ok(());
            };
            if !matches!(
                row.kind,
                LayoutKind::Image | LayoutKind::Svg | LayoutKind::WebView | LayoutKind::NativeView
            ) {
                return Err(CoreFault::TypeMismatch);
            }
            if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_intrinsic_size(id, size)?;
            }
            s.layout.needs_flush = true;
            Ok(())
        })
    }
    /// Update or clear `\n`-separated measurement reservation candidates on a text node.
    pub fn set_text_reservation(
        &mut self,
        id: SlotId,
        reservation: Option<&str>,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            let Some(row) = s.layout.rows.get(id) else {
                return Ok(());
            };
            if !matches!(row.kind, LayoutKind::Text | LayoutKind::AbsentText) {
                return Ok(());
            }
            // A live time owns the run while formatted. Keep its fallback
            // mounted so a later invalid instant can reveal it again.
            if row.formatted_time != reservation.is_some() {
                s.layout.edit(id, &mut s.scratch.journal)?.formatted_time = reservation.is_some();
                s.layout
                    .sync_paragraph_runs(id, None, &mut s.layout_links.driver)?;
            }
            if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_text_reservation(id, reservation)?;
            }
            s.layout.needs_flush = true;
            Ok(())
        })
    }
    /// The source stays available for bindings when a label switches markup.
    #[cfg(not(exact_mac_markdown))]
    pub fn set_markdown(&mut self, id: SlotId, enabled: bool) -> Result<(), CoreFault> {
        self.stage(|s| {
            if let Some(driver) = s.layout_links.driver.as_mut() {
                s.layout.needs_flush |= driver.set_markdown(id, enabled)?;
            }
            Ok(())
        })
    }
    /// Attach or clear multi-run styled spans on a Tier-1 text leaf (LLP 1186.005 D1).
    pub fn set_text_runs(
        &mut self,
        id: SlotId,
        runs: Option<alloc::boxed::Box<[OwnedTextRun]>>,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            let Some(row) = s.layout.rows.get(id) else {
                return Ok(());
            };
            if !matches!(row.kind, LayoutKind::Text | LayoutKind::AbsentText) {
                return Err(CoreFault::TypeMismatch);
            }
            if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_text_runs(id, runs)?;
            }
            s.layout.needs_flush = true;
            Ok(())
        })
    }
    /// Set an SVG node's viewBox natural ratio when `id` is an `Svg` box; no-op on other kinds.
    pub fn set_svg_view_box(
        &mut self,
        id: SlotId,
        size: Option<(f32, f32)>,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            let Some(row) = s.layout.rows.get(id) else {
                return Ok(());
            };
            if row.kind != LayoutKind::Svg {
                return Ok(());
            }
            if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_intrinsic_size(id, size)?;
            }
            s.layout.needs_flush = true;
            Ok(())
        })
    }
    /// Set a textarea's preferred row count (stored as `(rows as f32, 0.0)` in intrinsic storage).
    pub fn set_textarea_rows(&mut self, id: SlotId, rows: Option<u32>) -> Result<(), CoreFault> {
        self.stage(|s| {
            let Some(row) = s.layout.rows.get(id) else {
                return Ok(());
            };
            if !matches!(row.kind, LayoutKind::Field | LayoutKind::TextArea) {
                return Ok(());
            }
            if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_intrinsic_size(id, rows.map(|n| (n as f32, 1.0)))?;
            }
            s.layout.needs_flush = true;
            Ok(())
        })
    }
    /// Set a table cell's `colspan` (`row == false`) or `rowspan` (`row == true`); no-op on other kinds.
    pub fn set_table_span(
        &mut self,
        id: SlotId,
        row_span: bool,
        span: Option<u32>,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            let Some(row) = s.layout.rows.get(id) else {
                return Ok(());
            };
            if row.kind != LayoutKind::TableCell {
                return Ok(());
            }
            if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_table_span(id, row_span, span)?;
            }
            s.layout.needs_flush = true;
            Ok(())
        })
    }
    pub fn set_view_regions(
        &mut self,
        id: SlotId,
        generation: u32,
        bands: Option<[[i32; 4]; 4]>,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_view_regions(id, generation, bands);
                s.layout.needs_flush = true;
            }
            Ok(())
        })
    }

    pub fn set_owner(
        &mut self,
        id: SlotId,
        owner: Option<super::OwnerBlock>,
        container: Option<(i32, Option<i32>)>,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_owner(id, owner, container);
            }
            s.layout.needs_flush = true;
            Ok(())
        })
    }
    /// Cover (`covered == true`, solver `display: none`) or uncover a box in layout.
    pub fn set_covered(&mut self, id: SlotId, covered: bool) -> Result<(), CoreFault> {
        self.stage(|s| {
            if let Some(driver) = s.layout_links.driver.as_mut() {
                driver.set_covered(id, covered)?;
            }
            s.layout.needs_flush = true;
            Ok(())
        })
    }
    fn change_kind(
        &mut self,
        id: SlotId,
        off: LayoutKind,
        on: LayoutKind,
        enable: bool,
    ) -> Result<(), CoreFault> {
        self.stage(|s| {
            let Some(row) = s.layout.rows.get(id) else {
                return Ok(());
            };
            if (row.kind == off || row.kind == on) && (row.kind == on) != enable {
                let kind = if enable { on } else { off };
                let j = &mut s.scratch.journal;
                s.layout.edit(id, j)?.kind = kind;
                if let Some(driver) = s.layout_links.driver.as_mut() {
                    driver.set_kind(id, kind)?;
                }
                s.layout
                    .sync_paragraph_runs(id, None, &mut s.layout_links.driver)?;
                s.layout.needs_flush = true;
            }
            Ok(())
        })
    }

    pub fn layout_node(
        &mut self,
        text: &str,
        parent: Option<SlotId>,
        kind: LayoutKind,
        space: Constraints,
        site: StyleSite,
    ) -> Result<SlotId, CoreFault> {
        let id = self.layout_node_before(text, parent, kind, space, site, None)?;
        self.body_paint(id, None)?;
        Ok(id)
    }
    pub(crate) fn layout_node_before(
        &mut self,
        text: &str,
        parent: Option<SlotId>,
        kind: LayoutKind,
        space: Constraints,
        site: StyleSite,
        before: Option<&mut crate::keyed::InsertPoint>,
    ) -> Result<SlotId, CoreFault> {
        let id = self.create_text(text)?;
        self.stage(|s| {
            let Some(Write::Create(_, text_val)) = s.scratch.writes.last() else {
                return Err(CoreFault::StaleSlot);
            };
            let row = Unstyled {
                kind,
                text: text_val.clone(),
                site,
                parent,
                space: space.validate()?,
            };
            s.layout.mount(
                id,
                row,
                text,
                &mut s.scratch.journal,
                &mut s.layout_links.driver,
            )?;
            if let Some(p) = parent {
                s.insert_child(p, id, before)?;
            }
            Ok(id)
        })
    }
    pub(crate) fn body_paint(
        &mut self,
        id: SlotId,
        declaration: Option<u32>,
    ) -> Result<(), CoreFault> {
        let layout = &mut self.session.layout;
        let Some(reads) = layout.named.as_deref().and_then(|held| held.paint.as_ref()) else {
            return Ok(());
        };
        let active = reads(id.slot, declaration);
        self.set_body_paint(id, active)
    }
    /// Update a live mount's subscription in the same turn as a design change.
    pub fn set_body_paint(&mut self, id: SlotId, active: bool) -> Result<(), CoreFault> {
        self.stage(|s| {
            let layout = &mut s.layout;
            let row = layout.row(id)?;
            let was = row.reads_body;
            if was != active {
                let journal = &mut s.scratch.journal;
                if !row.style.get().named {
                    layout.depends(id, was, active, journal)?;
                }
                layout.edit(id, journal)?.reads_body = active;
            }
            Ok(())
        })
    }
    pub fn selector_state(&mut self, id: SlotId, change: StateChange) -> Result<(), CoreFault> {
        self.stage(|s| {
            let row = s.layout.edit(id, &mut s.scratch.journal)?;
            if row.site.event(&mut row.state, change)? {
                s.layout
                    .restyle(id, &mut s.scratch.journal, &mut s.layout_links.driver)?;
            }
            Ok(())
        })
    }
    pub fn inline_style_value(&self, id: SlotId, property: StylePropId) -> Option<StyleOperand> {
        self.session
            .layout
            .row(id)
            .ok()
            .and_then(|row| row.inline.get(property))
    }
    pub fn set_style_value(
        &mut self,
        id: SlotId,
        property: StylePropId,
        value: Option<StyleOperand>,
    ) -> Result<(), CoreFault> {
        let run = self.style_run.filter(|(target, _, _)| *target == id);
        let change = self.stage(|s| {
            let row = s.layout.edit(id, &mut s.scratch.journal)?;
            let pixel =
                |operand| matches!(operand, Some(StyleOperand::Value(StyleValue::Length(_))));
            let offset = run.is_some()
                && matches!(
                    property,
                    StylePropId::TOP | StylePropId::RIGHT | StylePropId::BOTTOM | StylePropId::LEFT
                )
                && pixel(value)
                && pixel(row.inline.get(property));
            let initial = run.map_or(1, |(_, _, n)| n);
            Ok(if !row.inline.set(property, value, initial)? {
                InlineChanges::Clean
            } else if offset {
                InlineChanges::Offsets(1 << (property.0 - StylePropId::TOP.0))
            } else {
                InlineChanges::Cascade
            })
        })?;
        if matches!(change, InlineChanges::Clean) {
            return Ok(());
        }
        if let Some((target, changes, _)) = &mut self.style_run {
            if *target == id {
                *changes = changes.merge(change);
                return Ok(());
            }
        }
        self.restyle_box(id, None)
    }

    fn restyle_box(&mut self, id: SlotId, peer: Option<SlotId>) -> Result<(), CoreFault> {
        self.stage(|s| {
            if let Some(other) = peer {
                s.layout.share_inline_style(id, other);
            }
            let ready = peer.and_then(|other| s.layout.matching_style(id, other));
            s.layout.restyle_from(
                id,
                ready,
                &mut s.scratch.journal,
                &mut s.layout_links.driver,
            )
        })
    }

    pub(crate) fn share_inline_style(&mut self, id: SlotId, peer: Option<SlotId>) {
        if let Some(other) = peer {
            self.session.layout.share_inline_style(id, other);
        }
    }

    /// Bound declarations are validated and journaled in order. Only the
    /// resulting cascade can be observed by the following field or child.
    pub(crate) fn with_style_run(
        &mut self,
        id: SlotId,
        peer: Option<SlotId>,
        declarations: usize,
        publish: impl FnOnce(&mut Self) -> Result<(), CoreFault>,
    ) -> Result<(), CoreFault> {
        // Several bindings may write one property. Bound unused room even on a long run.
        let initial = declarations.clamp(1, 16) as u8;
        let previous = self.style_run.replace((id, InlineChanges::Clean, initial));
        let result = publish(self);
        let changes = self.style_run.map(|(_, changes, _)| changes);
        self.style_run = previous;
        self.guarded(|_| result)?;
        match changes {
            Some(InlineChanges::Offsets(mask)) if previous.is_none() => self.stage(|s| {
                s.layout
                    .shifted(id, mask, &mut s.scratch.journal, &mut s.layout_links.driver)
            }),
            None | Some(InlineChanges::Clean) => Ok(()),
            _ => self.restyle_box(id, peer.filter(|_| previous.is_none())),
        }
    }

    pub fn set_layout_style(&mut self, id: SlotId, site: StyleSite) -> Result<(), CoreFault> {
        self.stage(|s| {
            let r = s.layout.edit(id, &mut s.scratch.journal)?;
            r.site = site;
            let last = r.parent.is_some() && r.next.is_none();
            r.site.last(&mut r.state, last)?;
            s.layout
                .restyle(id, &mut s.scratch.journal, &mut s.layout_links.driver)
        })
    }
    pub fn set_body_font(&mut self, roots: &[SlotId], body: BodyFont) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.layout.set_body(
                roots,
                body,
                &mut s.scratch.journal,
                &mut s.layout_links.driver,
            )
        })
    }
    pub fn layout_parent(&self, id: SlotId) -> Option<SlotId> {
        self.session.layout.row(id).ok().and_then(|r| r.parent)
    }
    pub fn is_rtl(&self, id: SlotId) -> bool {
        self.session
            .layout
            .style(id)
            .is_some_and(|s| s.direction == crate::style_ir::Direction::Rtl)
    }
    pub fn layout_fills_root(&self, id: SlotId) -> bool {
        let Ok(row) = self.session.layout.row(id) else {
            return false;
        };
        let Some(parent) = row.parent else {
            return true;
        };
        if row.prev.is_some() || row.next.is_some() {
            return false;
        }
        self.session
            .layout
            .row(parent)
            .ok()
            .is_some_and(|p| p.parent.is_none())
    }
    /// Flush layout in the current turn and read `id`'s settled bounding box (`LLP 1212.003` D1).
    pub fn layout_rect(&mut self, id: SlotId) -> Result<Rect, CoreFault> {
        self.guarded(|s| {
            s.flush_layout()?;
            s.layout
                .output(id)
                .map(|o| o.rect)
                .ok_or(CoreFault::StaleSlot)
        })
    }
    pub fn constrain_root(&mut self, id: SlotId, space: Constraints) -> Result<(), CoreFault> {
        self.stage(|s| {
            let space = space.validate()?;
            let row = s.layout.row(id)?;
            if row.parent.is_some() {
                return Err(CoreFault::TypeMismatch);
            }
            if row.space != space {
                s.layout.edit(id, &mut s.scratch.journal)?.space = space;
                if let Some(driver) = s.layout_links.driver.as_mut() {
                    driver.constrain_root(id, space)?;
                }
                s.layout.needs_flush = true;
            }
            Ok(())
        })
    }
}
impl ViewQuery<'_, '_> {
    pub fn layout(&mut self, id: SlotId) -> Result<LayoutOutput, CoreFault> {
        self.turn.guarded(|s| {
            s.flush_layout()?;
            s.layout.output(id).ok_or(CoreFault::StaleSlot)
        })
    }
    pub fn computed_style(&mut self, id: SlotId) -> Result<ComputedStyle, CoreFault> {
        self.turn
            .guarded(|s| s.layout.style(id).ok_or(CoreFault::StaleSlot)?.try_copy())
    }
}
