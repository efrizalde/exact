use super::harness::{event, interim, node, press};
use exact_core_engine::CoreEngine;
use exact_engine_api::{
    Acknowledgement, DialogAction, DialogCommand, DialogCommands, Engine, Event, Reply, Revision,
    Verdict,
};
use exact_scene::{Dialog, Invocation, NativeEvent, Snapshot, Target};

const SOURCE: &str = include_str!("dialogs.contract");

struct Presented {
    scene: Snapshot,
}

impl Presented {
    fn new() -> Self {
        Self {
            scene: Snapshot::default(),
        }
    }

    fn apply(&mut self, revision: &Revision) {
        self.scene.apply(revision).unwrap();
    }

    fn ack(&mut self, engine: &mut impl DialogCommands, expected: &[DialogCommand]) {
        let header = self.scene.header;
        let stamp = Acknowledgement::new(header.session, header.revision, header.generation);
        let commands = engine.acknowledge_dialogs(stamp).unwrap();
        for command in &commands {
            assert!(self.scene.row::<Dialog>(command.target).is_some());
        }
        assert_eq!(commands, expected);
        assert!(engine.acknowledge_dialogs(stamp).unwrap().is_empty());
    }

    fn publish(&mut self, engine: &mut impl DialogCommands, expected: &[DialogCommand]) {
        if let Some(revision) = engine.take_revision().unwrap() {
            self.apply(&revision);
            self.ack(engine, expected);
        } else {
            assert!(
                expected.is_empty(),
                "accepted dialog action needs a publication: {expected:?}"
            );
        }
    }
}

fn selected(mut engine: CoreEngine, url: &str) -> (CoreEngine, Presented) {
    assert!(engine.select_dialog_commands().unwrap());
    engine.open(url).unwrap();
    (engine, Presented::new())
}

fn show(target: u32) -> DialogCommand {
    DialogCommand {
        target,
        popover: None,
        action: DialogAction::ShowModal,
    }
}

fn close(target: u32) -> DialogCommand {
    DialogCommand {
        target,
        popover: None,
        action: DialogAction::Close,
    }
}

fn inventory(release: bool, url: &str) -> (CoreEngine, Presented) {
    let source = include_str!("../../../../apps/navigation-forms/app.contract");
    let engine = if release {
        interim(source, 19)
    } else {
        CoreEngine::from_app(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../apps/navigation-forms/app.contract"),
            19,
        )
        .unwrap()
    };
    let (mut engine, mut shown) = selected(engine, url);
    settle_inventory(&mut engine);
    shown.publish(&mut engine, &[]);
    (engine, shown)
}

fn settle_inventory(engine: &mut CoreEngine) {
    for work in engine.take_work() {
        let body: &[u8] = if work.url.ends_with("/items/1") {
            include_bytes!("../../../../apps/navigation-forms/data/item.json")
        } else if work.url.ends_with("/items/2") {
            include_bytes!("../../../../apps/navigation-forms/data/item-2.json")
        } else if work.url.ends_with("/items") {
            include_bytes!("../../../../apps/navigation-forms/data/items.json")
        } else {
            panic!("unexpected inventory request {}", work.url);
        };
        assert_eq!(
            engine.deliver(
                &work.capability,
                Reply::Response {
                    status: 200,
                    headers: Vec::new(),
                    body: body.to_vec(),
                }
            ),
            Verdict::Accepted
        );
    }
}

fn edit(engine: &mut CoreEngine, shown: &mut Presented) {
    let title = node(engine, "title");
    assert_eq!(
        event(
            engine,
            Event::Text {
                node: title,
                text: "Changed".into()
            }
        ),
        Verdict::Accepted
    );
    shown.publish(engine, &[]);
}

fn platform_closed(engine: &mut CoreEngine, scene: &Snapshot, node: u32) {
    let target = Target::new(
        scene.header.revision,
        node,
        scene.item(node).unwrap().node.generation,
    );
    assert_eq!(
        event(
            engine,
            Event::Native {
                target,
                kind: NativeEvent::Close,
                request: 0,
                value: String::new(),
            }
        ),
        Verdict::Accepted
    );
    engine.set_presented_dialogs(&[]);
}

fn native_press(engine: &mut CoreEngine, shown: &Presented, id: &str) -> Verdict {
    let node = node(engine, id);
    let item = shown.scene.item(node).unwrap();
    event(
        engine,
        Event::Native {
            target: Target::new(shown.scene.header.revision, node, item.node.generation),
            kind: NativeEvent::Activate,
            request: 0,
            value: String::new(),
        },
    )
}

