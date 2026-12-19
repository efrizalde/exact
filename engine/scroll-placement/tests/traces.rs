//! Deterministic traces of LLP 1172.002.001: core's planner against the UIKit
//! consumer. Each trace returns its first violated expectation, so a seeded
//! consumer defect is shown refused by the same trace that passes without it.
mod uikit;

use exact_scroll_placement::{
    Ack, Geometry, Origin, Payload, Planner, Policy, Report, Request, Start, Turn,
};
use uikit::{Identity, Mutant, Uikit};

/// A 3x display.
const PIXEL: f64 = 1. / 3.;
const BOUNDS: f64 = 600.;
/// A navigation bar above and the home indicator below.
const INSET: [f64; 2] = [100., 34.];

macro_rules! ensure {
    ($condition:expr, $($message:tt)+) => {
        if !$condition {
            return Err(format!($($message)+));
        }
    };
}

type Checked = Result<(), String>;

const LIST: Identity = Identity {
    node: 7,
    generation: 1,
};

fn policy(start: Start, follow_end: bool) -> Policy {
    Policy { start, follow_end }
}

struct Trace {
    list: Identity,
    core: Planner,
    host: Uikit,
    geometry: Geometry,
}

impl Trace {
    fn new(policy: Policy, mutant: Mutant) -> Self {
        Self {
            list: LIST,
            core: Planner::new(policy, PIXEL),
            host: Uikit::new(BOUNDS, INSET, mutant),
            geometry: Geometry {
                count: 0,
                extent: 0.,
                viewport: BOUNDS,
                insets: [0.; 2],
                end_measured: true,
            },
        }
    }

    /// A core turn that leaves `count` rows over `extent` points and moves
    /// the first visible surviving key by `displacement`.
    fn edit(
        &mut self,
        count: usize,
        extent: f64,
        measured: bool,
        displacement: f64,
    ) -> Option<Request> {
        self.geometry.count = count;
        self.geometry.extent = extent;
        self.geometry.end_measured = measured;
        self.core.turn(Turn {
            geometry: self.geometry,
            displacement,
            reveal: false,
        })
    }

    /// The host lays out a snapshot carrying `row` and answers it. Returns
    /// the writes it made.
    fn layout(&mut self, row: Option<Request>) -> Result<u32, String> {
        self.host.content = self.geometry.extent;
        let before = self.host.writes;
        if let Some(ack) = self.host.layout(self.list, row) {
            let ack = ack.restore_scene_total(self.core.pending());
            self.core.acknowledge(ack);
            if self.host.writes != before {
                let echo = self.core.report(self.host.report(Origin::Placement));
                ensure!(echo.is_none(), "a placement echo started {echo:?}");
            }
        }
        Ok(self.host.writes - before)
    }

    /// The host lays out the latest published snapshot.
    fn frame(&mut self) -> Result<u32, String> {
        self.layout(self.core.pending())
    }

    fn user(&mut self, report: Report) -> Option<Request> {
        self.core.report(report)
    }

    /// The host's input epoch: a newer one begins a gesture, the same one ends it.
    fn notice(&mut self) -> Option<Request> {
        self.core.acknowledge(Ack {
            sequence: 0,
            epoch: self.host.epoch,
            run: 0,
            applied: 0.,
            offset: self.host.report(Origin::User).offset,
            cancelled: false,
        })
    }

    fn at_end(&self) -> Checked {
        let (y, end) = (self.host.y, self.host.end());
        ensure!(
            end - y <= PIXEL && y - end <= PIXEL,
            "offset {y} is not at the end {end}"
        );
        Ok(())
    }

    fn quiet(&mut self) -> Checked {
        for _ in 0..3 {
            let writes = self.frame()?;
            ensure!(writes == 0, "a quiet frame wrote {writes} offsets");
        }
        ensure!(
            self.core.pending().is_none(),
            "a settled list still publishes a row"
        );
        Ok(())
    }

    /// Open a following list of 30 rows at its end.
    fn opened(mutant: Mutant) -> Result<Self, String> {
        let mut trace = Self::new(policy(Start::End, true), mutant);
        trace.edit(30, 1200., true, 0.);
        trace.frame()?;
        trace.at_end()?;
        Ok(trace)
    }

