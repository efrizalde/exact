//! Measure the currently mounted wrappers before exchanging their window. A refused
//! layout restores both the measurement index and the previously installed rows. A
//! report at another width or another body than the last one's invalidates every
//! measured height first: a row's height can follow either. After a change of body
//! alone the mounted wrappers are then measured, since they stand at the new body.
use super::*;
use crate::lists::{index::Window, scroll_offset, WindowTarget};

const APPKIT_OPENING_RESERVE: f64 = 0.125;
// Two 600 point clip movements can arrive before the first reply (LLP 1270.005).
const APPKIT_OPENING_TRAVEL: f64 = 1200.;
const APPKIT_OPENING_ROWS: usize = 24;
const JUMP_THRESHOLD: f64 = 0.45;

#[derive(Clone, Copy)]
pub(super) enum JumpBuffer {
    Fixed,
    // Nearest alignment moves a measured window within its existing row budget.
    Reveal,
    ShiftAtEdges { retain: bool },
}

pub struct WindowFeedback {
    pub offset: f64,
    pub maximum: f64,
    pub measured: bool,
    pub reached_start: bool,
    pub reached: bool,
}

fn physical_max(index: &SizeIndex, port: &exact_core::layout_seam::ScrollPort) -> f64 {
    let [top, _, bottom, _] = port.padding.map(f64::from);
    (index.total_height() + top + bottom - f64::from(port.height)).max(0.0)
}

fn row_width(port: &exact_core::layout_seam::ScrollPort) -> f64 {
    (f64::from(port.width) - f64::from(port.padding[1]) - f64::from(port.padding[3])).max(0.0)
}

#[derive(Clone, Copy)]
pub(crate) enum WindowReader<'a> {
    Single(SlotId, &'a List, &'a Instances<Value>),
    Forest(&'a Windows),
}

impl<'a> WindowReader<'a> {
    fn new(state: Option<&'a State>) -> Option<Self> {
        let region = state?.region.as_ref()?;
        if let Some(windows) = region.windows() {
            return Some(Self::Forest(windows));
        }
        Some(Self::Single(
            region.position.parent,
            region.rows.as_ref()?.1.downcast_ref()?,
            &region.live,
        ))
    }

    fn get(self, id: SlotId) -> Option<(&'a List, &'a Instances<Value>)> {
        match self {
            Self::Single(parent, list, live) => (parent == id).then_some((list, live)),
            Self::Forest(windows) => windows.get(id).map(|w| (&w.list, &w.live)),
        }
    }

    pub(crate) fn request(self, id: SlotId) -> Option<crate::PlacementRequest> {
        if const { !PLACES } {
            return None;
        }
        self.get(id)?.0.placement.planner.pending()
    }

    pub(crate) fn total_count(self, id: SlotId) -> Option<u32> {
        self.get(id)
            .map(|(list, _)| u32::try_from(list.len()).unwrap_or(u32::MAX))
    }

