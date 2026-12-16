//! The durable slot belongs to the mounted game, not the GTK process (LLP 1231.000 D13).
#![forbid(unsafe_code)]

use super::{reason, Canvas};
use exact_game_durable::Store;
use exact_game_host::{WallTime, World};
use exact_game_hosted::HostedWorld;
use exact_game_native::DirectoryStore;
use exact_gpu_manifest::sha256;
use std::{
    fs::{self, File},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::Path,
};

const ACTIVE: &str = "world";
const OWNER: &str = "owner";

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Restore {
    Ready = 0,
    Damaged = 1,
    Incompatible = 3,
}

enum State {
    Live,
    Rejected(Vec<u8>),
    Writing(Vec<u8>),
}

pub(super) struct Slot {
    store: DirectoryStore,
    lease: File,
    state: State,
}

fn explain(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Slot {
    fn open(root: &Path) -> Result<Self, String> {
        if !root.is_absolute() {
            return Err("expected an absolute game data directory".into());
        }
        fs::create_dir_all(root).map_err(explain)?;
        let lease = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(root.join(OWNER))
            .map_err(explain)?;
        lease.try_lock().map_err(explain)?;
        let store = DirectoryStore::open(root).map_err(explain)?;
        Ok(Self {
            store,
            lease,
            state: State::Live,
        })
    }

    fn check_owner(&self) -> Result<(), String> {
        let current = self
            .store
            .directory()
            .join(OWNER)
            .metadata()
            .map_err(explain)?;
        let held = self.lease.metadata().map_err(explain)?;
        if (current.dev(), current.ino()) != (held.dev(), held.ino()) {
            return Err("the game directory changed during play".into());
        }
        Ok(())
    }

    fn restore(&mut self, world: &mut HostedWorld, now: WallTime) -> Result<Restore, String> {
        self.check_owner()?;
        let Some(bytes) = self.store.get(ACTIVE).map_err(explain)? else {
            return Ok(Restore::Ready);
        };
        if let Some((digest, envelope)) = bytes.split_at_checked(32) {
            if sha256(envelope) == digest {
                return Ok(match world.load_on_mount(envelope, now) {
                    Ok(()) => Restore::Ready,
                    Err(_) => Restore::Incompatible,
                });
            }
        }
        self.state = State::Rejected(bytes);
        Ok(Restore::Damaged)
    }

    fn write(store: &mut DirectoryStore, name: &str, bytes: &[u8]) -> Result<(), String> {
        store.put(name, bytes).map_err(explain)?;
        File::open(store.directory())
            .and_then(|f| f.sync_all())
            .map_err(explain)
    }

    fn archive(&mut self) -> Result<(), String> {
        self.check_owner()?;
        let State::Rejected(bytes) = &self.state else {
            return Err("no rejected game to set aside".into());
        };
        let name: String = sha256(bytes).iter().map(|b| format!("{b:02x}")).collect();
        Self::write(&mut self.store, &name, bytes)?;
        Store::drop(&mut self.store, ACTIVE).map_err(explain)
    }

    fn commit(&mut self, capture: impl FnOnce() -> Result<Vec<u8>, String>) -> Result<(), String> {
        if matches!(self.state, State::Live) {
            let envelope = capture()?;
            let mut bytes = sha256(&envelope).to_vec();
            bytes.extend(envelope);
            self.state = State::Writing(bytes);
        }
        self.check_owner()?;
        let State::Writing(bytes) = &self.state else {
            return Err("refusing to replace a rejected game".into());
        };
        Self::write(&mut self.store, ACTIVE, bytes)?;
        self.state = State::Live;
        Ok(())
    }
}

impl Canvas {
    pub(super) fn attach_slot(&mut self, root: &Path) -> Result<Restore, String> {
        if self.slot.is_some() || self.size != [0, 0] {
            return Err("attach storage once before the first frame".into());
        }
        let mut slot = Slot::open(root)?;
        let now = self.wall();
        let restored = slot.restore(&mut self.world, now)?;
        if restored != Restore::Incompatible {
            self.slot = Some(slot);
        }
        Ok(restored)
    }

    pub(super) fn persist(&mut self, op: u8) -> Result<(), String> {
        let now = self.wall();
        let slot = self.slot.as_mut().ok_or("no game storage")?;
        match op {
            0 => slot.commit(|| self.world.save(now).map_err(reason)),
            1 if matches!(slot.state, State::Writing(_)) => {
                slot.state = State::Live;
                Ok(())
            }
            2 => slot.archive(),
            _ => Err("unexpected save operation".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let id = super::super::time(rustix::time::ClockId::Boottime);
            let path = std::env::temp_dir().join(format!("exact-game-{}-{id}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn lease_outlives_an_individual_write() {
        let dir = Temp::new();
        let mut slot = Slot::open(&dir.0).unwrap();
        slot.store.put(ACTIVE, b"old").unwrap();
        assert!(Slot::open(&dir.0).is_err());
        drop(slot);
        assert_eq!(
            Slot::open(&dir.0)
                .unwrap()
                .store
                .get(ACTIVE)
                .unwrap()
                .unwrap(),
            b"old"
        );
    }

    #[test]
    fn failed_commit_retries_the_same_capture() {
        let dir = Temp::new();
        let mut slot = Slot::open(&dir.0).unwrap();
        slot.commit(|| Ok(b"old".to_vec())).unwrap();
        let lease = dir.0.join(OWNER);
        let moved = dir.0.join("previous");
        fs::rename(&lease, &moved).unwrap();
        File::create(&lease).unwrap();
        assert!(slot.commit(|| Ok(b"new".to_vec())).is_err());
        let read = |slot: &Slot| slot.store.get(ACTIVE).unwrap().unwrap()[32..].to_vec();
        assert_eq!(read(&slot), b"old");
        fs::rename(moved, lease).unwrap();
        slot.commit(|| panic!("must not capture another state"))
            .unwrap();
        assert_eq!(read(&slot), b"new");
    }

    #[test]
    #[ignore = "requires the baked Vulkan bundle and a device"]
    fn relaunch_preserves_the_pending_command_and_first_hidden_time_once() {
        let temp = Temp::new();
        let bundle = fs::read(std::env::var("EXACT_LINUX_WORLD").unwrap()).unwrap();
        let digest = std::env::var("EXACT_LINUX_SHA").unwrap();
        #[cfg(feature = "plant")]
        let assets = fs::read(std::env::var("EXACT_LINUX_ASSETS").unwrap()).unwrap();
        #[cfg(feature = "plant")]
        let open = || Canvas::garden(&bundle, &digest, &assets).unwrap();
        #[cfg(not(feature = "plant"))]
        let open = || Canvas::open(&bundle, &digest).unwrap();
        let period = 16_666_667;
        #[cfg(feature = "plant")]
        let (command, key, value) = ("act", "plants", 1);
        #[cfg(all(not(feature = "plant"), feature = "swarm"))]
        let (command, key, value) = ("spawn", "wave", 2);
        #[cfg(not(any(feature = "swarm", feature = "plant")))]
        let (command, key, value) = ("aim_right", "aimDeg", 8);

        let mut game = open();
        assert_eq!(game.attach_slot(&temp.0).unwrap(), Restore::Ready);
        game.draw([360, 640], 0, period).unwrap();
        game.post(period, command).unwrap();
        game.world
            .state(exact_game_host::Event::Hide, WallTime(10))
            .unwrap();
        game.persist(0).unwrap();
        game.persist(0).unwrap();
        drop(game);

        for attempt in 0..2 {
            let mut game = open();
            let mut slot = Slot::open(&temp.0).unwrap();
            let at = if attempt == 0 {
                WallTime(75)
            } else {
                game.wall()
            };
            assert_eq!(slot.restore(&mut game.world, at).unwrap(), Restore::Ready);
            game.slot = Some(slot);
            for i in 0..4 {
                game.draw([360, 640], i * period, period).unwrap();
            }
            let hud: serde_json::Value = serde_json::from_str(&game.record).unwrap();
            assert_eq!(hud[key], value);
            if attempt == 0 {
                assert_eq!(game.world.last_absence(), Some(65));
            }
            game.persist(0).unwrap();
        }

        let mut slot = Slot::open(&temp.0).unwrap();
        let mut damaged = slot.store.get(ACTIVE).unwrap().unwrap();
        *damaged.last_mut().unwrap() ^= 1;
        // An intact envelope a new game cannot read must not offer archival.
        let payload = b"different format";
        let incompatible = [sha256(payload).as_slice(), payload].concat();
        slot.store.put(ACTIVE, &incompatible).unwrap();
        drop(slot);
        let mut other = open();
        assert_eq!(other.attach_slot(&temp.0).unwrap(), Restore::Incompatible);
        assert!(other.persist(2).is_err());
        drop(other);
        let mut slot = Slot::open(&temp.0).unwrap();
        assert_eq!(slot.store.get(ACTIVE).unwrap().unwrap(), incompatible);
        slot.store.put(ACTIVE, &damaged).unwrap();
        drop(slot);
        let mut game = open();
        assert_eq!(game.attach_slot(&temp.0).unwrap(), Restore::Damaged);
        assert!(game.persist(0).is_err());
        assert_eq!(
            game.slot
                .as_ref()
                .unwrap()
                .store
                .get(ACTIVE)
                .unwrap()
                .unwrap(),
            damaged
        );
        game.persist(2).unwrap();
        drop(game);
        let slot = Slot::open(&temp.0).unwrap();
        assert!(slot.store.get(ACTIVE).unwrap().is_none());
        let names = slot.store.names().unwrap();
        assert_eq!(names.len(), 1);
        assert_eq!(slot.store.get(&names[0]).unwrap().unwrap(), damaged);
    }
}
