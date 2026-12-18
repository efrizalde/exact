//! What a game gives the window's host to start a world: its identity, its args,
//! its seed and the producers that draw it.
use crate::{held, Consumer, DirectoryStore, Reader, Seed};
use exact_game_asset::Shelf;
use exact_game_core::{Game, Identity};
use exact_game_durable::Store;
use exact_game_render_core::Renderer;
use exact_game_session::{NativeProducers, Origin, Session};
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) const SAVE: &str = "whole-save";

pub(crate) struct Restored {
    pub store: Option<DirectoryStore>,
    pub bindings: Option<exact_game_session::Bindings>,
    pub refusal: Option<String>,
}

/// Where a consumer is made: a window's live loop, or a held run, which opens no
/// device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Run {
    Live,
    Held,
}

/// What adds the producers that draw pictures from a shelf.
type Add = fn(&mut Renderer, &Shelf);

/// A world of game `G` to start: the game's identity, its args, its seed and the
/// producers that draw it.
pub struct Start<G: Game> {
    identity: Identity,
    args: G::Args,
    seed: u64,
    producers: NativeProducers,
    consumer: Option<fn(Run, Reader) -> Consumer>,
    surface: Option<fn() -> Box<dyn crate::Surface>>,
    store: Option<PathBuf>,
    pictures: Option<(PathBuf, Add)>,
    shaders: Option<std::sync::Arc<[u8]>>,
}

impl<G: Game> Clone for Start<G> {
    fn clone(&self) -> Self {
        Start {
            identity: self.identity,
            args: self.args.clone(),
            seed: self.seed,
            producers: self.producers.clone(),
            consumer: self.consumer,
            surface: self.surface,
            store: self.store.clone(),
            pictures: self.pictures.clone(),
            shaders: self.shaders.clone(),
        }
    }
}

impl<G: Game> Start<G> {
    /// A world of `args` for the game of `identity`: the digests of its logic and
    /// its simulation content (LLP 1183.000 F7), which its saves carry and a load
    /// checks. Its seed is zero and it draws nothing until given producers.
    pub fn new(identity: Identity, args: G::Args) -> Self {
        Start {
            identity,
            args,
            seed: 0,
            producers: Arc::new(|_| {}),
            consumer: None,
            surface: None,
            store: None,
            pictures: None,
            shaders: None,
        }
    }

    /// Draws pictures from files (LLP 1183.006): `baked` is the directory the bake
    /// wrote (`facts`, `catalogue`, `records/<digest>`), and `add` adds the
    /// producers that draw from the shelf, after those `producers` adds. The world
    /// starts from the facts, and shows nothing until every record of `start` has
    /// arrived.
    pub fn pictures(self, baked: impl Into<PathBuf>, add: fn(&mut Renderer, &Shelf)) -> Self {
        let pictures = Some((baked.into(), add));
        Start { pictures, ..self }
    }

    /// The game's shader bundle (LLP 1187 D3): its table from selection to key,
    /// then its executor's manifest. A device that compiles no source registers it;
    /// one that compiles source never reads it. A start given one has its sessions'
    /// renderers record their selections.
    pub fn shaders(self, bundle: impl Into<std::sync::Arc<[u8]>>) -> Self {
        let shaders = Some(bundle.into());
        Start { shaders, ..self }
    }

    pub(crate) fn bundle(&self) -> Option<&[u8]> {
        self.shaders.as_deref()
    }

    #[cfg(all(feature = "wgpu", any(target_os = "macos", target_os = "linux")))]
    pub(crate) fn shared_bundle(&self) -> Option<Arc<[u8]>> {
        self.shaders.clone()
    }

    pub fn seed(self, seed: u64) -> Self {
        Start { seed, ..self }
    }

    pub fn producers(self, producers: impl Fn(&mut Renderer) + Send + Sync + 'static) -> Self {
        Start {
            producers: Arc::new(producers),
            ..self
        }
    }

    /// What the world's loop hands what leaves the world each turn, made on the
    /// world's thread by `make`, with its reader. A start with none keeps no
    /// deliveries.
    pub fn consumer(self, make: fn(Run, Reader) -> Consumer) -> Self {
        let consumer = Some(make);
        Start { consumer, ..self }
    }

    /// Installs a surface-record producer for an overlay UI (e.g. Contract HUD).
    pub fn surface(self, make: fn() -> Box<dyn crate::Surface>) -> Self {
        let surface = Some(make);
        Start { surface, ..self }
    }

    /// Keeps a whole save and its player settings in one blob in `directory`.
    pub fn store(self, directory: impl Into<PathBuf>) -> Self {
        Start {
            store: Some(directory.into()),
            ..self
        }
    }

