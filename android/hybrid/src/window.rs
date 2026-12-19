//! Platform-agnostic Android multi-window `ExactApp`, `NavSnapshot`, `WindowIntent`,
//! lock-free `WindowWaker` `auth-fence`, and foldable hinge integration (`LLP 1212.003` D3).
//!
//! Hostless unit tests below run directly via `cargo test -p exact-android` on macOS/Linux
//! without requiring the Android NDK or `EXACT_CORE_LINKS`.

use crate::{AndroidMeasure, Session};
use exact_engine_api::{Engine, SafeAreaInsets, SegmentRect, Viewport, ViewportFold, WindowIntent};
use std::sync::Arc;

#[cfg(any(test, exact_root_settings))]
pub(crate) mod settings;

pub struct AndroidApp {
    #[cfg(any(test, exact_root_settings))]
    pub(crate) settings: Option<Arc<dyn exact_core_plan::RootSettings>>,
    pub app: Arc<exact_core_engine::ExactApp>,
}

impl AndroidApp {
    pub fn from_bytes(plan_bytes: &[u8]) -> Result<Self, String> {
        let plan = exact_plan::Plan::decode(plan_bytes).map_err(|e| e.to_string())?;
        Ok(Self {
            app: exact_core_engine::ExactApp::new(plan),
            #[cfg(any(test, exact_root_settings))]
            settings: None,
        })
    }

    pub fn auth_epoch(&self) -> u64 {
        self.app.auth_epoch()
    }

    pub fn find_window_by_target(&self, target: &str) -> Option<u64> {
        self.app.find_window_by_target(target)
    }
}

/// A refused URL as a refusal names it: its RFC 3986 scheme, lowercased (a
/// letter, then letters, digits, `+`, `-` or `.`), after the leading C0
/// controls and spaces a URL parser strips, of at most 64 characters, or
/// "a URL with no scheme". Never its path or query, which can carry a token;
/// the engine's refusal detail repeats the URL, so a refusal reports its
/// reason and fix instead. The web host's `openURL` names it alike.
pub(crate) fn url_named(url: &str) -> String {
    let url = url.trim_start_matches(|c: char| c <= ' ');
    let end = url
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')))
        .unwrap_or(url.len());
    let scheme = &url[..end];
    if !scheme.starts_with(|c: char| c.is_ascii_alphabetic()) || !url[end..].starts_with(':') {
        "a URL with no scheme".to_owned()
    } else if scheme.len() > 64 {
        "a URL whose scheme is longer than 64 characters".to_owned()
    } else {
        format!("{}:", scheme.to_ascii_lowercase())
    }
}

#[cfg(test)]
#[path = "window_url_tests.rs"]
mod url_tests;

impl Session {
    /// Apply one window sample and return the padding used by the native view.
    /// The IME and system bars overlap at the bottom rather than stacking.
    pub(crate) fn resize_window(
        &mut self,
        window: Viewport,
        bars: SafeAreaInsets,
        keyboard: f32,
        safe: bool,
        now_ms: u64,
    ) -> Option<f32> {
        use exact_core_engine::KeyboardPolicy;
        use exact_engine_api::Verdict;
        let policy = self.engine().keyboard_policy();
        let bottom = match policy {
            Some(KeyboardPolicy::ResizeVisual | KeyboardPolicy::Overlay) => bars.bottom,
            _ => bars.bottom.max(keyboard),
        };
        let mut viewport = window;
        let mut edges = bars;
        if safe {
            viewport.width -= bars.left + bars.right;
            viewport.height -= bars.top + bottom;
            edges = SafeAreaInsets::default();
        } else if policy.is_none() {
            edges.bottom = bottom;
        } else if policy == Some(KeyboardPolicy::ResizeContent) && keyboard > 0. {
            viewport.height -= keyboard;
            edges.bottom = (bars.bottom - keyboard).max(0.);
        }
        if viewport.width <= 0. || viewport.height <= 0. {
            return None;
        }
        if policy.is_none() {
            self.resize(viewport, edges, now_ms);
        } else {
            let mut sample = self.engine().viewport_sample();
            sample.width = viewport.width;
            sample.height = viewport.height;
            sample.font = viewport.font;
            sample.safe_area = edges;
            sample.keyboard_height = keyboard;
            let gap = if safe {
                bottom
            } else {
                window.height - viewport.height
            };
            let verdict = self.engine_mut().resize_placed(sample, gap);
            self.pump_loader(now_ms);
            if !matches!(verdict, Verdict::Accepted | Verdict::Idle) {
                return None;
            }
        }
        Some(bottom)
    }

