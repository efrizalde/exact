#[path = "../../../src/samples/drawing.rs"]
mod drawing;
#[path = "../../../src/samples/frames.rs"]
mod frames;
#[path = "../../../src/samples/region.rs"]
#[expect(dead_code, reason = "Only the Assistant registers an editor island")]
mod region;
#[path = "../../../src/samples/widgets.rs"]
mod widgets;
#[cfg(test)]
use exact_core::sub_arena::{SubArenaId, SubArenaQuota};
use exact_sdui_host::{RemoteRegion, WidgetHost, WidgetRegion};
#[cfg(test)]
use exact_sdui_server::demo;
use exact_sdui_wire::ScalarValue;
use frames::{with_service, Leaves, Request};
use futures_channel::mpsc::{unbounded, UnboundedSender};
use futures_util::{
    future::{select, Either},
    StreamExt,
};
use gtk4::{glib, prelude::*, Label, Stack, Window};
use region::{button, column, label, Input, Region};
use std::{io, sync::mpsc};
use widgets::*;
struct Model {
    host: WidgetHost,
    feed: RemoteRegion,
    loan: WidgetRegion,
    quiz: WidgetRegion,
    turn: u64,
    busy: bool,
}

impl Model {
    fn open(mut host: WidgetHost, leaves: &frames::Leaves) -> Result<Self, String> {
        let loan = mounted(&mut host, 2, &leaves.loan)?;
        let quiz = mounted(&mut host, 3, &leaves.quiz)?;
        Ok(Self {
            host,
            feed: screen(),
            loan,
            quiz,
            turn: 0,
            busy: false,
        })
    }

    fn request(&mut self, sender: &Sender, request: Request) -> Result<(), String> {
        if !self.busy {
            sender
                .try_send((request, self.feed.skeleton_id))
                .map_err(error)?;
            self.busy = true;
        }
        Ok(())
    }

    fn accept(&mut self, data: &[u8]) -> Result<(), String> {
        if !self.busy {
            return Err("unsolicited screen".into());
        }
        self.turn += 1;
        self.host
            .feed_screen(&mut self.feed, self.turn, data)
            .map_err(error)?;
        self.host
            .acknowledge_committed_revision()
            .ok_or("missing screen commit")?;
        self.busy = false;
        Ok(())
    }
    fn clicks(&self, component: &str, slot: &str) -> f64 {
        clicks(&self.feed, component, slot)
    }
    fn remote(&mut self, action: Input, sender: &Sender) -> Result<(), String> {
        if self.busy {
            return Ok(());
        }
        match action {
            Input::Press(id, rev) if rev == self.feed.projected.revision => {
                let name = self
                    .feed
                    .invoke_server_action(id.into())
                    .map_err(error)?
                    .action_name;
                self.request(
                    sender,
                    Request::action(&name).ok_or("unknown service action")?,
                )?;
            }
            Input::Island(component, slot, rev) if rev == self.feed.projected.revision => {
                let n = self.clicks(&component, &slot) + 1.;
                self.feed
                    .set_island_local_state(&component, &slot, "clicks", ScalarValue::Number(n))
                    .map_err(error)?;
            }
            _ => (),
        }
        Ok(())
    }
    fn edit(&mut self, cell: u16, value: f64) -> Result<(), String> {
        self.loan
            .set_cell(&mut self.host, cell, ScalarValue::Number(value))
            .map_err(error)?;
        self.host.acknowledge_committed_revision();
        Ok(())
    }
    fn quiz(&mut self, node: u16, rev: u32) -> Result<Option<String>, String> {
        press_quiz(&mut self.host, &mut self.quiz, node, rev)
    }
}

enum Event {
    Feed(Input),
    Section(u8),
    Loan(Input),
    Quiz(Input),
    Close,
}

fn emit(tx: &UnboundedSender<Event>, event: Event) {
    let _ = tx.unbounded_send(event);
}

struct Pages {
    stack: Stack,
    feed: Region,
    loan: Region,
    quiz: Region,
    status: Label,
    notice: Label,
    input: UnboundedSender<Event>,
}

