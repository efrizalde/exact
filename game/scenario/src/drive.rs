use crate::{Expect, Line, Origin, Scenario, Step};
use exact_game_core::{data, Game, Identity, Inbound, InputEvent, InputKind, Player, Sim, Tick};
#[derive(Clone, Debug, PartialEq, exact_game_core::Data)]
pub struct DriveInput {
    pub enqueue: Tick,
    pub event: InputEvent,
}
#[derive(Clone, Debug, PartialEq, exact_game_core::Data)]
pub struct Drive {
    #[data(owned)]
    pub arguments: Vec<u8>,
    pub seed: u64,
    pub identity: Identity,
    #[data(owned)]
    pub inputs: Vec<DriveInput>,
    #[data(owned)]
    pub pins: Vec<DrivePin>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, exact_game_core::Data)]
pub struct DrivePin {
    pub tick: Tick,
    pub input_cursor: u64,
}
impl Drive {
    pub fn encode(&self) -> Vec<u8> {
        data::encode(self)
    }
    fn check_pins(&self, start: Tick) -> Result<(), String> {
        let Some(first) = self.pins.first() else {
            return Err("The replay has no checkpoint. Add \
                `.expect(exact_game_scenario::Expect::pin(Default::default()))` \
                after the last step in `drive()` to compare that tick across targets."
                .into());
        };
        if first.tick < start || self.pins.windows(2).any(|p| p[0].tick >= p[1].tick) {
            return Err(format!(
                "Place replay pins at distinct, increasing ticks starting at tick {} or later.",
                start.0
            ));
        }
        Ok(())
    }
    fn push(&mut self, enqueue: Tick, player: Player, kind: InputKind) {
        let event = InputEvent {
            at: enqueue,
            player,
            kind,
        };
        self.inputs.push(DriveInput { enqueue, event });
    }
}
impl Scenario {
    pub fn drive(&self) -> Result<Drive, String> {
        let start = self
            .start
            .as_ref()
            .ok_or("scenario has no start; construct it with `Scenario::new`")?;
        let Origin::New {
            arguments,
            seed,
            identity,
        } = &start.origin
        else {
            return Err("portable drive needs a new-world start; use arguments and seed".into());
        };
        let mut drive = Drive {
            arguments: arguments.clone(),
            seed: *seed,
            identity: *identity,
            inputs: Vec::new(),
            pins: Vec::new(),
        };
        let mut tick = Tick(0);
        for line in &self.lines {
            match line {
                Line::Step(Step::Press { player, action }) => {
                    drive.push(tick, *player, InputKind::Pressed(action.clone()));
                    drive.push(tick, *player, InputKind::Released(action.clone()));
                    tick.0 = tick.0.wrapping_add(1);
                }
                Line::Step(Step::Release { player, action }) => {
                    drive.push(tick, *player, InputKind::Released(action.clone()));
                    tick.0 = tick.0.wrapping_add(1);
                }
                Line::Step(Step::Hold {
                    player,
                    action,
                    ticks,
                }) => {
                    drive.push(tick, *player, InputKind::Pressed(action.clone()));
                    tick.0 = tick.0.wrapping_add(*ticks);
                    drive.push(tick, *player, InputKind::Released(action.clone()));
                }
                Line::Step(Step::Message {
                    player,
                    topic,
                    payload,
                }) => {
                    drive.push(
                        tick,
                        *player,
                        InputKind::Message(Inbound {
                            topic: topic.clone(),
                            payload: payload.clone(),
                        }),
                    );
                    tick.0 = tick.0.wrapping_add(1);
                }
                Line::Step(Step::Axis {
                    player,
                    name,
                    value,
                }) => {
                    drive.push(tick, *player, InputKind::Axis(name.clone(), *value));
                    tick.0 = tick.0.wrapping_add(1);
                }
                Line::Step(Step::Advance(ticks) | Step::CheckpointRestore { ticks }) => {
                    tick.0 = tick.0.wrapping_add(*ticks);
                }
                Line::Step(Step::Rollback { ticks, inputs }) => {
                    for input in inputs {
                        drive.push(
                            Tick(tick.0.wrapping_add(input.after)),
                            input.player,
                            input.kind.clone(),
                        );
                    }
                    tick.0 = tick.0.wrapping_add(*ticks);
                }
                Line::Step(Step::SaveLoad | Step::RecordReplay) => {}
                Line::Step(Step::Pointer {
                    player,
                    view,
                    phase,
                    point,
                }) => {
                    let spec = start
                        .views
                        .iter()
                        .find(|known| known.id == *view)
                        .ok_or_else(|| format!("view {view} is absent"))?;
                    drive.push(
                        tick,
                        *player,
                        InputKind::Pointer(spec.pointer(*phase, *point)),
                    );
                    tick.0 = tick.0.wrapping_add(1);
                }
                Line::Step(Step::Wait { .. }) => {
                    return Err("portable drive cannot wait; use a fixed tick count".into());
                }
                Line::Expect(Expect::Pin(_)) => drive.pins.push(DrivePin {
                    tick,
                    input_cursor: drive.inputs.len() as u64,
                }),
                Line::Expect(_) => {}
            }
        }
        drive.check_pins(Tick(0))?;
        Ok(drive)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, exact_game_core::Data)]
