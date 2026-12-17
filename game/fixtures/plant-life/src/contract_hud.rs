//! Contract HUD bridge for Plant Life (LLP 1183.011 §2/§4, LLP 1187.000 A6):
//! plain-value JSON snapshots for `exactSurface("world")` and text commands
//! delivered from `postMessage(text, "world")`.

use crate::balance::{self, crop, CROPS, KINDS, MUTATIONS, ORDERS};
use crate::drawn::{self, shown, view_style, VisualLook};
use crate::farm::{self, Farm, Plots, Shop};
use crate::garden::{Bagged, Census, Sky, Weather};
use crate::gardener::{self, Gardener};
use crate::hud::{self, Dir, Hint, Note, Prompt, What};
use crate::published;
use crate::{Args, Command, Drawn, GardenClock, Rules};
use exact_game_core::*;
use exact_game_host::{Origin, MAX_RECORD_BYTES};
use std::fmt::Write as _;

/// Inbound topic carrying a Contract `postMessage(text, "world")` command.
pub const SAY: &str = "plant-life.say";

/// Outbound cue emitted when a [`SAY`] command fails [`parse_say`] validation
/// (non-saved derived feedback, LLP 1225.003 D1).
pub const SAY_REFUSED: CueKind = CueKind::named("plant-life.say_refused");

components! {
    cues: [SAY_REFUSED],
}

/// Maximum UTF-8 byte length of [`HudJson`] across the Web bridge (under the
/// 65,536-byte packet cap including `HostRecord` framing, LLP 1225.003 D1).
pub const HUD_JSON_MAX_BYTES: u32 = 65_000;

/// Plain UTF-8 JSON snapshot of Plant Life's Contract HUD with an explicit
/// `65_000`-byte schema capacity (`Shape::Str(Cap(65_000))`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HudJson(pub String);

impl Data for HudJson {
    fn encode(&self, w: &mut data::Writer) {
        w.str(&self.0);
    }
    fn decode(r: &mut data::Reader) -> Result<Self, data::DecodeError> {
        r.str().map(|s| Self(s.to_owned()))
    }
    fn shape() -> data::Shape {
        data::Shape::Str(data::Cap(HUD_JSON_MAX_BYTES))
    }
    fn skip(r: &mut data::Reader) -> Result<(), data::DecodeError> {
        r.str().map(drop)
    }
}

/// Publication field name read by `exactSurface("world")` over the Web bridge.
pub const HUD_JSON_NAME: &str = "hud_json";

/// Publication of the plain JSON record read by `exactSurface("world")`.
pub const HUD_JSON: Publication<HudJson> = Publication::named(HUD_JSON_NAME);

/// Backpack page size emitted into the Contract HUD record (fits comfortably above bottom bar).
pub const BAG_PAGE_SIZE: u32 = 7;

/// Parsed plain-text command from Contract UI (`postMessage(text, "world")`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SayAction {
    Act,
    Water,
    Refill,
    Feed,
    Jump,
    Buy(u8),
    Hold(u8),
    Sell(u32),
    SellAll,
    Compost(u32),
    Deliver,
    HarvestAll,
    Expand,
    AwaySeconds(u64),
    Page(u32),
    Look(u8),
    LookNext,
    Closeup,
    Overview,
    Smooth,
}

/// Parses a Contract `postMessage(text, "world")` payload, preserving origin reading.
pub fn parse_say(raw: &str) -> Option<(Origin, SayAction)> {
    let (origin, body) = Origin::read(raw);
    let trimmed = body.trim();
    let mut parts = trimmed.split_whitespace();
    let head = parts.next()?;
    let action = match head {
        "act" => SayAction::Act,
        "water" => SayAction::Water,
        "refill" => SayAction::Refill,
        "feed" => SayAction::Feed,
        "jump" => SayAction::Jump,
        "sell_all" => SayAction::SellAll,
        "deliver" => SayAction::Deliver,
        "harvest_all" => SayAction::HarvestAll,
        "expand" => SayAction::Expand,
        "closeup" => SayAction::Closeup,
        "overview" => SayAction::Overview,
        "smooth" => SayAction::Smooth,
        "buy" => {
            let kind: u8 = parts.next()?.parse().ok()?;
            if usize::from(kind) >= KINDS {
                return None;
            }
            SayAction::Buy(kind)
        }
        "hold" => {
            let kind: u8 = parts.next()?.parse().ok()?;
            if usize::from(kind) >= KINDS {
                return None;
            }
            SayAction::Hold(kind)
        }
        "sell" => SayAction::Sell(parts.next()?.parse().ok()?),
        "compost" => SayAction::Compost(parts.next()?.parse().ok()?),
        "away" => {
            let secs: u64 = parts.next()?.parse().ok()?;
            SayAction::AwaySeconds(secs)
        }
        "page" => SayAction::Page(parts.next()?.parse().ok()?),
        "look" => match parts.next() {
            Some("next") | None => SayAction::LookNext,
            Some(v) => SayAction::Look(v.parse::<u8>().ok()? % 4),
        },
        _ => return None,
    };
    if parts.next().is_some() {
        return None;
    }
    Some((origin, action))
}

fn find_bagged_by_serial(w: &World, serial: u32) -> Option<Entity> {
    let mut found = None;
    w.query::<&Bagged>().for_each_entity(|e, b| {
        if b.serial == serial {
            found = Some(e);
        }
    });
    found
}

