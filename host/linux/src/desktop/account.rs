//! One GTK session over the shared account door (LLP 1231.000 D23).
use super::*;
#[path = "account_browser.rs"]
mod browser;
use crate::{host::viewport, reads, Painted};
use backend::{Backend, Surface};
use browser::Browser;
#[path = "account_product.rs"]
mod product;
use api::account::Transport;
use exact_auth_door::{
    AccountDoor, DoorCapability, DoorConfig, Exchanged, Phase, RefreshTicket, Refreshing,
    SharedStore, SignInStep, SignInTicket,
};
use exact_auth_oauth::AuthError;
use exact_engine_api::{Engine, Reply};
use exact_engine_origin::{Collecting, Origin};
use exact_origin_state::{
    time::{launching_with, WallPoll},
    Draws,
};
use exact_secrets::LeasedBackend;
pub use product::run as run_product;
#[cfg(feature = "script")]
pub use product::run_script as run_script_product;
use std::sync::{mpsc::Receiver, Arc};
use std::time::Duration;

pub(super) use super::opening::Screen;

pub(super) fn wait(
    events: &Receiver<Action>,
    frames: &UnboundedSender<Result<Frame, String>>,
    host: &mut impl Backend,
    now: f64,
) -> Action {
    if let Some(prompt) = host.recovery() {
        let frame = Frame {
            refusal: Some(Box::new(prompt)),
            ..Default::default()
        };
        if frames.unbounded_send(Ok(frame)).is_err() {
            return Action::End;
        }
    }
    let Some(at) = host.deadline() else {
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

fn profile(reply: Reply, subject: &str) -> Reply {
    // A 401 belongs to the account door, which can refresh and resend once.
    if let Reply::Response {
        status: 200..=299,
        body,
        ..
    } = &reply
    {
        if !api::account::profile_matches(body, subject) {
            return reads::refused("Profile does not match the signed-in account");
        }
    }
    reply
}

#[cfg(feature = "script")]
type Calls = script::AccountCalls<DoorCapability>;

type Authorize = Arc<dyn Fn(&str) -> Result<String, AuthError> + Send + Sync>;

struct Session<'a, B: LeasedBackend + 'static> {
    #[cfg(feature = "script")]
    calls: Option<Calls>,
    door: AccountDoor<'a, B>,
    born: Option<(u64, Arc<()>)>,
    view: origin::Display,
    size: (u32, u32),
    wall: WallPoll,
    timed: bool,
    answers: Receiver<Answer>,
    send: Sender<Answer>,
    input: Sender<Action>,
    authorize: Authorize,
    transport: Transport,
    endpoint: String,
    agent: ureq::Agent,
    dev: bool,
    prompt: u64,
    retry_generation: Option<u64>,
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

    fn dispatch_calls(
        &mut self,
        work: Vec<exact_engine_api::Call<DoorCapability>>,
    ) -> Result<(), String> {
        #[cfg(feature = "script")]
        if let Some(calls) = &mut self.calls {
            let generation = self.door.generation();
            let mut work = work;
            // Dispatching a credentialed request can retire the same batch.
            work.retain(|call| call.capability.generation() == generation);
            calls.dispatch(generation, work, &self.input);
            return Ok(());
        }
        if !work.is_empty() {
            return Err("Unsupported account source".into());
        }
        Ok(())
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
        #[cfg(feature = "script")]
        if let Some(calls) = &mut self.calls {
            calls.drain(|capability, reply| {
                self.door.deliver(&capability, reply);
            });
        }
        let outbound = self.door.take_outbound();
        if self
            .retry_generation
            .is_some_and(|g| g != self.door.generation())
        {
            self.retry_generation = None;
        }
        if let Some(why) = self.door.refused_start() {
            if self.dev || why.retry() == exact_origin_start::Retry::Never {
                return Err(why.message());
            }
            // The outside engine may still say signed in. Its controls must never
            // represent a partition that failed to open.
            self.born = None;
            self.view = origin::Display::default();
            return self.dispatch_calls(Vec::new());
        }
        let transport = self.transport;
        for step in outbound.sign_in {
            let authorize = self.authorize.clone();
            self.task(move || {
                let ticket = step.ticket().clone();
                match step.step() {
                    SignInStep::Authorize { url } => Answer::Callback(ticket, authorize(url)),
                    SignInStep::Exchange { .. } => {
                        Answer::Exchange(ticket, step.exchange_with(&transport).unwrap())
                    }
                }
            });
        }
        for work in outbound.refresh {
            self.task(move || {
                Answer::Refresh(work.ticket().clone(), work.refresh_with(&transport))
            });
        }
        let mut again = false;
        for work in outbound.requests {
            if work.method() != "GET" || work.url() != self.endpoint || !work.body().is_empty() {
                return Err("Unsupported account request".into());
            }
            let subject = self.door.snapshot().subject.clone();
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
                    Answer::Profile(work.capability().clone(), profile(result, &subject))
                }),
            }
        }
        // Dispatch can start a refresh or deliver a refusal synchronously.
        // A busy store already has its own retry deadline.
        if again {
            let _ = self.input.send(Action::Wake);
        }
        self.dispatch_calls(outbound.calls)?;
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
                self.timed = origin::clock(engine, self.wall.origin)?;
                engine.resize(viewport(self.size));
            }
            self.view.update(engine)?;
        }
        Ok(())
    }
}

