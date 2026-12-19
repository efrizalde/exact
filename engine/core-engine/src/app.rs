//! Instance-owned multi-window `ExactApp` handle, lock-free collect-unlock-wake
//! auth-fence broadcast, and fenced `NavSnapshot` restoration (`LLP 1212.000` D1, D4).
//!
//! Zero process-wide mutable state (`P12`, `LLP 1172.017` E11): each host/app owns its
//! own `Arc<ExactApp>` instance; two `ExactApp` handles in the same process share nothing.

use exact_plan::Plan;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// Wire schema version for serialized per-window navigation snapshots (`LLP 1212.000` D4).
pub const NAV_SNAPSHOT_SCHEMA: u32 = 1;

/// Cancellation-safe host wake handle held per registered window session.
/// Dropping or unregistering a window flips `closed = true` so any in-flight
/// wake cloned during collect-unlock-wake becomes a safe no-op (zero UAF).
pub struct WindowWaker {
    closed: AtomicBool,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl WindowWaker {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            closed: AtomicBool::new(false),
            wake: Box::new(wake),
        })
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    pub fn wake(&self) {
        if !self.closed.load(Ordering::Acquire) {
            (self.wake)();
        }
    }
}

#[derive(Clone, Debug)]
struct AuthFence {
    epoch: u64,
    url: String,
}

struct WindowRegistration {
    target_id: Option<String>,
    waker: Arc<WindowWaker>,
}

/// Instance-owned application handle shared across windows of one Exact app (`LLP 1172.017` E11,
/// `LLP 1212.000` D1). `Send + Sync`, zero globals, never nests `fence` and `windows` locks.
pub struct ExactApp {
    plan: Arc<Plan>,
    auth_epoch: AtomicU64,
    /// Shared app-level color-scheme preference (`0 = system`, `1 = light`, `2 = dark`) owned once
    /// across all windows of this `ExactApp` (`LLP 1258.001` D3, `P12`).
    app_scheme: AtomicU8,
    fence: Mutex<AuthFence>,
    windows: Mutex<BTreeMap<u64, WindowRegistration>>,
}

impl ExactApp {
    /// Create a fresh app handle owning `plan` at `auth_epoch == 0`.
    pub fn new(plan: impl Into<Arc<Plan>>) -> Arc<Self> {
        Arc::new(Self {
            plan: plan.into(),
            auth_epoch: AtomicU64::new(0),
            app_scheme: AtomicU8::new(0),
            fence: Mutex::new(AuthFence {
                epoch: 0,
                url: "/".into(),
            }),
            windows: Mutex::new(BTreeMap::new()),
        })
    }

    /// Read the shared app-level scheme preference (`0 = system`, `1 = light`, `2 = dark`).
    pub fn app_scheme(&self) -> u8 {
        self.app_scheme.load(Ordering::Acquire)
    }

    /// Update the shared app-level scheme preference (`0 = system`, `1 = light`, `2 = dark`)
    /// and wake all sibling windows using collect-unlock-wake (`LLP 1258.001` D3, `P12`).
    pub fn set_app_scheme(&self, origin_session: u64, scheme: u8) {
        self.app_scheme.store(scheme, Ordering::Release);
        let siblings: Vec<Arc<WindowWaker>> = {
            let windows = self.windows.lock().expect("ExactApp windows lock poisoned");
            windows
                .iter()
                .filter(|(&sid, reg)| sid != origin_session && !reg.waker.is_closed())
                .map(|(_, reg)| reg.waker.clone())
                .collect()
        };
        for waker in siblings {
            waker.wake();
        }
    }

    /// The read-only shared plan owned by this app handle (`LLP 1172.017` E4).
    pub fn plan(&self) -> &Arc<Plan> {
        &self.plan
    }

    /// Fast-path acquire load of the monotonic auth-fence generation.
    pub fn auth_epoch(&self) -> u64 {
        self.auth_epoch.load(Ordering::Acquire)
    }

