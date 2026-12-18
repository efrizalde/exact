//! One GTK session over the shared account door (LLP 1231.000 D23).
use super::*;
#[path = "account_browser.rs"]
mod browser;
use crate::{host::viewport, reads, Painted};
use backend::{Backend, Surface};
use browser::Browser;
#[path = "account_product.rs"]
mod product;
use exact_auth_door::{
    AccountDoor, DoorCapability, DoorConfig, Exchanged, Phase, RefreshTicket, Refreshing,
    SharedStore, SignInStep, SignInTicket,
};
use exact_auth_oauth::{AuthError, LoopbackHttpTransport};
use exact_engine_api::{Engine, Reply};
use exact_engine_origin::{Collecting, Origin};
use exact_origin_state::Draws;
use exact_secrets::LeasedBackend;
pub use product::run as run_product;
use std::sync::{mpsc::Receiver, Arc, Weak};
use std::time::{Duration, Instant};

#[derive(Clone, Default)]
pub(super) enum Screen {
    #[default]
    Fixed,
    Waiting,
    Active(Weak<()>),
}

impl Screen {
    pub(super) fn expired(&self) -> bool {
        matches!(self, Self::Active(screen) if screen.upgrade().is_none())
    }
}

pub(super) struct Opening {
    status: gtk4::Box,
    screen: RefCell<Screen>,
    delay: Cell<Option<glib::JoinHandle<()>>>,
}

impl Opening {
    const MESSAGE: &'static str = "Opening account…";

    fn new(root: &gtk4::Overlay) -> Self {
        let status = gtk4::Box::builder()
            .accessible_role(gtk4::AccessibleRole::Status)
            .halign(gtk4::Align::Center)
            .valign(gtk4::Align::Center)
            .can_target(false)
            .visible(false)
            .build();
        // A label with the status role loses its accessible name on GTK 4.14.
        status.append(&Label::new(Some(Self::MESSAGE)));
        root.add_overlay(&status);
        let opening = Self {
            status,
            screen: RefCell::default(),
            delay: Cell::default(),
        };
        opening.mount(&Screen::Waiting);
        opening
    }

    fn mount(&self, screen: &Screen) -> bool {
        if screen.expired() {
            return false;
        }
        let previous = self.screen.replace(screen.clone());
        if matches!(screen, Screen::Waiting) {
            if !matches!(previous, Screen::Waiting) {
                let status = self.status.clone();
                self.delay.set(Some(glib::spawn_future_local(async move {
                    glib::timeout_future(Duration::from_millis(200)).await;
                    status.set_visible(true);
                    status.announce(Self::MESSAGE, gtk4::AccessibleAnnouncementPriority::Medium);
                })));
            }
        } else {
            self.stop();
        }
        true
    }

    pub(super) fn stop(&self) {
        if let Some(delay) = self.delay.take() {
            delay.abort();
            self.status.set_visible(false);
        }
    }
}

impl GroundData {
    pub(super) fn start_account(
        &self,
        target: Option<Rc<glib::WeakRef<Window>>>,
        window: &Window,
        root: &gtk4::Overlay,
    ) {
        if let Some(target) = target {
            target.set(Some(window));
            self.opening.get_or_init(|| Opening::new(root));
        }
    }

    // An account can retire after projection but before the frame clock fires.
    pub(super) fn can_present(&self) -> bool {
        self.opening.get().is_none_or(|opening| {
            let screen = opening.screen.borrow();
            !matches!(*screen, Screen::Waiting) && !screen.expired()
        })
    }
}

impl WindowState {
    pub(super) fn mount_account(&mut self, screen: &Screen) -> bool {
        let ground = self.ground.imp();
        if let Some(opening) = ground.opening.get() {
            if !opening.mount(screen) {
                return false;
            }
        }
        if matches!(screen, Screen::Waiting) {
            ground.aim.take();
            ground.pending.take();
            ground.node.take();
            ground.shapes.borrow_mut().clear();
            self.return_to = None;
            gtk4::prelude::GtkWindowExt::set_focus(&self.window, None::<&Widget>);
        }
        true
    }
}

pub(super) fn wait(events: &Receiver<Action>, deadline: Option<f64>, now: f64) -> Action {
    let Some(at) = deadline else {
        return events.recv().unwrap_or(Action::End);
    };
    match events.recv_timeout(Duration::from_secs_f64(((at - now) / 1000.).max(0.))) {
        Ok(event) => event,
        Err(mpsc::RecvTimeoutError::Timeout) => Action::Wake,
        Err(_) => Action::End,
    }
}

enum Answer {
    Callback(SignInTicket, Result<String, AuthError>),
    Exchange(SignInTicket, Exchanged),
    Refresh(RefreshTicket, Refreshing),
    Profile(DoorCapability, Reply),
}

type Authorize = Arc<dyn Fn(&str) -> Result<String, AuthError> + Send + Sync>;

