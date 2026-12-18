//! Queued input belongs to the visit and account that displayed its controls.
use super::*;
use exact_secrets::OAuthMemoryStore;
use origin::tests::{page, target, wait_for, Pages};
use std::sync::Mutex;

#[test]
fn seeded_https_account_rejects_another_profile_without_swallowing_a_refresh() {
    let reply = |status, body: &str| {
        profile(
            Reply::Response {
                status,
                headers: Vec::new(),
                body: body.as_bytes().to_vec(),
            },
            "first",
        )
    };
    assert!(matches!(
        reply(401, ""),
        Reply::Response { status: 401, .. }
    ));
    assert!(matches!(
        reply(200, r#"{"subject":"first"}"#),
        Reply::Response { status: 200, .. }
    ));
    for body in [
        r#"{"subject":"other"}"#,
        r#"{"subject":"first","subject":"other"}"#,
        "{}",
        "",
    ] {
        assert!(matches!(reply(200, body), Reply::Failed { .. }));
    }
}

#[test]
fn seeded_account_open_observes_close_and_latest_size() {
    let (send, events) = mpsc::channel();
    send.send(Action::End).unwrap();
    assert!(open_at_size::<()>(&events, || panic!("opened after close"))
        .unwrap()
        .is_none());

    send.send(Action::Size(540, 480)).unwrap();
    let result = open_at_size(&events, || {
        send.send(Action::End).unwrap();
        Ok(())
    });
    assert!(result.unwrap().is_none());

    send.send(Action::Wake).unwrap();
    send.send(Action::Size(540, 480)).unwrap();
    let result = open_at_size(&events, || {
        send.send(Action::Size(620, 440)).unwrap();
        Ok(())
    });
    assert_eq!(result.unwrap(), Some(((), (620, 440))));

    send.send(Action::Size(540, 480)).unwrap();
    assert_eq!(
        open_at_size::<()>(&events, || Err("unavailable".into())),
        Err("unavailable".into())
    );
}

fn north(url: &str) -> Result<String, AuthError> {
    let provider = ureq::Agent::config_builder()
        .max_redirects(0)
        .max_redirects_will_error(false)
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(5)))
        .build()
        .new_agent();
    let reply = provider.get(url).query("account", "north").call().unwrap();
    Ok(reply.headers()["Location"].to_str().unwrap().to_owned())
}

fn signed_in(
    source: &str,
    check: impl FnOnce(&Sender<Action>, &mut Pages, Frame, u64, &SharedStore<OAuthMemoryStore>),
) {
    session(
        source,
        #[cfg(feature = "script")]
        None,
        check,
    )
}