    /// Consistent `(epoch, fence_url)` snapshot read under the single `fence` lock.
    pub fn fence_snapshot(&self) -> (u64, String) {
        let guard = self.fence.lock().expect("ExactApp fence lock poisoned");
        (guard.epoch, guard.url.clone())
    }

    /// Register a window session with its initial canonical `target_id` and wake callback.
    pub fn register_window(
        &self,
        session_id: u64,
        target_id: Option<String>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Arc<WindowWaker> {
        let waker = WindowWaker::new(wake);
        let mut windows = self.windows.lock().expect("ExactApp windows lock poisoned");
        if let Some(old) = windows.insert(
            session_id,
            WindowRegistration {
                target_id,
                waker: waker.clone(),
            },
        ) {
            old.waker.close();
        }
        waker
    }

    /// Update a live window's canonical `targetContentIdentifier` (e.g. after navigation).
    pub fn update_window_target(&self, session_id: u64, target_id: Option<String>) {
        let mut windows = self.windows.lock().expect("ExactApp windows lock poisoned");
        if let Some(reg) = windows.get_mut(&session_id) {
            reg.target_id = target_id;
        }
    }

    /// Unregister a window session and mark its waker closed before teardown.
    pub fn unregister_window(&self, session_id: u64) {
        let mut windows = self.windows.lock().expect("ExactApp windows lock poisoned");
        if let Some(old) = windows.remove(&session_id) {
            old.waker.close();
        }
    }

    /// Find an active window session currently bound to canonical `target_id`.
    pub fn find_window_by_target(&self, target_id: &str) -> Option<u64> {
        let windows = self.windows.lock().expect("ExactApp windows lock poisoned");
        windows.iter().find_map(|(&sid, reg)| {
            (!reg.waker.is_closed() && reg.target_id.as_deref() == Some(target_id)).then_some(sid)
        })
    }

    /// Number of currently registered windows.
    pub fn window_count(&self) -> usize {
        self.windows
            .lock()
            .expect("ExactApp windows lock poisoned")
            .len()
    }

    /// Atomically advance `auth_epoch`, store `fence_url`, and wake all sibling windows
    /// using strict collect-unlock-wake (zero lock nesting, zero callback under lock).
    pub fn broadcast_fence(&self, origin_session: u64, url: String) -> u64 {
        let next_epoch = {
            let mut fence = self.fence.lock().expect("ExactApp fence lock poisoned");
            fence.epoch = fence.epoch.saturating_add(1);
            fence.url = url;
            // Store Release INSIDE fence.lock() so concurrent writers never reorder epochs.
            self.auth_epoch.store(fence.epoch, Ordering::Release);
            fence.epoch
        };
        let siblings: Vec<Arc<WindowWaker>> = {
            let windows = self.windows.lock().expect("ExactApp windows lock poisoned");
            windows
                .iter()
                .filter(|(&sid, reg)| sid != origin_session && !reg.waker.is_closed())
                .map(|(_, reg)| reg.waker.clone())
                .collect()
        };
        for waker in siblings {
            waker.wake();
        }
        next_epoch
    }
}

/// Fenced per-window navigation state restoration snapshot (`LLP 1212.000` D4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavSnapshot {
    pub schema_version: u32,
    pub plan_route_digest: u64,
    pub auth_epoch: u64,
    pub router: exact_route::Router,
}

