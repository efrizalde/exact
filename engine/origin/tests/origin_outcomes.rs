//! A settled outcome against the turn that projects it, an answer against the work it
//! answers, and a captured point against what the port can take (LLP 1172.026.006 §4–6).
mod support;
use exact_collection_api::origin::Uncertain;
use exact_collection_door::Write;
use exact_collection_door::*;
use exact_engine_api::ScrollMotion;
use exact_engine_api::*;
use exact_origin_state::Draws;
use exact_plan::collection::{CollectionPlan, Declaration, Operation, WriteSite};
use exact_plan::{asm::Asm, builder::PlanBuilder, ActionsId, Opcode, Value};
use support::*;

/// Notes with a named add that marks itself sent, an action that disarms the view's trap,
/// an add whose argument traps, and a view that refuses every turn in which each of
/// `conditions` holds while the trap is armed.
fn source(conditions: &[&str]) -> String {
    let mut source = once(
        &notes(true),
        "  state draft = \"\"\n",
        "  state draft = \"\"\n  state armed = true\n  state sent = false\n  state zero = 0\n",
    );
    source = once(
        &source,
        "  action remove(k: string):\n",
        concat!(
            "  action named:\n",
            "    write added = notes.add(Note(title=draft))\n",
            "    sent = true\n",
            "  action disarm:\n",
            "    armed = false\n",
            "  action boom:\n",
            "    write notes.add(Note(title=`${range(1 / zero).length}`))\n",
            "  action remove(k: string):\n",
        ),
    );
    if conditions.is_empty() {
        return once(
            &source,
            "      button \"Add note\" press=add testId=\"add\"\n",
            "      button \"Add note\" press=add testId=\"add\"\n      button \"Named\" press=named testId=\"named\"\n      button \"Boom\" press=boom testId=\"boom\"\n",
        );
    }
    let mut guard = String::from("      if armed:\n");
    let mut indent = String::from("        ");
    for condition in conditions {
        guard.push_str(&format!("{indent}if {condition}:\n"));
        indent.push_str("  ");
    }
    guard.push_str(&format!("{indent}for i in range(1 / zero) key=i:\n"));
    guard.push_str(&format!("{indent}  text \"never\"\n"));
    once(
        &source,
        "      button \"Add note\" press=add testId=\"add\"\n",
        &format!(
            "      button \"Add note\" press=add testId=\"add\"\n      button \"Named\" press=named testId=\"named\"\n      button \"Disarm\" press=disarm testId=\"disarm\"\n      button \"Boom\" press=boom testId=\"boom\"\n{guard}"
        ),
    )
}

fn flag(world: &World, slot: &str) -> bool {
    match world.slot(slot) {
        Value::Bool(b) => b,
        other => panic!("{slot} is {other:?}"),
    }
}

/// A failure slot's (code, reason), or `None`.
fn failure(world: &World, slot: &str) -> Option<(String, String)> {
    match world.slot(slot) {
        Value::Option(None) => None,
        Value::Option(Some(record)) => {
            let Value::Record(f) = &*record else {
                panic!("a Failure")
            };
            let s = |i: usize| f[i].as_str().unwrap().to_owned();
            Some((s(0), s(2)))
        }
        other => panic!("{slot} is {other:?}"),
    }
}

fn opened(source: &str, draws: Draws) -> World {
    let mut world = World::new(source, draws);
    world.open();
    assert_eq!(world.serve(), [Verdict::Accepted, Verdict::Accepted]);
    world
}

fn held(world: &mut World) -> CollectionWork<exact_engine_origin::CollectionCapability> {
    assert_eq!(world.take(), 1);
    world.held.pop_front().unwrap()
}

fn deliver(
    world: &mut World,
    work: &CollectionWork<exact_engine_origin::CollectionCapability>,
    reply: CollectionReply,
) -> Verdict {
    let verdict = world.engine.deliver_collection(&work.capability, reply);
    world.present();
    verdict
}

fn draw(n: u8) -> String {
    let mut bytes = [0u8; 16];
    bytes[0] = n;
    key(&bytes)
}

/// A quiet frame after the answer: no turn, no work.
fn quiet(world: &mut World) {
    assert_eq!(world.engine.run(), Verdict::Idle);
    world.present();
    assert_eq!(world.take(), 0, "a quiet frame issues nothing");
}

#[test]
fn a_refused_committed_turn_owes_its_projection_to_the_next_turn_that_stands() {
    let mut world = opened(&source(&["sent", "!pending(added)"]), counting(1));
    world.type_draft("one");
    assert_eq!(world.press("named"), Verdict::Accepted);
    assert!(flag(&world, "#collection:pending:added"));
    let edit = held(&mut world);
    let reply = world.perform(&edit.op);
    assert_eq!(deliver(&mut world, &edit, reply), Verdict::CommitRefused);
    // The port committed: the head is settled and the window is read at it.
    assert_eq!(world.engine.head().map(|h| h.seq), Some(1));
    let read = held(&mut world);
    let reply = world.perform(&read.op);
    let window = deliver(&mut world, &read, reply);
    let published = world.engine.counts().publications;
    quiet(&mut world);
    assert_eq!(
        world.engine.counts().publications,
        published,
        "a quiet frame publishes nothing"
    );
    // The next turn that stands publishes what the port settled, in one commit after it.
    assert_eq!(world.press("disarm"), Verdict::Accepted);
    assert_eq!(world.engine.counts().publications, published + 1);
    assert!(
        !flag(&world, "#collection:pending:added"),
        "a turn stood, and the port settled the edit"
    );
    assert_eq!(world.window(), [(draw(1), "one".to_owned())]);
    assert_eq!(
        window,
        Verdict::CommitRefused,
        "the window's turn carried the owed projection, which the view refused"
    );
    quiet(&mut world);
    world.type_draft("two");
    assert_eq!(world.press("named"), Verdict::Accepted);
    assert!(flag(&world, "#collection:pending:added"));
    assert_eq!(world.take(), 1, "the next edit is admitted");
    assert_eq!(
        world.engine.counts().publications,
        published + 1,
        "an accepted turn with nothing owed publishes nothing"
    );
}