    pub(crate) fn generation(self, core: &CoreSession, id: SlotId) -> Option<u32> {
        match self {
            Self::Single(_, list, _) => list.mounts.live.get(&id).copied(),
            Self::Forest(windows) => windows.generation(core, id),
        }
    }
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub(in crate::state) fn window_reader(&self) -> Option<WindowReader<'_>> {
        if const { SELECT & crate::WINDOWS == 0 } {
            return None;
        }
        WindowReader::new(self.state.as_ref())
    }

    pub(in crate::state) fn unnamed_windows(&self) -> Option<WindowReader<'_>> {
        let windows = self.window_reader()?;
        let region = self.state.as_ref()?.region.as_ref()?;
        let p = &self.plan;
        // A row can mount a different arm later. Look for declarations,
        // including descendants of a component or a slot fill.
        let named = region.row_names.get_or_init(|| {
            p.nodes.iter().any(|n| {
                n.bindings.iter().any(|id| {
                    let b = p.binding(id);
                    b.kind == exact_plan::BindingKind::Prop
                        && b.id == crate::vocab::PropId::TestId as u16
                }) && core::iter::successors(Some(n), |a| a.parent.map(|id| p.node(id)))
                    .any(|a| a.arm.is_some())
            })
        });
        (!named).then_some(windows)
    }

    pub(super) fn list(&self, id: SlotId) -> Option<&List> {
        self.window_reader()?.get(id).map(|(list, _)| list)
    }

    /// Returns whether `ident` (e.g. `"s:card-1"`) exists in the list's full logical index.
    pub fn list_reorder_has_key(&self, id: SlotId, ident: &str) -> bool {
        self.list(id)
            .is_some_and(|l| l.index.borrow().position(ident).is_some())
    }

    /// Returns the immediate logical successor identity of `ident` in the list, if `ident` exists.
    pub fn list_reorder_next_key(&self, id: SlotId, ident: &str) -> Option<Option<String>> {
        let list = self.list(id)?;
        let idx = list.index.borrow();
        let pos = idx.position(ident)?;
        Some(idx.key(pos + 1).map(str::to_owned))
    }

    /// Records a pending native reorder drop so `List::replace` holds the viewport anchor cleanly.
    pub fn list_remember_reorder_drop(
        &mut self,
        id: SlotId,
        source_ident: String,
        before_ident: Option<String>,
    ) {
        if const { SELECT & crate::WINDOWS == 0 } {
            return;
        }
        if let Some((list, _)) = self.window_mut(id) {
            list.pending_reorder_drop = Some((source_ident, before_ident));
        }
    }

    /// Mounted virtualized list container slots (`LLP 1251.000`).
    /// Returns empty with zero code linked when `WINDOWS == 0`.
    pub fn virtualized_list_slots(&self) -> Vec<SlotId> {
        match self.window_reader() {
            Some(WindowReader::Single(parent, ..)) => alloc::vec![parent],
            Some(WindowReader::Forest(windows)) => windows.slots().collect(),
            None => Vec::new(),
        }
    }

    /// Returns the total logical row count of a virtualized list (`LLP 1215.004`).
    pub fn list_total_count(&self, id: SlotId) -> Option<usize> {
        self.list(id).map(List::len)
    }

    /// Return sources from a direct item field on the same unconditional image
    /// declaration. Reading the records runs no row body and mounts no nodes.
    pub fn next_image_sources(
        &self,
        id: SlotId,
        image: SlotId,
        forward: bool,
    ) -> Option<Vec<&str>> {
        use crate::vocab::{NodeType, PropId, StyleId};
        use exact_plan::{BindingKind, Opcode};
        let list = self.list(id)?;
        let p = &self.plan;
        let node = p.nodes.get(self.core().declaration(image)? as usize)?;
        let arm = node.arm?;
        if node.node_type != NodeType::Image as u8
            || p.arm(arm).region.0 != list.site.region
            || !list.mounts.live.contains_key(&image)
            || !node.handlers.is_empty()
        {
            return None;
        }
        for parent in core::iter::successors(Some(node), |n| n.parent.map(|i| p.node(i))) {
            if parent.arm != Some(arm)
                || parent.bindings.iter().any(|b| {
                    let binding = p.binding(b);
                    binding.kind == BindingKind::Style
                        && binding.id == StyleId::Display as u16
                        && !crate::direct(&p.code_at(binding.expr), Opcode::Str).is_some_and(
                            |key| matches!(p.str(exact_plan::StrId(key)), "flex" | "block"),
                        )
                })
            {
                return None;
            }
        }
        let mut field = None;
        for binding in node
            .bindings
            .iter()
            .map(|i| p.binding(i))
            .filter(|b| b.kind == BindingKind::Prop)
        {
            if binding.id == PropId::Loading as u16 {
                return None;
            }
            if binding.id == PropId::ImageSource as u16 {
                let [first, 0, 0, get, lo, hi, end] = *p.code_at(binding.expr) else {
                    return None;
                };
                if first != Opcode::LoadItem as u8
                    || get != Opcode::Field as u8
                    || end != Opcode::Return as u8
                    || field.is_some()
                {
                    return None;
                }
                field = Some(u16::from_le_bytes([lo, hi]) as usize);
            }
        }
        let field = field?;
        let mut rows = list.mounted_row_indices();
        let edge = if forward {
            rows.next_back()
        } else {
            rows.next()
        };
        Some(
            (1..=4)
                .filter_map(|n| {
                    let i = if forward {
                        edge?.checked_add(n)?
                    } else {
                        edge?.checked_sub(n)?
                    };
                    let Value::Record(record) = &list.get_row(i)?.item else {
                        return None;
                    };
                    let source = record.get(field)?.as_str()?;
                    (source.len() <= 4096
                        && (source.starts_with("https://") || source.starts_with("http://")))
                    .then_some(source)
                })
                .collect(),
        )
    }

    pub fn list_rows(&self, id: SlotId) -> Option<crate::ListRows> {
        let list = self.list(id)?;
        let slack = crate::lists::index::END_SLACK;
        Some(crate::ListRows {
            count: list.len(),
            end_slack: if list.options.follow_end { slack } else { 0. },
        })
    }

    /// The reading row's cumulative displacement across keyed edits and measurements.
    pub fn list_shift(&self, id: SlotId) -> Option<f64> {
        self.list(id).map(|list| list.anchor_shift)
    }

    /// Seek a virtualized list window named by `id="list_id"` to the logical row matching `key`.
    /// When multiple sibling or nested windows share `list_id`, resolves `(list_id, key)` together
    /// before moving any window so an unrelated sibling is never scrolled or misrouted.
    pub fn seek_window_by_id(&mut self, list_id: &str, key: &Value) -> Result<bool, ActionError> {
        Ok(self
            .seek_row(list_id, key, "start", None, 0., true)?
            .is_some())
    }

    /// Return the mounted wrapper, materializing a distant list window when needed.
    pub fn reveal_row(
        &mut self,
        list_id: &str,
        key: &Value,
        block: &str,
        outer: Option<&Value>,
    ) -> Result<Option<SlotId>, ActionError> {
        self.seek_row(list_id, key, block, outer, 0., false)
    }

    fn seek_row(
        &mut self,
        list_id: &str,
        key: &Value,
        block: &str,
        outer: Option<&Value>,
        offset: f64,
        force: bool,
    ) -> Result<Option<SlotId>, ActionError> {
        use exact_core::scene_delta::StringProperty;
        use exact_core_regions::key_identity;
        let resolve = || {
            let windows = self.window_reader()?;
            let ident = key_identity(key)?;
            let owner = match outer {
                Some(value) => Some(key_identity(value)?),
                None => None,
            };
            let reader = self.core.reader();
            let resolve_slot = |slot| {
                let name = reader.get(slot)?.properties.string(StringProperty::Id)?;
                if !name.with_str(|name| name == list_id) {
                    return None;
                }
                let (list, _) = windows.get(slot)?;
                if let Some(key) = &owner {
                    let enclosing = exact_core_regions::template::occurrences(&list.site.node)
                        .filter(|s| {
                            s.starts_with("n:") || s.starts_with("s:") || s.starts_with("b:")
                        })
                        .last();
                    if enclosing != Some(key.as_str()) {
                        return None;
                    }
                }
                Some((slot, list.index.borrow().position(&ident)?))
            };
            match windows {
                WindowReader::Single(parent, ..) => resolve_slot(parent),
                WindowReader::Forest(windows) => windows.slots().find_map(resolve_slot),
            }
        };
        let Some((slot, pos)) = resolve() else {
            return Ok(None);
        };
        let canvas = cfg!(exact_android_canvas) && !force;
        let target = |session: &Self| {
            let list = session.list(slot)?;
            let index = list.index.borrow();
            let top = index.prefix(pos)?;
            let port = session.core.scroll_port(slot)?;
            let max_offset = physical_max(&index, &port);
            if !top.is_finite() || !max_offset.is_finite() {
                return None;
            }
            let height = f64::from(port.height);
            let top = top + f64::from(port.padding[0]);
            let end = top + index.height(pos)? - height;
            let target = match block {
                "center" => (top + end) / 2.,
                "end" => end,
                "nearest" if canvas || session.hostless_lists() => {
                    list.observed_offset.clamp(top.min(end), top.max(end))
                }
                "nearest" if top >= list.offset + index.leading() => end,
                _ => top + offset,
            };
            Some(target.clamp(0., max_offset))
        };
        let Some(target_offset) = target(self) else {
            return Ok(None);
        };
        // A directed reveal supersedes passive follow and anchors for its turn.
        if let Some((list, _)) = self.window_mut(slot) {
            list.placement.reveal(!force && block == "nearest");
        }
        let mounted = |session: &Self| {
            session
                .list(slot)?
                .mounted
                .iter()
                .find(|m| m.child == Child::Row(pos))?
                .slot
        };
        // The clip may have moved within a quiet interval. Let the presenter
        // align an existing row using the actual, possibly unreported position.
        if !force && (!canvas || self.unmeasured_window_offset(slot).is_none()) {
            if let Some(row) = mounted(self) {
                return Ok(Some(row));
            }
        }
        if canvas || self.hostless_lists() {
            self.settle_window(slot, target)?;
        } else {
            self.report_window(slot, target_offset)?;
        }
        Ok(mounted(self))
    }

    pub fn hostless_lists(&self) -> bool {
        #[cfg(exact_core_product)]
        return false;
        #[cfg(not(exact_core_product))]
        self.state
            .as_ref()
            .and_then(|s| s.region.as_ref())
            .is_some_and(|r| r.hostless_lists)
    }

    /// A mounted row can replace an estimate and move the target. On Android
    /// the canvas aligns the measured wrapper and reports the actual offset.
    fn settle_window(
        &mut self,
        id: SlotId,
        target: impl Fn(&Self) -> Option<f64>,
    ) -> Result<(), ActionError> {
        for _ in 0..10_000 {
            let Some(at) = target(self) else {
                return Ok(());
            };
            let frame = self.measure_window(id, at, WindowTarget::Prepare(None))?;
            if frame.measured && !self.hostless_lists() {
                return Ok(());
            }
            if frame.measured && target(self) == Some(frame.offset) {
                self.observe_native_offset(id, frame.offset);
                return Ok(());
            }
        }
        Err(ActionError::Trap(Trap::Constraint(
            "list.window-settlement",
        )))
    }

    #[cfg(not(exact_core_product))]
    pub fn place_authored_lists(&mut self) -> Result<bool, ActionError> {
        let reveals = self.drain_command_overloads(|name, n| name == "scrollIntoView" && n == 7);
        let mut moved = !reveals.is_empty();
        for (_, args) in reveals {
            if let [id, key, block, _, _, outer, offset] = args.as_slice() {
                let Some(id) = id.as_str() else { continue };
                let outer = (!matches!(outer, Value::Option(None))).then_some(outer);
                let block = block.as_str().unwrap_or("start");
                let offset = offset.as_number().unwrap_or(0.);
                self.seek_row(id, key, block, outer, offset, true)?;
            }
        }
        for id in self.virtualized_list_slots() {
            let Some(list) = self.list(id) else { continue };
            if list.port.is_none() {
                if self.list_end_pending(id).is_none() {
                    continue;
                }
                self.settle_window(id, |s| s.window_position(id).map(|(_, max)| max))?;
            } else if list.remeasure
                || list.offset + list.index.borrow().leading() != list.observed_offset
                || self.unmeasured_window_offset(id).is_some()
            {
                self.settle_window(id, |s| s.window_position(id).map(|(at, max)| at.min(max)))?;
            } else {
                continue;
            }
            moved = true;
        }
        Ok(moved)
    }

    pub(super) fn window_mut(&mut self, id: SlotId) -> Option<(&mut List, &mut Instances<Value>)> {
        let region = self.state.as_mut()?.region.as_mut()?;
        if let Some(payload) = region.program.downcast_mut::<forest::Payload>() {
            let window = payload.windows.get_mut(id)?;
            return Some((&mut window.list, &mut window.live));
        }
        if region.position.parent != id {
            return None;
        }
        Some((region.rows.as_mut()?.1.downcast_mut()?, &mut region.live))
    }

    #[cfg(all(test, debug_assertions))]
    pub(in crate::state) fn compare_unchanged_window_items(&mut self, id: SlotId) {
        self.window_mut(id)
            .expect("window under test")
            .0
            .compare_unchanged = true;
    }

    pub fn unmeasured_window_offset(&self, id: SlotId) -> Option<f64> {
        self.window_preparation(id).map(|(offset, _)| offset)
    }

    /// A host with asynchronous viewport feedback needs a complete first
    /// band before publication. Never simulate a scroll or a reach handler.
    /// Return the first offset and the authored top, if it owns this preparation.
    pub fn window_preparation(&self, id: SlotId) -> Option<(f64, Option<f64>)> {
        let list = self.list(id)?;
        let port = self.core.scroll_port(id)?;
        let index = list.index.borrow();
        // Android has no separate measurement callback for a changed row.
        let remeasure = cfg!(exact_android_canvas) && crate::PLACES && list.remeasure;
        let height = f64::from(port.height);
        if list.len() == 0
            || port.width <= 0.
            || height <= 0.
            || (!remeasure
                && list.port == Some((height, row_width(&port), self.core.body_font()))
                && index.leading() == f64::from(port.padding[0])
                && index.trailing() == f64::from(port.padding[2]))
        {
            return None;
        }
        if cfg!(exact_host_appkit) && list.port.is_none() && !list.placement.revealed {
            let row = self.reader().get(id)?;
            if let Some(top) = scroll_offset(&row.properties, exact_schema::PropId::ScrollTop) {
                let top = f64::from(top);
                let offset = top.clamp(0., physical_max(&index, &port));
                return Some((offset, Some(top)));
            }
        }
        Some(((list.offset + index.leading()).max(0.), None))
    }

    /// The event names the authored key, never an index identity or an overscan row.
    pub fn first_visible_row(&self, id: SlotId, offset: f64, height: f64) -> Option<(Value, f64)> {
        let list = self.list(id)?;
        let index = list.index.borrow();
        if height <= 0. {
            return None;
        }
        // The index starts at the first row. Keep the signed distance
        // while the viewport still includes part of the top padding.
        let offset = offset - index.leading();
        let row = index.row_at(offset.max(0.)).ok()??;
        let top = index.prefix(row)?;
        if top >= offset + height {
            return None;
        }
        let key = &list.row(row).key;
        let text = match key.as_str() {
            Some(_) => key.clone(),
            None => {
                let mut text = String::new();
                exact_plan::value::push_json_number(key.as_number()?, &mut text);
                Value::str(&text)
            }
        };
        Some((Value::some(text), offset - top))
    }

    pub fn window_position(&self, id: SlotId) -> Option<(f64, f64)> {
        let l = self.list(id)?;
        let index = l.index.borrow();
        let offset = (l.offset + index.leading()).max(0.0);
        Some((offset, physical_max(&index, &self.core.scroll_port(id)?)))
    }

    /// A native inset can move the clip past the last full window of rows.
    /// Retain that reading without extending the measured index.
    pub fn observe_native_offset(&mut self, id: SlotId, offset: f64) {
        if let Some((list, _)) = self.window_mut(id) {
            list.observed_offset = offset;
        }
    }

    pub fn observed_window_position(&self, id: SlotId) -> Option<(f64, f64)> {
        let l = self.list(id)?;
        let maximum = physical_max(&l.index.borrow(), &self.core.scroll_port(id)?);
        Some((l.observed_offset, maximum))
    }

    /// Whether a mounted row of the window was rendered again since its height was last
    /// measured, so that the extent it reports may be stale until a report measures it.
    pub fn window_remeasures(&self, id: SlotId) -> bool {
        self.list(id).is_some_and(|l| l.remeasure)
    }

    /// Scroll offset interval along the main axis over which the currently mounted,
    /// measured window keeps its buffer and crosses no active end-edge threshold.
    pub fn window_quiet_interval(&self, id: SlotId) -> Option<(f64, f64)> {
        let list = self.list(id)?;
        let margin = match list.jump_buffer {
            None => 0.65,
            // Reserve the smaller side of the compact window for a reversal.
            Some(JumpBuffer::Reveal) => 0.25,
            Some(_) => return None,
        };
        if self.handler(id, EventKind::Scroll).is_some() {
            return None;
        }
        let port = self.core.scroll_port(id)?;
        let (height, width) = (f64::from(port.height), row_width(&port));
        if height <= 0.0 {
            return None;
        }
        let (last_h, last_w, last_body) = list.port?;
        if last_w != width || last_body != self.core.body_font() || (last_h - height).abs() > 0.5 {
            return None;
        }
        let mut rows = list.mounted_row_indices();
        let mut first = rows.next()?;
        let mut last = rows.next_back().unwrap_or(first);
        if !rows.eq(first + 1..last) {
            return None;
        }
        let index = list.index.borrow();
        if index.leading() != f64::from(port.padding[0])
            || index.trailing() != f64::from(port.padding[2])
        {
            return None;
        }
        if list.remeasure {
            // A paint change invalidates the height tokens too. Only skip reports
            // if every live wrapper still matches its indexed extent. The next
            // report must measure normally and record the current readers.
            for m in list.mounted.iter() {
                if let Child::Row(i) = m.child {
                    let height = self.core.reader_frame(m.slot?)?[3];
                    if f64::from(height) != index.height(i)? {
                        return None;
                    }
                }
            }
        } else if !index.range_measured(first..(last + 1)) {
            return None;
        }
        // Keep the normal refill threshold. Counting a retained row as
        // extra lead can delay the refill and enlarge the next batch.
        if list.retain_rows && !cfg!(exact_host_appkit) {
            let [above, below] = list.lead_mult.map(|n| n * height);
            let start = list.offset.max(0.);
            let band = index.band((start - above).max(0.), start + height + below);
            first = first.max(band.start);
            last = last.min(band.end.checked_sub(1)?);
        }
        // Keep the opening reserve available for a large first movement.
        // Counting it as quiet space delays the refill during acceleration.
        let mut guard = height * margin;
        if cfg!(exact_host_appkit) {
            if let Some(side) = list.opening_side(&index, height) {
                let extra = list.lead_mult[side] - 1.;
                guard += height * extra.clamp(0., APPKIT_OPENING_RESERVE);
            }
        }
        let mut lo = if first == 0 {
            f64::NEG_INFINITY
        } else {
            index.prefix(first)? + guard
        };
        let mut hi = if last + 1 >= index.len() {
            f64::INFINITY
        } else {
            index.prefix(last + 1)? - height - guard
        };
        if list.options.follow_end {
            let bottom_edge = index.max_offset(height) - 2.0;
            hi = hi.min(bottom_edge);
        }
        if self.handler(id, EventKind::Reachstart).is_some() {
            if !list.start_armed {
                return None;
            }
            let band = list.options.margin.resolve(height)[0] + height * 2.0;
            let first_bottom = index.prefix(1).unwrap_or(0.0);
            lo = lo.max(first_bottom + band + 1.0);
        }
        if self.handler(id, EventKind::Reachend).is_some() {
            if !list.edge_armed {
                return None;
            }
            let band = list.options.margin.resolve(height)[1] + height * 2.0;
            let last_top = index.prefix(index.len().saturating_sub(1)).unwrap_or(0.0);
            hi = hi.min(last_top - height - band - 1.0);
        }
        (lo < hi).then_some((lo + index.leading(), hi + index.leading()))
    }

    pub fn rearm_window_start(&mut self, id: SlotId) {
        if let Some((list, _)) = self.window_mut(id) {
            list.start_armed = true;
        }
    }

    pub fn rearm_window_end(&mut self, id: SlotId) {
        if let Some((list, _)) = self.window_mut(id) {
            list.edge_armed = true;
        }
    }

    pub fn report_window(
        &mut self,
        id: SlotId,
        offset: f64,
    ) -> Result<WindowFeedback, ActionError> {
        self.measure_window(id, offset, WindowTarget::Anchor)
    }

    /// Preparation measures the rows without reporting a position or consuming an edge.
    pub fn measure_window(
        &mut self,
        id: SlotId,
        offset: f64,
        target: WindowTarget,
    ) -> Result<WindowFeedback, ActionError> {
        let report = !matches!(target, WindowTarget::Prepare(_) | WindowTarget::PrepareEnd);
        let fault = |f| ActionError::Core(CoreVerdict::Refused(exact_core::RefusalCause::Fault(f)));
        let (old, live) = WindowReader::new(self.state.as_ref())
            .and_then(|w| w.get(id))
            .ok_or_else(|| fault(CoreFault::StaleSlot))?;
        let handles_start = self.handler(id, EventKind::Reachstart).is_some();
        let handles_end = self.handler(id, EventKind::Reachend).is_some();
        let port = self
            .core
            .scroll_port(id)
            .ok_or_else(|| fault(CoreFault::InvalidPlan))?;
        let (height, width) = (f64::from(port.height), row_width(&port));
        let leading = f64::from(port.padding[0]);
        let trailing = f64::from(port.padding[2]);
        let body = self.core.body_font();
        let geometry = old.index.clone();
        let zeroes = old.zeroes.clone();
        let before = {
            let index = geometry.borrow();
            (index.leading(), index.scroll_extent())
        };
        let armed = IndexTurn::arm(old);
        let mut next = old.clone();
        #[cfg(not(exact_core_product))]
        {
            next.keep_initial_page = self.hostless_lists();
        }
        // Measure movement between row windows. The host can be farther
        // along than the last full window while resting in a trailing inset.
        let step = offset - (old.offset + before.0);
        let is_teleport = old.port.is_some() && step.abs() > height * 3.0;
        let same_landing = old.jump_buffer.is_some() && step == 0.;
        let free_edges = !handles_start && !handles_end && !next.options.follow_end;
        let shift_at_edges = cfg!(exact_host_appkit) && free_edges;
        // A run of nearest reveals can cross the fling threshold while
        // advancing one row at a time inside the quiet interval.
        let reveal = core::mem::take(&mut next.placement.nearest) && step.abs() < height
            || same_landing && matches!(old.jump_buffer, Some(JumpBuffer::Reveal));
        next.jump_buffer = if reveal
            && shift_at_edges
            && old.port == Some((height, width, body))
            && self.handler(id, EventKind::Scroll).is_none()
        {
            Some(JumpBuffer::Reveal)
        } else if !is_teleport && !same_landing {
            None
        } else if shift_at_edges {
            Some(JumpBuffer::ShiftAtEdges { retain: true })
        } else {
            Some(JumpBuffer::Fixed)
        };
        // A coalesced report can just cross the jump threshold. Grow the
        // forward buffer continuously from one viewport to one and a half
        // before switching to the fast-fling lead.
        let threshold = height * JUMP_THRESHOLD;
        next.lead_mult = if old.port.is_none() || is_teleport || height <= 0.0 {
            [1.0, 1.0]
        } else if step.abs() >= threshold {
            let ramp = (step.abs() / threshold).min(1.5);
            let lead = (step.abs() / height * 1.35).clamp(ramp, 3.2);
            if step > 0.0 {
                [1.0, lead]
            } else {
                [lead, 1.0]
            }
        } else if step.abs() < 1.0 {
            match old.port {
                // A stationary pane can hide a quarter of the list. Keep the settled
                // band [offset - H, offset + 2H] up to four live viewport heights.
                // Anchors and the quiet interval always use the actual port.
                Some((h, w, font))
                    if step == 0.
                        && next.jump_buffer.is_none()
                        && free_edges
                        && height > 0.
                        && h != height
                        && w == width
                        && font == body =>
                {
                    let [above, below] = old.lead_mult;
                    // A fling only extended one edge. Keep the symmetric part.
                    let retained = h * above.min((1. + below) / 2.);
                    if retained > height && 3. * retained <= 4. * height {
                        let lead = retained / height;
                        [lead, 2. * lead - 1.]
                    } else {
                        [1., 1.]
                    }
                }
                // Preserve directional lead on subsequent measurement passes.
                _ => old.lead_mult,
            }
        } else {
            [1.0, 1.0]
        };
        let state = self.state.as_ref().unwrap();
        let region = state.region.as_ref().unwrap();
        let mut measure = || -> Result<(), IndexError> {
            let mut index = geometry.borrow_mut();
            if old.port.is_none() {
                index.set_padding(leading, trailing);
            }
            let previous_leading = index.leading();
            if old.port != Some((height, width, body))
                || previous_leading != leading
                || index.trailing() != trailing
                || !shift_at_edges
                || is_teleport
            {
                next.opening_reserve = None;
            }
            let anchor = index.capture_anchor(
                offset - previous_leading,
                old.port.map_or(height, |s| s.0),
                old.options.follow_end,
            )?;
            index.set_padding(leading, trailing);
            // Two invalidations. At another width the mounted rows were laid out for the
            // old one, and their heights are discarded with the rest. At another body
            // they are laid out at the new body already: every height the list holds
            // becomes an estimate, and the mounted rows are measured before they leave.
            let new_width = old.port.is_none_or(|s| s.1 != width);
            let new_body = old.port.is_some_and(|s| s.2 != body);
            if new_width || new_body {
                next.invalidate(&mut index)?
            }
            for m in old.mounted.iter().filter(|_| !new_width) {
                if let Child::Row(i) = m.child {
                    let slot = m.slot.expect("placed wrapper");
                    let size = self.core.reader_frame(slot).expect("live wrapper")[3];
                    let size = f64::from(size);
                    let token = index.measurement_token_at(i).expect("mounted position");
                    index.set_measured_height_at(i, token, size)?;
                    next.measured_reads.record(i, m.facts.reads());
                    let key = &old.row(i).identity;
                    let mut zeroes = zeroes.borrow_mut();
                    if size == 0. && !zeroes.contains(key) {
                        zeroes.insert(key);
                    } else if size > 0. && zeroes.contains(key) {
                        zeroes.remove(key);
                    }
                }
            }
            if !anchor.follows_end && offset <= previous_leading {
                next.offset = (offset.max(0.0) - leading).min(index.max_offset(height));
            } else {
                let restored = index.restore_anchor(&anchor, height, Some)?;
                if matches!(target, WindowTarget::NativeEnd { .. }) {
                    // Use the restored row to select the next window. Sending its
                    // displacement to AppKit would override the end on release.
                    next.offset = restored.0;
                } else {
                    next.apply_anchor(restored);
                }
            }
            if report {
                next.observed_offset = (next.offset + leading).max(0.);
            }
            next.port = Some((height, width, body));
            next.retain_rows = old.port == next.port
                && if region.uikit {
                    free_edges
                        && report
                        && (next.jump_buffer.is_some()
                            || next.offset < height
                            || next.offset + 2. * height > index.total_height())
                } else {
                    step.abs() < 1. && old.retain_rows && next.jump_buffer.is_none()
                };
            if shift_at_edges && height > 0. {
                // A first clip movement can exceed a viewport before the worker
                // replies. Borrow an eighth of the clipped buffer at an opening
                // edge only when it can hold at least one estimated row.
                if old.port.is_none() && next.options.estimate <= height * APPKIT_OPENING_RESERVE {
                    if let Some(side) = next.opening_side(&index, height) {
                        next.lead_mult[side] += APPKIT_OPENING_RESERVE;
                        if self.handler(id, EventKind::Scroll).is_some() {
                            next.opening_reserve = Some(side as u8);
                        }
                    }
                } else if old.port == next.port && step.abs() >= 1. && next.jump_buffer.is_none() {
                    let reports = self.handler(id, EventKind::Scroll).is_some();
                    if old.jump_buffer.is_none() {
                        next.appkit_scroll_lead(&index, old, step, reports);
                    }
                    // When even the full forward lead cannot cover two steps,
                    // reserve one in each direction if both fit. Include one
                    // row of rounding before giving up the second step.
                    let distance = step.abs() / height;
                    if reports
                        && next.options.estimate <= height * APPKIT_OPENING_RESERVE
                        && 2. * distance > 3.2 + next.options.estimate / height
                        && 2. * distance <= 4.2
                    {
                        let ahead = usize::from(step > 0.);
                        let back = 1 - ahead;
                        let lead = &mut next.lead_mult;
                        lead[back] = lead[back].max(distance).min(4.2 - distance);
                        lead[ahead] = lead[ahead].max(distance).min(4.2 - lead[back]);
                    }
                }
            }
            if next.opening_extension(&index, height).is_none() {
                next.opening_reserve = None;
            }
            next.remeasure = false;
            Ok(())
        };
        if measure().is_err() {
            return Err(fault(CoreFault::InvalidPlan));
        }
        let publish_row = crate::field::repeated::<SELECT>(
            &self.plan,
            state.columns::<SELECT>(),
            self.styles.as_deref(),
            region.descriptions,
        );
        let program = rows::Program::new(
            state,
            region
                .kept_links
                .ok_or_else(|| fault(CoreFault::InvalidPlan))?,
            region.program::<SELECT>(),
            region.positions,
            &publish_row,
        );
        let changes = BTreeMap::new();
        let mut image = Image::<DATA>::new(state, &changes);
        let baked = self.styles.as_ref().and_then(|s| s.values());
        let windows = region.windows();
        let handles_start = report && handles_start;
        let handles_end = report && handles_end;
        let mut diagnostic = None;
        let mut times = None;
        let result = self.core.turn(|turn| {
            turn.with_baked_styles(baked, |turn| {
                let staged = || {
                    let mut outer = None;
                    let writes = LocalWrites::new();
                    let changed = BTreeSet::new();
                    // A scroll cannot reorder keys. Even after a move, the same
                    // rows and spacers can stay if subscriptions still match.
                    let (window, overscan) = next.window_children()?;
                    let confirmed = old.port == next.port
                        && !next.measured_reads.reset
                        && next.measured_reads.toggled.is_empty()
                        && window
                            .iter()
                            .copied()
                            .eq(old.mounted.iter().map(|m| m.child));
                    let mut change = if confirmed {
                        FeedbackChange::Window(Patch {
                            index_turn: Some(armed),
                            #[cfg(test)]
                            rendered: 0,
                            list: next,
                            live: live.clone(),
                        })
                    } else if let Some(windows) = windows {
                        let kept = region.rows.as_ref().map(|(_, kept)| kept.as_ref());
                        let mut sites = windows.sites(program, &changed, &writes, kept);
                        sites.scroll(id, next, window, armed, &self.plan, &mut image)?;
                        let (change, _) = region.finish_windows::<DATA, SELECT>(
                            &self.plan,
                            program,
                            &mut image,
                            &writes,
                            turn,
                            RefCell::new(sites),
                            &mut outer,
                            false,
                        )?;
                        FeedbackChange::Windows(change, outer)
                    } else {
                        let realized = within(&next.site.frames, &mut image, |scope| {
                            next.realize(
                                window, old, &program, &self.plan, scope, &changed, live, &writes,
                                false, MAX_STRING,
                            )
                        })?;
                        let mut patch = next.place(old, &program, turn, id, live, realized)?;
                        patch.index_turn = Some(armed);
                        FeedbackChange::Window(patch)
                    };
                    let list = match &mut change {
                        FeedbackChange::Window(patch) => &mut patch.list,
                        FeedbackChange::Windows(changes, _) => changes.edited_list(id),
                    };
                    let feedback =
                        list.feedback(height, before, overscan, handles_start, handles_end)?;
                    let mut journal = core::mem::take(&mut image.journal);
                    if let Some(columns) = state.columns::<SELECT>() {
                        (columns.store.lines)(turn, &mut journal);
                    }
                    // A scroll mounts rows outside ordinary settlement. Commit their labels
                    // and next deadlines only if the same turn accepts the window.
                    if let Some(live) = state.live_times.as_deref().filter(|_| !confirmed) {
                        let mut names = self.mounted.names.clone();
                        let (next, _) =
                            live.stage(turn, &mut names, state.now_ms, &live.context)?;
                        times = Some((Box::new(next), names));
                    }
                    let journal = once(journal);
                    self.journal
                        .try_reserve(journal.len())
                        .map_err(|_| CoreFault::AllocationRefused)?;
                    Ok((change, feedback, journal))
                };
                staged().map_err(|failure| feedback_fault(failure, &mut diagnostic))
            })
        });
        let (change, feedback, journal) = result.map_err(|verdict| {
            diagnostic.map_or(ActionError::Core(verdict), |trap| {
                super::super::settlement::region_refusal(&self.plan, trap)
            })
        })?;
        match change {
            FeedbackChange::Windows(changes, outer) => {
                let region = self.state.as_mut().unwrap().region.as_mut().unwrap();
                if let Some(outer) = outer {
                    region.install_region(outer);
                }
                let payload = region
                    .program
                    .downcast_mut::<forest::Payload>()
                    .expect("window registry");
                changes.install(&mut payload.windows);
            }
            FeedbackChange::Window(patch) => {
                let (list, live) = self.window_mut(id).expect("committed window");
                patch.install(list, live);
            }
        }
        if let Some((next, names)) = times {
            self.state.as_mut().unwrap().live_times = Some(next);
            self.mounted.names = names;
        }
        self.journal.extend(journal);
        Ok(feedback)
    }
}