/// Applies one parsed Contract text command to `w`.
pub fn apply_say(w: &mut World, raw: &str) -> bool {
    let Some((_, action)) = parse_say(raw) else {
        return false;
    };
    let seeded = w.resource::<Rules>().seeded;
    match action {
        SayAction::Act => farm::apply(w, seeded, Command::Act),
        SayAction::Water => farm::apply(w, seeded, Command::Water),
        SayAction::Refill => farm::apply(w, seeded, Command::Refill),
        SayAction::Feed => farm::apply(w, seeded, Command::Feed),
        SayAction::Jump => gardener::walk(w, seeded, [0.0, 0.0], true),
        SayAction::Buy(kind) => farm::apply(w, seeded, Command::Buy(kind)),
        SayAction::Hold(kind) => farm::apply(w, seeded, Command::Hold(kind)),
        SayAction::Sell(serial) => {
            if let Some(e) = find_bagged_by_serial(w, serial) {
                farm::apply(w, seeded, Command::Sell(e));
            }
        }
        SayAction::SellAll => farm::apply(w, seeded, Command::SellAll),
        SayAction::Compost(serial) => {
            if let Some(e) = find_bagged_by_serial(w, serial) {
                farm::apply(w, seeded, Command::Compost(e));
            }
        }
        SayAction::Deliver => farm::apply(w, seeded, Command::Deliver),
        SayAction::HarvestAll => farm::apply(w, seeded, Command::HarvestAll),
        SayAction::Expand => farm::apply(w, seeded, Command::Expand),
        SayAction::AwaySeconds(secs) => {
            let ticks = secs
                .saturating_mul(u64::from(balance::HZ))
                .min(farm::MAX_AWAY);
            farm::apply(w, seeded, Command::Away(ticks));
        }
        SayAction::Page(first) => drawn::choose(w, |s| s.first = first),
        SayAction::Look(idx) => drawn::choose_style(w, |st| st.look = idx % 4),
        SayAction::LookNext => drawn::choose_style(w, |st| st.look = (st.look + 1) % 4),
        SayAction::Closeup => drawn::toggle_closeup(w),
        SayAction::Overview => drawn::toggle_overview(w),
        SayAction::Smooth => drawn::choose(w, |s| s.smooth = !s.smooth),
    }
    true
}

/// Game wrapper for a host whose HUD is rendered in Exact Contract UI above the 3D canvas:
/// runs [`Drawn`] identically (no SDF HUD), accepts [`SAY`] text messages, and publishes
/// [`HUD_JSON`].
pub struct ContractWindowed;

impl Game for ContractWindowed {
    type Args = Args;

    #[cfg(not(all(target_arch = "wasm32", not(debug_assertions))))]
    fn finalize_description(description: &mut authoring::Description) {
        Drawn::finalize_description(description);
    }

    fn look_bake() -> Result<Option<authoring::LookBake>, data::refusal::Fragment> {
        Drawn::look_bake()
    }

    fn registration() -> Registration {
        Drawn::registration().list(list())
    }

    fn setup(w: &mut World, args: &Args) {
        Drawn::setup(w, args);
    }

    fn tick(w: &mut World, input: &Input, args: &Args) {
        Drawn::tick(w, input, args);
        for message in input.messages().iter().filter(|m| m.topic == SAY) {
            if let Ok(text) = message.value::<String>() {
                if !apply_say(w, &text) {
                    w.cue(
                        SAY_REFUSED,
                        None,
                        format!("Unknown command: {}", text.trim()),
                    );
                }
            }
        }
    }

    fn present(read: &Read, out: &mut Present, settings: &Settings) {
        Drawn::present(read, out, settings);
    }

    fn view(read: &Read, view: &mut ViewTick) {
        Drawn::view(read, view);
    }
}

impl exact_game_web::WebGame for ContractWindowed {
    #[cfg(not(plant_life_seed_unlit))]
    fn renderer(
        capabilities: exact_game_web::Capabilities,
        generation: u32,
        lifetime: u64,
    ) -> exact_game_web::Renderer {
        exact_game_web::Renderer::for_post(capabilities, generation, lifetime)
    }

    fn producers(renderer: &mut exact_game_web::Renderer) {
        crate::host::producers(renderer);
    }

    fn identity() -> exact_game_core::Identity {
        crate::IDENTITY
    }
}

/// Formats a [`Note`] cue into a concise status message for the Contract HUD toast.
/// Maps a Plant Life gameplay note cue to a canonical cross-host [`WorldHaptic`] (`LLP 1226.002 D3`).
pub fn haptic_for_note(note: &Note) -> Option<exact_game_host::WorldHaptic> {
    use exact_game_host::*;
    let (kind, intensity, sharpness) = match note.what {
        What::Harvested | What::HarvestedAll | What::Delivered | What::OrdersDone => {
            (HAPTIC_NOTIFY_SUCCESS, 0.9, 0.7)
        }
        What::Planted | What::Watered | What::Expanded => (HAPTIC_IMPACT_MEDIUM, 0.75, 0.5),
        What::Bought | What::Sold => (HAPTIC_IMPACT_LIGHT, 0.6, 0.6),
        What::Holding | What::Composted => (HAPTIC_SELECTION, 0.5, 0.5),
        _ => (HAPTIC_NOTIFY_WARNING, 0.7, 0.4),
    };
    Some(WorldHaptic::new(kind, intensity, sharpness))
}