#[test]
fn a_refused_refusal_turn_owes_the_named_failure() {
    let same = || Draws::Live(Box::new(|| [4; 16]));
    let mut world = opened(&source(&["failed(added)"]), same());
    world.type_draft("one");
    assert_eq!(world.press("named"), Verdict::Accepted);
    assert_eq!(world.serve(), [Verdict::Accepted, Verdict::Accepted]);
    world.type_draft("collides");
    assert_eq!(world.press("named"), Verdict::Accepted);
    assert_eq!(world.serve(), [Verdict::CommitRefused]);
    quiet(&mut world);
    assert_eq!(world.press("disarm"), Verdict::Accepted);
    assert_eq!(
        failure(&world, "#collection:failure:added").map(|f| f.1),
        Some("KeyPresent".into())
    );
    assert!(!flag(&world, "#collection:pending:added"));
}

#[test]
fn a_refused_open_turn_owes_the_collection_failure() {
    let mut world = World::new(&source(&["failed(notes)"]), counting(1));
    world.open();
    let open = held(&mut world);
    let refused = CollectionReply::Opened(Err(OriginRefusal::Descriptor));
    assert_eq!(deliver(&mut world, &open, refused), Verdict::CommitRefused);
    quiet(&mut world);
    assert_eq!(world.press("disarm"), Verdict::Accepted);
    assert_eq!(
        failure(&world, "#collection:failure:notes").map(|f| f.1),
        Some("Descriptor".into())
    );
    assert!(!flag(&world, "#collection:pending:notes"));
}

#[test]
fn a_refused_window_failure_turn_owes_the_collection_failure() {
    let mut world = World::new(&source(&["failed(notes)"]), counting(1));
    world.open();
    let open = held(&mut world);
    let reply = world.perform(&open.op);
    assert_eq!(deliver(&mut world, &open, reply), Verdict::Accepted);
    let read = held(&mut world);
    let refused = CollectionReply::Read(Err(OriginRefusal::NotOpen));
    assert_eq!(deliver(&mut world, &read, refused), Verdict::CommitRefused);
    quiet(&mut world);
    assert_eq!(world.press("disarm"), Verdict::Accepted);
    assert_eq!(
        failure(&world, "#collection:failure:notes").map(|f| f.1),
        Some("NotOpen".into())
    );
    assert!(!flag(&world, "#collection:pending:notes"));
    assert!(!flag(&world, "#collection:current:notes"));
}

#[test]
fn a_refused_reconcile_turn_owes_the_collection_failure() {
    let mut world = opened(&source(&["failed(notes)"]), counting(1));
    world.arrange_uncertain(Uncertain::Applied);
    world.type_draft("one");
    assert_eq!(world.press("named"), Verdict::Accepted);
    assert_eq!(world.serve(), [Verdict::CommitRefused]);
    quiet(&mut world);
    assert_eq!(world.press("disarm"), Verdict::Accepted);
    assert_eq!(
        failure(&world, "#collection:failure:notes").map(|f| f.1),
        Some("RecoveryRequired".into())
    );
    assert!(
        flag(&world, "#collection:pending:added"),
        "the edit stays pending"
    );
}

#[test]
fn an_older_refusal_does_not_overwrite_a_newer_attempts_failure() {
    let mut world = opened(&source(&[]), counting(1));
    world.type_draft("one");
    assert_eq!(world.press("named"), Verdict::Accepted);
    let first = held(&mut world);
    assert_eq!(world.press("named"), Verdict::Accepted);
    assert_eq!(
        failure(&world, "#collection:failure:added"),
        None,
        "the second attempt is admitted"
    );
    let CollectionOp::Edit(edit) = &first.op else {
        panic!("an edit")
    };
    let refused = CollectionReply::Edited(EditDelivery::Answer(EditReply::Refused {
        op: edit.op,
        why: OriginRefusal::KeyPresent { index: 0 },
    }));
    assert_eq!(deliver(&mut world, &first, refused), Verdict::Accepted);
    assert_eq!(
        failure(&world, "#collection:failure:added"),
        None,
        "the latest attempt's result stands"
    );
    assert!(
        flag(&world, "#collection:pending:added"),
        "the newer attempt still waits"
    );
    world.serve();
    assert!(!flag(&world, "#collection:pending:added"));
    assert_eq!(failure(&world, "#collection:failure:added"), None);
}