impl NavSnapshot {
    /// Stable FNV-1a digest of the plan's route table, presentations, splits, windows, and guards.
    pub fn route_table_digest(plan: &Plan) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let mut mix = |bytes: &[u8]| {
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        mix(&(plan.routes.len() as u32).to_le_bytes());
        for r in &plan.routes {
            mix(plan.str(r.name).as_bytes());
            mix(&[0xff]);
            mix(plan.str(r.pattern).as_bytes());
            mix(&[0xff, r.tab as u8, r.notfound as u8, r.presentation as u8]);
            mix(&r.parent.map_or(u32::MAX, |p| p.0).to_le_bytes());
        }
        mix(&(plan.route_splits.len() as u32).to_le_bytes());
        for s in &plan.route_splits {
            mix(&s.route.0.to_le_bytes());
            mix(&s.width.to_le_bytes());
            mix(&s.min_width.to_le_bytes());
            mix(&s.min_pane.to_le_bytes());
            mix(&s.max_pane.to_le_bytes());
        }
        mix(&(plan.route_windows.len() as u32).to_le_bytes());
        for w in &plan.route_windows {
            mix(&w.route.0.to_le_bytes());
            mix(&w.policy.to_le_bytes());
        }
        mix(&(plan.route_guards.len() as u32).to_le_bytes());
        for g in &plan.route_guards {
            mix(&g.route.0.to_le_bytes());
            mix(&g.redirect_to.0.to_le_bytes());
            mix(plan.str(g.resources).as_bytes());
            mix(plan.str(g.pending_component).as_bytes());
            mix(&g.hold_slot.map_or(u32::MAX, |s| s.0).to_le_bytes());
        }
        h
    }

    pub fn encode(&self) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let put_str = |buf: &mut Vec<u8>, s: &str| {
            buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
            buf.extend_from_slice(s.as_bytes());
        };
        out.extend_from_slice(b"EXNV");
        out.extend_from_slice(&self.schema_version.to_le_bytes());
        out.extend_from_slice(&self.plan_route_digest.to_le_bytes());
        out.extend_from_slice(&self.auth_epoch.to_le_bytes());
        put_str(&mut out, &self.router.tab);
        out.extend_from_slice(&self.router.next.to_le_bytes());
        out.extend_from_slice(&(self.router.tabs.len() as u32).to_le_bytes());
        for tab in &self.router.tabs {
            put_str(&mut out, &tab.name);
            out.extend_from_slice(&(tab.stack.len() as u32).to_le_bytes());
            for entry in &tab.stack {
                out.extend_from_slice(&entry.id.to_le_bytes());
                put_str(&mut out, &entry.name);
                put_str(&mut out, &entry.url);
                put_str(&mut out, &entry.tab);
                put_str(&mut out, &entry.fragment);
                out.extend_from_slice(&(entry.params.len() as u32).to_le_bytes());
                for (k, v) in entry.params.iter() {
                    put_str(&mut out, k);
                    put_str(&mut out, v);
                }
            }
        }
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() < 4 || &bytes[..4] != b"EXNV" {
            return Err("invalid nav snapshot magic".into());
        }
        let mut pos = 4usize;
        let take = |pos: &mut usize, n: usize| -> Result<&[u8], String> {
            let end = pos
                .checked_add(n)
                .ok_or_else(|| "nav snapshot overflow".to_string())?;
            if end > bytes.len() {
                return Err("truncated nav snapshot".into());
            }
            let slice = &bytes[*pos..end];
            *pos = end;
            Ok(slice)
        };
        let take_u32 = |pos: &mut usize| -> Result<u32, String> {
            let b = take(pos, 4)?;
            Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        };
        let take_u64 = |pos: &mut usize| -> Result<u64, String> {
            let b = take(pos, 8)?;
            Ok(u64::from_le_bytes([
                b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
            ]))
        };
        let take_str = |pos: &mut usize| -> Result<String, String> {
            let len = take_u32(pos)? as usize;
            let b = take(pos, len)?;
            std::str::from_utf8(b)
                .map(str::to_owned)
                .map_err(|_| "invalid utf-8 in nav snapshot".to_string())
        };
        let schema_version = take_u32(&mut pos)?;
        let plan_route_digest = take_u64(&mut pos)?;
        let auth_epoch = take_u64(&mut pos)?;
        let tab = take_str(&mut pos)?;
        let next = take_u64(&mut pos)?;
        let tab_count = take_u32(&mut pos)? as usize;
        let mut tabs = Vec::with_capacity(tab_count.min(64));
        for _ in 0..tab_count {
            let name = take_str(&mut pos)?;
            let stack_len = take_u32(&mut pos)? as usize;
            let mut stack = Vec::with_capacity(stack_len.min(64));
            for _ in 0..stack_len {
                let id = take_u64(&mut pos)?;
                let ename = take_str(&mut pos)?;
                let url = take_str(&mut pos)?;
                let etab = take_str(&mut pos)?;
                let fragment = take_str(&mut pos)?;
                let param_len = take_u32(&mut pos)? as usize;
                let mut params = exact_route::Params::new();
                for _ in 0..param_len {
                    let k = take_str(&mut pos)?;
                    let v = take_str(&mut pos)?;
                    params.insert(k, v);
                }
                stack.push(exact_route::Entry {
                    id,
                    name: ename,
                    url,
                    tab: etab,
                    params,
                    fragment,
                });
            }
            tabs.push(exact_route::Tab { name, stack });
        }
        if pos != bytes.len() {
            return Err("trailing bytes in nav snapshot".into());
        }
        Ok(Self {
            schema_version,
            plan_route_digest,
            auth_epoch,
            router: exact_route::Router { tab, tabs, next },
        })
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32> Drop
    for crate::CoreEngine<DATA, EDITS, ROUTES, SELECT>
{
    fn drop(&mut self) {
        if let Some(app) = self.window.app.take() {
            app.unregister_window(self.view.scene.session());
        }
    }
}

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    crate::CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: crate::DataPath,
{
    /// Set or clear host-reported container bounds (in points) for a presented modal group
    /// (`modal_group != 0`), laying out that modal route subtree inside its sheet container
    /// without resizing the underlying document viewport (`P1`). Passing `(0.0, 0.0)` clears
    /// the override and restores authored pane sizing.
    pub fn set_modal_container_bounds(
        &mut self,
        modal_group: u32,
        width: f32,
        height: f32,
    ) -> exact_engine_api::Verdict {
        use exact_engine_api::Verdict;
        if !ROUTES || modal_group == 0 {
            return Verdict::Idle;
        }
        let bounds = if width == 0.0 && height == 0.0 {
            None
        } else if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
            return Verdict::AppRefused;
        } else {
            let Some(c) = exact_core::layout_seam::Constraints::from_points(width, height) else {
                return Verdict::AppRefused;
            };
            if c.width <= 0 || c.height <= 0 {
                return Verdict::AppRefused;
            }
            Some((width, height))
        };
        // Order modal resizes behind earlier posted input (e.g. a queued dismiss) just like
        // `resize_with_sample` (`LLP 1172.005` synchronous-order invariant).
        self.drain();
        let Some(session) = &mut self.session else {
            return Verdict::Idle;
        };
        let epoch = session.reader().epoch();
        match session.set_modal_container_bounds(modal_group, bounds) {
            Ok(false) => Verdict::Idle,
            Ok(true) => {
                if epoch != session.reader().epoch() {
                    self.view.status.changed(false);
                    Verdict::Accepted
                } else {
                    Verdict::Idle
                }
            }
            Err(_) => Verdict::CommitRefused,
        }
    }

