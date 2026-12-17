//! The garden's models: each file `art/art.mjs` writes under `assets/`, by its
//! handle, and their arrival. What the opening garden shows is the group
//! `start`; each crop's stages and fruit are its own group, `crop-<id>`. Both
//! hosts write every group before their first frame: a page is given each
//! record by the session (`Session::shelve_with`), a window reads them from the
//! directory the bake wrote.

use crate::balance::KINDS;
use exact_game_3d::{ModelArrival, ModelAssets, Shadows};
use exact_game_asset::{Catalogue, Kind, Missed, Model, Refused, Shelf};
use exact_game_core::data::fnv1a;
use exact_game_render_core::{Adding, Renderer};
use exact_game_session::{refusal, Refusal};

const fn group(name: &'static str) -> (&'static str, u64) {
    (name, fnv1a(name.as_bytes()))
}

macro_rules! crops {
    ($($(#[$arrival:meta])* $id:literal)*) => {
        /// Each crop's id, as its models and its group are named.
        pub const IDS: [&str; KINDS] = [$($id),*];
        const GROUPS: &[(&str, u64)] = &[
            group("start"),
            $($(#[$arrival])* group(concat!("crop-", $id)),)*
        ];
        /// Each crop's plant at each stage, from the seedling (0) to mature (4).
        pub const PLANTS: [[Model; 5]; KINDS] = [$([
            Model::named(concat!("art/plant-", $id, "-0.glb")),
            Model::named(concat!("art/plant-", $id, "-1.glb")),
            Model::named(concat!("art/plant-", $id, "-2.glb")),
            Model::named(concat!("art/plant-", $id, "-3.glb")),
            Model::named(concat!("art/plant-", $id, "-4.glb")),
        ]),*];
        /// Each crop's fruit: an unripe one is it with its skin recoloured, and
        /// a gold one with its skin a metal (`look::fruit`).
        pub const FRUIT: [Model; KINDS] = [$(Model::named(concat!("art/fruit-", $id, ".glb"))),*];
        const CROP_PATHS: [[&str; 6]; KINDS] = [$([
            concat!("art/plant-", $id, "-0.glb"), concat!("art/plant-", $id, "-1.glb"),
            concat!("art/plant-", $id, "-2.glb"), concat!("art/plant-", $id, "-3.glb"),
            concat!("art/plant-", $id, "-4.glb"), concat!("art/fruit-", $id, ".glb"),
        ]),*];
    };
}

crops! {
    // The late crop still has models in the catalogue, but the page never asks for them.
    #[cfg(not(plant_life_seed_crop_late))]
    "carrot"
    "strawberry" "blueberry" "tomato" "corn" "watermelon" "pumpkin" "apple"
    "bamboo" "coconut" "cactus" "dragon" "mango" "grape"
}

macro_rules! props {
    ($($name:ident $path:literal;)*) => {
        $(pub const $name: Model = Model::named($path);)*
        const PROP_PATHS: &[&str] = &[$($path),*];
    };
}

props! {
    MOUND "art/mound.glb";
    MOUND_TREE "art/mound-tree.glb";
    MEADOW "art/meadow.glb";
    STALL "art/stall.glb";
    BARREL "art/barrel.glb";
    CAN "art/can.glb";
    FENCE_POST "art/fence-post.glb";
    FENCE_RAIL "art/fence-rail.glb";
    LANTERN "art/lantern.glb";
    PATH_0 "art/path-0.glb";
    PATH_1 "art/path-1.glb";
    PATH_2 "art/path-2.glb";
    TUFT_0 "art/tuft-0.glb";
    TUFT_1 "art/tuft-1.glb";
    TUFT_2 "art/tuft-2.glb";
    TUFT_3 "art/tuft-3.glb";
    GRASS_0 "art/grass-0.glb";
    GRASS_1 "art/grass-1.glb";
    FARMER_BODY "art/farmer-body.glb";
    FARMER_ARM "art/farmer-arm.glb";
    FARMER_LEG "art/farmer-leg.glb";
    KEEPER_BODY "art/keeper-body.glb";
    KEEPER_ARM "art/keeper-arm.glb";
    KEEPER_LEG "art/keeper-leg.glb";
}

/// Every model's file under `assets/`: what the bake is told the game names.
pub fn paths() -> Vec<&'static str> {
    let crops = CROP_PATHS.iter().flatten();
    crops.chain(PROP_PATHS).copied().collect()
}

/// The groups, in the order they are written: `start`, then each crop's.
pub fn groups() -> Vec<String> {
    GROUPS.iter().map(|&(name, _)| name.to_owned()).collect()
}

/// What makes the art and bakes it, for a refusal of art that is not there.
pub const MADE_BY: &str = "make and bake the art again: `bun game/fixtures/plant-life/build.mjs` builds a page from nothing, and `game/fixtures/plant-life/scripts/art` bakes it for a window";

/// A session keeps records as they arrive. A native host already has them all.
pub struct Models {
    upload: Groups,
    records: Vec<(u64, Vec<u8>)>,
    /// Each record of the catalogue, a model's or a picture's: its digest and handle.
    every: Vec<(u64, u64)>,
}

struct Groups {
    assets: ModelAssets,
    groups: std::slice::Iter<'static, (&'static str, u64)>,
    arriving: Option<ModelArrival>,
    /// The bytes the last step wrote, every group's.
    written: u32,
    seed: Option<ArtSeed>,
}

/// A behaviour of the art's arrival broken on purpose, for a check to refuse.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArtSeed {
    /// Each step writes the session's default bound, whatever it is given.
    OwnBound,
    /// Each group a step arrives is given the whole bound afresh.
    BoundEachGroup,
}

/// The refusal of a catalogue the reader refuses.
fn refused(why: Refused) -> Refusal {
    refusal::catalogue(why.code(), why.fix())
}

/// Adds the garden's solids, which draw its models from `catalogue`, with the
/// sun's shadows, to `renderer` directly: [`add_to`] for a host that holds
/// the renderer itself.
pub fn add(renderer: &mut Renderer, shelf: &Shelf, catalogue: &[u8]) -> Result<Models, Refusal> {
    add_to(&mut Adding::new(renderer), shelf, catalogue)
}

/// Adds the garden's solids, which draw its models from `catalogue`, with the
/// sun's shadows: what a session shelving the garden's art calls. Refused,
/// before any producer is added: a catalogue the reader refuses, and one
/// that lacks a model the garden draws, naming its file.
pub fn add_to(adding: &mut Adding<'_>, shelf: &Shelf, catalogue: &[u8]) -> Result<Models, Refusal> {
    added(adding, shelf, catalogue, true)
}

/// [`add_to`] that does not check the catalogue holds every model the garden
/// draws: a seed, for a check to refuse.
#[doc(hidden)]
pub fn add_unchecked(
    renderer: &mut Adding<'_>,
    shelf: &Shelf,
    catalogue: &[u8],
) -> Result<Models, Refusal> {
    added(renderer, shelf, catalogue, false)
}

fn added(
    renderer: &mut Adding<'_>,
    shelf: &Shelf,
    catalogue: &[u8],
    checked: bool,
) -> Result<Models, Refusal> {
    let c = Catalogue::read(catalogue).map_err(refused)?;
    let held = |path: &'static str| match c.find(fnv1a(path.as_bytes())) {
        Some(e) if e.kind == Kind::Model => Ok(()),
        _ if !checked => Ok(()),
        _ => Err(refusal::uncatalogued(path, MADE_BY)),
    };
    for path in CROP_PATHS.iter().flatten().chain(PROP_PATHS) {
        held(path)?;
    }
    let assets = ModelAssets::with_capabilities(shelf.clone(), catalogue, renderer.capabilities())
        .map_err(refused)?;
    let mut solids = crate::look::solids();
    solids.cull();
    solids.lamps();
    solids.effects_without_patterns();
    solids.models(assets.clone());
    solids.shadows(Shadows::new().cascades(2).size(2048).distance(40.0));
    renderer.add(solids);
    renderer.add(exact_game_3d::Particles3D::new());
    // A picture two models name is one record: kept once, without a sort a page would link.
    let mut every: Vec<(u64, u64)> = Vec::new();
    let named = (0..c.len()).filter_map(|i| c.entry(i)).filter(|e| {
        e.kind == Kind::ModelPicture
            || (e.kind == Kind::Model && GROUPS.iter().any(|&(_, id)| id == e.group))
    });
    for e in named {
        if !every.iter().any(|kept| kept.0 == e.digest) {
            every.push((e.digest, e.handle));
        }
    }
    Ok(Models {
        upload: Groups {
            assets,
            groups: GROUPS.iter(),
            arriving: None,
            written: 0,
            seed: None,
        },
        records: Vec::new(),
        every,
    })
}

