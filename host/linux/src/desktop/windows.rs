//! Route committed window intents on the GTK thread, independently of paint receipts.
use super::*;
use exact_engine_api::WindowIntent;
use exact_plan::Plan;
use futures_util::stream::FuturesUnordered;
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

enum Event {
    Update(u64, String, Vec<WindowIntent>),
    Retire(u64),
    Stop,
}

pub(super) struct Port {
    id: u64,
    url: String,
    pub page: bool,
    pub workspace: Option<api::workspace::Workspace>,
    updates: UnboundedSender<Event>,
}

pub(super) fn start<'a>(
    port: Option<&'a Port>,
    focused: bool,
    entry: &'a str,
) -> (
    u64,
    &'a str,
    impl FnOnce(&mut exact_core_engine::CoreEngine),
) {
    let (id, url) = port.map_or((1, entry), |p| (p.id, p.url.as_str()));
    let page = port.is_some_and(|p| p.page);
    (id, url, move |engine| {
        engine.set_rooted(id != 1);
        if page {
            engine.set_window_focus(focused);
        }
    })
}

impl Port {
    pub fn report(&mut self, url: String, intents: Vec<WindowIntent>) {
        if self.url != url || !intents.is_empty() {
            self.url.clone_from(&url);
            let _ = self
                .updates
                .unbounded_send(Event::Update(self.id, url, intents));
        }
    }
}

pub(super) struct Member {
    pub window: Window,
    pub input: Sender<Action>,
    pub events: mpsc::Receiver<Action>,
    pub port: Port,
}

struct Entry {
    closing: Arc<AtomicBool>,
    window: Window,
    input: Sender<Action>,
    url: String,
}

impl Entry {
    fn new(name: &str, port: Port) -> (Self, Member) {
        let window = new_window(name);
        let (input, events) = mpsc::channel();
        let closing = Arc::new(AtomicBool::new(false));
        let flag = closing.clone();
        window.connect_close_request(move |_| {
            flag.store(true, Ordering::Release);
            glib::Propagation::Proceed
        });
        let entry = Self {
            closing,
            window: window.clone(),
            input: input.clone(),
            url: port.url.clone(),
        };
        (
            entry,
            Member {
                window,
                input,
                events,
                port,
            },
        )
    }
}

fn request(
    intent: WindowIntent,
    source: u64,
    live: &BTreeMap<u64, Entry>,
    launch: &mut Vec<String>,
    owns: impl Fn(&str, &str) -> bool,
) {
    let WindowIntent::Open {
        url,
        target_id,
        reuse,
        ..
    } = intent
    else {
        live[&source].window.close();
        return;
    };
    if let (true, Some(target)) = (reuse, target_id) {
        if let Some(entry) = live
            .values()
            .find(|e| !e.closing.load(Ordering::Acquire) && owns(&e.url, &target))
        {
            if entry.url != url {
                let _ = entry.input.send(Action::Open(url));
            }
            entry.window.present();
            return;
        }
        // Two requests in a single turn may share a destination before GTK maps it.
        if let Some(next) = launch.iter_mut().find(|u| owns(u, &target)) {
            *next = url;
            return;
        }
    }
    launch.push(url);
}

pub(super) fn run<const MOTION: bool, C: crate::Calls + 'static>(
    app: api::App,
    plan: Plan,
    entry: LaunchUrl,
    dev: bool,
    open: impl Fn(&Plan) -> Result<C, String> + Send + Sync + 'static,
) -> Result<(), String> {
    let open = Arc::new(open);
    sessions::<MOTION, _, _, _>(app, plan, entry, dev, move |options, _, _, _| {
        options.drain_on_close = C::durable();
        let open = open.clone();
        move |plan: &Plan| open(plan).map(|calls| (calls, ()))
    })
}

