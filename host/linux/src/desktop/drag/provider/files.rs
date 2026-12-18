//! Materialize an ordered file list on its first read. Receivers may
//! open the paths after the drag and the originating process have ended.
use super::{decode, Photos};
use std::{
    fs::{self, File},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

const MIB: usize = 1024 * 1024;
const LIFETIME: Duration = Duration::from_secs(3600);

struct Item {
    name: String,
    bytes: Arc<[u8]>,
}

struct Published {
    paths: Vec<PathBuf>,
    _lease: File,
}

pub(super) struct Collection {
    items: Vec<Item>,
    total: usize,
    published: OnceLock<io::Result<Published>>,
}

fn filename(path: &str, title: &str) -> Option<String> {
    if title.trim().is_empty()
        || title.starts_with('.')
        || title.contains(['/', ':', '\\'])
        || title.chars().any(char::is_control)
    {
        return None;
    }
    let mut name = title.to_owned();
    if exact_linux_api::photos::mime(path) != exact_linux_api::photos::mime(title) {
        name.push('.');
        name.push_str(&path.rsplit_once('.')?.1.to_ascii_lowercase());
    }
    (name.len() <= 255).then_some(name)
}

impl Collection {
    pub fn read(paths: &str, names: &str, photos: &Photos) -> Option<Self> {
        let paths = decode(paths)?;
        let names = decode(names)?;
        if paths.is_empty() || paths.len() != names.len() {
            return None;
        }
        let mut items = Vec::new();
        let mut total = 0;
        for (path, title) in paths.iter().zip(&names) {
            let name = filename(path, title)?;
            let bytes = photos.get(path)?;
            total += bytes.len();
            if total > 64 * MIB {
                return None;
            }
            items.push(Item { name, bytes });
        }
        Some(Self {
            items,
            total,
            published: OnceLock::new(),
        })
    }

    pub fn paths(&self) -> Result<Vec<PathBuf>, String> {
        self.paths_in(&gtk4::glib::user_cache_dir().join("exact-transfers-v1"))
    }

    fn paths_in(&self, root: &Path) -> Result<Vec<PathBuf>, String> {
        self.published
            .get_or_init(|| self.stage(root))
            .as_ref()
            .map(|p| p.paths.clone())
            .map_err(|e| e.to_string())
    }

    fn stage(&self, root: &Path) -> io::Result<Published> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)?;
        let info = root.symlink_metadata()?;
        if !info.is_dir()
            || info.mode() & 0o077 != 0
            || info.uid() != rustix::process::getuid().as_raw()
        {
            return Err(io::Error::other("expected a private transfer cache"));
        }
        let guard = File::open(root)?;
        guard.lock()?;
        room(root, self.total)?;
        let dir = tempfile::Builder::new()
            .prefix(&format!("drag-{}-", self.total))
            .tempdir_in(root)?;
        let lease = File::open(dir.path())?;
        lease.lock()?;
        let mut paths = Vec::new();
        for (index, item) in self.items.iter().enumerate() {
            // Independent directories also preserve equal basenames.
            let folder = dir.path().join(index.to_string());
            fs::DirBuilder::new().mode(0o700).create(&folder)?;
            let path = folder.join(&item.name);
            let mut file = File::options()
                .write(true)
                .create_new(true)
                .mode(0o400)
                .open(&path)?;
            file.write_all(&item.bytes)?;
            paths.push(path);
        }
        let _ = dir.keep();
        Ok(Published {
            paths,
            _lease: lease,
        })
    }
}

// Serialize reclamation and accounting across windows and app instances.
// The per-export lock outlives the directory lock and protects active reads.
fn room(root: &Path, mut bytes: usize) -> io::Result<()> {
    let mut count = 0;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(size) = name
            .to_str()
            .and_then(|s| s.strip_prefix("drag-"))
            .and_then(|s| s.split_once('-'))
            .and_then(|(size, _)| size.parse::<usize>().ok())
        else {
            continue;
        };
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let dir = File::open(entry.path())?;
        if dir
            .metadata()?
            .modified()?
            .elapsed()
            .is_ok_and(|t| t >= LIFETIME)
            && dir.try_lock().is_ok()
        {
            fs::remove_dir_all(entry.path())?;
        } else {
            bytes = bytes.saturating_add(size);
            count += 1;
        }
    }
    if count >= 128 || bytes > 256 * MIB {
        return Err(io::Error::other("Linux photo transfer cache is full"));
    }
    Ok(())
}

#[test]
fn seeded_rich_declines_an_entire_invalid_collection() {
    let photos = super::catalogue();
    let pair = "assets%2Fa.png\nassets%2Fb%20%26%20c.png\n";
    for name in [
        "",
        "%2Ehidden",
        "..%2Fout",
        "a%5Cb",
        "n%0A",
        "bad%00",
        "bad%3A",
        "%",
        "  ",
    ] {
        assert!(
            Collection::read(pair, &format!("Valid\n{name}\n"), &photos).is_none(),
            "{name}"
        );
    }
    assert!(Collection::read("assets%2Fa.png\nassets%2Fgone.png\n", "A\nB\n", &photos).is_none());
    assert!(Collection::read(pair, "Only\n", &photos).is_none());
    assert!(Collection::read(pair, "A\nB", &photos).is_none());
    assert!(Collection::read("", "", &photos).is_none());
    assert!(filename("a.png", &"e".repeat(252)).is_none());
    assert_eq!(filename("a.jpeg", "山.JPG").as_deref(), Some("山.JPG"));
}

#[test]
fn seeded_rich_stages_once_and_keeps_active_files_during_reclamation() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path().join("cache");
    let photos = super::catalogue();
    let album = Collection::read(
        "assets%2Fa.png\nassets%2Fb%20%26%20c.png\n",
        "Trip\nTrip\n",
        &photos,
    )
    .unwrap();
    assert!(!cache.exists());
    let paths = std::thread::scope(|scope| {
        let second = scope.spawn(|| album.paths_in(&cache).unwrap());
        let first = album.paths_in(&cache).unwrap();
        assert_eq!(first, second.join().unwrap());
        first
    });
    assert_ne!(paths[0], paths[1]);
    assert_eq!(paths[0].file_name(), paths[1].file_name());
    assert_eq!(
        fs::read(&paths[0]).unwrap(),
        &*photos.get("assets/a.png").unwrap()
    );
    let dir = paths[0].parent().unwrap().parent().unwrap();
    File::open(dir)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH)
        .unwrap();
    assert!(room(&cache, 256 * MIB).is_err());
    assert!(dir.is_dir());
    drop(album);
    assert!(paths[1].is_file());
    assert!(room(&cache, 256 * MIB).is_ok());
    assert!(!dir.exists());
    let invalid = Collection {
        items: vec![
            Item {
                name: "ok.png".into(),
                bytes: Arc::from(&b"A"[..]),
            },
            Item {
                name: "missing/path".into(),
                bytes: Arc::from(&b"B"[..]),
            },
        ],
        total: 2,
        published: OnceLock::new(),
    };
    assert!(invalid.paths_in(&cache).is_err());
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
}
