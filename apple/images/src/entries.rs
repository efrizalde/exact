use super::*;

macro_rules! constructor {
    ($prefix:literal, $name:ident, $symbol:literal, $factory:ident, $measure:ty) => {
        constructor!(@entry $prefix, $name, $symbol, $factory, $measure);
    };
    (@entry $prefix:literal, $name:ident, $symbol:literal, $factory:ident, $measure:ty $(, $select:path)?) => {
        /// # Safety
        /// Plan and callback follow exact_session_create. Links transfers once.
        #[export_name = concat!($prefix, $symbol)]
        pub unsafe extern "C" fn $name(
            bytes: *const u8,
            len: usize,
            id: u64,
            width: f32,
            height: f32,
            font: f32,
            measure: $measure,
            links: *mut c_void,
        ) -> *mut c_void {
            let open = if links.is_null() {
                true
            } else {
                (*links.cast::<exact_apple_session::links::Registry>()).open_at_creation
            };
            SelectedSession::build_with_open(id, || {
                captured::$factory(
                    (bytes, len),
                    id,
                    Viewport {
                        width,
                        height,
                        font,
                    },
                    measure,
                    links,
                )$(.and_then($select))?
            }, Some(open))
            .map_or(ptr::null_mut(), ImageSession::into_raw)
        }
    };
}

