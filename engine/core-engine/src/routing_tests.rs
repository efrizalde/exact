//! The router's turns on the core: every input is a turn, with its own clock reading and
//! its own diagnostic, and a cold open the location table refuses installs nothing.
use super::*;
use crate::failure_tests::{Host, Op};
use std::{cell::Cell, rc::Rc};

/// A table with a parameter and a notfound row, and a text whose input writes the router.
const TYPED: &str = "routes nav\n  home \"/\"\n  item \"/item/:id\"\n  notfound\ncomponent App\n  state n = 0\n  action follow(url: string)\n    nav = go(nav, url)\n  action done\n    n = n + 1\n  view\n    column\n      text top(nav).url testId=\"url\"\n      text \"follow\" input=follow testId=\"follow\"\n";

/// [`TYPED`] with a native field whose input writes the router.
#[cfg(exact_native)]
const FIELD: &str = "routes nav\n  home \"/\"\n  item \"/item/:id\"\n  notfound\ncomponent App\n  state n = 0\n  action follow(url: string)\n    nav = go(nav, url)\n  action done\n    n = n + 1\n  view\n    column\n      text top(nav).url testId=\"url\"\n      input input=follow submit=done aria-label=\"Location\" testId=\"field\"\n";

/// An engine on `plan`, opened at `/` and presented, whose clock reads ten past its
/// last reading each time it is read, and that last reading.
fn host(plan: &Plan) -> (Host, Rc<Cell<f64>>) {
    let mut h = Host::new(plan);
    h.engine.open("/").unwrap();
    h.apply(&Op::Present);
    let last = Rc::new(Cell::new(0.));
    let clock = last.clone();
    h.engine.live_clock(Box::new(move || {
        clock.set(clock.get() + 10.);
        clock.get()
    }));
    (h, last)
}

/// Two completed value observations of one displayed field, the first a location the table
/// refuses and the second one it opens, are two turns (three with launch), and each reads
/// the clock itself: the second commits at a reading later than any the first took.
#[cfg(exact_native)]
#[test]
fn two_field_values_are_two_turns_each_with_its_own_clock() {
    use exact_scene::{Observed, Phase};
    let plan = contract::compile(FIELD).unwrap();
    let (mut h, last) = host(&plan);
    let Ok(Answered::Node(Some(node))) = h.engine.sync(Question::Find {
        test_id: "field".into(),
    }) else {
        panic!("missing field")
    };
    let head = h.scene.header;
    let generation = h.scene.item(node).unwrap().node.generation;
    let observe = |text: &str| {
        let mut record = Observation::new(
            head.session,
            head.revision,
            head.generation,
            node,
            generation,
            1,
            Observed::Value as u32,
            Phase::Completed as u32,
        );
        record.value_count = text.len() as u32;
        Event::Observed {
            record,
            value: text.as_bytes().to_vec(),
        }
    };
    let now = |e: &CoreEngine| e.session.as_ref().unwrap().now();
    let first = (h.engine.post(observe("/item/1?a=1&a=2")), h.engine.run());
    assert_eq!(first, (Verdict::Queued, Verdict::CommitRefused));
    assert_eq!(now(&h.engine), 0., "a refused turn keeps the time");
    let sampled = last.get();
    assert!(sampled > 0., "the refused turn read the clock");
    let second = (h.engine.post(observe("/item/222")), h.engine.run());
    assert_eq!(second, (Verdict::Queued, Verdict::Accepted));
    let turns = &h.engine.log.turns;
    let verdicts: Vec<_> = turns.iter().map(|t| (t.index, t.verdict)).collect();
    assert_eq!(
        verdicts,
        [
            (0, Verdict::Accepted),
            (1, Verdict::CommitRefused),
            (2, Verdict::Accepted)
        ]
    );
    assert!(
        now(&h.engine) > sampled,
        "the second input commits at {}, a reading the first took",
        now(&h.engine)
    );
    assert_eq!(h.engine.url, "/item/222");
}

/// A refused input posted a hundred times is a hundred turns, each with its own
/// diagnostic; a later input that commits is a turn of its own and leaves the earlier
/// diagnostics where they were.
#[test]
fn a_hundred_refused_repeats_are_a_hundred_turns_each_with_its_diagnostic() {
    let plan = contract::compile(TYPED).unwrap();
    let (mut h, _) = host(&plan);
    let Ok(Answered::Node(Some(node))) = h.engine.sync(Question::Find {
        test_id: "follow".into(),
    }) else {
        panic!("missing field")
    };
    let mut type_ = |text: &str| {
        let event = Event::Text {
            node,
            text: text.into(),
        };
        (h.engine.post(event), h.engine.run()).1
    };
    for _ in 0..100 {
        assert_eq!(type_("/item/1?a=1&a=2"), Verdict::CommitRefused);
    }
    assert_eq!(type_("/item/1"), Verdict::Accepted);
    let e = &h.engine;
    assert_eq!(
        e.log.turns.len(),
        102,
        "launch, a hundred refusals and the commit"
    );
    for (i, turn) in e.log.turns.iter().enumerate() {
        assert_eq!(turn.index, i as u64);
    }
    let refused: Vec<u64> = (0..102)
        .filter(|i| e.action_refusal(*i).is_some())
        .collect();
    assert_eq!(
        refused,
        (1..=100).collect::<Vec<_>>(),
        "one diagnostic a refused turn"
    );
    assert_eq!(e.log.refused.len(), 100);
    assert_eq!(e.url, "/item/1");
}

/// A cold open at a location whose notfound spelling names a declared row with a parameter
/// the table refuses is refused, and installs no session: the host is never told an empty
/// URL.
#[test]
fn a_cold_open_whose_fallback_reopens_to_a_refusal_is_refused() {
    let plan = contract::compile(TYPED).unwrap();
    let mut h = Host::new(&plan);
    let opened = h.engine.open("/missing/../item/%2F");
    assert!(opened.is_err(), "{opened:?}");
    assert!(h.engine.session.is_none(), "no session is installed");
    assert_eq!(h.engine.url(), "");
    assert_eq!(h.engine.open("/").as_deref(), Ok("/"));
}

/// A tab whose stack takes a pushed page, each entry a panel, and a list in the first.
const STACKED: &str = "routes nav\n  tab home \"/\"\n    item \"/item/:id\"\n  notfound\ncomponent App\n  state n = 0\n  action more\n    n = n + 1\n  action open\n    nav = push(nav, \"/item/1\")\n  view\n    main navigationKey=`${top(nav).id}`\n      button press=more testId=\"more\"\n        text `${n}`\n      button press=open testId=\"open\"\n        text \"open\"\n      for t in nav.tabs key=t.name\n        for e in t.stack key=e.id\n          column navigationKey=`${e.id}`\n            if e.name == \"home\"\n              list height=40 overflow-y=\"auto\" testId=\"rows\"\n                text \"row\"\n";