    /// Set dual-screen foldable posture (`horizontal-viewport-segments: 2`), reprojecting
    /// adaptive `split` columns without mutating `Router` or minting `VisitId`s (`LLP 1212.000` D2).
    /// Thin delegate to [`Self::set_fold_geometry`] with `(0, 0)` hinge normalized to `None`.
    pub fn set_dual_screen(&mut self, dual_screen: bool) {
        self.set_fold_geometry(dual_screen, 0, 0);
    }

    /// Set dual-screen foldable posture and optional vertical hinge bounds in logical px/pt
    /// (`LLP 1212.003` D1, `LLP 1245.000` S1). Thin delegate over [`Self::resize_with_sample`]
    /// resending the last viewport sample with only `fold` updated. Degenerate bounds
    /// (`hinge_w == 0`, `hinge_x == 0`, or out-of-range) leave `separating = false` and
    /// derive symmetric fallback segments so no host ever produces a zero-width column.
    pub fn set_fold_geometry(&mut self, dual_screen: bool, hinge_x: u32, hinge_w: u32) {
        let mut next = self.viewport_sample();
        let vp_w = next.width;
        let vp_h = next.height;
        next.fold = if dual_screen {
            let hx = hinge_x as f32;
            let hw = hinge_w as f32;
            if hinge_w > 0 && hinge_x > 0 && hx + hw < vp_w {
                let left = exact_engine_api::SegmentRect::new(0.0, 0.0, hx, vp_h);
                let right_x = hx + hw;
                let right = exact_engine_api::SegmentRect::new(right_x, 0.0, vp_w - right_x, vp_h);
                exact_engine_api::ViewportFold {
                    posture: 1,
                    cols: 2,
                    rows: 1,
                    separating: true,
                    hinge_x: hx,
                    hinge_w: hw,
                    hinge_y: 0.0,
                    hinge_h: 0.0,
                    segment_count: 2,
                    segments: [left, right, Default::default(), Default::default()],
                }
            } else {
                // Degenerate `(true, 0, 0)` or out-of-range vertical hinge: still dual-screen
                // for `split.is_open` (`cols = 2`) with `separating = false` so route split
                // projection normalizes to `hinge: None` (authored split widths, never 0-px col).
                let half = (vp_w * 0.5).max(0.0);
                let left = exact_engine_api::SegmentRect::new(0.0, 0.0, half, vp_h);
                let right = exact_engine_api::SegmentRect::new(half, 0.0, vp_w - half, vp_h);
                exact_engine_api::ViewportFold {
                    posture: 1,
                    cols: 2,
                    rows: 1,
                    separating: false,
                    hinge_x: 0.0,
                    hinge_w: 0.0,
                    hinge_y: 0.0,
                    hinge_h: 0.0,
                    segment_count: 2,
                    segments: [left, right, Default::default(), Default::default()],
                }
            }
        } else {
            exact_engine_api::ViewportFold::continuous()
        };
        let _ = self.resize_with_sample(next);
    }