impl Models {
    /// The models of the catalogue not yet drawable: each a placeholder where a look names it.
    pub fn unarrived(&self) -> Vec<&'static str> {
        let ready = |p: &&str| self.upload.assets.ready(Model::named(p));
        paths().into_iter().filter(|p| !ready(p)).collect()
    }

    /// The bytes the last step wrote, of every group it arrived.
    pub fn written(&self) -> u32 {
        self.upload.written
    }

    /// Breaks the arrival on purpose, for a check to refuse.
    #[doc(hidden)]
    pub fn seed(&mut self, seed: ArtSeed) {
        self.upload.seed = Some(seed);
    }

    fn accepts(&self, digest: u64, bytes: &[u8]) -> Result<bool, Missed> {
        let Some(&(_, handle)) = self.every.iter().find(|e| e.0 == digest) else {
            return Ok(false);
        };
        let mut h = exact_game_core::data::Hasher::new();
        h.bytes(bytes);
        if h.finish() != digest {
            return Err((Refused::Digest, handle));
        }
        Ok(true)
    }

    fn missing_from<'a>(
        &'a self,
        records: &'a [(u64, Vec<u8>)],
    ) -> impl Iterator<Item = (u64, u64)> + 'a {
        self.every
            .iter()
            .copied()
            .filter(|e| !records.iter().any(|r| r.0 == e.0))
    }
}