impl<B: LeasedBackend + 'static> Backend for Session<'_, B> {
    fn recovery(&mut self) -> Option<origin::startup::Prompt> {
        let why = self.door.refused_start()?;
        if self.retry_generation.is_some() {
            return None;
        }
        self.prompt += 1;
        self.retry_generation = Some(self.door.generation());
        let message = match why.why {
            exact_origin_start::Why::Silent => {
                "Storage is taking too long. Wait for it to finish, then retry.".into()
            }
            exact_origin_start::Why::Store(exact_partition_writer::Refused::Store(
                exact_store_api::Refusal::Busy,
            )) => "The account is still open. Close any other window using it, then retry.".into(),
            _ => why.message(),
        };
        Some(origin::startup::Prompt {
            id: self.prompt,
            message,
        })
    }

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

    #[cfg(feature = "commands")]
    fn aim(&mut self) -> Vec<(u32, crate::host::Aimed)> {
        std::mem::take(&mut self.view.aim)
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
        let now = self.wall.origin.elapsed().as_secs_f64() * 1000.;
        wall::refresh_collection(&mut self.wall, now, self.door.engine())?;
        launching_with(self.wall.launch(), || self.pump())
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
        let accepted = launching_with(self.wall.launch(), || {
            self.view.pick_files(engine, target, wire)
        })?;
        self.settle()?;
        Ok(accepted && !screen.expired())
    }

    fn input(&mut self, action: Action) -> Result<(), String> {
        if let Action::Retry(id) = action {
            if id == self.prompt {
                if let Some(generation) = self.retry_generation.take() {
                    self.door.retry_start(generation);
                    return self.settle();
                }
            }
            return Ok(());
        }
        if let Some(engine) = self.door.engine() {
            self.view.input(engine, &mut self.size, action)?;
        } else if let Action::Size(w, h) = action {
            self.size = worker::dimensions(w, h)?;
        }
        self.settle()
    }

    fn deadline(&mut self) -> Option<f64> {
        let due = self
            .door
            .deadline()
            .map(|at| at.saturating_duration_since(self.wall.origin).as_secs_f64() * 1000.);
        if self.timed && self.born.is_some() {
            self.wall.deadline(due)
        } else {
            due
        }
    }

    fn wake(&mut self, _: f64) -> Result<(), String> {
        self.settle()
    }

    fn finish(
        self,
        events: &Receiver<Action>,
        #[cfg(feature = "commands")] _: &super::windows::Ticket,
    ) -> Result<(), String> {
        #[cfg(feature = "script")]
        drop(self.calls);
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
    #[cfg(feature = "script")] script: Option<(exact_plan::Plan, Vec<u8>)>,
) -> Result<(), String> {
    let Browser {
        route,
        window: target,
    } = browser;
    let (send, notices) = unbounded();
    let dialogs = browser::listen(target.clone(), notices);
    let authorize: Authorize = Arc::new(move |url| route.authorize(url, &send));
    let dev = options.dev;
    let result = window(
        name,
        Options {
            collection: Some(opening::Collection::Account(target)),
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
            #[cfg(feature = "script")]
            let calls = script
                .map(|(plan, module)| Calls::open(plan, module))
                .transpose()?;
            run(
                config,
                &store,
                authorize,
                font,
                channels,
                size,
                dev,
                #[cfg(feature = "script")]
                calls,
            )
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
    dev: bool,
    #[cfg(feature = "script")] calls: Option<Calls>,
) -> Result<(), String> {
    let transport = Transport::for_issuer(&config.auth.issuer)?;
    let endpoint = format!("{}/api/me", config.auth.issuer);
    let wall = WallPoll::start(wall::read)?;
    let zero = wall.origin;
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
    let door = launching_with(wall.launch(), || {
        AccountDoor::open(config, store, opener, wake)
    })?;
    let (send, answers) = mpsc::channel();
    let mut session = Session {
        #[cfg(feature = "script")]
        calls,
        door,
        born: None,
        view: Default::default(),
        size,
        wall,
        timed: false,
        answers,
        send,
        input: channels.input.clone(),
        authorize,
        transport,
        endpoint,
        agent: reads::agent(),
        dev,
        prompt: 0,
        retry_generation: None,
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
