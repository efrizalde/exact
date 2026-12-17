//! The app owns the mapping between compiled slots and the private showcase service.
use super::*;
use exact_core_engine::{Capability, HttpOwner};
use exact_core_plan::remote::{Content, Site};
use exact_engine_api::Work;
use exact_linux::{
    desktop::regions::{Pane, Projection, Registry},
    Http, HttpAnswer,
};
use futures_channel::oneshot;
use gtk4::Widget;
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{mpsc, Arc, Mutex},
};

enum Job {
    Load(u8, HttpAnswer),
    Action(Request, u64, oneshot::Sender<Vec<u8>>),
    Close,
}
#[derive(Clone)]
struct Sender(mpsc::SyncSender<Job>, applications::Warning);

impl Sender {
    fn enqueue(&self, job: Job) -> bool {
        if self.0.try_send(job).is_ok() {
            return true;
        }
        self.1.show();
        false
    }
}
type Cache = Arc<Mutex<service::Receipts>>;

pub(super) fn launch(
    app: exact_linux_api::App,
    plan: exact_plan::Plan,
    entry: exact_linux::desktop::LaunchUrl,
    sites: Vec<Site>,
    dir: std::path::PathBuf,
) -> Result<(), String> {
    let (warning, signal) = applications::Warning::channel();
    let fail = warning.clone();
    let (tx, rx) = mpsc::sync_channel(8);
    let (ready, initial) = mpsc::sync_channel(1);
    let screens = Cache::default();
    let cache = screens.clone();
    let worker = std::thread::spawn(move || {
        frames::with_service(|leaves, send| {
            if ready.send(leaves).is_err() {
                return Ok(());
            }
            for job in rx {
                match job {
                    Job::Load(section, reply) => {
                        let bytes = send(Request::Section(section), 0)?;
                        let body = cache.lock().unwrap().record(bytes)?;
                        reply.give(service::answer(body));
                    }
                    Job::Action(req, skeleton, reply) => {
                        let _ = reply.send(send(req, skeleton)?);
                    }
                    Job::Close => break,
                }
            }
            Ok(())
        })
        .inspect_err(|_| fail.show())
    });
    let run = match initial.recv() {
        Ok(leaves) => {
            let leaves = Arc::new(leaves);
            let registry = Showcase {
                sites,
                screens,
                dir,
                tx: Sender(tx.clone(), warning),
                leaves,
                pending: Vec::new(),
            };
            exact_linux::desktop::regions::present(app, plan, entry, registry, signal)
        }
        Err(_) => Err("Missing showcase data".into()),
    };
    let _ = tx.send(Job::Close);
    let stopped = worker.join().map_err(|_| "showcase service stopped")?;
    run.and(stopped.map_err(error))
}

struct Showcase {
    dir: std::path::PathBuf,
    sites: Vec<Site>,
    screens: Cache,
    tx: Sender,
    leaves: Arc<frames::Leaves>,
    pending: Vec<(Capability, u8, HttpAnswer)>,
}

impl Http for Showcase {
    fn regions(&self) -> Option<&dyn Registry> {
        Some(self)
    }
    fn submit(&mut self, work: &Work<Capability>, answer: HttpAnswer) {
        if work.method != "GET" || !work.body.is_empty() || self.pending.len() >= 8 {
            return;
        }
        let section = match work.url.as_str() {
            "https://sdui-demo.example/api/screen?section=overview" => 0,
            "https://sdui-demo.example/api/screen?section=finance" => 1,
            "https://sdui-demo.example/api/screen?section=study" => 2,
            _ => return,
        };
        self.pending
            .push((work.capability.clone(), section, answer))
    }
    fn dispatch<'a>(&mut self, owner: &dyn Fn(&Capability) -> Option<HttpOwner<'a>>) {
        for (cap, section, reply) in self.pending.drain(..) {
            if owner(&cap) == Some(HttpOwner::Resource("showcaseScreen")) {
                self.tx.enqueue(Job::Load(section, reply));
            }
        }
    }
}

impl Registry for Showcase {
    fn sites(&self) -> &[Site] {
        &self.sites
    }
    fn projection(&self, site: usize, content: Content<'_>) -> Projection {
        let dir = self.dir.clone();
        match (site, content) {
            (0, Content::Screen { handle }) => {
                let tx = self.tx.clone();
                Projection {
                    create: Box::new(move || Feed::open(tx.clone())),
                    frame: self.screens.lock().unwrap().lookup(handle),
                }
            }
            (1, Content::Widget { row: None }) => Projection {
                create: Box::new(move || panes::Loan::open(dir.clone())),
                frame: Some((1, self.leaves.loan.clone())),
            },
            (2, Content::Widget { row: None }) => Projection {
                create: Box::new(move || Quiz::open(dir.clone())),
                frame: Some((1, self.leaves.quiz.clone())),
            },
            (3 | 4, Content::Widget { row: None }) => {
                let leaves = self.leaves.clone();
                Projection {
                    create: Box::new(move || {
                        Box::new(Static {
                            view: Region::new(),
                            leaves: leaves.clone(),
                            diagram: site == 3,
                        })
                    }),
                    frame: Some((1, Arc::from([]))),
                }
            }
            _ => unreachable!("compiled showcase registry mismatch"),
        }
    }
}

