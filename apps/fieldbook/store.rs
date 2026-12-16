// The window worker owns the index and refreshes it when a sibling changes the library.
// Each note is one canonical Note record. A commit replaces just that file.
use exact_engine_api::{CallFailure, CallFailureKind, Reply};
use exact_plan::Value::{self, Bool, Number, Record};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};

const PAGE: usize = 40;
const FOLDERS: [&str; 7] = ["all", "pinned", "inbox", "work", "ideas", "journal", "done"];
const INVALID: &str = "Invalid note. Restore the library from a backup.";
const CONFLICT: &str = "This note changed in another window. Duplicate your draft or revert.";

#[derive(Default, PartialEq)]
struct Note {
    id: u64,
    revision: u64,
    title: String,
    body: String,
    folder: String,
    tags: String,
    pinned: bool,
    archived: bool,
}

fn integer(value: &Value) -> Option<u64> {
    let n = value.as_number()?;
    (n.fract() == 0. && (0. ..=9_007_199_254_740_991.).contains(&n)).then_some(n as u64)
}

impl Note {
    fn decode(value: &Value) -> Option<Self> {
        let Record(fields) = value else { return None };
        let [id, revision, title, body, folder, tags, pinned, archived] = fields.as_ref() else {
            return None;
        };
        let folder = folder.as_str()?;
        if !FOLDERS[2..6].contains(&folder) {
            return None;
        }
        Some(Self {
            id: integer(id)?,
            revision: integer(revision)?,
            title: title.as_str()?.into(),
            body: body.as_str()?.into(),
            folder: folder.into(),
            tags: tags.as_str()?.into(),
            pinned: pinned.as_bool()?,
            archived: archived.as_bool()?,
        })
    }

    // Search the caption and surrounding prose without indexing the encoded picture.
    fn prose(&self) -> std::borrow::Cow<'_, str> {
        if !self.body.contains("](data:image/") {
            return self.body.as_str().into();
        }
        let mut text = String::new();
        let mut rest = self.body.as_str();
        while let Some((prefix, image)) = rest.split_once("![") {
            text.push_str(prefix);
            rest = image;
            let Some(end) = image.find(['[', ']', '\r', '\n']) else {
                text.push_str("![");
                break;
            };
            let (caption, suffix) = image.split_at(end);
            let payload = suffix
                .strip_prefix("](data:image/png;base64,")
                .or_else(|| suffix.strip_prefix("](data:image/jpeg;base64,"));
            if let Some((bytes, after)) = payload.and_then(|s| s.split_once(')')) {
                if !bytes.is_empty()
                    && bytes
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b))
                {
                    text.push_str(caption);
                    rest = after;
                    continue;
                }
            }
            text.push_str("![");
        }
        text.push_str(rest);
        text.into()
    }

    fn entry(&self, summary: bool) -> Value {
        let body = if summary {
            self.prose().trim().chars().take(85).collect::<String>()
        } else {
            self.body.clone()
        };
        Value::record(vec![
            Number(self.id as f64),
            Number(self.revision as f64),
            self.title.as_str().into(),
            body.into(),
            self.folder.as_str().into(),
            self.tags.as_str().into(),
            Bool(self.pinned),
            Bool(self.archived),
        ])
    }

    fn matches(&self, folder: &str) -> bool {
        match folder {
            "all" => !self.archived,
            "pinned" => !self.archived && self.pinned,
            "done" => self.archived,
            _ => !self.archived && self.folder == folder,
        }
    }
}

pub struct Store {
    dir: PathBuf,
    notes: BTreeMap<u64, Note>,
    loaded: Option<u64>,
    journal: PathBuf,
    unwritten: Option<Vec<u8>>,
    lease: File,
}

impl Drop for Store {
    fn drop(&mut self) {
        // A duplicate descriptor can keep the lock alive after this window closes.
        let _ = self.lease.unlock();
    }
}

