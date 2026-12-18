//! Image-only session and consumer exports, selected by the app's generated registry.
pub use exact_apple_inputs::captured;
pub use exact_apple_inputs::{entries as inputs, transport};
use exact_apple_session::captured_session::{read, Session};
use exact_apple_session::{CoreEngine, Measure, SessionLoader, StyledMeasure};
#[cfg(exact_native)]
use exact_apple_session::{ExactReorderRow, ExactReorderRowEmit};
pub use exact_core_scene::Target;
use exact_engine_api::*;
use exact_image_api::*;
use exact_scene as scene;
use scene::{Array, Header, Revision};
use std::{ffi::c_void, ptr, slice};
mod scene_bridge;
pub use scene_bridge::CoreImageScene as ImageScene;
pub mod snapshot {
    include!(concat!(env!("OUT_DIR"), "/snapshot.rs"));
}
pub mod revision {
    include!(concat!(env!("OUT_DIR"), "/revision.rs"));
}
mod observation {
    include!(concat!(env!("OUT_DIR"), "/observation.rs"));
}
use captured::run_captured;
use std::collections::{BTreeSet, VecDeque};

#[repr(C)]
struct ImageSession {
    // The shared exports borrow the base by its selected type.
    base: Session<CoreEngine>,
    images: ImageScene,
    shown: Option<ShownIdentity>,
    pending: VecDeque<Pending>,
    // Protect the live field until the host takes the revision containing its edit.
    unpublished_edits: BTreeSet<(Node, u32)>,
}

enum Pending {
    Engine(Event),
    Shown(ShownIdentity, Target, Event, #[cfg(exact_native)] bool),
}

#[cfg(exact_native)]
type Dispatch = fn(&ImageScene, &mut CoreEngine, ShownIdentity, Target, Event, bool) -> Verdict;
#[cfg(not(exact_native))]
type Dispatch = fn(&ImageScene, &mut CoreEngine, ShownIdentity, Target, Event) -> Verdict;

fn dispatch_shown(
    images: &ImageScene,
    engine: &mut CoreEngine,
    shown: ShownIdentity,
    target: Target,
    event: Event,
    #[cfg(exact_native)] secure: bool,
) -> Verdict {
    images.dispatch_shown(
        engine,
        shown,
        target,
        event,
        #[cfg(exact_native)]
        secure,
    )
}

impl ImageSession {
    fn build<const OPEN: bool>(
        id: u64,
        engine: impl FnOnce() -> Result<CoreEngine, String>,
    ) -> Result<Self, String> {
        Self::build_with_open(id, engine, OPEN.then_some(true))
    }

    fn build_with_open(
        id: u64,
        engine: impl FnOnce() -> Result<CoreEngine, String>,
        open: Option<bool>,
    ) -> Result<Self, String> {
        let base = match engine().and_then(|engine| Session::prepare(engine, open == Some(true))) {
            Err(error) if open.is_some() => Session::failed(error),
            result => result?,
        };
        Ok(Self {
            base,
            images: ImageScene::new(id)?,
            shown: None,
            pending: VecDeque::new(),
            unpublished_edits: BTreeSet::new(),
        })
    }

    fn into_raw(self) -> *mut c_void {
        Box::into_raw(Box::new(self)).cast()
    }

    fn post_shown<const SKIP_TARGET: bool>(
        &mut self,
        shown: ShownIdentity,
        target: Target,
        event: Event,
        #[cfg(exact_native)] field: bool,
        queued: &mut bool,
    ) -> bool {
        *queued = false;
        if self.shown != Some(shown) || (!SKIP_TARGET && !self.accepts_shown_target(target)) {
            return true;
        }
        #[cfg(exact_native)]
        let secure = field && self.shown_field_secure(target);
        *queued = self.post_pending(event, |event| {
            Pending::Shown(
                shown,
                target,
                event,
                #[cfg(exact_native)]
                secure,
            )
        });
        *queued
    }