    /// A list of 100 rows that opened at its start, read from y = 1000.
    fn reading(mutant: Mutant) -> Result<Self, String> {
        let mut trace = Self::new(policy(Start::Start, false), mutant);
        ensure!(
            trace.edit(100, 4000., true, 0.).is_none(),
            "a start list placed itself"
        );
        trace.frame()?;
        trace.host.begin_drag();
        let report = trace.host.drag(1100.);
        trace.user(report);
        let report = trace.host.rest();
        trace.user(report);
        ensure!(
            trace.host.y == 1000.,
            "the drag left the reader at {}",
            trace.host.y
        );
        Ok(trace)
    }
}

fn first_fill(mutant: Mutant) -> Checked {
    let mut trace = Trace::new(policy(Start::End, true), mutant);
    ensure!(
        trace.edit(0, 0., true, 0.).is_none(),
        "an empty mount placed its end"
    );
    ensure!(
        trace.core.from_end(),
        "an end list does not window from its end"
    );
    trace.frame()?;
    let row = trace.edit(30, 1200., false, 0.);
    ensure!(
        row.is_none(),
        "end placement did not wait for measurement: {row:?}"
    );
    let row = trace.edit(30, 1200., true, 0.);
    ensure!(
        matches!(
            row,
            Some(Request {
                sequence: 1,
                payload: Payload::End,
                ..
            })
        ),
        "the first measured page published {row:?}"
    );
    let writes = trace.frame()?;
    ensure!(writes == 1, "the first fill wrote {writes} offsets");
    trace.at_end()?;
    ensure!(trace.core.pinned(), "a following list opened unpinned");
    trace.quiet()
}

fn short_page(mutant: Mutant) -> Checked {
    let mut trace = Trace::new(policy(Start::End, false), mutant);
    trace.edit(5, 200., true, 0.);
    let writes = trace.frame()?;
    ensure!(
        writes == 0,
        "a page shorter than the viewport moved it {writes} times"
    );
    ensure!(
        trace.host.y == -INSET[0],
        "a short page left y at {}",
        trace.host.y
    );
    // Start alone makes no promise about later appends.
    let row = trace.edit(40, 1600., true, 0.);
    ensure!(row.is_none(), "an unfollowed append published {row:?}");
    trace.frame()?;
    ensure!(
        trace.host.y == -INSET[0],
        "an unfollowed append moved y to {}",
        trace.host.y
    );
    trace.quiet()
}

/// A following list that opens at its start pins only when its measured
/// first page fits, and then follows the first overflow.
fn start_pin(mutant: Mutant) -> Checked {
    let mut trace = Trace::new(policy(Start::Start, true), mutant);
    trace.edit(10, 400., false, 0.);
    ensure!(
        trace.edit(10, 700., true, 0.).is_none(),
        "an overflowing first page moved"
    );
    ensure!(
        !trace.core.pinned(),
        "an overflowing first page pinned the list"
    );
    trace.edit(11, 740., true, 0.);
    trace.frame()?;
    ensure!(
        trace.host.y == -INSET[0],
        "an unpinned start list moved to {}",
        trace.host.y
    );
    // A reader who reports the end before the first measured page keeps the pin.
    let mut trace = Trace::new(policy(Start::Start, true), mutant);
    trace.edit(30, 1200., false, 0.);
    trace.frame()?;
    trace.host.begin_drag();
    let report = trace.host.drag(1000.);
    trace.user(report);
    let report = trace.host.rest();
    trace.user(report);
    trace.edit(30, 1200., true, 0.);
    ensure!(
        trace.core.pinned(),
        "opening dropped the pin a report at the end took"
    );
    let mut trace = Trace::new(policy(Start::Start, true), mutant);
    trace.edit(5, 300., true, 0.);
    ensure!(
        trace.core.pinned(),
        "a first page that fits left the list unpinned"
    );
    trace.edit(15, 650., true, 0.);
    trace.frame()?;
    trace.at_end()?;
    trace.quiet()
}

fn appends(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    trace.edit(32, 1280., true, 0.);
    trace.frame()?;
    trace.at_end()?;
    // An estimated append waits for the end window's measurement.
    let row = trace.edit(33, 1320., false, 0.);
    ensure!(row.is_none(), "an unmeasured append published {row:?}");
    trace.frame()?;
    trace.edit(33, 1330., true, 0.);
    trace.frame()?;
    trace.at_end()?;
    trace.quiet()
}

fn streaming(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    trace.edit(30, 1210., true, 0.);
    trace.edit(30, 1225., true, 0.);
    let writes = trace.frame()?;
    ensure!(writes == 1, "two coalesced growths wrote {writes} offsets");
    trace.at_end()?;
    trace.edit(30, 1240., true, 0.);
    trace.frame()?;
    trace.at_end()?;
    trace.quiet()
}