impl exact_game_session::Arrives for Models {
    /// Every record of every group, pictures with them: a host fetches what it
    /// is told once, and a model's pictures are known only from its record.
    fn wanted(&self) -> Vec<u64> {
        self.missing_from(&self.records).map(|e| e.0).collect()
    }
    fn record(&mut self, digest: u64, bytes: Vec<u8>) -> Result<(), Missed> {
        if self.accepts(digest, &bytes)? && !self.records.iter().any(|r| r.0 == digest) {
            self.records.push((digest, bytes));
        }
        Ok(())
    }
    fn missing(&self) -> Option<u64> {
        self.missing_from(&self.records).next().map(|e| e.1)
    }
    fn step(&mut self, renderer: &mut Renderer, bound: u32) -> Result<bool, Missed> {
        self.upload.step(renderer, bound, &self.records)
    }
}

impl Groups {
    fn seeded(&self, seed: ArtSeed) -> bool {
        cfg!(debug_assertions) && self.seed == Some(seed)
    }

    /// Writes what is left of `bound` into one group after another: a group
    /// that ends inside a step leaves the rest of the bound to the next.
    fn step(
        &mut self,
        renderer: &mut Renderer,
        bound: u32,
        records: &[(u64, Vec<u8>)],
    ) -> Result<bool, Missed> {
        let bound = match self.seeded(ArtSeed::OwnBound) {
            true => exact_game_session::BOUND,
            false => bound,
        };
        let fresh = self.seeded(ArtSeed::BoundEachGroup);
        self.written = 0;
        loop {
            let Some(arrival) = &mut self.arriving else {
                let Some(&(group, _)) = self.groups.next() else {
                    return Ok(true);
                };
                let arrival = self.assets.group(group, bound);
                self.arriving = Some(arrival.map_err(|why| (why, 0))?);
                continue;
            };
            // Snapshot each pass so every model can name its picture handles
            // before one record supplies all handles sharing a digest.
            while arrival.wanted().next().is_some() {
                let mut wanted: Vec<_> = arrival.wanted().collect();
                let before = wanted.len();
                for (digest, bytes) in records {
                    if wanted.contains(digest) {
                        arrival.record(*digest, bytes.clone())?;
                        wanted.retain(|d| d != digest);
                    }
                }
                if wanted.len() == before {
                    return Ok(false);
                }
            }
            arrival.bound(bound.saturating_sub(self.written * u32::from(!fresh)));
            let done = arrival.step(renderer).map_err(|why| (why, 0))?;
            self.written += arrival.written();
            if !done {
                return Ok(false);
            }
            self.arriving = None;
        }
    }
}

/// A catalogue and every record it names, by digest.
pub type Baked = (Vec<u8>, Vec<(u64, Vec<u8>)>);

/// The catalogue and records the bake wrote under `dir` (`catalogue`,
/// `records/<digest>`), each record the catalogue (or its `EXCV1` variants) names.
#[cfg(not(target_arch = "wasm32"))]
pub fn baked(dir: &std::path::Path) -> Result<Baked, String> {
    let read = |p: std::path::PathBuf| {
        std::fs::read(&p).map_err(|e| format!("{}: {e}; fix: {MADE_BY}", p.display()))
    };
    let catalogue = read(dir.join("catalogue"))?;
    let digests = exact_game_asset::catalogue::digests(&catalogue)
        .map_err(|e| format!("{}: fix: {MADE_BY}", e.code()))?;
    let records = digests
        .into_iter()
        .map(|d| Ok((d, read(dir.join("records").join(format!("{d:016x}")))?)))
        .collect::<Result<_, String>>()?;
    Ok((catalogue, records))
}

/// Adds the garden's solids and writes every group of its models into them at
/// once: what a host that holds every record before its first frame does.
#[cfg(not(target_arch = "wasm32"))]
pub fn arrive_all(
    renderer: &mut Renderer,
    catalogue: &[u8],
    records: &[(u64, Vec<u8>)],
) -> Result<(), String> {
    use exact_game_session::supported_encodings;
    // Project any multi-variant `EXCV1` catalogue onto this renderer's capabilities.
    let projected =
        Catalogue::select_encoding(catalogue, supported_encodings(renderer.capabilities()))
            .map_err(|e| format!("{}: {}", e.code(), e.fix()))?;
    // The first frame must include every layer, including restored crops.
    renderer.layer_bound(u32::MAX);
    let refused = |(why, handle): Missed| format!("{} for {handle:#018x}", why.code());
    let mut models = add(renderer, &Shelf::default(), &projected).map_err(String::from)?;
    for (digest, bytes) in records {
        models.accepts(*digest, bytes).map_err(refused)?;
    }
    while !models
        .upload
        .step(renderer, u32::MAX, records)
        .map_err(refused)?
    {
        let missing = models.missing_from(records).count();
        if missing != 0 {
            return Err(format!(
                "{missing} records the catalogue names were not given"
            ));
        }
    }
    Ok(())
}