struct Static {
    view: Region,
    leaves: Arc<frames::Leaves>,
    diagram: bool,
}
impl Pane for Static {
    fn widget(&self) -> Widget {
        self.view.root.clone().upcast()
    }
    fn present(&mut self, _rev: u64, _data: &[u8]) -> bool {
        if self.diagram {
            show_diagrams(&self.view.root, &self.leaves).is_ok()
        } else {
            show_preview(&self.view.root);
            true
        }
    }
}

struct Feed {
    root: Widget,
    state: Rc<RefCell<Live>>,
}

struct Live {
    host: WidgetHost,
    feed: RemoteRegion,
    view: Region,
    tx: Sender,
    turn: u64,
    busy: bool,
}

impl Feed {
    fn open(tx: Sender) -> Box<dyn Pane> {
        let view = Region::new();
        Box::new(Self {
            root: panes::pane(&view),
            state: Rc::new(RefCell::new(Live {
                view,
                tx,
                host: WidgetHost::new(1),
                feed: screen(),
                turn: 0,
                busy: false,
            })),
        })
    }

    fn publish(state: &Rc<RefCell<Live>>, data: &[u8]) -> bool {
        {
            let Live {
                host, feed, turn, ..
            } = &mut *state.borrow_mut();
            *turn += 1;
            if host.feed_screen(feed, *turn, data).is_err()
                || host.acknowledge_committed_revision().is_none()
            {
                return false;
            }
        }
        Self::draw(state);
        true
    }

    fn draw(state: &Rc<RefCell<Live>>) {
        let weak = Rc::downgrade(state);
        let Live { view, feed, .. } = &mut *state.borrow_mut();
        view.mount(
            &feed.projected,
            |c, s| format!("Scratchpad  ·  {} local taps", clicks(feed, c, s)),
            move |event| {
                if let Some(state) = weak.upgrade() {
                    Self::activate(&state, event);
                }
            },
        );
    }

    fn activate(state: &Rc<RefCell<Live>>, event: Input) {
        let mut live = state.borrow_mut();
        if live.busy {
            return;
        }
        let rev = live.feed.projected.revision;
        match event {
            Input::Island(component, slot, revision) if revision == rev => {
                let count = clicks(&live.feed, &component, &slot) + 1.;
                if live
                    .feed
                    .set_island_local_state(&component, &slot, "clicks", ScalarValue::Number(count))
                    .is_ok()
                {
                    drop(live);
                    Self::draw(state);
                }
            }
            Input::Press(node, revision) if revision == rev => {
                let Ok(action) = live.feed.invoke_server_action(node.into()) else {
                    return;
                };
                let Some(request) = Request::action(&action.action_name) else {
                    return;
                };
                let (reply, answer) = oneshot::channel();
                if !live
                    .tx
                    .enqueue(Job::Action(request, live.feed.skeleton_id, reply))
                {
                    return;
                }
                live.busy = true;
                let weak = Rc::downgrade(state);
                glib::spawn_future_local(async move {
                    let data = answer.await;
                    let Some(state) = weak.upgrade() else { return };
                    state.borrow_mut().busy = false;
                    if let Ok(bytes) = data {
                        if state.borrow().feed.projected.revision == revision {
                            Self::publish(&state, &bytes);
                        }
                    }
                });
            }
            _ => (),
        }
    }
}

impl Pane for Feed {
    fn widget(&self) -> Widget {
        self.root.clone()
    }
    fn present(&mut self, _revision: u64, data: &[u8]) -> bool {
        Self::publish(&self.state, data)
    }
}

struct Quiz {
    dir: std::path::PathBuf,
    root: Widget,
    view: Rc<RefCell<Region>>,
}
impl Quiz {
    fn open(dir: std::path::PathBuf) -> Box<dyn Pane> {
        let view = Region::new();
        Box::new(Self {
            dir,
            root: panes::pane(&view),
            view: Rc::new(RefCell::new(view)),
        })
    }
    fn draw(
        view: &Rc<RefCell<Region>>,
        model: Rc<RefCell<(WidgetHost, WidgetRegion)>>,
        notice: Option<String>,
    ) {
        let weak = Rc::downgrade(view);
        let active = model.clone();
        let mut target = view.borrow_mut();
        target.mount(
            &model.borrow().1.projected,
            |_, _| String::new(),
            move |event| {
                let Input::Press(node, rev) = event else {
                    return;
                };
                let Some(view) = weak.upgrade() else { return };
                let notice = {
                    let (host, quiz) = &mut *active.borrow_mut();
                    if quiz.projected.revision != rev {
                        return;
                    }
                    let Ok(event) = press_quiz(host, quiz, node, rev) else {
                        return;
                    };
                    event
                };
                Self::draw(&view, active.clone(), notice);
            },
        );
        if let Some(text) = notice {
            target.root.append(&label(&text, "status"));
        }
    }
}
impl Pane for Quiz {
    fn widget(&self) -> Widget {
        self.root.clone()
    }
    fn present(&mut self, _revision: u64, data: &[u8]) -> bool {
        let path = self.dir.join("quiz-ledger");
        let mut host = WidgetHost::with_quarantine_path(3, path);
        let Ok(quiz) = mounted(&mut host, 3, data) else {
            return false;
        };
        if !matches!(quiz.state, WidgetRenderState::Mounted { .. }) {
            return false;
        }
        Self::draw(&self.view, Rc::new(RefCell::new((host, quiz))), None);
        true
    }
}