impl Store {
    pub fn open(dir: PathBuf) -> Result<Self, String> {
        Self::claim(dir).map_err(|e| e.to_string())
    }

    // A slot has a stable lock file independent of its replaceable contents. Process
    // death releases that lock. A second live window cannot take or erase the draft.
    fn claim(dir: PathBuf) -> io::Result<Self> {
        let slots = dir.join("drafts");
        fs::create_dir_all(&slots)?;
        let mut chosen = None;
        for i in 0.. {
            let journal = slots.join(i.to_string());
            if chosen.is_some() && !journal.try_exists()? {
                break;
            }
            fs::create_dir_all(&journal)?;
            let lease = open_lock(&journal.join("lease"))?;
            match lease.try_lock() {
                Err(TryLockError::WouldBlock) => continue,
                Err(TryLockError::Error(e)) => return Err(e),
                Ok(()) => {}
            }
            let mut store = Self {
                dir: dir.clone(),
                notes: BTreeMap::new(),
                loaded: None,
                journal,
                unwritten: None,
                lease,
            };
            if let Some(mut note) = store.draft()? {
                // Recover into the inbox under a fresh identity, even if another
                // process has edited or removed the original in the meantime.
                note.id = 0;
                note.revision = 0;
                note.archived = false;
                note.folder = "inbox".to_owned();
                note.title = format!("Recovered · {}", note.title);
                store.commit(note, false, true)?;
            }
            if chosen.is_none() {
                chosen = Some(store);
            }
        }
        chosen.ok_or_else(|| io::Error::other("Cannot open a window draft"))
    }