    /// Keeps data in the platform application-data directory for `application`.
    pub fn store_default(self, application: &str) -> Result<Self, String> {
        Ok(self.store(default_store(application)?))
    }

    pub(crate) fn keeps_saves(&self) -> bool {
        self.store.is_some()
    }

    pub fn args(&self) -> &G::Args {
        &self.args
    }

    pub(crate) fn parts(&self) -> (Identity, u64, &NativeProducers) {
        (self.identity, self.seed, &self.producers)
    }

    /// Whether the world starts from content it was supplied (its pictures'
    /// facts), which a save it loads names by digest.
    pub(crate) fn supplies(&self) -> bool {
        self.pictures.is_some()
    }

    pub(crate) fn consumes(&self) -> Option<fn(Run, Reader) -> Consumer> {
        self.consumer
    }

    pub(crate) fn surfaces(&self) -> Option<fn() -> Box<dyn crate::Surface>> {
        self.surface
    }

    /// A session holding the world; refuses a registration the core refuses, and
    /// with pictures, a file it cannot read or a record the session refuses.
    pub fn session(&self, seed: Option<Seed>) -> Result<Session, String> {
        let mut session = sized(seed);
        // A start given a shader bundle may run where the device compiles no source.
        if self.shaders.is_some() {
            session.record_shader_selections()?;
        }
        if let Some((baked, add)) = &self.pictures {
            crate::shelf::make::<G>(&mut session, self, baked, *add, seed)?;
            return Ok(session);
        }
        session.make(|| {
            Ok(Origin::native::<G>(
                self.identity,
                self.args.clone(),
                self.seed,
                self.producers.clone(),
            ))
        })?;
        Ok(session)
    }

    pub(crate) fn restore(
        &self,
        session: &mut Session,
        defaults: Option<exact_game_session::Bindings>,
    ) -> Result<Restored, String> {
        let Some(directory) = &self.store else {
            return Ok(Restored {
                store: None,
                bindings: defaults,
                refusal: None,
            });
        };
        let mut store = DirectoryStore::open(directory).map_err(|e| e.to_string())?;
        let (bindings, refusal) = match store.get(SAVE).map_err(|e| e.to_string())? {
            Some(blob) => match (|| {
                let (save, settings) = held::kept_parts(&blob)?;
                let settings = exact_game_session::PlayerSettings::decode(settings)?;
                let bindings = settings.bindings().cloned();
                if !save.is_empty() {
                    session.load(save)?;
                }
                session.restore_settings(settings)?;
                Ok::<_, String>(bindings)
            })() {
                Ok(bindings) => (bindings, None),
                Err(error) => {
                    store.drop(SAVE).map_err(|e| e.to_string())?;
                    *session = self.session(None)?;
                    let coded = error.as_bytes().get(0..5).is_some_and(|code| {
                        code[0] == b'E' && code[1..].iter().all(u8::is_ascii_digit)
                    });
                    let reason = if coded {
                        error
                    } else {
                        format!("E0743: stored data is malformed ({error}); fix: reset it and keep a new save")
                    };
                    (defaults, Some(reason))
                }
            },
            None => (defaults, None),
        };
        Ok(Restored {
            store: Some(store),
            bindings,
            refusal,
        })
    }
}

/// The default application-data directory: `Library/Application Support/<application>`
/// under the home directory on macOS, and `$XDG_DATA_HOME/<application>` or
/// `.local/share/<application>` under the home directory on Linux.
pub fn default_store(application: &str) -> Result<PathBuf, String> {
    exact_game_durable::valid_name(application).map_err(|e| e.to_string())?;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    let absolute = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    #[cfg(target_os = "macos")]
    let base = absolute("HOME").map(|home| home.join("Library/Application Support"));
    #[cfg(target_os = "linux")]
    let base = absolute("XDG_DATA_HOME")
        .or_else(|| absolute("HOME").map(|home| home.join(".local/share")));
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let base: Option<PathBuf> = None;
    base.map(|path| path.join(application)).ok_or_else(|| {
        "application data directory unavailable; fix: call Start::store with a directory".into()
    })
}

/// A session with no world, which knows sizes as a seeded session does.
pub(crate) fn sized(seed: Option<Seed>) -> Session {
    #[cfg_attr(not(debug_assertions), allow(unused_mut))]
    let mut session = Session::new(1, 0);
    #[cfg(debug_assertions)]
    {
        session.seed = seed.and_then(Seed::shared);
    }
    let _ = seed;
    session
}

#[cfg(test)]
mod tests;