macro_rules! companion {
    ($module:ident, $prefix:literal, $dispatch:expr; $($extra:ident),*) => {
        pub mod $module {
            use super::*;
            type SelectedSession = ImageSession;
            const DISPATCH: Option<Dispatch> = $dispatch;

            constructor!($prefix, exact_images_create, "create", unstyled_engine, Option<Measure>);
            constructor!($prefix, exact_images_create_styled, "create_styled", styled_engine, StyledMeasure);
            constructor!($prefix, exact_images_create_inputs, "create_inputs", unstyled_engine, Option<Measure>);
            constructor!($prefix, exact_images_create_styled_inputs, "create_styled_inputs", styled_engine, StyledMeasure);

            /// # Safety
            /// On the owning thread, pass a live, exclusive image session from this constructor family.
            /// Release any returned revision with `exact_images_revision_release`.
            #[export_name = concat!($prefix, "take")]
            pub unsafe extern "C" fn exact_images_take(raw: *mut c_void) -> *mut c_void {
                (*raw.cast::<SelectedSession>()).take(false)
            }

            /// # Safety
            /// Pass a live image session from this constructor family, with exclusive access while
            /// the owning thread collects the revision and its accessibility data.
            /// Release any returned revision with `exact_images_revision_release`.
            #[export_name = concat!($prefix, "take_accessible")]
            pub unsafe extern "C" fn exact_images_take_accessible(raw: *mut c_void) -> *mut c_void {
                (*raw.cast::<SelectedSession>()).take(true)
            }

            /// # Safety
            /// On the owning thread, pass a live, exclusive image session from this constructor family.
            /// Release any returned revision with `exact_images_revision_release`.
            #[cfg(feature = "reports")]
            #[export_name = concat!($prefix, "take_paired")]
            pub unsafe extern "C" fn exact_images_take_paired(raw: *mut c_void) -> *mut c_void {
                (*raw.cast::<SelectedSession>()).take_paired(false)
            }

            /// # Safety
            /// Pass a live image session from this constructor family, with exclusive access while
            /// the owning thread collects the revision and its accessibility data.
            /// Release any returned revision with `exact_images_revision_release`.
            #[cfg(feature = "reports")]
            #[export_name = concat!($prefix, "take_accessible_paired")]
            pub unsafe extern "C" fn exact_images_take_accessible_paired(raw: *mut c_void) -> *mut c_void {
                (*raw.cast::<SelectedSession>()).take_paired(true)
            }

            /// # Safety
            /// On the owning thread, pass null or transfer the image session pointer from this
            /// constructor family exactly once, after all session borrows have ended.
            #[export_name = concat!($prefix, "free")]
            pub unsafe extern "C" fn exact_images_free(raw: *mut c_void) {
                if !raw.is_null() {
                    drop(Box::from_raw(raw.cast::<SelectedSession>()));
                }
            }

            /// # Safety
            /// On the owning thread, pass a live, exclusive image session from this constructor
            /// family and a readable, aligned acknowledgement outside its storage.
            #[export_name = concat!($prefix, "acknowledge")]
            pub unsafe extern "C" fn exact_images_acknowledge(raw: *mut c_void, ack: *const Acknowledgement) -> bool {
                let s = &mut *raw.cast::<SelectedSession>();
                let verdict = match s.base.engine() {
                    Ok(loaded) => s.images.acknowledge(&mut loaded.engine, *ack),
                    Err(_) => Verdict::Ended,
                };
                s.base.record_acknowledgement(match verdict {
                    Verdict::Accepted => Ok(()),
                    v => Err(format!("image acknowledgement {v:?}; acknowledge the revision presented")),
                })
            }

            /// # Safety
            /// The session and receipt are live. The receiver must not reenter the session.
            #[export_name = concat!($prefix, "acknowledge_host_commands")]
            pub unsafe extern "C" fn acknowledge_host_commands(
                raw: *mut c_void, shown: *const Acknowledgement, context: *mut c_void,
                receive: Option<unsafe extern "C" fn(*mut c_void, u32, u32)>,
            ) -> u32 {
                let (Some(s), Some(ack)) = (raw.cast::<SelectedSession>().as_mut(), shown.as_ref()) else { return 0 };
                let Some(inner) = s.images.command_receipt(*ack) else { return 0 };
                let Ok(loaded) = s.base.engine() else { return 0 };
                exact_apple_session::window::deliver_host_commands(&mut loaded.engine, Some(inner), context, receive)
            }

            /// # Safety
            /// The owning thread must have exclusive access to a live image session from this
            /// constructor family. The refusal record must be readable, aligned and separate from it.
            #[export_name = concat!($prefix, "refuse")]
            pub unsafe extern "C" fn exact_images_refuse(raw: *mut c_void, ack: *const Acknowledgement) -> bool {
                let s = &mut *raw.cast::<SelectedSession>();
                let verdict = match s.base.engine() {
                    Ok(loaded) => s.images.refuse(&mut loaded.engine, *ack),
                    Err(_) => Verdict::Ended,
                };
                match verdict {
                    Verdict::Accepted => s.base.record(Ok(())),
                    v => s.base.record(Err(format!("image refusal {v:?}; refuse the revision in flight"))),
                }
            }

            /// # Safety
            /// Pass a live, exclusive image session from this constructor family on its owning thread.
            /// For a nonempty batch, each non-null buffer must be readable for its declared extent
            /// (`n` aligned records or `len` bytes) in one allocation outside the session.
            #[export_name = concat!($prefix, "sizes")]
            pub unsafe extern "C" fn exact_images_sizes(
                raw: *mut c_void, records: *const scene::NaturalImageSize, n: usize,
                arena: *const u8, len: usize,
            ) -> bool {
                sizes(&mut *raw.cast::<SelectedSession>(), records, n, arena, len)
            }

            /// # Safety
            /// Keep a live image session from this constructor family exclusive to the owning thread
            /// for the whole run, including any platform callbacks.
            #[export_name = concat!($prefix, "run")]
            pub unsafe extern "C" fn exact_images_run(raw: *mut c_void) -> bool {
                let s = &mut *raw.cast::<SelectedSession>();
                match s.run::<0>(DISPATCH, &mut false) {
                    Ok(Verdict::WrongSession | Verdict::StaleGeneration | Verdict::Dropped) => true,
                    result => s.base.record(result.map(|_| ())),
                }
            }

            /// # Safety
            /// On the owning thread, pass a live, exclusive image session from this constructor
            /// family and a readable, aligned target outside the session's storage.
            #[cfg(any(feature = "reports", test))]
            #[export_name = concat!($prefix, "scrolled")]
            pub unsafe extern "C" fn scroll(
                raw: *mut c_void,
                session: u64,
                target: *const Target,
                offset: f64,
                maximum: f64,
                completed: bool,
            ) -> bool {
                scroll_input::<0>(
                    &mut *raw.cast::<SelectedSession>(), DISPATCH, session, target, offset, maximum, completed,
                )
            }

            /// # Safety
            /// The owning thread holds a live, exclusive image session and a readable,
            /// aligned target outside it. Sequence zero reports a gesture epoch.
            #[cfg(all(exact_native, any(feature = "reports", test)))]
            #[export_name = concat!($prefix, "placed")]
            pub unsafe extern "C" fn placed(
                raw: *mut c_void, session: u64, publication_generation: u32, target: *const Target,
                sequence: u32, epoch: u32, run: u32, applied: f64, offset: f64, cancelled: bool,
            ) -> bool {
                let s = &mut *raw.cast::<SelectedSession>();
                if let Err(error) = s.drain::<0>(DISPATCH, &mut false) {
                    return s.base.record(Err(error));
                }
                // Ignore answers for a retired image revision. The displayed one can span several core revisions.
                let mut target = *target;
                let Some(revision) = s.images.inner_revision(target.revision) else {
                    return true;
                };
                target.revision = revision;
                let (record, value) = placement_observation(
                    session, publication_generation, target, [sequence, epoch, run], applied, offset, cancelled,
                );
                s.base.post(Event::Observed { record, value }) && s.base.run()
            }

            $(entry!($extra, $prefix);)*
        }
    };
}