pub fn describe_note(note: &Note) -> String {
    let crop_name = |k: Option<u8>| -> &'static str {
        k.and_then(|i| CROPS.get(i as usize))
            .map_or("crop", |c| c.name)
    };
    match note.what {
        What::Planted => format!("Planted {}", crop_name(note.crop)),
        What::NoSeedInHand => "No seed in hand — buy one in the Shop".into(),
        What::NoSeeds => format!("Out of {} seeds", crop_name(note.crop)),
        What::NoSuchSeed => "Unknown seed kind".into(),
        What::OffThePlots => "Step onto a garden plot first".into(),
        What::Harvested => {
            if note.count <= 1 {
                format!("Harvested {} (+{}c est.)", crop_name(note.crop), note.coins)
            } else {
                format!(
                    "Harvested {} × {} (+{}c est.)",
                    note.count,
                    crop_name(note.crop),
                    note.coins
                )
            }
        }
        What::HarvestedAll => format!(
            "Harvested {} ripe fruit (+{}c est.)",
            note.count, note.coins
        ),
        What::NothingRipe => "No ripe fruit ready to harvest".into(),
        What::Bought => format!("Bought {} seed (-{}c)", crop_name(note.crop), note.coins),
        What::OutOfStock => format!("{} is out of stock", crop_name(note.crop)),
        What::Costs => format!("{} costs {}c", crop_name(note.crop), note.coins),
        What::Holding => format!("Holding {} seeds", crop_name(note.crop)),
        What::Sold => {
            if note.count <= 1 {
                format!("Sold fruit for +{}c", note.coins)
            } else {
                format!("Sold {} fruit for +{}c", note.count, note.coins)
            }
        }
        What::FruitGone => "That fruit is no longer in your bag".into(),
        What::Composted => "Composted fruit into +1 plant food".into(),
        What::PouchFull => "Plant food pouch is already full".into(),
        What::Delivered => format!(
            "Delivered {} × {} (+{}c, +{}c bonus!)",
            note.count,
            crop_name(note.crop),
            note.coins,
            note.bonus
        ),
        What::Bring => format!("Need {} × {} to deliver", note.count, crop_name(note.crop)),
        What::OrdersDone => "All market orders complete!".into(),
        What::Expanded => format!("Expanded garden to {}×{}", note.count, note.count),
        What::MaxSize => "Garden is already at maximum size".into(),
        What::ExpandCosts => format!("Garden expansion costs {}c", note.coins),
        What::Watered => format!("Watered {}", crop_name(note.crop)),
        What::CanEmpty => "Watering can is empty — refill at the barrel".into(),
        What::StandToWater => "Stand on a growing plot to water it".into(),
        What::AlreadyWatered => "This plant is already watered".into(),
        What::Refilled => "Refilled watering can at the barrel".into(),
        What::Barrel => match note.way {
            Some(w) => format!("Barrel is {} ({}m away)", dir_word(w.dir), w.metres),
            None => "Walk to the blue barrel to refill".into(),
        },
        What::CanFull => "Watering can is already full".into(),
        What::Fed => format!("Fed {} with plant food", crop_name(note.crop)),
        What::NoFood => "No plant food — compost fruit from your bag".into(),
        What::StandToFeed => "Stand on a plant to feed it".into(),
        What::AlreadyFed => "This plant is already fed".into(),
        What::Away => {
            let mins = note.count / (u64::from(balance::HZ) * 60);
            format!("Fast-forwarded {mins}m — {} fruit ripened", note.bonus)
        }
        What::AwayTooLong => "Fast-forward span exceeds maximum".into(),
        What::Filled => "Every plot is planted".into(),
        What::Unreadable => "Ignored unreadable command".into(),
    }
}

fn dir_word(d: Dir) -> &'static str {
    match d {
        Dir::North => "north",
        Dir::South => "south",
        Dir::East => "east",
        Dir::West => "west",
    }
}

fn sky_word(s: Sky) -> &'static str {
    match s {
        Sky::Clear => "Clear",
        Sky::Rain => "Rain",
        Sky::Snow => "Snow",
        Sky::Storm => "Storm",
    }
}

fn rarity_word(r: balance::Rarity) -> &'static str {
    match r {
        balance::Rarity::Common => "Common",
        balance::Rarity::Uncommon => "Uncommon",
        balance::Rarity::Rare => "Rare",
        balance::Rarity::Legendary => "Legendary",
        balance::Rarity::Mythical => "Mythical",
        balance::Rarity::Divine => "Divine",
    }
}

fn mutation_label(muts: u8) -> String {
    if muts == 0 {
        return String::new();
    }
    let mut out = String::new();
    for (i, (name, _)) in MUTATIONS.iter().enumerate() {
        if (muts & (1 << i)) != 0 {
            if !out.is_empty() {
                out.push_str(" · ");
            }
            out.push_str(name);
        }
    }
    out
}

fn format_prompt(prompt: Prompt, now: u64) -> (String, bool) {
    let hz = u64::from(balance::HZ);
    match prompt {
        Prompt::Plant { kind, count } => {
            (format!("Plant {} ({} left)", crop(kind).name, count), true)
        }
        Prompt::Buy => ("Empty plot — buy seeds in the Shop".into(), false),
        Prompt::Growing { kind, until } => {
            let secs = until.saturating_sub(now).div_ceil(hz);
            (format!("{} growing ({secs}s)", crop(kind).name), false)
        }
        Prompt::Fruiting { kind, until } => {
            let secs = until.saturating_sub(now).div_ceil(hz);
            (format!("{} fruiting ({secs}s)", crop(kind).name), false)
        }
        Prompt::Harvest { kind, count } => {
            (format!("Harvest {} × {}", count, crop(kind).name), true)
        }
        Prompt::Return { way } => (
            format!("Garden plots are {} ({}m)", dir_word(way.dir), way.metres),
            false,
        ),
    }
}

fn format_hint(hint: Hint, now: u64) -> String {
    let hz = u64::from(balance::HZ);
    match hint {
        Hint::Explore => "All market orders complete — grow rare crops!".into(),
        Hint::Deliver { kind } => {
            format!("Market ready! Deliver {} for bonus coins", crop(kind).name)
        }
        Hint::HarvestHere { kind } => format!("Press E to harvest {} here", crop(kind).name),
        Hint::WaitHere { kind } => format!("Water or wait for {} to ripen", crop(kind).name),
        Hint::HoldSeed { kind } => {
            format!("Hold {} seeds to plant for the market", crop(kind).name)
        }
        Hint::WalkOn { kind } => format!("Walk onto a plot to plant {}", crop(kind).name),
        Hint::Move { kind, other } => {
            format!(
                "This plot has {} — step to an empty plot for {}",
                crop(other).name,
                crop(kind).name
            )
        }
        Hint::PlantHere { kind } => format!("Press E to plant {} here", crop(kind).name),
        Hint::SoldOut { kind, until } => {
            let secs = until.saturating_sub(now).div_ceil(hz);
            format!("{} sold out — restock in {secs}s", crop(kind).name)
        }
        Hint::Costs { kind, price } => format!("Save {price}c to buy {}", crop(kind).name),
        Hint::Buy { kind } => format!(
            "Buy {} in the Shop for the next market order",
            crop(kind).name
        ),
    }
}