    #[cfg(exact_native)]
    fn shown_field_secure(&self, target: Target) -> bool {
        let shown = self.images.producer.snapshot();
        shown
            .item(target.node)
            .is_some_and(|item| item.node.generation == target.generation)
            && shown
                .row::<scene::FieldHints>(target.node)
                .is_some_and(|(field, _)| field.secure != 0)
    }

    fn accepts_shown_target(&mut self, target: Target) -> bool {
        let held = scene::Target::new(target.revision, target.node, target.generation);
        self.images.producer.snapshot().resolve(&held).is_ok()
            && self.base.engine().is_ok_and(|engine| {
                engine.engine.node_generation(target.node) == Some(target.generation)
            })
    }

    fn post_pending(&mut self, event: Event, pending: impl FnOnce(Event) -> Pending) -> bool {
        let engine = match self.base.engine() {
            Ok(engine) => engine,
            Err(error) => return self.base.record(Err(error)),
        };
        // Reserve an ordinary queue position before moving any of the earlier records.
        let verdict = reserve_input(engine, self.pending.len(), event);
        if verdict != Verdict::Queued {
            return self.base.record(Err(post_error(verdict)));
        }
        let mut posted = engine.engine.take_posted_events();
        let event = posted.pop().expect("queued input was appended");
        self.pending.extend(posted.into_iter().map(Pending::Engine));
        self.pending.push_back(pending(event));
        self.base.record(Ok(()))
    }

    fn run_next<const SEED: u8>(
        &mut self,
        dispatch: Option<Dispatch>,
    ) -> Result<(Verdict, bool), String> {
        let Some(pending) = self.pending.front() else {
            return run_captured(&mut self.base, Engine::run);
        };
        let engine = self.base.engine()?;
        // Records arriving after the current front stay parked while it runs.
        let ordered = !cfg!(test) || SEED != POP_THEN_POST;
        #[allow(unused_mut)]
        let mut later = ordered.then(|| engine.engine.take_posted_events());
        let result = match pending {
            Pending::Engine(event) => {
                let verdict = engine.post(event.clone());
                if verdict == Verdict::Queued {
                    run_captured(&mut self.base, Engine::run)
                } else {
                    Err(post_error(verdict))
                }
            }
            Pending::Shown(shown, target, event, ..) => {
                let (shown, target, event) = (*shown, *target, event.clone());
                #[cfg(exact_native)]
                let Pending::Shown(_, _, _, secure) = pending
                else {
                    unreachable!("a shown record carries its field's privacy");
                };
                #[cfg(test)]
                if SEED == POP_THEN_POST {
                    let verdict = engine.post(event);
                    if verdict != Verdict::Queued {
                        return Err(post_error(verdict));
                    }
                    self.pending.pop_front();
                    return run_captured(&mut self.base, Engine::run);
                }
                #[cfg(test)]
                if SEED == DUPLICATE_INPUT {
                    later
                        .get_or_insert_with(Default::default)
                        .insert(0, event.clone());
                }
                let images = &self.images;
                run_captured(&mut self.base, |loaded| {
                    dispatch.expect("the companion selected shown input")(
                        images,
                        &mut loaded.engine,
                        shown,
                        target,
                        event,
                        #[cfg(exact_native)]
                        *secure,
                    )
                })
            }
        };
        if let Some(mut later) = later {
            let extra = self.base.engine()?.engine.take_posted_events();
            later.extend(extra);
            self.base.engine()?.engine.restore_posted_events(later);
        }
        if let Ok((verdict, _)) = result {
            if let (Verdict::Accepted, Pending::Shown(_, target, Event::Text { .. }, ..)) =
                (verdict, pending)
            {
                self.unpublished_edits
                    .insert((target.node, target.generation));
            }
            if verdict != Verdict::OutOfOrder {
                self.pending.pop_front();
            }
        }
        result
    }

    fn run<const SEED: u8>(
        &mut self,
        dispatch: Option<Dispatch>,
        ran: &mut bool,
    ) -> Result<Verdict, String> {
        let (verdict, recorded) = self.run_next::<SEED>(dispatch)?;
        *ran |= recorded;
        match verdict {
            Verdict::Accepted
            | Verdict::Idle
            | Verdict::Dropped
            | Verdict::WrongSession
            | Verdict::StaleGeneration => Ok(verdict),
            v => Err(format!("turn {v:?}; inspect the image input and queue")),
        }
    }