struct Session<'a, B: LeasedBackend + 'static> {
    door: AccountDoor<'a, B>,
    born: Option<(u64, Arc<()>)>,
    view: origin::Display,
    size: (u32, u32),
    zero: Instant,
    answers: Receiver<Answer>,
    send: Sender<Answer>,
    input: Sender<Action>,
    authorize: Authorize,
    endpoint: String,
    agent: ureq::Agent,
}

impl<B: LeasedBackend + 'static> Session<'_, B> {
    fn task(&self, run: impl FnOnce() -> Answer + Send + 'static) {
        let (send, input) = (self.send.clone(), self.input.clone());
        std::thread::spawn(move || {
            if send.send(run()).is_ok() {
                let _ = input.send(Action::Wake);
            }
        });
    }

    fn pump(&mut self) -> Result<(), String> {
        if let Some(engine) = self.door.engine() {
            while engine.run() != exact_engine_api::Verdict::Idle {}
        }
        for answer in self.answers.try_iter() {
            match answer {
                Answer::Callback(ticket, callback) => self.door.authorized(&ticket, callback),
                Answer::Exchange(ticket, reply) => self.door.exchanged(&ticket, reply),
                Answer::Refresh(ticket, reply) => self.door.refreshed(&ticket, reply),
                Answer::Profile(cap, reply) => self.door.deliver(&cap, reply),
            };
        }
        let outbound = self.door.take_outbound();
        for step in outbound.sign_in {
            let authorize = self.authorize.clone();
            self.task(move || {
                let ticket = step.ticket().clone();
                match step.step() {
                    SignInStep::Authorize { url } => Answer::Callback(ticket, authorize(url)),
                    SignInStep::Exchange { .. } => Answer::Exchange(
                        ticket,
                        step.exchange_with(&LoopbackHttpTransport).unwrap(),
                    ),
                }
            });
        }
        for work in outbound.refresh {
            self.task(move || {
                Answer::Refresh(
                    work.ticket().clone(),
                    work.refresh_with(&LoopbackHttpTransport),
                )
            });
        }
        let mut again = false;
        for work in outbound.requests {
            if work.method() != "GET" || work.url() != self.endpoint || !work.body().is_empty() {
                return Err("Unsupported account request".into());
            }
            let agent = self.agent.clone();
            let sent = self.door.dispatch(&work, |out| {
                let mut request = agent.get(out.url);
                for (k, v) in out.headers {
                    request = request.header(k, v);
                }
                request
            });
            match sent {
                Err(exact_engine_api::Verdict::Delayed) => {}
                Err(_) => again = true,
                Ok(request) => self.task(move || {
                    let result = request
                        .call()
                        .and_then(reads::response)
                        .unwrap_or_else(reads::failure);
                    Answer::Profile(work.capability().clone(), result)
                }),
            }
        }
        // Dispatch can start a refresh or deliver a refusal synchronously.
        // A busy store already has its own retry deadline.
        if again {
            let _ = self.input.send(Action::Wake);
        }
        if !outbound.calls.is_empty() {
            return Err("Unsupported account source".into());
        }
        if self.door.failure().is_some() {
            return Err("Cannot open the account view".into());
        }
        let generation = self.door.generation();
        if self.born.as_ref().is_some_and(|(g, _)| *g != generation)
            || self.door.engine_ref().is_none()
        {
            self.born = None;
            self.view = origin::Display::default();
        }
        // Mount only once the first read can accompany the account. Later writes
        // leave the current editor mounted while their replies are outstanding.
        if self.born.is_none() && self.door.phase() == Phase::Inside && !self.door.read_landed() {
            return Ok(());
        }
        if let Some(engine) = self.door.engine() {
            if self.born.is_none() {
                self.born = Some((generation, Arc::new(())));
                origin::clock(engine, self.zero)?;
                engine.resize(viewport(self.size));
            }
            self.view.update(engine)?;
        }
        Ok(())
    }
}

impl<B: LeasedBackend + 'static> Backend for Session<'_, B> {
    fn screen(&self) -> Screen {
        match &self.born {
            Some((_, live)) => Screen::Active(Arc::downgrade(live)),
            None => Screen::Waiting,
        }
    }

