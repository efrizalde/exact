//! End-to-end verification of `LLP 1212` D3 keyed `Entry` modal projection, responsive
//! `ModalOnCompact` resize, `reset`, and dynamic `backGuarded` updates without route changes.

use exact_core_engine::{CoreEngine, HostInputs};
use exact_core_plan::StyleColumn as Column;
use exact_engine_api::{
    Acknowledgement, Answered, Engine, Event, Metrics, Question, StyledPlatform, Verdict, Viewport,
};
use exact_plan::Plan;
use exact_scene::Presentation;

struct Measured;
impl StyledPlatform for Measured {
    fn measure(&self, r: &exact_scene::text::Measurement<'_>) -> Metrics {
        let width = match r.width {
            exact_scene::text::AxisOffer::Definite(w) => w,
            exact_scene::text::AxisOffer::MinContent => 0.,
            exact_scene::text::AxisOffer::MaxContent => f32::INFINITY,
        };
        let text: String = r.runs.iter().map(|run| run.text.as_ref()).collect();
        let size = r.runs.first().map_or(16.0, |run| run.style.font_size);
        let advance = size / 2.;
        let wrap = ((width / advance).floor() as usize).max(1);
        let n = text.chars().count();
        let lines = n.max(1).div_ceil(wrap);
        Metrics::new(
            (advance * n.min(wrap) as f32).min(width),
            size * lines as f32,
            size * 0.8,
        )
    }
}

fn ack(engine: &mut CoreEngine, rev: &exact_engine_api::Revision) {
    assert_eq!(
        engine.acknowledge(Acknowledgement::new(
            rev.header.session,
            rev.header.revision,
            rev.header.generation,
        )),
        Verdict::Accepted
    );
}