/// Two prepends of 20 and 15 points move the viewport 35 points whether the
/// host applied, retried or dropped the first snapshot.
fn prepends(mutant: Mutant) -> Checked {
    let schedules: [fn(&mut Trace) -> Checked; 4] = [
        |trace| {
            trace.edit(101, 4020., true, 20.);
            trace.edit(102, 4035., true, 15.);
            trace.frame()?;
            Ok(())
        },
        |trace| {
            trace.edit(101, 4020., true, 20.);
            trace.frame()?;
            trace.edit(102, 4035., true, 15.);
            trace.frame()?;
            Ok(())
        },
        |trace| {
            trace.edit(101, 4020., true, 20.);
            trace.frame()?;
            let writes = trace.layout(Some(Request {
                sequence: 1,
                input_epoch: 1,
                payload: Payload::Delta { run: 1, total: 20. },
            }))?;
            ensure!(writes == 0, "a retried sequence wrote {writes} offsets");
            trace.edit(102, 4035., true, 15.);
            trace.frame()?;
            Ok(())
        },
        |trace| {
            trace.edit(101, 4020., true, 20.);
            let first = trace.core.pending();
            trace.host.content = 4020.;
            let late = trace
                .host
                .layout(trace.list, first)
                .ok_or("the first total went unanswered")?;
            let newer = trace.edit(102, 4035., true, 15.);
            trace.core.acknowledge(late);
            ensure!(
                trace.core.pending() == newer,
                "a late answer retired {newer:?}"
            );
            ensure!(
                trace.core.unapplied() == 15.,
                "unapplied {}",
                trace.core.unapplied()
            );
            trace.frame()?;
            Ok(())
        },
    ];
    for (schedule, apply) in schedules.iter().enumerate() {
        let mut trace = Trace::reading(mutant)?;
        apply(&mut trace)?;
        let y = trace.host.y;
        ensure!(
            y == 1035.,
            "schedule {schedule} left the reader at {y}, not 1035"
        );
        ensure!(
            trace.core.unapplied() == 0.,
            "schedule {schedule} kept a run"
        );
        trace.quiet()?;
        // A fresh run starts from zero.
        let row = trace.edit(103, 4045., true, 10.);
        ensure!(
            matches!(
                row,
                Some(Request {
                    payload: Payload::Delta { total: 10., .. },
                    ..
                })
            ),
            "schedule {schedule} continued the settled run: {row:?}"
        );
        trace.frame()?;
        ensure!(
            trace.host.y == 1045.,
            "schedule {schedule} fresh run left {}",
            trace.host.y
        );
    }
    Ok(())
}

fn late_measurement(mutant: Mutant) -> Checked {
    let mut trace = Trace::new(policy(Start::End, false), mutant);
    ensure!(
        trace.edit(20, 800., false, 0.).is_none(),
        "an estimated page placed its end"
    );
    ensure!(
        trace.core.from_end(),
        "an unopened end list windows from its start"
    );
    trace.edit(20, 800., true, 0.);
    let row = trace.edit(20, 860., true, 0.);
    ensure!(
        matches!(
            row,
            Some(Request {
                sequence: 2,
                payload: Payload::End,
                ..
            })
        ),
        "a correction before the answer published {row:?}"
    );
    let writes = trace.frame()?;
    ensure!(writes == 1, "the corrected end wrote {writes} offsets");
    trace.at_end()?;
    trace.quiet()
}

/// An end published before a drag reaches the host during deceleration.
fn stale_end(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    let stale = trace.edit(31, 1240., true, 0.);
    trace.host.begin_drag();
    let report = trace.host.drag(-300.);
    trace.user(report);
    ensure!(!trace.core.pinned(), "a drag away kept the pin");
    ensure!(trace.core.pending().is_none(), "core kept the stale end");
    let before = trace.host.writes;
    trace.layout(stale)?;
    let report = trace.host.drag(-50.);
    trace.user(report);
    trace.layout(stale)?;
    let report = trace.host.rest();
    ensure!(
        trace.user(report).is_none(),
        "an unpinned rest placed its end"
    );
    trace.layout(stale)?;
    trace.frame()?;
    let writes = trace.host.writes - before;
    ensure!(writes == 0, "a cancelled end wrote {writes} offsets");
    ensure!(trace.host.y == 284., "the reader moved to {}", trace.host.y);
    trace.quiet()
}