impl Pages {
    fn show_feed(&mut self, model: &Model) {
        let tx = self.input.clone();
        self.feed.mount(
            &model.feed.projected,
            |c, s| format!("Scratchpad  ·  {} local taps", model.clicks(c, s)),
            move |event| emit(&tx, Event::Feed(event)),
        );
    }
    fn show_quiz(&mut self, model: &Model) {
        let tx = self.input.clone();
        self.quiz.mount(
            &model.quiz.projected,
            |_, _| String::new(),
            move |event| emit(&tx, Event::Quiz(event)),
        );
    }
    fn show_loan(&self, model: &Model) -> Result<(), String> {
        let chart = if self.loan.chart.is_some() {
            model
                .loan
                .lower_charts(drawing::WIDTH, drawing::HEIGHT)
                .map_err(error)?
                .into_iter()
                .next()
        } else {
            None
        };
        self.loan.update(&model.loan.projected, chart)
    }
    fn interact(&mut self, model: &mut Model, input: Event, sender: &Sender) -> Result<(), String> {
        match (self.stack.visible_child_name().as_deref(), input) {
            (Some("feed"), Event::Section(page)) => {
                model.request(sender, Request::Section(page))?
            }
            (Some("feed"), Event::Feed(action)) => {
                model.remote(action, sender)?;
                if !model.busy {
                    self.show_feed(model);
                }
            }
            (Some("loan"), Event::Loan(Input::Slide(cell, n))) => {
                model.edit(cell, n)?;
                self.show_loan(model)?;
            }
            (Some("quiz"), Event::Quiz(Input::Press(id, rev))) => {
                let notice = model.quiz(id, rev)?;
                self.notice.set_text(&notice.unwrap_or_default());
                self.show_quiz(model);
            }
            _ => (),
        }
        Ok(())
    }
}

#[path = "window.rs"]
mod window;

async fn display(
    sender: &Sender,
    mut updates: futures_channel::mpsc::UnboundedReceiver<Update>,
    host: WidgetHost,
) -> Result<(), String> {
    let Some(Update::Leaves(leaves)) = updates.next().await else {
        return Err("missing showcase data".into());
    };
    let mut model = Model::open(host, &leaves)?;
    let (input, mut events) = unbounded();
    let (window, mut pages) = window::create(input, leaves)?;
    let tx = pages.input.clone();
    pages.loan.mount(
        &model.loan.projected,
        |_, _| String::new(),
        move |e| emit(&tx, Event::Loan(e)),
    );
    pages.show_quiz(&model);
    pages.show_loan(&model)?;
    model.request(sender, Request::Section(0))?;
    window.present();
    loop {
        match select(events.next(), updates.next()).await {
            Either::Left((Some(Event::Close) | None, _)) => break,
            Either::Left((Some(event), _)) => pages.interact(&mut model, event, sender)?,
            Either::Right((Some(Update::Screen(data)), _)) => {
                model.accept(&data)?;
                pages.show_feed(&model);
            }
            _ => return Err("the local service stopped".into()),
        }
        // The model rejects concurrent requests. Disabling the parent would
        // also move keyboard focus out of the region on every response.
        pages.status.set_text(if model.busy {
            "Updating…"
        } else {
            "Local service"
        });
    }
    window.destroy();
    Ok(())
}

pub fn run() -> Result<(), String> {
    let arg = std::env::args().nth(1);
    if arg.as_deref() == Some("--frames") {
        return frames::serve().map_err(error);
    }
    if arg.is_some() {
        return Err("Launch the showcase without arguments".into());
    }
    glib::set_prgname(Some("org.exact.showcase"));
    gtk4::init().map_err(error)?;
    let dir = glib::user_data_dir().join("exact/showcase");
    std::fs::create_dir_all(&dir).map_err(error)?;
    let lock = std::fs::File::create(dir.join("session.lock")).map_err(error)?;
    lock.try_lock()
        .map_err(|_| "A showcase session is already open")?;
    let host = WidgetHost::with_quarantine_path(1, dir.join("widgets"));
    let (sender, updates, worker) = channel();
    let result = glib::MainContext::default().block_on(display(&sender, updates, host));
    drop(sender);
    let stopped = worker.join().map_err(|_| "showcase service failed")?;
    result.and(stopped.map_err(error))
}