/// A scroll is judged by the live route, as the current engine judges it by its kernel's:
/// while a presented revision is unacknowledged a pushed page covers the list under it,
/// which the presented scene still shows live, and a scroll there is dropped; a page
/// popped the same way uncovers the list, and a scroll there is taken. Seed: judged by
/// the presented scene, each answer is the other.
#[test]
fn a_scroll_is_judged_by_the_route_and_not_by_the_presented_scene() {
    let plan = contract::compile(STACKED).unwrap();
    let run = |seed: Seed| {
        let (mut h, _) = host(&plan);
        h.engine.tests.seed = seed;
        let mut verdicts = vec![h.apply(&Op::Scroll("rows"))];
        // A revision taken and not acknowledged: what follows waits behind it.
        h.apply(&Op::Press("more"));
        assert!(h.apply(&Op::Take).starts_with("taken"));
        h.apply(&Op::Press("open"));
        verdicts.push(h.apply(&Op::Scroll("rows")));
        // The pushed page presented, and the same held beside its pop.
        h.apply(&Op::Present);
        assert!(h.apply(&Op::Present).starts_with("taken"));
        verdicts.push(h.apply(&Op::Scroll("rows")));
        h.apply(&Op::Press("more"));
        assert!(h.apply(&Op::Take).starts_with("taken"));
        h.apply(&Op::Back);
        verdicts.push(h.apply(&Op::Scroll("rows")));
        verdicts
    };
    let (taken, dropped) = ("(Queued, Accepted)", "(Queued, Dropped)");
    assert_eq!(run(Seed::None), [taken, dropped, dropped, taken]);
    assert_eq!(run(Seed::PresentedScroll), [taken, taken, dropped, dropped]);
}

/// A tab for each of two lists, whose panels share an outlet: the visits of both are
/// retained, and the home tab's stack takes a pushed page.
const TABBED: &str = "routes nav\n  tab home \"/\"\n    item \"/item/:id\"\n  tab away \"/away\"\n  notfound\ncomponent App\n  state n = 0\n  action more\n    n = n + 1\n  action open\n    nav = push(nav, \"/item/1\")\n  action pick(name: string)\n    nav = select(nav, name)\n  view\n    main navigationKey=`${top(nav).id}`\n      button press=more testId=\"more\"\n        text `${n}`\n      button press=open testId=\"open\"\n        text \"open\"\n      button press=pick(\"home\") testId=\"home\"\n        text \"home\"\n      button press=pick(\"away\") testId=\"away\"\n        text \"away\"\n      for t in nav.tabs key=t.name\n        for e in t.stack key=e.id\n          column navigationKey=`${e.id}`\n            if e.name == \"home\"\n              list height=40 overflow-y=\"auto\" testId=\"first\"\n                text \"row\"\n            if e.name == \"away\"\n              list height=40 overflow-y=\"auto\" testId=\"second\"\n                text \"row\"\n";

/// A scroll is judged by the selected tab's stack and its top. With a list in each of two
/// retained panels of one outlet, the selected panel's list alone takes a scroll, whichever
/// of them was visited last: after each tab switch, and after a push and Back, in the
/// presented scene and while a revision is held. Seed: judged by the visits of both tabs
/// in one order, the last visited panel's list takes every scroll and the first none.
#[test]
fn a_scroll_is_judged_by_the_selected_tabs_stack() {
    let plan = contract::compile(TABBED).unwrap();
    let (taken, dropped) = ("(Queued, Accepted)", "(Queued, Dropped)");
    let run = |seed: Seed, held: bool| {
        let (mut h, _) = host(&plan);
        h.engine.tests.seed = seed;
        let mut verdicts = Vec::new();
        // Both panels are seeded: the second tab is visited and the first selected again.
        h.apply(&Op::Press("away"));
        h.apply(&Op::Present);
        let mut turn = |op: Op| {
            if held {
                // A revision taken and not acknowledged: the turn waits behind it.
                h.apply(&Op::Press("more"));
                assert!(h.apply(&Op::Take).starts_with("taken"));
            }
            h.apply(&op);
            if !held {
                while h.apply(&Op::Present).starts_with("taken") {}
            }
            let both = ["first", "second"].map(|list| h.apply(&Op::Scroll(list)));
            while h.apply(&Op::Present).starts_with("taken") {}
            verdicts.push(both);
        };
        turn(Op::Press("home"));
        turn(Op::Press("away"));
        turn(Op::Press("home"));
        turn(Op::Press("open"));
        turn(Op::Back);
        verdicts
    };
    let first = [taken, dropped].map(String::from);
    let second = [dropped, taken].map(String::from);
    let neither = [dropped, dropped].map(String::from);
    let sound = [&first, &second, &first, &neither, &first].map(Clone::clone);
    for held in [false, true] {
        assert_eq!(run(Seed::None, held), sound, "held {held}");
        // The native catalogue presents the selected stack, and has no other rule to seed.
        if !cfg!(exact_native) {
            assert_ne!(run(Seed::FlatTabs, held), sound, "seed, held {held}");
        }
    }
    if cfg!(exact_native) {
        return;
    }
    let flat = [&second, &second, &second, &second, &second].map(Clone::clone);
    assert_eq!(
        run(Seed::FlatTabs, false),
        flat,
        "the visits of both tabs in one order"
    );
}

/// A page of two panels under one back action, the second with a list, each keyed by the
/// first visit's number while its state is set and by none while it is not.
const KEYED: &str = "routes nav\n  home \"/\"\n    item \"/item/:id\"\n  notfound\ncomponent App\n  state a = false\n  state b = false\n  action open\n    nav = push(nav, \"/item/1\")\n  action first\n    a = !a\n  action second\n    b = !b\n  view\n    main navigationBack=\"back\"\n      button press=open testId=\"open\"\n        text \"open\"\n      button press=first testId=\"first\"\n        text \"first\"\n      button press=second testId=\"second\"\n        text \"second\"\n      column navigationKey=(b ? \"0\" : \"9\")\n        text \"row\"\n      column navigationKey=(a ? \"0\" : \"9\")\n        list height=40 overflow-y=\"auto\" testId=\"rows\"\n          text \"row\"\n";

/// The list's panel takes the first visit's key under two published pages: in the first it
/// is that visit's entry, which a second visit covers, and in the second another panel is,
/// which stands before it. Each scroll is judged by its own page.
#[cfg(not(exact_native))]
#[test]
fn a_panel_is_an_entry_while_it_is_the_first_with_its_key() {
    let plan = contract::compile(KEYED).unwrap();
    let (mut h, _) = host(&plan);
    h.apply(&Op::Press("open"));
    let settle = |h: &mut Host| while h.apply(&Op::Present).starts_with("taken") {};
    settle(&mut h);
    h.apply(&Op::Press("first"));
    assert_eq!(h.apply(&Op::Scroll("rows")), "(Queued, Dropped)");
    settle(&mut h);
    // The list's panel gives the key up, the other takes it, and it takes it again.
    for step in ["first", "second"] {
        h.apply(&Op::Press(step));
        settle(&mut h);
    }
    h.apply(&Op::Press("first"));
    assert_eq!(h.apply(&Op::Scroll("rows")), "(Queued, Accepted)");
}

/// A routed plan whose edits reach every row coverage is read from: a panel mounted and
/// unmounted, one keyed by a state, a list of panels reordered, and edits of nothing else.
const CHANGING: &str = "routes nav:\n  tab home \"/\":\n    item \"/item/:id\"\n  tab away \"/away\"\n  notfound\ncomponent App:\n  state n = 0\n  state shown = true\n  state flipped = false\n  action more:\n    n = n + 1\n  action hide:\n    shown = !shown\n  action flip:\n    flipped = !flipped\n  action open:\n    nav = push(nav, \"/item/1\")\n  action pick(name: string):\n    nav = select(nav, name)\n  view:\n    main navigationKey=`${top(nav).id}`:\n      button press=more testId=\"more\":\n        text `${n}`\n      button press=hide testId=\"hide\":\n        text \"hide\"\n      button press=flip testId=\"flip\":\n        text \"flip\"\n      button press=open testId=\"open\":\n        text \"open\"\n      button press=pick(\"home\") testId=\"home\":\n        text \"home\"\n      button press=pick(\"away\") testId=\"away\":\n        text \"away\"\n      for t in (flipped ? nav.tabs.slice(1) : nav.tabs) key=t.name:\n        for e in t.stack key=e.id:\n          if shown || e.name != \"item\":\n            column navigationKey=`${flipped && n % 2 == 0 ? top(nav).id : e.id}`:\n              if e.name == \"home\":\n                list height=40 overflow-y=\"auto\" testId=\"first\":\n                  text `${n}`\n              if e.name == \"away\":\n                list height=40 overflow-y=\"auto\" testId=\"second\":\n                  text \"row\"\n";