fn write_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Non-saved, session-owned Contract HUD projector shared by Web, iOS, Android,
/// and Desktop hosts (LLP 1225.003 D1): tracks unread toast/refusal notes and
/// caches the sorted 7-row backpack page keyed on `(bag_fingerprint, page_idx)`
/// so time-only ticks keep countdowns fresh with zero redundant bag sorts.
#[derive(Default)]
pub struct HudProjector {
    last_note: String,
    last_json: String,
    cached_bag_key: Option<(u64, u32)>,
    cached_bag_rows_json: String,
    sort_count: u64,
    pending_haptics: Vec<exact_game_host::WorldHaptic>,
}

impl HudProjector {
    /// Reset derived caches (must be called on save restore or history reset).
    pub fn reset(&mut self) {
        self.last_note.clear();
        self.last_json.clear();
        self.cached_bag_key = None;
        self.cached_bag_rows_json.clear();
        self.pending_haptics.clear();
    }

    pub fn take_haptics(&mut self) -> Vec<exact_game_host::WorldHaptic> {
        std::mem::take(&mut self.pending_haptics)
    }

    /// Update the derived toast note from unread outbound simulation cues.
    pub fn observe_entries(&mut self, entries: &[exact_game_session::Entry]) {
        for entry in entries {
            let cue = match entry {
                exact_game_session::Entry::Out {
                    out: Outbound::Cue(c) | Outbound::Replayed(c),
                    ..
                } => c,
                _ => continue,
            };
            if cue.key.kind == crate::NOTE.id {
                if let Ok(note) = cue.value::<Note>() {
                    self.last_note = describe_note(&note);
                    if let Some(cue) = haptic_for_note(&note) {
                        self.pending_haptics.push(cue);
                    }
                }
            } else if cue.key.kind == SAY_REFUSED.id {
                if let Ok(reason) = cue.value::<String>() {
                    self.last_note = reason;
                    self.pending_haptics.push(exact_game_host::WorldHaptic::new(
                        exact_game_host::HAPTIC_NOTIFY_WARNING,
                        0.7,
                        0.5,
                    ));
                }
            }
        }
    }

    /// Current derived toast note (empty until a `NOTE` or `SAY_REFUSED` cue arrives).
    pub fn last_note(&self) -> &str {
        &self.last_note
    }

    /// Number of full `published::harvest_order` backpack sorts performed so far.
    pub fn sort_count(&self) -> u64 {
        self.sort_count
    }

    /// Project the full Contract HUD JSON from `read` using the cached bag page
    /// whenever bagged items `(serial, kind, grams, muts)` and `page` are unchanged.
    pub fn project_read(&mut self, read: &Read) -> String {
        project_hud_json(
            read,
            &self.last_note,
            Some((
                &mut self.cached_bag_key,
                &mut self.cached_bag_rows_json,
                &mut self.sort_count,
            )),
        )
    }

    /// Project from `sim`, returning `Some(json)` only when the serialized record changed.
    pub fn project_if_changed(&mut self, sim: &Sim) -> Option<String> {
        let json = self.project_read(&sim.world());
        if json != self.last_json {
            self.last_json = json.clone();
            Some(json)
        } else {
            None
        }
    }

    /// Project from `sim`, unconditionally updating `last_json` and returning the snapshot.
    pub fn project_force(&mut self, sim: &Sim) -> String {
        let json = self.project_read(&sim.world());
        self.last_json = json.clone();
        json
    }
}