    /// Compute the settled outlet-local split column rectangles for the current committed
    /// router and viewport/fold geometry (`LLP 1212.003` D1, D3).
    pub fn column_rects(&self) -> Vec<exact_route::ColumnRect> {
        let geom = self.window.split_geometry();
        let single = || {
            vec![exact_route::ColumnRect {
                column: 0,
                x_px: 0,
                width_px: geom.width_px,
                visible: true,
            }]
        };
        if !ROUTES || self.plan.route_splits.is_empty() {
            return single();
        }
        let Some(session) = self.session.as_ref() else {
            return single();
        };
        let Some((routes, value)) = session.route() else {
            return single();
        };
        let Some(router) = routes.router(value) else {
            return single();
        };
        let projected = exact_route::project_stacks_with_presentation_requests(
            &routes.table,
            &router,
            routes.presentations(),
            routes.splits(),
            geom,
            |visit| session.presentation_request(visit),
        );
        let (outlet_x, outlet_w, rtl, has_placeholder) =
            crate::routing::outlet_geometry(session, geom.width_px);
        exact_route::active_split_layout(
            &router,
            &projected,
            routes.splits(),
            geom,
            outlet_x,
            outlet_w,
            rtl,
            has_placeholder,
        )
        .columns
    }

    /// Configure the optional origin prefix used when deriving `targetContentIdentifier`
    /// (`ExactWebpageOrigin`, `LLP 1212.000` D3).
    pub fn set_webpage_origin(&mut self, origin: Option<String>) {
        self.window.webpage_origin = origin;
        self.sync_window_target();
    }

    /// Bind the launch name before the root can read its page or start tasks.
    #[cfg(any(exact_host_appkit, not(exact_core_product)))]
    pub fn set_window_name(&mut self, name: String) {
        debug_assert!(self.session.is_none());
        self.host
            .facts
            .get_or_insert_with(Default::default)
            .window_name = Some(name);
    }

