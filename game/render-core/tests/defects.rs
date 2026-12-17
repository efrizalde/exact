//! What a pose, a sync, a view and an order must keep doing after the first frame:
//! a pose that is removed, a present with no tick, a restore, two views alike, and
//! the cost of one change to an order or an overlay. Each `seeded_` test is a
//! failure a check must refuse.

use crate::common;

use common::*;
use exact_game_core::math::Vec3;
use exact_game_core::*;
use exact_game_render_core::*;
use exact_gpu_device::Command;
use exact_gpu_device::{Frame, Handle, PresentTarget};
use std::panic::{catch_unwind, AssertUnwindSafe};

/// The pixel a world point lands on in the stage's view: four pixels a unit, the
/// origin at the centre, y up.
fn pixel(x: f32, y: f32) -> [f32; 2] {
    [128.0 + 4.0 * x, 128.0 - 4.0 * y]
}

const PHASES: [f32; 3] = [0.0, 0.5, 1.0];

// A pose that is removed stops being drawn where it was.

fn a_removed_pose_is_the_identity(fault: Option<RenderFault>) -> Check {
    let (mut sim, mut view) = (stage(4), view(256, 256));
    let mut renderer = renderer(fault);
    let mut host = Host::new(&[[256, 256]]);
    direct(&mut sim, 1, |actor| actor.halo = 1);
    // Two ticks, each drawn: every pose below is in both generations before it
    // is removed.
    for _ in 0..2 {
        advance(&mut renderer, &mut sim, &mut [&mut view], 1);
        host.submit(&renderer.frame(&sim, &view, 1.0, target(0, 1)))?;
    }
    let report = renderer.report(&sim, &view, 1.0);
    let halo = |report: &LookReport| {
        let instance = |seen: &&Seen| matches!(seen.owner, Owner::Instance { .. });
        report.seen.iter().find(instance).map(centre)
    };
    ensure!(
        centre(of(&report, actor(&sim, 2))[0]) == pixel(2.0, 0.0)
            && halo(&report) == Some(pixel(1.0, 0.0)),
        "before anything is removed, the actors are not where they stand"
    );

    // An entity loses its transform and keeps its sprite; an index is reused by
    // an entity that has none; an instance loses its place and keeps its sprite.
    let (lost, gone) = (actor(&sim, 2), actor(&sim, 3));
    let reused = sim.edit(|w| {
        w.remove::<Transform>(lost);
        let actor = *w.require::<Actor>(gone);
        w.despawn(gone);
        w.spawn(actor)
    });
    ensure!(
        reused.index == gone.index,
        "the spawn did not reuse the index"
    );
    direct(&mut sim, 1, |actor| actor.halo = 2);
    advance(&mut renderer, &mut sim, &mut [&mut view], 1);
    host.submit(&renderer.frame(&sim, &view, 0.5, target(0, 1)))?;
    for phase in PHASES {
        let report = renderer.report(&sim, &view, phase);
        let drawn = centre(of(&report, lost)[0]);
        ensure!(
            drawn == pixel(0.0, 0.0),
            "an entity that lost its transform is drawn at {drawn:?} at phase {phase}"
        );
        let drawn = centre(of(&report, reused)[0]);
        ensure!(
            drawn == pixel(0.0, 0.0),
            "an index reused without a transform is drawn at {drawn:?} at phase {phase}"
        );
        let drawn = halo(&report).ok_or("the halo is not reported")?;
        ensure!(
            drawn == pixel(0.0, 0.0),
            "an instance that lost its place is drawn at {drawn:?} at phase {phase}"
        );
        // What kept its pose is where it was.
        let drawn = centre(of(&report, actor(&sim, 1))[0]);
        ensure!(drawn == pixel(1.0, 0.0), "actor 1 is drawn at {drawn:?}");
    }
    Ok(())
}