fn bag_fingerprint(read: &Read) -> (u32, u64) {
    let mut count = 0u32;
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for &b in bytes {
            *h ^= u64::from(b);
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    read.query::<&Bagged>().for_each(|b| {
        count = count.saturating_add(1);
        mix(&mut hash, &b.serial.to_le_bytes());
        mix(&mut hash, &[b.kind, b.muts, u8::from(b.fed)]);
        mix(&mut hash, &hud::grams(b.weight).to_le_bytes());
    });
    mix(&mut hash, &count.to_le_bytes());
    (count, hash)
}

fn format_bag_rows(read: &Read, first: u32) -> String {
    let mut scratch = published::Scratch::default();
    read.query::<&Bagged>()
        .for_each_entity(|e, b| scratch.carried.push((e, *b)));
    published::harvest_order(&mut scratch);
    let mut rows = String::new();
    for (idx, &(_, b)) in scratch.carried[first as usize..]
        .iter()
        .take(BAG_PAGE_SIZE as usize)
        .enumerate()
    {
        if idx > 0 {
            rows.push(',');
        }
        let muts = mutation_label(b.muts);
        let _ = write!(rows, "{{\"serial\":{},\"name\":", b.serial);
        write_json_str(&mut rows, crop(b.kind).name);
        rows.push_str(",\"muts\":");
        write_json_str(&mut rows, &muts);
        let _ = write!(
            rows,
            ",\"grams\":{},\"value\":{},\"fed\":{}}}",
            hud::grams(b.weight),
            b.value(),
            b.fed
        );
    }
    rows
}

/// Builds the complete plain-value Contract HUD record JSON from a [`Read`] handle
/// and the latest toast `note`. Guaranteed valid UTF-8 JSON `<= MAX_RECORD_BYTES`.
pub fn hud_json_from_read(read: &Read, note: &str) -> String {
    project_hud_json(read, note, None)
}

#[allow(clippy::type_complexity)]
fn project_hud_json(
    read: &Read,
    note: &str,
    bag_cache: Option<(&mut Option<(u64, u32)>, &mut String, &mut u64)>,
) -> String {
    let farm = *read.resource::<Farm>();
    let size = read.resource::<Plots>().size;
    let census = *read.resource::<Census>();
    let shop = *read.resource::<Shop>();
    let weather = *read.resource::<Weather>();
    let chosen = shown(read);
    let style = view_style(read);
    let hz = u64::from(balance::HZ);
    let now = read.tick().0 + read.resource::<GardenClock>().away;
    let day_ticks = balance::seconds(balance::DAY_S);
    let day_frac = ((now % day_ticks + day_ticks / 12) % day_ticks) * 1440 / day_ticks;
    let hour = (day_frac / 60) % 24;
    let minute = day_frac % 60;
    let time_label = format!("{hour:02}:{minute:02}");
    let sky_until_s = weather.until.saturating_sub(now) / hz;
    let restock_s = shop.next.saturating_sub(now) / hz;

    let mut feet = exact_game_core::math::Vec3::ZERO;
    read.query::<(&Gardener, &Transform)>()
        .for_each(|(_, t)| feet = t.0.translation);
    let under = published::underfoot(read, feet);
    let (prompt_str, can_act) = format_prompt(under.prompt, now);
    let hint_str = format_hint(under.hint, now);

    let expand_cost = if size < balance::MAX_SIZE {
        balance::expand_cost(size)
    } else {
        0
    };
    let can_expand = expand_cost > 0 && farm.coins >= expand_cost;

    let (held_kind, held_name, held_count) = match farm.held {
        Some(k) => (i32::from(k), crop(k).name, farm.seeds[k as usize]),
        None => (-1, "None", 0),
    };

    let current_order = balance::order(farm.orders);
    let (order_kind, order_name, order_count, order_bonus, carried, order_ready, orders_done) =
        match current_order {
            Some((k, cnt, bonus)) => {
                let c = farm.bag_kinds[k as usize];
                (i32::from(k), crop(k).name, cnt, bonus, c, c >= cnt, false)
            }
            None => (-1, "Complete", 0, 0, 0, false, true),
        };

    // Backpack page (capped at BAG_PAGE_SIZE so JSON stays compact and snappy).
    let (bag_total, bag_fp) = bag_fingerprint(read);
    let bag_pages = bag_total.div_ceil(BAG_PAGE_SIZE).max(1);
    let page_idx = (chosen.first / BAG_PAGE_SIZE).min(bag_pages - 1);
    let first = page_idx * BAG_PAGE_SIZE;
    let uncached_bag_rows;
    let bag_rows_json: &str = match bag_cache {
        Some((key_slot, rows_slot, sort_count)) => {
            let key = (bag_fp, page_idx);
            if *key_slot != Some(key) {
                *rows_slot = format_bag_rows(read, first);
                *key_slot = Some(key);
                *sort_count = sort_count.saturating_add(1);
            }
            rows_slot.as_str()
        }
        None => {
            uncached_bag_rows = format_bag_rows(read, first);
            uncached_bag_rows.as_str()
        }
    };

    let mut out = String::with_capacity(4096);
    out.push('{');
    let _ = write!(
        out,
        "\"coins\":{},\"earned\":{},\"bag\":{},\"bagValue\":{},\"harvested\":{},\
         \"water\":{},\"waterMax\":{},\"food\":{},\"foodMax\":{},\
         \"size\":{},\"expandCost\":{},\"canExpand\":{},\
         \"orders\":{},\"ordersTotal\":{},\"carried\":{},\
         \"plants\":{},\"fruit\":{},\"ripe\":{},\"mutated\":{},\
         \"skyUntilS\":{},\"restockS\":{},\
         \"heldKind\":{},\"heldCount\":{},\
         \"look\":{},\"closeup\":{},\"overview\":{},\"smooth\":{},\
         \"orderKind\":{},\"orderCount\":{},\"orderBonus\":{},\"orderReady\":{},\"ordersDone\":{},\
         \"canAct\":{},\"waterReady\":{},\"refillReady\":{},\"feedReady\":{},\
         \"bagPage\":{},\"bagPages\":{},\"bagPrevFirst\":{},\"bagNextFirst\":{},",
        farm.coins,
        farm.earned,
        farm.bag,
        farm.bag_value,
        farm.harvested,
        farm.water,
        balance::WATER,
        farm.food,
        balance::FOOD,
        size,
        expand_cost,
        can_expand,
        farm.orders,
        ORDERS.len(),
        carried,
        census.plants,
        census.fruit,
        census.ripe,
        census.mutated,
        sky_until_s,
        restock_s,
        held_kind,
        held_count,
        style.look,
        style.closeup,
        chosen.overview,
        chosen.smooth,
        order_kind,
        order_count,
        order_bonus,
        order_ready,
        orders_done,
        can_act,
        under.water_ready,
        under.refill_ready,
        under.feed_ready,
        page_idx + 1,
        bag_pages,
        first.saturating_sub(BAG_PAGE_SIZE),
        if page_idx + 1 < bag_pages {
            first + BAG_PAGE_SIZE
        } else {
            first
        },
    );

    out.push_str("\"timeLabel\":");
    write_json_str(&mut out, &time_label);
    out.push_str(",\"sky\":");
    write_json_str(&mut out, sky_word(weather.sky));
    out.push_str(",\"heldName\":");
    write_json_str(&mut out, held_name);
    out.push_str(",\"lookName\":");
    write_json_str(&mut out, VisualLook::from_u8(style.look).name());
    out.push_str(",\"orderName\":");
    write_json_str(&mut out, order_name);
    out.push_str(",\"prompt\":");
    write_json_str(&mut out, &prompt_str);
    out.push_str(",\"hint\":");
    write_json_str(&mut out, &hint_str);
    out.push_str(",\"note\":");
    write_json_str(&mut out, note);

    // Shop rows (all crops)
    out.push_str(",\"shop\":[");
    for (i, c) in CROPS.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let stock = shop.stock[i];
        let owned = farm.seeds[i];
        let affordable = farm.coins >= c.price && stock > 0;
        let held = farm.held == Some(i as u8);
        let _ = write!(out, "{{\"kind\":{i},\"name\":");
        write_json_str(&mut out, c.name);
        out.push_str(",\"rarity\":");
        write_json_str(&mut out, rarity_word(c.rarity));
        let _ = write!(
            out,
            ",\"price\":{},\"growS\":{},\"stock\":{},\"owned\":{},\"affordable\":{},\"held\":{}}}",
            c.price, c.grow_s, stock, owned, affordable, held
        );
    }

    // Backpack rows (current page)
    out.push_str("],\"bagRows\":[");
    out.push_str(bag_rows_json);

    // Market order rows
    out.push_str("],\"marketRows\":[");
    for (idx, &(kind, count, bonus)) in ORDERS.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        let done = (idx as u32) < farm.orders;
        let current = (idx as u32) == farm.orders;
        let _ = write!(out, "{{\"index\":{},\"kind\":{},\"name\":", idx + 1, kind);
        write_json_str(&mut out, crop(kind).name);
        let _ = write!(
            out,
            ",\"count\":{},\"bonus\":{},\"done\":{},\"current\":{}}}",
            count, bonus, done, current
        );
    }
    out.push_str("]}");

    debug_assert!(
        out.len() <= MAX_RECORD_BYTES,
        "Plant Life HUD JSON exceeded MAX_RECORD_BYTES: {}",
        out.len()
    );
    out
}

