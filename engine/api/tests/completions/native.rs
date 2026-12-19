//! Native input through the captured and legacy selections.
use super::harness::*;
use super::image_scene::{ImageScene, Imaged};
use exact_core_engine::CoreEngine;
use exact_engine_api::*;
use exact_scene::{NativeEvent, Target};

const SOURCE: &str = r#"routes nav:
  home "/"
component App:
  state identity = 1
  state count = 0
  state draft = "start"
  state visible = true
  state disabled = false
  state divisor = 1
  action add:
    count = count + 1
  action hide:
    visible = false
  action show:
    visible = true
  action disable:
    disabled = true
  action navigate(value: string):
    count = count + 1
  action cancel:
    count = count + 1
    preventDefault()
  action abort:
    count = count + 10
    divisor = 0
  action focusField:
    draft = "focused"
  action blurField:
    draft = "blurred"
  view:
    column navigationKey="root" navigate=navigate:
      button press=add testId="add":
        text "Add"
      button press=hide testId="hide":
        text "Hide"
      button press=show testId="show":
        text "Show"
      button press=disable testId="disable":
        text "Disable"
      if visible:
        input focus=focusField blur=blurField disabled=disabled testId="field" aria-label="Draft"
        button press=add disabled=disabled testId="action":
          text "Action"
        text "Navigation target" testId="navigation"
        dialog id="dialog" close=add cancel=cancel testId="dialog":
          text "Dialog"
      dialog id="allowed" testId="allowed":
        text "Allowed"
      dialog id="aborted" cancel=abort testId="aborted":
        text "Aborted"
      for item in range(1 / divisor) key=item:
        text `${item}`
      text `${count}` testId="state"
"#;
fn target(d: &mut Drive<CoreEngine>, id: &str) -> Target {
    let node = node(&mut d.e, id);
    Target::new(
        d.shown.header.revision,
        node,
        d.shown.item(node).unwrap().node.generation,
    )
}
fn input(target: Target, kind: NativeEvent) -> Event {
    request(target, kind, 37)
}

