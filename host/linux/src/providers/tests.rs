use super::*;
use crate::answer::{Mail, Mailbox};
use exact_module_schema::{local, Target};
use std::{fs, sync::mpsc, time::Duration};

const LIMIT: Duration = Duration::from_secs(5);

fn fixture() -> (Plan, ModuleSchema) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let module = root.join("modules/meter");
    fs::create_dir_all(module.join("linux")).unwrap();
    fs::write(module.join("linux/lib.rs"), "// boundary double").unwrap();
    fs::write(
        module.join("module.contract"),
        "module:\n  async read(value: string, count: number) -> string\n",
    )
    .unwrap();
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"test.meter","name":"Meter"},"packages":["local/meter"]}"#,
    )
    .unwrap();
    let path = root.join("app.contract");
    fs::write(
        &path,
        r#"use read as sample from "local/meter"

component App:
  mutation result as shape string then accept
  state status = "empty"
  action start:
    send result = sample(value="sample", count=2)
  action accept:
    match result:
      some(text):
        status = text
      none:
        status = "failed"
  view:
    column:
      button "Read" press=start testId="start"
      text status testId="status"
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&path).unwrap();
    (
        Plan::decode(&plan.encode()).unwrap(),
        local::load(root, "local/meter", Target::Linux).unwrap(),
    )
}

struct Meter(std::path::PathBuf);
impl Service for Meter {
    fn invoke(&mut self, ctx: &Context, operation: &str, args: &Fields) -> Result<Json, String> {
        assert_eq!(operation, "read");
        assert_eq!(ctx.call.session_id, 1);
        assert!(!ctx.cancelled());
        assert_eq!(ctx.data_dir()?, self.0.join("modules/meter"));
        assert!(!ctx.data_dir()?.exists());
        let name = args["value"].as_str().unwrap();
        Ok(format!("{} {name}", args["count"].as_f64().unwrap()).into())
    }
}

#[test]
fn seeded_call_delivers_the_qualified_export_and_its_sorted_record() {
    let (plan, schema) = fixture();
    let data = tempfile::tempdir().unwrap();
    let root = data.path().to_owned();
    let calls = Services::start(
        &plan,
        vec![Package {
            schema,
            open: Box::new(move || Box::new(Meter(root))),
        }],
        SessionGrants::default(),
        Some(data.path()),
    )
    .unwrap();
    let mut host = crate::Host::boot(plan, "/", calls, (), (480, 360)).unwrap();
    let (wake, ready) = mpsc::channel();
    host.wake_with(Box::new(move || {
        let _ = wake.send(());
    }));
    host.frame().unwrap();
    assert_eq!(host.text("status").as_deref(), Some("empty"));
    host.press(host.find("start").unwrap()).unwrap();
    ready.recv_timeout(LIMIT).unwrap();
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").as_deref(), Some("2 sample"));
}

#[test]
fn seeded_record_reply_uses_field_name_order_and_refuses_wrong_fields() {
    let (plan, mut schema) = fixture();
    let mut fields = schema.operations[0].args.clone();
    assert_eq!(fields[0].name, "value");
    fields.push(exact_module_schema::FieldDecl {
        name: "active".into(),
        ty: exact_module_schema::TypeRef::Bool,
        optional: false,
        doc: String::new(),
    });
    schema.shapes.push(exact_module_schema::ShapeDecl {
        name: "Reading".into(),
        fields,
        doc: String::new(),
    });
    schema.operations[0].result = exact_module_schema::TypeRef::Named {
        name: "Reading".into(),
    };
    let mut driver = Driver::with_schema(plan, schema);
    driver.send(1, "record");
    assert_eq!(
        driver.reply(1).unwrap(),
        Value::record(vec![
            Value::Bool(true),
            Value::Number(3.),
            Value::str("west")
        ])
    );
    driver.send(2, "bad record");
    assert!(driver.reply(2).unwrap_err().contains("reply refused"));
    driver.send(3, "extra field");
    assert!(driver.reply(3).is_err());
}

fn presentation() -> (Plan, ModuleSchema) {
    let (plan, mut schema) = fixture();
    let op = &mut schema.operations[0];
    op.affinity = ExecutionAffinity::Main;
    op.requires_foreground = true;
    op.requires_user_activation = true;
    (plan, schema)
}

