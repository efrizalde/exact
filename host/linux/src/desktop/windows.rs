//! Route committed window intents on the GTK thread, independently of paint receipts.
use super::*;
use exact_engine_api::WindowIntent;
use exact_plan::Plan;
use futures_util::stream::FuturesUnordered;
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex, MutexGuard,
};

enum Event {
    Update(u64, u64, String, Vec<WindowIntent>),
    Reset(u64, u64),
    Retire(u64),
    Stop,
}

// The engine owns the epoch. Order guarded worker commits and their effect
// handoffs against reset. GTK only samples the epoch and never takes this lock.
struct Group {
    app: Arc<crate::host::ExactApp>,
    lane: Mutex<()>,
}

impl Group {
    fn new(plan: &Plan) -> Arc<Self> {
        Arc::new(Self {
            app: crate::host::ExactApp::new(plan.clone()),
            lane: Mutex::new(()),
        })
    }

    fn ticket(self: &Arc<Self>, id: u64, epoch: u64, updates: UnboundedSender<Event>) -> Ticket {
        Ticket(Some(Arc::new(WindowEpoch {
            id,
            epoch: AtomicU64::new(epoch),
            mounted: AtomicU64::new(epoch),
            group: self.clone(),
            updates,
        })))
    }
}

struct WindowEpoch {
    id: u64,
    epoch: AtomicU64,
    mounted: AtomicU64,
    group: Arc<Group>,
    updates: UnboundedSender<Event>,
}

#[derive(Clone, Default)]
pub(super) struct Ticket(Option<Arc<WindowEpoch>>);

pub(super) struct Turn<'a>(Option<(&'a WindowEpoch, MutexGuard<'a, ()>)>);

impl Ticket {
    pub fn for_port(port: Option<&Port>) -> Self {
        port.map(|p| p.ticket.clone()).unwrap_or_default()
    }

    pub fn epoch(&self) -> u64 {
        self.0
            .as_ref()
            .map_or(0, |w| w.epoch.load(Ordering::Acquire))
    }

    pub fn accepts(&self, epoch: u64) -> bool {
        epoch == self.epoch()
            && self
                .0
                .as_ref()
                .is_none_or(|w| w.group.app.auth_epoch() == epoch)
    }

    pub fn retired(&self) -> bool {
        !self.accepts(self.epoch())
    }

    pub fn mounted(&self, epoch: u64) -> bool {
        self.0
            .as_ref()
            .is_some_and(|w| w.mounted.swap(epoch, Ordering::AcqRel) != epoch)
    }

    pub fn enter(&self) -> Result<Option<Turn<'_>>, String> {
        let Some(w) = &self.0 else {
            return Ok(Some(Turn(None)));
        };
        let lane = w
            .group
            .lane
            .lock()
            .map_err(|_| "Restart the guarded application")?;
        Ok((!self.retired()).then(|| Turn(Some((w, lane)))))
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        if let Some((w, _)) = &self.0 {
            let epoch = w.group.app.auth_epoch();
            // Only the worker holding this turn could have committed a reset.
            if w.epoch.load(Ordering::Acquire) != epoch {
                w.epoch.store(epoch, Ordering::Release);
                let _ = w.updates.unbounded_send(Event::Reset(w.id, epoch));
            }
        }
    }
}

pub(super) struct Port {
    pub files: Arc<forms::files::Budget>,
    ticket: Ticket,
    reported: u64,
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
    input: &Sender<Action>,
) -> (
    u64,
    &'a str,
    impl FnOnce(&mut exact_core_engine::CoreEngine),
) {
    let (id, url) = port.map_or((1, entry), |p| (p.id, p.url.as_str()));
    let page = port.is_some_and(|p| p.page);
    let wake = port
        .and_then(|p| p.ticket.0.as_ref())
        .map(|w| (w.group.app.clone(), input.clone()));
    (id, url, move |engine| {
        if let Some((app, input)) = wake {
            engine.attach_app(app, false, move || {
                let _ = input.send(Action::Wake);
            });
        }
        engine.set_rooted(id != 1);
        if page {
            engine.set_window_focus(focused);
        }
    })
}