    /// Boot a multi-window session attached to a shared `AndroidApp` instance (`LLP 1212.003` D3).
    /// A refusal names which step refused: the plan at boot, or the window opening its URL.
    #[allow(clippy::too_many_arguments)]
    pub fn new_in_app<M: AndroidMeasure>(
        app: &AndroidApp,
        session_id: u64,
        is_primary: bool,
        rooted: bool,
        initial_url: &str,
        saved_nav: Option<&[u8]>,
        viewport: Viewport,
        insets: SafeAreaInsets,
        measure: M,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::new_in_app_with_kept(
            app,
            session_id,
            is_primary,
            rooted,
            initial_url,
            saved_nav,
            None,
            viewport,
            insets,
            measure,
            wake,
        )
    }

    /// Boot a multi-window session with an optional persisted `EXKP` kept-answers image
    /// (`LLP 1240.002` D4). Secondary/rooted windows ignore kept images (`P12`).
    #[allow(clippy::too_many_arguments)]
    pub fn new_in_app_with_kept<M: AndroidMeasure>(
        app: &AndroidApp,
        session_id: u64,
        is_primary: bool,
        rooted: bool,
        initial_url: &str,
        saved_nav: Option<&[u8]>,
        kept: Option<&[u8]>,
        viewport: Viewport,
        insets: SafeAreaInsets,
        measure: M,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::new_in_app_with_kept_and_ibc(
            app,
            session_id,
            is_primary,
            rooted,
            initial_url,
            saved_nav,
            kept,
            None,
            viewport,
            insets,
            measure,
            wake,
        )
    }

