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
    fn publication(self) -> Option<(u64, Acknowledgement, bool)> {
        match self {
            Self::Idle => None,
            Self::InFlight {
                flight_seq,
                session,
                revision,
                generation,
                theme_only,
                ..
            } => {
                let ack = Acknowledgement::new(session, revision, generation);
                Some((flight_seq, ack, theme_only))
            }
        }
    }

    fn matching(self, key: (u64, u64, u32)) -> Option<(Acknowledgement, bool)> {
        let (seq, ack, theme_only) = self.publication()?;
        ((seq, ack.revision, ack.generation) == key).then_some((ack, theme_only))
    }

    #[inline]
    pub fn is_in_flight(self) -> bool {
        !matches!(self, Self::Idle)
    }

    #[inline]
    pub fn seq(self) -> u64 {
        self.publication().map_or(0, |(seq, _, _)| seq)
    }
}

impl Session {
    #[cfg(any(exact_android_open_url, exact_list_reveals, exact_field_commands))]
    fn queue_commands(&mut self, shown: Option<Acknowledgement>) {
        use exact_core_engine::HostCommand::*;
        let commands = match shown {
            Some(ack) => self.engine.take_acknowledged_host_commands(ack),
            None => self.engine.take_host_commands(),
        };
        #[cfg(exact_android_open_url)]
        {
            let epoch = self.engine.seen_auth_epoch();
            if self.open_urls.0 != epoch {
                self.open_urls = (epoch, Vec::new());
            }
        }
        for command in commands {
            match command {
                #[cfg(exact_android_open_url)]
                OpenUrl(url) => self.open_urls.1.push(url),
                #[cfg(exact_list_reveals)]
                Reveal(..) | RevealInsets(..) => self.host_commands.push(command),
                #[cfg(exact_field_commands)]
                Focus(_) | Blur => self.host_commands.push(command),
                _ => {}
            }
        }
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
        if self.dialogs.pending_tail_sync || !self.dialogs.deferred_invokers.is_empty() {
            return true;
        }
        #[cfg(any(exact_list_reveals, exact_field_commands))]
        if !self.host_commands.is_empty() {
            return true;
        }
        self.flight.is_in_flight() || self.pending_theme_refresh || self.need_whole_delta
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
        #[cfg(all(exact_native, exact_gradients))]
        self.gradient_schemes.clear();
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
    pub fn acknowledge_delta(&mut self, seq: u64, revision: u64, generation: u32) -> bool {
        let Some((ack, theme_only)) = self.flight.matching((seq, revision, generation)) else {
            return false;
        };
        #[cfg(all(exact_native, exact_dialogs))]
        let mut dialog_commands = Vec::new();
        if !theme_only {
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
            #[cfg(any(exact_android_open_url, exact_list_reveals, exact_field_commands))]
            self.queue_commands(Some(ack));
        }
        self.flight = FlightState::Idle;
        self.need_whole_delta = false;
        #[cfg(all(exact_native, exact_dialogs))]
        if !theme_only {
            if !dialog_commands.is_empty() {
                let _ = self.apply_dialog_commands(&dialog_commands);
            }
            self.flush_deferred_invokers(self.dialogs.last_now_ms);
        }
        true
    }

    /// Refuse the currently in-flight delta after a UI decode/apply failure, invalidating
    /// incremental encoder caches and requesting a whole snapshot from `CoreEngine` (`LLP 1247.000` D2).
    pub fn refuse_delta(&mut self, seq: u64, revision: u64, generation: u32) -> bool {
        let Some((ack, theme_only)) = self.flight.matching((seq, revision, generation)) else {
            return false;
        };
        let skip_reset = self.seed_skip_encoder_reset_on_refuse;
        if !skip_reset {
            self.invalidate_encoder_caches();
        }
        if !theme_only {
            if self.engine.refuse(ack) != Verdict::Accepted {
                return false;
            }
            #[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
            self.host_commands.clear();
            self.need_whole_delta = !skip_reset;
        } else {
            self.pending_theme_refresh = true;
        }
        self.flight = FlightState::Idle;
        true
    }

    /// Acknowledge whatever publication is currently in flight (test convenience helper).
    pub fn acknowledge_in_flight(&mut self) -> bool {
        self.flight
            .publication()
            .is_some_and(|(seq, ack, _)| self.acknowledge_delta(seq, ack.revision, ack.generation))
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
        // Deliver the accepted scene's commands with its dialog stack before
        // another revision can replace their targets.
        #[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
        if !self.host_commands.is_empty() {
            let h = self.snapshot.header;
            self.encode_tail_only(h.revision, h.generation);
            self.loan(false, true);
            return Some(&self.delta_buf);
        }
        let rev = {
            let mut chosen = None;
            for _attempt in 0..2 {
                match self.engine.take_revision() {
                    Ok(Some(rev)) => {
                        let h = rev.header;
                        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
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
                                let _ = self.engine.refuse(ack);
                                return None;
                            }
                        }
                        if let Err(err) = self.snapshot.apply(&rev) {
                            self.error = err;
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
                        chosen = Some((rev, ack));
                        break;
                    }
                    Ok(None) => {
                        #[cfg(any(
                            exact_android_open_url,
                            exact_list_reveals,
                            exact_field_commands
                        ))]
                        self.queue_commands(None);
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
        let Some((rev, ack)) = rev else {
            let hdr = self.snapshot.header;
            if self.roots.is_empty() {
                return None;
            }
            #[cfg(all(exact_native, exact_dialogs))]
            self.flush_deferred_invokers(self.dialogs.last_now_ms);
            let whole = self.pending_theme_refresh || self.need_whole_delta;
            if whole {
                self.pending_theme_refresh = false;
                self.encode_whole_from_snapshot(hdr.revision, hdr.generation);
            } else {
                if !self.has_pending_revision() {
                    return None;
                }
                self.encode_tail_only(hdr.revision, hdr.generation);
            }
            self.loan(whole, true);
            return Some(&self.delta_buf);
        };
        #[cfg(any(exact_list_reveals, exact_field_commands))]
        self.engine
            .take_scene_commands(ack, &mut self.host_commands);
        let renewed = self.engine_mut().take_renewed_views();
        #[cfg(all(exact_native, exact_dialogs))]
        {
            let (_retired, changed) = self.dialogs.reconcile(&self.snapshot);
            if changed {
                self.sync_presented_dialogs_to_engine();
            }
            if !self.dialogs.dialog_commands_enabled && !self.dialogs.deferred_invokers.is_empty() {
                self.flush_deferred_invokers(self.dialogs.last_now_ms);
            }
        }
        let force_whole = self.pending_theme_refresh || self.need_whole_delta;
        self.pending_theme_refresh = false;
        let whole = rev.header.whole != 0 || force_whole;
        #[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
        let held = (self.engine.has_in_flight_dialog_commands()
            || !self.dialogs.deferred_invokers.is_empty())
        .then(|| std::mem::take(&mut self.host_commands));
        self.encode_delta(&rev, &renewed, force_whole);
        #[cfg(all(exact_native, exact_dialogs, exact_field_commands))]
        if let Some(commands) = held {
            self.host_commands = commands;
        }
        if self.seed_eager_ack {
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