#[test]
fn a_committed_answer_that_does_not_follow_the_settled_head_is_refused_before_it_is_spent() {
    let mut world = opened(&source(&[]), counting(1));
    world.type_draft("one");
    assert_eq!(world.press("named"), Verdict::Accepted);
    let work = held(&mut world);
    let CollectionOp::Edit(edit) = &work.op else {
        panic!("an edit")
    };
    let op = edit.op;
    let other = OperationId {
        epoch: op.epoch,
        counter: op.counter + 1,
    };
    for head in [
        OriginHead {
            seq: 6,
            last_op: Some(op),
        },
        OriginHead {
            seq: 1,
            last_op: Some(other),
        },
        OriginHead {
            seq: 1,
            last_op: None,
        },
    ] {
        let bogus =
            CollectionReply::Edited(EditDelivery::Answer(EditReply::Committed { op, head }));
        assert_eq!(
            deliver(&mut world, &work, bogus),
            Verdict::ReplyRefused,
            "{head:?}"
        );
        assert_eq!(world.engine.head().map(|h| h.seq), Some(0));
    }
    let reply = world.perform(&work.op);
    assert_eq!(deliver(&mut world, &work, reply), Verdict::Accepted);
    assert_eq!(world.serve(), [Verdict::Accepted]);
    assert_eq!(world.window(), [(draw(1), "one".to_owned())]);
    world.type_draft("two");
    assert_eq!(world.press("add"), Verdict::Accepted);
    assert_eq!(world.serve(), [Verdict::Accepted, Verdict::Accepted]);
    assert_eq!(world.window().len(), 2, "the port took the next edit");
}

#[test]
fn a_window_at_another_head_is_refused_before_the_read_is_spent() {
    let mut world = World::new(&source(&[]), counting(1));
    world.open();
    let open = held(&mut world);
    let reply = world.perform(&open.op);
    assert_eq!(deliver(&mut world, &open, reply), Verdict::Accepted);
    let read = held(&mut world);
    let elsewhere = CollectionReply::Read(Ok(exact_collection_api::origin::OriginWindow {
        head: OriginHead {
            seq: 9,
            last_op: Some(OperationId {
                epoch: 1,
                counter: 9,
            }),
        },
        rows: Vec::new(),
    }));
    assert_eq!(deliver(&mut world, &read, elsewhere), Verdict::ReplyRefused);
    assert!(flag(&world, "#collection:pending:notes"));
    let reply = world.perform(&read.op);
    assert_eq!(deliver(&mut world, &read, reply), Verdict::Accepted);
    assert!(flag(&world, "#collection:current:notes"));
    assert!(!flag(&world, "#collection:pending:notes"));
}

#[test]
fn an_add_whose_argument_traps_consumes_its_draw() {
    let mut world = opened(&source(&[]), counting(1));
    assert_eq!(world.press("boom"), Verdict::CommitRefused);
    assert_eq!(world.draws().len(), 1, "the reached add took its draw");
    world.type_draft("next");
    assert_eq!(world.press("add"), Verdict::Accepted);
    assert_eq!(world.serve(), [Verdict::Accepted, Verdict::Accepted]);
    assert_eq!(world.window(), [(draw(2), "next".to_owned())]);
}

/// The Notes envelope with `add`'s body replaced by `markers` adds, and `save`'s put
/// argument replaced by the unit `put` emits, if given; decoded as the engine opens it.
fn hand_built(
    markers: usize,
    put: Option<fn(&mut Asm)>,
) -> Result<Vec<u8>, exact_plan::collection::Error> {
    let opened = CollectionPlan::decode(
        &envelope(&notes(false)),
        exact_plan::collection::Admission::Open,
    )
    .unwrap();
    let plan = opened.plan().clone();
    let mut declaration: Declaration = opened.declaration().clone();
    let action = |name: &str| {
        ActionsId(
            plan.actions
                .iter()
                .position(|a| plan.str(a.name) == name)
                .unwrap() as u32,
        )
    };
    let (add, save) = (action("add"), action("save"));
    let argument = declaration
        .sites
        .iter()
        .find(|s| s.action == add)
        .unwrap()
        .argument;
    let mut builder = PlanBuilder::from_plan(plan);
    let mut body = Asm::new();
    let mut offsets = Vec::new();
    for _ in 0..markers {
        offsets.push(body.position());
        body.simple(Opcode::Unit).simple(Opcode::Pop);
    }
    body.simple(Opcode::Unit);
    let body = builder.code(body);
    builder.set_action_body(add, body);
    let put = put.map(|emit| {
        let mut unit = Asm::new();
        emit(&mut unit);
        builder.code(unit)
    });
    let mut sites: Vec<WriteSite> = offsets
        .into_iter()
        .map(|statement_offset| WriteSite {
            action: add,
            statement_offset,
            operation: Operation::Add,
            argument,
            result: None,
            pending: None,
        })
        .collect();
    for site in declaration.sites.iter().filter(|s| s.action != add) {
        let mut site = site.clone();
        if let (Some(put), true) = (put, site.action == save) {
            site.argument = put;
        }
        sites.push(site);
    }
    sites.sort_by_key(|s| (s.action.0, s.statement_offset));
    declaration.sites = sites.into();
    let plan = builder.finish().unwrap();
    let bytes = CollectionPlan::encode(&plan, &[declaration])?;
    CollectionPlan::decode(&bytes, exact_plan::collection::Admission::Open)?;
    Ok(bytes)
}

fn hand_opened(bytes: &[u8]) -> World {
    let mut world = World::from_envelope(bytes, counting(1), 0);
    world.open();
    assert_eq!(world.serve(), [Verdict::Accepted, Verdict::Accepted]);
    world
}

/// The journal and recorded refusal messages, where a refused turn names its refusal.
fn refusal(world: &World) -> String {
    let mut lines = world.engine.engine().journal_lines();
    let plan = world.engine.engine().plan();
    for turn in 0..world.engine.next_turn_index() {
        if let Some(refused) = world.engine.engine().action_refusal(turn) {
            lines.push(format!("{:?} {}", refused.error, refused.message(plan)));
        }
    }
    lines.join("\n")
}