#[test]
fn seeded_clipboard_write_needs_a_grant_and_a_foreground_press() {
    let build = |grants| {
        let (plan, mut schema) = presentation();
        schema.slices[0]
            .grants
            .push(exact_module_schema::GrantSpec::Capability {
                name: "clipboard.write".into(),
            });
        schema.operations[0].result = exact_module_schema::TypeRef::Bool;
        Driver::with_grants(plan, schema, grants)
    };
    let mut denied = build(SessionGrants::default());
    denied.services.foreground.set(true);
    denied.press(1);
    assert!(denied.reply(1).unwrap_err().contains("GrantDenied"));

    let mut grants = SessionGrants::default();
    grants.allow_capability("clipboard.write");
    let mut driver = build(grants);
    let (tx, rx) = mpsc::channel();
    driver
        .services
        .connect(Box::new(move |notice| tx.send(notice).is_ok()));
    driver.press(1);
    assert!(driver.reply(1).unwrap_err().contains("ForegroundRequired"));
    driver.services.foreground.set(true);
    driver.send(2, "automatic");
    assert!(driver
        .reply(2)
        .unwrap_err()
        .contains("UserActivationRequired"));
    driver.press(3);
    let Notice::Open(request) = rx.recv_timeout(LIMIT).unwrap() else {
        panic!()
    };
    assert_eq!(request.package, "local/meter");
    assert_eq!(request.access, LinuxAccess::ClipboardWrite);
    request.finish(Ok(true.into()));
    assert_eq!(driver.reply(3).unwrap(), Value::Bool(true));
}

#[test]
fn seeded_presentations_require_a_press_and_reserve_until_dismissal() {
    let (plan, schema) = presentation();
    let mut driver = Driver::with_schema(plan, schema);
    let (tx, rx) = mpsc::channel();
    driver
        .services
        .connect(Box::new(move |notice| tx.send(notice).is_ok()));
    driver.send(1, "automatic");
    assert!(driver
        .reply(1)
        .unwrap_err()
        .contains("UserActivationRequired"));
    driver.press(2);
    assert!(driver.reply(2).unwrap_err().contains("ForegroundRequired"));
    driver.services.foreground.set(true);
    driver.press(3);
    driver.services.cancel(3);
    let Notice::Open(old) = rx.recv_timeout(LIMIT).unwrap() else {
        panic!()
    };
    assert!(!old.live());
    assert!(matches!(rx.recv_timeout(LIMIT).unwrap(), Notice::Cancel(3)));
    driver.press(4);
    assert!(driver.reply(4).unwrap_err().contains("busy"));
    old.finish(Ok("late".into()));
    driver.press(5);
    let Notice::Open(live) = rx.recv_timeout(LIMIT).unwrap() else {
        panic!()
    };
    assert!(live.live());
    driver.services.cancel(3);
    assert!(live.live());
    live.finish(Ok("new".into()));
    assert_eq!(driver.reply(5).unwrap(), Value::str("new"));
    driver.press(6);
    let Notice::Open(gone) = rx.recv_timeout(LIMIT).unwrap() else {
        panic!()
    };
    drop(driver.services);
    assert!(!gone.live());
    gone.finish(Ok("unowned".into()));
    assert!(driver.mail.take().is_empty());
    assert!(driver.entered.try_recv().is_err());
}

