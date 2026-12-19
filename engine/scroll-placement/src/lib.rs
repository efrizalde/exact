//! The owner of a windowed list's scroll placement (LLP 1172.002.001).
//!
//! Core keeps one [`Planner`] per mounted list. It decides whether the
//! viewport opens or stays at the list's end, or keeps the first visible
//! surviving key where it was, and holds the outstanding [`Request`]. The
//! scene publishes it with the list's node and that node's generation, which
//! a reused node advances. A host applies a request after layout, at most once
//! per sequence of a node generation, and acknowledges it with the offset it
//! observed. The request stays outstanding until then, so a host that skips,
//! retries or drops a snapshot converges on the same viewport.
//!
//! Offsets are logical points from the start of the host's scroll range, so
//! a host converts them to its content and adjusted insets alone. A directed
//! reveal keeps its own command path and supersedes this one for its turn.
#![no_std]

/// The literal `scroll-start` value of a windowed list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub start: Start,
    /// `scrollFollowEnd`: stay at the end across edits while the reader is there.
    pub follow_end: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Payload {
    /// Place the viewport at the measured end of the scroll range.
    End,
    /// Move the viewport by `total` less what the host already applied for
    /// `run`. `total` is the signed displacement since the run began.
    Delta { run: u32, total: f64 },
}

/// The outstanding placement of one list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Request {
    /// Strictly increasing within a mount, from 1.
    pub sequence: u32,
    /// The host input epoch core had observed when it issued the row. A host
    /// cancels an `End` from an earlier epoch: a gesture began since.
    pub input_epoch: u32,
    pub payload: Payload,
}

/// What a core turn left: the facts end placement depends on, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub count: usize,
    /// The rows' total block extent with the list's block padding.
    pub extent: f64,
    pub viewport: f64,
    /// Block start and end padding.
    pub insets: [f64; 2],
    /// Whether every row of the end window has a measured extent. An empty
    /// list is measured.
    pub end_measured: bool,
}

impl Geometry {
    fn moved(&self, other: &Self) -> bool {
        self.count != other.count
            || self.extent != other.extent
            || self.viewport != other.viewport
            || self.insets != other.insets
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub geometry: Geometry,
    /// How far the first visible surviving key moved in content coordinates,
    /// estimate corrections included. Zero when no key survived or none moved.
    pub displacement: f64,
    /// The turn revealed a row through the directed command path.
    pub reveal: bool,
}

/// Why a host reported its position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// A drag, its deceleration, a wheel or a key moved the viewport.
    User,
    /// A directed reveal finished.
    Directed,
    /// The host applied a row. An echo never starts a placement.
    Placement,
    /// The host's range changed under a still viewport: an inset, its bounds
    /// or a clamp.
    Layout,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    /// Advanced by the host when a gesture begins.
    pub epoch: u32,
    pub offset: f64,
    pub maximum: f64,
    /// A gesture or its deceleration is moving the viewport.
    pub live: bool,
    pub origin: Origin,
}

/// A host's answer to one row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ack {
    pub sequence: u32,
    pub epoch: u32,
    /// The run and the total the host has applied for it, after this row.
    pub run: u32,
    pub applied: f64,
    /// The offset the host observed after applying or cancelling the row.
    pub offset: f64,
    /// The host cancelled an end after a new gesture, a reveal or a move
    /// away, or a displacement whose anchor left the window.
    pub cancelled: bool,
}

impl Ack {
    /// A reveal or the reader's movement cancelled this gesture's outstanding end.
    pub fn supersedes_end(self, pending: Option<Request>) -> bool {
        self.cancelled
            && pending.is_some_and(|row| {
                row.payload == Payload::End
                    && row.sequence == self.sequence
                    && row.input_epoch == self.epoch
            })
    }