enum FeedbackChange {
    Windows(forest::Changes, Option<super::super::RegionChange>),
    Window(Patch),
}

fn feedback_fault(failure: rows::Failure, diagnostic: &mut Option<Trap>) -> CoreFault {
    match failure {
        rows::Failure::Fault(f) => f,
        rows::Failure::Trap(e) => {
            let fault = if e.constraint().is_some() {
                CoreFault::IntegerOverflow
            } else {
                CoreFault::InvalidPlan
            };
            *diagnostic = Some(e);
            fault
        }
    }
}

impl List {
    pub(super) fn row_window(&self, index: &SizeIndex, height: f64) -> Result<Window, IndexError> {
        let window = |lead| index.window_led(self.offset, height, lead, [None, None]);
        // A keyed replacement can move the anchor before the next clip report.
        let head = self.offset.max(0.);
        let tail = (index.total_height() - self.offset - height).max(0.);
        let shifted = |[above, below]: [f64; 2]| {
            let shift = (above - head).max(0.) - (below - tail).max(0.);
            [above - shift, below + shift]
        };
        let compact = [height * 0.25, height * 0.35];
        let lead = if self.jump_buffer.is_some() {
            compact
        } else {
            self.lead_mult.map(|multiple| height * multiple)
        };
        if self.retain_rows {
            let held = if cfg!(exact_host_appkit) {
                // AppKit trades only the clipped bottom padding.
                let clipped =
                    (self.offset + height + lead[1] - index.total_height()).min(index.trailing());
                [lead[0] + clipped, lead[1]]
            } else {
                // A tall row can keep several viewports of small steps quiet.
                // Keep the mounted overlap with the next ordinary refill.
                let mut rows = self.mounted_row_indices();
                let Some(first) = rows.next() else {
                    return window(lead);
                };
                let last = rows.next_back().unwrap_or(first);
                let above = self.offset - index.prefix(first).unwrap();
                let below = index.prefix(last + 1).unwrap() - self.offset - height;
                if above < 0. || below < 0. {
                    return window(lead);
                }
                let [up, down] = shifted([height; 2]);
                [above.min(up).max(lead[0]), below.min(down).max(lead[1])]
            };
            if held[0] > lead[0] || held[1] > lead[1] {
                // Check whole positive rows so rounding or a measured gap
                // cannot turn retention into an extra mount.
                let candidate = window(held)?;
                let mounted = self
                    .mounted_row_indices()
                    .filter(|i| cfg!(exact_host_appkit) || candidate.overscan.contains(i));
                if candidate.segments.iter().cloned().flatten().eq(mounted) {
                    return Ok(candidate);
                }
            }
        }
        let Some(jump) = self.jump_buffer else {
            if let Some((side, reach)) = self.opening_extension(index, height) {
                let count = |w: &Window| w.segments.iter().map(|r| r.len()).sum::<usize>();
                let limit = count(&window(lead)?) + APPKIT_OPENING_ROWS;
                let mut extended = lead;
                extended[side] = reach;
                let wider = window(extended)?;
                let rows = count(&wider);
                if rows > limit {
                    let skip = if side == 0 { rows - limit } else { 0 };
                    return Ok(Self::trim_window(wider, skip, limit));
                }
                return Ok(wider);
            }
            return window(lead);
        };
        if matches!(jump, JumpBuffer::Fixed) {
            return window(compact);
        }
        // Try a jump threshold on each side when both extensions can fit a row.
        let side = height * JUMP_THRESHOLD;
        if side - compact[1] >= self.options.estimate {
            // A reveal can reuse the opening slots even in the middle of the list.
            let reach = if matches!(jump, JumpBuffer::Reveal) || head == 0. || tail == 0. {
                height * (1. + APPKIT_OPENING_RESERVE) / 2.
            } else {
                side
            };
            let wider = window(shifted([reach; 2]))?;
            let slots = self.mounted_row_indices().count();
            let needed = wider.segments.iter().map(|r| r.len()).sum::<usize>();
            if matches!(jump, JumpBuffer::ShiftAtEdges { retain: true })
                && (head == 0. || tail == 0.)
                && needed > 0
                && needed < slots
            {
                // A jump can overlap rows already mounted on the return side.
                // Keep the adjacent ones within the ordinary three viewports.
                let full = window(shifted([height; 2]))?;
                let rows = full.segments.iter().cloned().flatten();
                let old = self.mounted_row_indices();
                let spare = slots - needed;
                let extra = if head == 0. {
                    let edge = wider.overscan.end;
                    rows.skip(needed)
                        .zip(old.skip_while(|&i| i < edge))
                        .take(spare)
                        .take_while(|(a, b)| a == b)
                        .count()
                } else {
                    let edge = wider.overscan.start;
                    rows.rev()
                        .skip(needed)
                        .zip(old.rev().skip_while(|&i| i >= edge))
                        .take(spare)
                        .take_while(|(a, b)| a == b)
                        .count()
                };
                if extra > 0 {
                    let take = needed + extra;
                    let skip = if head == 0. {
                        0
                    } else {
                        full.segments.iter().map(|r| r.len()).sum::<usize>() - take
                    };
                    return Ok(Self::trim_window(full, skip, take));
                }
            }
            if needed <= slots {
                return Ok(wider);
            }
            // Crossing a partial row can put a jump one slot over budget.
            // Trim the outer rows evenly without cutting into the compact band.
            let base = window(shifted(compact))?;
            let required = base.segments.iter().map(|r| r.len()).sum::<usize>();
            if required == 0
                || required >= slots
                || base.overscan.start < wider.overscan.start
                || base.overscan.end > wider.overscan.end
            {
                return Ok(base);
            }
            // Count only positive rows. A measured gap spends no slots.
            let above = wider
                .segments
                .iter()
                .map(|r| r.end.min(base.overscan.start).saturating_sub(r.start))
                .sum::<usize>();
            let spare = slots - required;
            let skip = ((needed - slots) / 2).clamp(above.saturating_sub(spare), above);
            return Ok(Self::trim_window(wider, skip, slots));
        }
        window(shifted(compact))
    }