pub struct DriveHash {
    pub tick: Tick,
    pub world: u64,
    pub emitted: u64,
}
/// How a drive's history is run. A proof runs all three on every architecture and
/// holds their pins equal (LLP 1183.001 A3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum History {
    /// One world, from its start to the last pin.
    Uninterrupted,
    /// At its start and at every pin, before the pin is read, the world is saved and
    /// loaded back, and the loaded world is the one driven on.
    Loaded,
    /// The drive is run to its last pin, and then a world is started again from the
    /// same arguments and seed in the same process and driven whole: its pins are the
    /// ones given.
    Restarted,
}

impl History {
    /// Every history, in the order a proof runs them.
    pub const ALL: [History; 3] = [History::Uninterrupted, History::Loaded, History::Restarted];

    /// The word a drive example and the proof's script name it by.
    pub fn name(self) -> &'static str {
        match self {
            History::Uninterrupted => "uninterrupted",
            History::Loaded => "loaded",
            History::Restarted => "restarted",
        }
    }

    /// The history a word names, if it names one.
    pub fn named(name: &str) -> Option<History> {
        History::ALL
            .into_iter()
            .find(|history| history.name() == name)
    }
}

/// How a history loads a save back.
type Load<'a> = &'a dyn Fn(&[u8]) -> Result<Sim, String>;

pub fn drive<G: Game>(bytes: &[u8]) -> Result<Vec<DriveHash>, String> {
    drive_history::<G>(bytes, History::Uninterrupted)
}

/// Runs an encoded drive as `history` and gives each pin's hashes. A save that does
/// not load back is refused with the tick it was made at.
pub fn drive_history<G: Game>(bytes: &[u8], history: History) -> Result<Vec<DriveHash>, String> {
    drive_history_with::<G>(bytes, history, &|save| {
        Sim::load::<G>(save).map_err(|error| error.to_string())
    })
}

/// As [`drive_history`], with the call that loads a save back: a check gives one that
/// loads wrongly, and sees the loaded history's pins differ.
#[doc(hidden)]
pub fn drive_history_with<G: Game>(
    bytes: &[u8],
    history: History,
    load: Load,
) -> Result<Vec<DriveHash>, String> {
    let drive: Drive = data::decode(bytes).map_err(|error| error.to_string())?;
    let start = || {
        let args = data::decode::<G::Args>(&drive.arguments).map_err(|e| e.to_string())?;
        Sim::new::<G>(args, drive.seed, drive.identity).map_err(|e| e.to_string())
    };
    if history == History::Restarted {
        continue_drive(start()?, &drive, None)?;
    }
    continue_drive(
        start()?,
        &drive,
        (history == History::Loaded).then_some(load),
    )
}
/// Drives a kept save with its content source. Input ticks and pins are absolute.
/// Refuses inputs before the saved tick and any malformed drive, as `drive` does.
pub fn drive_from_save<G: Game>(
    save: &[u8],
    bytes: &[u8],
    source: &exact_game_core::Content,
) -> Result<Vec<DriveHash>, String> {
    let drive = data::decode::<Drive>(bytes).map_err(|e| e.to_string())?;
    let sim = Sim::load_with::<G>(save, source).map_err(|e| e.to_string())?;
    continue_drive(sim, &drive, None)
}
/// Drives `sim` to each pin. With `load`, the world is saved and loaded back where it
/// starts and at each pin, once the pin's input is enqueued and before it is read.
fn continue_drive(
    mut sim: Sim,
    drive: &Drive,
    load: Option<Load>,
) -> Result<Vec<DriveHash>, String> {
    drive.check_pins(sim.tick())?;
    if drive.inputs.windows(2).any(|p| p[0].enqueue > p[1].enqueue) {
        return Err("drive inputs must be ordered by enqueue tick; order the script".into());
    }
    let loaded = |sim: Sim| match load {
        None => Ok(sim),
        Some(load) => load(&sim.save()).map_err(|error| {
            let tick = sim.tick().0;
            format!("the save made at tick {tick} did not load back: {error}")
        }),
    };
    sim = loaded(sim)?;
    let mut next = 0;
    let mut hashes = Vec::with_capacity(drive.pins.len());
    for pin in &drive.pins {
        let cursor = usize::try_from(pin.input_cursor)
            .ok()
            .filter(|cursor| *cursor >= next && *cursor <= drive.inputs.len())
            .ok_or("drive pin input cursor is invalid; encode the scenario again")?;
        while sim.tick() < pin.tick {
            enqueue(&mut sim, &drive.inputs[..cursor], &mut next)?;
            sim.step(1);
            if sim.tick() <= pin.tick && sim.is_paused() {
                return Err(format!("drive paused at tick {}; resume it", sim.tick().0));
            }
        }
        enqueue(&mut sim, &drive.inputs[..cursor], &mut next)?;
        if next != cursor {
            return Err("drive pin precedes one of its inputs; encode the scenario again".into());
        }
        sim = loaded(sim)?;
        hashes.push(DriveHash {
            tick: pin.tick,
            world: sim.hash(),
            emitted: sim.emitted_digest(),
        });
    }
    Ok(hashes)
}
fn enqueue(sim: &mut Sim, inputs: &[DriveInput], next: &mut usize) -> Result<(), String> {
    while *next < inputs.len() && inputs[*next].enqueue == sim.tick() {
        sim.input(inputs[*next].event.clone())
            .map_err(|error| error.to_string())?;
        *next += 1;
    }
    if *next < inputs.len() && inputs[*next].enqueue < sim.tick() {
        return Err(format!(
            "drive skipped input at tick {}",
            inputs[*next].enqueue.0
        ));
    }
    Ok(())
}