    /// The scene carries the run total as f32. Restore the planner's precision
    /// only for an exact echo of the outstanding row, never for an earlier total.
    pub fn restore_scene_total(mut self, pending: Option<Request>) -> Self {
        let current = pending.filter(|row| row.sequence == self.sequence && !self.cancelled);
        if let Some(Payload::Delta { run, total }) = current.map(|row| row.payload) {
            if self.run == run && self.applied == f64::from(total as f32) {
                self.applied = total;
            }
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Run {
    id: u32,
    total: f64,
    applied: f64,
    /// The host position when the run began: a reader who leaves it by more
    /// than a viewport has left the anchor's window.
    from: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Planner {
    policy: Policy,
    /// Points per physical pixel: the tolerance of the measured end.
    pixel: f64,
    sequence: u32,
    epoch: u32,
    live: bool,
    /// A gesture began and no report has settled it yet.
    touched: bool,
    opened: bool,
    pinned: bool,
    /// End placement waits for a gesture to rest or for the end window's
    /// measured extent.
    end_wanted: bool,
    geometry: Option<Geometry>,
    position: Option<(f64, f64)>,
    run: Option<Run>,
    next_run: u32,
    pending: Option<Request>,
    /// The newest sequence the host answered: an older answer is stale.
    answered: u32,
    retired: bool,
}

impl Planner {
    pub fn new(policy: Policy, pixel: f64) -> Self {
        Self {
            policy,
            pixel,
            sequence: 0,
            epoch: 0,
            live: false,
            touched: false,
            opened: false,
            pinned: false,
            end_wanted: false,
            geometry: None,
            position: None,
            run: None,
            next_run: 1,
            pending: None,
            answered: 0,
            retired: false,
        }
    }

    /// A changed policy samples the old window before an edit. Keep issued
    /// sequences and the host's applied totals until their answers arrive.
    pub fn set_follow_end(&mut self, enabled: bool, gap: Option<f64>) {
        self.policy.follow_end = enabled;
        self.pinned = enabled && gap.is_some_and(|d| d <= self.pixel + 1e-6);
        self.end_wanted &= self.pinned;
    }

    /// The host's points per physical pixel.
    pub fn set_pixel(&mut self, pixel: f64) {
        self.pixel = pixel;
    }

    /// The row to publish, until the host acknowledges it.
    pub fn pending(&self) -> Option<Request> {
        self.pending
    }

    pub fn pinned(&self) -> bool {
        self.pinned
    }

    /// Whether a gesture moves the list, or began and has not settled in a
    /// report: the next report is the reader's.
    pub fn gesture(&self) -> bool {
        self.live || self.touched
    }

    /// An epoch notice can begin a newer gesture or settle the current one. Each issued
    /// sequence advances the applied total at most once.
    pub fn accepts(&self, ack: &Ack) -> bool {
        !self.retired
            && ((ack.sequence == 0 && ack.epoch >= self.epoch)
                || (self.answered < ack.sequence && ack.sequence <= self.sequence))
    }

    /// Whether core should choose the list's window from its end.
    pub fn from_end(&self) -> bool {
        !self.retired
            && (self.pinned
                || self.end_wanted
                || self.policy.start == Start::End && (!self.opened || self.pending_end()))
    }

    /// The displacement published to the host and not yet applied there.
    pub fn unapplied(&self) -> f64 {
        self.run.map_or(0., |run| run.total - run.applied)
    }

    /// A host offset in core's frame, which already holds every published
    /// displacement.
    pub fn observed(&self, host_offset: f64) -> f64 {
        host_offset + self.unapplied()
    }

    pub fn turn(&mut self, turn: Turn) -> Option<Request> {
        if self.retired {
            return None;
        }
        let geometry = turn.geometry;
        let previous = self.geometry.replace(geometry);
        if turn.reveal {
            self.supersede();
            self.opened = true;
            self.pinned = false;
            return None;
        }
        // A measured page that fits, even an empty one, needs no report to pin the end.
        let fits = geometry.end_measured && geometry.extent <= geometry.viewport + self.pixel;
        self.pinned |= self.policy.follow_end && fits;
        if !self.opened {
            let end = self.policy.start == Start::End;
            if geometry.count == 0 || (end && !geometry.end_measured) {
                return None;
            }
            self.opened = true;
            self.pinned |= self.policy.follow_end && end;
            self.end_wanted = end || self.pinned;
            return self.publish_end(false);
        }
        if self.from_end() {
            self.end_wanted |= previous.is_none_or(|prior| prior.moved(&geometry));
            return self.publish_end(false);
        }
        if turn.displacement == 0. {
            return None;
        }
        let run = self.run.get_or_insert_with(|| {
            let id = self.next_run;
            self.next_run = id.wrapping_add(1).max(1);
            Run {
                id,
                total: 0.,
                applied: 0.,
                from: self.position.map(|(offset, _)| offset),
            }
        });
        run.total += turn.displacement;
        let run = *run;
        Some(self.issue(Payload::Delta {
            run: run.id,
            total: run.total,
        }))
    }

    pub fn report(&mut self, report: Report) -> Option<Request> {
        if self.retired {
            return None;
        }
        // Within a physical pixel of the end, allowing for its rounding in points.
        let near = report.maximum - report.offset <= self.pixel + 1e-6;
        let previous = self.position.replace((report.offset, report.maximum));
        self.epoch = self.epoch.max(report.epoch);
        self.live = report.live;
        self.touched &= report.live;
        match report.origin {
            Origin::User => {
                // A reader who moved away from the end leaves it; one whose rows
                // grew under a still finger keeps it.
                let moved =
                    previous.is_none_or(|(offset, _)| (report.offset - offset).abs() > 1e-6);
                if near || moved {
                    self.pinned = self.policy.follow_end && near;
                }
            }
            Origin::Directed => self.pinned = self.policy.follow_end && near,
            Origin::Placement => {}
            Origin::Layout => {
                let changed = previous.is_some_and(|(_, maximum)| maximum != report.maximum);
                self.end_wanted |= self.pinned && changed;
            }
        }
        let viewport = self.geometry.map_or(0., |g| g.viewport);
        let left = |run: &Run| {
            run.from
                .is_some_and(|from| (report.offset - from).abs() > viewport)
        };
        if report.origin == Origin::User && !report.live && self.run.as_ref().is_some_and(left) {
            // The deferred anchor left the window with the reader.
            self.run = None;
            if self.pending.is_some_and(|row| row.payload != Payload::End) {
                self.pending = None;
            }
        }
        if !self.pinned && matches!(report.origin, Origin::User | Origin::Directed) {
            // The reader left the end: an initial or deferred end request lapses.
            self.end_wanted = false;
            if self.pending_end() {
                self.pending = None;
            }
        }
        self.publish_end(false)
    }

    /// Record a host's answer. Only the outstanding sequence retires; a late
    /// answer still records what the host applied for its run, and one older
    /// than an answer already recorded changes nothing. Sequence 0 reports the
    /// input epoch: a newer one begins a gesture, the same one ends it.
    pub fn acknowledge(&mut self, ack: Ack) -> Option<Request> {
        if !self.accepts(&ack) {
            return None;
        }
        if ack.sequence == 0 {
            self.live = ack.epoch > self.epoch;
            self.touched |= self.live;
            self.epoch = ack.epoch;
            return self.publish_end(false);
        }
        self.epoch = self.epoch.max(ack.epoch);
        self.answered = ack.sequence;
        let revealed = ack.supersedes_end(self.pending);
        if !ack.cancelled || revealed {
            // The answer observed where the reader now is.
            self.position = Some((ack.offset, self.position.map_or(ack.offset, |p| p.1)));
        }
        if let Some(run) = self.run.as_mut().filter(|run| run.id == ack.run) {
            run.applied = ack.applied;
        }
        let row = self.pending.take_if(|row| row.sequence == ack.sequence)?;
        if let Payload::Delta { run, total } = row.payload {
            let settled = ack.cancelled || (ack.run == run && ack.applied == total);
            if settled && self.run.is_some_and(|current| current.id == run) {
                self.run = None;
            }
        } else if revealed {
            self.pinned = false;
            self.end_wanted = false;
        } else if ack.cancelled && self.pinned {
            self.end_wanted = true;
            return self.publish_end(false);
        }
        None
    }

    /// The list unmounted: retire its identity and every outstanding request.
    pub fn retire(&mut self) {
        self.supersede();
        self.retired = true;
    }

    fn pending_end(&self) -> bool {
        self.pending.is_some_and(|row| row.payload == Payload::End)
    }

    fn supersede(&mut self) {
        self.pending = None;
        self.run = None;
        self.end_wanted = false;
    }

    pub fn measured_end_wanted(&self) -> bool {
        self.end_wanted && self.geometry.is_some_and(|g| g.end_measured)
    }

    /// A host resolving a reveal can take the measured end early and defer it locally.
    pub fn publish_end(&mut self, allow_live: bool) -> Option<Request> {
        if (self.live && !allow_live) || !self.measured_end_wanted() {
            return None;
        }
        self.end_wanted = false;
        self.run = None;
        Some(self.issue(Payload::End))
    }

    fn issue(&mut self, payload: Payload) -> Request {
        self.sequence += 1;
        let row = Request {
            sequence: self.sequence,
            input_epoch: self.epoch,
            payload,
        };
        self.pending = Some(row);
        row
    }
}