macro_rules! entry {
    (shown, $prefix:literal) => {
        #[export_name = concat!($prefix, "run_shown")]
        unsafe extern "C" fn run_shown(raw: *mut c_void, ran: *mut bool) -> bool {
            let s = &mut *raw.cast::<SelectedSession>();
            *ran = false;
            match s.run::<0>(DISPATCH, &mut *ran) {
                Ok(Verdict::WrongSession | Verdict::StaleGeneration | Verdict::Dropped) => true,
                result => s.base.record(result.map(|_| ())),
            }
        }

        /// # Safety
        /// On the owning thread, pass a live, exclusive image session from this constructor family.
        /// Release a non-null result exactly once with `exact_shown_identity_release`.
        #[export_name = concat!($prefix, "shown_identity")]
        pub unsafe extern "C" fn exact_images_shown_identity(
            raw: *mut c_void,
        ) -> *mut ShownIdentity {
            capture(&mut *raw.cast::<SelectedSession>())
        }

        /// # Safety
        /// On the owning thread, pass a live, exclusive image session from this constructor family.
        /// Keep the target and shown identity readable and aligned, and `queued` writable and
        /// aligned and disjoint from the inputs, with all three outside the session.
        #[export_name = concat!($prefix, "press")]
        pub unsafe extern "C" fn exact_images_press(
            raw: *mut c_void,
            t: *const Target,
            shown: *const ShownIdentity,
            queued: *mut bool,
        ) -> bool {
            (*raw.cast::<SelectedSession>()).post_shown::<false>(
                *shown,
                *t,
                Event::Press { node: (*t).node },
                #[cfg(exact_native)]
                false,
                &mut *queued,
            )
        }

        /// # Safety
        /// On the owning thread, pass a live, exclusive image session from this constructor family.
        /// The target and identity must be readable and aligned, `queued` writable and aligned,
        /// and non-null `bytes` readable for `len` bytes, with all buffers outside the session and
        /// the inputs disjoint from the output.
        #[export_name = concat!($prefix, "text")]
        pub unsafe extern "C" fn exact_images_text(
            raw: *mut c_void,
            t: *const Target,
            shown: *const ShownIdentity,
            bytes: *const u8,
            len: usize,
            queued: *mut bool,
        ) -> bool {
            let s = &mut *raw.cast::<SelectedSession>();
            *queued = false;
            match read(bytes, len) {
                Ok(text) => s.post_shown::<false>(
                    *shown,
                    *t,
                    Event::Text {
                        node: (*t).node,
                        text: text.into(),
                    },
                    #[cfg(exact_native)]
                    true,
                    &mut *queued,
                ),
                Err(error) => s.base.record(Err(error)),
            }
        }

        /// # Safety
        /// On the owning thread, pass a live, exclusive image session from this constructor family.
        /// The target and shown identity must be readable and aligned, `queued` writable and aligned,
        /// and any non-null payload readable for `len` bytes, with all buffers outside the session
        /// and the inputs disjoint from the output.
        #[cfg(exact_native)]
        #[export_name = concat!($prefix, "native")]
        pub unsafe extern "C" fn exact_images_native(
            raw: *mut c_void,
            target: *const Target,
            shown: *const ShownIdentity,
            kind: u32,
            request: u64,
            value: *const u8,
            len: usize,
            queued: *mut bool,
        ) -> bool {
            let s = &mut *raw.cast::<SelectedSession>();
            *queued = false;
            let input = s.base.engine().and_then(|loaded| {
                exact_apple_session::captured_session::native_input(
                    *target,
                    kind,
                    request,
                    value,
                    len,
                    loaded.engine.key_payload_bound(),
                )
            });
            match input {
                Ok(input) => s.post_native(*shown, *target, input, &mut *queued),
                Err(error) => s.base.record(Err(error)),
            }
        }
    };
    (dialogs, $prefix:literal) => {
        #[cfg(exact_native)]
        constructor!(@entry $prefix, create_dialogs, "create_dialogs", unstyled_engine, Option<Measure>, captured::select_dialog_carrier);
        #[cfg(exact_native)]
        constructor!(@entry $prefix, create_inputs_dialogs, "create_inputs_dialogs", unstyled_engine, Option<Measure>, captured::select_dialog_carrier);
        #[cfg(exact_native)]
        constructor!(@entry $prefix, create_styled_dialogs, "create_styled_dialogs", styled_engine, StyledMeasure, captured::select_dialog_carrier);
        #[cfg(exact_native)]
        constructor!(@entry $prefix, create_styled_inputs_dialogs, "create_styled_inputs_dialogs", styled_engine, StyledMeasure, captured::select_dialog_carrier);

        #[cfg(exact_native)]
        #[export_name = concat!($prefix, "acknowledge_dialogs")]
        unsafe extern "C" fn acknowledge_dialogs(
            raw: *mut c_void,
            ack: *const Acknowledgement,
            context: *mut c_void,
            receive: extern "C" fn(*mut c_void, u32, bool),
        ) -> bool {
            let session = &mut *raw.cast::<SelectedSession>();
            let result = session.base.engine().and_then(|loaded| {
                session.images.acknowledge_dialogs(&mut loaded.engine, *ack).map_err(|verdict| {
                    format!("dialog acknowledgement {verdict:?}; acknowledge the applied image revision")
                })
            });
            session.base.record_acknowledgement(result.and_then(|commands| captured::deliver_dialog_commands(commands, context, receive)))
        }

        #[cfg(exact_native)]
        #[export_name = concat!($prefix, "set_presented_dialogs")]
        unsafe extern "C" fn set_presented_dialogs(raw: *mut c_void, nodes: *const u32, count: usize) {
            let session = &mut *raw.cast::<SelectedSession>();
            let loaded = session.base.engine().expect("report the dialog stack to a live image session");
            let open = if count == 0 { &[] } else { slice::from_raw_parts(nodes, count) };
            session.images.set_presented_dialogs(&mut loaded.engine, open);
        }
    };
    (clock, $prefix:literal) => {
        /// # Safety
        /// Run on the owning thread with a live, exclusive image session from this constructor family.
        /// Keep the queried arm readable and aligned and `ran` writable and aligned, with both
        /// outside the session and disjoint from each other.
        #[export_name = concat!($prefix, "wake")]
        pub unsafe extern "C" fn exact_images_wake(
            raw: *mut c_void,
            arm: *const ArmedDeadline,
            now: f64,
            ran: *mut bool,
        ) -> bool {
            let s = &mut *raw.cast::<SelectedSession>();
            *ran = false;
            match s.drain::<0>(DISPATCH, &mut *ran) {
                Ok(()) => captured::run_wake(&mut s.base, *arm, now, &mut *ran),
                Err(error) => s.base.record(Err(error)),
            }
        }
    };
    (resident, $prefix:literal) => {
        /// # Safety
        /// Session is live and exclusive.
        #[cfg(exact_native)]
        pub unsafe fn deliver_alert(
            raw: *mut c_void,
            target: Target,
            shown: ShownIdentity,
        ) -> Result<Verdict, String> {
            let s = &mut *raw.cast::<SelectedSession>();
            if s.shown != Some(shown) {
                return Ok(Verdict::Dropped);
            }
            s.drain::<0>(DISPATCH, &mut false)?;
            let event = Event::Native {
                target,
                kind: exact_core_scene::NativeEvent::Activate,
                request: 0,
                value: String::new(),
            };
            run_captured(&mut s.base, |loaded| {
                dispatch_shown(
                    &s.images,
                    &mut loaded.engine,
                    shown,
                    target,
                    event,
                    #[cfg(exact_native)]
                    false,
                )
            })
            .map(|(verdict, _)| verdict)
        }

        /// # Safety
        /// Session is live and exclusive. Runs posted inputs in front of the caller.
        pub unsafe fn drain_input(raw: *mut c_void) -> Result<(), String> {
            let s = &mut *raw.cast::<SelectedSession>();
            s.drain::<0>(DISPATCH, &mut false)
        }
    };
}