/// Whether a covered entry holds a node, by the whole rule over the live scene: of the
/// entries of every visit in order, each not on the selected stack is covered, and each that
/// is not its outlet's top among those that are. In a native catalogue the rule is the
/// scene's.
fn whole_rule(h: &Host, node: u32) -> bool {
    let engine = &h.engine;
    let session = engine.session.as_ref().unwrap();
    let mut numbers = engine.view.numbers.clone();
    let core = session.style_reader();
    let projection = (engine.view.sites).project::<true>(&core, &engine.view.entries, &mut numbers);
    let tables = projection.unwrap().tables;
    #[cfg(exact_native)]
    {
        let mut producer = Producer::new(7, 1).unwrap();
        producer.walked(tables).unwrap();
        producer.snapshot().inert(node)
    }
    #[cfg(not(exact_native))]
    {
        let entries = tables.sides.entries.values();
        let mut entries: Vec<_> = entries.map(|(entry, _)| *entry).collect();
        entries.sort_by_key(|entry| entry.order);
        let (routes, value) = session.route().unwrap();
        let router = routes.router(value).unwrap();
        let tab = (routes.table.routes.iter()).any(|r| r.tab && r.name == router.tab);
        let of = |t: &exact_route::Tab| vec![!tab || t.name == router.tab; t.stack.len()];
        let on: Vec<_> = router.tabs.iter().flat_map(of).collect();
        let (mut top, mut outlet) = (std::collections::BTreeMap::new(), 0);
        for entry in entries.iter().filter(|e| on[e.order as usize]) {
            if entry.node != 0 {
                outlet = entry.outlet;
            }
            top.insert(outlet, entry.order);
        }
        let covered = |at: u32| {
            let held = entries.iter().find(|e| e.node == at);
            held.is_some_and(|e| !on[e.order as usize] || top.get(&e.outlet) != Some(&e.order))
        };
        let reader = session.reader();
        let id = numbers.resolve(&reader, node).unwrap();
        let mut number = |id| numbers.number(&reader, id).unwrap();
        reader.ancestor(id, |at| covered(number(at))).is_some()
    }
}

/// A scroll's answer is the whole rule's. Through generated edits, navigations, tab
/// switches and held, refused and presented revisions, each scroll is dropped exactly where
/// the live ancestors of its list reach a covered entry of a projection made apart from it.
/// Seed: judged by the presented scene, or by the visits of every tab in one order, some
/// answer is another.
#[test]
fn a_scrolls_answer_is_the_whole_rule_over_the_live_scene() {
    let (checked, dropped, waiting, found) = answers(Seed::None);
    println!("{checked} answers checked, {dropped} dropped, {waiting} with a change waiting");
    assert!(found.is_empty(), "{found:?}");
    assert!(checked > 2_000 && dropped > 500 && waiting > 500);
    for seed in [Seed::PresentedScroll, Seed::FlatTabs] {
        let (.., found) = answers(seed);
        println!("{} answers of the seed differ", found.len());
        // The native scene has no rule of the tabs in one order.
        let native = cfg!(exact_native) && seed == Seed::FlatTabs;
        assert_eq!(found.is_empty(), native);
    }
}

fn answers(defect: Seed) -> (usize, usize, usize, Vec<String>) {
    let plan = contract::compile(CHANGING).unwrap_or_else(|e| panic!("{e:?}"));
    let (mut checked, mut dropped, mut waiting) = (0, 0, 0);
    let mut differing = Vec::new();
    for seed in 1..=200u64 {
        let (mut h, _) = host(&plan);
        h.engine.tests.seed = defect;
        let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let mut steps = Vec::new();
        for _ in 0..60 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let op = match state % 17 {
                0 | 1 => Op::Press("more"),
                2 => Op::Press("hide"),
                3 => Op::Press("flip"),
                4 | 5 => Op::Press("open"),
                6 => Op::Press("home"),
                7 => Op::Press("away"),
                8 => Op::Back,
                9 | 10 => Op::Take,
                11 => Op::Present,
                12 if h.last.is_some() => Op::Refuse,
                13 | 14 => Op::Scroll("first"),
                _ => Op::Scroll("second"),
            };
            let mut node = 0;
            if let Op::Scroll(id) | Op::Press(id) = op {
                let found = h.engine.sync(Question::Find { test_id: id.into() });
                let Ok(Answered::Node(Some(found))) = found else {
                    continue;
                };
                node = found;
            }
            steps.push(format!("{op:?}"));
            let Op::Scroll(_) = op else {
                h.apply(&op);
                continue;
            };
            let whole = whole_rule(&h, node);
            waiting += usize::from(h.engine.view.status.dirty());
            let said = h.apply(&op).contains("Dropped");
            checked += 1;
            dropped += usize::from(said);
            if said != whole {
                differing.push(format!("{seed}: dropped {said}, covered {whole} {steps:?}"));
            }
        }
    }
    (checked, dropped, waiting, differing)
}

/// A panel for each visit of one stack, the first with a list that a state mounts.
const MOUNTED: &str = "routes nav:\n  tab home \"/\":\n    item \"/item/:id\"\n  notfound\ncomponent App:\n  state n = 0\n  state shown = false\n  action more:\n    n = n + 1\n  action show:\n    shown = true\n  action open:\n    nav = push(nav, \"/item/1\")\n  view:\n    main navigationKey=`${top(nav).id}`:\n      button press=more testId=\"more\":\n        text `${n}`\n      button press=show testId=\"show\":\n        text \"show\"\n      button press=open testId=\"open\":\n        text \"open\"\n      for t in nav.tabs key=t.name:\n        for e in t.stack key=e.id:\n          column navigationKey=`${e.id}`:\n            if shown && e.name == \"home\":\n              list height=40 overflow-y=\"auto\" testId=\"rows\":\n                text \"row\"\n";

/// A scroll's target is read in the live scene. A list mounted while a revision is held is
/// in no published scene: under a covered entry it takes no scroll, and under the top one it
/// takes it. Seed: judged by the presented scene, which has no parent for it, the covered
/// entry's list takes it.
#[test]
fn a_list_mounted_under_a_covered_entry_while_a_revision_is_held_takes_no_scroll() {
    let plan = contract::compile(MOUNTED).unwrap();
    let run = |seed: Seed, covered: bool| {
        let (mut h, _) = host(&plan);
        h.engine.tests.seed = seed;
        if covered {
            h.apply(&Op::Press("open"));
            while h.apply(&Op::Present).starts_with("taken") {}
        }
        h.apply(&Op::Press("more"));
        assert!(h.apply(&Op::Take).starts_with("taken"));
        h.apply(&Op::Press("show"));
        h.apply(&Op::Scroll("rows"))
    };
    let (taken, dropped) = ("(Queued, Accepted)", "(Queued, Dropped)");
    assert_eq!(run(Seed::None, true), dropped);
    assert_eq!(run(Seed::None, false), taken);
    assert_eq!(run(Seed::PresentedScroll, true), taken);
}