pub(super) fn sessions<const MOTION: bool, C: crate::Calls + 'static, H: Http + 'static, F>(
    app: api::App,
    plan: Plan,
    entry: LaunchUrl,
    dev: bool,
    prepare: impl Fn(&mut Options, u64, Sender<Action>, Arc<AtomicBool>) -> F,
) -> Result<(), String>
where
    F: FnOnce(&Plan) -> Result<(C, H), String> + Send + 'static,
{
    gtk4::init().map_err(|e| e.to_string())?;
    let catalogue = vector::decode(&app)?;
    let routes = if exact_core_link::plan_uses_open_window(&plan) {
        Some((exact_core_plan::ROUTES.launch)(&plan, entry.url())?.0)
    } else {
        None
    };
    // The declared policy and an explicit reuse request can name different keys.
    let owns = |url: &str, target: &str| {
        routes.as_ref().is_some_and(|routes| {
            [None, Some(true)].into_iter().any(|policy| {
                routes
                    .entity_key(url, policy, None)
                    .ok()
                    .flatten()
                    .as_deref()
                    == Some(target)
            })
        })
    };
    let (updates, mut events) = unbounded();
    if dev {
        let tx = updates.clone();
        thread::spawn(move || {
            let _ = std::io::stdin().read(&mut [0]);
            let _ = tx.unbounded_send(Event::Stop);
        });
    }
    glib::MainContext::default().block_on(async {
        let mut tasks = FuturesUnordered::new();
        let mut live = BTreeMap::new();
        let mut next = 0;
        let mut launch = vec![entry.url().to_owned()];
        let mut stopping = false;
        let mut status = Ok(());
        loop {
            for url in launch.drain(..) {
                next += 1;
                let id = next;
                let (entry, member) = Entry::new(
                    &app.name,
                    Port {
                        id,
                        url,
                        page: api::reads_page(&plan),
                        workspace: app.workspace.clone(),
                        updates: updates.clone(),
                    },
                );
                let mut options = Options {
                    member: Some(member),
                    commands: Some(commands::Policy::read(&plan)),
                    dev: dev && id == 1,
                    ..Default::default()
                };
                options.motion::<MOTION>(&plan);
                let reorder = options.reorder;
                let open = prepare(&mut options, id, entry.input.clone(), entry.closing.clone());
                live.insert(id, entry);
                let plan = plan.clone();
                let vectors = catalogue.clone();
                let images = app.images.clone();
                let work = session(app.name.clone(), options, move |font, channels| {
                    let services = open(&plan)?;
                    worker::work::<MOTION, _>(
                        plan, reorder, services, vectors, images, font, channels,
                    )
                });
                tasks.push(async move { (id, work.await) });
            }
            if live.is_empty() {
                return status;
            }
            let event = if tasks.is_empty() {
                events.next().await
            } else {
                match select(tasks.next(), events.next()).await {
                    Either::Left((Some((id, result)), _)) => {
                        if let Err(error) = result {
                            eprintln!("{error}");
                            status = Err(error);
                        }
                        // The joined worker may have committed an intent during close.
                        // Retire in stream order so that intent still has an owner.
                        live[&id].closing.store(true, Ordering::Release);
                        let _ = updates.unbounded_send(Event::Retire(id));
                        continue;
                    }
                    Either::Right((event, _)) => event,
                    _ => unreachable!(),
                }
            };
            match event {
                Some(Event::Retire(id)) => {
                    live.remove(&id);
                }
                Some(Event::Update(id, url, intents)) if !stopping => {
                    let Some(source) = live.get_mut(&id) else {
                        continue;
                    };
                    source.url = url;
                    for intent in intents {
                        request(intent, id, &live, &mut launch, owns);
                    }
                }
                Some(Event::Stop) => {
                    stopping = true;
                    for entry in live.values() {
                        entry.window.close();
                    }
                }
                _ => {}
            }
        }
    })
}

#[test]
fn seeded_focus_and_window_intents_never_cross_sessions_or_replay() {
    use super::backend::Backend;
    use crate::Host;

    let plan = contract::compile(include_str!("../../tests/desktop/windows.contract")).unwrap();
    let open = |port: &Port| {
        let mut host: Host = Host::start_measured(
            plan.clone(),
            start(Some(port), false, "/"),
            (),
            (),
            (540, 480),
            api::desktop_links(),
            Box::new(crate::font::Measurer),
        )
        .unwrap();
        host.settle().unwrap();
        host.frame().unwrap();
        host
    };
    let (updates, mut events) = unbounded();
    let mut port = Port {
        id: 1,
        url: "/".into(),
        page: true,
        workspace: None,
        updates,
    };
    let mut home = open(&port);
    home.input(Action::Active(true)).unwrap();
    home.frame().unwrap();
    assert_eq!(home.text("focus").as_deref(), Some("Active"));
    home.press(home.find("new").unwrap()).unwrap();
    home.report(&mut port);
    let Event::Update(1, origin, intents) = events.try_recv().unwrap() else {
        panic!("lost window owner");
    };
    assert_eq!(origin, "/");
    let [WindowIntent::Open {
        url, reuse: false, ..
    }] = intents.as_slice()
    else {
        panic!("expected a fresh window");
    };
    assert_eq!(url, "/note");
    let mut note = open(&Port {
        id: 2,
        url: url.to_owned(),
        page: true,
        workspace: None,
        updates: port.updates.clone(),
    });
    assert_eq!(note.text("focus").as_deref(), Some("Inactive"));
    assert!(!note.navigation.back);
    note.input(Action::Active(true)).unwrap();
    home.input(Action::Active(false)).unwrap();
    note.frame().unwrap();
    home.frame().unwrap();
    assert_eq!(home.text("focus").as_deref(), Some("Inactive"));
    assert_eq!(note.text("focus").as_deref(), Some("Active"));
    home.report(&mut port);
    assert!(events.try_recv().is_err());
    home.press(home.find("reuse").unwrap()).unwrap();
    home.report(&mut port);
    let Event::Update(1, _, intents) = events.try_recv().unwrap() else {
        panic!("lost reuse request");
    };
    let [WindowIntent::Open {
        target_id: Some(id),
        reuse: true,
        ..
    }] = intents.as_slice()
    else {
        panic!("expected reuse by identity");
    };
    let (routes, _) = (exact_core_plan::ROUTES.launch)(&plan, "/").unwrap();
    assert_eq!(
        routes
            .entity_key(&note.url(), Some(true), None)
            .unwrap()
            .as_ref(),
        Some(id)
    );
    drop(home);
    note.press(note.find("edit").unwrap()).unwrap();
    note.frame().unwrap();
    assert_eq!(note.text("count").as_deref(), Some("Edits 1"));
}

#[test]
fn seeded_two_requests_from_one_commit_reuse_only_the_matched_destination() {
    let mut launch = vec!["/other".to_string(), "/note/1".to_string()];
    let open = |reuse| WindowIntent::Open {
        url: "/note/2".into(),
        target_id: Some("notes".into()),
        reuse,
        issued_epoch: 0,
    };
    let owns = |url: &str, target: &str| target == "notes" && url.starts_with("/note/");
    let live = BTreeMap::new();
    request(open(true), 1, &live, &mut launch, owns);
    assert_eq!(launch, ["/other", "/note/2"]);
    request(open(false), 1, &live, &mut launch, owns);
    assert_eq!(launch, ["/other", "/note/2", "/note/2"]);
}