#[test]
fn an_action_reaching_nine_markers_is_refused_at_capture() {
    let mut world = hand_opened(&hand_built(8, None).unwrap());
    world.type_draft("eight");
    assert_eq!(
        world.press("add"),
        Verdict::Accepted,
        "eight points are one edit"
    );
    assert_eq!(world.serve(), [Verdict::Accepted, Verdict::Accepted]);
    let mut world = hand_opened(&hand_built(9, None).unwrap());
    world.type_draft("nine");
    assert_eq!(world.press("add"), Verdict::CommitRefused);
    assert!(refusal(&world).contains("eight"), "{}", refusal(&world));
    assert_eq!(world.take(), 0, "nothing is released");
    assert_eq!(world.engine.counts().edits, 0, "no operation is minted");
}

#[test]
fn a_put_whose_argument_builds_a_scalar_is_refused_at_decode() {
    let refused = hand_built(1, Some(|unit| _ = unit.number(1.)));
    assert!(
        matches!(
            refused,
            Err(exact_plan::collection::Error::Collection {
                reason: exact_plan::collection::Refusal::Argument,
                ..
            })
        ),
        "{:?}",
        refused.map(|_| ())
    );
    let refused = hand_built(1, Some(|unit| _ = unit.bool(true)));
    assert!(refused.is_err(), "a boolean is no row either");
}

#[test]
fn a_put_whose_argument_is_not_a_row_is_refused_at_capture() {
    // The parameter's title is a string: undecidable from the unit's last instruction.
    let title = |unit: &mut Asm| _ = unit.load_param(0).field(1);
    let mut world = hand_opened(&hand_built(1, Some(title)).expect("admitted"));
    world.type_draft("one");
    assert_eq!(world.press("add"), Verdict::Accepted);
    assert_eq!(world.serve(), [Verdict::Accepted, Verdict::Accepted]);
    let title = world.window()[0].1.clone();
    let save = world.node(&format!("save-{title}")).unwrap();
    assert_eq!(
        world.engine.post(Event::Press { node: save }),
        Verdict::Queued
    );
    let verdict = world.engine.run();
    world.present();
    let taken = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| world.take()));
    assert!(taken.is_ok(), "taking the turn's work panicked");
    assert_eq!(taken.unwrap(), 0, "nothing is released");
    assert_eq!(verdict, Verdict::CommitRefused);
    assert!(refusal(&world).contains("row"), "{}", refusal(&world));
}

#[test]
fn a_store_refusal_reaches_the_app_with_the_stores_remedy() {
    let mut world = World::new(&source(&[]), counting(1));
    world.open();
    let open = held(&mut world);
    let why = OriginRefusal::Store(exact_collection_api::origin::StoreWhy::ReopenStore);
    let refused = CollectionReply::Opened(Err(why));
    assert_eq!(deliver(&mut world, &open, refused), Verdict::Accepted);
    let Value::Option(Some(record)) = world.slot("#collection:failure:notes") else {
        panic!("a failure")
    };
    let Value::Record(fields) = &*record else {
        panic!("a Failure")
    };
    let field = |i: usize| fields[i].as_str().unwrap().to_owned();
    assert_eq!(
        (field(0), field(1), field(2)),
        (
            "collection-open".to_owned(),
            "resolve the I/O failure and reopen the store".to_owned(),
            "Store".to_owned()
        )
    );
}

/// Notes over a short list whose start edge adds a row (named `added` when `named`) and
/// whose end edge traps.
fn edges(named: bool) -> String {
    let mut source = once(
        &notes(false),
        "  state draft = \"\"\n",
        "  state draft = \"\"\n  state zero = 0\n  state count = 0\n",
    );
    source = once(
        &source,
        "  action remove(k: string):\n",
        concat!(
            "  action edgeAdd:\n",
            "    write ADDED notes.add(Note(title=\"edge\"))\n",
            "  action edgeTrap:\n",
            "    count = range(1 / zero).length\n",
            "  action remove(k: string):\n",
        ),
    );
    source = source.replace("ADDED ", if named { "added = " } else { "" });
    once(
        &source,
        "estimated-item-height=48:\n",
        "estimated-item-height=48 reach-margin=\"0px\" reachstart=edgeAdd reachend=edgeTrap testId=\"list\":\n",
    )
}

/// The slots a recorded turn wrote.
fn written(turn: &Turn) -> Vec<String> {
    turn.writes.iter().map(|w| w.slot.clone()).collect()
}

/// Open `source` over two rows and scroll once, reaching both edges.
fn scrolled(source: &str) -> (World, u64, Verdict) {
    let mut world = World::with_rows(source, counting(1), 2);
    world.open();
    assert_eq!(world.serve(), [Verdict::Accepted, Verdict::Accepted]);
    let list = world.node("list").expect("the list");
    let scroll = Event::Scroll {
        node: list,
        motion: ScrollMotion::By(0.0),
        position: None,
    };
    let from = world.engine.next_turn_index();
    let posted = world.engine.post(scroll);
    let verdict = if posted == Verdict::Queued {
        world.engine.run()
    } else {
        posted
    };
    world.present();
    (world, from, verdict)
}