#[test]
fn keyed_entries_project_modals_responsive_width_reset_and_redirects() {
    let src = r#"
routes nav
  notes "/" NotesList
    compose "/notes/new" modal Compose
    preview "/notes/preview" fullscreen Preview
    inspector "/notes/inspect" modal-on-compact Inspector
    note "/notes/:id: uint" NoteDetail
  redirect "/n/:id: uint" -> note status=301
  notfound NotFound

component App
  action openCompose
    nav = push(nav, "/notes/new")
  action openPreview
    nav = push(nav, "/notes/preview")
  action openInspector
    nav = push(nav, "/notes/inspect")
  view
    column
      button "Compose" press=openCompose testId="compose"
      button "Preview" press=openPreview testId="preview"
      button "Inspector" press=openInspector testId="inspector"
      outlet

component NotesList
  view
    text "Notes"

component Compose
  view
    text "Compose"

component Preview
  view
    text "Preview"

component Inspector
  view
    text "Inspector"

component NoteDetail
  props
    id: number
  view
    text `${id}`

component NotFound
  view
    text "404"
"#;

    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    // Start at compact phone width (390 < 600).
    let inputs = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(Measured),
        column: Column::Web,
    };
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    let r0 = engine.take_revision().unwrap().expect("initial revision");
    assert_eq!(r0.entries.len(), 1);
    assert_eq!(r0.entries[0].presentation, Presentation::Push as u32);
    assert_eq!(r0.entries[0].modal_group, 0);
    ack(&mut engine, &r0);

    // Push modal sheet `/notes/new`: gets Presentation::Sheet and non-zero modal_group.
    let Answered::Node(Some(compose_btn)) = engine
        .sync(Question::Find {
            test_id: "compose".into(),
        })
        .unwrap()
    else {
        panic!("missing compose button");
    };
    assert_eq!(
        engine.post(Event::Press { node: compose_btn }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine.take_revision().unwrap().expect("sheet revision");
    let sheet = r1
        .entries
        .iter()
        .find(|e| e.presentation == Presentation::Sheet as u32)
        .expect("sheet entry projected");
    assert_ne!(
        sheet.modal_group, 0,
        "modal entry must carry non-zero modal_group"
    );
    assert_eq!(sheet.modal_group, sheet.visit as u32 + 1);
    let sheet_visit = sheet.visit;
    ack(&mut engine, &r1);

    // Push a child route `/notes/9` inside the modal sheet, then atomically dismiss the whole
    // modal group in ONE turn (LLP 1212 D3).
    assert_eq!(engine.open("/notes/9").unwrap(), "/notes/9");
    let r_child = engine.take_revision().unwrap().expect("child inside sheet");
    ack(&mut engine, &r_child);
    assert_eq!(engine.dismiss_modal(sheet_visit), Verdict::Accepted);
    let r_dismissed = engine
        .take_revision()
        .unwrap()
        .expect("dismissed modal group revision");
    assert!(
        r_dismissed.entries.iter().all(|e| e.modal_group == 0),
        "atomic dismiss_modal must remove the entire modal group with zero residual modal entries: {:?}",
        r_dismissed.entries
    );
    ack(&mut engine, &r_dismissed);

    // Reset to `/notes/inspect` on compact width: discards prior visits, mints fresh visit ID,
    // and projects ModalOnCompact as Sheet with non-zero modal_group.
    assert_eq!(engine.reset("/notes/inspect"), Verdict::Accepted);
    let r2 = engine.take_revision().unwrap().expect("reset revision");
    let inspector_compact = r2
        .entries
        .iter()
        .find(|e| e.visit > sheet_visit && e.presentation == Presentation::Sheet as u32)
        .expect("ModalOnCompact projects as Sheet at compact width");
    assert_ne!(inspector_compact.modal_group, 0);
    ack(&mut engine, &r2);

    // Resize to regular tablet width (900 >= 600): ModalOnCompact re-projects as Push with modal_group == 0.
    assert_eq!(
        engine.resize(Viewport {
            width: 900.0,
            height: 700.0,
            font: 16.0,
        }),
        Verdict::Accepted
    );
    let r3 = engine
        .take_revision()
        .unwrap()
        .expect("resize reprojection revision");
    let inspector_regular = r3
        .entries
        .iter()
        .find(|e| e.visit == inspector_compact.visit)
        .expect("inspector entry updated on resize");
    assert_eq!(inspector_regular.presentation, Presentation::Push as u32);
    assert_eq!(inspector_regular.modal_group, 0);
    ack(&mut engine, &r3);

    // Static redirect `/n/42` -> `/notes/42` via replace.
    assert_eq!(engine.replace("/n/42"), Verdict::Accepted);
    let r4 = engine
        .take_revision()
        .unwrap()
        .expect("redirected revision");
    assert!(
        r4.utf8
            .windows(b"/notes/42".len())
            .any(|w| w == b"/notes/42"),
        "static redirect must resolve /n/42 to /notes/42"
    );
    ack(&mut engine, &r4);

    // Cold `CoreEngine::open` on a static redirect URL works even with no `notfound` route,
    // and `#fragment` is preserved end-to-end on native turns.
    let mut cold = CoreEngine::new(
        &plan,
        2,
        HostInputs {
            viewport: Viewport {
                width: 390.0,
                height: 844.0,
                font: 16.0,
            },
            platform: Box::new(Measured),
            column: Column::Web,
        },
    )
    .unwrap();
    assert_eq!(cold.open("/n/77#heading").unwrap(), "/notes/77#heading");
    assert_eq!(cold.url(), "/notes/77#heading");
}

#[test]
fn core_engine_enforces_compiled_route_guards_on_cold_open_push_and_sign_out() {
    let src = r#"
routes nav:
  home "/" HomeScreen:
    note "/notes/:id: uint" NoteScreen:
      when signedIn && !locked else redirect login
  login "/login" ?next: string = "" LoginScreen

component App:
  state signedIn = false
  state locked = false
  action signIn:
    signedIn = true
  action lockAccount:
    locked = true
  action openNote:
    nav = push(nav, "/notes/42#sec")
  view:
    column:
      outlet
      button "SignIn" press=signIn testId="signin"
      button "Lock" press=lockAccount testId="lock"
      button "OpenNote" press=openNote testId="open-note"

component HomeScreen:
  view:
    text "Home" testId="home"

component NoteScreen:
  props:
    id: number
  view:
    text `Note ${id}` testId="note-view"

component LoginScreen:
  props:
    next: string
  view:
    text `Login next=${next}` testId="login-view"
"#;

    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    let inputs = || HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(Measured),
        column: Column::Web,
    };

    // 1. Cold open to guarded route while signed out redirects to /login?next=%2Fnotes%2F42%23sec!
    let mut cold = CoreEngine::new(&plan, 1, inputs()).unwrap();
    assert_eq!(
        cold.open("/notes/42#sec").unwrap(),
        "/login?next=%2Fnotes%2F42%23sec"
    );
    assert_eq!(cold.url(), "/login?next=%2Fnotes%2F42%23sec");

    let mut replacement = plan.clone();
    replacement.code_mut().resize(64 * 1024, 0);
    let paged =
        Plan::decode_admitted::<{ exact_plan::table_id::ALL_MASK }>(&replacement.encode()).unwrap();
    let mut updated = CoreEngine::new(paged, 3, inputs()).unwrap();
    assert!(updated.plan().is_code_paged());
    assert_eq!(updated.open("/notes/42#sec").unwrap(), cold.url());
    assert!(!updated.plan().is_code_materialized());

    // 2. Signed-out in-app push redirects to /login; signed-in push mounts /notes/42;
    //    then setting `locked = true` (compound predicate!) reactively evicts to /login!
    let mut engine = CoreEngine::new(&plan, 2, inputs()).unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    let r0 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r0);

    let find = |eng: &mut CoreEngine, id: &str| match eng
        .sync(Question::Find { test_id: id.into() })
        .unwrap()
    {
        Answered::Node(Some(n)) => n,
        other => panic!("missing {id}: {other:?}"),
    };

    // Signed out push -> redirected to /login?next=%2Fnotes%2F42#sec
    let open_btn = find(&mut engine, "open-note");
    assert_eq!(
        engine.post(Event::Press { node: open_btn }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    // LLP 1212.001 D1: protected `#fragment` is percent-encoded inside `?next=`,
    // never leaked onto `/login#sec`.
    assert_eq!(engine.url(), "/login?next=%2Fnotes%2F42%23sec");
    let r1 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r1);

    // Sign in -> now push succeeds to /notes/42#sec!
    let signin_btn = find(&mut engine, "signin");
    assert_eq!(
        engine.post(Event::Press { node: signin_btn }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    if let Some(r) = engine.take_revision().unwrap() {
        ack(&mut engine, &r);
    }
    let open_btn2 = find(&mut engine, "open-note");
    assert_eq!(
        engine.post(Event::Press { node: open_btn2 }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/notes/42#sec");
    let r2 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r2);

    // Compound predicate flips false (`locked = true`) -> reactive eviction to /login!
    let lock_btn = find(&mut engine, "lock");
    assert_eq!(
        engine.post(Event::Press { node: lock_btn }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    // LLP 1212.001 D1: protected `#fragment` is percent-encoded inside `?next=`,
    // never leaked onto `/login#sec`.
    assert_eq!(engine.url(), "/login?next=%2Fnotes%2F42%23sec");
}

#[test]
fn dynamic_back_guard_toggle_publishes_updated_entry_without_route_change() {
    let src = r#"
routes nav back="back"
  home "/"
  visit "/visit/:number"

component App
  state guarded = true
  action openVisit
    nav = push(nav, "/visit/1")
  action clearGuard
    guarded = false
  action armGuard
    guarded = true
  action keep
    nav = back(nav)
  view
    main position="absolute" inset=0
      for entry in stack(nav) key=entry.id
        column position="absolute" inset=0
          if entry.name == "home"
            button "Open" press=openVisit testId="open"
          if entry.name == "visit"
            if entry.id == top(nav).id
              button id=(guarded ? "back" : "inactive-back") press=keep testId="back-btn"
                text "Stay"
              text "Back" id=(guarded ? "label" : "back")
              button "Clear" press=clearGuard testId="clear"
              button "Arm" press=armGuard testId="arm"
"#;

    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    let inputs = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(Measured),
        column: Column::Web,
    };
    let mut engine = CoreEngine::new(&plan, 2, inputs).unwrap();
    engine.select_back_guards().unwrap();
    assert_eq!(engine.open("/visit/1").unwrap(), "/visit/1");
    let r0 = engine.take_revision().unwrap().expect("initial revision");
    let visit_entry = r0
        .entries
        .iter()
        .find(|e| e.back_guarded())
        .expect("guarded visit must publish Entry.back_guarded() == true");
    let visit_id = visit_entry.visit;
    ack(&mut engine, &r0);

    // Clear the guard WITHOUT changing the route: Entry must publish back_guarded() == false!
    let Answered::Node(Some(clear_btn)) = engine
        .sync(Question::Find {
            test_id: "clear".into(),
        })
        .unwrap()
    else {
        panic!("missing clear button");
    };
    assert_eq!(
        engine.post(Event::Press { node: clear_btn }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine
        .take_revision()
        .unwrap()
        .expect("cleared guard revision");
    let updated = r1
        .entries
        .iter()
        .find(|e| e.visit == visit_id)
        .expect("updated entry published when backGuarded changes without route change");
    assert!(
        !updated.back_guarded(),
        "a matching id without a press handler must not block interactive dismissal"
    );
    ack(&mut engine, &r1);

    // Re-arm the guard WITHOUT changing the route: Entry must publish back_guarded() == true!
    let Answered::Node(Some(arm_btn)) = engine
        .sync(Question::Find {
            test_id: "arm".into(),
        })
        .unwrap()
    else {
        panic!("missing arm button");
    };
    assert_eq!(engine.post(Event::Press { node: arm_btn }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let r2 = engine
        .take_revision()
        .unwrap()
        .expect("re-armed guard revision");
    let rearmed = r2
        .entries
        .iter()
        .find(|e| e.visit == visit_id)
        .expect("re-armed entry published");
    assert!(
        rearmed.back_guarded(),
        "re-arming guard id must immediately set Entry.back_guarded()"
    );
}

#[cfg(exact_native)]
#[test]
fn navigation_back_guard_runs_without_modal_dialogs() {
    let src = r#"
routes nav
  home "/"
    detail "/detail"

component App
  state intercepted = 0
  action openDetail
    nav = push(nav, "/detail")
  action guardBack
    intercepted = intercepted + 1
  view
    main navigationBack="back" position="absolute" inset=0
      for entry in stack(nav) key=entry.id
        column navigationKey=`${entry.id}` position="absolute" inset=0
          if entry.name == "home"
            button "Open" press=openDetail testId="open"
          if entry.name == "detail"
            button id="back" press=guardBack testId="back-btn"
              text `${intercepted}`
"#;
    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    assert!(!exact_core_engine::dialog_commands_required(&plan));
    assert!(exact_core_engine::back_guards_required(&plan));

    let make_engine = || {
        let inputs = HostInputs {
            viewport: Viewport {
                width: 390.0,
                height: 844.0,
                font: 16.0,
            },
            platform: Box::new(Measured),
            column: Column::Web,
        };
        CoreEngine::new(&plan, 3, inputs).unwrap()
    };

    // Path 1: combined native carrier (`select_dialog_commands`) with zero modal dialogs.
    {
        let mut engine = make_engine();
        assert!(!engine.select_dialog_commands().unwrap());
        assert_eq!(engine.open("/detail").unwrap(), "/detail");
        let r0 = engine.take_revision().unwrap().expect("initial revision");
        assert!(
            r0.entries.iter().any(|e| e.back_guarded()),
            "navigationBack without dialogs must publish Entry.back_guarded()"
        );
        ack(&mut engine, &r0);

        assert_eq!(engine.post(Event::Back), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(
            engine.url(),
            "/detail",
            "Event::Back must invoke the navigationBack guard instead of popping"
        );
        let last = engine.turns(0).pop().unwrap();
        assert!(
            last.writes
                .iter()
                .any(|w| w.slot == "intercepted" && w.value == "1"),
            "navigationBack guard action must commit: {:?}",
            last.writes
        );
    }

    // Path 2: standalone `select_back_guards` without `select_dialog_commands`.
    {
        let mut engine = make_engine();
        engine.select_back_guards().unwrap();
        assert_eq!(engine.open("/detail").unwrap(), "/detail");
        let r0 = engine.take_revision().unwrap().expect("initial revision");
        assert!(r0.entries.iter().any(|e| e.back_guarded()));
        ack(&mut engine, &r0);

        assert_eq!(engine.post(Event::Back), Verdict::Queued);
        assert_eq!(engine.run(), Verdict::Accepted);
        assert_eq!(
            engine.url(),
            "/detail",
            "select_back_guards must dispatch Event::Back to the navigationBack guard"
        );
        let last = engine.turns(0).pop().unwrap();
        assert!(
            last.writes
                .iter()
                .any(|w| w.slot == "intercepted" && w.value == "1"),
            "navigationBack guard action must commit under select_back_guards: {:?}",
            last.writes
        );
    }
}

#[test]
fn visit_owned_route_resources_typed_path_queries_and_route_navigation() {
    let src = r#"
routes nav:
  notes "/" NotesList:
    note "/notes/:id: uint" ?edit: bool = false NoteDetail

type Note = {
  id: number,
  title: string,
}

source oneNote(id: number) -> Note:
  url "https://notes.example/notes/{id}"

component App:
  view:
    main navigationKey=`${top(nav).id}` position="absolute" inset=0:
      outlet

component NotesList:
  props:
    visitId: string
  action openOne:
    nav = push(nav, path("note", 1, edit=false))
  view:
    column navigationKey=visitId position="absolute" inset=0:
      button press=openOne testId="open-1":
        text "Open 1"

component NoteDetail:
  props:
    id: number
    edit: bool
    visitId: string
  state draft = ""
  resource detail = oneNote(id) as shape Note else empty()
  action setDraft(v: string):
    draft = v
  action pushTwo:
    nav = push(nav, path("note", 2, edit=true))
  action replaceThree:
    nav = replace(nav, path("note", 3, edit=false))
  action goBack:
    nav = back(nav)
  view:
    column navigationKey=visitId position="absolute" inset=0:
      text detail.title testId=`note-title-${visitId}`
      text draft testId=`note-draft-${visitId}`
      text (edit ? "editing" : "viewing") testId=`note-mode-${visitId}`
      button press=setDraft("Draft 1") testId=`type-draft-${visitId}`:
        text "Type"
      button press=pushTwo testId=`push-2-${visitId}`:
        text "Push 2"
      button press=replaceThree testId=`replace-3-${visitId}`:
        text "Replace 3"
      button press=goBack testId=`back-${visitId}`:
        text "Back"
"#;

    // Negative compile-time checks: unknown query name, wrong query type, and child state in route resource.
    let bad_query_name = src.replace("edit=false", "bogus=true");
    let err = contract::compile(&bad_query_name).unwrap_err();
    assert!(
        err.to_string().contains("bogus") || err.to_string().contains("route-query-unknown"),
        "expected unknown query refusal, got: {err}"
    );
    let bad_query_type = src.replace("edit=true", "edit=123");
    let err = contract::compile(&bad_query_type).unwrap_err();
    assert!(
        err.to_string().contains("edit") || err.to_string().contains("Bool"),
        "expected mistyped query refusal, got: {err}"
    );
    let bad_state_in_res = src.replace(
        "resource detail = oneNote(id) as shape Note else empty()",
        "state localId = 1\n  resource detail = oneNote(localId) as shape Note else empty()",
    );
    let err = contract::compile(&bad_state_in_res).unwrap_err();
    assert!(
        err.to_string().contains("localId") || err.to_string().contains("route-resource-state"),
        "expected route resource state refusal, got: {err}"
    );

    let subsection =
        src.replace(
            "  resource detail = oneNote(id) as shape Note else empty()\n",
            "",
        )
        .replace(
            "text detail.title testId=`note-title-${visitId}`",
            "NoteSection(item=id, visit=visitId)",
        ) + r#"
component NoteSection:
  props:
    item: number
    visit: string
  resource detail = oneNote(item) as shape Note else empty()
  view:
    text detail.title testId=`note-title-${visit}`
"#;
    let use_site = "NoteSection(item=id, visit=visitId)";
    let resource = "resource detail = oneNote(item) as shape Note else empty()";
    for (bad, finding) in [
        (
            subsection.replace(use_site, &format!("if edit:\n        {use_site}")),
            "syntax-child-request-place",
        ),
        (
            subsection.replace(
                use_site,
                &format!("for row in [1, 2] key=row:\n        {use_site}"),
            ),
            "syntax-child-request-place",
        ),
        (
            subsection.replace(resource, &format!("{resource} keep")),
            "syntax-child-request-place",
        ),
        (
            subsection
                .replace(
                    resource,
                    "resource detail = oneNote(k) for k in [1, 2] key=k as shape Note",
                )
                .replace("text detail.title", "text \"A note\""),
            "syntax-child-request-place",
        ),
        (
            subsection.replace(
                resource,
                &format!("mutation saved as shape Note\n  {resource}"),
            ),
            "syntax-child-request-place",
        ),
        (
            subsection
                .replace("state draft", "state selection = 7\n  state draft")
                .replace("NoteSection(item=id", "NoteSection(item=selection"),
            "syntax-child-request-state",
        ),
    ] {
        assert_eq!(contract::compile(&bad).unwrap_err().id, finding);
    }
    for app in [src, subsection.as_str()] {
        exercise_visits(app);
    }
    let siblings = subsection.replace(
        use_site,
        &format!("{use_site}\n      NoteSection(item=(id + 1), visit=`${{visitId}}-next`)"),
    );
    let mut engine = visit_engine(&siblings);
    engine.open("/notes/4").unwrap();
    let mut urls: Vec<_> = engine
        .take_work()
        .into_iter()
        .map(|work| work.url)
        .collect();
    urls.sort();
    assert_eq!(
        urls,
        [
            "https://notes.example/notes/4",
            "https://notes.example/notes/5"
        ]
    );
}

fn visit_engine(src: &str) -> CoreEngine {
    let plan = Plan::decode(&contract::compile(src).expect("compile").encode()).unwrap();
    let inputs = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(Measured),
        column: Column::Web,
    };
    CoreEngine::new(&plan, 1, inputs).unwrap()
}

fn exercise_visits(src: &str) {
    use exact_engine_api::Reply;

    let mut engine = visit_engine(src);
    assert_eq!(engine.open("/").unwrap(), "/");
    let r0 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r0);
    assert!(engine.take_work().is_empty());

    let find = |eng: &mut CoreEngine, id: &str| match eng
        .sync(Question::Find { test_id: id.into() })
        .unwrap()
    {
        Answered::Node(Some(n)) => n,
        other => panic!("missing {id}: {other:?}"),
    };
    let text_of = |eng: &mut CoreEngine, id: &str| {
        let node = find(eng, id);
        match eng.sync(Question::Text { node }).unwrap() {
            Answered::Texts(ts) => ts.join(""),
            other => panic!("unexpected text for {id}: {other:?}"),
        }
    };

    // 1. Direct route component navigation: push /notes/1?edit=false
    let open1 = find(&mut engine, "open-1");
    assert_eq!(engine.post(Event::Press { node: open1 }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert!(engine.url().starts_with("/notes/1"), "url={}", engine.url());
    let work1 = engine.take_work();
    assert_eq!(work1.len(), 1, "expected 1 request for note 1: {work1:?}");
    assert_eq!(work1[0].url, "https://notes.example/notes/1");
    let r1 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r1);

    // Reply for Visit 1 (note 1)
    assert_eq!(
        engine.deliver(
            &work1[0].capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: br#"{"id":1,"title":"First Note"}"#.to_vec(),
            }
        ),
        Verdict::Accepted
    );
    let r2 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r2);
    assert_eq!(text_of(&mut engine, "note-title-1"), "First Note");
    assert_eq!(text_of(&mut engine, "note-mode-1"), "viewing");

    // Type visit-owned draft into Visit 1
    let type1 = find(&mut engine, "type-draft-1");
    assert_eq!(engine.post(Event::Press { node: type1 }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let r3 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r3);
    assert_eq!(text_of(&mut engine, "note-draft-1"), "Draft 1");

    // 2. Push Visit 2 (/notes/2?edit=true) from inside NoteDetail!
    let push2 = find(&mut engine, "push-2-1");
    assert_eq!(engine.post(Event::Press { node: push2 }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/notes/2?edit=true");
    let work2 = engine.take_work();
    assert_eq!(work2.len(), 1, "expected 1 request for note 2: {work2:?}");
    assert_eq!(work2[0].url, "https://notes.example/notes/2");
    let r4 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r4);

    // Reply for Visit 2 -> Visit 2 has independent title, edit=true, and empty draft!
    assert_eq!(
        engine.deliver(
            &work2[0].capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: br#"{"id":2,"title":"Second Note"}"#.to_vec(),
            }
        ),
        Verdict::Accepted
    );
    let r5 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r5);
    assert_eq!(text_of(&mut engine, "note-title-2"), "Second Note");
    assert_eq!(text_of(&mut engine, "note-mode-2"), "editing");
    assert_eq!(text_of(&mut engine, "note-draft-2"), "");
    // Visit 1 is STILL on the stack underneath with its own title and draft intact!
    assert_eq!(text_of(&mut engine, "note-title-1"), "First Note");
    assert_eq!(text_of(&mut engine, "note-draft-1"), "Draft 1");

    // 3. Back pops Visit 2; Visit 1 remains intact without refetching!
    let back2 = find(&mut engine, "back-2");
    assert_eq!(engine.post(Event::Press { node: back2 }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert!(engine.url().starts_with("/notes/1"));
    assert!(engine.take_work().is_empty(), "Visit 1 must stay cached");
    let r6 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r6);
    assert_eq!(text_of(&mut engine, "note-title-1"), "First Note");
    assert_eq!(text_of(&mut engine, "note-draft-1"), "Draft 1");

    // 4. Cross-entity replace from Visit 1 (/notes/1) to /notes/3 retires Visit 1's draft & fetches note 3!
    let rep3 = find(&mut engine, "replace-3-1");
    assert_eq!(engine.post(Event::Press { node: rep3 }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert!(engine.url().starts_with("/notes/3"));
    let work3 = engine.take_work();
    assert_eq!(work3.len(), 1, "expected 1 request for note 3: {work3:?}");
    assert_eq!(work3[0].url, "https://notes.example/notes/3");
    let r7 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r7);
    // New Visit 3 has fresh empty draft (Visit 1's "Draft 1" was retired)!
    assert_eq!(text_of(&mut engine, "note-draft-3"), "");

    let back = find(&mut engine, "back-3");
    assert_eq!(engine.post(Event::Press { node: back }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    assert_eq!(engine.url(), "/");
    assert_eq!(
        engine.deliver(
            &work3[0].capability,
            Reply::Response {
                status: 200,
                headers: vec![],
                body: br#"{"id":3,"title":"Retired"}"#.to_vec(),
            }
        ),
        Verdict::Cancelled
    );
}

#[test]
fn modal_container_bounds_lay_out_sheet_subtree_at_sheet_size_without_shrinking_document() {
    let src = r#"
routes nav
  home "/" Home
    edit "/edit" modal detents="92%,large" EditPlan
      step2 "/edit/step2" StepTwo
  notfound NotFound

component App
  action openEdit
    nav = push(nav, "/edit")
  view
    column width="100%" height="100%"
      button "Open Edit" press=openEdit testId="open-edit"
      outlet

component Home
  view
    column width="100%" testId="home-root"
      text "Home Screen"

component EditPlan
  action nextStep
    nav = push(nav, "/edit/step2")
  view
    column width="100%" height="100%" testId="sheet-root"
      row width="100%" justify-content="space-between" testId="sheet-bar"
        text "This Week" testId="sheet-title"
        button "Done" press=nextStep testId="sheet-done"

component StepTwo
  view
    column width="100%" height="100%" testId="step2-root"
      text "Step Two"

component NotFound
  view
    text "404"
"#;

    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    // Unfolded Duo / regular-width viewport: 951x669.
    let inputs = HostInputs {
        viewport: Viewport {
            width: 951.0,
            height: 669.0,
            font: 16.0,
        },
        platform: Box::new(Measured),
        column: Column::Web,
    };
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    let r0 = engine.take_revision().unwrap().expect("initial revision");
    ack(&mut engine, &r0);

    let find = |eng: &mut CoreEngine, id: &str| match eng
        .sync(Question::Find { test_id: id.into() })
        .unwrap()
    {
        Answered::Node(Some(n)) => n,
        other => panic!("expected node for {id:?}, got {other:?}"),
    };

    // Open modal sheet `/edit`.
    let open_btn = find(&mut engine, "open-edit");
    assert_eq!(
        engine.post(Event::Press { node: open_btn }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine
        .take_revision()
        .unwrap()
        .expect("modal open revision");
    let sheet_entry = r1
        .entries
        .iter()
        .find(|e| e.modal_group != 0)
        .copied()
        .expect("modal sheet entry");
    let modal_group = sheet_entry.modal_group;
    let sheet_root_id = find(&mut engine, "sheet-root");
    let sheet_done_id = find(&mut engine, "sheet-done");
    let home_root_id = find(&mut engine, "home-root");
    let find_node = |rev: &exact_engine_api::Revision, id: u32| {
        rev.nodes.iter().find(|n| n.node == id).copied()
    };
    let before_sheet = find_node(&r1, sheet_root_id).expect("sheet root in r1");
    assert_eq!(
        before_sheet.width, 951.0,
        "before sheet container reports bounds, modal lays out at full viewport width"
    );
    ack(&mut engine, &r1);

    // Host reports UIKit .pageSheet container bounds: 653x385.
    assert_eq!(
        engine.set_modal_container_bounds(modal_group, 653.0, 385.0),
        Verdict::Accepted
    );
    let r2 = engine
        .take_revision()
        .unwrap()
        .expect("modal bounds revision");
    let after_sheet = find_node(&r2, sheet_root_id).expect("sheet root updated in r2");
    assert_eq!(after_sheet.width, 653.0);
    assert_eq!(after_sheet.height, 385.0);
    let after_done = find_node(&r2, sheet_done_id).expect("trailing button updated in r2");
    assert!(
        after_done.x + after_done.width <= 653.5,
        "trailing control must fit inside 653pt sheet width, got x={} w={}",
        after_done.x,
        after_done.width
    );
    // Underlying document viewport / home route must remain untouched (P1: no full-viewport resize).
    assert!(
        find_node(&r2, home_root_id).is_none(),
        "setting modal sheet bounds must not relayout the underlying home route"
    );
    ack(&mut engine, &r2);

    // P1: repeating the same modal bounds is a no-op (Verdict::Idle, no revision).
    assert_eq!(
        engine.set_modal_container_bounds(modal_group, 653.0, 385.0),
        Verdict::Idle
    );
    assert!(engine.take_revision().unwrap().is_none());

    // Detent drag updates live container height (653x615) and relayouts modal subtree.
    assert_eq!(
        engine.set_modal_container_bounds(modal_group, 653.0, 615.0),
        Verdict::Accepted
    );
    let r3 = engine
        .take_revision()
        .unwrap()
        .expect("detent drag revision");
    let dragged_sheet = find_node(&r3, sheet_root_id).expect("sheet root updated on detent drag");
    assert_eq!(dragged_sheet.width, 653.0);
    assert_eq!(dragged_sheet.height, 615.0);
    ack(&mut engine, &r3);

    // Pushing a second route inside the same modal group inherits the group's sheet bounds
    // immediately inside the navigation settlement turn (no second layout pass).
    assert_eq!(
        engine.post(Event::Press {
            node: sheet_done_id
        }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let r4 = engine
        .take_revision()
        .unwrap()
        .expect("step2 push revision");
    let step2_id = find(&mut engine, "step2-root");
    let step2_node = find_node(&r4, step2_id).expect("step2 root in r4");
    assert_eq!(step2_node.width, 653.0);
    assert_eq!(step2_node.height, 615.0);
    ack(&mut engine, &r4);

    // Invalid or unrepresentable bounds are refused (P13).
    assert_eq!(
        engine.set_modal_container_bounds(modal_group, -10.0, 385.0),
        Verdict::AppRefused
    );
    assert_eq!(
        engine.set_modal_container_bounds(modal_group, 0.001, 385.0),
        Verdict::AppRefused
    );
    assert_eq!(
        engine.set_modal_container_bounds(modal_group, f32::MAX, 385.0),
        Verdict::AppRefused
    );

    // Ordering behind earlier posted input: posting DismissModal without running first,
    // then calling set_modal_container_bounds must drain the dismiss first and become Idle.
    assert_eq!(
        engine.post(Event::DismissModal {
            modal_root_visit: sheet_entry.visit
        }),
        Verdict::Queued
    );
    assert_eq!(
        engine.set_modal_container_bounds(modal_group, 500.0, 300.0),
        Verdict::Idle,
        "modal resize must drain earlier posted dismiss before applying bounds"
    );
    let r5 = engine.take_revision().unwrap().expect("dismiss revision");
    assert!(r5.entries.iter().all(|e| e.modal_group == 0));
    ack(&mut engine, &r5);
    assert_eq!(
        engine.set_modal_container_bounds(modal_group, 0.0, 0.0),
        Verdict::Idle,
        "dismissing the modal group must prune its stored container bounds"
    );
}

#[test]
fn fit_content_detent_keeps_intrinsic_height_and_modal_on_compact_restores_styles_on_widen() {
    let src = r#"
routes nav
  home "/" Home
    fit "/fit" modal detents="fit-content,large" FitSheet
    inspector "/inspect" modal-on-compact Inspector
  notfound NotFound

component App
  action openFit
    nav = push(nav, "/fit")
  action openInspector
    nav = push(nav, "/inspect")
  view
    column width="100%" height="100%"
      button "Open Fit" press=openFit testId="open-fit"
      button "Open Inspector" press=openInspector testId="open-inspect"
      outlet

component Home
  view
    text "Home"

component FitSheet
  view
    column width="100%" testId="fit-root"
      view width="100%" height=140
        text "Compact content"

component Inspector
  view
    column width="100%" height="100%" testId="inspect-root"
      text "Inspector"

component NotFound
  view
    text "404"
"#;
    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    let inputs = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(Measured),
        column: Column::Web,
    };
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    let r0 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r0);

    let find = |eng: &mut CoreEngine, id: &str| match eng
        .sync(Question::Find { test_id: id.into() })
        .unwrap()
    {
        Answered::Node(Some(n)) => n,
        other => panic!("expected node for {id:?}, got {other:?}"),
    };
    let find_node = |rev: &exact_engine_api::Revision, id: u32| {
        rev.nodes.iter().find(|n| n.node == id).copied()
    };

    // 1. Fit-content sheet: reporting large container bounds (320x700) constrains width to 320
    //    but leaves intrinsic content height (~140) intact so fit-content detent never locks to 700.
    let fit_btn = find(&mut engine, "open-fit");
    assert_eq!(engine.post(Event::Press { node: fit_btn }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine.take_revision().unwrap().unwrap();
    let fit_entry = r1
        .entries
        .iter()
        .find(|e| e.modal_group != 0)
        .copied()
        .unwrap();
    let fit_root = find(&mut engine, "fit-root");
    ack(&mut engine, &r1);

    assert_eq!(
        engine.set_modal_container_bounds(fit_entry.modal_group, 320.0, 700.0),
        Verdict::Accepted
    );
    let r2 = engine.take_revision().unwrap().unwrap();
    let fit_node = find_node(&r2, fit_root).expect("fit root updated");
    assert_eq!(fit_node.width, 320.0);
    assert!(
        fit_node.height < 200.0,
        "fit-content sheet must retain intrinsic content height (~140), not large container height 700; got {}",
        fit_node.height
    );
    ack(&mut engine, &r2);
    assert_eq!(engine.dismiss_modal(fit_entry.visit), Verdict::Accepted);
    let r3 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r3);

    // 2. ModalOnCompact: sheet at compact width (390) accepts modal bounds (360x420); widening
    //    to regular tablet width (900 >= 600) re-projects to Push and restores full 900pt width.
    let insp_btn = find(&mut engine, "open-inspect");
    assert_eq!(
        engine.post(Event::Press { node: insp_btn }),
        Verdict::Queued
    );
    assert_eq!(engine.run(), Verdict::Accepted);
    let r4 = engine.take_revision().unwrap().unwrap();
    let insp_entry = r4
        .entries
        .iter()
        .find(|e| e.modal_group != 0)
        .copied()
        .unwrap();
    let insp_root = find(&mut engine, "inspect-root");
    ack(&mut engine, &r4);

    assert_eq!(
        engine.set_modal_container_bounds(insp_entry.modal_group, 360.0, 420.0),
        Verdict::Accepted
    );
    let r5 = engine.take_revision().unwrap().unwrap();
    let insp_sheet = find_node(&r5, insp_root).expect("inspector at sheet bounds");
    assert_eq!(insp_sheet.width, 360.0);
    assert_eq!(insp_sheet.height, 420.0);
    ack(&mut engine, &r5);

    assert_eq!(
        engine.resize(Viewport {
            width: 900.0,
            height: 700.0,
            font: 16.0,
        }),
        Verdict::Accepted
    );
    let r6 = engine.take_revision().unwrap().unwrap();
    assert!(r6.entries.iter().all(|e| e.modal_group == 0));
    let insp_push = find_node(&r6, insp_root).expect("inspector restored at regular width");
    assert_eq!(
        insp_push.width, 900.0,
        "ModalOnCompact widening to Push must restore full width instead of keeping 360pt sheet width"
    );
    ack(&mut engine, &r6);
}

#[test]
fn sheet_bounds_survive_reactive_root_style_update_and_restore_vertical_style_in_split_column() {
    let src = r#"
routes nav
  inbox "/" split Inbox width=280 minWidth=600 empty=Empty
    item "/item" Item
    inspector "/inspect" modal-on-compact Inspector
  notfound NotFound

component App
  action openInspector
    nav = push(nav, "/inspect")
  view
    column width="100%" height="100%"
      button "Open" press=openInspector testId="open-insp"
      outlet

component Inbox
  view
    column width="100%" height="100%"
      text "Inbox"

component Item
  view
    text "Item"

component Empty
  view
    text "Empty"

component Inspector
  state wide = false
  action toggle
    wide = !wide
  view
    column width=(wide ? "95%" : "100%") height=(wide ? "90%" : "100%") testId="insp-root"
      button "Toggle" press=toggle testId="insp-toggle"

component NotFound
  view
    text "404"
"#;
    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    let inputs = HostInputs {
        viewport: Viewport {
            width: 390.0,
            height: 844.0,
            font: 16.0,
        },
        platform: Box::new(Measured),
        column: Column::Web,
    };
    let mut engine = CoreEngine::new(&plan, 1, inputs).unwrap();
    assert_eq!(engine.open("/").unwrap(), "/");
    let r0 = engine.take_revision().unwrap().unwrap();
    ack(&mut engine, &r0);

    let find = |eng: &mut CoreEngine, id: &str| match eng
        .sync(Question::Find { test_id: id.into() })
        .unwrap()
    {
        Answered::Node(Some(n)) => n,
        other => panic!("expected node for {id:?}, got {other:?}"),
    };
    let find_node = |rev: &exact_engine_api::Revision, id: u32| {
        rev.nodes.iter().find(|n| n.node == id).copied()
    };

    let open = find(&mut engine, "open-insp");
    assert_eq!(engine.post(Event::Press { node: open }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    let r1 = engine.take_revision().unwrap().unwrap();
    let entry = r1
        .entries
        .iter()
        .find(|e| e.modal_group != 0)
        .copied()
        .unwrap();
    let insp_root = find(&mut engine, "insp-root");
    ack(&mut engine, &r1);

    // Apply compact sheet bounds (350x400).
    assert_eq!(
        engine.set_modal_container_bounds(entry.modal_group, 350.0, 400.0),
        Verdict::Accepted
    );
    let r2 = engine.take_revision().unwrap().unwrap();
    let n2 = find_node(&r2, insp_root).unwrap();
    assert_eq!((n2.width, n2.height), (350.0, 400.0));
    ack(&mut engine, &r2);

    // Reactive state update writes bound width/height on the keyed route root:
    // sheet override must stay in force (350x400), not revert to 95%/90% of 390x844!
    let toggle = find(&mut engine, "insp-toggle");
    assert_eq!(engine.post(Event::Press { node: toggle }), Verdict::Queued);
    assert_eq!(engine.run(), Verdict::Accepted);
    if let Some(r3) = engine.take_revision().unwrap() {
        if let Some(n3) = find_node(&r3, insp_root) {
            assert_eq!(
                (n3.width, n3.height),
                (350.0, 400.0),
                "reactive root style update must not clobber sheet bounds"
            );
        }
        ack(&mut engine, &r3);
    }

    // Widen to 900x700 so modal-on-compact transitions directly from sheet (350x400) to
    // split column 1 (width = 900 - 280 = 620, height restored from latest authored 90% = 630, NOT stuck at 400!).
    assert_eq!(
        engine.resize(Viewport {
            width: 900.0,
            height: 700.0,
            font: 16.0,
        }),
        Verdict::Accepted
    );
    let r4 = engine.take_revision().unwrap().unwrap();
    let n4 = find_node(&r4, insp_root).expect("inspector laid out in split column 1");
    assert_eq!(n4.width, 620.0);
    assert!(
        n4.height > 550.0,
        "sheet -> split-column transition must restore vertical style instead of keeping 400pt sheet height; got {}",
        n4.height
    );
    ack(&mut engine, &r4);
}

#[test]
fn adaptive_split_resize_updates_live_snapshot_coverage_and_shown_input_eligibility() {
    let src = r#"
routes nav
  folders "/" split width=260 minWidth=600 FoldersList
    folder "/folders/:fid" NotesList

component App
  view
    column width="100%" height="100%"
      outlet

component FoldersList
  state clicks = 0
  action pick
    clicks = clicks + 1
  view
    column width="100%" height="100%"
      button "Pick" press=pick testId="col0-btn"
      text `${clicks}` testId="col0-clicks"

component NotesList
  props
    fid: string
  view
    column width="100%" height="100%"
      text `Folder ${fid}` testId="col1-title"
"#;
    let plan = Plan::decode(&contract::compile(src).unwrap().encode()).unwrap();
    let mut engine = CoreEngine::new(
        &plan,
        1,
        HostInputs {
            viewport: Viewport {
                width: 390.0,
                height: 800.0,
                font: 16.0,
            },
            platform: Box::new(Measured),
            column: Column::Web,
        },
    )
    .unwrap();
    assert_eq!(engine.open("/folders/1").unwrap(), "/folders/1");
    let r0 = engine
        .take_revision()
        .unwrap()
        .expect("initial compact revision");
    let mut live = exact_scene::Snapshot::default();
    live.apply(&r0).unwrap();
    ack(&mut engine, &r0);

    let Answered::Node(Some(col0_btn)) = engine
        .sync(Question::Find {
            test_id: "col0-btn".into(),
        })
        .unwrap()
    else {
        panic!("missing col0-btn");
    };
    let gen = live.item(col0_btn).unwrap().node.generation;
    assert!(live.inert(col0_btn), "compact width covers column 0");
    assert!(!live.takes_input(col0_btn));

    // Widen across minWidth=600: delta updates column 1 without changing order/node/outlet.
    assert_eq!(
        engine.resize(Viewport {
            width: 800.0,
            height: 800.0,
            font: 16.0,
        }),
        Verdict::Accepted
    );
    let r1 = engine
        .take_revision()
        .unwrap()
        .expect("widened split delta");
    assert_eq!(r1.header.whole, 0, "resize emits a delta revision");
    live.apply(&r1).unwrap();
    ack(&mut engine, &r1);
    assert!(
        !live.inert(col0_btn) && live.takes_input(col0_btn),
        "column 0 button must uncover after split widen delta"
    );
    assert_eq!(
        engine.post(Event::Shown {
            revision: r1.header.revision,
            generation: gen,
            input: Box::new(Event::Press { node: col0_btn }),
        }),
        Verdict::Queued
    );
    assert_eq!(
        engine.run(),
        Verdict::Accepted,
        "shown press in uncovered column 0 must be accepted"
    );
    if let Some(r_click) = engine.take_revision().unwrap() {
        live.apply(&r_click).unwrap();
        ack(&mut engine, &r_click);
    }

    // Collapse back to compact 390px: column 0 must become covered again.
    assert_eq!(
        engine.resize(Viewport {
            width: 390.0,
            height: 800.0,
            font: 16.0,
        }),
        Verdict::Accepted
    );
    let r2 = engine
        .take_revision()
        .unwrap()
        .expect("collapsed split delta");
    live.apply(&r2).unwrap();
    ack(&mut engine, &r2);
    assert!(
        live.inert(col0_btn) && !live.takes_input(col0_btn),
        "column 0 button must re-cover after split collapse delta"
    );
    assert_eq!(
        engine.post(Event::Shown {
            revision: r2.header.revision,
            generation: gen,
            input: Box::new(Event::Press { node: col0_btn }),
        }),
        Verdict::Queued
    );
    assert_eq!(
        engine.run(),
        Verdict::Dropped,
        "shown press in covered column 0 after collapse must be dropped"
    );
}