    /// Attach this session window to an instance-owned [`ExactApp`] handle (`LLP 1212.000` D1).
    pub fn attach_app(
        &mut self,
        app: Arc<ExactApp>,
        is_primary: bool,
        wake: impl Fn() + Send + Sync + 'static,
    ) {
        if let Some(prev) = self.window.app.take() {
            prev.unregister_window(self.view.scene.session());
        }
        #[cfg(exact_native)]
        self.select_declared_back_guards();
        self.window.seen_auth_epoch = app.auth_epoch();
        self.window.is_primary = is_primary;
        let target = self.target_content_identifier();
        app.register_window(self.view.scene.session(), target, wake);
        self.window.app = Some(app);
    }

    /// Drain commit-scoped outbound [`exact_engine_api::WindowIntent`]s (`LLP 1212.000` D3).
    pub fn take_window_intents(&mut self) -> Vec<exact_engine_api::WindowIntent> {
        self.sync_auth_fence();
        core::mem::take(&mut self.window.intents)
    }

    /// Pop the next commit-scoped outbound [`exact_engine_api::WindowIntent`] in FIFO order.
    pub fn pop_window_intent(&mut self) -> Option<exact_engine_api::WindowIntent> {
        self.sync_auth_fence();
        if self.window.intents.is_empty() {
            None
        } else {
            Some(self.window.intents.remove(0))
        }
    }

    /// Compute canonical `targetContentIdentifier` for the currently committed URL
    /// (`LLP 1212.000` D3).
    pub fn target_content_identifier(&self) -> Option<String> {
        if !ROUTES || self.url.is_empty() {
            return None;
        }
        let session = self.session.as_ref()?;
        let (routes, _) = session.route()?;
        routes
            .entity_key(&self.url, None, self.window.webpage_origin.as_deref())
            .ok()
            .flatten()
    }

    pub(crate) fn sync_window_target(&self) {
        if let Some(app) = &self.window.app {
            app.update_window_target(self.view.scene.session(), self.target_content_identifier());
        }
    }

    // A window can cross the fence before collection, behind an older
    // publication or while the host applies this one. Keep other commands.
    pub(super) fn discard_android_urls(
        session: Option<&mut exact_core_plan::Session<DATA, SELECT>>,
        window: &mut crate::WindowState,
    ) {
        fn kept<Id, Target>(command: &crate::HostCommand<Id, Target>) -> bool {
            !matches!(command, crate::HostCommand::OpenUrl(_))
        }
        if const { !exact_core_plan::ANDROID_URL_BRIDGE } {
            return;
        }
        if let Some(session) = session {
            session.drain_command_overloads(|name, n| name == "openURL" && n == 1);
        }
        window.pending_host_commands.retain(kept);
        window.resolved_host_commands.retain(kept);
        if let Some((_, commands)) = &mut window.in_flight_host_commands {
            commands.retain(kept);
        }
    }

    pub(crate) fn broadcast_auth_fence_if_attached(&mut self) {
        if let Some(app) = &self.window.app {
            let next = app.broadcast_fence(self.view.scene.session(), self.url.clone());
            self.window.seen_auth_epoch = next;
        }
    }

    /// Synchronize this window with `ExactApp.auth_epoch` before dequeuing any pre-fence
    /// input or landing any async reply (`LLP 1212.000` D4, P14). Returns `true` if a
    /// sibling auth-fence was applied.
    pub fn sync_auth_fence(&mut self) -> bool {
        let Some(app) = self.window.app.as_ref() else {
            return false;
        };
        if app.auth_epoch() == self.window.seen_auth_epoch {
            return false;
        }
        let (epoch, fence_url) = app.fence_snapshot();
        if epoch == self.window.seen_auth_epoch {
            return false;
        }
        self.window.seen_auth_epoch = epoch;
        Self::discard_android_urls(self.session.as_mut(), &mut self.window);
        // Drop all pre-fence queued inputs and rotate async reply authority (`P14`).
        // `self.view.generation` stays bound to `self.view.scene`'s immutable consumer generation;
        // `apply_local_fence_reset` mints disjoint VisitIds and fresh mounted node ids.
        self.queue.clear();
        #[cfg(exact_back_fence_active)]
        {
            self.back_fences.1.clear();
            self.back_fences.2 = exact_engine_api::Verdict::Idle;
        }
        if let Some(reply_epoch) = self.reply_epoch.as_mut() {
            reply_epoch.rotate();
        }
        // Reject any stale pre-fence queued WindowIntents.
        self.window.intents.retain(|intent| match intent {
            exact_engine_api::WindowIntent::Open { issued_epoch, .. }
            | exact_engine_api::WindowIntent::Close { issued_epoch, .. } => *issued_epoch >= epoch,
        });
        if ROUTES && self.session.is_some() {
            let _ = self.apply_local_fence_reset(&fence_url);
        }
        if !self.window.is_primary && !self.plan.route_guards.is_empty() {
            self.window
                .intents
                .push(exact_engine_api::WindowIntent::Close {
                    force: true,
                    issued_epoch: epoch,
                });
        }
        true
    }