#[test]
fn a_public_turn_reported_refused_releases_no_edit() {
    let (mut world, from, verdict) = scrolled(&edges(false));
    assert_eq!(verdict, Verdict::CommitRefused, "the end edge traps");
    let turns = world.engine.turns(from);
    assert_eq!(
        turns.len(),
        2,
        "the refused turn and the publication of what it discarded: {turns:?}"
    );
    assert_eq!(turns[0].verdict, Verdict::CommitRefused);
    assert_eq!(turns[1].verdict, Verdict::Accepted);
    // The start edge's add enters the list in its turn, so the edge, reached again, runs
    // again: each run drew its key.
    assert_eq!(
        world.draws().len(),
        3,
        "the start edge's adds drew their keys"
    );
    assert_eq!(
        world.take(),
        0,
        "a public turn reported refused releases nothing"
    );
    assert_eq!(world.engine.counts().edits, 0);
}

/// Open, name an add, and leave its committed answer and window owed: both of their turns
/// are refused by the armed view.
fn owing() -> World {
    let mut world = opened(&source(&["sent", "!pending(added)"]), counting(1));
    world.type_draft("one");
    assert_eq!(world.press("named"), Verdict::Accepted);
    let edit = held(&mut world);
    let reply = world.perform(&edit.op);
    assert_eq!(deliver(&mut world, &edit, reply), Verdict::CommitRefused);
    let read = held(&mut world);
    let reply = world.perform(&read.op);
    assert_eq!(deliver(&mut world, &read, reply), Verdict::CommitRefused);
    assert!(flag(&world, "#collection:pending:added"));
    world
}

#[test]
fn an_owed_publication_is_its_own_public_turn() {
    let mut world = owing();
    // An accepted turn while the view still refuses: the publication is its own turn,
    // refused, and what is owed stays owed.
    let from = world.engine.next_turn_index();
    let node = world.node("draft").expect("draft field");
    let text = Event::Text {
        node,
        text: "two".into(),
    };
    assert_eq!(world.engine.post(text), Verdict::Queued);
    assert_eq!(world.engine.run(), Verdict::Accepted);
    world.present();
    let turns = world.engine.turns(from);
    assert_eq!(
        turns.len(),
        2,
        "the input's turn and the publication's: {turns:?}"
    );
    assert!(matches!(turns[0].cause, Cause::Event(Event::Text { .. })));
    assert_eq!(turns[0].verdict, Verdict::Accepted);
    assert_eq!(written(&turns[0]), ["draft"], "only the input's writes");
    assert!(matches!(turns[1].cause, Cause::Deliver(_)));
    assert_eq!(
        turns[1].verdict,
        Verdict::CommitRefused,
        "the view refuses it again"
    );
    assert!(flag(&world, "#collection:pending:added"), "still owed");
    // The next accepted turn publishes it, again as its own turn.
    let from = world.engine.next_turn_index();
    assert_eq!(world.press("disarm"), Verdict::Accepted);
    let turns = world.engine.turns(from);
    assert_eq!(turns.len(), 2, "{turns:?}");
    assert_eq!(written(&turns[0]), ["armed"], "only disarm's writes");
    assert!(matches!(turns[1].cause, Cause::Deliver(_)));
    assert_eq!(turns[1].verdict, Verdict::Accepted);
    assert!(written(&turns[1]).contains(&"#collection:pending:added".to_owned()));
    assert!(!flag(&world, "#collection:pending:added"));
    assert_eq!(world.window(), [(draw(1), "one".to_owned())]);
    quiet(&mut world);
}

#[test]
fn an_accepted_clock_turn_with_nothing_due_publishes_what_is_owed() {
    let mut world = owing();
    let from = world.engine.next_turn_index();
    let posted = world.engine.post(Event::Clock { by_ms: Some(5.0) });
    let verdict = if posted == Verdict::Queued {
        world.engine.run()
    } else {
        posted
    };
    world.present();
    assert_eq!(verdict, Verdict::Accepted, "no callback is due");
    let turns = world.engine.turns(from);
    assert!(
        turns.iter().any(|t| matches!(t.cause, Cause::Deliver(_))),
        "an accepted clock turn is followed by the publication's own turn: {turns:?}"
    );
    assert!(
        turns.iter().any(|t| t.verdict == Verdict::CommitRefused),
        "the armed view refuses the publication, which leaves its trace"
    );
}

/// The two rows `scrolled` opens over, as the window holds them before the scroll.
fn two_rows() -> Vec<(String, String)> {
    (0..2)
        .map(|i| (format!("r{i:08}"), format!("note {i}")))
        .collect()
}

#[test]
fn a_discarded_edit_owes_back_the_statuses_its_standing_commit_wrote() {
    let (mut world, _, verdict) = scrolled(&edges(true));
    assert_eq!(verdict, Verdict::CommitRefused);
    assert_eq!(world.take(), 0, "nothing is released");
    // The start edge's commit stood and wrote the admission status; the publication that
    // followed the refused scroll put back the statuses as they were before it.
    assert!(!flag(&world, "#collection:pending:added"));
    assert_eq!(failure(&world, "#collection:failure:added"), None);
    // The next accepted turn owes nothing more: it is the input's turn alone.
    let from = world.engine.next_turn_index();
    world.type_draft("next");
    let turns = world.engine.turns(from);
    assert_eq!(turns.len(), 1, "the input's turn alone: {turns:?}");
    // A write is admitted again.
    assert_eq!(world.press("add"), Verdict::Accepted);
    assert_eq!(world.take(), 1);
}