#[cfg(not(feature = "shown-archive"))]
companion!(selected, "exact_images_clock_shown_", Some(dispatch_shown); shown, clock, resident, dialogs);
#[cfg(feature = "shown-archive")]
companion!(selected, "exact_images_clock_shown_", Some(dispatch_shown); shown, dialogs);

type FieldSession = ImageSession;

/// # Safety
/// Session is live and exclusive.
#[no_mangle]
pub unsafe extern "C" fn exact_images_clock_shown_field_edit_queued(
    raw: *mut c_void,
    node: u32,
    generation: u32,
) -> bool {
    (*raw.cast::<FieldSession>()).field_edit_queued(Target::new(0, node, generation))
}

#[cfg(exact_native)]
#[no_mangle]
pub(super) unsafe extern "C" fn exact_images_clock_shown_submit(
    raw: *mut c_void,
    target: *const Target,
    shown: *const ShownIdentity,
    queued: *mut bool,
) -> bool {
    let session = &mut *raw.cast::<FieldSession>();
    let (shown, target) = (*shown, *target);
    *queued = false;
    if session.shown != Some(shown) || !session.accepts_shown_target(target) {
        return true;
    }
    // With a receiver, raw Submit requires shown identity. Without it the engine
    // refuses before reserving anything, even though the scene has no Submit bit.
    match session
        .base
        .engine()
        .map(|engine| engine.post(Event::Submit { target }))
    {
        Ok(Verdict::WrongSession) => {}
        Ok(verdict) => {
            return session.base.record(Err(format!(
                "post shown {verdict:?}; install the selected field Submit receiver"
            )));
        }
        Err(error) => return session.base.record(Err(error)),
    }
    if !session
        .images
        .producer
        .snapshot()
        .field_accepts_submit(target.node)
    {
        return true;
    }
    // Reserve space without sending Submit through the core's raw input entry.
    *queued = session.post_pending(Event::Back, |_| {
        Pending::Shown(shown, target, Event::Submit { target }, false)
    });
    *queued
}

