//! Exact 3 terminal host over `CoreEngine` + `(exact_scene::Snapshot, TerminalCompanion)`
//! (LLP 1211 D2–D7).
//!
//! Drives `CoreEngine` directly through its native `Calls::take_calls` -> `Reply::Called`
//! and `Work::Http` -> `Reply::Http` doors, acknowledges revisions only *after* frame
//! flush (post-flush arming), and owns zero mirror trees (P12).

use crate::color::ColorDepth;
pub use crate::handlers::{CallHandler, FixtureHttp, HttpHandler};
use crate::image::{Images, Protocol};
use crate::measure::CellPlatform;
use crate::paint::{paint, PaintContext, Painted};
use crate::surface::TerminalCapabilities;
use crate::{COLUMN, ROW};
use exact_core_engine::{
    Capability, CoreEngine, DataPath, TerminalCompanion, TerminalSurfaceSample,
};
use exact_core_plan::Links;
use exact_engine_api::{
    Acknowledgement, Call, CallFailure, CallFailureKind, Engine, Event, Reply, Viewport, Work,
};
use exact_plan::{Plan, Value};
use exact_scene::Snapshot;
use std::collections::HashMap;
use unicode_segmentation::UnicodeSegmentation;

/// Rendering mode of a terminal host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Alternate screen buffer, full viewport diffing.
    Fullscreen,
    /// Inline scrollback mode: settled `role="log"` entries print once into terminal
    /// scrollback while the live tail redraws below.
    Inline,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Fullscreen => "fullscreen",
            Mode::Inline => "inline",
        }
    }
}

/// Outcome of handling one terminal input event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum After {
    Continue,
    Quit,
}

/// One child of a `role="log"` transcript container for inline scrollback retirement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptEntry {
    pub node: u32,
    pub id: String,
    /// Authored `id="..."` attribute when declared (stable across live reloads).
    pub authored_id: Option<String>,
    pub busy: bool,
    pub bottom: usize,
}

/// Exact 3 terminal host wrapping one `CoreEngine` session.
pub struct Host<
    C: CallHandler = (),
    H: HttpHandler = (),
    const DATA: bool = true,
    const EDITS: bool = true,
    const ROUTES: bool = true,
    const SELECT: u32 = { u32::MAX },
> {
    pub(crate) engine: CoreEngine<DATA, EDITS, ROUTES, SELECT>,
    links: Links,
    pub(crate) engine_id: u64,
    pub(crate) boot_inits: Vec<Option<Value>>,
    /// Monotonic counter incremented whenever the plan is hot-reloaded.
    pub reload_epoch: u64,
    pub(crate) calls: C,
    http: H,
    pub mode: Mode,
    cols: usize,
    pub(crate) rows: usize,
    pub(crate) snapshot: Snapshot,
    pub(crate) companion: TerminalCompanion,
    /// Revision pending post-flush acknowledgement (LLP 1211 D3).
    pub(crate) pending_ack: Option<u64>,
    /// Host commands emitted while an earlier revision was awaiting presentation.
    pub(crate) pending_commands: Vec<(String, Vec<Value>)>,
    /// Active presented painting (activated only after flush).
    pub(crate) presented: Option<Painted>,
    /// Revision at which each node was first shown on screen (typed-ahead arming).
    pub(crate) shown_at_frame: HashMap<u32, u64>,
    /// Number of flushed frames.
    pub frames: u64,
    /// Monotonic visual generation incremented on scene, focus, caret, scroll, or modal change.
    pub generation: u64,
    /// Inline live-region screen row anchor received from `ESC[6n` cursor position response.
    pub(crate) anchor_row: i32,
    /// Current `exactSurface("terminal")` fields published to the app.
    surface_log: u64,
    surface_printed: String,
    surface_seq: u64,
    /// Current keyboard focus responder (host-owned over applied snapshot).
    pub(crate) focus: Option<u32>,
    /// Caret offset in grapheme clusters for focused editable field.
    pub(crate) caret: usize,
    /// Live editable text values mirrored locally while typing.
    pub(crate) field_text: HashMap<u32, String>,
    /// Per-scroller vertical scroll offset in layout pixels.
    pub(crate) scroll: HashMap<u32, f32>,
    /// Whether dark appearance is active (`OSC 11` or `prefer`).
    pub dark: bool,
    /// Color quantization depth.
    pub colors: ColorDepth,
    /// Image protocol.
    pub image_protocol: Protocol,
    /// Probed terminal cell pixel dimensions `(width, height)`.
    pub(crate) cell_px: (u16, u16),
    /// Decoded PNG image cache.
    pub images: Images,
    /// URLs opened via `openURL` (for headless inspection).
    pub opened_urls: Vec<String>,
    /// Set when the app calls `close()` with no dialog argument.
    pub closed: bool,
    /// Optional explicit cursor override `(col, row)` (e.g. modal editors).
    pub cursor_override: Option<(usize, usize)>,
    /// Dev-only runtime VM override for the compiled-in `raster.ibx.ts` kernel (`LLP 1211.004`).
    #[cfg(feature = "kernel-override")]
    pub(crate) raster_override: Option<std::sync::Arc<dyn crate::raster::PixelRasterOverride>>,
}