/// A refused public turn's discarded rows and statuses are published as soon as the
/// public entry that refused it returns, with no further input: the window holds the rows
/// before the scroll, and nothing that was never admitted can be pressed.
#[test]
fn a_refused_scroll_takes_back_the_rows_and_statuses_it_discarded_before_it_returns() {
    let (mut world, from, verdict) = scrolled(&edges(true));
    assert_eq!(verdict, Verdict::CommitRefused, "the end edge traps");
    assert_eq!(world.window(), two_rows(), "the discarded rows are gone");
    assert_eq!(world.shown_titles(), ["note 0", "note 1"]);
    assert!(
        world.node("remove-edge").is_none(),
        "no discarded row to press"
    );
    assert!(!flag(&world, "#collection:pending:added"));
    assert_eq!(failure(&world, "#collection:failure:added"), None);
    let turns = world.engine.turns(from);
    assert_eq!(turns.len(), 2, "the scroll and the publication: {turns:?}");
    assert_eq!(turns[0].verdict, Verdict::CommitRefused);
    assert!(matches!(turns[1].cause, Cause::Deliver(_)));
    assert_eq!(turns[1].verdict, Verdict::Accepted);
    assert_eq!(world.take(), 0, "nothing is released");
    assert_eq!(world.engine.counts().edits, 0);
}

/// `edges(true)` whose start edge also marks itself sent, and a view that refuses every
/// turn in which, while armed, the edge was sent and `added` is not pending: the
/// publication that takes the scroll's rows back.
fn armed_edges() -> String {
    let mut source = once(
        &edges(true),
        "  state zero = 0\n",
        "  state zero = 0\n  state armed = true\n  state sent = false\n",
    );
    source = once(
        &source,
        "    write added = notes.add(Note(title=\"edge\"))\n",
        "    write added = notes.add(Note(title=\"edge\"))\n    sent = true\n",
    );
    source = once(
        &source,
        "  action remove(k: string):\n",
        "  action disarm:\n    armed = false\n  action remove(k: string):\n",
    );
    once(
        &source,
        "      button \"Add note\" press=add testId=\"add\"\n",
        concat!(
            "      button \"Add note\" press=add testId=\"add\"\n",
            "      button \"Disarm\" press=disarm testId=\"disarm\"\n",
            "      if armed:\n",
            "        if sent:\n",
            "          if !pending(added):\n",
            "            for i in range(1 / zero) key=i:\n",
            "              text \"never\"\n",
        ),
    )
}

/// The publication after a refused scroll, itself refused, keeps what is owed: an
/// accepted turn that writes no slot does not try again; the next accepted turn that
/// writes one does, once.
#[test]
fn a_refused_publication_after_a_refused_scroll_retries_once_after_a_writing_turn() {
    let (mut world, from, verdict) = scrolled(&armed_edges());
    assert_eq!(verdict, Verdict::CommitRefused);
    let turns = world.engine.turns(from);
    assert_eq!(turns.len(), 2, "the scroll and the publication: {turns:?}");
    assert!(matches!(turns[1].cause, Cause::Deliver(_)));
    assert_eq!(
        turns[1].verdict,
        Verdict::CommitRefused,
        "the view refuses it"
    );
    assert!(flag(&world, "#collection:pending:added"), "still owed");
    let from = world.engine.next_turn_index();
    let posted = world.engine.post(Event::Clock { by_ms: Some(5.0) });
    if posted == Verdict::Queued {
        assert_eq!(world.engine.run(), Verdict::Accepted);
    }
    world.present();
    let turns = world.engine.turns(from);
    assert!(
        turns.iter().all(|t| !matches!(t.cause, Cause::Deliver(_))),
        "no attempt after a turn that wrote no slot: {turns:?}"
    );
    let from = world.engine.next_turn_index();
    assert_eq!(world.press("disarm"), Verdict::Accepted);
    let turns = world.engine.turns(from);
    assert_eq!(
        turns.len(),
        2,
        "disarm's turn and the publication: {turns:?}"
    );
    assert_eq!(turns[1].verdict, Verdict::Accepted);
    assert!(!flag(&world, "#collection:pending:added"));
    assert_eq!(world.window(), two_rows());
    assert_eq!(world.take(), 0);
}

/// Notes over a short list whose start edge adds `start` rows titled `s0…` and whose end
/// edge adds `end` rows titled `e0…`.
fn adding_edges(start: usize, end: usize) -> String {
    let adds = |prefix: &str, n: usize| -> String {
        (0..n)
            .map(|i| format!("    write notes.add(Note(title=\"{prefix}{i}\"))\n"))
            .collect()
    };
    let actions = format!(
        "  action edgeStart:\n{}  action edgeEnd:\n{}  action remove(k: string):\n",
        adds("s", start),
        adds("e", end)
    );
    let source = once(&notes(false), "  action remove(k: string):\n", &actions);
    once(
        &source,
        "estimated-item-height=48:\n",
        "estimated-item-height=48 reach-margin=\"0px\" reachstart=edgeStart reachend=edgeEnd testId=\"list\":\n",
    )
}

