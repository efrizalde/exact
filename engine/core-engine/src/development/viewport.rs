//! The presentation work owed by an authored test without a native view.
use super::*;
use exact_core::SlotId;
use exact_core_plan::native_tables::scroll_edges;
use exact_plan::Value;

#[derive(Clone, Default)]
pub(super) struct Sizes {
    epoch: Option<u64>,
    reported: BTreeMap<SlotId, (u32, [f64; 2])>,
}

fn aligned(
    current: f64,
    span: f32,
    [low, high]: [f64; 2],
    [before, after]: [f64; 2],
    align: u8,
) -> f64 {
    let span = f64::from(span);
    // As on the native hosts, reduce both clearances proportionally if they cannot fit.
    let spare = (span - (high - low)).max(0.);
    let scale = if before + after > spare {
        spare / (before + after)
    } else {
        1.
    };
    let start = low - before * scale;
    let end = high + after * scale - span;
    match align {
        0 => start,
        1 => (start + end) / 2.,
        2 => end,
        _ => current.clamp(start.min(end), start.max(end)),
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    /// A resize can mount another listener or request a reveal. Finish the feedback
    /// before recording the turn so its writes and outgoing work replay together.
    pub(crate) fn present_authored(
        &mut self,
        verdict: Verdict,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        if verdict != Verdict::Accepted
            || self.session.is_none()
            || !self.inspect.dev.as_ref().is_some_and(|d| d.authored)
        {
            return verdict;
        }
        let mut image_rounds = 0;
        // Allow even a chain that mounts one listener at each level. A cyclic
        // size binding must fail the test instead of hanging the test worker.
        for _ in 0..=exact_core::layout_seam::MAX_LAYOUT_DEPTH {
            let verdict = self.settle_offline_images(writes, &mut image_rounds);
            if verdict != Verdict::Accepted {
                return verdict;
            }
            self.apply_authored_offsets();
            if let Some(mut sizes) = self.inspect.dev.as_mut().unwrap().sizes.take() {
                let resized = self.resize_listeners(&mut sizes, writes);
                self.inspect.dev.as_mut().unwrap().sizes = Some(sizes);
                match resized {
                    Ok(true) => continue,
                    Err(reason) => return reason,
                    Ok(false) => {}
                }
            }
            match self.settle_focus(writes) {
                Ok(true) => continue,
                Err(reason) => return reason,
                Ok(false) => {}
            }
            let session = self.session.as_mut().expect("open test");
            let commands =
                session.drain_command_overloads(|name, n| name == "scrollIntoView" && n == 4);
            if commands.is_empty() {
                return Verdict::Accepted;
            }
            for (_, args) in commands {
                if let Err(reason) = self.reveal_element(&args, writes) {
                    return reason;
                }
            }
        }
        self.log.refused.push((
            self.recorded(),
            refusal::Reason::Named("resize, focus and scroll handlers did not settle"),
        ));
        Verdict::AppRefused
    }

    fn resize_listeners(
        &mut self,
        sizes: &mut Sizes,
        writes: &mut Vec<Write>,
    ) -> Result<bool, Verdict> {
        let session = self.session.as_ref().unwrap();
        if sizes.epoch == Some(session.core().scene_base().head) {
            return Ok(false);
        }
        let reader = session.reader();
        let core = session.core();
        let shown = crate::wake::Shown::new(session.open_modals().unwrap_or(&[]));
        let mut next = BTreeMap::new();
        let mut changes = Vec::new();
        for (row, _) in reader.preorder(&self.view.sites.roots).flatten() {
            let id = row.id;
            let Some(handler) = session.handler_row(id, EventKind::Resize) else {
                continue;
            };
            if !self
                .judge_wake(&reader, &shown, id)
                .is_some_and(|r| r.eligible)
            {
                continue;
            }
            let [_, _, width, height] = row.frame().map(f64::from);
            let [t, r, b, l] = core
                .layout_driver()
                .map(|d| d.scroll_padding(id).0)
                .unwrap_or_default()
                .map(|v| f64::from(v) / 64.);
            let [bt, br, bb, bl] = reader
                .extended(id)
                .unwrap_or_default()
                .border
                .widths
                .map(|bits| f64::from(f32::from_bits(bits)));
            let w = (width - l - r - bl - br).max(0.);
            let h = (height - t - b - bt - bb).max(0.);
            let mount = session
                .style_reader()
                .list_generation(id)
                .unwrap_or(row.mount_generation);
            let size = (mount, [w, h]);
            next.insert(id, size);
            if sizes.reported.get(&id) == Some(&size) {
                continue;
            }
            let mut args = vec![Value::Number(w), Value::Number(h)];
            let params = self.plan.action(handler.action).params.len;
            if params.checked_sub(handler.args.len) == Some(3) {
                args.push(Value::record(
                    [l, t, w, h, t, l + w, t + h, l].map(Value::Number).into(),
                ));
            }
            changes.push((id, row.number, mount, args));
        }
        sizes.epoch = Some(reader.epoch());
        sizes.reported = next;
        let changed = !changes.is_empty();
        for (id, node, mount, args) in changes {
            // An earlier listener can remove or replace a later one.
            let session = self.session.as_ref().unwrap();
            if session.shown_target(&self.view.numbers, node, mount) != Some(id) {
                continue;
            }
            let verdict = self.deliver_action_args(id, EventKind::Resize, &args, writes);
            if verdict != Verdict::Accepted {
                return Err(verdict);
            }
        }
        Ok(changed)
    }

    fn reveal_element(&mut self, args: &[Value], writes: &mut Vec<Write>) -> Result<(), Verdict> {
        let [name, block, inline, _] = args else {
            return Err(Verdict::AppRefused);
        };
        let name = name.as_str().ok_or(Verdict::AppRefused)?;
        let [block, inline] = crate::host_commands::alignment(block, inline);
        let session = self.session.as_ref().unwrap();
        let reader = session.reader();
        let shown = crate::wake::Shown::new(session.open_modals().unwrap_or(&[]));
        let target = reader
            .preorder(&self.view.sites.roots)
            .flatten()
            .find(|(row, _)| {
                row.properties
                    .string(StringProperty::Id)
                    .is_some_and(|id| id == name)
                    && self.shown_mount(&reader, &shown, row.id).is_some()
            });
        let Some((row, _)) = target else {
            return Ok(());
        };
        let [mut x, mut y, w, h] = row.frame().map(f64::from);
        let [mt, mr, mb, ml] =
            scroll_edges(session.core(), row.id, true).map(|v| f64::from(v) / 64.);
        let mut parent = row.layout.and_then(|l| l.parent);
        while let Some(id) = parent {
            let session = self.session.as_ref().unwrap();
            let core = session.core();
            let Some(layout) = core.layout_output(id) else {
                break;
            };
            parent = layout.parent;
            if matches!(self.view.sites.site(core, id), Some((Kind::Scroll, _))) {
                let port = layout.scroll_port(core.layout_extended(id));
                let [pt, pr, pb, pl] = scroll_edges(core, id, false).map(|v| f64::from(v) / 64.);
                let horizontal = core
                    .computed_style(id)
                    .is_some_and(|s| s.horizontal_scroll());
                let [left, top] = Self::travel(session, &self.view.numbers, id);
                let offset = if horizontal {
                    let low = x - f64::from(port.left);
                    aligned(left, port.width, [low - ml, low + w + mr], [pl, pr], inline)
                } else {
                    let low = y - f64::from(port.top);
                    aligned(top, port.height, [low - mt, low + h + mb], [pt, pb], block)
                };
                let Some(node) = reader.number(id) else {
                    break;
                };
                let Some(pos) = self.scroll_event(node, ScrollMotion::Offset(offset), writes)?
                else {
                    break;
                };
                // The frame is local to the document. Only the actual clamped movement
                // of this clip changes the rectangle its parent must reveal.
                if horizontal {
                    x -= pos.offset;
                } else {
                    y -= pos.offset;
                }
            }
            x += f64::from(layout.rect.x) / 64.;
            y += f64::from(layout.rect.y) / 64.;
        }
        Ok(())
    }
}