    fn draft(&self) -> io::Result<Option<Note>> {
        match fs::read(self.journal.join("draft")) {
            Ok(bytes) => Value::from_bytes(&bytes)
                .ok()
                .and_then(|value| Note::decode(&value))
                .map(Some)
                .ok_or_else(|| {
                    io::Error::other("Unreadable draft. Preserve the drafts folder for recovery.")
                }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn flush_checkpoint(&mut self) -> io::Result<()> {
        if let Some(bytes) = &self.unwritten {
            replace(&self.journal, "draft", bytes)?;
            self.unwritten = None;
        }
        Ok(())
    }

    fn discard(&mut self) -> io::Result<()> {
        match fs::remove_file(self.journal.join("draft")) {
            Ok(()) => File::open(&self.journal)?.sync_all()?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        self.unwritten = None;
        Ok(())
    }

    pub fn call(&mut self, source: &str, args: &[u8]) -> Reply {
        let bad = |kind, msg: &str| Reply::Called(Err(CallFailure::new(kind, msg)));
        let Ok(Value::List(values)) = Value::from_bytes(args) else {
            return bad(
                CallFailureKind::BadArguments,
                "Expected a list of note arguments.",
            );
        };
        let result = match (source, values.as_ref()) {
            ("listNotes", [folder, query, page, selected]) => {
                let (Some(folder), Some(query), Some(page), Some(selected)) = (
                    folder.as_str(),
                    query.as_str(),
                    integer(page),
                    integer(selected),
                ) else {
                    return bad(CallFailureKind::BadArguments, "Invalid list request.");
                };
                self.list(folder, query, page, selected)
            }
            ("libraryVersion", []) => self.generation().map(|n| Number(n as f64)),
            ("discardDraft", []) => self.discard().map(|_| Bool(true)),
            ("checkpointDraft" | "saveNote", [entry]) => match Note::decode(entry) {
                Some(_) if source == "checkpointDraft" => {
                    self.unwritten = Some(entry.to_bytes());
                    self.flush_checkpoint().map(|_| Bool(true))
                }
                // Compare the save with the latest checkpoint, even after a write
                // failure. Older journal bytes must not look like later typing.
                Some(note) => self
                    .flush_checkpoint()
                    .and_then(|_| self.commit(note, false, false)),
                None => return bad(CallFailureKind::BadArguments, "Invalid note fields."),
            },
            ("removeNote", [id, rev]) => {
                let (Some(id), Some(revision)) = (integer(id), integer(rev)) else {
                    return bad(
                        CallFailureKind::BadArguments,
                        "Expected a note id and revision.",
                    );
                };
                self.commit(
                    Note {
                        id,
                        revision,
                        ..Note::default()
                    },
                    true,
                    false,
                )
            }
            (
                "listNotes" | "saveNote" | "removeNote" | "libraryVersion" | "checkpointDraft"
                | "discardDraft",
                _,
            ) => {
                return bad(
                    CallFailureKind::BadArguments,
                    "Invalid arguments for note operation.",
                )
            }
            _ => return bad(CallFailureKind::UnknownSource, "Unknown note operation."),
        };
        match result {
            Ok(value) => Reply::Called(Ok(value.to_bytes())),
            Err(error) => bad(CallFailureKind::Unavailable, &error.to_string()),
        }
    }

    fn read_note(&self, path: &Path, epoch: u64) -> io::Result<Note> {
        Value::from_bytes(&fs::read(path)?)
            .ok()
            .and_then(|v| Note::decode(&v))
            .filter(|n| {
                n.id > 0
                    && n.id <= n.revision
                    && n.revision <= epoch
                    && path == self.dir.join(format!("{}.note", n.id))
            })
            .ok_or_else(|| io::Error::other(INVALID))
    }

    // The lock file also carries a hint for a live sibling one edit behind. This
    // is never a source of truth. A cold start, gap or old lock file reads the index.
    fn changed_id(&self, lock: &mut File, epoch: u64) -> Option<u64> {
        if self.loaded? + 1 != epoch {
            return None;
        }
        let mut bytes = [0; 8];
        lock.read_exact(&mut bytes).ok()?;
        if u64::from_le_bytes(bytes) != epoch {
            return None;
        }
        lock.read_exact(&mut bytes).ok()?;
        let id = u64::from_le_bytes(bytes);
        (1..=epoch).contains(&id).then_some(id)
    }

    // All windows and all processes take the same advisory lock, held through publication.
    fn acquire(&mut self) -> io::Result<(File, u64)> {
        let mut lock = open_lock(&self.dir.join("library.lock"))?;
        lock.lock()?;
        let epoch = self.generation()?;
        if self.loaded == Some(epoch) {
            return Ok((lock, epoch));
        }
        if let Some(id) = self.changed_id(&mut lock, epoch) {
            match self.read_note(&self.dir.join(format!("{id}.note")), epoch) {
                Ok(note) => {
                    self.notes.insert(id, note);
                }
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    self.notes.remove(&id);
                }
                Err(e) => return Err(e),
            }
        } else {
            let mut notes = BTreeMap::new();
            for item in fs::read_dir(&self.dir)? {
                let path = item?.path();
                if path.extension().is_some_and(|ext| ext == "note") {
                    let note = self.read_note(&path, epoch)?;
                    notes.insert(note.id, note);
                }
            }
            self.notes = notes;
        }
        self.loaded = Some(epoch);
        Ok((lock, epoch))
    }

    fn generation(&self) -> io::Result<u64> {
        match fs::read(self.dir.join("generation")) {
            Ok(bytes) => Ok(u64::from_le_bytes(
                bytes.try_into().map_err(|_| io::Error::other(INVALID))?,
            )),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0),
            Err(e) => Err(e),
        }
    }

    fn commit(&mut self, mut note: Note, delete: bool, recover: bool) -> io::Result<Value> {
        let (mut lock, epoch) = self.acquire()?;
        if note.id == 0 {
            if delete || note.revision != 0 {
                return Err(io::Error::other(CONFLICT));
            }
        } else {
            let path = self.dir.join(format!("{}.note", note.id));
            match self.read_note(&path, epoch) {
                Ok(saved) if saved.revision == note.revision => {}
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => return Err(io::Error::other(CONFLICT)),
            }
        }
        if epoch >= 9_007_199_254_740_991 {
            return Err(io::Error::other("Note counter exhausted."));
        }
        let next = epoch + 1;
        let publish_draft = !delete
            && (recover
                || self.draft()?.is_none_or(|mut draft| {
                    // A later keystroke can already have checkpointed against the previous
                    // revision while an earlier save was in flight.
                    draft.revision = note.revision;
                    draft.id = note.id;
                    draft == note
                }));
        // Reserve first. An interrupted write may skip an id but cannot reuse one or
        // leave another window trusting a cached copy of a changed file.
        self.loaded = None;
        replace(&self.dir, "generation", &next.to_le_bytes())?;
        if note.id == 0 {
            note.id = next;
        }
        note.revision = next;
        let id = note.id;
        lock.rewind()?;
        lock.write_all(&next.to_le_bytes())?;
        lock.write_all(&id.to_le_bytes())?;
        let name = format!("{id}.note");
        if delete {
            fs::remove_file(self.dir.join(name))?;
            File::open(&self.dir)?.sync_all()?;
            self.notes.remove(&id);
        } else {
            let data = note.entry(false).to_bytes();
            if publish_draft {
                // One rename publishes the note and consumes the recovery record.
                // A crash cannot publish a note and leave its old journal behind.
                replace(&self.journal, "draft", &data)?;
                fs::rename(self.journal.join("draft"), self.dir.join(&name))?;
                File::open(&self.dir)?.sync_all()?;
                File::open(&self.journal)?.sync_all()?;
            } else {
                replace(&self.dir, &name, &data)?;
            }
            self.notes.insert(id, note);
        }
        self.loaded = Some(next);
        Ok(if delete {
            Number(0.)
        } else {
            Value::record(vec![Number(id as f64), Number(next as f64)])
        })
    }

    fn list(&mut self, folder: &str, query: &str, page: u64, selected: u64) -> io::Result<Value> {
        let (_, epoch) = self.acquire()?;
        let needle = query.trim().to_lowercase();
        let mut counts = [0usize; FOLDERS.len()];
        let mut visible = Vec::new();
        for note in self.notes.values() {
            for (index, key) in FOLDERS.iter().enumerate() {
                counts[index] += usize::from(note.matches(key));
            }
            if note.matches(folder)
                && (needle.is_empty()
                    || note.title.to_lowercase().contains(&needle)
                    || note.tags.to_lowercase().contains(&needle)
                    || note.prose().to_lowercase().contains(&needle))
            {
                visible.push(note);
            }
        }
        visible.sort_unstable_by_key(|note| (!note.pinned, std::cmp::Reverse(note.revision)));
        let index = visible.iter().position(|n| n.id == selected);
        let last = visible.len().saturating_sub(1) / PAGE;
        let page = index.map_or((page as usize).min(last), |i| i / PAGE);
        let start = page * PAGE;
        let rows = visible
            .iter()
            .skip(start)
            .take(PAGE)
            .map(|n| n.entry(true))
            .collect();
        let detail = visible
            .get(index.unwrap_or(start))
            .map_or_else(|| Note::default().entry(false), |n| n.entry(false));
        Ok(Value::record(vec![
            Value::list(rows),
            detail,
            Number(visible.len() as f64),
            Number(page as f64),
            Number(last as f64),
            Value::list(counts.iter().map(|&n| Number(n as f64)).collect()),
            Number(epoch as f64),
        ]))
    }
}

fn open_lock(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

fn replace(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let stage = dir.join("pending");
    // An interrupted commit can leave an unpublished stage. The lock is held.
    match fs::remove_file(&stage) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut file = File::create_new(&stage)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    fs::rename(stage, dir.join(name))?;
    File::open(dir)?.sync_all()
}
