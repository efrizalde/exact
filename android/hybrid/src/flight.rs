//! Explicit one-in-flight publication loan for `android/hybrid` (`LLP 1247.000` D1–D2).
//!
//! Tracks at most one unacknowledged delta in flight to Kotlin with a strictly increasing
//! per-publication `flight_seq` so consecutive theme-only refreshes and engine revisions can
//! never alias settlement identity.

use crate::Session;
use exact_engine_api::{Acknowledgement, Engine, Verdict};

/// Publication lifecycle held by [`Session`] (`P12`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FlightState {
    #[default]
    Idle,
    InFlight {
        flight_seq: u64,
        session: u64,
        revision: u64,
        generation: u32,
        whole: bool,
        theme_only: bool,
    },
}

impl FlightState {
    #[inline]
    pub fn is_in_flight(self) -> bool {
        !matches!(self, Self::Idle)
    }

    #[inline]
    pub fn seq(self) -> u64 {
        match self {
            Self::Idle => 0,
            Self::InFlight { flight_seq, .. } => flight_seq,
        }
    }
}

impl Session {
    #[cfg(exact_android_open_url)]
    fn queue_urls(&mut self, shown: Option<Acknowledgement>) {
        let commands = match shown {
            Some(ack) => self.engine.take_acknowledged_host_commands(ack),
            None => self.engine.take_host_commands(),
        };
        let (issued, urls) = &mut self.open_urls;
        let epoch = self.engine.seen_auth_epoch();
        if *issued != epoch {
            urls.clear();
            *issued = epoch;
        }
        urls.extend(commands.into_iter().filter_map(|command| match command {
            exact_core_engine::HostCommand::OpenUrl(url) => Some(url),
            _ => None,
        }));
    }

    /// Current publication flight state (`LLP 1247.000` D1).
    #[inline]
    pub fn flight_state(&self) -> FlightState {
        self.flight
    }

    /// Monotonic publication sequence of the currently in-flight delta (`0` when `Idle`).
    #[inline]
    pub fn in_flight_seq(&self) -> u64 {
        self.flight.seq()
    }

    /// True when a delta is currently in flight or a whole/theme/dialog refresh is queued behind it.
    #[inline]
    pub fn has_pending_revision(&self) -> bool {
        #[cfg(all(exact_native, exact_dialogs))]
        let dialog_pending =
            self.dialogs.pending_tail_sync || !self.dialogs.deferred_invokers.is_empty();
        #[cfg(not(all(exact_native, exact_dialogs)))]
        let dialog_pending = false;
        self.flight.is_in_flight()
            || self.pending_theme_refresh
            || self.need_whole_delta
            || dialog_pending
    }

    /// Invalidate incremental wire-encoder caches so the next delta must start clean (`LLP 1247.000` D2).
    pub(crate) fn invalidate_encoder_caches(&mut self) {
        self.sent_nodes.clear();
        self.sent_children.clear();
        self.sent_inert.clear();
        self.sent_entry_nodes.clear();
        self.cover_roots.clear();
        self.prev_quiet.clear();
        self.gesture_nodes.clear();
        self.prev_gesture_styles.clear();
        #[cfg(all(feature = "tier2-text", exact_tier2_text))]
        {
            self.tier2_delta = crate::tier2_text::Tier2DeltaState::default();
        }
        #[cfg(all(exact_native, exact_video))]
        self.live_videos.clear();
        #[cfg(exact_vectors)]
        self.live_vectors.clear();
        #[cfg(all(exact_native, exact_transforms))]
        self.live_transforms.clear();
        #[cfg(all(exact_native, exact_dialogs))]
        self.dialogs.clear_cache();
        #[cfg(all(exact_native, exact_scene_admission))]
        self.sent_scopes.clear();
        #[cfg(exact_dynamic_colours)]
        self.dynamic_colours.clear_accent_text();
        #[cfg(all(exact_native, exact_native_views))]
        {
            self.live_native_views.clear();
            self.live_native_view_flags.clear();
        }
    }

