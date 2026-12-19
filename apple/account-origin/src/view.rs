//! The session view's entries for an account product (LLP 1172.009 E15). `Links.swift` names
//! these for the session's own (`exact_session_take = exact_account_view_take`, …), every
//! entry the session view, its fields and its scroll reports call, so the view presents the
//! door's shown engine through the revision applier every product uses and no entry of
//! another origin's view ever reads this one. A view is made for one mount: once the door
//! shows another engine, every entry of the old view is refused and changes nothing, so a
//! draft typed under one login never reaches another's engine. An entry that runs the engine
//! asks the host to pump, which carries what it released, and forgets the turns it recorded.
use crate::host::AccountOrigin;
use exact_apple_session::identifiers::{self, Cursor, Receive};
use exact_auth_door::AccountEngine;
use exact_engine_api::{Engine, Event, Verdict, Viewport};
use exact_scene::{Acknowledgement, Target};
use exact_secrets::LeasedBackend;
use exact_store_api::StoreDirectory;
use std::{ffi::c_void, ptr::NonNull, slice};

/// What a view reaches of its origin.
pub(crate) trait Shown {
    fn engine_for(&mut self, mount: u64) -> Result<&mut AccountEngine, String>;
    /// Ask the host to pump.
    fn woke(&self);
}

impl<B: LeasedBackend + 'static, D: StoreDirectory + 'static> Shown for AccountOrigin<B, D> {
    fn engine_for(&mut self, mount: u64) -> Result<&mut AccountEngine, String> {
        AccountOrigin::engine_for(self, mount)
    }

    fn woke(&self) {
        self.wake();
    }
}

/// One session view's handle on its origin, for the mount it was made for. The pointer comes
/// from the origin's own allocation, never from a borrow of it, so no later borrow of the
/// origin by another entry invalidates it.
pub(crate) struct View {
    origin: NonNull<dyn Shown>,
    mount: u64,
    error: String,
    output: String,
    /// The host's clock reading where the engine's session clock reads zero.
    base: f64,
}

impl<B: LeasedBackend + 'static, D: StoreDirectory + 'static> AccountOrigin<B, D> {
    /// A handle for a session view of the engine `origin` shows now, which the view frees
    /// with `exact_account_view_free`.
    ///
    /// # Safety
    /// `origin` is live, and outlives every view made from it.
    pub unsafe fn view(origin: NonNull<Self>) -> *mut c_void {
        let mount = origin.as_ref().mount();
        let view = View {
            origin,
            mount,
            error: String::new(),
            output: String::new(),
            base: 0.,
        };
        Box::into_raw(Box::new(view)).cast()
    }
}

impl View {
    fn origin(&mut self) -> &mut dyn Shown {
        // SAFETY: the host frees every view before its origin, and calls each entry on the
        // pumping thread, so no other borrow of the origin is live during one.
        unsafe { self.origin.as_mut() }
    }

    /// Run `f` on the view's engine, keeping its refusal for `exact_account_view_error`.
    fn call<T>(&mut self, f: impl FnOnce(&mut AccountEngine) -> Result<T, String>) -> Option<T> {
        let mount = self.mount;
        let result = self.origin().engine_for(mount).and_then(f);
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.error = error;
                None
            }
        }
    }

    fn verdict(
        &mut self,
        remedy: &str,
        f: impl FnOnce(&mut AccountEngine) -> Verdict,
        accepted: &[Verdict],
    ) -> bool {
        self.call(|engine| {
            let verdict = f(engine);
            accepted
                .contains(&verdict)
                .then_some(())
                .ok_or_else(|| format!("{verdict:?}; {remedy}"))
        })
        .is_some()
    }

    /// Run the engine, forget the turns it recorded, and ask the host to pump what it
    /// released.
    fn run(&mut self) -> bool {
        let accepted = [Verdict::Accepted, Verdict::Idle, Verdict::Dropped];
        let ran = self.verdict("inspect the engine record", Engine::run, &accepted);
        self.prune();
        if ran {
            self.origin().woke();
        }
        ran
    }

    /// Forget every turn the engine recorded: the host reads none back.
    fn prune(&mut self) {
        let _ = self.call(|engine| {
            engine.forget_turns(engine.next_turn_index());
            Ok(())
        });
    }

    fn input(&mut self, target: Target, input: Event) -> bool {
        let shown = Event::Shown {
            revision: target.revision,
            generation: target.generation,
            input: Box::new(input),
        };
        let remedy = "post input against its displayed target";
        self.verdict(remedy, |engine| engine.post(shown), &[Verdict::Queued])
    }
}