#[cfg(feature = "dynamic-links")]
impl<C: CallHandler, H: HttpHandler> Host<C, H> {
    /// Boot a terminal plan at `url` (usually `"/"`) with `cols × rows` cells using
    /// dynamic terminal links (`exact_core_link::terminal()`).
    pub fn boot(
        plan: Plan,
        url: &str,
        calls: C,
        http: H,
        mode: Mode,
        cols: usize,
        rows: usize,
    ) -> Result<Self, String> {
        Self::boot_product(
            plan,
            url,
            calls,
            http,
            mode,
            cols,
            rows,
            exact_core_link::terminal(),
        )
    }
}

impl<
        C: CallHandler,
        H: HttpHandler,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    > Host<C, H, DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    /// Boot a terminal plan with product-scoped `links` generated at build time via
    /// `exact_core_link::emit_terminal` (or `emit_terminal_module`).
    #[allow(clippy::too_many_arguments)]
    pub fn boot_product(
        plan: Plan,
        url: &str,
        calls: C,
        http: H,
        mode: Mode,
        cols: usize,
        rows: usize,
        links: Links,
    ) -> Result<Self, String> {
        let viewport = Viewport {
            width: cols.max(1) as f32 * COLUMN,
            height: rows.max(1) as f32 * ROW,
            font: ROW,
        };
        let mut engine =
            CoreEngine::open_terminal(plan, 1, Box::new(CellPlatform), viewport, links)?;
        let initial_surface = TerminalSurfaceSample {
            mode: mode.name().to_string(),
            images: "blocks".to_string(),
            colors: ColorDepth::TrueColor as u8,
            log: 0,
            printed: String::new(),
            seq: 0,
        };
        let boot_inits = engine.open_terminal_with_surface(url, initial_surface)?;
        let mut host = Self {
            engine,
            links,
            engine_id: 1,
            boot_inits,
            reload_epoch: 0,
            calls,
            http,
            mode,
            cols: cols.max(1),
            rows: rows.max(1),
            snapshot: Snapshot::default(),
            companion: TerminalCompanion::default(),
            pending_ack: None,
            pending_commands: Vec::new(),
            presented: None,
            shown_at_frame: HashMap::new(),
            frames: 0,
            generation: 1,
            anchor_row: 0,
            surface_log: 0,
            surface_printed: String::new(),
            surface_seq: 0,
            focus: None,
            caret: 0,
            field_text: HashMap::new(),
            scroll: HashMap::new(),
            dark: true,
            colors: ColorDepth::TrueColor,
            image_protocol: Protocol::Blocks,
            cell_px: (8, 16),
            images: Images::default(),
            opened_urls: Vec::new(),
            closed: false,
            cursor_override: None,
            #[cfg(feature = "kernel-override")]
            raster_override: None,
        };
        host.settle()?;
        Ok(host)
    }

    /// Hot-reload a newly compiled terminal [`Plan`] into this running host while
    /// preserving `calls`, `http`, terminal mode, viewport, and scrollback state.
    pub fn reload_plan(&mut self, plan: Plan, url: &str) -> Result<(), String> {
        let viewport = Viewport {
            width: self.cols.max(1) as f32 * COLUMN,
            height: self.rows.max(1) as f32 * ROW,
            font: ROW,
        };
        let next_id = self.engine_id.wrapping_add(1).max(1);
        let mut engine =
            CoreEngine::open_terminal(plan, next_id, Box::new(CellPlatform), viewport, self.links)?;
        let next_seq = self.surface_seq.wrapping_add(1);
        let mut surface = self.current_surface_sample();
        surface.seq = next_seq;
        let boot_inits = engine.open_terminal_with_surface(url, surface)?;

        let old_tickets = self.engine.drain_terminal_live_tickets();
        if !old_tickets.is_empty() {
            self.calls.on_cancelled(&old_tickets);
        }

        self.engine = engine;
        self.engine_id = next_id;
        self.boot_inits = boot_inits;
        self.reload_epoch = self.reload_epoch.wrapping_add(1);
        self.snapshot = Snapshot::default();
        self.companion = TerminalCompanion::default();
        self.pending_ack = None;
        self.pending_commands.clear();
        self.presented = None;
        self.shown_at_frame.clear();
        self.focus = None;
        self.caret = 0;
        self.field_text.clear();
        self.scroll.clear();
        self.closed = false;
        self.cursor_override = None;
        self.surface_seq = next_seq;
        self.generation = self.generation.wrapping_add(1);
        self.settle()?;
        Ok(())
    }

    pub fn size(&self) -> (usize, usize) {
        (self.cols, self.rows)
    }

    pub fn colors(&self) -> ColorDepth {
        self.colors
    }

    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    pub fn companion(&self) -> &TerminalCompanion {
        &self.companion
    }

    pub fn focused(&self) -> Option<u32> {
        self.focus
    }

    pub fn calls(&self) -> &C {
        &self.calls
    }

    pub fn calls_mut(&mut self) -> &mut C {
        &mut self.calls
    }

    pub fn http_mut(&mut self) -> &mut H {
        &mut self.http
    }

    pub fn engine(&self) -> &CoreEngine<DATA, EDITS, ROUTES, SELECT> {
        &self.engine
    }

    pub fn engine_mut(&mut self) -> &mut CoreEngine<DATA, EDITS, ROUTES, SELECT> {
        &mut self.engine
    }

    /// Resize the terminal viewport and re-settle layout.
    pub fn resize(&mut self, cols: usize, rows: usize) -> Result<(), String> {
        self.cols = cols.max(1);
        self.rows = rows.max(1);
        self.calls.on_resize(self.cols, self.rows);
        let viewport = Viewport {
            width: self.cols as f32 * COLUMN,
            height: self.rows as f32 * ROW,
            font: ROW,
        };
        self.engine.resize(viewport);
        self.settle()?;
        if let Some(f) = self.focus {
            self.scroll_node_into_view(f, "nearest");
        }
        self.clamp_scroll_offsets();
        self.generation = self.generation.wrapping_add(1);
        Ok(())
    }

    /// Monotonic generation of any retained `SurfaceStore` attached to the call handler.
    pub fn surface_generation(&self) -> u64 {
        self.calls
            .surfaces()
            .map_or(0, crate::surface::SurfaceStore::generation)
    }

    /// Update probed terminal capabilities (`colors`, `graphics`, `cell_px`, `dark`) and notify
    /// the call handler if any capability changed (`LLP 1211.002` D2).
    pub fn set_capabilities(
        &mut self,
        colors: ColorDepth,
        graphics: Protocol,
        cell_px: (u16, u16),
        dark: bool,
    ) {
        self.colors = colors;
        self.image_protocol = graphics;
        self.cell_px = (cell_px.0.max(1), cell_px.1.max(1));
        self.dark = dark;
        let caps = TerminalCapabilities {
            colors,
            graphics,
            cell_px_w: self.cell_px.0,
            cell_px_h: self.cell_px.1,
            dark,
        };
        let changed = self
            .calls
            .surfaces()
            .is_none_or(|store| store.set_capabilities(caps));
        if changed {
            self.calls.on_capabilities_changed(caps);
        }
    }

    /// Navigate to `url` via `CoreEngine::open`.
    pub fn open_url_route(&mut self, url: &str) -> Result<(), String> {
        self.engine.open(url).map_err(|r| format!("{r:?}"))?;
        self.settle()
    }

    /// Drain pending turns, app calls, HTTP work, and apply the latest scene revision.
    /// Does NOT acknowledge the revision until [`Self::commit_presented`] is called
    /// after frame bytes are written.
    pub fn settle(&mut self) -> Result<(), String> {
        let async_mode = self.calls.is_async();
        for _ in 0..64 {
            let mut delivered_any = false;

            if async_mode {
                let replies = self.calls.drain_replies();
                if !replies.is_empty() {
                    for (cap, reply) in replies {
                        self.engine.deliver(&cap, reply);
                    }
                    delivered_any = true;
                }
                if let Some(sources) = self.calls.take_refresh_sources() {
                    let refs: Vec<&str> = sources.iter().map(String::as_str).collect();
                    if self.engine.refresh_terminal_sources(&refs)? {
                        delivered_any = true;
                    }
                }
            }

            while !matches!(
                self.engine.run(),
                exact_engine_api::Verdict::Idle
                    | exact_engine_api::Verdict::Ended
                    | exact_engine_api::Verdict::Suspended
            ) {}

            // Drain app calls (`released_calls` -> `Reply::Called`).
            let pending_calls: Vec<Call<Capability>> = self.engine.released_calls();
            if self.dispatch_pending_calls(pending_calls) {
                delivered_any = true;
            }

            // Drain HTTP work (`Engine::take_work` -> `Reply::Response` / `Reply::Failed`).
            let work: Vec<Work<Capability>> = self.engine.take_work();
            for item in work {
                let body_str = (!item.body.is_empty())
                    .then(|| std::str::from_utf8(&item.body).ok())
                    .flatten();
                let reply = self.http.fetch(&item.method, &item.url, body_str);
                self.engine.deliver(&item.capability, reply);
                delivered_any = true;
            }

            if !delivered_any {
                break;
            }
        }

        // Keep `pending_ack` held until `commit_presented()` completes after flush
        // (`LLP 1211 D3`). While `pending_ack` is set, CoreEngine holds newer turns
        // coalesced until that revision is acknowledged, and commands emitted by those
        // turns wait in `pending_commands` until their revision is applied.
        self.pending_commands
            .extend(self.engine.drain_terminal_commands());
        let mut applied_now = false;
        if self.pending_ack.is_none() {
            if let Some((rev, companion)) = self
                .engine
                .take_revision_with_terminal(Some(&self.companion))?
            {
                let rev_num = rev.header.revision;
                let prev_focus_val = self.focus.map(|f| self.current_field_text(f));
                self.snapshot.apply(&rev)?;
                self.companion = companion;
                // Clear local field overrides once the engine commits an authoritative `value`
                // or unmounts the field.
                self.field_text.retain(|nid, _| {
                    self.companion
                        .nodes
                        .get(nid)
                        .is_some_and(|m| m.value.is_none())
                });
                if let Some(f) = self.focus {
                    let next_val = self.current_field_text(f);
                    let len = next_val.graphemes(true).count();
                    // If Contract programmatically replaced the field text (e.g. Tab completion
                    // or clearing draft), move the caret to the end of the new text.
                    if prev_focus_val.as_deref() != Some(next_val.as_str()) {
                        self.caret = len;
                    } else {
                        self.caret = self.caret.min(len);
                    }
                }
                let calls = &mut self.calls;
                self.images
                    .load_companion_with(&self.companion, |src| calls.live_image(src));
                self.pending_ack = Some(rev_num);
                self.generation = self.generation.wrapping_add(1);
                self.reconcile_focus();
                self.clamp_scroll_offsets();
                self.sync_surface_layout();
                applied_now = true;
            }
        }
        if !applied_now {
            let calls = &mut self.calls;
            if self.images.refresh_live(|src| calls.live_image(src)) {
                self.generation = self.generation.wrapping_add(1);
            }
        }
        if applied_now || self.pending_ack.is_none() {
            let commands = std::mem::take(&mut self.pending_commands);
            for (name, args) in commands {
                self.execute_command(&name, &args);
            }
            let latest_modals = self.engine.open_modals();
            if self.companion.open_modals != latest_modals {
                self.companion.open_modals = latest_modals;
                self.generation = self.generation.wrapping_add(1);
                self.reconcile_focus();
            }
        }
        self.clamp_scroll_offsets();
        if let Some(cur) = self.calls.cursor_override() {
            self.cursor_override = Some(cur);
        }
        if self.calls.should_quit() {
            self.closed = true;
        }
        Ok(())
    }

    fn dispatch_pending_calls(&mut self, pending_calls: Vec<Call<Capability>>) -> bool {
        if self.calls.is_async() {
            let cancelled = self.engine.take_cancelled();
            if !cancelled.is_empty() {
                self.calls.on_cancelled(&cancelled);
            }
            for call in pending_calls {
                self.calls.dispatch_async(call);
            }
            false
        } else {
            let mut delivered_any = false;
            for call in pending_calls {
                let mut reader = exact_plan::bytes::Reader::new(&call.args);
                let decoded_args: Vec<Value> = match Value::decode(&mut reader) {
                    Ok(Value::List(items)) => items.to_vec(),
                    Ok(other) => vec![other],
                    Err(e) => {
                        self.engine.deliver(
                            &call.capability,
                            Reply::Called(Err(CallFailure::new(
                                CallFailureKind::BadArguments,
                                format!("decode call args: {e:?}"),
                            ))),
                        );
                        delivered_any = true;
                        continue;
                    }
                };
                let reply = match self.calls.call(&call.source, &decoded_args) {
                    Ok(val) => {
                        let mut writer = exact_plan::bytes::Writer::default();
                        val.encode(&mut writer);
                        Reply::Called(Ok(writer.into_vec()))
                    }
                    Err(err) => {
                        Reply::Called(Err(CallFailure::new(CallFailureKind::Unavailable, err)))
                    }
                };
                self.engine.deliver(&call.capability, reply);
                delivered_any = true;
            }
            delivered_any
        }
    }

    fn clamp_scroll_offsets(&mut self) {
        self.scroll.retain(|&nid, off| {
            let Some((_, _, _, ph)) = self.snapshot.window_frame(nid) else {
                return false;
            };
            let content_h = self
                .companion
                .nodes
                .get(&nid)
                .and_then(|m| m.content_bottom)
                .unwrap_or(ph);
            let max_off = (content_h - ph).max(0.0);
            *off = off.clamp(0.0, max_off);
            true
        });
    }

    fn execute_command(&mut self, name: &str, args: &[Value]) {
        match name {
            "close" => {
                let target = args.first().and_then(Value::as_str).unwrap_or("");
                if target.is_empty() {
                    self.closed = true;
                } else {
                    self.engine.close_terminal_modal_silently(target);
                    self.reconcile_focus();
                }
            }
            "openURL" => {
                if let Some(url) = args.first().and_then(Value::as_str) {
                    self.opened_urls.push(url.to_string());
                }
            }
            "focus" => {
                if let Some(id) = args.first().and_then(Value::as_str) {
                    if let Some(node) = self.find_by_id(id).or_else(|| self.find_by_test_id(id)) {
                        let prev = (self.focus, self.caret);
                        self.focus = Some(node);
                        self.sync_caret_to_end(node);
                        if (self.focus, self.caret) != prev {
                            self.generation = self.generation.wrapping_add(1);
                        }
                    }
                }
            }
            "scrollBy" => {
                if let Some(id) = args.first().and_then(Value::as_str) {
                    let dy = args
                        .get(2)
                        .and_then(|v| match v {
                            Value::Number(n) => Some(*n as f32),
                            _ => None,
                        })
                        .unwrap_or(0.0);
                    if let Some(node) = self.find_by_id(id).or_else(|| self.find_by_test_id(id)) {
                        let cur = self.scroll.get(&node).copied().unwrap_or(0.0);
                        let content_h = self
                            .companion
                            .nodes
                            .get(&node)
                            .and_then(|m| m.content_bottom)
                            .unwrap_or(f32::INFINITY);
                        let view_h = self
                            .snapshot
                            .window_frame(node)
                            .map_or(self.rows as f32 * ROW, |f| f.3);
                        let max_off = (content_h - view_h).max(0.0);
                        let next = (cur + dy).clamp(0.0, max_off);
                        if (next - cur).abs() >= 0.01 {
                            self.scroll.insert(node, next);
                            self.generation = self.generation.wrapping_add(1);
                        }
                    }
                }
            }
            "scrollIntoView" => {
                if let Some(id) = args.first().and_then(Value::as_str) {
                    let block = args.get(1).and_then(Value::as_str).unwrap_or("nearest");
                    if let Some(target) = self.find_by_id(id).or_else(|| self.find_by_test_id(id)) {
                        self.scroll_node_into_view(target, block);
                    }
                }
            }
            "showModal" => {
                self.reconcile_focus();
            }
            _ => {}
        }
    }

    pub(crate) fn scroll_node_into_view(&mut self, target: u32, block: &str) {
        let Some((_, mut ty, _, th)) = self.snapshot.window_frame(target) else {
            return;
        };
        let mut anc = self.snapshot.parent(target);
        while let Some(p) = anc {
            if self
                .snapshot
                .item(p)
                .is_some_and(|i| i.node.flags & exact_scene::flag::SCROLLS != 0)
            {
                if let Some((_, py, _, ph)) = self.snapshot.window_frame(p) {
                    let rel_y = ty - py;
                    let cur = self.scroll.get(&p).copied().unwrap_or(0.0);
                    let content_h = self
                        .companion
                        .nodes
                        .get(&p)
                        .and_then(|m| m.content_bottom)
                        .unwrap_or((rel_y + th).max(ph));
                    let max_off = (content_h - ph).max(0.0);
                    let desired = match block {
                        "start" => rel_y,
                        "center" => rel_y - (ph - th) * 0.5,
                        "end" => rel_y + th - ph,
                        _ => {
                            if rel_y < cur {
                                rel_y
                            } else if rel_y + th > cur + ph {
                                rel_y + th - ph
                            } else {
                                cur
                            }
                        }
                    };
                    let next = desired.clamp(0.0, max_off);
                    if (next - cur).abs() >= 0.01 {
                        self.scroll.insert(p, next);
                        self.generation = self.generation.wrapping_add(1);
                    }
                    ty -= next;
                }
            }
            anc = self.snapshot.parent(p);
        }
    }

    /// Stage the current frame without activating its hit map yet.
    pub fn stage_frame(&self) -> Painted {
        self.stage_slice(0, self.rows, true)
    }

    /// Stage document rows `top..top + rows` into a `cols × rows` cell grid.
    pub fn stage_slice(&self, top: usize, rows: usize, include_modals: bool) -> Painted {
        let ctx = PaintContext {
            snapshot: &self.snapshot,
            companion: &self.companion,
            focus: self.focus,
            scroll: &self.scroll,
            caret: self.caret,
            dark: self.dark,
            colors: self.colors,
            images: &self.images,
            surfaces: self.calls.surfaces(),
            cell_px: self.cell_px,
            center_modals: self.mode == Mode::Fullscreen,
            override_text: &self.field_text,
            cursor_override: self.cursor_override,
            #[cfg(feature = "kernel-override")]
            raster_override: self.raster_override.as_deref(),
        };
        let roots = self.snapshot.roots();
        paint(&ctx, roots, self.cols, rows.max(1), top, include_modals)
    }

    /// Find the mounted `role="log"` transcript container (if any).
    pub fn log_node(&self) -> Option<u32> {
        for nid in self.snapshot.all_reading_order() {
            if self.companion.nodes.get(&nid).is_some_and(|m| m.role_log) {
                return Some(nid);
            }
        }
        None
    }

    /// Children of the mounted `role="log"` container with settled (`!aria_busy`) status
    /// and snapped bottom row.
    pub fn transcript(&self) -> Vec<TranscriptEntry> {
        let Some(log) = self.log_node() else {
            return Vec::new();
        };
        let Some(item) = self.snapshot.item(log) else {
            return Vec::new();
        };
        let mut out = Vec::with_capacity(item.children.len());
        for &cid in &item.children {
            let meta = self.companion.nodes.get(&cid);
            let authored_id = meta.and_then(|m| m.id.clone());
            let id = authored_id.clone().unwrap_or_else(|| cid.to_string());
            let busy = meta.is_some_and(|m| m.aria_busy);
            let bottom = self
                .snapshot
                .window_frame(cid)
                .map_or(0, |(_, y, _, h)| ((y + h) / ROW).round().max(0.0) as usize);
            out.push(TranscriptEntry {
                node: cid,
                id,
                authored_id,
                busy,
                bottom,
            });
        }
        out
    }

    /// Total document height in cell rows across non-modal, non-inert subtrees.
    pub fn document_rows(&self) -> usize {
        fn walk(
            snapshot: &Snapshot,
            companion: &TerminalCompanion,
            nid: u32,
            max_bottom: &mut usize,
        ) {
            if snapshot.navigation_covered(nid) {
                return;
            }
            if companion
                .nodes
                .get(&nid)
                .is_some_and(|m| m.semantic_tag.as_deref() == Some("dialog"))
            {
                return;
            }
            if let Some((_, y, _, h)) = snapshot.window_frame(nid) {
                let b = ((y + h) / ROW).round().max(0.0) as usize;
                *max_bottom = (*max_bottom).max(b);
            }
            if let Some(item) = snapshot.item(nid) {
                for &child in &item.children {
                    walk(snapshot, companion, child, max_bottom);
                }
            }
        }
        let mut max_bottom = 0usize;
        for &root in self.snapshot.roots() {
            walk(&self.snapshot, &self.companion, root, &mut max_bottom);
        }
        max_bottom.max(1)
    }

    /// Whether a modal dialog is currently open.
    pub fn has_layer(&self) -> bool {
        !self.companion.open_modals.is_empty()
    }

    /// Snapped height in rows of the topmost open modal dialog (for downward anchoring).
    pub fn layer_rows(&self) -> Option<usize> {
        let top_id = self.companion.open_modals.last()?;
        let nid = self.find_by_id(top_id)?;
        let (_, _, _, h) = self.snapshot.window_frame(nid)?;
        Some((h / ROW).round().max(1.0) as usize)
    }

    /// Anchor inline mouse coordinates to the live region's top screen row (from `ESC[6n`).
    pub fn set_anchor(&mut self, screen_row: i32) {
        self.anchor_row = screen_row.max(0);
    }

    pub(crate) fn current_surface_sample(&self) -> TerminalSurfaceSample {
        let images = match self.image_protocol {
            Protocol::Kitty => "kitty",
            Protocol::Iterm => "iterm",
            Protocol::Blocks => "blocks",
        };
        TerminalSurfaceSample {
            mode: self.mode.name().to_string(),
            images: images.to_string(),
            colors: self.colors as u8,
            log: self.surface_log,
            printed: self.surface_printed.clone(),
            seq: self.surface_seq,
        }
    }

    fn push_surface_sample(&mut self) -> Result<bool, String> {
        self.engine
            .update_terminal_surface(self.current_surface_sample())
    }

    /// Publish updated scrollback retirement state `(log, printed)` into
    /// `exactSurface("terminal")` post-flush and re-settle synchronously.
    pub fn sync_surface_printed(&mut self, log: u64, printed: String) -> Result<(), String> {
        if self.surface_log == log && self.surface_printed == printed {
            return Ok(());
        }
        self.surface_log = log;
        self.surface_printed = printed;
        if self.push_surface_sample()? {
            self.settle()?;
        }
        Ok(())
    }

    /// Increment `exactSurface("terminal").seq` (for background agent/SSE/animation wakes)
    /// and re-settle synchronously without a layout resize.
    pub fn bump_seq(&mut self) -> Result<(), String> {
        self.surface_seq = self.surface_seq.wrapping_add(1);
        if self.push_surface_sample()? {
            self.settle()?;
        }
        Ok(())
    }

    /// Activate a staged painting and acknowledge its revision *after* frame bytes
    /// have been written (LLP 1211 D3 — prevents typed-ahead arming against unshown UI).
    pub fn commit_presented(&mut self, painted: Painted) {
        self.frames += 1;
        let frame_no = self.frames;
        let shown_set: std::collections::HashSet<u32> = painted.shown.iter().copied().collect();
        self.shown_at_frame.retain(|id, _| shown_set.contains(id));
        for &id in &painted.shown {
            self.shown_at_frame.entry(id).or_insert(frame_no);
        }
        self.presented = Some(painted);
        if let Some(rev) = self.pending_ack.take() {
            self.engine.acknowledge(Acknowledgement {
                session: self.snapshot.header.session,
                generation: self.snapshot.header.generation,
                revision: rev,
            });
            let _ = self.settle();
        }
    }

    /// Whether an applied revision is still waiting for post-flush acknowledgement.
    pub fn has_pending_ack(&self) -> bool {
        self.pending_ack.is_some()
    }

    /// Convenience for tests/callers: stage, activate, and return the active painting,
    /// draining any coalesced revision that arrived while an earlier one was pending ack.
    pub fn frame(&mut self) -> &Painted {
        for _ in 0..8 {
            let staged = self.stage_frame();
            self.commit_presented(staged);
            if self.pending_ack.is_none() {
                break;
            }
        }
        self.presented.as_ref().unwrap()
    }

    /// Whether `node` was already shown in a previously flushed frame.
    pub fn is_armed(&self, node: u32) -> bool {
        self.shown_at_frame.contains_key(&node)
    }

    /// Active focusable nodes in reading order within the current modal scope.
    pub fn focusable_order(&self) -> Vec<u32> {
        let modal_root = self.companion.open_modals.last().and_then(|modal_id| {
            self.companion
                .nodes
                .iter()
                .find(|(_, m)| m.id.as_deref() == Some(modal_id.as_str()))
                .map(|(&nid, _)| nid)
        });
        let roots = match &modal_root {
            Some(m) => std::slice::from_ref(m),
            None => self.snapshot.roots(),
        };
        let mut out = Vec::new();
        for &r in roots {
            self.collect_focusable(r, modal_root.is_some(), &mut out);
        }
        out
    }

    fn collect_focusable(&self, node: u32, in_modal: bool, out: &mut Vec<u32>) {
        let Some(item) = self.snapshot.item(node) else {
            return;
        };
        if self.snapshot.inert(node) {
            return;
        }
        let meta = self.companion.nodes.get(&node);
        if !in_modal && meta.is_some_and(|m| m.semantic_tag.as_deref() == Some("dialog")) {
            return;
        }
        let flags = item.node.flags;
        let disabled = flags & exact_scene::flag::DISABLED != 0;
        let focusable = !disabled
            && (flags
                & (exact_scene::flag::FOCUSABLE
                    | exact_scene::flag::PRESSABLE
                    | exact_scene::flag::EDITABLE)
                != 0
                || meta.is_some_and(|m| m.has_press || m.href.is_some()));
        if focusable {
            out.push(node);
        }
        for &c in &item.children {
            self.collect_focusable(c, in_modal, out);
        }
    }

    pub(crate) fn allows_traversal(&self, node: u32) -> bool {
        self.companion
            .nodes
            .get(&node)
            .is_none_or(|m| !m.negative_tab_index)
    }

    fn reconcile_focus(&mut self) {
        let mut order = self.focusable_order();
        if let Some(cur) = self.focus {
            if order.contains(&cur) {
                return;
            }
        }
        order.retain(|&node| self.allows_traversal(node));
        self.focus = order
            .iter()
            .copied()
            .find(|&n| self.is_editable(n))
            .or_else(|| order.first().copied());
        if let Some(f) = self.focus {
            self.sync_caret_to_end(f);
        }
    }

    pub(crate) fn sync_caret_to_end(&mut self, node: u32) {
        let text = self.current_field_text(node);
        self.caret = text.graphemes(true).count();
    }

    pub(crate) fn current_field_text(&self, node: u32) -> String {
        if let Some(s) = self.field_text.get(&node) {
            return s.clone();
        }
        if let Some(s) = self
            .companion
            .nodes
            .get(&node)
            .and_then(|m| m.value.as_ref())
        {
            return s.clone();
        }
        self.snapshot
            .row::<exact_scene::Text>(node)
            .map(|(_, t)| t.clone())
            .unwrap_or_default()
    }

    pub(crate) fn is_editable(&self, node: u32) -> bool {
        self.snapshot
            .item(node)
            .is_some_and(|i| i.node.flags & exact_scene::flag::EDITABLE != 0)
    }

    pub(crate) fn is_multiline(&self, node: u32) -> bool {
        self.companion
            .nodes
            .get(&node)
            .is_some_and(|m| m.semantic_tag.as_deref() == Some("textarea"))
    }

    /// Find node by `testId` in the acknowledged companion snapshot or engine directory.
    pub fn find_by_test_id(&mut self, test_id: &str) -> Option<u32> {
        if let Some((&id, _)) = self
            .companion
            .nodes
            .iter()
            .find(|(_, m)| m.test_id.as_deref() == Some(test_id))
        {
            return Some(id);
        }
        match self.engine.sync(exact_engine_api::Question::Find {
            test_id: test_id.to_string(),
        }) {
            Ok(exact_engine_api::Answered::Node(Some(n))) => Some(n),
            _ => None,
        }
    }

    /// Find node by `id` in the acknowledged companion snapshot.
    pub fn find_by_id(&self, id: &str) -> Option<u32> {
        self.companion
            .nodes
            .iter()
            .find(|(_, m)| m.id.as_deref() == Some(id))
            .map(|(&nid, _)| nid)
    }

    /// Press a specific node ID via `CoreEngine::post(Event::Press)`.
    pub fn press_node(&mut self, node: u32) -> Result<(), String> {
        self.engine.post(Event::Press { node });
        self.settle()
    }

    /// Replace text on an editable field via `CoreEngine::post(Event::Text)`.
    pub fn set_field_text(&mut self, node: u32, text: String) -> Result<(), String> {
        self.field_text.insert(node, text.clone());
        self.caret = text.graphemes(true).count();
        self.engine.post(Event::Text { node, text });
        self.settle()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unmounted_field_text_is_pruned_on_next_revision() {
        let src = r#"
component App
  state show = true
  action hide
    show = false
  view
    column width="100%" height="100%"
      if show
        input id="secret" aria-label="Secret" testId="secret"
      button id="hide" press=hide aria-keyshortcuts="h"
        text "Hide"
"#;
        let plan = contract::compile_terminal(src).expect("compile");
        let mut host = Host::boot(plan, "/", (), (), Mode::Fullscreen, 40, 8).unwrap();
        let _ = host.frame();
        let secret = host.find_by_id("secret").unwrap();
        host.set_field_text(secret, "top-secret-password".into())
            .unwrap();
        let _ = host.frame();
        assert_eq!(
            host.field_text.get(&secret).map(String::as_str),
            Some("top-secret-password")
        );
        let hide = host.find_by_id("hide").unwrap();
        host.press_node(hide).unwrap();
        let _ = host.frame();
        assert!(
            host.field_text.is_empty(),
            "unmounted field text leaked: {:?}",
            host.field_text
        );
    }
}