    /// Acknowledge the currently in-flight delta once Kotlin has applied it on the UI thread (`LLP 1247.000` D1).
    pub fn acknowledge_delta(&mut self, flight_seq: u64, revision: u64, generation: u32) -> bool {
        let FlightState::InFlight {
            flight_seq: live_seq,
            session,
            revision: live_rev,
            generation: live_gen,
            theme_only,
            ..
        } = self.flight
        else {
            return false;
        };
        if (live_seq, live_rev, live_gen) != (flight_seq, revision, generation) {
            return false;
        }
        #[cfg(all(exact_native, exact_dialogs))]
        let mut dialog_commands = Vec::new();
        if !theme_only {
            let ack = Acknowledgement::new(session, revision, generation);
            #[cfg(all(exact_native, exact_dialogs))]
            if self.dialogs.dialog_commands_enabled {
                match exact_engine_api::DialogCommands::acknowledge_dialogs(&mut self.engine, ack) {
                    Ok(cmds) => dialog_commands = cmds,
                    Err(_) => return false,
                }
            } else if self.engine.acknowledge(ack) != Verdict::Accepted {
                return false;
            }
            #[cfg(not(all(exact_native, exact_dialogs)))]
            if self.engine.acknowledge(ack) != Verdict::Accepted {
                return false;
            }
            #[cfg(exact_android_open_url)]
            self.queue_urls(Some(ack));
        }
        self.flight = FlightState::Idle;
        self.need_whole_delta = false;
        #[cfg(all(exact_native, exact_dialogs))]
        if !theme_only {
            if !dialog_commands.is_empty() {
                let _ = self.apply_dialog_commands(&dialog_commands);
            }
            if !self.dialogs.deferred_invokers.is_empty() {
                let now_ms = self.dialogs.last_now_ms;
                self.flush_deferred_invokers(now_ms);
            }
        }
        true
    }

    /// Refuse the currently in-flight delta after a UI decode/apply failure, invalidating
    /// incremental encoder caches and requesting a whole snapshot from `CoreEngine` (`LLP 1247.000` D2).
    pub fn refuse_delta(&mut self, flight_seq: u64, revision: u64, generation: u32) -> bool {
        let FlightState::InFlight {
            flight_seq: live_seq,
            session,
            revision: live_rev,
            generation: live_gen,
            theme_only,
            ..
        } = self.flight
        else {
            return false;
        };
        if (live_seq, live_rev, live_gen) != (flight_seq, revision, generation) {
            return false;
        }
        let skip_reset = self.seed_skip_encoder_reset_on_refuse;
        if !skip_reset {
            self.invalidate_encoder_caches();
        }
        if !theme_only {
            let ack = Acknowledgement::new(session, revision, generation);
            if self.engine.refuse(ack) != Verdict::Accepted {
                return false;
            }
            self.need_whole_delta = !skip_reset;
        } else {
            self.pending_theme_refresh = true;
        }
        self.flight = FlightState::Idle;
        true
    }

    /// Acknowledge whatever publication is currently in flight (test convenience helper).
    pub fn acknowledge_in_flight(&mut self) -> bool {
        match self.flight {
            FlightState::Idle => false,
            FlightState::InFlight {
                flight_seq,
                revision,
                generation,
                ..
            } => self.acknowledge_delta(flight_seq, revision, generation),
        }
    }