fn session(
    source: &str,
    #[cfg(feature = "script")] script: Option<&str>,
    check: impl FnOnce(&Sender<Action>, &mut Pages, Frame, u64, &SharedStore<OAuthMemoryStore>),
) {
    let fixture::Notebook {
        config,
        provider: _provider,
        data: _data,
    } = fixture::notebook(source).unwrap();
    let (channels, mut pages) = origin::tests::channels(
        Default::default(),
        #[cfg(feature = "commands")]
        true,
    );
    let input = channels.input.clone();
    let (started, active) = mpsc::channel();
    let (allow, waiting) = mpsc::channel();
    let waiting = Mutex::new(waiting);
    let authorize: Authorize = Arc::new(move |url| {
        started.send(()).unwrap();
        waiting
            .lock()
            .unwrap()
            .recv_timeout(Duration::from_secs(8))
            .unwrap();
        north(url)
    });
    let store = Arc::new(SharedStore::new(OAuthMemoryStore::new()));
    #[cfg(feature = "script")]
    let program = script.map(|source| {
        use exact_plan::collection::{Admission, CollectionPlan};
        let plan =
            CollectionPlan::decode_with_account(&config.envelope, Admission::Open, config.read)
                .unwrap()
                .into_plan();
        let module = exact_js_ibex_compile::compile_module("app.ts", source)
            .unwrap()
            .bytes;
        (plan, module)
    });
    let worker_store = store.clone();
    let handle = std::thread::spawn(move || {
        let font = text::Font {
            row: 20.,
            round: true,
            description: "Sans 12".into(),
        };
        let (store, size) = open_at_size(&channels.events, || Ok(worker_store))?.unwrap();
        #[cfg(feature = "script")]
        let calls = program
            .map(|(plan, module)| Calls::open(plan, module))
            .transpose()?;
        run(
            config,
            &store,
            authorize,
            font,
            channels,
            size,
            false,
            #[cfg(feature = "script")]
            calls,
        )
    });
    let send = |action| input.send(action).unwrap();
    send(Action::Wake);
    send(Action::Size(540, 480));
    let initial = page(&mut pages);
    let sign_in = target(&initial, "Sign in").unwrap();
    send(Action::Presented(initial.receipt.id));
    send(Action::Press(sign_in));
    active.recv_timeout(Duration::from_secs(8)).unwrap();
    send(Action::Size(530, 470));
    let held = page(&mut pages);
    assert!(target(&held, "Cancel sign in").is_some());
    assert!(target(&held, "Sign in").is_none());
    send(Action::Press(sign_in));
    allow.send(()).unwrap();

    let blank = page(&mut pages);
    assert!(matches!(blank.screen, Screen::Waiting));
    assert!(blank.controls.is_empty());
    assert!(blank.background.is_none());
    assert!(held.screen.expired());
    let next = page(&mut pages);
    let field = target(&next, "New note").expect("first account screen has its rows");
    assert_ne!(field.visit, sign_in.visit);
    send(Action::Presented(held.receipt.id));
    send(Action::Presented(next.receipt.id));
    #[cfg(feature = "script")]
    if script.is_some() {
        allow.send(()).unwrap();
    }
    check(&input, &mut pages, next, sign_in.visit, &store);
    send(Action::End);
    handle.join().unwrap().unwrap();
}

#[test]
fn seeded_submit_only_writes_the_current_account_field() {
    let source = fixture::NOTES.replace("input=typeDraft", "input=typeDraft submit=add");
    signed_in(&source, |input, pages, list, retired, _| {
        let field = target(&list, "New note").unwrap();
        let send = |a| input.send(a).unwrap();
        send(Action::Editor(field, 1, true));
        send(Action::Edit(field, 1, "Birch".into()));
        send(Action::Submit(
            Target {
                visit: retired,
                ..field
            },
            1,
        ));
        send(Action::Editor(field, 1, false));
        send(Action::Editor(field, 2, true));
        send(Action::Submit(field, 1));
        send(Action::Size(520, 460));
        let draft = wait_for(input, pages, |f| f.size == (520, 460));
        assert!(note_ids(&draft).is_empty());
        send(Action::Presented(draft.receipt.id));
        send(Action::Submit(field, 2));
        let saved = wait_for(input, pages, |f| {
            target(f, "Birch").is_some() && target(f, "Adding…").is_none()
        });
        assert_eq!(note_ids(&saved).len(), 1);
        assert!(target(&saved, "Profile north").is_some());
    });
}

#[test]
fn seeded_pending_paint_cannot_strand_or_edit_a_replacement_account() {
    signed_in(
        fixture::NOTES,
        |input, pages, next, retired_visit, store| {
            let send = |action| input.send(action).unwrap();
            let field = target(&next, "New note").unwrap();
            let retired = Target {
                visit: retired_visit,
                ..field
            };
            send(Action::Edit(retired, 1, "previous draft".into()));
            send(Action::Size(510, 460));
            loop {
                let frame = page(pages);
                let draft = frame.controls.iter().find(|c| c.target == field).unwrap();
                assert!(draft.meta.value.as_deref().unwrap_or("").is_empty());
                if frame.size == (510, 460) {
                    break;
                }
                send(Action::Presented(frame.receipt.id));
            }
            // Retire an already signed-in editor while its final paint is still outstanding.
            store.backend().set_locked(true);
            send(Action::Wake);
            let cleared = page(pages);
            assert!(matches!(cleared.screen, Screen::Waiting));
            assert!(next.screen.expired());
            let locked = page(pages);
            assert!(target(&locked, "Sign in").is_some());
            assert!(target(&locked, "New note").is_none());
            assert!(target(&locked, "Profile north").is_none());
        },
    );
}