    /// Boot a multi-window session with optional kept-answers and optional precompiled `app.ibc`.
    #[allow(clippy::too_many_arguments)]
    pub fn new_in_app_with_kept_and_ibc<M: AndroidMeasure>(
        app: &AndroidApp,
        session_id: u64,
        is_primary: bool,
        rooted: bool,
        initial_url: &str,
        saved_nav: Option<&[u8]>,
        kept: Option<&[u8]>,
        ibc: Option<Vec<u8>>,
        viewport: Viewport,
        insets: SafeAreaInsets,
        measure: M,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, String> {
        Self::new_in_app_with_hook(
            app,
            session_id,
            is_primary,
            rooted,
            initial_url,
            saved_nav,
            crate::BootInputs {
                kept,
                ibc,
                ..Default::default()
            },
            viewport,
            insets,
            measure,
            wake,
            |_| Ok(()),
        )
    }

    /// Boot a multi-window Tier-2 session attached to a shared `AndroidApp` with an explicit
    /// `AndroidShaperBridge`, installing Tier-2 before `engine.open` (`LLP 1236.000` D4).
    #[cfg(all(feature = "tier2-text", exact_tier2_text))]
    #[allow(clippy::too_many_arguments)]
    pub fn new_in_app_tier2_with_bridge<
        M: AndroidMeasure,
        B: exact_text_android::AndroidShaperBridge + 'static,
    >(
        app: &AndroidApp,
        session_id: u64,
        is_primary: bool,
        rooted: bool,
        initial_url: &str,
        saved_nav: Option<&[u8]>,
        viewport: Viewport,
        insets: SafeAreaInsets,
        measure: M,
        wake: impl Fn() + Send + Sync + 'static,
        bridge: B,
    ) -> Result<Self, String> {
        let app_plan = app.app.plan().clone();
        Self::new_in_app_with_hook(
            app,
            session_id,
            is_primary,
            rooted,
            initial_url,
            saved_nav,
            Default::default(),
            viewport,
            insets,
            measure,
            wake,
            move |engine| {
                crate::tier2_text::install_with_bridge(engine, Some(&app_plan), bridge);
                Ok(())
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new_in_app_with_hook<M: AndroidMeasure>(
        app: &AndroidApp,
        session_id: u64,
        is_primary: bool,
        rooted: bool,
        initial_url: &str,
        saved_nav: Option<&[u8]>,
        inputs: crate::BootInputs<'_>,
        viewport: Viewport,
        insets: SafeAreaInsets,
        measure: M,
        wake: impl Fn() + Send + Sync + 'static,
        before_open: impl FnOnce(&mut crate::core_engine::CoreEngine) -> Result<(), String>,
    ) -> Result<Self, String> {
        let mut engine = crate::core_engine::boot_in_app(
            app.app.clone(),
            session_id,
            is_primary,
            rooted,
            Box::new(crate::CachedMeasure::new(measure)),
            viewport,
            wake,
        )
        .map_err(|r| format!("the session refused the plan: {r}"))?;
        let crate::BootInputs { kept, ibc, .. } = inputs;
        #[cfg(any(exact_wall_clock, not(exact_core_product)))]
        let wall_clock = crate::wall_clock::launch_facts(&mut engine, inputs.wall_clock);
        #[cfg(any(test, exact_root_settings))]
        if let Some(settings) = &app.settings {
            engine.set_root_settings(settings.clone());
        }
        #[cfg(exact_material_type)]
        engine.stage_window_font(inputs.material);
        before_open(&mut engine)?;
        #[cfg(feature = "ibex-carrier")]
        let carrier = crate::core_engine::open_ibc_carrier(&engine, ibc)?;
        #[cfg(not(feature = "ibex-carrier"))]
        crate::core_engine::refuse_unlinked_ibc(&engine, ibc)?;
        let url = if initial_url.is_empty() {
            "/"
        } else {
            initial_url
        };
        #[cfg(exact_native)]
        if insets != SafeAreaInsets::default() {
            let _ =
                exact_engine_api::InsetViewport::resize_with_insets(&mut engine, viewport, insets);
        }
        #[cfg(not(exact_native))]
        let _ = insets;
        let open_res = match kept.filter(|b| is_primary && !rooted && !b.is_empty()) {
            Some(bytes) => exact_engine_api::KeptAnswers::open_kept(&mut engine, url, bytes),
            None => engine.open(url),
        };
        open_res.map_err(|r| {
            format!(
                "the window refused to open {}: {:?} ({})",
                url_named(url),
                r.reason,
                r.fix
            )
        })?;
        if let Some(bytes) = saved_nav.filter(|b| !b.is_empty()) {
            let _ = engine.restore_nav_snapshot(bytes);
        }
        let mut session = Self::from_engine(
            engine,
            #[cfg(any(exact_wall_clock, not(exact_core_product)))]
            wall_clock,
        );
        #[cfg(feature = "ibex-carrier")]
        {
            session.ibex = carrier;
        }
        session.pump_loader(0);
        Ok(session)
    }

    /// Navigate this window to `url` on its single-writer owner thread and pump loader state.
    pub fn open_url(&mut self, url: &str) -> bool {
        self.open_url_at(url, 0)
    }

    /// Navigate this window to `url` at monotonic timestamp `now_ms`, releasing new requests
    /// and aborting cancelled flights immediately (`LLP 1240.001` D4).
    pub fn open_url_at(&mut self, url: &str, now_ms: u64) -> bool {
        match self.engine.open(url) {
            Ok(_) => {
                self.pump_loader(now_ms);
                true
            }
            Err(e) => {
                self.error = format!("open {} failed: {:?} ({})", url_named(url), e.reason, e.fix);
                false
            }
        }
    }

    /// Export a fenced `NavSnapshot` for `Activity.onSaveInstanceState`.
    pub fn export_nav_snapshot(&self) -> Option<Vec<u8>> {
        self.engine.export_nav_snapshot()
    }

    /// Restore a fenced `NavSnapshot` validating schema, route digest, `auth_epoch`, and guards.
    pub fn restore_nav_snapshot(&mut self, bytes: &[u8]) -> bool {
        match self.engine.restore_nav_snapshot(bytes) {
            Ok(()) => true,
            Err(e) => {
                self.error = e;
                false
            }
        }
    }

    /// Apply any sibling `auth-fence` broadcast before draining input or presenting frames.
    pub fn sync_auth_fence(&mut self) -> bool {
        self.sync_auth_fence_at(0)
    }

    /// Apply any sibling `auth-fence` broadcast at `now_ms` and pump loader cancellations/work.
    pub fn sync_auth_fence_at(&mut self, now_ms: u64) -> bool {
        let changed = self.engine.sync_auth_fence();
        if changed {
            self.pump_loader(now_ms);
        }
        changed
    }

    /// Drain pending outbound multi-window intents (`Open` / `Close`).
    pub fn take_window_intents(&mut self) -> Vec<WindowIntent> {
        self.engine.take_window_intents()
    }

    /// Update foldable dual-screen posture and physical vertical hinge rectangle in dp.
    pub fn set_fold_geometry(&mut self, dual_screen: bool, hinge_x: u32, hinge_w: u32) {
        self.engine.set_fold_geometry(dual_screen, hinge_x, hinge_w);
    }

    /// Apply horizontal (tabletop `1×2`) or vertical (book/separating `2×1`) foldable geometry
    /// atomically through [`exact_engine_api::ViewportSample`] (`LLP 1245.000` S1).
    pub fn set_viewport_fold(
        &mut self,
        dual_screen: bool,
        horizontal: bool,
        hinge_x: u32,
        hinge_w: u32,
        hinge_y: u32,
        hinge_h: u32,
    ) {
        let mut sample = self.engine.viewport_sample();
        let (w, h) = (sample.width, sample.height);
        sample.fold = if !dual_screen {
            ViewportFold::continuous()
        } else {
            let (axis, lead, span) = if horizontal {
                (h, hinge_y as f32, hinge_h as f32)
            } else {
                (w, hinge_x as f32, hinge_w as f32)
            };
            let separating = lead > 0.0 && lead + span < axis;
            let (first, second_start) = if separating {
                (lead, lead + span)
            } else {
                ((axis * 0.5).max(0.0), (axis * 0.5).max(0.0))
            };
            let second = (axis - second_start).max(0.0);
            let (cols, rows, s0, s1) = if horizontal {
                (
                    1,
                    2,
                    SegmentRect::new(0.0, 0.0, w, first),
                    SegmentRect::new(0.0, second_start, w, second),
                )
            } else {
                (
                    2,
                    1,
                    SegmentRect::new(0.0, 0.0, first, h),
                    SegmentRect::new(second_start, 0.0, second, h),
                )
            };
            let (hx, hw, hy, hh) = if !separating {
                (0.0, 0.0, 0.0, 0.0)
            } else if horizontal {
                (0.0, 0.0, lead, span)
            } else {
                (lead, span, 0.0, 0.0)
            };
            ViewportFold {
                posture: 1,
                cols,
                rows,
                separating,
                hinge_x: hx,
                hinge_w: hw,
                hinge_y: hy,
                hinge_h: hh,
                segment_count: 2,
                segments: [s0, s1, SegmentRect::default(), SegmentRect::default()],
            }
        };
        let _ = self.engine.resize_with_sample(sample);
    }

    /// Active outlet-local split column rectangles for `entries_delta` publication.
    #[cfg(any(exact_back_fence, not(target_os = "android")))]
    pub(crate) fn column_rects(&self) -> Vec<exact_route::ColumnRect> {
        self.engine.column_rects()
    }
}

#[cfg(test)]
mod boot_tests;

#[cfg(test)]
mod tests {
    use crate::entries_delta::{
        columns_disjoint_for_occlusion, decode_entries_tail, encode_entries_tail,
        extract_entries_with as extract_entries, predictive_back_enabled, EntryDeltaRow,
    };
    use exact_core_engine::{CoreEngine, ExactApp, HostInputs};
    use exact_core_plan::StyleColumn;
    use exact_engine_api::{
        Acknowledgement, Answered, Engine, Event, Metrics, Question, StyledPlatform, Verdict,
        Viewport, WindowIntent,
    };
    use exact_plan::Plan;
    use exact_route::PLACEHOLDER_VISIT_BIT;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct FixedPlatform;
    impl StyledPlatform for FixedPlatform {
        fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
            let size = r.runs.first().map_or(16.0, |run| run.style.font_size);
            let chars: usize = r.runs.iter().map(|run| run.text.chars().count()).sum();
            Metrics::new(chars as f32 * size * 0.5, size * 1.2, size * 0.8)
        }
    }

    fn host(width: f32) -> HostInputs {
        HostInputs {
            viewport: Viewport {
                width,
                height: 800.0,
                font: 16.0,
            },
            platform: Box::new(FixedPlatform),
            column: StyleColumn::Web,
        }
    }

    fn take_and_apply(engine: &mut CoreEngine, snap: &mut exact_scene::Snapshot) {
        let rev = engine
            .take_revision()
            .expect("take ok")
            .expect("expected revision");
        snap.apply(&rev).expect("apply ok");
        let ack = Acknowledgement::new(
            rev.header.session,
            rev.header.revision,
            rev.header.generation,
        );
        assert_eq!(engine.acknowledge(ack), Verdict::Accepted);
    }

    pub(super) const ANDROID_MULTI_WINDOW_APP: &str = r#"
routes nav
  home "/" Home
    secret "/secret" Secret window=reuse
      when signedIn else redirect login
  login "/login" Login
  notfound NotFound

component App
  state signedIn = true
  action signOut
    signedIn = false
    nav = reset(nav, "/login")
  provide
    signOut = signOut
  view
    main width="100%" height="100%"
      outlet

component Home
  inject
    signOut: action
  view
    column
      text "Home"
      button press=signOut testId="sign-out"
        text "Sign Out"

component Secret
  view
    text "Protected Secret"

component Login
  view
    text "Please Sign In"

component NotFound
  props
    url: string
  view
    text url
"#;

    const ANDROID_SPLIT_APP: &str = r#"
routes nav
  inbox "/" split Inbox width=280 minWidth=600 empty=NoMessage
    thread "/inbox/:id: uint" Thread
  notfound NotFound

component App
  view
    main width="100%" height="100%"
      outlet

component Inbox
  view
    column
      input value="" placeholder="Filter" aria-label="Filter" testId="filter-field"
      text "Inbox"

component Thread
  props
    id: number
  view
    text `Thread ${id}`

component NoMessage
  view
    text "Pick a message"

component NotFound
  props
    url: string
  view
    text url
"#;

    const ANDROID_TABBED_APP: &str = r#"
routes nav
  tab inbox "/"
    thread "/inbox/:id: uint"
  tab settings "/settings"
  notfound

component App
  view
    main navigationKey=`${top(nav).id}` width="100%" height="100%"
      for t in nav.tabs key=t.name
        for e in t.stack key=e.id
          column navigationKey=`${e.id}`
            if e.name == "inbox"
              text "Inbox"
            if e.name == "thread"
              text "Thread"
            if e.name == "settings"
              text "Settings"
"#;

    #[test]
    fn stale_nav_snapshot_rejected_and_sibling_activity_receives_auth_fence_waker_1212_003() {
        let plan = contract::compile(ANDROID_MULTI_WINDOW_APP).expect("compiles");
        let app = ExactApp::new(Plan::decode(&plan.encode()).expect("decodes"));

        let mut primary = CoreEngine::new(app.plan(), 1, host(412.0)).expect("primary");
        primary.attach_app(app.clone(), true, || {});
        primary.open("/secret").expect("open primary /secret");
        let mut snap1 = exact_scene::Snapshot::default();
        take_and_apply(&mut primary, &mut snap1);

        // Export `onSaveInstanceState` NavSnapshot while signed in at epoch 0.
        let saved_nav = primary.export_nav_snapshot().expect("export nav snapshot");
        assert_eq!(app.auth_epoch(), 0);

        // Open secondary Activity rooted at `/secret` with a WindowWaker.
        let sibling_wakes = Arc::new(AtomicUsize::new(0));
        let wakes_cb = sibling_wakes.clone();
        let mut secondary = CoreEngine::new(app.plan(), 2, host(412.0)).expect("secondary");
        secondary.attach_app(app.clone(), false, move || {
            wakes_cb.fetch_add(1, Ordering::SeqCst);
        });
        secondary
            .open_rooted("/secret")
            .expect("open rooted secondary");
        let mut snap2 = exact_scene::Snapshot::default();
        take_and_apply(&mut secondary, &mut snap2);
        assert_eq!(
            app.find_window_by_target("exact:entity:secret:/secret"),
            Some(1)
        );

        // Sign out on primary: advances auth_epoch and wakes sibling Activity lock-free.
        primary.open("/").expect("go home");
        let _ = primary.take_revision();
        let sign_out_btn = match primary
            .sync(Question::Find {
                test_id: "sign-out".into(),
            })
            .expect("find")
        {
            Answered::Node(Some(id)) => id,
            other => panic!("missing sign-out button: {other:?}"),
        };
        assert_eq!(
            primary.post(Event::Press { node: sign_out_btn }),
            Verdict::Queued
        );
        assert_eq!(primary.run(), Verdict::Accepted);
        assert_eq!(app.auth_epoch(), 1);
        assert_eq!(
            sibling_wakes.load(Ordering::SeqCst),
            1,
            "sibling Activity must receive WindowWaker auth-fence wake"
        );

        // Sibling Activity handles wake on its owner executor: resets to `/login` and emits Close.
        assert!(secondary.sync_auth_fence());
        assert_eq!(secondary.url(), "/login");
        let intents = secondary.take_window_intents();
        assert!(matches!(
            intents.as_slice(),
            [WindowIntent::Close { force: true, .. }]
        ));

        // Stale pre-signout `onSaveInstanceState` NavSnapshot MUST be refused at epoch 1!
        let mut recreated = CoreEngine::new(app.plan(), 3, host(412.0)).expect("recreated");
        recreated.attach_app(app.clone(), true, || {});
        recreated.open("/login").expect("open recreated");
        assert!(
            recreated.restore_nav_snapshot(&saved_nav).is_err(),
            "stale NavSnapshot from epoch 0 must be refused after auth_epoch advanced to 1"
        );
        assert_eq!(recreated.url(), "/login");
    }

    #[test]
    fn android_entries_delta_foldable_occlusion_and_selected_tab_predictive_back_1212_003() {
        // Unrouted empty entries serialize to 0 bytes (P9).
        let mut empty_buf = Vec::new();
        encode_entries_tail(&mut empty_buf, &[]);
        assert!(empty_buf.is_empty());

        let plan = contract::compile(ANDROID_SPLIT_APP).expect("compiles");
        let app = ExactApp::new(Plan::decode(&plan.encode()).expect("decodes"));

        // Boot split app on foldable 832dp with hinge [400, 432) at root `/`.
        let mut engine = CoreEngine::new(app.plan(), 10, host(832.0)).expect("engine");
        engine.attach_app(app.clone(), true, || {});
        engine.set_fold_geometry(true, 400, 32);
        engine.open("/").expect("open split root");
        let mut snap = exact_scene::Snapshot::default();
        take_and_apply(&mut engine, &mut snap);

        let rects = engine.column_rects();
        assert_eq!(rects.len(), 2);
        assert_eq!((rects[0].x_px, rects[0].width_px), (0, 400));
        assert_eq!((rects[1].x_px, rects[1].width_px), (432, 400));

        let entries = extract_entries(
            &snap,
            &rects,
            engine.selected_tab_orders(),
            engine.back_top_visit(),
        );
        // Roundtrip binary delta tail encoding.
        let mut tail = Vec::new();
        encode_entries_tail(&mut tail, &entries);
        let decoded = decode_entries_tail(&tail).expect("decodes tail");
        assert_eq!(decoded, entries);

        // Depth 1 (`inbox`) + active `empty=NoMessage` placeholder sentinel: Predictive Back
        // MUST be disabled so Back exits cleanly to Launcher instead of trapping the user!
        let col0 = entries
            .iter()
            .find(|e| e.selected && !e.is_placeholder())
            .expect("col 0 inbox");
        let col1_ph = entries
            .iter()
            .find(|e| e.selected && e.is_placeholder())
            .expect("col 1 placeholder");
        assert_eq!((col0.col_x, col0.col_w), (0.0, 400.0));
        assert_eq!((col1_ph.col_x, col1_ph.col_w), (432.0, 400.0));
        assert!(
            columns_disjoint_for_occlusion(Some(col0), Some(col1_ph)),
            "column 0 EditText must not be treated as occluded by column 1"
        );
        assert!(
            !predictive_back_enabled(&entries),
            "API 33+ Predictive Back must be disabled at root depth 1 on open split app"
        );

        // Navigating to `/inbox/42` pushes depth 2 -> Predictive Back enables!
        engine.open("/inbox/42").expect("open /inbox/42");
        take_and_apply(&mut engine, &mut snap);
        let deep_entries = extract_entries(
            &snap,
            &engine.column_rects(),
            engine.selected_tab_orders(),
            engine.back_top_visit(),
        );
        assert!(
            predictive_back_enabled(&deep_entries),
            "Predictive Back must enable at depth > 1"
        );

        // Multi-tab app at root depth 1: inactive tab (`settings`) must not enable Back.
        let tab_plan = contract::compile(ANDROID_TABBED_APP).expect("tabbed compiles");
        let tab_app = ExactApp::new(Plan::decode(&tab_plan.encode()).expect("tabbed decodes"));
        let mut tab_engine = CoreEngine::new(tab_app.plan(), 11, host(412.0)).expect("tab engine");
        tab_engine.open("/").expect("open tabbed root");
        let mut tab_snap = exact_scene::Snapshot::default();
        take_and_apply(&mut tab_engine, &mut tab_snap);
        let tab_entries = extract_entries(
            &tab_snap,
            &tab_engine.column_rects(),
            tab_engine.selected_tab_orders(),
            tab_engine.back_top_visit(),
        );
        assert!(
            !predictive_back_enabled(&tab_entries),
            "API 33+ Predictive Back must ignore inactive tabs at root depth 1"
        );
        tab_engine.open("/inbox/7").expect("open tabbed child");
        take_and_apply(&mut tab_engine, &mut tab_snap);
        let tab_deep = extract_entries(
            &tab_snap,
            &tab_engine.column_rects(),
            tab_engine.selected_tab_orders(),
            tab_engine.back_top_visit(),
        );
        assert!(predictive_back_enabled(&tab_deep));

        // Seeded check: a placeholder entry (even if marked is_back_top) never enables Predictive Back.
        let only_root_and_ph = vec![
            EntryDeltaRow {
                visit: 1,
                node_id: 10,
                outlet: 2,
                col_x: 0.0,
                col_w: 400.0,
                order: 0,
                modal_group: 0,
                column: 0,
                presentation: 0,
                selected: true,
                back_guarded: false,
                is_back_top: false,
                is_back_incoming: false,
            },
            EntryDeltaRow {
                visit: PLACEHOLDER_VISIT_BIT | 1,
                node_id: 11,
                outlet: 2,
                col_x: 432.0,
                col_w: 400.0,
                order: 0,
                modal_group: 0,
                column: 1,
                presentation: 0,
                selected: true,
                back_guarded: false,
                is_back_top: true,
                is_back_incoming: false,
            },
            EntryDeltaRow {
                visit: 2,
                node_id: 12,
                outlet: 2,
                col_x: 0.0,
                col_w: 400.0,
                order: 0,
                modal_group: 0,
                column: 0,
                presentation: 0,
                selected: false,
                back_guarded: false,
                is_back_top: false,
                is_back_incoming: false,
            },
        ];
        assert!(!predictive_back_enabled(&only_root_and_ph));
    }
}