fn request(target: Target, kind: NativeEvent, request: u64) -> Event {
    let Target {
        revision,
        node,
        generation,
    } = target;
    Event::Native {
        target: Target::new(revision, node, generation),
        kind,
        request,
        value: match kind {
            NativeEvent::Activate => "1,2,0,1".into(),
            _ => "/".into(),
        },
    }
}
#[test]
fn legacy_native_identity_matrix() {
    for name in NativeEvent::SPELLINGS.split_whitespace() {
        let kind = NativeEvent::named(name);
        let kind = kind.expect("each selected native kind is accepted");
        let (id, draft) = match kind {
            NativeEvent::Key
            | NativeEvent::HoverEnter
            | NativeEvent::HoverLeave
            | NativeEvent::SwipeRight
            | NativeEvent::SwipeLeft
            | NativeEvent::DetentRelease
            | NativeEvent::HeightRelease
            | NativeEvent::TransformRelease
            | NativeEvent::TransformGeometry
            | NativeEvent::DoubleTap
            | NativeEvent::LongPress
            | NativeEvent::Pan
            | NativeEvent::PanCancel
            | NativeEvent::PanRelease
            | NativeEvent::ReorderDrop
            | NativeEvent::Contextmenu
            | NativeEvent::ControlInput
            | NativeEvent::ControlChange
            | NativeEvent::Load
            | NativeEvent::ImageError
            | NativeEvent::Message
            | NativeEvent::IntrinsicSize
            | NativeEvent::Submit
            | NativeEvent::PointerDown
            | NativeEvent::PointerMove
            | NativeEvent::PointerUp
            | NativeEvent::Wheel
            | NativeEvent::HistorySwipe
            | NativeEvent::DragStart
            | NativeEvent::DragEnd
            | NativeEvent::LocalDrop
            | NativeEvent::LocalDropPreviewed
            | NativeEvent::LocalEnter
            | NativeEvent::LocalOver
            | NativeEvent::LocalLeave
            | NativeEvent::Refresh
            | NativeEvent::ScrollDragStart => continue,
            NativeEvent::Activate | NativeEvent::Navigate => ("action", "start"),
            NativeEvent::Close | NativeEvent::RequestClose => ("dialog", "start"),
            NativeEvent::Focus => ("field", "focused"),
            NativeEvent::Blur => ("field", "blurred"),
        };
        let mut d = Drive::new(interim(SOURCE, 7));
        let t = if id == "field" {
            target(&mut d, id)
        } else {
            // The core callbacks still accept a foreign target with an unshown revision.
            let mut origin = Drive::new(interim(SOURCE, 8));
            let mut t = target(&mut origin, id);
            t.revision = u64::MAX;
            t
        };
        let before = d.capture();
        assert_eq!(d.e.post(input(t, kind)), Verdict::Queued);
        assert_eq!(
            d.capture().state,
            before.state,
            "native input waits for its turn"
        );
        assert_eq!(d.e.run(), Verdict::Accepted);
        assert_ne!(
            d.capture().state,
            before.state,
            "{kind:?}: the callback runs its handler"
        );
        assert_eq!(
            d.e.state(&["draft".into()]).unwrap(),
            [serde_json::to_string(draft).unwrap()]
        );
        if kind == NativeEvent::RequestClose {
            let decision = d.e.native_decision();
            assert_eq!((decision.request, decision.allowed), (37, 0));
        }
        d.usable();
        for fault in ["node-generation", "retired-owner", "disabled-owner"] {
            let mut d = Drive::new(interim(SOURCE, 7));
            let mut t = target(&mut d, id);
            match fault {
                "node-generation" => t.generation += 1,
                "retired-owner" => assert_eq!(press(&mut d.e, "hide"), Verdict::Accepted),
                "disabled-owner" => {
                    if id == "dialog" {
                        continue;
                    }
                    assert_eq!(press(&mut d.e, "disable"), Verdict::Accepted);
                }
                _ => unreachable!(),
            }
            let before = d.capture();
            let verdict = event(&mut d.e, input(t, kind));
            if kind == NativeEvent::Blur && fault == "disabled-owner" {
                // A field losing eligibility can still deliver its final blur.
                assert_eq!(verdict, Verdict::Accepted);
                assert_eq!(d.e.state(&["draft".into()]).unwrap(), [r#""blurred""#]);
                d.usable();
                continue;
            }
            assert_eq!(verdict, Verdict::Dropped, "{kind:?}: {fault}");
            unchanged(&before, &d.capture(), verdict).unwrap();
            d.usable();
        }
    }
}

type Captured = CoreEngine;

const CAPTURED_KINDS: [(NativeEvent, &str); 4] = [
    (NativeEvent::Activate, "action"),
    (NativeEvent::Navigate, "navigation"),
    (NativeEvent::Close, "dialog"),
    (NativeEvent::RequestClose, "dialog"),
];

struct Publication {
    core: Drive<Captured>,
    companion: Option<ImageScene>,
}

impl Publication {
    fn new(source: &str, companion: bool, session: u64) -> Self {
        let core = Drive::new(captured::<false, true>(source, 7));
        let companion = companion.then(|| ImageScene::new(session).unwrap());
        let mut publication = Self { core, companion };
        publication.present();
        publication
    }

    fn selected(source: &str, companion: bool, session: u64) -> Self {
        Self::selected_with(source, companion, session, |_| {})
    }

    fn selected_with(
        source: &str,
        companion: bool,
        session: u64,
        configure: impl FnOnce(&mut Captured),
    ) -> Self {
        let mut engine = captured::<false, true>(source, session);
        engine.install_field_policy();
        configure(&mut engine);
        engine.install_key_receiver();
        engine.install_hover_receiver();
        let core = Drive::new(engine);
        let companion = companion.then(|| ImageScene::new(session).unwrap());
        let mut publication = Self { core, companion };
        publication.present();
        publication
    }

    fn present(&mut self) -> u64 {
        if let Some(images) = &mut self.companion {
            if let Some(revision) = images.take(&mut self.core.e).unwrap() {
                let h = revision.header;
                assert_eq!(
                    images.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
                    Verdict::Accepted
                );
                return 1;
            }
            0
        } else {
            let before = self.core.shown.header.revision;
            self.core.capture();
            self.core.shown.header.revision - before
        }
    }

    fn target(&mut self, id: &str) -> Target {
        if let Some(images) = &self.companion {
            let node = node(&mut self.core.e, id);
            let snapshot = images.producer.snapshot();
            Target::new(
                snapshot.header.revision,
                node,
                snapshot.item(node).unwrap().node.generation,
            )
        } else {
            target(&mut self.core, id)
        }
    }

    fn dispatch(&mut self, identity: ShownIdentity, target: Target, input: Event) -> Verdict {
        if let Some(images) = &self.companion {
            return images.dispatch_shown(&mut self.core.e, identity, target, input);
        }
        let verdict = self
            .core
            .e
            .post_shown(identity, target.revision, target.generation, input);
        if verdict == Verdict::Queued {
            self.core.e.run()
        } else {
            verdict
        }
    }

    fn decision(&self) -> (u64, u32, u32, u32) {
        let d = self.core.e.native_decision();
        (d.request, d.node, d.generation, d.allowed)
    }

    fn no_publication(&mut self) -> bool {
        if let Some(images) = &mut self.companion {
            images.take(&mut self.core.e).unwrap().is_none()
        } else {
            self.core.e.take_revision().unwrap().is_none()
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Fault {
    Reopened,
    Replaced,
    Revision,
    Generation,
    ForeignCompanion,
    Raw,
    Current,
}

fn check(
    source: &str,
    companion: bool,
    kind: NativeEvent,
    id: &str,
    fault: Fault,
) -> (Verdict, usize) {
    let earlier = matches!(fault, Fault::Reopened).then(|| {
        let mut first = Drive::new(captured::<false, true>(source, 7));
        first.e.shown_identity()
    });
    let mut p = Publication::new(
        source,
        companion,
        if matches!(fault, Fault::ForeignCompanion) {
            8
        } else {
            7
        },
    );
    let mut target = p.target(id);
    let current = p.core.e.shown_identity();
    match fault {
        Fault::Replaced => {
            assert_eq!(press(&mut p.core.e, "hide"), Verdict::Accepted);
            assert_eq!(press(&mut p.core.e, "show"), Verdict::Accepted);
            assert_eq!(p.present(), 1);
            let replacement = p.target(id);
            assert!(target.revision < replacement.revision);
            assert_ne!(
                (target.node, target.generation),
                (replacement.node, replacement.generation)
            );
        }
        Fault::Revision => target.revision += 1,
        Fault::Generation => target.generation += 1,
        _ => {}
    }
    let state = Inspect::state(&p.core.e);
    let before = p.core.e.turns(0).len();
    let decision = p.decision();
    let input = input(target, kind);
    let start = std::time::Instant::now();
    let verdict = if matches!(fault, Fault::Raw) {
        let verdict = p.core.e.post(input);
        assert_eq!(p.core.e.run(), Verdict::Idle, "raw refusal never queues");
        verdict
    } else {
        p.dispatch(earlier.unwrap_or(current), target, input)
    };
    let turns = p.core.e.turns(0).len() - before;
    println!(
        "{kind:?} {fault:?} companion={companion}: {verdict:?}, {turns} turns in {:?}",
        start.elapsed()
    );
    if verdict == Verdict::Accepted {
        assert_eq!(p.core.e.state(&["count".into()]).unwrap(), ["1"]);
        assert_eq!(p.decision(), (37, target.node, target.generation, 0));
        assert_eq!(p.present(), 1);
        assert!(p.no_publication());
    } else if turns == 0 {
        assert_eq!(Inspect::state(&p.core.e), state);
        assert_eq!(p.decision(), decision);
        assert_ne!(decision.0, 37);
        assert!(p.no_publication());
    }
    (verdict, turns)
}

#[test]
pub(super) fn completion_native_identity_matrix() {
    let mut outcomes = Vec::new();
    for retained in [4, 256] {
        let source = format!(
            "{SOURCE}      for item in range({retained}) key=item\n        text `${{item}}`\n"
        );
        for companion in [false, true] {
            for (kind, id) in CAPTURED_KINDS {
                for (fault, expected) in [
                    (Fault::Reopened, (Verdict::StaleGeneration, 0)),
                    (Fault::Replaced, (Verdict::Dropped, 0)),
                    (Fault::Revision, (Verdict::Dropped, 0)),
                    (Fault::Generation, (Verdict::Dropped, 0)),
                    (Fault::Current, (Verdict::Accepted, 1)),
                    if companion {
                        (Fault::ForeignCompanion, (Verdict::WrongSession, 0))
                    } else {
                        (Fault::Raw, (Verdict::WrongSession, 0))
                    },
                ] {
                    let observed = check(&source, companion, kind, id, fault);
                    if observed != expected {
                        outcomes.push(format!("{kind:?} {fault:?} companion={companion} retained={retained}: expected {expected:?}, got {observed:?}"));
                    }
                }
            }
        }
    }
    assert!(outcomes.is_empty(), "{}", outcomes.join("\n"));
}

#[test]
fn native_refusals_preserve_the_last_accepted_request() {
    for companion in [false, true] {
        let mut p = Publication::new(SOURCE, companion, 7);
        let identity = p.core.e.shown_identity();
        let allowed = p.target("allowed");
        let before = p.core.e.turns(0).len();
        assert_eq!(
            p.dispatch(
                identity,
                allowed,
                request(allowed, NativeEvent::RequestClose, 1)
            ),
            Verdict::Accepted
        );
        let decision = (1, allowed.node, allowed.generation, 1);
        assert_eq!(p.decision(), decision);
        assert_eq!(p.core.e.turns(0).len(), before + 1);
        assert!(p.no_publication());

        let mut stale = p.target("dialog");
        stale.revision += 1;
        assert_eq!(
            p.dispatch(
                identity,
                stale,
                request(stale, NativeEvent::RequestClose, 2)
            ),
            Verdict::Dropped
        );
        assert_eq!(p.core.e.turns(0).len(), before + 1);
        assert_eq!(p.decision(), decision);
        assert!(p.no_publication());

        let aborted = p.target("aborted");
        assert_eq!(
            p.dispatch(
                identity,
                aborted,
                request(aborted, NativeEvent::RequestClose, 3)
            ),
            Verdict::CommitRefused
        );
        assert_eq!(
            p.core.e.state(&["count".into(), "divisor".into()]).unwrap(),
            ["0", "1"]
        );
        assert_eq!(p.decision(), decision);
        assert!(p.no_publication());
    }
}

#[test]
fn capturing_shown_input_retires_a_queued_raw_callback() {
    let mut p = Publication::new(SOURCE, false, 7);
    let target = p.target("action");
    let before = p.core.e.turns(0).len();
    assert_eq!(
        p.core.e.post(input(target, NativeEvent::Activate)),
        Verdict::Queued
    );
    p.core.e.shown_identity();
    assert_eq!(p.core.e.run(), Verdict::WrongSession);
    assert_eq!(p.core.e.run(), Verdict::Idle);
    assert_eq!(p.core.e.turns(0).len(), before);
    assert_eq!(p.decision(), (0, 0, 0, 0));
    assert!(p.no_publication());
}

fn activate_or_press(target: Target, native: bool) -> Event {
    if native {
        input(target, NativeEvent::Activate)
    } else {
        Event::Press { node: target.node }
    }
}

#[test]
fn a_previous_shown_revision_keeps_its_live_target() {
    let mut failures = Vec::new();
    for companion in [false, true] {
        for native in [false, true] {
            let mut p = Publication::new(SOURCE, companion, 7);
            let t = p.target("action");
            let identity = p.core.e.shown_identity();
            assert_eq!(press(&mut p.core.e, "add"), Verdict::Accepted);
            let newer = if let Some(images) = &mut p.companion {
                images.take(&mut p.core.e).unwrap().unwrap().header.revision
            } else {
                p.core.e.take_revision().unwrap().unwrap().header.revision
            };
            assert!(newer > t.revision);
            let before = p.core.e.turns(0).len();
            let result = p.dispatch(identity, t, activate_or_press(t, native));
            let count = p.core.e.state(&["count".into()]).unwrap();
            let turns = p.core.e.turns(0).len() - before;
            println!("companion={companion} native={native}: {result:?}, {count:?}, {turns} turns");
            if (result, count.as_slice(), turns) != (Verdict::Accepted, &["2".to_string()], 1) {
                failures.push((companion, native, result, count, turns));
            }
        }
        let mut raw = Publication::new(SOURCE, companion, 7);
        let t = raw.target("action");
        assert_eq!(press(&mut raw.core.e, "add"), Verdict::Accepted);
        assert_eq!(raw.present(), 1);
        assert_eq!(
            event(&mut raw.core.e, input(t, NativeEvent::Activate)),
            Verdict::Accepted
        );
        assert_eq!(raw.core.e.state(&["count".into()]).unwrap(), ["2"]);
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn older_non_press_controls_keep_their_live_target() {
    let mut failures = Vec::new();
    for companion in [false, true] {
        for (kind, id) in CAPTURED_KINDS.into_iter().skip(1) {
            let mut p = Publication::new(SOURCE, companion, 7);
            let t = p.target(id);
            let identity = p.core.e.shown_identity();
            assert_eq!(press(&mut p.core.e, "add"), Verdict::Accepted);
            assert_eq!(p.present(), 1);
            let current = p.target(id);
            assert_eq!((t.node, t.generation), (current.node, current.generation));
            assert!(current.revision > t.revision);
            let result = p.dispatch(identity, t, input(t, kind));
            let count = p.core.e.state(&["count".into()]).unwrap();
            if result != Verdict::Accepted || count != ["2"] {
                failures.push((companion, kind, result, count));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

fn covered_native_callbacks(seed: bool) -> Vec<(&'static str, bool, NativeEvent, Verdict)> {
    let header = r#"component App
  state count = 0
  state identity = 1
  state draft = "start"
  state visible = true
  state covered = false
  action add
    count = count + 1
  action navigate(value: string)
    count = count + 1
  action cover
    covered = true
  view
    main navigationKey="root" navigate=navigate
      column navigationKey="1" navigationBar=(covered ? "auto" : "none")
        header
          button "Add" press=add testId="add"
          dialog id="covered" close=add cancel=add testId="covered-dialog"
            text "Dialog"
        button "Cover" press=cover testId="cover"
"#;
    let route = r#"routes nav
  tab home "/"
    detail "/detail"
component App
  state identity = 1
  state count = 0
  state draft = "start"
  state visible = true
  action add
    count = count + 1
  action navigate(value: string)
    count = count + 1
  action pushDetail
    nav = push(nav, path("detail"))
  view
    main navigationKey=`${top(nav).id}` navigate=navigate
      for t in nav.tabs key=t.name
        for e in t.stack key=e.id
          column navigationKey=`${e.id}`
            if e.name == "home"
              button "Add" press=add testId="add"
              button "Push" press=pushDetail testId="push"
              dialog id="covered" close=add cancel=add testId="covered-dialog"
                text "Dialog"
            else
              text "Detail"
"#;
    let mut failures = Vec::new();
    for (source, cover) in [(header, "cover"), (route, "push")] {
        for published in [false, true] {
            for (kind, _) in CAPTURED_KINDS {
                let mut p = Publication::new(source, true, 7);
                let id = match kind {
                    NativeEvent::Close | NativeEvent::RequestClose => "covered-dialog",
                    _ => "add",
                };
                let held = p.target(id);
                assert_eq!(press(&mut p.core.e, cover), Verdict::Accepted);
                let t = if published {
                    assert_eq!(p.present(), 1);
                    let t = p.target(id);
                    assert!(p
                        .companion
                        .as_ref()
                        .unwrap()
                        .producer
                        .snapshot()
                        .inert(t.node));
                    t
                } else {
                    assert!(!p
                        .companion
                        .as_ref()
                        .unwrap()
                        .producer
                        .snapshot()
                        .inert(held.node));
                    held
                };
                assert_eq!((t.node, t.generation), (held.node, held.generation));
                let identity = p.core.e.shown_identity();
                let before = p.core.e.turns(0);
                assert_eq!(
                    p.dispatch(identity, t, Event::Press { node: t.node }),
                    Verdict::Dropped
                );
                assert_eq!(p.core.e.turns(0), before);
                let result = if seed {
                    let images = p.companion.as_ref().unwrap();
                    let snapshot = images.producer.snapshot();
                    p.core
                        .e
                        .dispatch_published_shown(identity, t, input(t, kind), |_, target| {
                            target.revision <= snapshot.header.revision
                                && snapshot
                                    .item(target.node)
                                    .is_some_and(|i| i.node.generation == target.generation)
                        })
                } else {
                    p.dispatch(identity, t, input(t, kind))
                };
                println!("{cover} published={published} {kind:?} seed={seed}: {result:?}");
                if result != Verdict::Dropped || p.core.e.turns(0) != before {
                    failures.push((cover, published, kind, result));
                }
            }
        }
        for (kind, _) in CAPTURED_KINDS {
            let mut p = Publication::new(source, true, 7);
            let t = p.target("add");
            assert_eq!(press(&mut p.core.e, cover), Verdict::Accepted);
            assert_eq!(p.present(), 1);
            assert_eq!(event(&mut p.core.e, input(t, kind)), Verdict::Accepted);
        }
    }
    failures
}

#[test]
fn a_cover_blocks_native_callbacks_like_the_press_on_the_same_node() {
    assert_eq!(covered_native_callbacks(false), []);
}

#[test]
fn seeded_image_stamp_without_eligibility_admits_covered_callbacks() {
    let expected = ["cover", "push"]
        .into_iter()
        .flat_map(|cover| {
            [false, true].into_iter().flat_map(move |published| {
                CAPTURED_KINDS.map(|(kind, _)| (cover, published, kind, Verdict::Accepted))
            })
        })
        .collect::<Vec<_>>();
    assert_eq!(covered_native_callbacks(true), expected);
}

#[test]
fn a_standing_cancel_commit_reports_its_own_denial() {
    // Focus is now supported. Deny dismissal explicitly after the focus command.
    let source = SOURCE.replace(
        "    preventDefault()",
        "    focus(\"field\")\n    preventDefault()",
    );
    let mut raw = Publication::new(&source, false, 7);
    let dialog = raw.target("dialog");
    let verdict = event(
        &mut raw.core.e,
        request(dialog, NativeEvent::RequestClose, 2),
    );
    println!("raw verdict {verdict:?}, decision {:?}", raw.decision());
    assert_eq!(raw.core.e.state(&["count".into()]).unwrap(), ["1"]);
    let mut failures = Vec::new();
    for companion in [false, true] {
        let mut p = Publication::new(&source, companion, 7);
        let identity = p.core.e.shown_identity();
        let allowed = p.target("allowed");
        assert_eq!(
            p.dispatch(
                identity,
                allowed,
                request(allowed, NativeEvent::RequestClose, 1)
            ),
            Verdict::Accepted
        );
        let dialog = p.target("dialog");
        let verdict = p.dispatch(
            identity,
            dialog,
            request(dialog, NativeEvent::RequestClose, 2),
        );
        let count = p.core.e.state(&["count".into()]).unwrap();
        let decision = p.decision();
        let turn = p.core.e.turns(0).pop().unwrap();
        assert_eq!(turn.verdict, verdict);
        assert_eq!(p.present(), 1, "the standing commit publishes its write");
        assert!(p.no_publication());
        println!("companion={companion}: {verdict:?}, {count:?}, {decision:?}");
        if verdict != Verdict::Accepted
            || count != ["1"]
            || decision != (2, dialog.node, dialog.generation, 0)
        {
            failures.push((companion, verdict, count, decision));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
#[ignore = "awaits shared publication refusal semantics for captured press and native input"]
fn a_refused_publication_cannot_issue_a_callback() {
    let mut failures = Vec::new();
    for companion in [false, true] {
        for native in [false, true] {
            let mut p = Publication::new(SOURCE, companion, 7);
            let old = p.target("action");
            let identity = p.core.e.shown_identity();
            assert_eq!(press(&mut p.core.e, "add"), Verdict::Accepted);
            let (revision, generation) = if let Some(images) = &mut p.companion {
                let h = images.take(&mut p.core.e).unwrap().unwrap().header;
                (h.revision, h.generation)
            } else {
                let h = p.core.e.take_revision().unwrap().unwrap().header;
                (h.revision, h.generation)
            };
            assert!(revision > old.revision);
            let acknowledgment = Acknowledgement::new(7, revision, generation);
            let refused = if let Some(images) = &mut p.companion {
                images.refuse(acknowledgment)
            } else {
                p.core.e.refuse(acknowledgment)
            };
            assert_eq!(refused, Verdict::Accepted);
            let refused = Target::new(revision, old.node, old.generation);
            let before = p.core.e.turns(0).len();
            let verdict = p.dispatch(identity, refused, activate_or_press(refused, native));
            let turns = p.core.e.turns(0).len() - before;
            let count = p.core.e.state(&["count".into()]).unwrap();
            println!(
                "companion={companion} native={native}: {verdict:?}, {count:?}, {turns} turns"
            );
            if verdict != Verdict::Dropped || turns != 0 || count != ["1"] {
                failures.push((companion, native, verdict, count, turns));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
#[ignore = "awaits an identity for the image companion construction"]
fn rebuilding_only_the_companion_discards_the_old_native_callback() {
    let mut failures = Vec::new();
    for native in [false, true] {
        let mut p = Publication::new(SOURCE, true, 7);
        let old = p.target("action");
        let identity = p.core.e.shown_identity();
        p.companion = Some(ImageScene::new(7).unwrap());
        assert_eq!(p.present(), 1);
        assert_eq!(p.target("action"), old);
        let turns = p.core.e.turns(0);
        let verdict = p.dispatch(identity, old, activate_or_press(old, native));
        println!("native={native}: {verdict:?}");
        if verdict != Verdict::Dropped || p.core.e.turns(0) != turns {
            failures.push((native, verdict));
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum QueuedInput {
    Raw,
    Press,
    Native,
}

fn queue<E: Engine + ShownInputs>(
    engine: &mut E,
    identity: Option<ShownIdentity>,
    t: Target,
    ingress: QueuedInput,
) {
    let event = activate_or_press(t, ingress != QueuedInput::Press);
    let verdict = match identity {
        Some(identity) => engine.post_shown(identity, t.revision, t.generation, event),
        None => engine.post(event),
    };
    assert_eq!(verdict, Verdict::Queued);
}

#[test]
fn a_queued_native_callback_follows_the_first_turns_publication() {
    let mut failures = Vec::new();
    for remove in [false, true] {
        for ingress in [QueuedInput::Raw, QueuedInput::Press, QueuedInput::Native] {
            let mut p = Publication::new(SOURCE, false, 7);
            let first = p.target(if remove { "hide" } else { "add" });
            let second = p.target("action");
            let identity = (ingress != QueuedInput::Raw).then(|| p.core.e.shown_identity());
            queue(&mut p.core.e, identity, first, ingress);
            queue(&mut p.core.e, identity, second, ingress);
            let first_result = p.core.e.run();
            if first_result != Verdict::Accepted {
                failures.push((remove, ingress, first_result, vec![], 0));
                continue;
            }
            let earlier = p
                .core
                .e
                .take_revision()
                .unwrap()
                .expect("the first turn publishes");
            assert!(earlier.header.revision > second.revision);
            let before = p.core.e.turns(0).len();
            let result = p.core.e.run();
            let count = p.core.e.state(&["count".into()]).unwrap();
            let turns = p.core.e.turns(0).len() - before;
            println!("removed={remove} ingress={ingress:?}: {result:?}, {count:?}, {turns} turns");
            let expected = if remove {
                (
                    Verdict::Dropped,
                    "0",
                    usize::from(ingress == QueuedInput::Raw),
                )
            } else {
                (Verdict::Accepted, "2", 1)
            };
            if (result, count[0].as_str(), turns) != expected {
                failures.push((remove, ingress, result, count, turns));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn a_queued_native_callback_runs_after_a_clock_or_reply_publication() {
    let source = format!(
        "type Answer = {{\n  value: number,\n}}\nsource read() -> Answer:\n  url \"https://door.example/answer\"\n{}",
        SOURCE.replace(
            "  view:\n",
            "  resource answer = read() as shape Answer else empty()\n  task tick when visible key=draft:\n    after(10, add)\n  view:\n",
        )
    ) + "      text `${answer.value}`\n";
    let mut failures = Vec::new();
    for clock in [false, true] {
        for ingress in [QueuedInput::Raw, QueuedInput::Press, QueuedInput::Native] {
            let mut d = Drive::new(captured::<true, true>(&source, 7));
            let t = target(&mut d, "action");
            let identity = (ingress != QueuedInput::Raw).then(|| d.e.shown_identity());
            let work = d.e.take_work();
            assert_eq!(work.len(), 1);
            if clock {
                let arm = d.e.armed_deadline().unwrap();
                assert_eq!(d.e.post_deadline(arm, 10.), Verdict::Queued);
            }
            queue(&mut d.e, identity, t, ingress);
            if clock {
                assert_eq!(d.e.run(), Verdict::Accepted);
                assert!(matches!(
                    d.e.turns(0).last().unwrap().cause,
                    Cause::ClockFired(_)
                ));
            } else {
                assert_eq!(
                    d.e.deliver(&work[0].capability, response(9)),
                    Verdict::Accepted
                );
                assert!(matches!(
                    d.e.turns(0).last().unwrap().cause,
                    Cause::Deliver(_)
                ));
            }
            let newer =
                d.e.take_revision()
                    .unwrap()
                    .expect("earlier work publishes");
            assert!(newer.header.revision > t.revision);
            let before = d.e.turns(0).len();
            let result = d.e.run();
            let count = d.e.state(&["count".into()]).unwrap();
            let turns = d.e.turns(0).len() - before;
            println!("clock={clock} ingress={ingress:?}: {result:?}, {count:?}, {turns} turns");
            if (result, count[0].as_str(), turns)
                != (Verdict::Accepted, if clock { "2" } else { "1" }, 1)
            {
                failures.push((clock, ingress, result, count, turns));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

#[test]
fn captured_navigation_without_a_handler_uses_host_go() {
    let source = r#"routes nav
  home "/"
  detail "/detail"
component App
  state identity = 1
  state count = 0
  state draft = "start"
  state visible = true
  action openDetail
    nav = go(nav, path("detail"))
  view
    column
      button press=openDetail testId="open"
        text "Open"
"#;
    for companion in [false, true] {
        for ingress in [QueuedInput::Raw, QueuedInput::Press, QueuedInput::Native] {
            let mut p = Publication::new(source, companion, 7);
            let t = p.target("open");
            let event = if ingress != QueuedInput::Press {
                Event::Native {
                    target: t,
                    kind: NativeEvent::Navigate,
                    request: 37,
                    value: "/detail".into(),
                }
            } else {
                Event::Press { node: t.node }
            };
            let verdict = if ingress == QueuedInput::Raw {
                assert_eq!(p.core.e.post(event), Verdict::Queued);
                p.core.e.run()
            } else {
                let identity = p.core.e.shown_identity();
                p.dispatch(identity, t, event)
            };
            assert_eq!(verdict, Verdict::Accepted, "{ingress:?}");
            assert_eq!(p.core.e.url(), "/detail");
            assert_eq!(p.present(), 1);
            assert!(p.no_publication());
        }
    }
}

#[test]
fn activated_scene_agrees_with_a_fresh_publication_of_the_settled_state() {
    let fresh = SOURCE.replace("  state count = 0\n", "  state count = 1\n");
    for companion in [false, true] {
        let mut live = Publication::new(SOURCE, companion, 7);
        let t = live.target("action");
        let identity = live.core.e.shown_identity();
        assert_eq!(
            live.dispatch(identity, t, input(t, NativeEvent::Activate)),
            Verdict::Accepted
        );
        assert_eq!(live.present(), 1);
        assert!(live.no_publication());
        let rebuilt = Publication::new(&fresh, companion, 7);
        if let (Some(live), Some(rebuilt)) = (live.companion, rebuilt.companion) {
            assert_eq!(
                live.producer.snapshot().tables(),
                rebuilt.producer.snapshot().tables()
            );
        } else {
            assert_eq!(live.core.shown.tables(), rebuilt.core.shown.tables());
        }
    }
}

pub(super) fn selected_reader_kinds_run_their_authored_handlers() {
    let source = r#"component App
  state identity = 1
  state draft = ""
  state visible = true
  state count = 0
  action keyDown(value: string)
    count = count + 1
  action hoverChanged(entered: bool)
    count = count + 1
  view
    column
      input keydown=keyDown testId="field" aria-label="field"
      column hover=hoverChanged testId="box"
"#;
    let mut failures = Vec::new();
    for companion in [false, true] {
        for (name, id, value) in [
            ("key", "field", "a\nKeyA\nfalse\nfalse"),
            ("hover-enter", "box", ""),
            ("hover-leave", "box", ""),
        ] {
            let Some(kind) = NativeEvent::named(name) else {
                failures.push(format!("{name}: the native carrier has no receiving kind"));
                continue;
            };
            let mut publication = Publication::selected(source, companion, 7);
            let target = publication.target(id);
            let shown = publication.core.e.shown_identity();
            let before = publication.core.e.turns(0).len();
            let verdict = publication.dispatch(
                shown,
                target,
                Event::Native {
                    target,
                    kind,
                    request: 0,
                    value: value.into(),
                },
            );
            assert_eq!(verdict, Verdict::Accepted, "{companion} {name}");
            assert_eq!(publication.core.e.turns(0).len() - before, 1);
            assert_eq!(publication.core.e.state(&["count".into()]).unwrap(), ["1"]);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
pub(super) fn native_key_inventory_records_identity_without_the_payload() {
    let source = r#"component App
  state identity = 1
  state draft = ""
  state visible = true
  state count = 0
  action readKey(value: string)
    count = count + 1
  view
    input type="password" keydown=readKey testId="field" aria-label="Password"
"#;
    for companion in [false, true] {
        let mut publication = Publication::selected(source, companion, 7);
        let target = publication.target("field");
        let shown = publication.core.e.shown_identity();
        let kind = NativeEvent::Key;
        assert_eq!(
            publication.dispatch(
                shown,
                target,
                Event::Native {
                    target,
                    kind,
                    request: 0,
                    value: "private-chord".into()
                },
            ),
            Verdict::Accepted
        );
        let turns = publication.core.e.turns(0);
        assert_eq!(turns.len(), 2);
        assert_eq!(
            turns[1].cause,
            Cause::Event(Event::Native {
                target,
                kind,
                request: 0,
                value: String::new()
            })
        );
    }
}

pub(super) fn field_policy_describes_the_shown_binding() {
    use exact_scene::flag;
    let source = r#"component App:
  state identity = 1
  state count = 0
  state draft = ""
  state visible = true
  state text = "Bound"
  state editable = true
  action edit(value: string):
    text = value
  action toggle:
    editable = !editable
  view:
    column:
      input testId="unbound" aria-label="unbound"
      input value="Literal" testId="literal" aria-label="literal"
      input value=text input=edit testId="read" aria-label="read"
      input value=text readonly=(!editable) testId="editable" aria-label="editable"
      button press=toggle testId="toggle":
        text "Toggle"
"#;
    let field_flags = |p: &mut Publication, id| {
        let t = p.target(id);
        if let Some(images) = &p.companion {
            images.producer.snapshot().item(t.node).unwrap().node.flags
        } else {
            p.core.shown.item(t.node).unwrap().node.flags
        }
    };
    for companion in [false, true] {
        let mut p = Publication::selected(source, companion, 7);
        let mask = flag::FIELDPOLICY
            | flag::FIELDLITERAL
            | flag::FIELDCOMPUTED
            | flag::FIELDINPUT
            | flag::FIELDEDITABLE
            | flag::FIELDREADONLY;
        for (id, flags) in [
            ("unbound", 0),
            ("literal", flag::FIELDLITERAL),
            ("read", flag::FIELDCOMPUTED | flag::FIELDINPUT),
            ("editable", flag::FIELDCOMPUTED | flag::FIELDEDITABLE),
        ] {
            assert_eq!(
                field_flags(&mut p, id) & mask,
                flag::FIELDPOLICY | flags,
                "{id}"
            );
        }
        assert_eq!(press(&mut p.core.e, "toggle"), Verdict::Accepted);
        assert_eq!(p.present(), 1);
        assert_eq!(
            field_flags(&mut p, "editable") & mask,
            flag::FIELDPOLICY | flag::FIELDCOMPUTED | flag::FIELDREADONLY,
        );
        let starting_editability = "state editable = true";
        assert_eq!(source.matches(starting_editability).count(), 1);
        let cold_source = source.replacen(starting_editability, "state editable = false", 1);
        let mut cold = Publication::selected(&cold_source, companion, 7);
        assert_eq!(
            field_flags(&mut p, "editable") & mask,
            field_flags(&mut cold, "editable") & mask,
        );
    }
}

#[test]
fn native_reader_and_policy_rows() {
    selected_reader_kinds_run_their_authored_handlers();
    field_policy_describes_the_shown_binding();
}

#[test]
fn aborted_key_and_hover_handlers_leave_state_and_publication_as_they_were() {
    let source = r#"component App
  state identity = 1
  state draft = ""
  state visible = true
  state count = 0
  state divisor = 1
  action badKey(key: string)
    count = count + 1
    divisor = 0
  action badHover(entered: bool)
    count = count + 1
    divisor = 0
  view
    column
      input keydown=badKey hover=badHover testId="field" aria-label="Field"
      for item in range(1 / divisor) key=item
        text `${item}`
"#;
    for companion in [false, true] {
        for (kind, value) in [
            (NativeEvent::Key, "a\nKeyA\nfalse\nfalse"),
            (NativeEvent::HoverEnter, ""),
        ] {
            let mut publication = Publication::selected(source, companion, 7);
            let target = publication.target("field");
            let identity = publication.core.e.shown_identity();
            let before = publication.core.e.turns(0).len();
            let event = Event::Native {
                target,
                kind,
                request: 0,
                value: value.into(),
            };
            assert_eq!(
                publication.dispatch(identity, target, event),
                Verdict::CommitRefused
            );
            assert_eq!(
                publication
                    .core
                    .e
                    .state(&["count".into(), "divisor".into()])
                    .unwrap(),
                ["0", "1"]
            );
            assert_eq!(publication.core.e.turns(0).len(), before + 1);
            assert!(publication.no_publication(), "{companion}: {kind:?}");
        }
    }
}

#[test]
fn navigation_covers_key_and_hover_before_the_next_publication() {
    let source = r#"routes nav
  tab home "/"
    detail "/detail"
component App
  state identity = 1
  state count = 0
  state draft = ""
  state visible = true
  action keyDown(name: string)
    count = count + 1
  action pointerMoved(entered: bool)
    count = count + 1
  action pushDetail
    nav = push(nav, path("detail"))
  view
    main navigationBack="back" navigationKey=`${top(nav).id}`
      for t in nav.tabs key=t.name
        for e in t.stack key=e.id
          column navigationKey=`${e.id}`
            if e.name == "home"
              input keydown=keyDown hover=pointerMoved testId="field" aria-label="Field"
              button "Push" press=pushDetail testId="push"
            else
              text "Detail"
"#;
    for companion in [false, true] {
        for (kind, value) in [
            (NativeEvent::Key, "a\nKeyA\nfalse\nfalse"),
            (NativeEvent::HoverEnter, ""),
        ] {
            let mut p = Publication::selected(source, companion, 7);
            let target = p.target("field");
            let authority = p.core.e.shown_identity();
            assert_eq!(press(&mut p.core.e, "push"), Verdict::Accepted);
            let before = p.core.e.turns(0).len();
            let native = Event::Native {
                target,
                kind,
                request: 0,
                value: value.into(),
            };
            assert_eq!(p.dispatch(authority, target, native), Verdict::Dropped);
            assert_eq!(p.core.e.turns(0).len(), before, "{companion}: {kind:?}");
            assert_eq!(p.core.e.state(&["count".into()]).unwrap(), ["0"]);
        }
    }
}

#[test]
fn submit_without_an_installed_door_changes_nothing() {
    check_uninstalled_submit(false);
}

#[test]
#[should_panic(expected = "an uninstalled submit is refused before dispatch")]
fn seeded_unconditional_submit_fails_the_absence_check() {
    check_uninstalled_submit(true);
}

fn submit_source() -> String {
    SOURCE.replace("input focus=", "input submit=add focus=")
}

fn check_uninstalled_submit(seed_install: bool) {
    let source = submit_source();
    for companion in [false, true] {
        let mut p = Publication::selected_with(&source, companion, 7, |engine| {
            if seed_install {
                engine.install_field_submit();
            }
        });
        let field = p.target("field");
        let owner = p.core.e.shown_identity();
        let before = p.core.capture();
        let input = Event::Submit { target: field };
        assert_eq!(
            p.dispatch(owner, field, input.clone()),
            Verdict::AppRefused,
            "an uninstalled submit is refused before dispatch"
        );
        assert_eq!(p.core.e.post(input), Verdict::AppRefused);
        assert_eq!(p.core.e.run(), Verdict::Idle);
        unchanged(&before, &p.core.capture(), Verdict::AppRefused).unwrap();
        assert!(p.no_publication());
    }
}

#[test]
pub(super) fn captured_submit_checks_construction_and_target() {
    let source = submit_source();
    let mut engine = captured::<false, true>(&source, 7);
    engine.install_field_policy();
    engine.install_field_submit();
    let mut d = Drive::new(engine);
    let t = target(&mut d, "field");
    let owner = d.e.shown_identity();
    let event = Event::Submit { target: t };
    let post = |e: &mut CoreEngine, identity, revision, generation| {
        e.post_shown(identity, revision, generation, event.clone())
    };
    let before = d.capture();
    assert_eq!(d.e.post(event.clone()), Verdict::WrongSession);
    assert_eq!(d.e.replay_event(event.clone(), None), Verdict::AppRefused);
    let foreign = captured::<false, true>(&source, 8).shown_identity();
    assert_eq!(
        post(&mut d.e, foreign, t.revision, t.generation),
        Verdict::WrongSession
    );
    let prior = captured::<false, true>(&source, 7).shown_identity();
    assert_eq!(
        post(&mut d.e, prior, t.revision, t.generation),
        Verdict::StaleGeneration
    );
    assert_eq!(d.e.run(), Verdict::Idle);
    assert_eq!(
        post(&mut d.e, owner, t.revision + 1, t.generation),
        Verdict::Queued
    );
    let verdict = d.e.run();
    assert_eq!(verdict, Verdict::Dropped);
    unchanged(&before, &d.capture(), verdict).unwrap();
    assert_eq!(
        post(&mut d.e, owner, t.revision, t.generation + 1),
        Verdict::Queued
    );
    let verdict = d.e.run();
    assert_eq!(verdict, Verdict::Dropped);
    unchanged(&before, &d.capture(), verdict).unwrap();

    let future = Target::new(t.revision + 1, t.node, t.generation);
    assert_eq!(
        d.e.post_shown(
            owner,
            future.revision,
            future.generation,
            Event::Submit { target: future }
        ),
        Verdict::Queued
    );
    let verdict = d.e.run();
    assert_eq!(
        verdict,
        Verdict::Dropped,
        "an unpublished revision cannot submit"
    );
    unchanged(&before, &d.capture(), verdict).unwrap();

    assert_eq!(
        post(&mut d.e, owner, t.revision, t.generation),
        Verdict::Queued
    );
    assert_eq!(d.e.run(), Verdict::Accepted);
    assert_ne!(before.state, d.capture().state);
    assert_eq!(d.e.run(), Verdict::Idle);
}

#[test]
fn captured_submit_checks_construction_and_target_after_a_due_timer() {
    let tick = "  task tick when visible key=draft:\n    after(10, hide)\n  view:";
    let source = submit_source().replace("  view:", tick);
    for companion in [false, true] {
        let mut p = Publication::selected_with(&source, companion, 7, |e| {
            e.set_captured_mode(true, true);
            e.install_field_submit();
        });
        let target = p.target("field");
        let owner = p.core.e.shown_identity();
        assert_eq!(p.core.e.live_clock(Box::new(|| 10.)), Verdict::Accepted);
        assert_eq!(p.core.e.armed_deadline().unwrap().time.at_ms, 10.);
        let verdict = p.dispatch(owner, target, Event::Submit { target });
        assert_eq!(verdict, Verdict::Dropped);
        assert_eq!(p.core.e.state(&["count".into()]).unwrap(), ["0"]);
        assert_eq!(p.core.e.state(&["visible".into()]).unwrap(), ["false"]);
    }
}

#[test]
fn image_companion_publishes_and_dispatches_the_submit_bit() {
    let source = submit_source();
    let mut p = Publication::selected_with(&source, true, 7, Captured::install_field_submit);
    let field = p.target("field");
    assert!(p
        .companion
        .as_ref()
        .unwrap()
        .producer
        .snapshot()
        .field_accepts_submit(field.node));
    let owner = p.core.e.shown_identity();
    let stale = Target::new(field.revision, field.node, field.generation + 1);
    assert_eq!(
        p.dispatch(owner, stale, Event::Submit { target: stale }),
        Verdict::Dropped
    );
    assert!(p.no_publication());
    assert_eq!(
        p.dispatch(owner, field, Event::Submit { target: field }),
        Verdict::Accepted
    );
    assert_eq!(p.core.e.state(&["count".into()]).unwrap(), ["1"]);
    assert_eq!(p.present(), 1);
    assert!(p.no_publication());
}

#[test]
fn captured_submit_checks_construction_and_target_in_imaged_fifo() {
    let source = submit_source();
    let mut core = captured::<false, true>(&source, 7);
    core.install_field_policy();
    core.install_field_submit();
    core.open("/").unwrap();
    let mut imaged = Imaged::new(core, 7).unwrap();
    let revision = imaged.take_revision().unwrap().unwrap();
    let h = revision.header;
    assert_eq!(
        imaged.acknowledge(Acknowledgement::new(h.session, h.revision, h.generation)),
        Verdict::Accepted
    );
    let node = node(&mut imaged.engine, "field");
    let snapshot = imaged.scene.producer.snapshot();
    assert!(snapshot.field_accepts_submit(node));
    let target = Target::new(
        h.revision,
        node,
        snapshot.item(node).unwrap().node.generation,
    );
    let identity = imaged.shown_identity();
    for revision in [0, h.revision + 1] {
        let unpublished = Target::new(revision, node, target.generation);
        assert_eq!(
            imaged.post_shown(
                identity,
                revision,
                target.generation,
                Event::Submit {
                    target: unpublished
                },
            ),
            Verdict::Queued
        );
        assert_eq!(
            imaged.run(),
            Verdict::Dropped,
            "an unpublished image revision cannot submit"
        );
    }
    assert_eq!(imaged.engine.state(&["count".into()]).unwrap(), ["0"]);
    assert_eq!(
        imaged.post_shown(
            identity,
            target.revision,
            target.generation,
            Event::Submit { target }
        ),
        Verdict::Queued
    );
    assert_eq!(
        imaged.run(),
        Verdict::Accepted,
        "Return uses the image publication"
    );
    assert_eq!(imaged.engine.state(&["count".into()]).unwrap(), ["1"]);
    assert_eq!(imaged.run(), Verdict::Idle);
}