fn note_ids(frame: &Frame) -> Vec<&str> {
    frame
        .controls
        .iter()
        .filter_map(|c| c.meta.test_id.as_deref()?.strip_prefix("open-"))
        .collect()
}

fn open_first(input: &Sender<Action>, pages: &mut Pages, list: &Frame) -> Frame {
    let send = |action| input.send(action).unwrap();
    assert!(list.back.is_none());
    send(Action::Edit(
        target(list, "New note").unwrap(),
        1,
        "first".into(),
    ));
    send(Action::Press(target(list, "Add note").unwrap()));
    let row = wait_for(input, pages, |f| {
        target(f, "first").is_some() && target(f, "Adding…").is_none()
    });
    send(Action::Presented(row.receipt.id));
    send(Action::Press(target(&row, "first").unwrap()));
    wait_for(input, pages, |f| target(f, "Title").is_some())
}

#[test]
fn seeded_back_cannot_pop_a_later_visit_to_the_same_note() {
    signed_in(fixture::NOTES, |input, pages, list, retired, _| {
        let send = |action| input.send(action).unwrap();
        let present = |frame: &Frame| send(Action::Presented(frame.receipt.id));
        let press = |frame: &Frame, name| send(Action::Press(target(frame, name).unwrap()));
        let detail = open_first(input, pages, &list);
        let mut wait = |ready: fn(&Frame) -> bool| wait_for(input, pages, ready);
        let keys = note_ids(&detail);
        assert_eq!(keys.len(), 1);
        let old = detail.back.expect("Back from an open note");
        present(&detail);
        send(Action::Edit(
            target(&detail, "Title").unwrap(),
            2,
            "edited".into(),
        ));
        press(&detail, "Save");
        let saved = wait(|f| target(f, "edited").is_some() && target(f, "Done").is_some());
        assert_eq!(saved.back, Some(old));
        send(Action::Back(old));
        present(&saved);
        let home = wait(|f| target(f, "New note").is_some());
        assert!(home.back.is_none());
        assert!(target(&home, "first").is_none());
        present(&home);
        press(&home, "edited");
        let reopened = wait(|f| target(f, "Title").is_some());
        assert_eq!(reopened.url, detail.url);
        let current = reopened.back.unwrap();
        assert_ne!(current, old);
        // Both inputs wait behind the paint of the replacement editor.
        send(Action::Back(retired));
        send(Action::Back(old));
        send(Action::Size(520, 480));
        present(&reopened);
        let still_open = wait(|f| f.size == (520, 480));
        assert_eq!(still_open.back, Some(current));
        assert!(target(&still_open, "Title").is_some());
        present(&still_open);
        send(Action::Back(current));
        let list = wait(|f| target(f, "New note").is_some());
        assert!(list.back.is_none());
        assert!(target(&list, "edited").is_some());
        assert_eq!(note_ids(&list), keys);
    });
}