/// A route whose bar a state chooses, with a scroller in the header its bar is made from.
#[cfg(exact_native)]
const BARRED: &str = "routes nav\n  home \"/\"\n    item \"/item/:id\"\n  notfound\ncomponent App\n  state n = 0\n  state barred = true\n  action more\n    n = n + 1\n  action bar\n    barred = !barred\n  action open\n    nav = push(nav, \"/item/1\")\n  view\n    main navigationBack=\"back\" position=\"relative\"\n      column navigationKey=`${top(nav).id}` navigationBar=(barred ? \"auto\" : \"none\") position=\"relative\"\n        header position=\"relative\"\n          list height=40 overflow-y=\"auto\" testId=\"rows\"\n            text \"row\"\n          text \"title\" role=\"heading\" aria-level=1\n        button press=more testId=\"more\"\n          text `${n}`\n        button press=bar testId=\"bar\"\n          text \"bar\"\n        button press=open testId=\"open\"\n          text \"open\"\n";

/// A bar mode changed while a revision is held decides the scroll of its header's list: no
/// bar leaves the header in the page, and the list takes it, and a bar covers the header
/// again. Seed: judged by the presented scene, each answer is the other.
#[cfg(exact_native)]
#[test]
fn a_bar_mode_changed_while_a_revision_is_held_covers_and_uncovers_its_header() {
    let plan = contract::compile(BARRED).unwrap();
    let (taken, dropped) = ("(Queued, Accepted)", "(Queued, Dropped)");
    let run = |seed: Seed, pushed: bool| {
        let (mut h, _) = host(&plan);
        h.engine.tests.seed = seed;
        let mut verdicts = vec![h.apply(&Op::Scroll("rows"))];
        h.apply(&Op::Press("more"));
        assert!(h.apply(&Op::Take).starts_with("taken"));
        if pushed {
            // A route change waits too, and a scroll is judged against it first.
            h.apply(&Op::Press("open"));
            verdicts.push(h.apply(&Op::Scroll("rows")));
        }
        for _ in 0..2 {
            h.apply(&Op::Press("bar"));
            verdicts.push(h.apply(&Op::Scroll("rows")));
        }
        verdicts
    };
    assert_eq!(run(Seed::None, false), [dropped, taken, dropped]);
    assert_eq!(run(Seed::None, true), [dropped, dropped, taken, dropped]);
    assert_eq!(
        run(Seed::PresentedScroll, false),
        [dropped, dropped, dropped]
    );
}

/// A keyed screen with no router, whose bar a state chooses: a list in the header its bar is
/// made from, and one in the page.
#[cfg(exact_native)]
const UNROUTED: &str = "component App\n  state n = 0\n  state barred = BARRED\n  action more\n    n = n + 1\n  action bar\n    barred = !barred\n  view\n    main navigationBack=\"back\" position=\"relative\"\n      column navigationKey=\"1\" navigationBar=(barred ? \"auto\" : \"none\") position=\"relative\"\n        header position=\"relative\"\n          list height=40 overflow-y=\"auto\" testId=\"header\"\n            view height=400\n          text \"title\" role=\"heading\" aria-level=1\n        list height=40 overflow-y=\"auto\" testId=\"page\"\n          view height=400\n        button press=more testId=\"more\"\n          text `${n}`\n        button press=bar testId=\"bar\"\n          text \"bar\"\n";

/// A plan with a native bar and no router decides a scroll as a routed one does: a bar mode
/// changed behind a held revision takes its header out of the page or puts it there, and the
/// header's list moves only in the page. The page's own list moves under every mode. Seed:
/// judged by the presented scene, the header's list moves by the mode that scene shows.
#[cfg(exact_native)]
#[test]
fn a_bar_with_no_router_decides_which_scroller_moves() {
    let run = |barred: bool, seed: Seed| {
        let source = UNROUTED.replace("BARRED", if barred { "true" } else { "false" });
        let plan = contract::compile(&source).unwrap();
        assert!(plan.router.is_none());
        let (mut h, _) = host(&plan);
        h.engine.tests.seed = seed;
        let mut positions = Vec::new();
        let mut scroll = |h: &mut Host| {
            positions.push(["header", "page"].map(|name| {
                let test_id = name.into();
                let Ok(Answered::Node(Some(node))) = h.engine.sync(Question::Find { test_id })
                else {
                    panic!("{name}")
                };
                let motion = ScrollMotion::By(10.);
                let event = Event::Scroll {
                    node,
                    motion,
                    position: None,
                };
                assert_eq!(h.engine.post(event), Verdict::Queued);
                h.engine.run();
                let core = h.engine.session.as_ref().unwrap().reader();
                let id = h.engine.view.numbers.resolve(&core, node).unwrap();
                h.engine.view.numbers.scroll_offset(id)
            }));
        };
        scroll(&mut h);
        h.apply(&Op::Press("more"));
        assert!(h.apply(&Op::Take).starts_with("taken"));
        scroll(&mut h);
        for _ in 0..2 {
            h.apply(&Op::Press("bar"));
            scroll(&mut h);
        }
        positions
    };
    // From a bar to none and back, and from none to a bar and back.
    let covered = [[0., 10.], [0., 20.], [10., 30.], [10., 40.]];
    let shown = [[10., 10.], [20., 20.], [20., 30.], [30., 40.]];
    assert_eq!(run(true, Seed::None), covered);
    assert_eq!(run(false, Seed::None), shown);
    let page = |at: usize| 10. * (at + 1) as f64;
    for (at, read) in run(true, Seed::PresentedScroll).into_iter().enumerate() {
        assert_eq!(read, [0., page(at)], "the bar presented");
    }
    for (at, read) in run(false, Seed::PresentedScroll).into_iter().enumerate() {
        assert_eq!(read, [page(at), page(at)], "no bar presented");
    }
}

/// The product of a plan whose links select `SELECT`, or why it is refused.
fn product<const SELECT: u32>(plan: &Plan) -> Result<(), String> {
    let host = crate::failure_tests::test_host(Viewport {
        width: 320.,
        height: 640.,
        font: 16.,
    });
    let links = exact_core_link::dynamic(host.column);
    CoreEngine::<true, true, true, SELECT>::product(plan, 7, host, links).map(|_| ())
}

/// A product whose links leave out the tabs its plan declares is refused before it is built,
/// with what to do about it. One whose plan has none is made.
#[test]
fn links_without_the_tabs_of_their_plan_are_refused() {
    const NO_TABS: u32 = u32::MAX & !exact_core_plan::TABS;
    let tabbed = contract::compile(&TYPED.replacen("  home", "  tab home", 1)).unwrap();
    let refusal = "routes.tab: regenerate the product links with its tabs";
    assert_eq!(product::<NO_TABS>(&tabbed), Err(refusal.into()));
    let plain = contract::compile(TYPED).unwrap();
    assert_eq!(product::<NO_TABS>(&plain), Ok(()));
    assert_eq!(product::<{ u32::MAX }>(&tabbed), Ok(()));
}

/// A development build refuses a native product whose links leave out the bar its plan sets,
/// and makes one whose plan has none.
#[cfg(all(exact_native, debug_assertions))]
#[test]
#[should_panic(expected = "regenerate the product links with its bar")]
fn links_without_the_bar_of_their_plan_are_refused() {
    const NO_BAR: u32 = u32::MAX & !exact_core_plan::NATIVE_BAR;
    assert_eq!(
        product::<NO_BAR>(&contract::compile(TYPED).unwrap()),
        Ok(())
    );
    let barred = contract::compile(&UNROUTED.replace("BARRED", "true")).unwrap();
    let _ = product::<NO_BAR>(&barred);
}