/// The titles an edit adds, in its order.
fn added_titles(edit: &CollectionOp) -> Vec<String> {
    let CollectionOp::Edit(edit) = edit else {
        panic!("an edit")
    };
    (edit.writes.iter())
        .map(|write| match write {
            Write::Add(row) => match &row.fields[1] {
                exact_collection_api::Value::Text(title) => title.clone(),
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        })
        .collect()
}

#[test]
fn an_accepted_public_turn_releases_one_edit_of_every_point_its_actions_reached() {
    // The start edge's adds enter the list in its turn, so the edge, reached again, runs
    // once more before the end edge.
    let (mut world, from, verdict) = scrolled(&adding_edges(2, 4));
    assert_eq!(verdict, Verdict::Accepted);
    assert_eq!(world.engine.turns(from).len(), 1, "one public turn");
    assert_eq!(world.take(), 1, "one edit");
    let edit = world.held.pop_front().unwrap();
    assert_eq!(
        added_titles(&edit.op),
        ["s0", "s1", "s0", "s1", "e0", "e1", "e2", "e3"],
        "every point, in execution order"
    );
    // The bound of eight is over the public turn: a ninth point in its second action (the
    // start edge's second run) refuses that action, and the turn releases nothing.
    let (mut world, _, verdict) = scrolled(&adding_edges(5, 5));
    assert_eq!(verdict, Verdict::CommitRefused);
    assert!(refusal(&world).contains("eight"), "{}", refusal(&world));
    assert_eq!(world.take(), 0);
}

/// Stated, not changed: an edge handler that adds to its own list runs again in the same
/// scroll. The measured-page rule an ordinary list follows when its edge handler grows the
/// list synchronously reaches the edge again; a press handler runs once.
#[test]
fn an_edge_handler_that_grows_its_own_list_runs_again_in_one_scroll_and_a_press_once() {
    let (mut world, _, verdict) = scrolled(&adding_edges(1, 0));
    assert_eq!(verdict, Verdict::Accepted);
    assert_eq!(world.take(), 1, "one edit");
    let edit = world.held.pop_front().unwrap();
    assert_eq!(
        added_titles(&edit.op),
        ["s0", "s0", "s0"],
        "the edge ran three times"
    );
    let reply = world.perform(&edit.op);
    assert_eq!(deliver(&mut world, &edit, reply), Verdict::Accepted);
    world.serve();
    world.type_draft("pressed");
    assert_eq!(world.press("add"), Verdict::Accepted);
    world.take();
    let edit = world.held.pop_front().expect("the press's edit");
    assert_eq!(added_titles(&edit.op), ["pressed"], "the press ran once");
}

/// A refusal the port names `KeyMissing` (a set of an absent key, LLP 1203.001 §3) is told
/// by that name, and its edit folds out: the list shows what it showed before the write.
#[test]
fn a_refusal_as_missing_names_its_reason_and_folds_the_edit_out() {
    let mut world = opened(&source(&[]), counting(1));
    let before = world.shown_titles();
    world.type_draft("one");
    assert_eq!(world.press("named"), Verdict::Accepted);
    assert_eq!(
        world.shown_titles(),
        ["one"],
        "the admitted write shows at once"
    );
    let work = held(&mut world);
    let CollectionOp::Edit(edit) = &work.op else {
        panic!("an edit")
    };
    let refused = CollectionReply::Edited(EditDelivery::Answer(EditReply::Refused {
        op: edit.op,
        why: OriginRefusal::KeyMissing { index: 0 },
    }));
    assert_eq!(deliver(&mut world, &work, refused), Verdict::Accepted);
    assert_eq!(
        failure(&world, "#collection:failure:added").map(|f| f.1),
        Some("KeyMissing".into())
    );
    assert_eq!(world.shown_titles(), before, "the window is as it was");
}

/// Notes saved by `set`: a row's save sets its title to the draft, and a set of a typed
/// key's title, named `saved`, reaches a row no control shows.
fn saved_by_set() -> String {
    let source = once(
        &notes(false),
        "    write notes.put(Note(id=n.id, title=draft))\n",
        "    write notes.set(n.id, title=draft)\n",
    );
    let source = once(
        &source,
        "  state draft = \"\"\n",
        "  state draft = \"\"\n  state typed = \"\"\n",
    );
    let source = once(
        &source,
        "  action remove(k: string):\n",
        concat!(
            "  action typeKey(v: string):\n",
            "    typed = v\n",
            "  action setTyped:\n",
            "    write saved = notes.set(typed, title=draft)\n",
            "  action remove(k: string):\n",
        ),
    );
    once(
        &source,
        "      button \"Add note\" press=add testId=\"add\"\n",
        concat!(
            "      button \"Add note\" press=add testId=\"add\"\n",
            "      input value=typed input=typeKey aria-label=\"Key\" testId=\"typed\"\n",
            "      button \"Set typed\" press=setTyped testId=\"set-typed\"\n",
        ),
    )
}

fn type_into(world: &mut World, id: &str, text: &str) {
    let node = world.node(id).unwrap_or_else(|| panic!("no field {id}"));
    let event = Event::Text {
        node,
        text: text.into(),
    };
    assert_eq!(world.engine.post(event), Verdict::Queued);
    assert_eq!(world.engine.run(), Verdict::Accepted);
    world.present();
}

/// Perform the oldest released edit through `port` and deliver its answer.
fn answer(
    world: &mut World,
    port: &dyn Fn(&mut World, &CollectionOp) -> CollectionReply,
) -> CollectionReply {
    world.take();
    let edit = (world.held.iter()).position(|w| matches!(w.op, CollectionOp::Edit(_)));
    let work = world.held.remove(edit.expect("an edit")).unwrap();
    let reply = port(world, &work.op);
    assert_eq!(deliver(world, &work, reply.clone()), Verdict::Accepted);
    reply
}

/// The window of a set, with the port's answers made by `port`: a set of a row in the
/// run shows the merged row before its answer; a set that changes nothing counts no
/// visible change; a set of a row an earlier committed edit removed is refused as
/// missing, the list stays as it was and the named failure holds the reason.
fn a_set_in_the_window(
    port: &dyn Fn(&mut World, &CollectionOp) -> CollectionReply,
) -> Result<(), String> {
    let mut world = World::with_rows(&saved_by_set(), counting(1), 3);
    world.open();
    assert_eq!(world.serve(), [Verdict::Accepted, Verdict::Accepted]);
    let first = world.window();
    let row = |k: &str, t: &str| (k.to_owned(), t.to_owned());
    world.type_draft("renamed");
    assert_eq!(world.press("save-note 0"), Verdict::Accepted);
    let mut merged = first.clone();
    merged[0] = row("r00000000", "renamed");
    if world.window() != merged || world.shown_titles()[0] != "renamed" {
        return Err(format!("before the answer: {:?}", world.window()));
    }
    answer(&mut world, port);
    world.serve();
    if world.window() != merged {
        return Err(format!("after the answer: {:?}", world.window()));
    }
    let counts = world.engine.counts();
    assert_eq!(world.press("save-renamed"), Verdict::Accepted);
    let after = world.engine.counts();
    let moved = |c: &exact_origin_state::OriginCounts| (c.entering, c.changed, c.leaving);
    if (after.captures, moved(&after)) != (counts.captures + 1, moved(&counts)) {
        return Err(format!(
            "a set that changes nothing moved (entering, changed, leaving) from {:?} to {:?}",
            moved(&counts),
            moved(&after)
        ));
    }
    answer(&mut world, port);
    world.serve();
    assert_eq!(world.press("remove-note 1"), Verdict::Accepted);
    type_into(&mut world, "typed", "r00000001");
    world.type_draft("again");
    assert_eq!(world.press("set-typed"), Verdict::Accepted);
    let removed = vec![merged[0].clone(), merged[2].clone()];
    if world.window() != removed {
        return Err(format!("the set of a removed row: {:?}", world.window()));
    }
    let reply = answer(&mut world, port);
    if !matches!(
        reply,
        CollectionReply::Edited(EditDelivery::Answer(EditReply::Committed { .. }))
    ) {
        return Err(format!("the remove: {reply:?}"));
    }
    let reply = answer(&mut world, port);
    let missing = |why: &OriginRefusal| matches!(why, OriginRefusal::KeyMissing { .. });
    let refused = matches!(
        &reply,
        CollectionReply::Edited(EditDelivery::Answer(EditReply::Refused { why, .. })) if missing(why)
    );
    world.serve();
    let failed = failure(&world, "#collection:failure:saved").map(|f| f.1);
    if !refused || world.window() != removed || failed.as_deref() != Some("KeyMissing") {
        return Err(format!(
            "the set of a removed row: {reply:?}, {:?}, failure {failed:?}",
            world.window()
        ));
    }
    Ok(())
}

#[test]
fn a_set_shows_its_merged_row_before_the_answer_and_one_of_a_removed_row_is_missing() {
    a_set_in_the_window(&|world, op| world.perform(op)).unwrap();
}

/// Seed: a port that is handed a put of the draft where the capture made a set.
#[test]
fn a_set_performed_as_a_put_of_the_draft_is_refused() {
    let as_put = |world: &mut World, op: &CollectionOp| {
        let mut op = op.clone();
        if let CollectionOp::Edit(edit) = &mut op {
            for write in &mut edit.writes {
                if let Write::Set { key, fields } = write {
                    let mut row = key.clone();
                    row.extend(fields.iter().map(|(_, value)| value.clone()));
                    let shape = world.shape;
                    *write = Write::Put(exact_collection_api::Row {
                        shape,
                        version: VERSION,
                        fields: row,
                    });
                }
            }
        }
        world.perform(&op)
    };
    let refused = a_set_in_the_window(&as_put).unwrap_err();
    assert!(refused.starts_with("the set of a removed row"), "{refused}");
    println!("{refused}");
}

#[cfg(not(exact_native))]
#[test]
fn seeded_field_submit_concludes_only_its_own_collection_turn() {
    let src = once(
        &source(&["sent"]),
        "input=typeTitle",
        "input=typeTitle submit=named",
    );
    let mut world = World::new(&src, counting(1));
    world.engine.open("/").unwrap();
    let identity = world.engine.shown_identity();
    let revision = world.engine.take_revision().unwrap().unwrap();
    let mut scene = exact_scene::Snapshot::default();
    scene.apply(&revision).unwrap();
    let h = scene.header;
    world
        .engine
        .acknowledge(Acknowledgement::new(h.session, h.revision, h.generation));
    assert_eq!(world.serve(), [Verdict::Accepted, Verdict::Accepted]);
    let node = world.node("draft").unwrap();
    let generation = scene.item(node).unwrap().node.generation;
    let submit = Event::Field {
        node,
        action: FieldAction::Submit,
    };
    assert_eq!(world.engine.post(submit.clone()), Verdict::AppRefused);
    let post = |world: &mut World, owner| {
        assert_eq!(
            world
                .engine
                .post_shown(identity, h.revision, owner, submit.clone()),
            Verdict::Queued
        );
        world.engine.run()
    };
    world.type_draft("discard");
    assert_eq!(post(&mut world, generation + 1), Verdict::Dropped);
    assert!(world.draws().is_empty());
    assert_eq!(post(&mut world, generation), Verdict::CommitRefused);
    assert_eq!(world.draws().len(), 1);
    assert!(!flag(&world, "sent"));
    assert_eq!(world.take(), 0);
    assert_eq!(world.press("disarm"), Verdict::Accepted);
    world.type_draft("keep");
    let start = world.engine.next_turn_index();
    assert_eq!(post(&mut world, generation), Verdict::Accepted);
    let turn = &world.engine.turns(start)[0];
    assert!(matches!(turn.cause,Cause::Event(Event::Shown{ref input,..}) if **input==submit));
    assert!(flag(&world, "sent"));
    assert_eq!(added_titles(&held(&mut world).op), ["keep"]);
}