    #[cfg(any(not(feature = "shown-archive"), feature = "reports", test))]
    fn drain<const SEED: u8>(
        &mut self,
        dispatch: Option<Dispatch>,
        ran: &mut bool,
    ) -> Result<(), String> {
        while !self.pending.is_empty() || self.base.engine()?.engine.posted_len() != 0 {
            self.run::<SEED>(dispatch, ran)?;
        }
        Ok(())
    }

    fn take(&mut self, accessible: bool) -> *mut c_void {
        let result = self
            .base
            .engine()
            .and_then(|e| self.images.take_with_access(&mut e.engine, accessible));
        self.finish_take(result)
    }

    #[cfg(feature = "reports")]
    fn take_paired(&mut self, accessible: bool) -> *mut c_void {
        let result = self.base.engine().and_then(|e| {
            self.images
                .take_paired_with_access(&mut e.engine, accessible)
        });
        self.finish_take(result)
    }

    fn finish_take(&mut self, result: Result<Option<scene::Revision>, String>) -> *mut c_void {
        match result {
            Ok(r) => {
                if r.is_some() || !self.images.producer.taken {
                    self.unpublished_edits.clear();
                }
                r.map_or(ptr::null_mut(), |r| Box::into_raw(Box::new(r)).cast())
            }
            Err(error) => {
                self.base.record(Err(error));
                ptr::null_mut()
            }
        }
    }
}

fn post_error(verdict: Verdict) -> String {
    format!("post {verdict:?}; retry input when the queue has room")
}

/// Construct the development resident and its image publication as one owner.
pub fn resident_image_session(
    id: u64,
    engine: impl FnOnce() -> Result<CoreEngine, String>,
) -> Result<*mut c_void, String> {
    let mut session = ImageSession::build::<false>(id, engine)?;
    session.base.keep_turns();
    Ok(session.into_raw())
}

unsafe fn capture(s: &mut ImageSession) -> *mut ShownIdentity {
    let raw = captured::capture_shown(&mut s.base);
    if !raw.is_null() {
        s.shown = Some(*raw);
    }
    raw
}

/// # Safety
/// Records and arena are readable; the session is exclusive. Called on a posted host turn.
unsafe fn sizes(
    s: &mut ImageSession,
    records: *const scene::NaturalImageSize,
    n: usize,
    arena: *const u8,
    len: usize,
) -> bool {
    if n == 0 {
        return true;
    }
    // A batch of cleared sources has an empty arena, which may be null.
    if records.is_null() || (arena.is_null() && len != 0) {
        return s.base.record(Err(
            "image size records and source arena must be present; report the shown source".into(),
        ));
    }
    let bytes: &[u8] = if len == 0 {
        &[]
    } else {
        slice::from_raw_parts(arena, len)
    };
    let mut sizes = Vec::with_capacity(n);
    for r in slice::from_raw_parts(records, n) {
        let text = bytes
            .get(r.source_offset as usize..)
            .and_then(|b| b.get(..r.source_count as usize))
            .and_then(|b| std::str::from_utf8(b).ok());
        let Some(source) = text else {
            return s.base.record(Err(
                "image size source is outside its UTF-8 arena; report the shown source".into(),
            ));
        };
        sizes.push(ImageSize {
            session: r.session,
            revision: r.revision,
            node: r.node,
            generation: r.generation,
            source: source.into(),
            width: r.width,
            height: r.height,
        });
    }
    let v = s.base.engine().ok().map_or(Verdict::Ended, |e| {
        s.images.sizes::<0>(&mut e.engine, &sizes)
    });
    s.base.record(match v {
        Verdict::Accepted | Verdict::Idle | Verdict::Dropped => Ok(()),
        v => Err(format!(
            "image size {v:?}; report positive finite dimensions for the shown source, or zero for a cleared one"
        )),
    })
}
/// # Safety
/// A live exclusive image session and readable shown target on its owning thread.
/// Copy the borrowed UTF-8 during each callback without re-entering the session.
#[no_mangle]
pub unsafe extern "C" fn exact_images_ahead(
    raw: *mut c_void,
    list: u32,
    picture: *const Target,
    forward: bool,
    context: *mut c_void,
    emit: extern "C" fn(*mut c_void, *const u8, usize),
) {
    let s = &mut *raw.cast::<ImageSession>();
    let target = *picture;
    let shown = s.images.producer.snapshot();
    let Some(port) = shown.item(list) else { return };
    if shown.header.revision != target.revision
        || shown.inert(target.node)
        || !shown
            .item(target.node)
            .is_some_and(|p| p.node.generation == target.generation)
        || port.node.flags & scene::flag::SCROLLS == 0
    {
        return;
    }
    let Ok(owner) = s.base.engine() else { return };
    if !owner
        .engine
        .image_scroll_visible(list, port.node.generation)
        || owner.engine.node_generation(target.node) != Some(target.generation)
    {
        return;
    }
    if let Some(urls) = owner.engine.next_image_sources(list, target.node, forward) {
        for url in urls {
            emit(context, url.as_ptr(), url.len());
        }
    }
}

/// # Safety
/// Image consumer and count are live; bytes last until its next apply.
#[no_mangle]
pub unsafe extern "C" fn exact_images_snapshot_source(
    raw: *const c_void,
    node: u32,
    count: *mut usize,
) -> *const u8 {
    let value = (*raw.cast::<snapshot::Held>())
        .scene
        .row::<scene::ImageSource>(node)
        .map_or("", |(_, s)| s.as_str());
    *count = value.len();
    value.as_ptr()
}

#[cfg(any(feature = "reports", test))]
const SKIP_EARLIER_INPUT: u8 = 1;
#[cfg(any(feature = "reports", test))]
const KERNEL_SLOT_ONLY: u8 = 2;
#[cfg(any(feature = "reports", test))]
const REFUSE_DROPPED_SCROLL: u8 = 3;
#[cfg(any(feature = "reports", test))]
const ALLOW_OLD_SCROLL: u8 = 4;
const POP_THEN_POST: u8 = 5;
#[cfg(test)]
const DUPLICATE_INPUT: u8 = 6;

#[cfg(any(feature = "reports", test))]
unsafe fn scroll_input<const SEED: u8>(
    s: &mut ImageSession,
    dispatch: Option<Dispatch>,
    session: u64,
    target: *const Target,
    offset: f64,
    maximum: f64,
    completed: bool,
) -> bool {
    let t = *target;
    let header = s.images.producer.snapshot().header;
    if session != header.session || !offset.is_finite() || !maximum.is_finite() || maximum < 0. {
        return s.base.record(Err(
            "invalid image scroll; report a finite offset and valid range from the current session"
                .into(),
        ));
    }
    if SEED != SKIP_EARLIER_INPUT {
        if let Err(error) = s.drain::<SEED>(dispatch, &mut false) {
            return s.base.record(Err(error));
        }
    }
    let result = s.base.engine().and_then(|e| {
        let resolved = if SEED == KERNEL_SLOT_ONLY {
            e.engine.node_generation(t.node) == Some(t.generation)
        } else if SEED == ALLOW_OLD_SCROLL {
            s.images.scroll_target::<true>(&e.engine, t)?
        } else {
            s.images.scroll_target::<false>(&e.engine, t)?
        };
        let (record, value) = exact_engine_api::scroll_observation(
            session,
            header.generation,
            t,
            offset,
            maximum,
            completed,
        );
        Ok(e.engine.image_scroll(record, value, resolved))
    });
    match result {
        Ok(Verdict::Accepted | Verdict::Idle) => s.base.run(),
        Ok(Verdict::Dropped) if SEED != REFUSE_DROPPED_SCROLL => true,
        Ok(v) => s
            .base
            .record(Err(format!("scroll {v:?}; inspect the engine record"))),
        Err(error) => s.base.record(Err(error)),
    }
}

#[cfg(test)]
#[path = "../export.rs"]
mod export;

#[cfg(not(exact_apple_canvas))]
mod entries;
#[cfg(not(exact_apple_canvas))]
pub use entries::selected::*;
#[cfg(all(test, not(feature = "shown-archive")))]
#[path = "../tests/scroll/check.rs"]
mod scroll_tests;

#[cfg(exact_native)]
impl ImageSession {
    fn post_native(
        &mut self,
        shown: ShownIdentity,
        target: Target,
        event: Event,
        queued: &mut bool,
    ) -> bool {
        *queued = false;
        if self.shown != Some(shown) {
            return true;
        }
        let result = (|| {
            let Event::Native { kind, value, .. } = &event else {
                return Err("native queue requires a native input".to_string());
            };
            let engine = self.base.engine()?;
            let key = *kind == exact_core_scene::NativeEvent::Key;
            if let Some(bound) = engine.engine.key_payload_bound() {
                bound(*kind, value.len())?;
            }
            let verdict = reserve_input(
                engine,
                self.pending.len(),
                Event::Press { node: target.node },
            );
            if verdict != Verdict::Queued {
                return Err(post_error(verdict));
            }
            let mut queue = engine.engine.take_posted_events();
            queue.pop().expect("the native reservation was appended");
            self.pending.extend(queue.into_iter().map(Pending::Engine));
            let secure = key && self.shown_field_secure(target);
            self.pending
                .push_back(Pending::Shown(shown, target, event, secure));
            Ok(())
        })();
        match result {
            Ok(()) => {
                *queued = true;
                true
            }
            Err(error) => self.base.record(Err(error)),
        }
    }
}

#[cfg(exact_native)]
fn reserve_input(engine: &mut SessionLoader<CoreEngine>, held: usize, event: Event) -> Verdict {
    if held == 0 {
        return engine.post(event);
    }
    let posted = engine.engine.posted_len();
    // Account for earlier companion records using the engine's queue limit.
    // The temporary entries never leave this borrow or reach dispatch.
    for _ in 0..held {
        if engine.post(Event::Back) != Verdict::Queued {
            break;
        }
    }
    let verdict = engine.post(event);
    let mut queue = engine.engine.take_posted_events();
    let input =
        (verdict == Verdict::Queued).then(|| queue.pop().expect("the reserved input was appended"));
    queue.truncate(posted);
    queue.extend(input);
    engine.engine.restore_posted_events(queue);
    verdict
}

#[cfg(not(exact_native))]
#[inline(always)]
fn reserve_input(engine: &mut SessionLoader<CoreEngine>, _held: usize, event: Event) -> Verdict {
    engine.post(event)
}

#[cfg(all(test, exact_native, not(feature = "reports")))]
mod input_order_tests;

impl ImageSession {
    fn field_edit_queued(&mut self, target: Target) -> bool {
        use exact_core_scene::{Observed, Phase};
        self.pending.iter().any(|pending| match pending {
            Pending::Shown(_, shown, Event::Text { .. }, ..) => {
                shown.node == target.node && shown.generation == target.generation
            }
            Pending::Engine(Event::Text { node, .. }) if *node == target.node => {
                self.base.engine().is_ok_and(|loaded| {
                    loaded
                        .engine
                        .node_generation(*node)
                        .is_none_or(|generation| generation == target.generation)
                })
            }
            Pending::Engine(Event::Shown {
                generation, input, ..
            }) => {
                *generation == target.generation
                    && matches!(input.as_ref(), Event::Text { node, .. } if *node == target.node)
            }
            Pending::Engine(Event::Observed { record, .. }) => {
                record.session == self.images.producer.snapshot().header.session
                    && record.node == target.node
                    && record.node_generation == target.generation
                    && matches!(
                        (Observed::of(record.kind), Phase::of(record.phase)),
                        (
                            Some(Observed::Value),
                            Some(Phase::Began | Phase::Changed | Phase::Completed)
                        ) | (Some(Observed::Composition), Some(Phase::Completed))
                    )
            }
            _ => false,
        }) || self
            .unpublished_edits
            .contains(&(target.node, target.generation))
            || self.base.field_edit_queued(target)
    }
}

#[cfg(all(test, not(exact_apple_canvas)))]
mod report_identity_tests;