#[cfg(exact_native)]
#[test]
fn pushed_route_header_projects_chrome_items_and_accepts_press_under_covered_header() {
    // Note: <main> deliberately omits `navigationKey` and declares only `navigationBack="back"`
    // to verify ancestor outlet back resolution (without needing a global route scan).
    let source = r##"
routes nav:
  home "/"
  detail "/detail"

component App:
  state actions = 0
  state restored = 0
  action openDetail:
    nav = push(nav, path("detail"))
  action goBack:
    nav = back(nav)
  action runAction:
    actions = actions + 1
  action runRestore:
    restored = restored + 1
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              h1 "Home"
              button press=runAction aria-label="Settings":
                image "symbol:sf/gear" width=20 height=20
            button press=openDetail testId="open-detail":
              text "Open Detail"
        if e.name == "detail":
          column navigationKey=`${e.id}` navigationBar="auto":
            header:
              button id="back" press=goBack aria-label="Back":
                text "Back"
              h2 "Detail"
              button press=runRestore testId="restore":
                text "Restore"
                text "All"
              button press=runAction aria-label="Settings" testId="settings":
                image "symbol:sf/gearshape" width=20 height=20
            text `Actions:${actions} Restored:${restored}`
"##;
    let plan = contract::compile(source).unwrap();
    let (mut h, _) = host(&plan);
    // Home route emits its trailing Settings ChromeItem (length-prefixed encoding).
    let home_items: Vec<_> = h
        .scene
        .all_reading_order()
        .into_iter()
        .filter_map(|id| {
            h.scene
                .row::<exact_scene::ChromeItem>(id)
                .map(|(row, spec)| (*row, spec.clone()))
        })
        .collect();
    assert_eq!(home_items.len(), 1, "home header trailing button emitted");
    assert_eq!(home_items[0].0.flags & 1, 1, "trailing flag set");
    assert_eq!(home_items[0].1, "0:4:gear8:Settings");

    // Push Detail route: back button (id="back") is omitted because platform Back stands for it
    // (resolved via ancestor `<main navigationBack="back">`); both trailing buttons ("Restore All"
    // joined across children, and Settings symbol) are emitted in order and remain pressable
    // despite Covered(header, 1).
    h.apply(&Op::Press("open-detail"));
    assert!(h.apply(&Op::Take).starts_with("taken"));
    assert!(h.apply(&Op::Present).contains("Accepted"));

    let detail_chrome = h
        .scene
        .all_reading_order()
        .into_iter()
        .filter_map(|id| {
            h.scene
                .row::<exact_scene::Chrome>(id)
                .map(|(row, title)| (*row, title.clone()))
        })
        .find(|(_, title)| title == "Detail")
        .expect("Detail Chrome row");
    assert_eq!(detail_chrome.0.bar, 0, "Header bar projected");
    assert_eq!(
        h.scene
            .row::<exact_scene::Covered>(detail_chrome.0.header)
            .map(|(c, _)| c.whole),
        Some(1),
        "Detail header is covered by native UINavigationBar"
    );

    let mut detail_items: Vec<_> = h
        .scene
        .all_reading_order()
        .into_iter()
        .filter_map(|id| {
            h.scene
                .row::<exact_scene::ChromeItem>(id)
                .filter(|(r, _)| r.route == detail_chrome.0.node)
                .map(|(r, spec)| (*r, spec.clone()))
        })
        .collect();
    detail_items.sort_by_key(|(r, _)| r.ordinal);
    assert_eq!(
        detail_items.len(),
        2,
        "pushed route emits only trailing buttons (platform Back replaces id=back): {detail_items:?}"
    );
    assert_eq!(detail_items[0].0.flags & 1, 1);
    assert_eq!(detail_items[0].1, "11:Restore All0:0:");
    assert_eq!(detail_items[1].0.flags & 1, 1);
    assert_eq!(detail_items[1].1, "0:9:gearshape8:Settings");

    // Both ChromeItem buttons must pass Snapshot::accepts_target despite Covered(header, 1).
    for (row, _) in &detail_items {
        let gen = h.scene.item(row.node).unwrap().node.generation;
        assert!(
            h.scene.accepts_target(&exact_scene::Target::new(
                h.scene.header.revision,
                row.node,
                gen
            )),
            "ChromeItem {} under Covered header must accept native press",
            row.node
        );
    }

    // Dispatching Press on the projected Restore ChromeItem updates state cleanly.
    let restore_id = detail_items[0].0.node;
    assert_eq!(
        h.engine.post(Event::Press { node: restore_id }),
        Verdict::Queued
    );
    h.engine.run();
    assert!(h.apply(&Op::Take).starts_with("taken"));
    assert!(
        h.scene
            .all_reading_order()
            .into_iter()
            .filter_map(|id| h.scene.row::<exact_scene::Text>(id))
            .any(|(_, t)| t == "Actions:0 Restored:1"),
        "pressing projected Restore ChromeItem must run its action"
    );
}

