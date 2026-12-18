use super::*;
use crate::failure_tests::{Host, Op};
use exact_scene::NativeEvent::{Blur, Focus};

#[test]
fn field_focus_bubbles_from_the_shown_target_in_order() {
    let plan = contract::compile(
        r#"component App
  state log = ""
  state show = true
  action retire
    show = false
  action note(tag: string)
    log = log + tag
  action visit(tag: string, e: FocusEvent)
    log = log + tag + e.target + match e.relatedTarget { case some(id) => id, case none => "-" }
  view
    column
      input testId="outside" aria-label="Outside"
      input testId="unnamed" aria-label="Unnamed" focusout=visit("self")
      column focusin=note("I") focusout=note("O") testId="group"
        column focusin=visit("in") focusout=visit("out")
          input id="a" testId="first" aria-label="First"
          input id="b" testId="second" aria-label="Second" focus=note("F") blur=note("B")
          if show
            column focusin=note("retired")
              input id="c" testId="third" aria-label="Third" focus=retire
      text log testId="log"
"#,
    )
    .unwrap();
    let mut host = Host::new(&plan);
    host.engine.open("/").unwrap();
    host.apply(&Op::Present);
    let mask = flag::FIELDFOCUS | flag::FIELDBLUR;
    let outside = host.node("outside");
    let group = host.node("group");
    assert_eq!(host.scene.item(outside).unwrap().node.flags & mask, 0);
    assert_eq!(
        host.scene.item(group).unwrap().node.flags & flag::FOCUSABLE,
        0
    );
    let mut expected = String::new();
    for (name, kind, listeners, suffix) in [
        ("first", Focus, mask, "ina-I"),
        ("first", Blur, mask, "outa-O"),
        ("second", Focus, mask, "Finb-I"),
        ("second", Blur, mask, "Boutb-O"),
        ("third", Focus, mask, "inc-I"),
        ("unnamed", Blur, flag::FIELDBLUR, "self-"),
    ] {
        let node = host.node(name);
        let shown = host.scene.item(node).unwrap().node;
        let target = Target::new(host.scene.header.revision, node, shown.generation);
        let identity = host.engine.shown_identity();
        let mut stale = target;
        stale.generation += 1;
        for (target, verdict) in [(stale, Verdict::Dropped), (target, Verdict::Accepted)] {
            let event = Event::Native {
                target,
                kind,
                request: 0,
                value: String::new(),
            };
            assert_eq!(
                host.engine
                    .post_shown(identity, target.revision, target.generation, event),
                Verdict::Queued
            );
            assert_eq!(host.engine.run(), verdict);
        }
        host.apply(&Op::Present);
        let log = host.node("log");
        expected.push_str(suffix);
        assert_eq!(
            host.engine.sync(Question::Text { node: log }).unwrap(),
            Answered::Texts(vec![expected.clone()])
        );
        assert_eq!(shown.flags & mask, listeners);
    }
}