    fn surface(&self) -> Surface<'_> {
        self.view.surface(
            self.door.engine_ref().expect("active account view"),
            self.size,
        )
    }

    fn provider(&self) -> &impl Http {
        &()
    }

    fn stale(&self) -> bool {
        self.view.dirty
    }

    fn hold(&mut self) {
        self.view.held = true;
        self.view.dirty = false;
    }

    fn present(
        &mut self,
        painted: Painted,
        _: &[exact_image_api::ImageSize],
    ) -> Result<(), String> {
        if let Some(engine) = self.door.engine() {
            self.view.present(engine, painted);
        }
        self.settle()
    }

    fn settle(&mut self) -> Result<(), String> {
        origin::timed(self.zero, || self.pump())?
    }

    fn take_change(&mut self, target: Target, serial: u64) -> Option<String> {
        self.view.take_change(target, serial)
    }

    #[cfg(feature = "commands")]
    fn pick_files(&mut self, target: Target, wire: &str) -> Result<bool, String> {
        let screen = self.screen();
        let Some(engine) = self.door.engine() else {
            return Ok(false);
        };
        let accepted = origin::timed(self.zero, || self.view.pick_files(engine, target, wire))??;
        self.settle()?;
        Ok(accepted && !screen.expired())
    }

    fn input(&mut self, action: Action) -> Result<(), String> {
        if let Some(engine) = self.door.engine() {
            self.view.input(engine, &mut self.size, action)?;
        } else if let Action::Size(w, h) = action {
            self.size = worker::dimensions(w, h)?;
        }
        self.settle()
    }

    fn deadline(&mut self) -> Option<f64> {
        self.door
            .deadline()
            .map(|at| at.saturating_duration_since(self.zero).as_secs_f64() * 1000.)
    }

    fn wake(&mut self, _: f64) -> Result<(), String> {
        self.settle()
    }

    fn finish(
        self,
        events: &Receiver<Action>,
        #[cfg(feature = "commands")] _: &super::windows::Ticket,
    ) -> Result<(), String> {
        if let Some(closing) = self.door.begin_close() {
            origin::drain(closing, events)?;
        }
        Ok(())
    }
}

fn present(
    config: DoorConfig,
    open: impl FnOnce() -> Result<SharedStore<exact_secrets::LinuxStore>, String> + Send + 'static,
    browser: Browser,
    name: String,
    options: Options,
) -> Result<(), String> {
    let Browser {
        route,
        window: target,
    } = browser;
    let (send, notices) = unbounded();
    let dialogs = browser::listen(target.clone(), notices);
    let authorize: Authorize = Arc::new(move |url| route.authorize(url, &send));
    let result = window(
        name,
        Options {
            account_window: Some(target),
            ..options
        },
        move |font, channels| {
            let Some((store, size)) = open_at_size(&channels.events, open)? else {
                return Ok(());
            };
            let input = channels.input.clone();
            let _changes = store
                .backend()
                .watch(move || {
                    let _ = input.send(Action::Wake);
                })
                .map_err(|e| e.to_string())?;
            run(config, &store, authorize, font, channels, size)
        },
    );
    dialogs.abort();
    result
}

// No controls are mounted yet. A wake can precede the first viewport, and
// opening the provider can outlast a resize or a request to close.
fn open_at_size<T>(
    events: &Receiver<Action>,
    open: impl FnOnce() -> Result<T, String>,
) -> Result<Option<(T, (u32, u32))>, String> {
    let mut size = loop {
        match events.recv() {
            Ok(Action::Size(w, h)) => break worker::dimensions(w, h)?,
            Ok(Action::End) | Err(_) => return Ok(None),
            _ => {}
        }
    };
    let store = open()?;
    loop {
        match events.try_recv() {
            Ok(Action::Size(w, h)) => size = worker::dimensions(w, h)?,
            Ok(Action::End) | Err(mpsc::TryRecvError::Disconnected) => return Ok(None),
            Err(mpsc::TryRecvError::Empty) => return Ok(Some((store, size))),
            _ => {}
        }
    }
}

fn run<B: LeasedBackend + 'static>(
    config: DoorConfig,
    store: &SharedStore<B>,
    authorize: Authorize,
    font: text::Font,
    channels: worker::Channels,
    size: (u32, u32),
) -> Result<(), String> {
    let endpoint = format!("{}/api/me", config.auth.issuer);
    let zero = Instant::now();
    let row = font.row;
    let opener: exact_auth_door::Opener = Rc::new(move |selection, launch| {
        let links = api::account::links(selection.plan().plan());
        Collecting::from_styled_selection(
            selection,
            1,
            Box::new(font.measurer()),
            viewport(size),
            links,
            Origin {
                app_id: launch.app_id,
                epoch: launch.epoch,
                draws: Draws::Live(Box::new(origin::draw)),
            },
        )
    });
    let tx = channels.input.clone();
    let wake = Arc::new(move || {
        let _ = tx.send(Action::Wake);
    });
    let door = origin::timed(zero, || AccountDoor::open(config, store, opener, wake))??;
    let (send, answers) = mpsc::channel();
    let mut session = Session {
        door,
        born: None,
        view: Default::default(),
        size,
        zero,
        answers,
        send,
        input: channels.input.clone(),
        authorize,
        endpoint,
        agent: reads::agent(),
    };
    session.settle()?;
    worker::drive::<false, _>(
        session,
        Default::default(),
        Default::default(),
        api::Images::default(),
        row,
        zero,
        channels,
        #[cfg(feature = "signed-live")]
        None,
    )
}

#[cfg(test)]
#[path = "../../trials/gtk/account_fixture.rs"]
mod fixture;
#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