    fn trim_window(mut wider: Window, mut skip: usize, mut take: usize) -> Window {
        wider.segments.retain_mut(|r| {
            let cut = skip.min(r.len());
            skip -= cut;
            r.start += cut;
            r.end = r.start + take.min(r.len());
            take -= r.len();
            r.start < r.end
        });
        wider.overscan = wider.segments[0].start..wider.segments.last().unwrap().end;
        wider
    }

    fn mounted_row_indices(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        self.mounted.iter().filter_map(|m| match m.child {
            Child::Row(i) => Some(i),
            Child::Space(..) => None,
        })
    }

    // A wider opening is not evidence of a fling. Only extend the normal
    // window by the unspent distance from the original edge.
    fn opening_extension(&self, index: &SizeIndex, height: f64) -> Option<(usize, f64)> {
        let side = usize::from(self.opening_reserve?);
        let travelled = if side == 1 {
            self.offset
        } else {
            index.total_height() - height - self.offset
        };
        let reach = (2. * height).min(APPKIT_OPENING_TRAVEL) - travelled.max(0.);
        (reach > height * self.lead_mult[side]).then_some((side, reach))
    }

    // Row coordinates can run into either padding band at a resting clip edge.
    fn opening_side(&self, index: &SizeIndex, height: f64) -> Option<usize> {
        if self.offset <= 0. {
            return Some(1);
        }
        (self.offset + height >= index.total_height()).then_some(0)
    }