#[test]
fn seeded_repeated_dialog_back_cannot_leave_the_editor() {
    let source = fixture::NOTES
        .replace(
            "  action home:",
            r#"  action ask:
    showModal("confirm")
  action home:"#,
        )
        .replace(
            "          if !pending(saved):",
            r#"          button "Ask" press=ask
          dialog id="confirm" width="12rem" padding=8:
            text "Confirm"
          if !pending(saved):"#,
        );
    signed_in(&source, |input, pages, list, _, _| {
        let send = |action| input.send(action).unwrap();
        let editor = open_first(input, pages, &list);
        send(Action::Presented(editor.receipt.id));
        send(Action::Press(target(&editor, "Ask").unwrap()));
        let dialog = wait_for(input, pages, |f| f.dialog.is_some());
        let back = dialog.back.unwrap();
        assert_ne!(Some(back), editor.back);
        send(Action::Back(back));
        send(Action::Back(back));
        send(Action::Size(520, 480));
        send(Action::Presented(dialog.receipt.id));
        let shown = wait_for(input, pages, |f| f.size == (520, 480));
        assert!(shown.dialog.is_none());
        assert_eq!(shown.back, editor.back);
        assert!(target(&shown, "Title").is_some());
    });
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_commands_expire_with_the_account() {
    let source = fixture::NOTES.replace(
        "press=add",
        r#"press=add -exact-menu="file" aria-keyshortcuts="Meta+S""#,
    );
    signed_in(&source, |input, pages, list, retired, store| {
        let send = |a| input.send(a).unwrap();
        let field = target(&list, "New note").unwrap();
        let save = target(&list, "Add note").unwrap();
        let old = Target {
            visit: retired,
            ..save
        };
        let key = commands::Chord::authored("Control+S").unwrap();
        assert!(list.commands.owns(save, Some(&key)));
        send(Action::Edit(field, 1, "Elm".into()));
        send(Action::Command(old, Some(key.clone())));
        send(Action::Command(old, None));
        send(Action::Size(520, 440));
        let draft = wait_for(input, pages, |f| f.size == (520, 440));
        assert!(note_ids(&draft).is_empty());
        send(Action::Presented(draft.receipt.id));
        send(Action::Edit(field, 2, "Pine".into()));
        send(Action::Command(save, None));
        let saved = wait_for(input, pages, |f| {
            target(f, "Pine").is_some() && target(f, "Adding…").is_none()
        });
        assert_eq!(note_ids(&saved).len(), 1);
        store.backend().set_locked(true);
        send(Action::Wake);
        let blank = page(pages);
        assert!(matches!(blank.screen, Screen::Waiting));
        assert!(!blank.commands.owns(save, None));
        assert!(saved.screen.expired());
        send(Action::Command(save, Some(key)));
        send(Action::Command(save, None));
        let locked = page(pages);
        assert!(target(&locked, "Sign in").is_some());
        assert!(target(&locked, "Pine").is_none());
    });
}

/// A stale frame, an altered option and a retired account must each fail independently.
#[cfg(feature = "commands")]
#[test]
fn seeded_collection_choices_and_pickers_stay_with_the_account() {
    let source = fixture::NOTES
        .replace(
            "  action add:",
            r#"  action remember(v: string):
    write notes.add(Note(title=v, updatedAt=(wall.epochAtZero + performanceNow())))
  action add:"#,
        )
        .replace(
            r#"button "Add note" press=add"#,
            r#"select value=draft change=remember aria-label="Species":
            option "Tree" value="Ash"
            option "Tree" value="Elm"
          input type="date" value="2028-02-01" min="2028-02-01" change=remember aria-label="Due"
          button "Add note" press=add"#,
        );
    signed_in(&source, |input, pages, list, retired, store| {
        let send = |action| input.send(action).unwrap();
        let select = list.controls.iter().find(|c| c.choices.is_some()).unwrap();
        let t = select.target;
        let frame = list.receipt.id;
        let choice = &select.choices.as_ref().unwrap().options[1];
        let choose = |target, id, option| send(Action::Choose(target, id, Box::new(option)));
        let mut forged = choice.clone();
        forged.value = "Ash".into();
        choose(t, frame, forged);
        choose(t, frame - 1, choice.clone());
        choose(
            Target {
                visit: retired,
                ..t
            },
            frame,
            choice.clone(),
        );
        send(Action::Size(535, 470));
        let fresh = wait_for(input, pages, |f| f.size == (535, 470));
        assert!(note_ids(&fresh).is_empty());
        send(Action::Presented(fresh.receipt.id));
        choose(t, fresh.receipt.id, choice.clone());
        let saved = wait_for(input, pages, |f| target(f, "Elm").is_some());
        assert_eq!(note_ids(&saved).len(), 1);
        let day = saved.controls.iter().find(|c| c.picker.is_some()).unwrap();
        let picker = day.picker.as_ref().unwrap();
        let pick = |target, value: &str| send(Action::Pick(target, picker.clone(), value.into()));
        store.backend().set_locked(true);
        send(Action::Wake);
        let blank = page(pages);
        assert!(saved.screen.expired());
        assert!(matches!(blank.screen, Screen::Waiting));
        pick(day.target, "2028-02-29");
        let locked = page(pages);
        assert!(target(&locked, "Sign in").is_some());
        assert!(note_ids(&locked).is_empty());
    });
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_files_preview_and_retire_with_the_account() {
    let source = fixture::NOTES.replace(
        "  action add:",
        r#"  state selected: Picked[] = []
  action preview(files: Picked[]):
    selected = files
  action remember(files: Picked[]):
    write notes.add(Note(title=selected.slice(0, 2).map(f => f.name).join("+"), updatedAt=1))
  action add:"#,
    ).replace(
        r#"button "Add note" press=add"#,
        r#"input type="file" multiple accept="image/*" input=preview change=remember aria-label="Choose"
          for item in selected key=item.path:
            image item.path width=48 height=48
          button "Add note" press=add"#,
    );
    signed_in(&source, |input, pages, list, _, store| {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps/apple-images/assets/sample.png");
        let picker = list.controls.iter().find(|c| c.name == "Choose").unwrap();
        let select = |pages: &mut Pages| {
            forms::files::tests::pick(input, picker, vec![file.clone(), file.clone()], Some(pages))
        };
        assert_eq!(select(&mut *pages).unwrap(), "2 files selected");
        let saved = wait_for(input, pages, |f| {
            target(f, "sample.png+sample.png").is_some()
                && f.controls
                    .iter()
                    .filter(|c| c.photo.as_ref().is_some_and(raster::Photo::ready))
                    .count()
                    == 2
        });
        store.backend().set_locked(true);
        input.send(Action::Wake).unwrap();
        let blank = page(pages);
        assert!(matches!(blank.screen, Screen::Waiting));
        assert!(saved.screen.expired());
        let locked = page(pages);
        assert!(target(&locked, "Sign in").is_some());
        assert!(locked.controls.iter().all(|c| c.photo.is_none()));
        input.send(Action::Presented(locked.receipt.id)).unwrap();
        assert_eq!(select(pages).unwrap_err(), "retired");
    });
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_dialogs_back_reaches_the_account_guard_and_retires_on_lock() {
    let source = fixture::NOTES
        .replace(
            "  action home:",
            r#"  state blocked = false
  action veto:
    blocked = true
    preventDefault()
  action ask:
    showModal("confirm")
  action home:"#,
        )
        .replace(
            "          if !pending(saved):",
            r#"          button "Ask" press=ask
          dialog id="confirm" width=340 height=240 aria-label="Confirm" cancel=veto:
            if blocked:
              text "Changes pending"
            button "Commit" press=save commandfor="confirm" command="close"
          if !pending(saved):"#,
        );
    signed_in(&source, |input, pages, list, _, store| {
        let send = |a| input.send(a).unwrap();
        let editor = open_first(input, pages, &list);
        send(Action::Presented(editor.receipt.id));
        send(Action::Press(target(&editor, "Ask").unwrap()));
        let first = wait_for(input, pages, |f| f.dialog.is_some());
        send(Action::Presented(first.receipt.id));
        send(Action::Back(first.back.unwrap()));
        let guard = wait_for(input, pages, |f| target(f, "Changes pending").is_some());
        let old = target(&guard, "Commit").unwrap();
        assert_eq!(guard.back, first.back);
        store.backend().set_locked(true);
        send(Action::Wake);
        assert!(matches!(page(pages).screen, Screen::Waiting));
        let locked = page(pages);
        assert!(guard.screen.expired());
        assert!(locked.dialog.is_none());
        send(Action::Presented(locked.receipt.id));
        send(Action::Press(old));
        send(Action::Back(first.back.unwrap()));
        send(Action::Size(510, 460));
        let next = wait_for(input, pages, |f| f.size == (510, 460));
        assert!(target(&next, "Sign in").is_some());
    });
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_links_retire_pending_browser_approval_on_lock() {
    use origin::tests::{approval, click};
    let source = fixture::NOTES.replace(
        "          if !pending(saved):",
        r#"          link href="https://example.com/help" aria-label="Help":
            text "Help"
          if !pending(saved):"#,
    );
    signed_in(&source, |input, pages, list, _, store| {
        let send = |a| input.send(a).unwrap();
        let editor = open_first(input, pages, &list);
        send(Action::Presented(editor.receipt.id));
        let grant = approval(input, &editor);
        let (queued, mut reply) = click(&editor, "Help");
        store.backend().set_locked(true);
        send(Action::Wake);
        assert!(matches!(page(pages).screen, Screen::Waiting));
        let locked = page(pages);
        assert!(editor.screen.expired());
        grant.submit(|_| panic!("Retired account opened a browser"));
        send(Action::Presented(locked.receipt.id));
        send(queued);
        send(Action::Size(510, 460));
        let next = wait_for(input, pages, |f| f.size == (510, 460));
        assert!(target(&next, "Sign in").is_some());
        assert!(reply.try_recv().is_err());
    });
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_markdown_retires_the_editor_before_a_late_edit() {
    let source = fixture::NOTES.replace(
        "input value=title",
        r#"textarea markup="markdown" value=title"#,
    );
    signed_in(&source, |input, pages, list, _, store| {
        let send = |a| input.send(a).unwrap();
        let editor = open_first(input, pages, &list);
        let body = editor.controls.iter().find(|c| c.name == "Title").unwrap();
        assert!(body.multiline && body.meta.markup_markdown);
        send(Action::Presented(editor.receipt.id));
        send(Action::Edit(body.target, 1, "**draft**".into()));
        let draft = wait_for(input, pages, |f| {
            f.controls.iter().any(|c| c.title == "**draft**")
        });
        store.backend().set_locked(true);
        send(Action::Wake);
        let blank = page(pages);
        assert!(matches!(blank.screen, Screen::Waiting));
        assert!(draft.screen.expired());
        send(Action::Edit(body.target, 2, "late".into()));
        send(Action::Press(target(&draft, "Save").unwrap()));
        send(Action::Size(511, 470));
        let locked = wait_for(input, pages, |f| f.size == (511, 470));
        assert!(target(&locked, "Sign in").is_some());
        assert!(target(&locked, "Title").is_none());
        assert!(note_ids(&locked).is_empty());
    });
}

#[cfg(feature = "commands")]
#[test]
fn seeded_collection_hover_stays_with_its_account() {
    let source = fixture::NOTES
        .replace("  state draftText", "  state trace = \"\"\n  state draftText")
        .replace("  action typeDraft", "  action over(inside: bool):\n    trace = trace + (inside ? \"+\" : \"-\")\n  action typeDraft")
        .replace("    column gap=8:", "    column gap=8:\n      text `Trace ${trace}`")
        .replace("input value=draft ", "input hover=over value=draft ");
    signed_in(&source, |input, pages, list, retired, _| {
        let field = target(&list, "New note").unwrap();
        let stale = Target {
            visit: retired,
            ..field
        };
        for (t, entered) in [(stale, true), (field, true), (stale, false), (field, false)] {
            input.send(Action::Hover(t, entered)).unwrap();
        }
        input.send(Action::Size(520, 460)).unwrap();
        let frame = wait_for(input, pages, |f| f.size == (520, 460));
        assert!(target(&frame, "Trace +-").is_some());
    });
}

#[test]
fn seeded_field_group_only_sees_the_live_account_visit() {
    let source = fixture::NOTES
        .replace("  state draftText", "  state trace = \"\"\n  state draftText")
        .replace("  action typeDraft", "  action visit(tag: string, e: FocusEvent):\n    trace = trace + tag + e.target\n  action typeDraft")
        .replace("    column gap=8:", "    column gap=8 focusin=visit(\"+\") focusout=visit(\"-\"):\n      text `Trace ${trace}`")
        .replace("input value=draft ", "input id=\"draft\" value=draft ");
    signed_in(&source, |input, pages, next, retired, _| {
        let field = target(&next, "New note").unwrap();
        let stale = Target {
            visit: retired,
            ..field
        };
        for (target, serial, entered) in [
            (stale, 1, true),
            (field, 2, true),
            (stale, 2, false),
            (field, 1, false),
            (field, 2, false),
        ] {
            input.send(Action::Editor(target, serial, entered)).unwrap();
        }
        input.send(Action::Size(520, 460)).unwrap();
        let log = wait_for(input, pages, |f| f.size == (520, 460));
        assert!(target(&log, "Trace +draft-draft").is_some());
    });
}

#[cfg(feature = "commands")]
#[test]
fn seeded_text_commands_ignore_a_retired_account() {
    let source = fixture::NOTES
        .replace(
            "  action typeDraft",
            "  action choose:\n    setRangeText(\"note\", \"Oak\")\n  action typeDraft",
        )
        .replace("input value=draft ", "input id=\"note\" value=draft ")
        .replace(
            "    column gap=8:",
            "    column gap=8:\n      button \"Choose\" press=choose",
        );
    signed_in(&source, |input, pages, list, retired, _| {
        let press = target(&list, "Choose").unwrap();
        let field = target(&list, "New note").unwrap();
        input
            .send(Action::Press(Target {
                visit: retired,
                ..press
            }))
            .unwrap();
        input.send(Action::Size(520, 460)).unwrap();
        let resized = wait_for(input, pages, |f| f.size == (520, 460));
        assert!(resized.aim.is_empty());
        input.send(Action::Presented(resized.receipt.id)).unwrap();
        input.send(Action::Press(press)).unwrap();
        let command = page(pages);
        use crate::host::Aimed;
        use exact_core_engine::EditorCommand;
        let [(node, Aimed::Edit(EditorCommand::Replace(edit)))] = command.aim.as_slice() else {
            panic!("expected one replacement");
        };
        assert_eq!(*node, field.node);
        assert_eq!(edit.text, "Oak");
    });
}

#[cfg(feature = "script")]
#[test]
fn seeded_account_script_restarts_for_the_same_login_and_keeps_the_saved_note() {
    let source = fixture::NOTES
        .replace("  action typeDraft", "  resource preview = heading(draft) when signedIn as shape string else empty()\n  action typeDraft")
        .replace("          input value=draft", "          text preview\n          input value=draft");
    let module = r#"
        let previous = "";
        export function heading(s: string): string {
            if (s !== "") previous = s;
            return previous ? "Preview " + previous : "Fresh";
        }"#;
    session(&source, Some(module), |input, pages, next, _, _| {
        let send = |action| input.send(action).unwrap();
        let field = target(&next, "New note").unwrap();
        send(Action::Edit(field, 1, "Fir".into()));
        let preview = wait_for(input, pages, |f| target(f, "Preview Fir").is_some());
        send(Action::Presented(preview.receipt.id));
        send(Action::Press(target(&preview, "Add note").unwrap()));
        let saved = wait_for(input, pages, |f| target(f, "Fir").is_some());
        send(Action::Presented(saved.receipt.id));
        send(Action::Press(target(&saved, "Sign out").unwrap()));
        let outside = wait_for(input, pages, |f| target(f, "Sign in").is_some());
        assert!(saved.screen.expired());
        assert!(target(&outside, "Preview Fir").is_none());
        send(Action::Presented(outside.receipt.id));
        send(Action::Press(target(&outside, "Sign in").unwrap()));
        let again = wait_for(input, pages, |f| {
            target(f, "Fresh").is_some() && target(f, "Profile north").is_some()
        });
        assert!(target(&again, "Fir").is_some());
        assert_ne!(target(&again, "New note").unwrap().visit, field.visit);
    });
}

#[test]
fn seeded_retry_only_opens_the_refused_partition_after_release() {
    let fixture = fixture::notebook(fixture::NOTES).unwrap();
    let store = Arc::new(SharedStore::new(OAuthMemoryStore::new()));
    let launch = |authorize: Authorize, dev: bool| {
        let cfg = &fixture.config;
        let config = DoorConfig {
            auth: cfg.auth.clone(),
            envelope: cfg.envelope.clone(),
            read: cfg.read,
            base: cfg.base.clone(),
            grants: cfg.grants.clone(),
            url: cfg.url.clone(),
            silent: cfg.silent,
        };
        let (channels, pages) = origin::tests::channels(
            Default::default(),
            #[cfg(feature = "commands")]
            true,
        );
        let input = channels.input.clone();
        let store = store.clone();
        let (finished, result) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let outcome = run(
                config,
                &store,
                authorize,
                text::Font {
                    row: 20.,
                    round: true,
                    description: "Sans 12".into(),
                },
                channels,
                (540, 480),
                dev,
                #[cfg(feature = "script")]
                None,
            );
            finished.send(outcome).unwrap();
        });
        let join = move || {
            let outcome = result.recv_timeout(Duration::from_secs(8)).unwrap();
            handle.join().unwrap();
            outcome
        };
        (input, pages, join)
    };
    let (owner, mut first, running) = launch(Arc::new(north), false);
    let sign_in = page(&mut first);
    owner.send(Action::Presented(sign_in.receipt.id)).unwrap();
    owner
        .send(Action::Press(target(&sign_in, "Sign in").unwrap()))
        .unwrap();
    let list = wait_for(&owner, &mut first, |f| target(f, "New note").is_some());
    owner.send(Action::Presented(list.receipt.id)).unwrap();
    let detail = open_first(&owner, &mut first, &list);
    owner.send(Action::Presented(detail.receipt.id)).unwrap();

    let no_login: Authorize = Arc::new(|_| panic!("repeated browser login"));
    let (_input, _pages, development) = launch(no_login.clone(), true);
    assert!(development().unwrap_err().contains("cannot open"));

    let (other, mut pages, retrying) = launch(no_login, false);
    let prompt = |pages: &mut Pages| {
        let frame = page(pages);
        assert!(frame.controls.is_empty());
        frame
            .refusal
            .expect("offer recovery before showing any editor")
            .id
    };
    let id = prompt(&mut pages);
    other.send(Action::Retry(id)).unwrap();
    let next = prompt(&mut pages);
    assert_ne!(id, next);
    owner.send(Action::End).unwrap();
    running().unwrap();

    other.send(Action::Size(510, 470)).unwrap();
    other.send(Action::Retry(id)).unwrap();
    other.send(Action::Retry(next)).unwrap();
    let restored = wait_for(&other, &mut pages, |f| target(f, "first").is_some());
    assert_eq!(restored.size, (510, 470));
    other.send(Action::End).unwrap();
    retrying().unwrap();
}