    /// Take the next pending scene revision, apply it to Rust's snapshot, and encode the
    /// incremental binary delta for Android's HWUI canvas renderer.
    ///
    /// At most one publication stays in flight at a time (`LLP 1247.000` D1); intermediate engine
    /// mutations coalesce inside `CoreEngine` until Kotlin calls [`Session::acknowledge_delta`] or
    /// [`Session::refuse_delta`].
    pub fn take_delta(&mut self) -> Option<&[u8]> {
        if self.flight.is_in_flight() {
            return None;
        }
        let rev = {
            let mut chosen = None;
            for _attempt in 0..2 {
                match self.engine.take_revision() {
                    Ok(Some(rev)) => {
                        #[cfg(not(exact_dynamic_colours))]
                        {
                            #[cfg(not(exact_no_scene_colours))]
                            let has_colour_roles = !rev.colour_roles.is_empty();
                            #[cfg(exact_no_scene_colours)]
                            let has_colour_roles = false;
                            #[cfg(exact_canvas_images)]
                            let has_symbol_ink = rev.imagery.iter().any(|s| s.symbol_ink != 0);
                            #[cfg(not(exact_canvas_images))]
                            let has_symbol_ink = false;
                            if has_colour_roles || has_symbol_ink {
                                self.error =
                                    "scene emitted colour roles without --cfg exact_dynamic_colours"
                                        .into();
                                let ack = Acknowledgement::new(
                                    rev.header.session,
                                    rev.header.revision,
                                    rev.header.generation,
                                );
                                let _ = self.engine.refuse(ack);
                                return None;
                            }
                        }
                        if let Err(err) = self.snapshot.apply(&rev) {
                            self.error = err;
                            let ack = Acknowledgement::new(
                                rev.header.session,
                                rev.header.revision,
                                rev.header.generation,
                            );
                            let _ = self.engine.refuse(ack);
                            self.invalidate_encoder_caches();
                            self.need_whole_delta = true;
                            continue;
                        }
                        #[cfg(any(exact_back_fence, not(target_os = "android")))]
                        if !self.snapshot.entries().is_empty() {
                            self.snapshot_back_top = self.engine.back_top_visit();
                            self.snapshot_back_popped = self.engine.back_popped_visits();
                            self.snapshot_col_rects = self.column_rects();
                            #[cfg(not(exact_native))]
                            {
                                self.snapshot_selected_orders = self.engine.selected_tab_orders();
                            }
                            #[cfg(exact_native)]
                            {
                                self.snapshot_back_guarded = self.engine.back_top_is_guarded();
                            }
                        } else {
                            self.snapshot_back_top = None;
                            self.snapshot_back_popped.clear();
                            self.snapshot_col_rects.clear();
                            #[cfg(not(exact_native))]
                            {
                                self.snapshot_selected_orders = None;
                            }
                            #[cfg(exact_native)]
                            {
                                self.snapshot_back_guarded = false;
                            }
                        }
                        #[cfg(all(exact_native, exact_hrefs))]
                        {
                            self.snapshot_auth_epoch = self.engine.seen_auth_epoch();
                        }
                        chosen = Some(rev);
                        break;
                    }
                    Ok(None) => {
                        #[cfg(exact_android_open_url)]
                        self.queue_urls(None);
                        break;
                    }
                    Err(err) => {
                        self.error = err;
                        return None;
                    }
                }
            }
            chosen
        };
        let Some(rev) = rev else {
            if (self.pending_theme_refresh || self.need_whole_delta) && !self.roots.is_empty() {
                self.pending_theme_refresh = false;
                let hdr = self.snapshot.header;
                self.encode_whole_from_snapshot(hdr.revision, hdr.generation);
                self.loan(true, true);
                return Some(&self.delta_buf);
            }
            #[cfg(all(exact_native, exact_dialogs))]
            if (!self.dialogs.deferred_invokers.is_empty() || self.dialogs.pending_tail_sync)
                && !self.roots.is_empty()
            {
                if !self.dialogs.deferred_invokers.is_empty() {
                    let now_ms = self.dialogs.last_now_ms;
                    self.flush_deferred_invokers(now_ms);
                }
                if self.dialogs.pending_tail_sync {
                    let hdr = self.snapshot.header;
                    self.encode_dialog_tail_only(hdr.revision, hdr.generation);
                    self.loan(false, true);
                    return Some(&self.delta_buf);
                }
            }
            return None;
        };
        let renewed = self.engine_mut().take_renewed_views();
        #[cfg(all(exact_native, exact_dialogs))]
        {
            let (_retired, changed) = self.dialogs.reconcile(&self.snapshot);
            if changed {
                self.sync_presented_dialogs_to_engine();
            }
            if !self.dialogs.dialog_commands_enabled && !self.dialogs.deferred_invokers.is_empty() {
                let now_ms = self.dialogs.last_now_ms;
                self.flush_deferred_invokers(now_ms);
            }
        }
        let force_whole = self.pending_theme_refresh || self.need_whole_delta;
        self.pending_theme_refresh = false;
        let whole = rev.header.whole != 0 || force_whole;
        self.encode_delta(&rev, &renewed, force_whole);
        if self.seed_eager_ack {
            let ack = Acknowledgement::new(
                rev.header.session,
                rev.header.revision,
                rev.header.generation,
            );
            let _ = self.engine.acknowledge(ack);
            self.need_whole_delta = false;
        } else {
            self.loan(whole, false);
        }
        Some(&self.delta_buf)
    }

    fn loan(&mut self, whole: bool, theme_only: bool) {
        let hdr = self.snapshot.header;
        self.next_flight_seq += 1;
        self.flight = FlightState::InFlight {
            flight_seq: self.next_flight_seq,
            session: hdr.session,
            revision: hdr.revision,
            generation: hdr.generation,
            whole,
            theme_only,
        };
    }

    /// Take the next pending delta AND immediately acknowledge it (hostless test helper).
    pub fn take_and_acknowledge_delta(&mut self) -> Option<Vec<u8>> {
        let bytes = self.take_delta()?.to_vec();
        let _ = self.acknowledge_in_flight();
        Some(bytes)
    }

    #[doc(hidden)]
    pub fn set_seed_eager_ack_for_test(&mut self, eager: bool) {
        self.seed_eager_ack = eager;
    }

    #[doc(hidden)]
    pub fn set_seed_skip_encoder_reset_on_refuse_for_test(&mut self, skip: bool) {
        self.seed_skip_encoder_reset_on_refuse = skip;
    }
}