fn read<'a>(bytes: *const u8, len: usize) -> Result<&'a str, String> {
    let bytes = match len {
        0 => &[],
        // SAFETY: the applier lends this buffer for the duration of the entry.
        _ => unsafe { slice::from_raw_parts(bytes, len) },
    };
    std::str::from_utf8(bytes).map_err(|e| format!("{e}; supply UTF-8"))
}

macro_rules! entry {
    ($name:ident($view:ident $(, $argument:ident : $type:ty)*) -> $out:ty $body:block) => {
        /// # Safety
        /// The applier calls on main with a live, exclusive view and readable inputs.
        #[no_mangle]
        pub unsafe extern "C" fn $name(raw: *mut c_void, $($argument: $type),*) -> $out {
            let $view = &mut *raw.cast::<View>();
            $body
        }
    };
}

entry!(exact_account_view_open(v, url: *const u8, len: usize) -> bool {
    v.call(|engine| {
        let url = read(url, len)?;
        let url = exact_apple_session::strip_app_scheme(url);
        engine
            .open(&url)
            .map_err(|e| format!("unknown location {url}: {e:?}; open exact3:///"))
    })
    .is_some()
});

entry!(exact_account_view_live_clock(v, now: extern "C" fn() -> f64) -> bool {
    // The door opened the engine: the host's reading now is where its clock reads its own.
    let start = v
        .call(|engine| Ok(engine.is_open().then(|| engine.now_ms())))
        .flatten();
    let base = now() - start.unwrap_or(0.);
    v.base = base;
    let clock = move || now() - base;
    let remedy = "lend the clock to an open account session";
    v.verdict(remedy, |engine| engine.live_clock(Box::new(clock)), &[Verdict::Accepted])
});

entry!(exact_account_view_deadline(v, now: f64, at: *mut f64, leeway: *mut f64) -> bool {
    let due = v.call(|engine| {
        if !engine.is_open() {
            return Err("no session is open".into());
        }
        Ok(engine.timer_deadline())
    });
    let Some((due, tolerance)) = due.flatten() else {
        return false;
    };
    let when = v.base + due;
    let wait = (when - now).max(0.);
    (*at, *leeway) = (when, tolerance.max(wait / 10.));
    true
});

entry!(exact_account_view_wake(v, now: f64) -> bool {
    let cutoff = now - v.base;
    let due = v.call(|engine| {
        Ok(engine
            .is_open()
            .then(|| engine.timer_deadline().map(|(due, _)| due))
            .flatten())
    });
    if !due.flatten().is_some_and(|due| due <= cutoff) {
        return true;
    }
    let accepted = [Verdict::Accepted, Verdict::Idle];
    let ran = v.verdict("advance the clock to the wake", |e| e.clock_to(cutoff), &accepted);
    if ran {
        v.origin().woke();
    }
    ran
});

entry!(exact_account_view_resize(v, width: f32, height: f32, font: f32) -> bool {
    v.verdict(
        "supply positive finite viewport and body font",
        |engine| engine.resize(Viewport { width, height, font }),
        &[Verdict::Accepted],
    )
});

entry!(exact_account_view_run(v) -> bool { v.run() });

entry!(exact_account_view_take(v) -> *mut c_void {
    v.call(Engine::take_revision)
        .flatten()
        .map_or(std::ptr::null_mut(), |revision| Box::into_raw(Box::new(revision)).cast())
});

entry!(exact_account_view_take_delivery_check(v) -> bool {
    let mount = v.mount;
    v.origin().engine_for(mount).is_ok_and(|engine| engine.take_delivery_check())
});