impl Port {
    pub fn report(&mut self, url: String, mut intents: Vec<WindowIntent>) {
        let epoch = self.ticket.epoch();
        let reset = self.reported != epoch;
        if reset {
            self.reported = epoch;
            intents.clear();
        }
        if reset || self.url != url || !intents.is_empty() {
            self.url.clone_from(&url);
            let _ = self
                .updates
                .unbounded_send(Event::Update(self.id, epoch, url, intents));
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
    ticket: Ticket,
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
            ticket: port.ticket.clone(),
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
    launch: &mut Vec<(u64, String)>,
    owns: impl Fn(&str, &str) -> bool,
) {
    let WindowIntent::Open {
        url,
        target_id,
        reuse,
        issued_epoch,
    } = intent
    else {
        live[&source].window.close();
        return;
    };
    if let (true, Some(target)) = (reuse, target_id) {
        if let Some(entry) = live.values().find(|e| {
            !e.closing.load(Ordering::Acquire)
                && e.ticket.accepts(issued_epoch)
                && owns(&e.url, &target)
        }) {
            if entry.url != url {
                let _ = entry.input.send(Action::Open(issued_epoch, url));
            }
            entry.window.present();
            return;
        }
        // Two requests in a single turn may share a destination before GTK maps it.
        if let Some((_, next)) = launch
            .iter_mut()
            .find(|(epoch, u)| *epoch == issued_epoch && owns(u, &target))
        {
            *next = url;
            return;
        }
    }
    launch.push((issued_epoch, url));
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
    glib::set_prgname(Some(&app.id));
    glib::set_application_name(&app.name);
    gtk4::init().map_err(|e| e.to_string())?;
    let catalogue = vector::decode(&app)?;
    let routes = if exact_core_link::plan_uses_open_window(&plan) {
        Some((exact_core_plan::ROUTES.launch)(&plan, entry.url())?.0)
    } else {
        None
    };
    let files = Arc::new(forms::files::Budget::default());
    let group = (routes.is_some() && !plan.route_guards.is_empty()).then(|| Group::new(&plan));
    let current = |epoch| group.as_ref().is_none_or(|g| g.app.auth_epoch() == epoch);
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
        let mut launch = vec![(0, entry.url().to_owned())];
        let mut stopping = false;
        let mut status = Ok(());
        loop {
            for (epoch, url) in launch.drain(..) {
                if !current(epoch) {
                    continue;
                }
                next += 1;
                let id = next;
                let (entry, member) = Entry::new(
                    &app.name,
                    Port {
                        files: files.clone(),
                        ticket: group
                            .as_ref()
                            .map(|g| g.ticket(id, epoch, updates.clone()))
                            .unwrap_or_default(),
                        reported: epoch,
                        id,
                        url,
                        page: api::reads_page(&plan),
                        workspace: app.workspace.clone(),
                        updates: updates.clone(),
                    },
                );
                let mut options = Options {
                    #[cfg(feature = "transfers")]
                    photos: app.images.photos.clone(),
                    member: Some(member),
                    commands: Some(commands::Policy::read(&plan)),
                    dev: dev && id == 1,
                    ..Default::default()
                };
                options.motion::<MOTION>(&plan);
                let reorder = options.reorder;
                let open = prepare(&mut options, id, entry.input.clone(), entry.closing.clone());
                live.insert(id, entry);
                let images = app.images.clone();
                let start = worker::work::<MOTION, _, _>(
                    plan.clone(),
                    reorder,
                    catalogue.clone(),
                    move |plan| {
                        let (calls, http) = open(plan)?;
                        Ok((images, calls, http))
                    },
                );
                let work = session(app.name.clone(), options, start);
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
                Some(Event::Reset(issuer, epoch)) if current(epoch) => {
                    for (&id, entry) in &live {
                        if id == issuer {
                            if entry
                                .ticket
                                .0
                                .as_ref()
                                .is_some_and(|w| w.mounted.load(Ordering::Acquire) != epoch)
                            {
                                entry.window.set_visible(false);
                            }
                        } else if entry.ticket.retired() {
                            entry.window.set_visible(false);
                            entry.window.close();
                        }
                    }
                }
                Some(Event::Update(id, epoch, url, intents)) if !stopping && current(epoch) => {
                    let Some(source) = live.get_mut(&id) else {
                        continue;
                    };
                    if !source.ticket.accepts(epoch) {
                        continue;
                    }
                    source.url = url;
                    for intent in intents {
                        let (WindowIntent::Open { issued_epoch, .. }
                        | WindowIntent::Close { issued_epoch, .. }) = &intent;
                        if *issued_epoch == epoch && current(epoch) {
                            request(intent, id, &live, &mut launch, owns);
                        }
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
            start(Some(port), false, "/", &mpsc::channel().0),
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
        files: Arc::default(),
        ticket: Ticket::default(),
        reported: 0,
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
    let Event::Update(1, 0, origin, intents) = events.try_recv().unwrap() else {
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
        files: Arc::default(),
        ticket: Ticket::default(),
        reported: 0,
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
    let Event::Update(1, 0, _, intents) = events.try_recv().unwrap() else {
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
    let mut launch = vec![(0, "/other".to_string()), (0, "/note/1".to_string())];
    let open = |reuse| WindowIntent::Open {
        url: "/note/2".into(),
        target_id: Some("notes".into()),
        reuse,
        issued_epoch: 0,
    };
    let owns = |url: &str, target: &str| target == "notes" && url.starts_with("/note/");
    let live = BTreeMap::new();
    request(open(true), 1, &live, &mut launch, owns);
    assert_eq!(launch, [(0, "/other".into()), (0, "/note/2".into())]);
    request(open(false), 1, &live, &mut launch, owns);
    assert_eq!(
        launch,
        [
            (0, "/other".into()),
            (0, "/note/2".into()),
            (0, "/note/2".into())
        ]
    );
}

#[test]
fn seeded_guarded_windows_drop_opens_from_the_sign_out_turn() {
    for held in [false, true] {
        use super::backend::Backend;
        let plan = contract::compile(include_str!("../../tests/desktop/guarded.contract")).unwrap();
        let (updates, mut events) = unbounded();
        let group = Group::new(&plan);
        let ticket = group.ticket(2, 0, updates.clone());
        let opener = group.ticket(1, 0, updates.clone());
        let unopened = group.ticket(3, 0, updates.clone());
        let mut port = Port {
            files: Arc::default(),
            ticket: ticket.clone(),
            reported: 0,
            id: 2,
            url: "/note".into(),
            page: false,
            workspace: None,
            updates,
        };
        let mut host: crate::Host = crate::Host::start_measured(
            plan,
            start(Some(&port), true, "/", &mpsc::channel().0),
            (),
            (),
            (540, 480),
            api::desktop_links(),
            Box::new(crate::font::Measurer),
        )
        .unwrap();
        host.settle().unwrap();
        host.frame().unwrap();
        assert_eq!(host.text("page").as_deref(), Some("Private note"));
        host.press(host.find("fresh").unwrap()).unwrap();
        host.report(&mut port);
        let Event::Update(_, issued, _, open) = events.try_recv().unwrap() else {
            panic!("missing new window request")
        };
        assert!(matches!(
            open.as_slice(),
            [WindowIntent::Open {
                issued_epoch: 0,
                ..
            }]
        ));
        host.frame().unwrap();
        host.press(host.find("edit").unwrap()).unwrap();
        if held {
            host.hold_presentation();
        }
        let turn = ticket.enter().unwrap().unwrap();
        host.press(host.find("leave").unwrap()).unwrap();
        drop(turn);
        assert!(matches!(events.try_recv(), Ok(Event::Reset(2, 1))));
        assert!(!ticket.accepts(issued));
        assert!(opener.enter().unwrap().is_none());
        assert!(unopened.enter().unwrap().is_none());
        assert!(ticket.accepts(1));
        host.revoke().unwrap();
        assert_eq!(host.text("page").as_deref(), Some("Signed out"));
        host.frame().unwrap();
        assert_eq!(host.text("page").as_deref(), Some("Signed out"));
        assert_eq!(host.text("count").as_deref(), Some("Edits 1"));
        assert_eq!(host.text("status").as_deref(), Some("Locked"));
        assert_eq!(host.engine.seen_auth_epoch(), 1);
        host.report(&mut port);
        let Event::Update(2, 1, url, intents) = events.try_recv().unwrap() else {
            panic!("expected the issuer's new URL");
        };
        assert_eq!(url, "/login");
        assert!(intents.is_empty(), "{intents:?}");
    }
}

#[test]
fn seeded_guarded_windows_only_one_old_turn_can_commit_a_reset() {
    let plan = contract::compile(include_str!("../../tests/desktop/guarded.contract")).unwrap();
    let group = Group::new(&plan);
    let (updates, mut events) = unbounded();
    let tickets = [1, 2].map(|id| group.ticket(id, 0, updates.clone()));
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for (i, ticket) in tickets.iter().enumerate() {
            let group = &group;
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                if let Some(_turn) = ticket.enter().unwrap() {
                    group.app.broadcast_fence(i as u64 + 1, "/login".into());
                }
            });
        }
    });
    let Event::Reset(id, 1) = events.try_recv().unwrap() else {
        panic!("no reset registered")
    };
    assert!(events.try_recv().is_err());
    assert_eq!(group.app.auth_epoch(), 1);
    assert!(tickets[id as usize - 1].accepts(1));
    assert!(tickets[2 - id as usize].retired());
}