#[cfg(exact_native)]
#[test]
fn header_search_uses_its_own_field_through_native_coverage() {
    use exact_scene::{Chrome, ChromeItem, Kind, Observed, Phase, Target};
    let source = r#"
routes nav:
  home "/"
component App:
  state query = ""
  action send:
    query = "Sent"
  action keep:
    preventDefault()
  action search(v: string):
    query = v
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}`:
          header:
            h2 "Library"
            input type="search" value=query input=search submit=send placeholder="Find" aria-label="Find" testId="find"
          text `Results: ${query}`
"#;
    for (attr, active) in [
        ("", true),
        ("cancel=keep", true),
        ("disabled=true", false),
        ("inert=true", false),
    ] {
        let plan = contract::compile(&source.replace("input type", &format!("input {attr} type")))
            .unwrap();
        let mut h = Host::new(&plan);
        h.engine.install_field_submit();
        h.engine.open("/").unwrap();
        h.apply(&Op::Present);
        let id = h.node("find");
        let head = h.scene.header;
        let field = h.scene.item(id).unwrap().node;
        assert_eq!(field.kind, Kind::Field as u32);
        let item = h
            .scene
            .row::<ChromeItem>(id)
            .expect("header owns search field")
            .0;
        let chrome = h.scene.row::<Chrome>(item.route).unwrap().0;
        assert_eq!(chrome.header, item.header);
        assert!(h.scene.inert(id), "the covered original stays hidden");
        let target = Target::new(head.revision, id, field.generation);
        assert_eq!(h.scene.accepts_target(&target), active, "{attr}");
        for kind in [
            exact_scene::NativeEvent::Focus,
            exact_scene::NativeEvent::Blur,
            exact_scene::NativeEvent::RequestClose,
            #[cfg(exact_host_appkit)]
            exact_scene::NativeEvent::SelectionChange,
            #[cfg(exact_host_appkit)]
            exact_scene::NativeEvent::RangeReplacement,
        ] {
            let shown = Event::Shown {
                revision: head.revision,
                generation: field.generation,
                input: Box::new(Event::Native {
                    target,
                    kind,
                    request: 0,
                    value: String::new(),
                }),
            };
            assert_eq!(
                h.engine.admit_shown_input(shown, true).is_ok(),
                active,
                "{kind:?} {attr}"
            );
        }
        if !active {
            continue;
        }
        let mut record = Observation::new(
            head.session,
            head.revision,
            head.generation,
            id,
            field.generation,
            1,
            Observed::Value as u32,
            Phase::Completed as u32,
        );
        record.value_count = 3;
        assert_eq!(
            h.engine.post(Event::Observed {
                record,
                value: b"Bay".to_vec()
            }),
            Verdict::Queued
        );
        h.engine.run();
        h.apply(&Op::Take);
        h.apply(&Op::Present);
        assert!(h
            .scene
            .all_reading_order()
            .into_iter()
            .filter_map(|n| h.scene.row::<exact_scene::Text>(n))
            .any(|(_, text)| text == "Results: Bay"));
        assert_eq!(h.scene.item(id).unwrap().node.generation, field.generation);
        assert_eq!(h.scene.row::<ChromeItem>(id).unwrap().0, item);
        let revision = h.scene.header.revision;
        let close = Event::Shown {
            revision,
            generation: field.generation,
            input: Box::new(Event::Native {
                target: Target::new(revision, id, field.generation),
                kind: exact_scene::NativeEvent::RequestClose,
                request: 37,
                value: String::new(),
            }),
        };
        assert_eq!(h.engine.enqueue(close, false, true), Verdict::Queued);
        assert_eq!(h.engine.run(), Verdict::Accepted);
        let answer = h.engine.native_decision();
        assert_eq!(
            (answer.request, answer.node, answer.generation),
            (37, id, field.generation)
        );
        assert_eq!(answer.allowed != 0, attr != "cancel=keep");

        let submit = Event::Shown {
            revision,
            generation: field.generation,
            input: Box::new(Event::Submit {
                target: Target::new(revision, id, field.generation),
            }),
        };
        assert_eq!(h.engine.enqueue(submit, false, true), Verdict::Queued);
        assert_eq!(h.engine.run(), Verdict::Accepted);
        h.apply(&Op::Take);
        h.apply(&Op::Present);
        assert!(h
            .scene
            .all_reading_order()
            .into_iter()
            .filter_map(|n| h.scene.row::<exact_scene::Text>(n))
            .any(|(_, text)| text == "Results: Sent"));
    }
}

#[cfg(exact_native)]
#[test]
fn detail_search_resolves_only_its_own_result_and_accepts_its_container() {
    use exact_engine_api::{ContentOwnerId, OwnerSample, SafeAreaInsets};
    use exact_scene::ChromeItem;
    let source = r#"
routes nav:
  home "/" split:
    item "/item"
component App:
  view:
    main navigationBack="back" width="100%" height="100%":
      column id="found-outside" testId="unrelated"
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0 display="flex":
          header:
            h2 "Library"
            input type="search" aria-controls=`found-${e.id}` searchResultsPlacement="detail" aria-label="Find" testId="find"
          column id=`found-${e.id}` flex=1 testId="results":
            text "Matches"
"#;
    // A result controller can allocate less than the row's declared height.
    let row = source
        .replace("  view:", "  state automatic = true\n  view:")
        .replace(
            "column id=`found-${e.id}` flex=1",
            r#"scroll id=`found-${e.id}` display="flex" flex-direction="row" width=100 height=40 flex-shrink=0 overflow-x=(automatic ? "auto" : "scroll") overflow-y="hidden""#,
        )
        .replace(r#"text "Matches""#, "view width=240 height=20 flex-shrink=0");
    let plan = contract::compile(&row).unwrap();
    let inputs = crate::failure_tests::test_host(Viewport {
        width: 320.,
        height: 640.,
        font: 16.,
    });
    let error = CoreEngine::new(&plan, 7, inputs).err();
    assert!(
        error
            .as_deref()
            .is_some_and(|e| e.contains("style-binding.computed")),
        "{error:?}"
    );
    for (selector, paired) in [("`found-${e.id}`", true), ("\"found-outside\"", false)] {
        let plan = contract::compile(&source.replace(
            "aria-controls=`found-${e.id}`",
            &format!("aria-controls={selector}"),
        ))
        .unwrap();
        let (mut h, _) = host(&plan);
        let [field, result, other] = ["find", "results", "unrelated"].map(|name| {
            let Ok(Answered::Node(Some(id))) = h.engine.sync(Question::Find {
                test_id: name.into(),
            }) else {
                panic!("missing {name}")
            };
            id
        });
        let item = h.scene.row::<ChromeItem>(field).unwrap().0;
        assert_ne!(item.flags & 4, 0);
        assert_eq!(item.results, if paired { result } else { 0 });
        let [owner, sibling] = [result, other].map(|node| ContentOwnerId {
            node,
            generation: h.scene.item(node).unwrap().node.generation,
        });
        let sample = OwnerSample {
            width: 512.,
            height: 600.,
            safe_area: SafeAreaInsets {
                top: 32.,
                ..Default::default()
            },
            cover: 0,
        };
        assert_eq!(
            h.engine.update_owner(sibling, Some(sample)),
            Verdict::AppRefused
        );
        let changed = h
            .engine
            .update_owner_with_keyboard(owner, Some(sample), 100.);
        if !paired {
            assert_eq!(changed, Verdict::AppRefused);
            continue;
        }
        assert_eq!(changed, Verdict::Accepted);
        h.apply(&Op::Take);
        h.apply(&Op::Present);
        let root = h.scene.item(result).unwrap().node;
        assert_eq!(
            (root.x, root.y, root.width, root.height),
            (0., 32., 512., 468.)
        );
        assert_eq!(
            h.engine
                .update_owner_with_keyboard(owner, Some(sample), 100.),
            Verdict::Idle
        );
        assert_eq!(h.engine.update_owner(owner, None), Verdict::Accepted);
    }
}

#[cfg(exact_native)]
#[test]
fn detail_search_tracks_authored_visibility_without_a_route_change() {
    use exact_engine_api::{ContentOwnerId, OwnerSample};
    use exact_scene::{ChromeItem, Observed, Phase};
    let plan = contract::compile(r#"
routes nav:
  home "/" split:
    item "/item"
component App:
  state query = ""
  action search(v: string):
    query = v
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        column navigationKey=`${e.id}` position="absolute" inset=0 display="flex":
          header:
            h2 "Library"
            input type="search" value=query input=search aria-controls=`found-${e.id}` searchResultsPlacement="detail" aria-label="Find" testId="find"
          column id=`found-${e.id}` display=(query == "" ? "none" : "flex") flex=1 testId="results":
            text `Matches: ${query}`
"#).unwrap();
    let (mut h, _) = host(&plan);
    let Ok(Answered::Node(Some(id))) = h.engine.sync(Question::Find {
        test_id: "find".into(),
    }) else {
        panic!("missing search")
    };
    let generation = h.scene.item(id).unwrap().node.generation;
    assert_eq!(h.scene.row::<ChromeItem>(id).unwrap().0.results, 0);
    let mut previous = None;
    let sample = OwnerSample {
        width: 512.,
        height: 600.,
        safe_area: Default::default(),
        cover: 0,
    };
    for (index, text) in ["e", "", "a"].into_iter().enumerate() {
        let head = h.scene.header;
        let mut record = Observation::new(
            head.session,
            head.revision,
            head.generation,
            id,
            generation,
            index as u32 + 1,
            Observed::Value as u32,
            Phase::Completed as u32,
        );
        record.value_count = text.len() as u32;
        assert_eq!(
            h.engine.post(Event::Observed {
                record,
                value: text.as_bytes().to_vec()
            }),
            Verdict::Queued
        );
        h.engine.run();
        h.apply(&Op::Take);
        h.apply(&Op::Present);
        let item = h.scene.row::<ChromeItem>(id).unwrap().0;
        assert_eq!(item.results != 0, !text.is_empty(), "query {text:?}");
        assert_eq!(h.scene.item(id).unwrap().node.generation, generation);
        if item.results != 0 {
            let owner = ContentOwnerId {
                node: item.results,
                generation: h.scene.item(item.results).unwrap().node.generation,
            };
            assert_eq!(
                h.engine.update_owner(owner, Some(sample)),
                Verdict::Accepted
            );
            previous = Some(owner);
        } else {
            let owner = previous.take().unwrap();
            assert_eq!(
                h.engine.update_owner(owner, Some(sample)),
                Verdict::AppRefused
            );
            assert_ne!(h.engine.update_owner(owner, None), Verdict::AppRefused);
        }
        h.apply(&Op::Take);
        h.apply(&Op::Present);
    }
}

#[test]
fn pressing_an_internal_link_uses_the_nearest_navigate_handler_or_the_router() {
    for (binding, target, expected, windows) in [
        ("", "", "/item/1", 0),
        ("navigate=follow", r#"target="_self""#, "/item/2", 0),
        ("navigate=follow", r#"target="_blank""#, "/", 1),
    ] {
        let plan = contract::compile(&format!(
            r#"routes nav:
  home "/"
  item "/item/:id"
component App:
  action follow(url: string):
    nav = push(nav, "/item/2")
  view:
    main navigationKey=`${{top(nav).id}}` {binding}:
      link "Item" href="/item/1" testId="item" {target}
"#
        ))
        .unwrap();
        let (mut h, _) = host(&plan);
        let node = h.node("item");
        assert_eq!(h.engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(h.engine.run(), Verdict::Accepted);
        assert_eq!(h.engine.url(), expected);
        assert_eq!(h.engine.take_window_intents().len(), windows);
    }
}

/// Layout slots on the way out of a virtual row have no handler declarations.
#[cfg(exact_native)]
#[test]
fn routed_list_link_reaches_the_navigation_root() {
    let plan = contract::compile(
        r#"
routes nav:
  home "/"
  item "/item/:id"
component App:
  state rows = range(80)
  action follow(url: string):
    nav = push(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%":
      list virtualized=true width=320 height=200 estimated-item-height=40 listStyle="none":
        for i in rows key=`r${i}`:
          row height=40:
            link href="/item/0" testId=`open-${i}`:
              text `Row ${i}`
"#,
    )
    .unwrap();
    let (mut h, _) = host(&plan);
    h.engine.prepare_list_viewports().unwrap();
    h.apply(&Op::Present);
    let node = h.node("open-0");
    let target = exact_scene::Target {
        revision: h.scene.header.revision,
        node,
        generation: h.scene.item(node).unwrap().node.generation,
    };
    assert_eq!(
        h.engine.post(Event::Native {
            target,
            kind: exact_scene::NativeEvent::Navigate,
            request: 0,
            value: "/item/0".into(),
        }),
        Verdict::Queued
    );
    assert_eq!(h.engine.run(), Verdict::Accepted);
    assert_eq!(h.engine.url(), "/item/0");
    h.apply(&Op::Present);
    h.apply(&Op::Back);
    assert_eq!(h.engine.url(), "/");
}

#[cfg(exact_native)]
#[test]
fn spring_loading_follows_the_presented_link() {
    let plan = contract::compile(
        r#"
routes nav:
  home "/"
  collection "/collection"
component App:
  state enabled = true
  action change:
    enabled = !enabled
  action follow(url: string):
    nav = push(nav, url)
  view:
    main navigationKey=`${top(nav).id}` navigate=follow width="100%" height="100%":
      button "Change" press=change testId="toggle"
      link href="/collection" springload=enabled testId="dynamic":
        text "Collection"
      link href="/collection" testId="plain":
        text "Plain"
      link href="https://example.org/" springload=true testId="external":
        text "Outside"
"#,
    )
    .unwrap();
    let (mut h, _) = host(&plan);
    for expected in [1, 0, 1] {
        for (label, wanted) in [("dynamic", expected), ("plain", 0), ("external", 0)] {
            let id = h.node(label);
            assert_eq!(
                h.scene.row::<exact_scene::Href>(id).unwrap().0.springload,
                wanted,
                "{label}"
            );
        }
        h.apply(&Op::Press("toggle"));
        h.apply(&Op::Take);
        h.apply(&Op::Present);
    }
}

#[cfg(exact_native)]
#[test]
fn chrome_back_binds_authored_navigation_back_control() {
    let source = r#"routes nav:
  home "/"
  detail "/detail"

component App:
  action show:
    nav = push(nav, path("detail"))
  action goBack:
    nav = back(nav)
  view:
    main navigationBack="back" width="100%" height="100%":
      for e in stack(nav) key=e.id:
        if e.name == "home":
          column navigationKey=`${e.id}` navigationBar="none":
            button press=show testId="open":
              text "Open"
        if e.name == "detail":
          column navigationKey=`${e.id}` navigationBar="auto":
            button id="back" press=goBack testId="authored-back":
              text "Previous"
"#;
    let plan = contract::compile(source).unwrap();
    let (mut h, _) = host(&plan);
    let home_chrome: Vec<_> = h
        .scene
        .all_reading_order()
        .into_iter()
        .filter_map(|id| h.scene.row::<exact_scene::Chrome>(id).map(|(c, _)| *c))
        .collect();
    assert_eq!(home_chrome.len(), 1);
    assert_eq!(home_chrome[0].back, 0, "home has no id=\"back\" control");

    h.apply(&Op::Press("open"));
    assert!(h.apply(&Op::Take).starts_with("taken"));
    assert!(h.apply(&Op::Present).contains("Accepted"));

    let Ok(Answered::Node(Some(back_node))) = h.engine.sync(Question::Find {
        test_id: "authored-back".into(),
    }) else {
        panic!("expected authored-back node");
    };
    let detail_chrome = h
        .scene
        .all_reading_order()
        .into_iter()
        .filter_map(|id| h.scene.row::<exact_scene::Chrome>(id).map(|(c, _)| *c))
        .find(|c| c.back != 0)
        .expect("detail route Chrome row must bind navigationBack control");
    assert_eq!(detail_chrome.back, back_node);
}

#[cfg(exact_native)]
#[test]
fn draggable_link_publishes_only_complete_offers() {
    let source = r#"
component App:
  state enabled = true
  state name = "山"
  action change:
    enabled = !enabled
    name = "É"
  view:
    column:
      button "Change" press=change testId="toggle"
      link href="/collection" draggable=enabled dataTransfer=DataTransfer(text=name, html=escapeHtml("A&B"), type="x-exact/landmark", data="42") testId="card":
        text "Collection"
      link href="/detail" draggable=true dataTransfer=DataTransfer(text=name) -exact-lift-background="-exact-secondary-grouped-background" -exact-lift-shape=`inset(-12px round ${enabled ? 27 : 9}px)` testId="plain":
        text "Plain"
"#;
    let plan = contract::compile(source).unwrap();
    for bad in [
        source.replace("inset(-12px", "inset(-12%"),
        source.replace("-exact-secondary-grouped-background", "unknown"),
        source.replace("${enabled ? 27 : 9}", "-9"),
        source.replace("${enabled ? 27 : 9}", "${name}"),
        source.replace("draggable=enabled ", ""),
        source.replace("draggable=enabled", "draggable=1"),
        source.replace("type=\"x-exact/landmark\", ", ""),
        source.replace("text=name)", "text=name, text=name)"),
        source.replace("text=name)", "text=1)"),
        source.replace("text=name)", "text=name, pictures=[1])"),
        source.replace("draggable=true", "draggable=true draggable=false"),
        source.replace("text=name)", "files=[name])"),
        source.replace("link href=\"/detail\"", "view"),
    ] {
        assert!(contract::compile(&bad).is_err(), "{bad}");
    }
    let (mut h, _) = host(&plan);
    for (name, enabled) in [("山", true), ("É", false), ("É", true)] {
        let id = h.node("card");
        let plain = h.node("plain");
        assert_eq!(
            h.scene.row::<exact_scene::Href>(id).unwrap().1,
            "/collection"
        );
        let (row, payload) = h
            .scene
            .row::<exact_scene::DragOffer>(plain)
            .expect("plain offer");
        assert_eq!((row.lift_ground, row.lift_shape), (4, 1));
        assert_eq!(row.has_pictures, 0);
        assert_eq!(row.lift_inset, -12.);
        assert_eq!(row.lift_radius, if enabled { 27. } else { 9. });
        assert_eq!(payload, name);
        assert_eq!(
            (row.plain_end, row.html_end, row.type_end),
            (name.len() as u32, name.len() as u32, name.len() as u32)
        );
        let offer = h.scene.row::<exact_scene::DragOffer>(id);
        assert_eq!(offer.is_some(), enabled);
        if let Some((row, payload)) = offer {
            assert_eq!((row.lift_ground, row.lift_shape), (0, 0));
            let (a, b, c) = (
                row.plain_end as usize,
                row.html_end as usize,
                row.type_end as usize,
            );
            assert_eq!(
                (&payload[..a], &payload[a..b], &payload[b..c], &payload[c..]),
                (name, "A&amp;B", "x-exact/landmark", "42")
            );
        }
        h.apply(&Op::Press("toggle"));
        h.apply(&Op::Take);
        h.apply(&Op::Present);
    }
}

#[cfg(exact_native)]
#[test]
fn draggable_link_preserves_picture_and_named_file_order() {
    let source = r#"
component App:
  state photos: string[] = ["assets/z.jpg", "assets/a b.png"]
  state pictures: string[] = ["assets/z.jpg"]
  state names: string[] = ["山", "A%"]
  action remove:
    photos = ["assets/a b.png"]
  action rename:
    names = ["A%"]
  action clear:
    photos = []
    pictures = []
    names = []
  view:
    column:
      button "Remove" press=remove testId="remove"
      button "Match" press=rename testId="rename"
      button "Clear" press=clear testId="clear"
      link href="/place" draggable=true dataTransfer=DataTransfer(text="Peak", html=`<p>Peak</p><img src="assets/z.jpg">`, pictures=pictures, type="x-exact/place", data="42") testId="place":
        text "Place"
      link href="/album" draggable=true dataTransfer=DataTransfer(files=photos, names=names) testId="album":
        text "Album"
"#;
    let plan = contract::compile(source).unwrap();
    for bad in [
        "files=photos",
        "names=names",
        "pictures=photos, names=names",
        "text=\"Peak\", pictures=photos",
        "files=photos, names=names, text=\"x\"",
        "files=photos, names=[42]",
        "files=\"z.jpg\", names=names",
    ] {
        assert!(
            contract::compile(&source.replace("files=photos, names=names", bad)).is_err(),
            "{bad}"
        );
    }
    let (mut h, _) = host(&plan);
    for (next, files) in [
        (
            "remove",
            Some("assets%2Fz.jpg\nassets%2Fa%20b.png\n%E5%B1%B1\nA%25\n"),
        ),
        ("rename", None),
        ("clear", Some("assets%2Fa%20b.png\nA%25\n")),
        ("", None),
    ] {
        let place = h.node("place");
        let album = h.node("album");
        let (source, card) = h.scene.row::<exact_scene::DragOffer>(place).unwrap();
        assert_eq!(
            &card[source.type_end as usize..source.data_end as usize],
            "42"
        );
        assert_eq!(source.assets_end as usize, card.len());
        assert_eq!(source.has_pictures, 1);
        if let Some((offer, payload)) = h.scene.row::<exact_scene::DragOffer>(album) {
            assert_eq!(offer.data_end, 0);
            assert_eq!(
                &payload[offer.assets_end as usize..],
                if next == "remove" {
                    "%E5%B1%B1\nA%25\n"
                } else {
                    "A%25\n"
                }
            );
        }
        assert_eq!(
            &card[source.data_end as usize..],
            if next.is_empty() {
                ""
            } else {
                "assets%2Fz.jpg\n"
            }
        );
        assert_eq!(
            &card[source.plain_end as usize..source.html_end as usize],
            r#"<p>Peak</p><img src="assets/z.jpg">"#
        );
        assert_eq!(
            h.scene
                .row::<exact_scene::DragOffer>(album)
                .map(|(_, s)| s.as_str()),
            files
        );
        if !next.is_empty() {
            h.apply(&Op::Press(next));
            h.apply(&Op::Take);
            h.apply(&Op::Present);
        }
    }
}

#[cfg(exact_native)]
#[test]
fn draggable_link_keeps_named_fields_when_a_component_shares_its_argument() {
    let plan = contract::compile(r#"
type Place = {
  name: string,
  id: string,
}
component App:
  view:
    Card(place=Place(name="山&", id="42"))
component Card:
  props:
    place: Place
  view:
    link href="/detail" draggable=true dataTransfer=DataTransfer(text=place.name, html=escapeHtml(place.name), type="place", data=place.id) testId="card":
      text place.name
"#).unwrap();
    let (mut h, _) = host(&plan);
    let node = h.node("card");
    let offer = h.scene.row::<exact_scene::DragOffer>(node).unwrap();
    assert_eq!(offer.1, "山&山&amp;place42");
}

#[test]
fn link_drag_actions_require_a_source_offer() {
    let source = r#"
component App:
  state phase = ""
  action record(name: string):
    phase = phase + name
  view:
    column:
      link href="/detail" draggable=true dataTransfer=DataTransfer(text="Peak") dragstart=record("start") dragend=record("end") testId="card":
        text "Peak"
      text phase testId="phase"
"#;
    #[cfg(exact_native)]
    {
        use exact_scene::{DragOffer, NativeEvent, Target};
        for attr in [
            "",
            r#"disabled=(phase == "start")"#,
            r#"inert=(phase == "start")"#,
        ] {
            let app = source.replace("draggable=true", &format!("draggable=true {attr}"));
            let (mut h, _) = host(&contract::compile(&app).unwrap());
            let id = h.node("card");
            let generation = h.scene.item(id).unwrap().node.generation;
            let offer = h.scene.row::<DragOffer>(id).unwrap().0;
            assert_eq!((offer.drag_start, offer.drag_end), (1, 1));
            for (kind, phase) in [
                (NativeEvent::DragStart, "start"),
                (NativeEvent::DragEnd, "startend"),
            ] {
                let revision = h.scene.header.revision;
                assert_eq!(generation, h.scene.item(id).unwrap().node.generation);
                let shown = |generation| Event::Shown {
                    revision,
                    generation,
                    input: Box::new(Event::Native {
                        target: Target::new(revision, id, generation),
                        kind,
                        request: 0,
                        value: String::new(),
                    }),
                };
                assert!(h
                    .engine
                    .admit_shown_input(shown(generation + 1), true)
                    .is_err());
                let event = h.engine.admit_shown_input(shown(generation), true).unwrap();
                assert_eq!(h.engine.post(event), Verdict::Queued);
                h.engine.run();
                h.apply(&Op::Present);
                assert!(
                    h.scene
                        .all_reading_order()
                        .into_iter()
                        .filter_map(|n| h.scene.row::<exact_scene::Text>(n))
                        .any(|(_, s)| s == phase),
                    "{phase}"
                );
            }
        }
        for (without, flags) in [
            ("dragstart=record(\"start\")", (0, 1)),
            ("dragend=record(\"end\")", (1, 0)),
        ] {
            let (mut h, _) = host(&contract::compile(&source.replace(without, "")).unwrap());
            let id = h.node("card");
            let offer = h.scene.row::<DragOffer>(id).unwrap().0;
            assert_eq!((offer.drag_start, offer.drag_end), flags);
        }
    }
    contract::compile(source).unwrap();
    for invalid in [
        source.replace(
            "draggable=true dataTransfer=DataTransfer(text=\"Peak\") ",
            "",
        ),
        source.replace("dragstart=record(\"start\")", "dragstart=record"),
        source.replace("dragend=record(\"end\")", "dragend=record"),
        source.replace("link href=\"/detail\"", "view"),
    ] {
        assert!(contract::compile(&invalid).is_err(), "{invalid}");
    }
}

#[cfg(exact_native)]
mod header_links_tests;
#[cfg(exact_native)]
mod heading_tests;
mod local_drag;
mod pending_tests;