#[test]
fn seeded_screen_refuses_widget_arena_and_retains_its_island() {
    let mut host = WidgetHost::new(1);
    let manifest = demo::demo_manifest();
    let mut screen = RemoteRegion::new(
        SubArenaId(1),
        manifest.envelope_digest(),
        manifest.components.iter().map(|c| c.name.clone()),
        manifest.server_actions,
    );
    let stream = |version, section| {
        demo::build_screen_x3rs_stream(section, version, version, false, None, version.into())
    };
    let first = stream(1, "overview");
    host.feed_screen(&mut screen, 1, &first).unwrap();
    assert!(screen
        .projected
        .visible_texts()
        .iter()
        .any(|s| s.contains("Overview Feed")));
    host.acknowledge_committed_revision().unwrap();
    let island = ("NoteScratchpad".to_owned(), "scratch".to_owned());
    let number = ScalarValue::Number(7.0);
    screen
        .set_island_local_state(&island.0, &island.1, "clicks", number.clone())
        .unwrap();
    let mut widget = WidgetRegion::new(SubArenaId(1), 2, 3, "Unavailable");
    assert!(widget
        .mount_skeleton_frame(
            &mut host,
            &demo::build_quiz_x3wd(),
            SubArenaQuota::SANDBOXED_DEFAULT
        )
        .is_err());
    host.feed_screen(&mut screen, 2, &stream(2, "finance"))
        .unwrap();
    host.acknowledge_committed_revision().unwrap();
    assert_eq!(screen.islands[&island].local_state["clicks"], number);
    let kept = screen.projected.clone();
    screen.cancel_stream(3);
    let unchanged = host.feed_screen(&mut screen, 3, &first).unwrap();
    assert_eq!(unchanged, screen.visible_texts());
    assert_eq!(screen.projected, kept);
    assert!(host
        .feed_screen(&mut screen, 4, &first[..first.len() / 2])
        .is_err());
    assert_eq!(screen.projected, kept);
}

#[test]
fn retired_quiz_buttons_cannot_advance_or_emit() {
    let mut model = Model::open(
        WidgetHost::new(1),
        &frames::Leaves {
            loan: demo::build_mortgage_x3wd().into(),
            quiz: demo::build_quiz_x3wd().into(),
            equation: vec![],
            diagram: vec![],
            labels: vec![],
        },
    )
    .unwrap();
    let action = |q: &WidgetRegion, prefix: &str| {
        let node = q
            .projected
            .nodes
            .iter()
            .find(|n| n.label.as_deref().is_some_and(|s| s.starts_with(prefix)))
            .unwrap();
        (node.node_idx, q.projected.revision)
    };
    for prefix in ["A:", "B:", "A:"] {
        let (id, rev) = action(&model.quiz, prefix);
        model.quiz(id, rev).unwrap();
        let kept = model.quiz.projected.clone();
        assert_ne!(rev, kept.revision);
        assert!(model.quiz(id, rev).unwrap().is_none());
        assert_eq!(kept, model.quiz.projected);
    }
    let (id, rev) = action(&model.quiz, "Emit");
    assert!(model
        .quiz
        .press_node(&mut model.host, id.into(), false)
        .is_err());
    assert!(model.quiz(id, rev).unwrap().is_some());
    let (reset, rev) = action(&model.quiz, "Restart");
    model.quiz(reset, rev).unwrap();
    assert!(model.quiz(id, rev).unwrap().is_none());
}
pub type Sender = mpsc::SyncSender<(Request, u64)>;
pub enum Update {
    Leaves(Leaves),
    Screen(Vec<u8>),
    End,
}

pub fn channel() -> (
    Sender,
    futures_channel::mpsc::UnboundedReceiver<Update>,
    std::thread::JoinHandle<io::Result<()>>,
) {
    let (send, input) = mpsc::sync_channel(1);
    let (output, updates) = futures_channel::mpsc::unbounded();
    let worker = std::thread::spawn(move || {
        let result = drive(input, |value| {
            // A window can close with one response still in flight.
            let _ = output.unbounded_send(value);
        });
        let _ = output.unbounded_send(Update::End);
        result
    });
    (send, updates, worker)
}

fn drive(input: mpsc::Receiver<(Request, u64)>, publish: impl Fn(Update)) -> io::Result<()> {
    with_service(|leaves, send| {
        publish(Update::Leaves(leaves));
        for (request, skeleton) in input {
            publish(Update::Screen(send(request, skeleton)?));
        }
        Ok(())
    })
}
