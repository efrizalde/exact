//! The worker has to retire a screen even if GTK never paints it.
use super::*;
use exact_secrets::OAuthMemoryStore;
use futures_channel::mpsc::UnboundedReceiver;
use std::sync::Mutex;

fn page(frames: &mut UnboundedReceiver<Result<Frame, String>>) -> Frame {
    glib::MainContext::new().block_on(async {
        let limit = glib::timeout_future(Duration::from_secs(8));
        match select(frames.next(), limit).await {
            Either::Left((Some(frame), _)) => frame.unwrap(),
            _ => panic!("account worker did not present a frame"),
        }
    })
}

fn target(frame: &Frame, name: &str) -> Option<Target> {
    frame
        .controls
        .iter()
        .find(|c| c.name == name || c.title == name)
        .map(|c| c.target)
}

#[test]
fn seeded_pending_paint_cannot_strand_or_edit_a_replacement_account() {
    let fixture::Notebook {
        config,
        provider: _provider,
        data: _data,
    } = fixture::notebook().unwrap();
    let (frames, mut pages) = unbounded();
    let (input, events) = mpsc::channel();
    let channels = worker::Channels {
        drain_on_close: true,
        system: Default::default(),
        entry: Default::default(),
        #[cfg(feature = "commands")]
        commands: false,
        #[cfg(feature = "commands")]
        port: None,
        frames,
        input: input.clone(),
        events,
    };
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
        let provider = ureq::Agent::config_builder()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .new_agent();
        let reply = provider.get(url).query("account", "north").call().unwrap();
        Ok(reply.headers()["Location"].to_str().unwrap().to_owned())
    });
    let store = Arc::new(SharedStore::new(OAuthMemoryStore::new()));
    let worker_store = store.clone();
    let handle = std::thread::spawn(move || {
        let font = text::Font {
            row: 20.,
            round: true,
            description: "Sans 12".into(),
        };
        run(config, &worker_store, authorize, font, channels)
    });
    let send = |action| input.send(action).unwrap();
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
    assert!(held.screen.expired());
    let next = page(&mut pages);
    let field = target(&next, "New note").unwrap();
    assert_ne!(field.visit, sign_in.visit);
    send(Action::Presented(held.receipt.id));
    send(Action::Presented(next.receipt.id));
    let retired = Target {
        visit: sign_in.visit,
        ..field
    };
    send(Action::Edit(retired, 1, "previous draft".into()));
    send(Action::Size(510, 460));
    loop {
        let frame = page(&mut pages);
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
    let cleared = page(&mut pages);
    assert!(matches!(cleared.screen, Screen::Waiting));
    assert!(next.screen.expired());
    let locked = page(&mut pages);
    assert!(target(&locked, "Sign in").is_some());
    assert!(target(&locked, "New note").is_none());
    assert!(target(&locked, "Profile north").is_none());
    send(Action::End);
    handle.join().unwrap().unwrap();
}