#[cfg(feature = "clipboard")]
#[test]
fn seeded_standard_writes_belong_to_one_active_press() {
    let dir = tempfile::tempdir().unwrap();
    let entry = dir.path().join("app.contract");
    fs::write(
        &entry,
        r#"component App:
  action copy:
    copyText("first")
    copyText("second")
  view:
    button "Copy" press=copy testId="copy"
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let links = exact_linux_api::providers::links(&plan);
    let mut calls = Services::start(&plan, vec![], SessionGrants::default(), None).unwrap();
    let focus = calls.foreground.clone();
    let (tx, rx) = mpsc::channel();
    calls.connect(Box::new(move |notice| tx.send(notice).is_ok()));
    let mut host =
        crate::Host::<Services, ()>::boot_product(plan, "/", calls, (), (480, 360), links).unwrap();
    host.frame().unwrap();
    let button = host.find("copy").unwrap();
    host.press(button).unwrap();
    assert!(rx.try_recv().is_err());
    focus.set(true);
    host.press(button).unwrap();
    for expected in ["first", "second"] {
        let Notice::Write(owner, text) = rx.try_recv().unwrap() else {
            panic!()
        };
        assert_eq!(text, expected);
        assert!(owner.upgrade().is_some());
        if expected == "second" {
            focus.set(false);
            focus.set(true);
            assert!(owner.upgrade().is_none());
        }
    }
    host.settle().unwrap();
    assert!(rx.try_recv().is_err());
}

#[test]
fn seeded_press_reaches_the_editor_and_its_answer_returns_to_contract() {
    let (plan, schema) = presentation();
    let mut calls = Services::start(
        &plan,
        vec![Package {
            schema,
            open: Box::new(|| panic!("presentations must not start a worker")),
        }],
        SessionGrants::default(),
        None,
    )
    .unwrap();
    let (tx, rx) = mpsc::channel();
    calls.connect(Box::new(move |notice| tx.send(notice).is_ok()));
    calls.foreground.set(true);
    let mut host = crate::Host::boot(plan, "/", calls, (), (480, 360)).unwrap();
    host.frame().unwrap();
    host.press(host.find("start").unwrap()).unwrap();
    let Notice::Open(request) = rx.recv_timeout(LIMIT).unwrap() else {
        panic!()
    };
    assert_eq!(request.operation, "read");
    assert_eq!(request.arguments["value"], "sample");
    request.finish(Ok("accepted".into()));
    host.settle().unwrap();
    host.frame().unwrap();
    assert_eq!(host.text("status").as_deref(), Some("accepted"));
}

struct Held {
    entered: mpsc::Sender<String>,
    release: mpsc::Receiver<()>,
}
impl Service for Held {
    fn invoke(&mut self, ctx: &Context, _: &str, args: &Fields) -> Result<Json, String> {
        let name = args["value"].as_str().unwrap();
        self.entered.send(name.into()).unwrap();
        match name {
            "running" => {
                self.release.recv_timeout(LIMIT).unwrap();
                assert!(ctx.cancelled());
            }
            "panic" => panic!("provider failed"),
            "invalid" => return Ok(Json::Bool(false)),
            "extra field" => {
                return Ok(
                    serde_json::json!({"value":"west","count":3,"active":true,"secret":"ignored"}),
                )
            }
            "record" => return Ok(serde_json::json!({"count":3,"value":"west","active":true})),
            "bad record" => {
                return Ok(serde_json::json!({"count":false,"value":"west","active":true}))
            }
            _ => {}
        }
        Ok(name.into())
    }
}

struct Driver {
    services: Services,
    source: String,
    entered: mpsc::Receiver<String>,
    release: mpsc::Sender<()>,
    mail: Arc<Mailbox>,
    ready: mpsc::Receiver<()>,
}
impl Driver {
    fn new() -> Self {
        let (plan, schema) = fixture();
        Self::with_schema(plan, schema)
    }

    fn with_schema(plan: Plan, schema: ModuleSchema) -> Self {
        Self::with_grants(plan, schema, SessionGrants::default())
    }

    fn with_grants(plan: Plan, schema: ModuleSchema, grants: SessionGrants) -> Self {
        let (entered, events) = mpsc::channel();
        let (send, release) = mpsc::channel();
        let package = Package {
            schema,
            open: Box::new(move || Box::new(Held { entered, release })),
        };
        let services = Services::start(&plan, vec![package], grants, None).unwrap();
        let source = services.exports.keys().next().unwrap().clone();
        let mail = Arc::new(Mailbox::default());
        let (notify, ready) = mpsc::channel();
        mail.wake_with(Box::new(move || {
            let _ = notify.send(());
        }));
        Self {
            services,
            source,
            entered: events,
            release: send,
            mail,
            ready,
        }
    }
    fn send(&mut self, id: u64, name: &str) {
        let args = Value::record(vec![Value::Number(2.), Value::str(name)]);
        self.services
            .call(&self.source, &[args], Answer::to(id, self.mail.clone()));
    }
    fn press(&mut self, id: u64) {
        let mut answer = Answer::to(id, self.mail.clone());
        answer.activated = true;
        let args = Value::record(vec![Value::Number(3.), Value::str("clicked")]);
        self.services.call(&self.source, &[args], answer);
    }
    fn reply(&self, id: u64) -> Result<Value, String> {
        self.ready.recv_timeout(LIMIT).unwrap();
        let [Mail::Called(key, reply)]: [Mail; 1] =
            self.mail.take().try_into().ok().expect("one reply")
        else {
            panic!("expected module reply")
        };
        assert_eq!(id, key);
        reply
            .map(|bytes| Value::from_bytes(&bytes).unwrap())
            .map_err(|e| e.message)
    }
}

#[test]
fn seeded_retired_calls_keep_their_slots_and_cannot_answer_the_next_request() {
    let mut d = Driver::new();
    d.send(1, "running");
    assert_eq!(d.entered.recv_timeout(LIMIT).unwrap(), "running");
    d.services.cancel(1);
    for key in 2..CAPACITY as u64 {
        d.send(key, "queued");
        d.services.cancel(key);
    }
    d.send(100, "next");
    d.send(101, "excess");
    assert!(d.reply(101).unwrap_err().contains("busy"));
    d.release.send(()).unwrap();
    assert_eq!(d.entered.recv_timeout(LIMIT).unwrap(), "next");
    assert_eq!(d.reply(100).unwrap(), Value::str("next"));
    assert_eq!(
        d.services.shared.lock().unwrap().door.pending_call_count(),
        0
    );
}

#[test]
fn seeded_wrong_reply_is_refused_and_a_panicking_owner_is_retired() {
    let mut d = Driver::new();
    d.send(1, "invalid");
    assert!(d.reply(1).unwrap_err().contains("reply refused"));
    assert_eq!(
        d.services.shared.lock().unwrap().door.pending_call_count(),
        0
    );
    d.send(2, "panic");
    assert!(d.reply(2).unwrap_err().contains("panicked"));
    d.send(3, "later");
    assert!(d.reply(3).unwrap_err().contains("retired"));
    assert_eq!(
        d.entered.try_iter().collect::<Vec<_>>(),
        ["invalid", "panic"]
    );
}

#[test]
fn seeded_view_command_is_linked_to_its_declared_view() {
    let app = tempfile::tempdir().unwrap();
    let root = app.path();
    let dir = root.join("modules/lens");
    fs::create_dir_all(dir.join("linux")).unwrap();
    fs::write(dir.join("linux/lib.rs"), "").unwrap();
    fs::write(
        dir.join("module.contract"),
        "module:\n  view lens-finder:\n    command focus(delay: boolean) once\n",
    )
    .unwrap();
    fs::write(
        root.join("app.json"),
        r#"{"app":{"id":"test.lens","name":"Lens"},"packages":["local/lens"]}"#,
    )
    .unwrap();
    let entry = root.join("app.contract");
    fs::write(
        &entry,
        r#"use { lens-finder } from "local/lens"

component App:
  action press:
    lens-finder.focus(target="finder", delay=true)
  view:
    column:
      lens-finder(id="finder", width=120, height=100)
      button "Focus" press=press testId="focus"
"#,
    )
    .unwrap();
    let plan = contract::compile_path(&entry).unwrap();
    let schema = local::load(root, "local/lens", Target::Linux).unwrap();
    let start = |schema| {
        Services::start(
            &plan,
            vec![Package {
                schema,
                open: Box::new(|| panic!("view commands do not call a service")),
            }],
            SessionGrants::default(),
            None,
        )
    };
    let mut wrong = schema.clone();
    wrong.views[0].commands[0].name = "reset".into();
    assert!(start(wrong).is_err());
    let calls = start(schema).unwrap();
    let mounts = calls.mounts.clone();
    let focus = calls.foreground.clone();
    let tag = local::view_tag("local/lens", "lens-finder");
    let finder = mounts.register(&tag, "finder");
    let other = mounts.register(&tag, "other");
    let method = plan.str(plan.sources[plan.modules[0].source.0 as usize].name);
    let args = [Value::record(vec![Value::Bool(true), Value::str("finder")])];
    assert!(calls.view_command(method, &args).is_none());
    focus.set(true);
    let duplicate = mounts.register(&tag, "finder");
    assert!(calls.view_command(method, &args).is_none());
    drop(duplicate);
    let cmd = calls.view_command(method, &args).unwrap();
    assert_eq!(cmd.name, "focus");
    assert_eq!(cmd.fields["delay"], true);
    assert!(cmd.targets(&finder));
    assert!(!cmd.targets(&other));
    drop(finder);
    let replacement = mounts.register(&tag, "finder");
    assert!(!cmd.targets(&replacement));
    let cmd = calls.view_command(method, &args).unwrap();
    assert!(cmd.targets(&replacement));
    focus.set(false);
    focus.set(true);
    assert!(!cmd.targets(&replacement));

    #[cfg(all(feature = "providers", exact_native))]
    {
        let links = exact_linux_api::providers::links(&plan);
        let mut host =
            crate::Host::<Services, ()>::boot_product(plan, "/", calls, (), (480, 360), links)
                .unwrap();
        host.frame().unwrap();
        host.press(host.find("focus").unwrap()).unwrap();
        host.settle().unwrap();
        let [cmd] = host.view_commands.as_slice() else {
            panic!("expected one view command")
        };
        assert!(cmd.targets(&replacement));
        assert_eq!(cmd.fields["delay"], true);
    }
}