#[test]
fn dirty_cancel_and_back_publish_the_discard_dialog() {
    for release in [false, true] {
        for control in ["cancel", "back"] {
            let (mut engine, mut shown) = inventory(release, "/items/1");
            edit(&mut engine, &mut shown);
            let dialog = node(&mut engine, "discard-dialog");
            let invoker = node(&mut engine, "keep-editing");
            assert_eq!(
                shown.scene.row::<Invocation>(invoker).unwrap().0.target,
                dialog
            );
            assert_eq!(
                native_press(&mut engine, &shown, control),
                Verdict::Accepted
            );
            shown.publish(&mut engine, &[show(dialog)]);
        }
    }
}

#[test]
fn platform_back_runs_the_authored_dirty_guard() {
    for release in [false, true] {
        let (mut engine, mut shown) = inventory(release, "/items/1");
        edit(&mut engine, &mut shown);
        let dialog = node(&mut engine, "discard-dialog");
        assert_eq!(event(&mut engine, Event::Back), Verdict::Accepted);
        assert_eq!(engine.url(), "/items/1");
        shown.publish(&mut engine, &[show(dialog)]);
    }
}

#[test]
fn resetting_the_dirty_items_stack_publishes_the_discard_stack_dialog() {
    for release in [false, true] {
        let (mut engine, mut shown) = inventory(release, "/items/1");
        edit(&mut engine, &mut shown);
        assert_eq!(
            native_press(&mut engine, &shown, "other-item"),
            Verdict::Accepted
        );
        settle_inventory(&mut engine);
        shown.publish(&mut engine, &[]);
        assert_eq!(engine.url(), "/items/2");
        let invoker = node(&mut engine, "keep-stack");
        let dialog = shown.scene.row::<Invocation>(invoker).unwrap().0.target;
        assert_eq!(
            native_press(&mut engine, &shown, "items-tab"),
            Verdict::Accepted
        );
        shown.publish(&mut engine, &[show(dialog)]);
    }
}

#[test]
fn clean_cancel_has_no_command() {
    for release in [false, true] {
        for back in [false, true] {
            let (mut engine, mut shown) = inventory(release, "/items/1");
            let verdict = if back {
                event(&mut engine, Event::Back)
            } else {
                native_press(&mut engine, &shown, "cancel")
            };
            assert_eq!(verdict, Verdict::Accepted);
            shown.publish(&mut engine, &[]);
            assert_eq!(engine.url(), "/");
        }
    }
}

#[test]
pub(super) fn command_can_follow_the_revision_that_mounts_its_target() {
    let (mut engine, mut shown) = selected(interim(SOURCE, 23), "/");
    shown.publish(&mut engine, &[]);
    assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
    let dialog = node(&mut engine, "confirm");
    assert!(shown.scene.item(dialog).is_none());
    let revision = engine.take_revision().unwrap().unwrap();
    let h = revision.header;
    assert!(engine.take_revision().unwrap().is_none());
    for (stamp, verdict) in [
        (
            Acknowledgement::new(h.session, h.revision + 1, h.generation),
            Verdict::OutOfOrder,
        ),
        (
            Acknowledgement::new(h.session + 1, h.revision, h.generation),
            Verdict::WrongSession,
        ),
        (
            Acknowledgement::new(h.session, h.revision, h.generation + 1),
            Verdict::StaleGeneration,
        ),
    ] {
        assert_eq!(engine.acknowledge_dialogs(stamp), Err(verdict));
    }
    shown.apply(&revision);
    shown.ack(&mut engine, &[show(dialog)]);
    assert_eq!(Some(shown.scene.tables()), engine.project_tables().unwrap());
}

#[test]
fn refused_turn_does_not_publish_the_command() {
    let (mut engine, mut shown) = selected(interim(SOURCE, 23), "/");
    shown.publish(&mut engine, &[]);
    assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
    let dialog = node(&mut engine, "confirm");
    shown.publish(&mut engine, &[show(dialog)]);
    assert_eq!(press(&mut engine, "refused"), Verdict::CommitRefused);
    shown.publish(&mut engine, &[]);
    assert_eq!(engine.url(), "/");
}