/// Builds the HUD JSON directly from a [`Sim`] (used by native hosts on the world thread).
pub fn hud_json_from_sim(sim: &Sim, note: &str) -> String {
    hud_json_from_read(&sim.world(), note)
}

#[cfg(all(
    feature = "native-window",
    any(target_os = "macos", target_os = "linux", target_os = "windows")
))]
#[derive(Default)]
struct PlantLifeSurface(HudProjector);

#[cfg(all(
    feature = "native-window",
    any(target_os = "macos", target_os = "linux", target_os = "windows")
))]
impl exact_game_native::Surface for PlantLifeSurface {
    fn record(
        &mut self,
        sim: &exact_game_core::Sim,
        unread: exact_game_session::Unread<'_>,
    ) -> Option<String> {
        self.0.observe_entries(unread.entries);
        self.0.project_if_changed(sim)
    }
}

/// Native window options for Plant Life driven by an Exact Contract UI overlay:
/// renders the 3D Direct Metal garden with baked art, baked shaders, and audio,
/// and publishes bounded plain JSON records for `exactSurface("world")` while
/// accepting text commands on [`SAY`].
#[cfg(all(
    feature = "native-window",
    any(target_os = "macos", target_os = "linux", target_os = "windows")
))]
pub fn contract_window() -> Result<exact_game_native::Options<ContractWindowed>, String> {
    let start = crate::window::start::<ContractWindowed>()?
        .surface(|| Box::new(PlantLifeSurface::default()));
    Ok(exact_game_native::Options {
        title: "Plant Life",
        start,
        bindings: Some(crate::drawn::bindings()),
        size: [1200.0, 760.0],
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn plant_life_post(_origin: Origin, body: &str) -> Result<Inbound, exact_game_host::Refusal> {
    Ok(Inbound {
        topic: SAY.into(),
        payload: data::encode(&body.to_string()),
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn plant_life_absence(away_ns: u64) -> Inbound {
    Inbound {
        topic: crate::AWAY.into(),
        payload: data::encode(&(away_ns / 1_000_000)),
    }
}

/// Construct a real GPU-rendered Plant Life [`exact_game_hosted::HostedWorld`]
/// with optional baked shader bundle (LLP 1221.000 D4.2).
#[cfg(not(target_arch = "wasm32"))]
pub fn contract_producers(renderer: &mut exact_game_render_core::Renderer) {
    crate::host::producers(renderer);
    let mut solids = crate::look::solids();
    solids.cull();
    solids.lamps();
    solids.effects_without_patterns();
    solids.shadows(
        exact_game_3d::Shadows::new()
            .cascades(2)
            .size(2048)
            .distance(40.0),
    );
    renderer.add(solids);
    renderer.add(exact_game_3d::Particles3D::new());
}

/// Decodes `assets` (`EXASBND1`) and selects the catalogue + record family
/// matching `capabilities` (`Astc4x4` when `TEXTURE_COMPRESSION_ASTC` is granted,
/// else `Rgba8`, LLP 1226.001 D3).
#[cfg(not(target_arch = "wasm32"))]
pub type SelectedAssets = (
    Vec<u8>,
    Vec<(u64, Vec<u8>)>,
    exact_game_asset::model_picture::Encoding,
);

#[cfg(not(target_arch = "wasm32"))]
pub fn select_asset_family(
    assets: &[u8],
    capabilities: exact_gpu_device::Capabilities,
) -> Result<SelectedAssets, String> {
    let mut bundle = exact_game_asset::AssetBundle::decode(assets)
        .map_err(|e| format!("invalid plant-life asset bundle: {}", e.code()))?;
    let family = bundle
        .select(capabilities)
        .cloned()
        .ok_or_else(|| "plant-life asset bundle contains no matching family".to_string())?;
    // Decode checked every family and verified digest order. Retain the
    // selected buffers in that order and drop the other encodings in place.
    let digests = exact_game_asset::catalogue::digests(&family.catalogue)
        .map_err(|e| format!("incomplete plant-life asset bundle: {}", e.code()))?;
    bundle
        .records
        .retain(|r| digests.binary_search(&r.0).is_ok());
    Ok((family.catalogue, bundle.records, family.encoding))
}

/// Unified Plant Life producer registration (LLP 1226.001 D3): registers
/// catalogue-backed `art::add_to` (`ModelAssets` + `Shadows` + `Particles3D`)
/// when `assets` is present, falling back to `contract_producers` when absent.
#[cfg(not(target_arch = "wasm32"))]
pub fn contract_producers_with_assets(
    assets: Option<&[u8]>,
    capabilities: exact_gpu_device::Capabilities,
    renderer: &mut exact_game_render_core::Renderer,
) -> Result<(), String> {
    if let Some(bytes) = assets {
        let (catalogue, records, _) = select_asset_family(bytes, capabilities)?;
        crate::host::producers(renderer);
        crate::art::arrive_all(renderer, &catalogue, &records)
    } else {
        contract_producers(renderer);
        Ok(())
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn default_look_rows() -> LookRows {
    use crate::tuning::{Daylight, Framing, Night, Tone};
    let base = Daylight {
        sun_strength: 3.4,
        sun_noon: [1.0, 1.0, 1.0],
        sun_horizon: [1.0, 0.85, 0.7],
        sun_shadows: true,
        fill_night: 0.25,
        fill_day: 0.7,
        fill_colour: [0.75, 0.85, 1.0],
        fill_direction: [0.5, -0.6, -0.6],
        sky_zenith: [0.22, 0.38, 0.75],
        sky_horizon: [0.7, 0.76, 0.84],
        sky_ground: [0.3, 0.27, 0.2],
        sky_grey: [0.45, 0.6, 0.25],
        cloud_cover: 0.0,
        sun_disc: 0.03,
        ambient: 1.0,
        fog_density: 0.004,
        fog_falloff: 0.05,
        fog_base: 0.0,
    };
    let mut rows = LookRows::default();
    rows.set("clear", base);
    rows.set(
        "rain",
        Daylight {
            sun_strength: 1.36,
            fill_day: 0.43,
            cloud_cover: 0.6,
            fog_density: 0.01,
            ..base
        },
    );
    rows.set(
        "snow",
        Daylight {
            sun_strength: 1.36,
            fill_day: 0.43,
            cloud_cover: 0.6,
            fog_density: 0.01,
            ..base
        },
    );
    rows.set(
        "storm",
        Daylight {
            sun_strength: 0.85,
            fill_day: 0.3625,
            cloud_cover: 0.75,
            fog_density: 0.0115,
            ..base
        },
    );
    rows.set(
        "night",
        Night {
            lantern_colour: [1.0, 0.625, 0.25],
            lantern_strength: 3.2,
            moon_strength: 0.25,
            moon_colour: [0.6, 0.7, 1.0],
            begins_below_horizon: -0.05,
        },
    );
    rows.set(
        "garden",
        Framing {
            eye_height: 6.0,
            eye_distance: 7.5,
            look_height: 0.8,
            lens_angle: 0.9,
            near_plane: 0.1,
        },
    );
    rows.set(
        "overview",
        Framing {
            eye_height: 0.95,
            eye_distance: 0.75,
            look_height: 0.0,
            lens_angle: 0.9,
            near_plane: 0.1,
        },
    );
    rows.set(
        "default",
        Tone {
            bloom: exact_game_post::Bloom {
                threshold: 0.9,
                intensity: 0.22,
                radius: 1.8,
            },
            curve: exact_game_post::ToneCurve::Filmic,
            exposure: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            lift: 0.0,
            gain: 1.0,
        },
    );
    rows
}

#[cfg(not(target_arch = "wasm32"))]
pub fn hosted_with_bundle(
    args: Args,
    bundle: Option<&[u8]>,
) -> Result<exact_game_hosted::HostedWorld, exact_game_host::Refusal> {
    hosted_with_bundle_for(
        args,
        bundle,
        exact_gpu_device::Capabilities::default(),
        false,
    )
}

/// Construct a real GPU-rendered Plant Life [`exact_game_hosted::HostedWorld`]
/// with explicit target capabilities and optional eager pipeline materialization
/// for offline shader baking (LLP 1225.000 D2).
#[cfg(not(target_arch = "wasm32"))]
pub fn hosted_with_bundle_for(
    args: Args,
    bundle: Option<&[u8]>,
    capabilities: exact_gpu_device::Capabilities,
    eager_pipelines: bool,
) -> Result<exact_game_hosted::HostedWorld, exact_game_host::Refusal> {
    hosted_with_assets_for(args, bundle, None, capabilities, eager_pipelines)
}

/// Construct a real GPU-rendered Plant Life [`exact_game_hosted::HostedWorld`]
/// with optional baked shader bundle, optional baked multi-family asset bundle
/// (`EXASBND1`), live negotiated capabilities (`Z3`), and optional eager
/// pipeline materialization (LLP 1226.001 D3).
#[cfg(not(target_arch = "wasm32"))]
pub fn hosted_with_assets_for(
    args: Args,
    bundle: Option<&[u8]>,
    assets: Option<&[u8]>,
    capabilities: exact_gpu_device::Capabilities,
    eager_pipelines: bool,
) -> Result<exact_game_hosted::HostedWorld, exact_game_host::Refusal> {
    let selected_assets = assets
        .map(|bytes| select_asset_family(bytes, capabilities))
        .transpose()
        .map_err(exact_game_host::Refusal)?;
    let mut session = exact_game_session::Session::new(0, 0);
    if bundle.is_some() {
        session
            .record_shader_selections()
            .map_err(exact_game_host::Refusal)?;
    }
    session
        .make_with(
            || {
                let origin = exact_game_session::Origin::of::<ContractWindowed>(
                    crate::IDENTITY,
                    data::encode(&args),
                    crate::SEED,
                    contract_producers,
                );
                Ok(match selected_assets {
                    Some((catalogue, records, _)) => {
                        origin.drawn_by(std::sync::Arc::new(move |renderer| {
                            crate::host::producers(renderer);
                            crate::art::arrive_all(renderer, &catalogue, &records)
                                .expect("validated plant-life asset bundle arrives");
                        }))
                    }
                    None => origin,
                })
            },
            move |generation, lifetime| {
                let mut renderer =
                    exact_game_session::Renderer::for_post(capabilities, generation, lifetime);
                if eager_pipelines {
                    renderer.materialize_pipelines();
                }
                renderer
            },
        )
        .map_err(|why| exact_game_host::Refusal(why.to_string()))?;
    if matches!(ContractWindowed::look_bake(), Ok(None)) {
        session
            .install_look_rows(default_look_rows())
            .map_err(|why| exact_game_host::Refusal(why.to_string()))?;
    }
    session
        .devices(crate::drawn::bindings())
        .map_err(|why| exact_game_host::Refusal(why.to_string()))?;
    let audio_bank = crate::host::sounds();
    let audio_node = exact_game_audio_player::AudioRenderNode::new(
        audio_bank.encode(),
        crate::balance::HZ,
        1,
        false,
    )?;
    let audio_sender = audio_node.sender();
    let sound_reader = session.reader();
    let mut sound = exact_game_sound::Sound::new(&audio_bank, sound_reader);
    let mut open_gen = 0u32;

    let cue_reader = session.reader();
    let shared = std::rc::Rc::new(std::cell::RefCell::new((HudProjector::default(), 0u64)));
    let for_haptics = std::rc::Rc::clone(&shared);
    let for_record = std::rc::Rc::clone(&shared);
    let poll_reader = cue_reader.clone();
    Ok(
        exact_game_hosted::HostedWorld::new(session, bundle.map(<[u8]>::to_vec))?
            .with_posts(plant_life_post)
            .with_absence(plant_life_absence)
            .with_frame_overlay(crate::indirect_ambient::AmbientMoteOverlay::new(
                capabilities,
            ))
            .with_audio_output(audio_node)
            .with_sound_sink(move |session| {
                let state = audio_sender.stream_state();
                if state.sample_rate_hz == 0 || state.generation == 0 {
                    if open_gen != 0 {
                        sound.close();
                        open_gen = 0;
                    }
                    return;
                }
                if open_gen != state.generation {
                    sound.open(state.sample_rate_hz);
                    open_gen = state.generation;
                }
                let reader = sound.reader().clone();
                let _ = session.take(&reader, &mut |sim, unread| {
                    crate::host::with_heard(unread, |heard| sound.take(sim, heard));
                    if !sound.output.is_empty()
                        && audio_sender
                            .try_push_for_generation(open_gen, sim.tick().0, &sound.output)
                            .is_err()
                    {
                        // Reopen with a fresh AudioKind::History on drop or generation race
                        // so Mixer::admit never sees a batch sequence gap (E0453/E0456).
                        sound.open(state.sample_rate_hz);
                    }
                });
            })
            .with_haptics(move |session| {
                let mut state = for_haptics.borrow_mut();
                let (projector, last_history) = &mut *state;
                let _ = session.take(&poll_reader, &mut |_, unread| {
                    if unread.history != *last_history {
                        if *last_history != 0 {
                            projector.reset();
                        }
                        *last_history = unread.history;
                    }
                    projector.observe_entries(unread.entries);
                });
                projector.take_haptics()
            })
            .with_session_record(move |session| {
                let mut state = for_record.borrow_mut();
                let (projector, last_history) = &mut *state;
                session.take(&cue_reader, &mut |_, unread| {
                    if unread.history != *last_history {
                        if *last_history != 0 {
                            projector.reset();
                        }
                        *last_history = unread.history;
                    }
                    projector.observe_entries(unread.entries);
                })?;
                session.read(|sim| projector.project_if_changed(sim))
            }),
    )
}

/// Platform-neutral hosted world entry point used by generated native world
/// tables (`exact-android-world-table` and `apple_world`, LLP 1225.001 D1).
#[cfg(not(target_arch = "wasm32"))]
pub fn hosted_world(
    _args: &str,
    bundle: Option<&[u8]>,
) -> Result<exact_game_hosted::HostedWorld, exact_game_host::Refusal> {
    hosted_with_bundle(Args::default(), bundle)
}

/// Asset- and capability-aware hosted world entry point used by native world
/// tables when Plant Life's multi-family `EXASBND1` asset bundle is packaged
/// (LLP 1226.001 D3).
#[cfg(not(target_arch = "wasm32"))]
pub fn hosted_world_with_assets(
    _args: &str,
    bundle: Option<&[u8]>,
    assets: Option<&[u8]>,
    capabilities: exact_gpu_device::Capabilities,
) -> Result<exact_game_hosted::HostedWorld, exact_game_host::Refusal> {
    hosted_with_assets_for(Args::default(), bundle, assets, capabilities, false)
}

/// Entry point exported for `exact-apple-world`'s generated world table: mounts
/// Plant Life's real 3D `exact-game-hosted` session (`ContractWindowed` +
/// `exact-game-render-core` + `ApplePlantLifeSurface`, LLP 1221.000 D4.2,
/// LLP 1226.001 D3).
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn apple_world(
    _args: &str,
    kept: Option<&[u8]>,
    at: exact_game_host::WallTime,
    sides: exact_apple_world::Sides,
) -> Result<exact_game_host::Made<exact_apple_world::AppleDeviceEvent>, exact_game_host::Refusal> {
    let hosted = hosted_with_assets_for(
        Args::default(),
        sides.shaders,
        sides.assets,
        sides.capabilities,
        false,
    )?;
    exact_apple_world::RenderedWorld::from_hosted(hosted, sides, kept, at)
}

#[cfg(test)]
#[path = "contract_hud_tests.rs"]
mod tests;