    fn appkit_scroll_lead(&mut self, index: &SizeIndex, old: &List, step: f64, reports: bool) {
        let (h, _, _) = self.port.expect("measured scroll port");
        let total = index.total_height();
        if self.offset >= total || self.offset + h <= 0. {
            return;
        }
        // Match window_led's row bounds even when the clip enters the padding.
        // Room and loaded distances are in points, leads in viewports.
        let start = self.offset.max(0.);
        let end = (start + h).min(total);
        let room = [start, total - end];
        let mut rows = old.mounted_row_indices();
        let Some(first) = rows.next() else { return };
        let last = rows.next_back().unwrap_or(first);
        let loaded = |side: usize| match side {
            0 => start - index.prefix(first).unwrap(),
            _ => index.prefix(last + 1).unwrap() - end,
        };
        let ahead = usize::from(step > 0.);
        let back = 1 - ahead;
        let lead = &mut self.lead_mult;
        let previous = old.lead_mult[ahead];
        let distance = step.abs() / h;
        let remaining = room[ahead] / h;
        let dense = self.options.estimate <= h * APPKIT_OPENING_RESERVE;
        let burst = (3. * distance).min(3.2);
        // Two accelerating movements can travel farther than twice the
        // reported step. Allow three steps within the ordinary fast lead.
        if dense {
            lead[ahead] = lead[ahead].max(burst.min(1.5));
        }
        let fast = step.abs() > h;
        let shortfall = 2. * step.abs() - h * lead[ahead];
        let grow = fast || (dense && shortfall >= self.options.estimate);
        if (grow && old.lead_mult.iter().any(|&v| v >= 1.5)) || (dense && previous > 1.5) {
            // Spread growth across two refills away from the edges. Leave
            // the last viewport to the normal refill to record the approach.
            let mut target = if grow { burst } else { previous.min(burst) };
            let two = 2. * distance;
            if dense
                && old.lead_mult[back] <= 1.
                && previous < two.max((1.5 + target) / 2.)
                && remaining >= 1. + target
            {
                target = target.min(two.max((previous + target) / 2.));
            }
            lead[ahead] = lead[ahead].max(target.min(remaining - 1.));
            if fast && !(dense && reports) {
                let clipped = (target - lead[ahead].min(remaining)).max(0.);
                lead[back] = (loaded(back) / h).clamp(1., 1. + clipped);
                return;
            }
        }
        if dense && reports {
            // A scroll handler sees even small movements. Carry the far row
            // through a turn and grow gradually. Three movements can follow
            // a report at three quarters of final speed before a reply.
            let target = (4. * distance).clamp(2., 3.2);
            // Two more steps can arrive before the first refill catches up.
            let reserve = (previous + distance.min(0.25))
                .max(2. * distance.min(1.))
                .min(target);
            lead[ahead] = lead[ahead].max(previous - distance).max(reserve);
            let behind = loaded(back) / h;
            // A report already in flight can land after a reversal. Keep
            // two steps of mounted rows for the return within the same budget.
            if !fast {
                lead[ahead] = lead[ahead].min(4.2 - behind.min(2. * distance));
            }
            // Spend clipped space on mounted rows. An edit can move the
            // anchor before another report, so also bound the saved pair.
            let limit = 4.2 - lead[ahead].min(remaining);
            lead[back] = behind.max(1.).min(limit);
            // A partial front row already extends the buffer. Count its
            // overhang when a refill is needed, so the rear row can leave
            // in the same update. Keep at least two viewports for a turn.
            if lead[ahead] == 2.
                && remaining >= 2.
                && behind > 2.
                && distance <= 0.5
                && loaded(ahead) < 2. * h
            {
                let edge = if ahead == 0 {
                    start - 2. * h
                } else {
                    end + 2. * h
                };
                if let Ok(Some(row)) = index.row_at(edge) {
                    let left = index.prefix(row).unwrap();
                    let extra = if ahead == 0 {
                        edge - left
                    } else if left < edge {
                        index.prefix(row + 1).unwrap() - edge
                    } else {
                        0.
                    };
                    lead[back] = lead[back].min(limit - (extra / h).min(0.125));
                }
            }
            lead[ahead] = lead[ahead].min(4.2 - lead[back]);
            self.retain_rows =
                index.trailing() > 0. && lead[1] <= 1. && start + h * (1. + lead[1]) > total;
            return;
        }
        // Spend the clipped part of the buffer on rows already mounted
        // across the clip. A slowing approach can still reach the edge.
        let edge = |i: usize| lead[i] * h > room[i];
        if edge(0) || edge(1) {
            let side = usize::from(edge(1));
            let other = 1 - side;
            if lead[other] * h < room[other] {
                let travel = if dense && previous >= 1.5 && side == ahead {
                    3. * step.abs()
                } else {
                    0.
                };
                let clipped = (travel.max(lead[side] * h) - room[side]).min(h);
                let extra = loaded(other) - lead[other] * h;
                lead[other] += extra.clamp(0., clipped) / h;
            }
            return;
        }
        // AppKit can turn around inside the quiet interval. A small report
        // away from a mounted edge can hide an entire clip movement.
        let incoming = old.lead_mult[back].min(1.5);
        let at_edge = [first == 0, last + 1 == index.len()];
        if incoming <= lead[ahead] || !at_edge[back] || first == last {
            return;
        }
        let span = index.prefix(last + 1).unwrap() - index.prefix(first).unwrap();
        lead[ahead] = lead[ahead].max(incoming.min(span / h - 2.));
        if room[back] - step.abs() > h {
            if dense {
                let far = (span - room[back] - h) / h;
                lead[ahead] = lead[ahead].max(far.min(3.2));
            }
        } else if room[back] <= h * incoming && room[back] + h * (1. + incoming) <= span {
            // A second turn still fits inside the measured span.
            lead[back] = incoming;
        }
    }