mod back_guards {
    use super::*;
    type SelectedSession = ImageSession;

    constructor!(@entry "exact_images_clock_shown_", create, "create_back_guards", unstyled_engine, Option<Measure>, captured::select_back_guard_carrier);
    constructor!(@entry "exact_images_clock_shown_", create_inputs, "create_inputs_back_guards", unstyled_engine, Option<Measure>, captured::select_back_guard_carrier);
    constructor!(@entry "exact_images_clock_shown_", create_styled, "create_styled_back_guards", styled_engine, StyledMeasure, captured::select_back_guard_carrier);
    constructor!(@entry "exact_images_clock_shown_", create_styled_inputs, "create_styled_inputs_back_guards", styled_engine, StyledMeasure, captured::select_back_guard_carrier);
}

/// # Safety
/// The session is live and exclusive. The target and identity must be readable,
/// the text must contain `len` readable bytes, and `queued` must be writable.
#[cfg(exact_native)]
#[no_mangle]
pub unsafe extern "C" fn exact_images_clock_shown_text_with_capture(
    raw: *mut c_void,
    target: *const Target,
    shown: *const ShownIdentity,
    bytes: *const u8,
    len: usize,
    secure_at_capture: bool,
    queued: *mut bool,
) -> bool {
    let session = &mut *raw.cast::<FieldSession>();
    *queued = false;
    let text = match read(bytes, len) {
        Ok(text) => text,
        Err(error) => return session.base.record(Err(error)),
    };
    let shown = *shown;
    let target = *target;
    if session.shown != Some(shown) || !session.accepts_shown_target(target) {
        return true;
    }
    let secure = secure_at_capture || session.shown_field_secure(target);
    let event = Event::Text {
        node: target.node,
        text: text.into(),
    };
    *queued = session.post_pending(event, |event| Pending::Shown(shown, target, event, secure));
    *queued
}