/// A drag that stays at the end cancels an earlier end, which applies again
/// at rest.
fn cancelled_held_end(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    let stale = trace.edit(31, 1240., true, 0.);
    trace.host.begin_drag();
    let report = trace.host.drag(0.);
    trace.user(report);
    trace.layout(stale)?;
    ensure!(
        trace.core.pending().is_none(),
        "a live gesture received {:?}",
        trace.core.pending()
    );
    let report = trace.host.rest();
    trace.user(report);
    trace.frame()?;
    trace.at_end()?;
    trace.quiet()
}

/// The reader holds the end while rows arrive under the finger.
fn held_end(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    trace.host.begin_drag();
    let report = trace.host.drag(0.);
    trace.user(report);
    let row = trace.edit(31, 1240., true, 0.);
    ensure!(row.is_none(), "a live gesture received {row:?}");
    let writes = trace.frame()?;
    ensure!(writes == 0, "a live gesture saw {writes} writes");
    let report = trace.host.rest();
    let row = trace.user(report);
    ensure!(
        matches!(
            row,
            Some(Request {
                input_epoch: 1,
                payload: Payload::End,
                ..
            })
        ),
        "the rest at the end published {row:?}"
    );
    trace.frame()?;
    trace.at_end()?;
    // A report within one physical pixel of the end restores a broken pin.
    trace.host.begin_drag();
    let report = trace.host.drag(-200.);
    trace.user(report);
    let report = trace.host.drag(200. - PIXEL / 2.);
    trace.user(report);
    let report = trace.host.rest();
    trace.user(report);
    ensure!(
        trace.core.pinned(),
        "a rest within a pixel of the end did not pin"
    );
    trace.edit(32, 1280., true, 0.);
    trace.frame()?;
    trace.at_end()?;
    trace.quiet()
}

/// A prepend under a live gesture waits for rest, then applies its remainder.
fn deferred_anchor(mutant: Mutant, mounted: bool) -> Checked {
    let mut trace = Trace::reading(mutant)?;
    trace.host.begin_drag();
    let report = trace.host.drag(-10.);
    trace.user(report);
    trace.edit(101, 4020., true, 20.);
    let writes = trace.frame()?;
    ensure!(writes == 0, "a live gesture saw {writes} writes");
    ensure!(
        trace.core.unapplied() == 20.,
        "unapplied {}",
        trace.core.unapplied()
    );
    trace.host.anchor_mounted = mounted;
    let report = trace.host.rest();
    trace.user(report);
    trace.frame()?;
    let expected = if mounted { 1010. } else { 990. };
    ensure!(
        trace.host.y == expected,
        "the rest left {}, not {expected}",
        trace.host.y
    );
    ensure!(
        trace.core.unapplied() == 0.,
        "unapplied {}",
        trace.core.unapplied()
    );
    trace.quiet()
}

fn insets(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    // The keyboard raises the adjusted bottom inset under a still viewport.
    trace.host.inset[1] += 300.;
    let row = trace.user(trace.host.report(Origin::Layout));
    ensure!(row.is_some(), "a pinned list ignored an inset change");
    trace.frame()?;
    trace.at_end()?;
    // The list's own block padding changes.
    trace.geometry.insets = [0., 16.];
    trace.edit(30, 1216., true, 0.);
    trace.frame()?;
    trace.at_end()?;
    trace.quiet()
}

fn reuse(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    trace.core.retire();
    trace.list.generation = 2;
    trace.core = Planner::new(policy(Start::End, true), PIXEL);
    let row = trace.edit(40, 1600., true, 0.);
    ensure!(
        matches!(
            row,
            Some(Request {
                sequence: 1,
                payload: Payload::End,
                ..
            })
        ),
        "the new node generation published {row:?}"
    );
    trace.frame()?;
    trace.at_end()?;
    trace.quiet()
}

/// A reveal supersedes passive follow and anchors for its turn.
fn reveal(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    trace.edit(31, 1240., true, 0.);
    trace.geometry.count = 31;
    let row = trace.core.turn(Turn {
        geometry: trace.geometry,
        displacement: 0.,
        reveal: true,
    });
    ensure!(
        row.is_none() && trace.core.pending().is_none(),
        "a reveal kept {row:?}"
    );
    // The reveal's own command moves the viewport.
    trace.host.content = 1240.;
    trace.host.y = 300.;
    trace.user(trace.host.report(Origin::Directed));
    ensure!(
        !trace.core.pinned(),
        "a reveal away from the end kept the pin"
    );
    let row = trace.edit(32, 1280., true, 0.);
    ensure!(row.is_none(), "an append after a reveal published {row:?}");
    trace.quiet()
}