#[test]
fn unknown_dialog_refuses_the_turn_and_leaves_the_scene_as_it_was() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/completions/dialogs.contract");
    for release in [false, true] {
        let engine = if release {
            interim(SOURCE, 23)
        } else {
            CoreEngine::from_app(&path, 23).unwrap()
        };
        let (mut engine, mut shown) = selected(engine, "/");
        shown.publish(&mut engine, &[]);
        for (control, target) in [
            ("missing", "missing"),
            ("wrong", "ordinary"),
            ("remove", "confirm"),
        ] {
            if control == "remove" {
                assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
                let dialog = node(&mut engine, "confirm");
                shown.publish(&mut engine, &[show(dialog)]);
            }
            let before = engine.project_tables().unwrap();
            assert_eq!(press(&mut engine, control), Verdict::CommitRefused);
            let last = engine.turns(0).pop().unwrap();
            assert!(last.writes.is_empty());
            let _ = target;
            assert!(engine.take_revision().unwrap().is_none());
            assert_eq!(engine.project_tables().unwrap(), before);
        }
    }
}

#[test]
pub(super) fn close_of_an_open_dialog_is_sent_and_close_of_a_closed_dialog_is_idle() {
    let (mut engine, mut shown) = selected(interim(SOURCE, 23), "/");
    shown.publish(&mut engine, &[]);
    assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
    let dialog = node(&mut engine, "confirm");
    shown.publish(&mut engine, &[show(dialog)]);
    platform_closed(&mut engine, &shown.scene, dialog);
    assert_eq!(press(&mut engine, "hide"), Verdict::Accepted);
    assert!(engine.take_revision().unwrap().is_none());
    for invoker in [false, true] {
        if invoker {
            let node = node(&mut engine, "invoker");
            let command = shown.scene.row::<Invocation>(node).unwrap().0;
            assert_eq!(command.target, dialog);
            assert_eq!(
                native_press(&mut engine, &shown, "invoker"),
                Verdict::Accepted
            );
        } else {
            assert_eq!(press(&mut engine, "show"), Verdict::Accepted);
            shown.publish(&mut engine, &[show(dialog)]);
        }
        engine.set_presented_dialogs(&[dialog]);
        assert_eq!(press(&mut engine, "hide"), Verdict::Accepted);
        shown.publish(&mut engine, &[close(dialog)]);
        engine.set_presented_dialogs(&[]);
        assert_eq!(press(&mut engine, "hide"), Verdict::Accepted);
        assert!(engine.take_revision().unwrap().is_none());
    }
}

#[test]
fn an_alertdialog_popover_accepts_the_same_typed_show_command() {
    let (mut engine, mut shown) = selected(interim(SOURCE, 23), "/");
    shown.publish(&mut engine, &[]);
    let dialog = node(&mut engine, "alert-dialog");
    assert_eq!(press(&mut engine, "alert"), Verdict::Accepted);
    shown.publish(&mut engine, &[show(dialog)]);
}

#[test]
fn only_executable_dialog_calls_select_the_carrier() {
    let source =
        "component App\n  view\n    text \"showModal(\\\"target\\\"); close(\\\"target\\\")\"\n";
    let plan = contract::compile(source).unwrap();
    assert!(!exact_core_engine::dialog_commands_required(&plan));
    let mut engine = interim(source, 42);
    assert!(!engine.select_dialog_commands().unwrap());
    engine.open("/").unwrap();
    let mut shown = Presented::new();
    shown.publish(&mut engine, &[]);
}

#[test]
fn a_refused_revision_and_its_resend_do_not_release_a_dialog() {
    let (mut engine, mut shown) = selected(interim(SOURCE, 23), "/");
    shown.publish(&mut engine, &[]);
    assert_eq!(press(&mut engine, "mount"), Verdict::Accepted);
    let dialog = node(&mut engine, "confirm");
    shown.publish(&mut engine, &[show(dialog)]);
    platform_closed(&mut engine, &shown.scene, dialog);
    shown.publish(&mut engine, &[]);
    assert_eq!(press(&mut engine, "show"), Verdict::Accepted);
    let abandoned = engine.take_revision().unwrap().unwrap().header;
    assert_eq!(
        engine.refuse(Acknowledgement::new(
            abandoned.session,
            abandoned.revision,
            abandoned.generation
        )),
        Verdict::Accepted
    );
    shown.publish(&mut engine, &[]);

    assert_eq!(press(&mut engine, "show"), Verdict::Accepted);
    shown.publish(&mut engine, &[show(dialog)]);
}
