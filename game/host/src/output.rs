//! Session-owned stream lifecycle for Android and Linux (LLP 1227 D3).
//! The host polls on its control thread, never on the audio callback.
use crate::{AudioPull, MobileAudioStream, Refusal, PAUSE_OS_AUDIO};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Initial retry backoff after a stream open or start refusal.
pub const INITIAL_AUDIO_BACKOFF: Duration = Duration::from_millis(100);
/// Maximum capped retry backoff for persistent device/route errors.
pub const MAX_AUDIO_BACKOFF: Duration = Duration::from_secs(2);

type StreamOpener = Box<
    dyn FnMut(Arc<dyn AudioPull>) -> Result<Option<Box<dyn MobileAudioStream>>, Refusal> + Send,
>;

/// Session-owned controller bridging one sounding world's [`AudioPull`] to a
/// platform output stream.
pub struct MobileAudioController {
    pull: Arc<dyn AudioPull>,
    open: StreamOpener,
    stream: Option<Box<dyn MobileAudioStream>>,
    foreground: bool,
    started: bool,
    stopped: bool,
    disabled: bool,
    retry_after: Option<Instant>,
    backoff: Duration,
    reconnects: u64,
    open_failures: u64,
}

impl MobileAudioController {
    /// Creates a controller for a sounding world. No OS audio stream is opened
    /// until [`Self::set_foreground`] becomes `true` and [`Self::poll`] runs.
    pub fn new(
        pull: Arc<dyn AudioPull>,
        open: impl FnMut(Arc<dyn AudioPull>) -> Result<Option<Box<dyn MobileAudioStream>>, Refusal>
            + Send
            + 'static,
    ) -> Self {
        Self {
            pull,
            open: Box::new(open),
            stream: None,
            foreground: false,
            started: false,
            stopped: false,
            disabled: false,
            retry_after: None,
            backoff: INITIAL_AUDIO_BACKOFF,
            reconnects: 0,
            open_failures: 0,
        }
    }

    /// Updates whether the host surface is active in the foreground.
    pub fn set_foreground(&mut self, foreground: bool) {
        if self.stopped || self.foreground == foreground {
            return;
        }
        self.foreground = foreground;
        if foreground {
            if let Some(stream) = self.stream.as_mut() {
                if !stream.is_disconnected() && !self.started {
                    self.pull.set_pause_bit(PAUSE_OS_AUDIO, false);
                    if stream.request_start().is_ok() {
                        self.started = true;
                    } else {
                        self.close_stream();
                    }
                }
            }
        } else {
            self.pull.set_pause_bit(PAUSE_OS_AUDIO, true);
            if let Some(stream) = self.stream.as_mut() {
                if self.started {
                    let _ = stream.request_pause();
                    self.started = false;
                }
            }
        }
    }

    /// Drives off-callback disconnect recovery, open retries, and startup using
    /// the current wall clock (`Instant::now()`).
    pub fn poll(&mut self) {
        self.poll_at(Instant::now());
    }

    /// Deterministic clock-injected poll for hostless unit/integration tests.
    pub fn poll_at(&mut self, now: Instant) {
        if self.stopped || self.disabled {
            return;
        }
        if let Some(stream) = self.stream.as_ref() {
            if stream.is_disconnected() {
                self.close_stream();
                self.reconnects = self.reconnects.saturating_add(1);
                self.retry_after = None;
                self.backoff = INITIAL_AUDIO_BACKOFF;
            }
        }
        if !self.foreground || self.stream.is_some() {
            return;
        }
        if self.retry_after.is_some_and(|until| now < until) {
            return;
        }
        match (self.open)(Arc::clone(&self.pull)) {
            Ok(Some(mut stream)) => {
                let rate = stream.sample_rate_hz();
                if self.pull.configure(rate).is_err() {
                    let _ = stream.request_stop();
                    drop(stream);
                    self.record_open_failure(now);
                    return;
                }
                self.pull.set_pause_bit(PAUSE_OS_AUDIO, false);
                if stream.request_start().is_err() {
                    let _ = stream.request_stop();
                    drop(stream);
                    self.pull.set_pause_bit(PAUSE_OS_AUDIO, true);
                    self.record_open_failure(now);
                    return;
                }
                self.stream = Some(stream);
                self.started = true;
                self.retry_after = None;
                self.backoff = INITIAL_AUDIO_BACKOFF;
            }
            Ok(None) => {
                // Host supplies no OS audio stream; stay cleanly silent without spinning.
                self.disabled = true;
            }
            Err(_) => {
                self.record_open_failure(now);
            }
        }
    }

    /// Returns the remaining delay until the next retry attempt when waiting on
    /// backoff while foregrounded, so `Pump` wakes promptly even at rest.
    pub fn next_retry_delay(&self) -> Option<Duration> {
        self.next_retry_delay_at(Instant::now())
    }

    /// Deterministic remaining retry delay relative to `now`.
    pub fn next_retry_delay_at(&self, now: Instant) -> Option<Duration> {
        if self.stopped || self.disabled || !self.foreground || self.stream.is_some() {
            return None;
        }
        let until = self.retry_after?;
        Some(until.saturating_duration_since(now))
    }

    /// Permanently stops and closes any open audio stream.
    pub fn stop(&mut self) {
        self.stopped = true;
        self.foreground = false;
        self.close_stream();
    }

    pub fn is_open(&self) -> bool {
        self.stream.is_some()
    }

    pub fn is_started(&self) -> bool {
        self.started
    }

    pub fn is_foreground(&self) -> bool {
        self.foreground
    }

    pub fn sample_rate_hz(&self) -> u32 {
        self.stream.as_ref().map_or(0, |s| s.sample_rate_hz())
    }

    pub fn reconnects(&self) -> u64 {
        self.reconnects
    }

    pub fn open_failures(&self) -> u64 {
        self.open_failures
    }

    fn record_open_failure(&mut self, now: Instant) {
        self.open_failures = self.open_failures.saturating_add(1);
        self.retry_after = Some(now + self.backoff);
        self.backoff = self.backoff.saturating_mul(2).min(MAX_AUDIO_BACKOFF);
    }

    fn close_stream(&mut self) {
        self.pull.set_pause_bit(PAUSE_OS_AUDIO, true);
        if let Some(mut stream) = self.stream.take() {
            let _ = stream.request_stop();
            drop(stream);
        }
        self.started = false;
    }
}

impl Drop for MobileAudioController {
    fn drop(&mut self) {
        self.stop();
    }
}