fn unmount(mutant: Mutant) -> Checked {
    let mut trace = Trace::reading(mutant)?;
    trace.host.begin_drag();
    let report = trace.host.drag(-10.);
    trace.user(report);
    trace.edit(101, 4020., true, 20.);
    trace.frame()?;
    trace.core.retire();
    let report = trace.host.rest();
    ensure!(
        trace.user(report).is_none(),
        "a retired list answered a report"
    );
    let writes = trace.frame()?;
    ensure!(writes == 0, "retired work wrote {writes} offsets");
    ensure!(
        trace.host.y == 990.,
        "retired work moved the reader to {}",
        trace.host.y
    );
    Ok(())
}

/// The host lays out an applied snapshot again after a reveal, which
/// advances no input epoch, moved the reader away from the end.
fn relayout(mutant: Mutant) -> Checked {
    let mut trace = Trace::new(policy(Start::End, false), mutant);
    trace.edit(30, 1200., true, 0.);
    let row = trace.core.pending();
    trace.layout(row)?;
    trace.host.y = 234.;
    trace.user(trace.host.report(Origin::Directed));
    trace.layout(row)?;
    ensure!(
        trace.host.y == 234.,
        "a second layout moved the reader to {}",
        trace.host.y
    );
    Ok(())
}

/// A short drag whose live reports the host suppressed still breaks the pin:
/// the gesture's epoch notice marks its settled report as the reader's.
fn short_drag(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    trace.host.begin_drag();
    trace.notice();
    trace.host.drag(-30.);
    let report = trace.host.rest();
    trace.user(report);
    trace.notice();
    ensure!(!trace.core.pinned(), "a short drag away kept the pin");
    let row = trace.edit(31, 1240., true, 0.);
    ensure!(
        row.is_none(),
        "an append after a short drag published {row:?}"
    );
    trace.quiet()
}

/// A list that opens at its start corrects prepends before its end is measured.
fn unmeasured_start(mutant: Mutant) -> Checked {
    let mut trace = Trace::new(policy(Start::Start, true), mutant);
    trace.edit(100, 4000., false, 0.);
    trace.frame()?;
    trace.host.begin_drag();
    let report = trace.host.drag(1100.);
    trace.user(report);
    let report = trace.host.rest();
    trace.user(report);
    let row = trace.edit(101, 4020., false, 20.);
    ensure!(
        matches!(
            row,
            Some(Request {
                payload: Payload::Delta { total: 20., .. },
                ..
            })
        ),
        "a prepend above the reader published {row:?}"
    );
    trace.frame()?;
    ensure!(
        trace.host.y == 1020.,
        "the prepend left the reader at {}",
        trace.host.y
    );
    trace.quiet()
}

/// A displacement deferred by a gesture lapses in core when the reader comes to
/// rest more than a viewport from where the run began.
fn departed_anchor(mutant: Mutant) -> Checked {
    let mut trace = Trace::reading(mutant)?;
    trace.host.begin_drag();
    let report = trace.host.drag(-10.);
    trace.user(report);
    trace.edit(101, 4020., true, 20.);
    let writes = trace.frame()?;
    ensure!(writes == 0, "a live gesture saw {writes} writes");
    let report = trace.host.drag(-800.);
    trace.user(report);
    let report = trace.host.rest();
    trace.user(report);
    ensure!(
        trace.core.pending().is_none(),
        "a departed anchor stayed published"
    );
    ensure!(
        trace.core.unapplied() == 0.,
        "unapplied {}",
        trace.core.unapplied()
    );
    trace.frame()?;
    ensure!(
        trace.host.y == 190.,
        "the departed anchor moved the reader to {}",
        trace.host.y
    );
    trace.quiet()
}

/// An answer older than one already recorded changes nothing.
fn reordered_answers(mutant: Mutant) -> Checked {
    let mut trace = Trace::reading(mutant)?;
    for (count, displacement) in [(101, 20.), (102, 15.), (103, 12.)] {
        trace.edit(
            count,
            4000. + 20. * (count - 100) as f64,
            true,
            displacement,
        );
    }
    let answer = |sequence, applied: f64| Ack {
        sequence,
        epoch: 0,
        run: 1,
        applied,
        offset: 1000. + applied,
        cancelled: false,
    };
    trace.core.acknowledge(answer(2, 35.));
    trace.core.acknowledge(answer(1, 20.));
    trace.core.acknowledge(answer(2, 20.));
    trace.core.acknowledge(answer(4, 47.));
    let unapplied = trace.core.unapplied();
    ensure!(
        unapplied == 12.,
        "a stale or unissued answer left {unapplied} points unapplied"
    );
    trace.core.acknowledge(answer(3, 47.));
    ensure!(
        trace.core.pending().is_none(),
        "the issued row did not settle"
    );
    Ok(())
}