#[test]
fn a_pose_that_is_removed_is_drawn_at_the_identity_in_both_generations() {
    a_removed_pose_is_the_identity(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_removed_pose_that_stays_in_its_slot_is_refused() {
    refused(
        a_removed_pose_is_the_identity(Some(RenderFault::KeepsRemovedPose)),
        "an entity that lost its transform is drawn at [136.0, 128.0] at phase 0",
    );
}

// A sync is identified by its tick.

fn a_sync_is_its_tick(fault: Option<RenderFault>) -> Check {
    let (mut sim, mut view) = (stage(2), view(256, 256));
    let mut renderer = renderer(fault);
    let mut host = Host::new(&[[256, 256]]);
    direct(&mut sim, 0, |a| (a.step, a.until) = (Vec3::X, u64::MAX));
    for _ in 0..2 {
        advance(&mut renderer, &mut sim, &mut [&mut view], 1);
    }
    let place = |renderer: &Renderer, sim: &Sim, view: &View| {
        let report = renderer.report(sim, view, 0.5);
        centre(of(&report, actor(sim, 0))[0])
    };
    ensure!(
        place(&renderer, &sim, &view) == pixel(1.5, 0.0),
        "the walker is drawn at {:?} at phase 0.5",
        place(&renderer, &sim, &view)
    );
    host.submit(&renderer.frame(&sim, &view, 1.0, target(0, 1)))?;
    // A present with no tick between: nothing moved, so nothing is read, nothing
    // is uploaded and the two generations are the ones they were.
    for round in 0..2 {
        let before = renderer.counters();
        advance(&mut renderer, &mut sim, &mut [&mut view], 0);
        let now = renderer.counters();
        ensure!(
            now.bytes_uploaded == before.bytes_uploaded
                && now.poses_written == before.poses_written,
            "round {round}: an advance of no ticks marked {} bytes and wrote {} poses",
            now.bytes_uploaded - before.bytes_uploaded,
            now.poses_written - before.poses_written
        );
        ensure!(
            place(&renderer, &sim, &view) == pixel(1.5, 0.0),
            "round {round}: after an advance of no ticks the walker is drawn at {:?} at phase \
             0.5",
            place(&renderer, &sim, &view)
        );
        ensure!(
            !renderer.wants_frame(&sim, &view),
            "round {round}: a frame is wanted after an advance of no ticks"
        );
    }
    Ok(())
}

#[test]
fn an_advance_of_no_ticks_changes_nothing_and_uploads_nothing() {
    a_sync_is_its_tick(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_generations_that_turn_at_every_present_are_refused() {
    refused(
        a_sync_is_its_tick(Some(RenderFault::CountsPresents)),
        "round 0: an advance of no ticks marked 40 bytes",
    );
}

#[test]
fn a_sync_that_missed_a_present_is_refused_before_it_changes_anything() {
    let (mut sim, mut view) = (stage(2), view(256, 256));
    let mut renderer = renderer(None);
    direct(&mut sim, 0, |a| (a.step, a.until) = (Vec3::X, u64::MAX));
    advance(&mut renderer, &mut sim, &mut [&mut view], 1);
    let before = renderer.counters();
    // Two presents, and the renderer reads neither until both have run.
    sim.advance(2, &Settings::default());
    let refusal = catch_unwind(AssertUnwindSafe(|| renderer.sync(&sim, &[&view])));
    let why = refusal.expect_err("a sync that missed a present is accepted");
    let why = why.downcast_ref::<String>().cloned().unwrap_or_default();
    assert!(
        why.contains("`Renderer::advance`"),
        "the refusal names no fix: {why:?}"
    );
    assert_eq!(renderer.counters(), before, "the refused sync did work");
}

// The tick after a restore is interpolated.

fn the_tick_after_a_restore_is_between(fault: Option<RenderFault>) -> Check {
    let (mut sim, mut view) = (stage(2), view(256, 256));
    let mut renderer = renderer(fault);
    direct(&mut sim, 0, |a| (a.step, a.until) = (Vec3::X, u64::MAX));
    for _ in 0..2 {
        advance(&mut renderer, &mut sim, &mut [&mut view], 1);
    }
    // Ticks after the checkpoint stay unconfirmed, so it can be gone back to.
    sim.hold_confirmation();
    let checkpoint = sim.checkpoint();
    // After the checkpoint an actor gains a halo, which the restore takes back.
    direct(&mut sim, 1, |actor| actor.halo = 1);
    for _ in 0..3 {
        advance(&mut renderer, &mut sim, &mut [&mut view], 1);
    }
    let halos = |renderer: &Renderer, sim: &Sim, view: &View| {
        let report = renderer.report(sim, view, 1.0);
        let instance = |seen: &&Seen| matches!(seen.owner, Owner::Instance { .. });
        (
            report.seen.iter().filter(instance).count(),
            report.totals.records,
        )
    };
    ensure!(
        halos(&renderer, &sim, &view) == (1, 3),
        "before the restore the halo is not drawn"
    );
    sim.restore(&checkpoint)
        .map_err(|refused| format!("{refused:?}"))?;
    advance(&mut renderer, &mut sim, &mut [&mut view], 1);
    for (phase, x) in [(0.0, 2.0), (0.5, 2.5), (1.0, 3.0)] {
        let report = renderer.report(&sim, &view, phase);
        let drawn = centre(of(&report, actor(&sim, 0))[0]);
        ensure!(
            drawn == pixel(x, 0.0),
            "the tick after a restore, the walker is drawn at {drawn:?} at phase {phase}"
        );
        let still = centre(of(&report, actor(&sim, 1))[0]);
        ensure!(still == pixel(1.0, 0.0), "actor 1 is drawn at {still:?}");
    }
    ensure!(
        halos(&renderer, &sim, &view) == (0, 2),
        "a look the restore took back is still drawn: {:?} instances and records",
        halos(&renderer, &sim, &view)
    );
    Ok(())
}

/// A host that presents a restored simulation itself and then advances is read
/// as any other: the renderer does not present it a second time and then refuse
/// the two presents as one it missed.
#[test]
fn a_restored_simulation_its_host_presented_advances() {
    let (mut sim, mut view) = (stage(2), view(256, 256));
    let mut renderer = renderer(None);
    direct(&mut sim, 0, |a| (a.step, a.until) = (Vec3::X, u64::MAX));
    for _ in 0..2 {
        advance(&mut renderer, &mut sim, &mut [&mut view], 1);
    }
    sim.hold_confirmation();
    let checkpoint = sim.checkpoint();
    for _ in 0..3 {
        advance(&mut renderer, &mut sim, &mut [&mut view], 1);
    }
    sim.restore(&checkpoint).unwrap();
    sim.present(&Settings::default());
    advance(&mut renderer, &mut sim, &mut [&mut view], 1);
    let report = renderer.report(&sim, &view, 1.0);
    assert_eq!(centre(of(&report, actor(&sim, 0))[0]), pixel(3.0, 0.0));
}

#[test]
fn the_first_tick_after_a_restore_is_drawn_between_the_restored_pose_and_the_next() {
    the_tick_after_a_restore_is_between(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_advance_that_steps_a_restored_simulation_unread_is_refused() {
    refused(
        the_tick_after_a_restore_is_between(Some(RenderFault::AdvanceUnread)),
        "the tick after a restore, the walker is drawn at [140.0, 128.0] at phase 0",
    );
}

// Views are told apart by identity.

fn views_are_told_apart(fault: Option<RenderFault>) -> Check {
    let mut sim = stage(2);
    let mut renderer = renderer(fault);
    // Two views of one size, one camera and one overlay.
    let (mut a, mut b) = (view_of(0, 256, 256), view_of(1, 256, 256));
    let mut host = Host::new(&[[256, 256], [256, 256]]);
    advance(&mut renderer, &mut sim, &mut [&mut a, &mut b], 1);
    host.submit(&renderer.frame(&sim, &a, 1.0, target(0, 1)))?;
    ensure!(
        !renderer.wants_frame(&sim, &a),
        "the view that was drawn wants a frame"
    );
    ensure!(
        renderer.wants_frame(&sim, &b),
        "a view that was never drawn wants no frame, because one like it was drawn"
    );
    host.submit(&renderer.frame(&sim, &b, 1.0, target(1, 1)))?;
    ensure!(
        !renderer.wants_frame(&sim, &a) && !renderer.wants_frame(&sim, &b),
        "a view wants a frame after both were drawn"
    );
    Ok(())
}

#[test]
fn a_view_that_was_never_drawn_wants_a_frame_whatever_another_shows() {
    views_are_told_apart(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_views_taken_for_one_view_are_refused() {
    refused(
        views_are_told_apart(Some(RenderFault::AllViewsOne)),
        "a view that was never drawn wants no frame",
    );
}

// Order changes cost what changed.

/// The entries of one chunk of the draw order.
const CHUNK: u64 = 512;

fn an_order_change_costs_a_chunk(fault: Option<RenderFault>) -> Check {
    for n in [1_000u32, 64_000] {
        let (mut sim, mut view) = (stage(n), view(256, 256));
        let mut renderer = renderer(fault);
        let mut host = Host::new(&[[256, 256]]);
        advance(&mut renderer, &mut sim, &mut [&mut view], 2);
        host.submit(&renderer.frame(&sim, &view, 1.0, target(0, 1)))?;
        // Replacement buffers grow geometrically. Two bytes per byte of new
        // capacity pay every full rewrite, including the first allocation.
        // The allowance telescopes to twice the maximum retained capacity.
        let mut buffers = std::collections::BTreeMap::new();
        let initial = renderer.frame(&sim, &view, 1.0, target(0, 1));
        host.submit(&initial)?;
        // Read the capacities from the first frame kept by the recorder.
        for frame in host.0.frames() {
            for command in &frame.commands {
                if let Command::CreateBuffer(handle, desc) = command {
                    buffers.insert(handle.index, desc.size);
                }
            }
        }
        let mut change = |sim: &mut Sim, what: &str, bound: u64| {
            let before = renderer.counters();
            advance(&mut renderer, sim, &mut [&mut view], 1);
            let now = renderer.counters();
            let marked = now.bytes_uploaded - before.bytes_uploaded;
            let records = now.records_written - before.records_written;
            let frame = renderer.frame(sim, &view, 1.0, target(0, 1));
            host.submit(&frame)?;
            let wrote = written(&frame);
            let (mut made, mut freed) = (0u64, 0u64);
            for command in &frame.commands {
                match command {
                    Command::CreateBuffer(handle, desc) => {
                        made += desc.size;
                        buffers.insert(handle.index, desc.size);
                    }
                    Command::Destroy(exact_gpu_device::Kind::Buffer, handle) => {
                        freed += buffers.remove(&handle.index).unwrap();
                    }
                    _ => {}
                }
            }
            let allowance = 2 * made.saturating_sub(freed);
            ensure!(
                wrote <= bound + GLOBALS + allowance,
                "N={n}: {what} frame uploaded {wrote}, bound {} with {allowance} growth allowance",
                bound + GLOBALS + allowance
            );
            ensure!(
                renderer.counters().frame_bytes - now.frame_bytes == wrote,
                "frame counter omits uploads"
            );
            eprintln!("N = {n}: {what} marked {marked} bytes; its frame wrote {wrote}");
            ensure!(
                marked <= bound && records <= 1,
                "N = {n}: {what} marked {marked} bytes and wrote {records} records, and the \
                 bound is {bound} bytes"
            );
            Ok::<_, String>(renderer.report(sim, &view, 1.0))
        };
        // The bounds, stated before the run. An order entry is 4 bytes, a record
        // 20, a sprite's payload 48 and a pose 40 in each generation.
        //
        // An insert writes the chunk it lands in from its place to the chunk's
        // end, and half a chunk more when the chunk was full and is split.
        direct(&mut sim, 5, |actor| actor.halo = 3);
        let report = change(
            &mut sim,
            "an insert at the front",
            (CHUNK + 1) * 4 + 20 + 48 + 80,
        )?;
        let first = report.seen.first().ok_or("nothing is drawn")?;
        ensure!(
            matches!(first.owner, Owner::Instance { .. }) && report.seen.len() == n as usize + 1,
            "N = {n}: the record inserted beneath every other is not drawn first"
        );
        // The split left 257 entries in the first chunk; removing the first
        // writes the 256-entry tail. No neighbour can merge here.
        direct(&mut sim, 5, |actor| actor.halo = 0);
        let report = change(&mut sim, "a removal at the front", (CHUNK / 2) * 4)?;
        ensure!(
            report.seen.first().map(|seen| &seen.owner) == Some(&Owner::Entity(actor(&sim, 0)))
                && report.seen.len() == n as usize,
            "N = {n}: after the removal the first actor is not drawn first"
        );
        // A change of sort key is a removal and an insert.
        direct(&mut sim, n - 1, |actor| actor.layer = -1);
        let bound = (CHUNK / 2 + 1) * 4 + 20 + 48;
        let report = change(&mut sim, "a sort-key change", bound)?;
        ensure!(
            report.seen.first().map(|seen| &seen.owner) == Some(&Owner::Entity(actor(&sim, n - 1)))
                && report.seen.len() == n as usize,
            "N = {n}: the record moved beneath every other is not drawn first"
        );
    }
    Ok(())
}

#[test]
fn one_change_to_the_draw_order_uploads_at_most_its_chunks_at_two_sizes() {
    an_order_change_costs_a_chunk(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_order_rewritten_from_the_changed_place_to_its_end_is_refused() {
    refused(
        an_order_change_costs_a_chunk(Some(RenderFault::OrderToItsEnd)),
        "an insert at the front",
    );
}

// An overlay costs what changed.

fn remove_overlay_between_frames(n: u32, fault: Option<RenderFault>) -> Check {
    let (mut sim, mut main) = (stage(n), view(256, 256));
    let mut renderer = renderer(fault);
    let mut host = Host::new(&[[256, 256]]);
    advance(&mut renderer, &mut sim, &mut [&mut main], 1);
    host.submit(&renderer.frame(&sim, &main, 1.0, target(0, 1)))?;

    let crowd = Rect {
        x: 1.0,
        ..Rect::default()
    };
    let overlay = || view_of(1, 256, 256).with_anchor("crowd", crowd);
    advance(&mut renderer, &mut sim, &mut [&mut main, &mut overlay()], 1);
    renderer.forget(ViewId(1));
    host.submit(&renderer.frame(&sim, &main, 1.0, target(0, 1)))?;

    let mut overlay = overlay();
    advance(&mut renderer, &mut sim, &mut [&mut main, &mut overlay], 1);
    host.submit(&renderer.frame(&sim, &overlay, 1.0, target(0, 1)))?;
    assert_eq!(
        renderer.report(&sim, &overlay, 1.0).seen.len(),
        n as usize + 1
    );
    Ok(())
}

#[test]
fn an_overlay_removed_between_frames_does_not_overrun_reused_buffers() -> Check {
    // The overlay needs a second order chunk. At 64 actors it also outgrows
    // the first frame's record buffer.
    remove_overlay_between_frames(1, None)?;
    remove_overlay_between_frames(64, None)
}

#[cfg(debug_assertions)]
#[test]
fn seeded_retired_rows_in_a_reused_buffer_are_refused() {
    for n in [1, 64] {
        refused(
            remove_overlay_between_frames(n, Some(RenderFault::RetainedMirrorTails)),
            "buffer usage or bounds",
        );
    }
}

/// How many marks of the overlay change.
const K: u32 = 10;

fn an_overlay_costs_what_changed(fault: Option<RenderFault>) -> Check {
    for n in [1_000u32, 8_000] {
        let crowd = Rect {
            x: n as f32,
            ..Rect::default()
        };
        let (mut sim, mut view) = (stage(n), view(256, 256).with_anchor("crowd", crowd));
        let mut renderer = renderer(fault);
        let mut host = Host::new(&[[256, 256]]);
        advance(&mut renderer, &mut sim, &mut [&mut view], 2);
        host.submit(&renderer.frame(&sim, &view, 1.0, target(0, 1)))?;
        let marks = |report: &LookReport| report.seen.iter().filter(|seen| seen.overlay).count();
        ensure!(
            marks(&renderer.report(&sim, &view, 1.0)) == n as usize,
            "N = {n}: the overlay's {n} marks are not all reported"
        );

        // Nothing changes. The frame writes the view's uniforms and nothing of the
        // overlay; a report and `wants_frame` convert no look.
        advance(&mut renderer, &mut sim, &mut [&mut view], 1);
        let before = renderer.counters();
        let wanted = renderer.wants_frame(&sim, &view);
        let report = renderer.report(&sim, &view, 1.0);
        let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
        host.submit(&frame)?;
        let now = renderer.counters();
        ensure!(
            written(&frame) <= GLOBALS && !wanted && marks(&report) == n as usize,
            "N = {n}: a frame with an unchanged overlay of {n} looks wrote {} bytes",
            written(&frame)
        );
        ensure!(
            now.records_written == before.records_written
                && now.bytes_uploaded == before.bytes_uploaded,
            "N = {n}: a report, `wants_frame` and a frame of an unchanged overlay wrote {} \
             records",
            now.records_written - before.records_written
        );

        // K marks change colour. The bound, stated before the run: K records of
        // 20 bytes and K payloads of 48.
        for i in 0..K {
            direct(&mut sim, i * (n / K), |actor| actor.lit = 1);
        }
        // The world's own sprites and rings change too: what the overlay cost is
        // what the same change costs with no overlay.
        let (mut plain, mut bare) = (stage(n), common::view(256, 256));
        let mut other = common::renderer(fault);
        advance(&mut other, &mut plain, &mut [&mut bare], 3);
        for i in 0..K {
            direct(&mut plain, i * (n / K), |actor| actor.lit = 1);
        }
        let cost = |renderer: &mut Renderer, sim: &mut Sim, view: &mut View| {
            let before = renderer.counters();
            advance(renderer, sim, &mut [view], 1);
            let now = renderer.counters();
            (
                now.bytes_uploaded - before.bytes_uploaded,
                now.records_written - before.records_written,
            )
        };
        let (with, without) = (
            cost(&mut renderer, &mut sim, &mut view),
            cost(&mut other, &mut plain, &mut bare),
        );
        let frame = renderer.frame(&sim, &view, 1.0, target(0, 1));
        host.submit(&frame)?;
        let (marked, records) = (with.0 - without.0, with.1 - without.1);
        eprintln!(
            "N = {n}: {K} overlay looks changed marked {marked} bytes; the frame wrote {}",
            written(&frame)
        );
        ensure!(
            marked <= (20 + 48) * K as u64 && records == K as u64,
            "N = {n}: {K} changed looks of an overlay of {n} marked {marked} bytes and wrote \
             {records} records"
        );
        ensure!(
            written(&frame) <= with.0 + GLOBALS,
            "N = {n}: the frame after {K} overlay looks changed wrote {} bytes",
            written(&frame)
        );
        let report = renderer.report(&sim, &view, 1.0);
        let white = |seen: &&Seen| seen.overlay && seen.placed.tint == WHITE;
        ensure!(
            report.seen.iter().filter(white).count() == K as usize,
            "N = {n}: the changed marks are not white"
        );
    }
    Ok(())
}

#[test]
fn an_unchanged_overlay_uploads_nothing_and_ten_changed_looks_cost_ten_at_two_sizes() {
    an_overlay_costs_what_changed(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_overlay_read_whole_at_every_sync_is_refused() {
    refused(
        an_overlay_costs_what_changed(Some(RenderFault::OverlayReadWhole)),
        "N = 1000: a frame with an unchanged overlay of 1000 looks wrote",
    );
}

// A target that is retired releases what it held.

/// A host's own texture `n`, a view's target with no surface, and the frames that
/// make and destroy it.
fn shared(n: u32) -> (PresentTarget, Frame, Frame) {
    use exact_gpu_device::{Command, Kind, SampleCount, Size as Extent, TextureDesc, TextureUsage};
    let texture = Handle::new(n, 1);
    let desc = TextureDesc {
        size: Extent {
            width: 256,
            height: 256,
        },
        format: TARGET_FORMAT,
        usage: TextureUsage::RENDER_ATTACHMENT | TextureUsage::TEXTURE_BINDING,
        samples: SampleCount::One,
        layers: 0,
    };
    let frame = |command| Frame {
        commands: vec![command],
        bytes: Vec::new(),
    };
    let destroy = Command::Destroy(Kind::Texture, Handle::new(n, 1));
    (
        PresentTarget::SharedTexture(texture),
        frame(Command::CreateTexture(texture, desc)),
        frame(destroy),
    )
}

fn a_retired_target_releases_what_it_held(fault: Option<RenderFault>) -> Check {
    use exact_gpu_device::Command;
    let mut sim = stage(2);
    let (mut a, mut b) = (view_of(0, 256, 256), view_of(1, 256, 256));
    let mut renderer = renderer(fault);
    let mut host = Host::new(&[]);
    // What the device holds: every resource a frame made, less every one a frame
    // destroyed.
    let mut live = 0i64;
    let mut submit = |frame: &Frame| {
        for command in &frame.commands {
            live += match command {
                Command::Destroy(..) => -1,
                command if exact_gpu_device::create_key(command).is_some() => 1,
                _ => 0,
            };
        }
        host.submit(frame).map(|()| live)
    };
    advance(&mut renderer, &mut sim, &mut [&mut a, &mut b], 1);
    // View `b` keeps one target of the size while view `a` goes through 500, then
    // gives it up, and `a` goes through 500 more, each then the last of its size.
    let (kept, make, unmake_kept) = shared(5_000);
    submit(&make)?;
    submit(&renderer.frame(&sim, &b, 1.0, kept.clone()))?;
    let mut after = Vec::new();
    for n in 0..1_000 {
        let (target, make, unmake) = shared(n);
        submit(&make)?;
        ensure!(
            renderer.wants_frame(&sim, &a),
            "target {n}: a view whose target was retired wants no frame"
        );
        submit(&renderer.frame(&sim, &a, 1.0, target.clone()))?;
        let retired = renderer.retire(target);
        // With another target of its size alive, only its view is destroyed; the
        // last of its size takes the depth texture and its view with it.
        let destroyed = if n < 500 { 1 } else { 3 };
        ensure!(
            retired.commands.len() == destroyed,
            "target {n}: retiring it destroys {} resources, not {destroyed}",
            retired.commands.len()
        );
        submit(&retired)?;
        after.push(submit(&unmake)?);
        if n == 499 {
            submit(&renderer.retire(kept.clone()))?;
            submit(&unmake_kept)?;
        }
    }
    ensure!(
        after[998] == after[510] && after[498] == after[10],
        "the device holds {} resources after 11 targets, {} after 499, {} after 511 and {} \
         after 999",
        after[10],
        after[498],
        after[510],
        after[998]
    );
    Ok(())
}

#[test]
fn nothing_accumulates_across_a_thousand_targets_made_and_retired() {
    a_retired_target_releases_what_it_held(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_retired_target_that_keeps_its_view_is_refused() {
    refused(
        a_retired_target_releases_what_it_held(Some(RenderFault::RetireKeeps)),
        "target 0: retiring it destroys 0 resources, not 1",
    );
}

// A view that is forgotten leaves nothing.

fn a_forgotten_view_leaves_nothing(fault: Option<RenderFault>) -> Check {
    let crowd = Rect {
        x: 50.0,
        ..Rect::default()
    };
    let mut sim = stage(64);
    let mut renderer = renderer(fault);
    let slots = |renderer: &Renderer, sim: &Sim, view: &View| {
        let report = renderer.report(sim, view, 1.0);
        let overlay = report.seen.iter().filter(|seen| seen.overlay);
        let mut slots: Vec<(u32, Option<PayloadId>)> = overlay
            .map(|seen| (seen.record.pose, seen.record.payload))
            .collect();
        slots.sort();
        slots
    };
    let mut first = view_of(5, 256, 256).with_anchor("crowd", crowd);
    advance(&mut renderer, &mut sim, &mut [&mut first], 1);
    let held = slots(&renderer, &sim, &first);
    ensure!(
        held.len() == 50,
        "the first view's overlay is {} records",
        held.len()
    );
    let before = renderer.counters().records_removed;
    renderer.forget(ViewId(5));
    drop(first);
    // Another view declares the same overlay: it takes the pose slots and the
    // payloads the first left, the lowest free.
    let mut second = view_of(6, 256, 256).with_anchor("crowd", crowd);
    advance(&mut renderer, &mut sim, &mut [&mut second], 1);
    let taken = slots(&renderer, &sim, &second);
    ensure!(
        taken.iter().zip(&held).all(|(a, b)| a.0 == b.0
            && a.1.map(exact_game_render_core::PayloadId::index)
                == b.1.map(exact_game_render_core::PayloadId::index)),
        "a view after a forgotten one takes pose slot {:#x}, not {:#x} which the first left",
        taken[0].0,
        held[0].0
    );
    ensure!(
        renderer.counters().records_removed == before + 50,
        "forgetting a view of 50 records removed {}",
        renderer.counters().records_removed - before
    );
    Ok(())
}

#[test]
fn a_view_that_is_forgotten_frees_its_records_its_payloads_and_its_pose_slots() {
    a_forgotten_view_leaves_nothing(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_a_forgotten_view_that_keeps_its_records_is_refused() {
    refused(
        a_forgotten_view_leaves_nothing(Some(RenderFault::ForgetKeeps)),
        "a view after a forgotten one takes pose slot 0x80000032",
    );
}

// A host's loop in one place.

fn a_hosts_loop_is_one_call(fault: Option<RenderFault>) -> Check {
    let mut sim = stage(4);
    let mut renderer = renderer(fault);
    // Two views whose cameras move: ten units back, one two units a tick along x
    // and one a unit a tick.
    let dolly = |x: f32| Rect {
        x,
        y: 10.0,
        ..Rect::default()
    };
    let mut fast = view_of(0, 256, 256).with_anchor("dolly", dolly(2.0));
    let mut slow = view_of(1, 256, 256).with_anchor("dolly", dolly(1.0));
    let mut host = Host::new(&[[256, 256], [256, 256]]);
    // One call steps three ticks and reads both views after each of the last two;
    // a frame of each is then all there is to do.
    renderer.advance(
        &mut sim,
        &mut [&mut fast, &mut slow],
        3,
        &Settings::default(),
    );
    for (n, (view, speed)) in [(&fast, 2.0), (&slow, 1.0)].into_iter().enumerate() {
        for phase in [0.0, 0.5, 1.0] {
            host.submit(&renderer.frame(&sim, view, phase, target(n as u32, 1)))?;
            // By hand: actor 3 stands at x = 3; the camera was at `speed` times
            // two at the tick before and is at `speed` times three now. A
            // quarter-turn lens ten units back shows 12.8 pixels a unit.
            let camera = speed * (2.0 + phase);
            let x = 128.0 + (3.0 - camera) * 12.8;
            let report = renderer.report(&sim, view, phase);
            let drawn = centre(of(&report, actor(&sim, 3))[0]);
            ensure!(
                (drawn[0] - x).abs() < 1e-3 && (drawn[1] - 128.0).abs() < 1e-3,
                "view {n} at phase {phase} draws actor 3 at {drawn:?}, not at {x}"
            );
        }
        ensure!(
            !renderer.wants_frame(&sim, view),
            "view {n} wants a frame after one at phase 1"
        );
    }
    Ok(())
}

#[test]
fn one_advance_and_a_frame_of_each_view_draw_two_moving_cameras() {
    a_hosts_loop_is_one_call(None).unwrap();
}

#[cfg(debug_assertions)]
#[test]
fn seeded_an_advance_that_runs_each_view_once_is_refused() {
    refused(
        a_hosts_loop_is_one_call(Some(RenderFault::ViewsRunOnce)),
        "view 0 at phase 0 draws actor 3 at",
    );
}

#[cfg(debug_assertions)]
#[test]
fn seeded_whole_frame_uploads_are_refused() {
    refused(
        an_order_change_costs_a_chunk(Some(RenderFault::FrameWhole)),
        "frame uploaded",
    );
}