    /// Last `ExactApp.auth_epoch` observed by this window (`0` when single-window or before any fence).
    pub fn seen_auth_epoch(&self) -> u64 {
        self.window.seen_auth_epoch
    }

    /// Export a fenced per-window [`NavSnapshot`] for OS window state restoration (`LLP 1212.000` D4).
    pub fn export_nav_snapshot(&self) -> Option<Vec<u8>> {
        if !ROUTES {
            return None;
        }
        let session = self.session.as_ref()?;
        let (routes, value) = session.route()?;
        let router = routes.router(value)?;
        let auth_epoch = self
            .window
            .app
            .as_ref()
            .map_or(self.window.seen_auth_epoch, |app| app.auth_epoch());
        let snap = NavSnapshot {
            schema_version: NAV_SNAPSHOT_SCHEMA,
            plan_route_digest: NavSnapshot::route_table_digest(&self.plan),
            auth_epoch,
            router,
        };
        snap.encode().ok()
    }

    /// Restore a fenced [`NavSnapshot`], validating `(schema_version, plan_route_digest,
    /// auth_epoch)`, full `exact_route::validate_restored` invariants, and synchronous
    /// `route_guards` across ALL retained tabs (`LLP 1212.000` D4). Refuses corrupt or
    /// stale snapshots without mutating live session state.
    pub fn restore_nav_snapshot(&mut self, bytes: &[u8]) -> Result<(), String> {
        if !ROUTES {
            return Err("plan has no routes".into());
        }
        self.sync_auth_fence();
        let snap = NavSnapshot::decode(bytes)?;
        if snap.schema_version != NAV_SNAPSHOT_SCHEMA {
            return Err(format!(
                "unsupported nav snapshot schema {}",
                snap.schema_version
            ));
        }
        let expected_digest = NavSnapshot::route_table_digest(&self.plan);
        if snap.plan_route_digest != expected_digest {
            return Err("nav snapshot route table digest mismatch".into());
        }
        let current_epoch = self
            .window
            .app
            .as_ref()
            .map_or(self.window.seen_auth_epoch, |app| app.auth_epoch());
        if snap.auth_epoch != current_epoch {
            return Err("nav snapshot auth_epoch mismatch".into());
        }
        let session = self.session.as_ref().ok_or("session is not open")?;
        let (routes, _) = session.route().ok_or("missing session route table")?;
        exact_route::validate_restored(&routes.table, &snap.router).map_err(|e| e.to_string())?;
        let hold = match session.check_guards_all_tabs(&snap.router) {
            exact_core_plan::TabGuardVerdict::Allow => false,
            exact_core_plan::TabGuardVerdict::Hold => true,
            exact_core_plan::TabGuardVerdict::Redirect => {
                return Err("nav snapshot rejected by route_guards".into());
            }
        };
        let verdict = self.apply_restored_router(snap.router, hold);
        if verdict != exact_engine_api::Verdict::Accepted {
            return Err(format!("failed to apply restored router: {verdict:?}"));
        }
        Ok(())
    }
}