entry!(exact_account_view_delivery_checked(v, status: u8, seq: u64, staged: bool) -> bool {
    v.verdict("check the delivery state", |engine| engine.delivery_checked(status, seq, staged), &[Verdict::Accepted])
});

entry!(exact_account_view_take_haptics(v, context: *mut c_void, emit: exact_apple_session::HapticEmit) -> () {
    let mount = v.mount;
    if let (Some(emit), Ok(engine)) = (emit, v.origin().engine_for(mount)) {
        engine.take_haptics(|kind| emit(context, kind));
    }
});

entry!(exact_account_view_identifiers(v, cursor: *mut Cursor, context: *mut c_void, receive: Receive) -> *mut Cursor {
    let mount = v.mount;
    match v.origin().engine_for(mount).ok().filter(|engine| engine.is_open()) {
        Some(engine) => identifiers::read_test_identifiers(
            |since, emit| engine.engine().test_identifiers(since, |s, i, n| emit(s, i, n)),
            cursor,
            context,
            receive,
        ),
        None => cursor,
    }
});

entry!(exact_account_view_error(v, len: *mut usize) -> *const u8 {
    v.output = std::mem::take(&mut v.error);
    *len = v.output.len();
    v.output.as_ptr()
});

entry!(exact_account_view_acknowledge(v, ack: *const Acknowledgement) -> bool {
    let ack = *ack;
    v.verdict("acknowledge the revision presented", |e| e.acknowledge(ack), &[Verdict::Accepted])
});

entry!(exact_account_view_refuse(v, ack: *const Acknowledgement) -> bool {
    let ack = *ack;
    v.verdict("refuse the revision in flight", |e| e.refuse(ack), &[Verdict::Accepted])
});

entry!(exact_account_view_scrolled(v, session: u64, generation: u32, target: *const Target, offset: f64, maximum: f64, completed: bool) -> bool {
    let (record, value) =
        exact_engine_api::scroll_observation(session, generation, *target, offset, maximum, completed);
    let remedy = "check the displayed scroll target";
    let posted = v.verdict(remedy, |e| e.post(Event::Observed { record, value }), &[Verdict::Queued]);
    posted && v.run()
});

entry!(exact_account_view_press(v, target: *const Target) -> bool {
    let target = *target;
    v.input(target, Event::Press { node: target.node })
});

entry!(exact_account_view_text(v, target: *const Target, bytes: *const u8, len: usize) -> bool {
    let target = *target;
    match read(bytes, len) {
        Ok(text) => v.input(target, Event::Text { node: target.node, text: text.into() }),
        Err(error) => {
            v.error = error;
            false
        }
    }
});

entry!(exact_account_view_field_edit_queued(v, node: u32, generation: u32) -> bool {
    let target = Target::new(0, node, generation);
    v.call(|engine| Ok(engine.engine().field_edit_queued(target))).unwrap_or(false)
});

entry!(exact_account_view_scroll_quiet(v, node: u32, min: *mut f64, max: *mut f64) -> bool {
    let quiet = v.call(|engine| Ok(engine.engine().scroll_quiet_interval(node)));
    let Some((lo, hi)) = quiet.flatten() else {
        return false;
    };
    (*min, *max) = (lo, hi);
    true
});

// The door's engine reads its scroll reports at rest, so whether a scroll is a person's own
// changes nothing it does.
entry!(exact_account_view_scroll_interactive(v, active: bool) -> () {
    let _ = (v, active);
});

// The door's engine never rebinds a row to another key, so no image or scroll view of a
// row is ever renewed for the host to reset.
entry!(exact_account_view_take_renewed(v, context: *mut c_void, emit: extern "C" fn(*mut c_void, u32)) -> () {
    let _ = (v, context, emit);
});

/// # Safety
/// The applier owns the view, transfers it once and calls nothing on it after.
#[no_mangle]
pub unsafe extern "C" fn exact_account_view_free(raw: *mut c_void) {
    drop(Box::from_raw(raw.cast::<View>()));
}