    fn feedback(
        &mut self,
        height: f64,
        before: (f64, f64),
        overscan: Range<usize>,
        handles_start: bool,
        handles_end: bool,
    ) -> Result<WindowFeedback, CoreFault> {
        let index = self.index.borrow();
        let measured = overscan.is_empty() || index.range_measured(overscan);
        // Preparation can rearm a consumed edge even when it cannot fire one.
        let (within_start, within_end) =
            if handles_start || handles_end || !self.start_armed || !self.edge_armed {
                let range = index
                    .window_led(
                        self.offset,
                        height,
                        self.options.margin.resolve(height),
                        [None, None],
                    )
                    .map_err(|_| CoreFault::InvalidPlan)?;
                let includes = |i| range.segments.iter().any(|r| r.contains(&i));
                (
                    includes(0),
                    index.len().checked_sub(1).is_some_and(includes),
                )
            } else {
                (false, false)
            };
        if measured && !within_start {
            self.start_armed = true;
        }
        if measured && !within_end {
            self.edge_armed = true;
        }
        let start_edge = handles_start && self.start_armed && within_start;
        let end_edge = !start_edge && handles_end && self.edge_armed && within_end;
        if start_edge {
            self.start_armed = false;
        }
        if end_edge {
            self.edge_armed = false;
        }
        // Trading top padding for bottom padding can keep the total
        // height unchanged while moving every row.
        let extent = (index.leading(), index.scroll_extent());
        Ok(WindowFeedback {
            offset: (self.offset + index.leading()).max(0.0),
            maximum: index.max_offset(height) + index.leading(),
            measured: measured && extent == before,
            reached_start: start_edge,
            reached: end_edge,
        })
    }
}
