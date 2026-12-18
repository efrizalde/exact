use super::*;

extern "C" {
    fn exact_clock_shown_back(raw: *mut c_void) -> bool;
    fn exact_images_clock_shown_run_shown(raw: *mut c_void, ran: *mut bool) -> bool;
}

const ROUTED_IMAGE: &str = r#"routes nav
  tab home "/"
    next "/next"

component App
  state label = 0
  action follow(url: string)
    nav = push(nav, url)
  action relabel
    label = label + 1
  view
    main navigationKey=`${top(nav).id}` navigate=follow
      for visit in stack(nav) key=visit.id
        column navigationKey=`${visit.id}` navigationBar="none"
          image "symbol:star" width=16 height=16
          if visit.name == "home"
            link href="/next" testId="open"
              text "Open detail"
          else
            text `${label}` testId="label"
            button "Relabel" press=relabel testId="relabel"
"#;

struct Host {
    raw: *mut c_void,
    shown: snapshot::Held,
}

impl Host {
    fn new() -> Self {
        let plan = contract::compile(ROUTED_IMAGE).unwrap().encode();
        let v = DEFAULT_VIEWPORT;
        let raw = unsafe {
            exact_images_create(
                plan.as_ptr(),
                plan.len(),
                7,
                v.width,
                v.height,
                v.font,
                Some(measure),
                exact_apple_session::links::Registry::core().into_raw(),
            )
        };
        assert!(!raw.is_null());
        Self {
            raw,
            shown: snapshot::Held::default(),
        }
    }

    fn session(&mut self) -> &mut ImageSession {
        unsafe { &mut *self.raw.cast() }
    }

    fn publish(&mut self, visits: usize) -> ShownIdentity {
        let revision = unsafe { exact_images_take(self.raw) };
        assert!(!revision.is_null(), "expected a new image revision");
        let revision = unsafe { Box::from_raw(revision.cast::<Revision>()) };
        assert!(unsafe {
            snapshot::exact_snapshot_apply(
                (&mut self.shown as *mut snapshot::Held).cast(),
                (&*revision as *const Revision).cast(),
            )
        });
        let identity = unsafe { exact_images_shown_identity(self.raw) };
        assert!(!identity.is_null());
        let h = self.shown.scene.header;
        assert!(unsafe {
            exact_images_acknowledge(
                self.raw,
                &Acknowledgement::new(h.session, h.revision, h.generation),
            )
        });
        assert_eq!(self.shown.scene.entries().len(), visits);
        unsafe { *Box::from_raw(identity) }
    }

    fn target(&mut self, test_id: &str) -> Target {
        let engine = self.session().base.engine().unwrap();
        let Answered::Node(Some(node)) = engine
            .sync(Question::Find {
                test_id: test_id.into(),
            })
            .unwrap()
        else {
            panic!("missing {test_id}");
        };
        let shown = &self.shown.scene;
        let item = shown.item(node).unwrap();
        Target::new(shown.header.revision, node, item.node.generation)
    }

    fn run(&mut self, shown: bool, record: Event, expected_url: &str) {
        let before = self
            .session()
            .base
            .engine()
            .unwrap()
            .engine
            .next_turn_index();
        if shown {
            let mut ran = false;
            assert!(unsafe { exact_images_clock_shown_run_shown(self.raw, &mut ran) });
            assert!(ran);
        } else {
            assert!(unsafe { exact_images_run(self.raw) });
        }
        let engine = self.session().base.engine().unwrap();
        assert_eq!(
            engine.engine.next_turn_index(),
            before + 1,
            "expected one turn for {record:?}"
        );
        let turn = engine.engine.latest_turn().unwrap();
        assert_eq!(turn.cause, Cause::Event(record));
        let url = engine.url();
        assert_eq!(
            (turn.verdict, url.as_str()),
            (Verdict::Accepted, expected_url)
        );
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        unsafe { exact_images_free(self.raw) }
    }
}

unsafe extern "C" fn measure(_: *const u8, _: usize, size: f32, _: f32, out: *mut Metrics) {
    *out = Metrics::new(size, size, size);
}

fn link_and_pop(relabel: bool) {
    let mut host = Host::new();
    let shown = host.publish(1);
    let target = host.target("open");
    let (_, href) = host.shown.scene.row::<scene::Href>(target.node).unwrap();
    let destination = href.to_owned();
    assert_eq!(destination, "/next");
    let mut queued = false;
    assert!(
        unsafe {
            exact_images_native(
                host.raw,
                &target,
                &shown,
                NativeEvent::Navigate as u32,
                0,
                destination.as_ptr(),
                destination.len(),
                &mut queued,
            )
        } && queued
    );
    host.run(
        true,
        Event::Native {
            target,
            kind: NativeEvent::Navigate,
            request: 0,
            value: destination,
        },
        "/next",
    );
    let shown = host.publish(2);
    if relabel {
        let target = host.target("relabel");
        let mut queued = false;
        assert!(unsafe { exact_images_press(host.raw, &target, &shown, &mut queued) } && queued);
        host.run(true, Event::Press { node: target.node }, "/next");
        host.publish(2);
        assert_eq!(host.shown.scene.header.revision, target.revision + 1);
        let label = host.target("label");
        assert_eq!(
            host.shown.scene.row::<scene::Text>(label.node).unwrap().1,
            "1"
        );
    }
    assert!(unsafe { exact_clock_shown_back(host.raw) });
    host.run(false, Event::Back, "/");
    host.publish(1);
}

#[test]
fn a_routed_image_link_and_completed_platform_pop_reach_the_engine() {
    link_and_pop(false);
}

#[test]
fn a_routed_image_link_and_completed_platform_pop_survive_a_label_revision() {
    link_and_pop(true);
}