/// One physical pixel on a 2x display restores the pin.
fn two_x(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    trace.core.set_pixel(0.5);
    trace.host.begin_drag();
    let report = trace.host.drag(-200.);
    trace.user(report);
    let report = trace.host.drag(199.6);
    trace.user(report);
    let report = trace.host.rest();
    trace.user(report);
    ensure!(
        trace.core.pinned(),
        "a rest within one 2x pixel of the end did not pin"
    );
    Ok(())
}

/// A reader who moves from an end the host placed but never echoed leaves it.
fn unechoed_end(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    trace.edit(31, 1240., true, 0.);
    trace.host.content = 1240.;
    let ack = trace.host.layout(trace.list, trace.core.pending());
    trace
        .core
        .acknowledge(ack.ok_or("the end went unanswered")?);
    trace.host.begin_drag();
    let report = trace.host.drag(-20.);
    trace.user(report);
    let report = trace.host.rest();
    trace.user(report);
    ensure!(
        !trace.core.pinned(),
        "a drag from an unechoed end kept the pin"
    );
    let row = trace.edit(32, 1280., true, 0.);
    ensure!(row.is_none(), "an append after the drag published {row:?}");
    Ok(())
}

/// Small steps away from the end leave it once the reader is past a pixel.
fn small_steps(mutant: Mutant) -> Checked {
    let mut trace = Trace::opened(mutant)?;
    trace.core.set_pixel(0.5);
    trace.host.begin_drag();
    for _ in 0..4 {
        let report = trace.host.drag(-0.5);
        trace.user(report);
    }
    let report = trace.host.rest();
    trace.user(report);
    ensure!(
        !trace.core.pinned(),
        "four half-point steps away kept the pin"
    );
    let row = trace.edit(31, 1240., true, 0.);
    ensure!(row.is_none(), "an append after the steps published {row:?}");
    Ok(())
}

/// One physical pixel at 3x is a third of a point, rounded in points.
fn three_x(_: Mutant) -> Checked {
    let mut core = Planner::new(policy(Start::Start, true), 1. / 3.);
    let geometry = Geometry {
        count: 20,
        extent: 800.,
        viewport: 200.,
        insets: [0.; 2],
        end_measured: true,
    };
    core.turn(Turn {
        geometry,
        displacement: 0.,
        reveal: false,
    });
    ensure!(!core.pinned(), "an overflowing page pinned the list");
    core.report(Report {
        epoch: 0,
        offset: 600. - 1. / 3.,
        maximum: 600.,
        live: false,
        origin: Origin::User,
    });
    ensure!(
        core.pinned(),
        "a report one 3x pixel from the end did not pin"
    );
    Ok(())
}