#[cfg(all(test, exact_native))]
mod field_completion_tests {
    use super::*;

    const SOURCE: &str = r#"component App
  state during = ""
  state after = ""
  state edits = 0
  state changes = 0
  action edit(value: string)
    during = value
    edits = edits + 1
  action finish(value: string)
    after = value
    changes = changes + 1
  view
    column
      image "symbol:star"
      input input=edit change=finish testId="field" aria-label="Field"
"#;

    struct Measured;
    impl Platform for Measured {
        fn measure(&self, _: &str, size: f32, _: f32) -> Metrics {
            Metrics {
                width: size,
                height: size,
                baseline: size,
            }
        }
    }

    fn field(source: &str) -> (FieldSession, Acknowledgement, Target, ShownIdentity) {
        let plan = contract::compile(source).unwrap().encode();
        let mut session = FieldSession::build::<true>(7, || {
            let mut engine =
                exact_apple_session::core_engine(&plan, 7, Box::new(Measured), DEFAULT_VIEWPORT)?;
            engine.install_field_policy();
            Ok(engine)
        })
        .unwrap();
        let raw = (&mut session as *mut FieldSession).cast();
        let revision =
            unsafe { Box::from_raw(selected::exact_images_take(raw).cast::<Revision>()) };
        let h = revision.header;
        let ack = Acknowledgement::new(h.session, h.revision, h.generation);
        assert!(unsafe { selected::exact_images_acknowledge(raw, &ack) });
        let shown = unsafe { *Box::from_raw(selected::exact_images_shown_identity(raw)) };
        let Answered::Node(Some(node)) = session
            .base
            .engine()
            .unwrap()
            .sync(Question::Find {
                test_id: "field".into(),
            })
            .unwrap()
        else {
            panic!("missing displayed field")
        };
        let item = session.images.producer.snapshot().item(node).unwrap();
        let target = Target::new(h.revision, node, item.node.generation);
        (session, ack, target, shown)
    }

    #[test]
    fn image_field_completion_runs_through_the_issuing_publisher() {
        let (mut session, ack, target, _) = field(SOURCE);
        let engine = &mut session.base.engine().unwrap().engine;
        let value = b"settled".to_vec();
        let record = exact_core_scene::Observation {
            session: ack.session,
            revision: ack.revision,
            generation: ack.generation,
            node: target.node,
            node_generation: target.generation,
            interaction: 1,
            kind: exact_core_scene::Observed::Value as u32,
            phase: exact_core_scene::Phase::Completed as u32,
            value_offset: 0,
            value_count: value.len() as u32,
        };
        assert_eq!(
            engine.post_observation(ShownInput::observation(record, value, false)),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        let turns = engine.turns(0);
        let writes = &turns.last().unwrap().writes;
        assert!(writes
            .iter()
            .any(|w| w.slot == "after" && w.value == r#""settled""#));
        assert!(writes.iter().any(|w| w.slot == "changes" && w.value == "1"));
    }
}