/// An unechoed answer moves the reader's baseline to the offset it observed:
/// a drag back to the earlier offset leaves the end, and a finger held at the
/// answered end while rows grow keeps it.
fn answered_baseline(mutant: Mutant) -> Checked {
    for hold in [false, true] {
        let mut trace = Trace::opened(mutant)?;
        trace.edit(31, 1240., true, 0.);
        trace.host.content = 1240.;
        let ack = trace.host.layout(trace.list, trace.core.pending());
        trace
            .core
            .acknowledge(ack.ok_or("the end went unanswered")?);
        trace.host.begin_drag();
        trace.notice();
        if hold {
            trace.edit(32, 1280., true, 0.);
            trace.host.content = 1280.;
            let report = trace.host.drag(0.);
            trace.user(report);
        } else {
            let report = trace.host.drag(-40.);
            trace.user(report);
        }
        let report = trace.host.rest();
        let row = trace.user(report);
        ensure!(
            trace.core.pinned() == hold,
            "hold={hold}: pinned {}",
            trace.core.pinned()
        );
        if hold {
            ensure!(
                row.is_some(),
                "a finger held at the end did not follow at rest"
            );
            trace.frame()?;
            trace.at_end()?;
        } else {
            let row = trace.edit(32, 1280., true, 0.);
            ensure!(
                row.is_none(),
                "an append after the drag back published {row:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn an_unechoed_answer_moves_the_readers_baseline() {
    answered_baseline(Mutant::None).unwrap();
}

#[test]
fn a_drag_from_an_end_the_host_never_echoed_breaks_the_pin() {
    unechoed_end(Mutant::None).unwrap();
}

#[test]
fn small_steps_past_a_pixel_break_the_pin() {
    small_steps(Mutant::None).unwrap();
}

#[test]
fn one_physical_pixel_at_3x_restores_the_pin_despite_rounding() {
    three_x(Mutant::None).unwrap();
}

#[test]
fn a_short_drag_without_live_reports_breaks_the_pin() {
    short_drag(Mutant::None).unwrap();
}

#[test]
fn a_start_list_corrects_prepends_before_its_end_is_measured() {
    unmeasured_start(Mutant::None).unwrap();
}

#[test]
fn a_deferred_anchor_lapses_when_the_reader_leaves_its_window() {
    departed_anchor(Mutant::None).unwrap();
}

#[test]
fn an_old_gesture_notice_cannot_release_a_new_drag() {
    let mut trace = Trace::opened(Mutant::None).unwrap();
    let notice = |epoch| Ack {
        sequence: 0,
        epoch,
        run: 0,
        applied: 0.,
        offset: 0.,
        cancelled: false,
    };
    trace.core.acknowledge(notice(1));
    trace.core.acknowledge(notice(2));
    assert!(trace.edit(31, 1240., true, 0.).is_none());
    assert!(trace.core.acknowledge(notice(1)).is_none());
    let row = trace.core.acknowledge(notice(2)).unwrap();
    assert_eq!((row.input_epoch, row.payload), (2, Payload::End));
}

#[test]
fn only_issued_sequences_advance_the_applied_total() {
    reordered_answers(Mutant::None).unwrap();
}

#[test]
fn one_physical_pixel_on_a_2x_display_restores_the_pin() {
    two_x(Mutant::None).unwrap();
}

/// An empty chat that follows its end has no range to report. Its first page
/// still opens at the measured end.
#[test]
fn an_empty_following_list_is_pinned_at_its_first_fill() {
    let mut trace = Trace::new(policy(Start::Start, true), Mutant::None);
    assert!(trace.edit(0, 0., true, 0.).is_none());
    assert!(
        trace.core.pinned(),
        "an empty following list was not at its end"
    );
    let row = trace.edit(30, 1200., true, 0.);
    assert!(
        matches!(
            row,
            Some(Request {
                payload: Payload::End,
                ..
            })
        ),
        "the first fill published {row:?}"
    );
    assert_eq!(trace.frame().unwrap(), 1);
    trace.at_end().unwrap();
    let mut ordinary = Trace::new(policy(Start::Start, false), Mutant::None);
    assert!(ordinary.edit(0, 0., true, 0.).is_none());
    assert!(ordinary.edit(30, 1200., true, 0.).is_none());
    assert!(!ordinary.core.pinned());
}

#[test]
fn first_fill_opens_at_the_measured_end() {
    first_fill(Mutant::None).unwrap();
}

#[test]
fn a_page_shorter_than_the_viewport_rests_at_the_start() {
    short_page(Mutant::None).unwrap();
}

#[test]
fn a_start_list_pins_on_its_measured_first_page() {
    start_pin(Mutant::None).unwrap();
}

#[test]
fn a_following_list_follows_count_changing_appends() {
    appends(Mutant::None).unwrap();
}

#[test]
fn a_following_list_follows_same_count_streaming_growth() {
    streaming(Mutant::None).unwrap();
}

#[test]
fn two_coalesced_prepends_move_the_viewport_once_by_their_total() {
    prepends(Mutant::None).unwrap();
}

#[test]
#[cfg(target_pointer_width = "64")]
fn each_mounted_list_keeps_at_most_160_bytes_of_placement_state() {
    assert!(core::mem::size_of::<Planner>() <= 160);
}

#[test]
fn a_fractional_scene_total_retires_its_run() {
    let mut trace = Trace::reading(Mutant::None).unwrap();
    let correction = f64::from(0.1_f32);
    trace.edit(101, 4040., true, 40.);
    trace.edit(101, 4040. + correction, true, correction);
    assert_ne!(40. + correction, f64::from((40. + correction) as f32));
    assert_eq!(trace.frame().unwrap(), 1);
    assert_eq!(trace.core.unapplied(), 0.);
    let next = trace.edit(102, 4060. + correction, true, 20.).unwrap();
    assert_eq!(next.payload, Payload::Delta { run: 2, total: 20. });
}

#[test]
fn only_an_exact_echo_of_the_current_scene_total_recovers_precision() {
    let mut trace = Trace::reading(Mutant::None).unwrap();
    let row = trace.edit(101, 4040.1, true, 40.1);
    let ack = trace.host.layout(trace.list, row).unwrap();
    assert_eq!(ack.restore_scene_total(row).applied, 40.1);
    for other in [
        Ack { sequence: 0, ..ack },
        Ack { run: 2, ..ack },
        Ack {
            cancelled: true,
            ..ack
        },
        Ack {
            applied: f64::from_bits(ack.applied.to_bits() + 1),
            ..ack
        },
    ] {
        assert_eq!(other.restore_scene_total(row), other);
    }
}

#[test]
fn a_late_measurement_replaces_the_unanswered_end() {
    late_measurement(Mutant::None).unwrap();
}

#[test]
fn a_drag_cancels_an_end_published_before_it() {
    stale_end(Mutant::None).unwrap();
}

#[test]
fn an_end_cancelled_by_a_drag_at_the_end_applies_at_rest() {
    cancelled_held_end(Mutant::None).unwrap();
}

#[test]
fn a_cancelled_end_retries_only_after_a_newer_gesture() {
    for newer in [false, true] {
        let mut trace = Trace::opened(Mutant::None).unwrap();
        let end = trace.edit(31, 1240., true, 0.).unwrap();
        let ack = Ack {
            sequence: end.sequence,
            epoch: end.input_epoch + u32::from(newer),
            run: 0,
            applied: 0.,
            offset: if newer { trace.host.end() } else { 60. },
            cancelled: true,
        };
        let retry = trace.core.acknowledge(ack);
        assert_eq!(trace.core.pinned(), newer);
        assert_eq!(retry.map(|row| row.payload), newer.then_some(Payload::End));
        assert_eq!(trace.core.acknowledge(ack), None);
        assert_eq!(trace.core.pending(), retry);
        if !newer {
            // The new anchor starts at 60. From the old end this report
            // would look like a move of more than a viewport.
            let delta = trace.edit(32, 1280., true, 40.).unwrap();
            assert!(matches!(delta.payload, Payload::Delta { .. }));
            trace.user(Report {
                epoch: ack.epoch,
                offset: ack.offset,
                maximum: 814.,
                live: false,
                origin: Origin::User,
            });
            assert_eq!(trace.core.pending(), Some(delta));
        }
    }
}

#[test]
fn a_reader_holding_the_end_follows_at_rest() {
    held_end(Mutant::None).unwrap();
}

#[test]
fn an_anchor_deferred_by_a_gesture_applies_its_remainder_at_rest() {
    deferred_anchor(Mutant::None, true).unwrap();
}

#[test]
fn an_anchor_that_left_the_window_is_cancelled_at_rest() {
    deferred_anchor(Mutant::None, false).unwrap();
}

#[test]
fn a_pinned_list_follows_inset_changes() {
    insets(Mutant::None).unwrap();
}

#[test]
fn a_reused_node_starts_a_new_generation() {
    reuse(Mutant::None).unwrap();
}

#[test]
fn a_reveal_supersedes_follow_for_its_turn() {
    reveal(Mutant::None).unwrap();
}

#[test]
fn unmount_retires_work_the_host_deferred() {
    unmount(Mutant::None).unwrap();
}

#[test]
fn a_sequence_applies_once_across_layout_passes() {
    relayout(Mutant::None).unwrap();
}

#[test]
fn seeded_applying_a_run_total_twice_is_refused() {
    assert!(prepends(Mutant::AppliesTotal).is_err());
}

#[test]
fn seeded_writing_during_a_gesture_is_refused() {
    assert!(deferred_anchor(Mutant::WritesWhileLive, true).is_err());
}

#[test]
fn seeded_applying_an_end_from_an_earlier_epoch_is_refused() {
    assert!(stale_end(Mutant::IgnoresEpoch).is_err());
}

#[test]
fn seeded_reapplying_a_sequence_is_refused() {
    assert!(relayout(Mutant::ReappliesSequence).is_err());
}

#[test]
fn seeded_keying_applied_work_by_node_alone_is_refused() {
    assert!(reuse(Mutant::ForgetsIncarnation).is_err());
}
