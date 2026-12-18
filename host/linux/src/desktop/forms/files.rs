//! A provider grants a read. Only the owning worker can publish the resulting copies.
use super::*;
use exact_core_engine::forms::Picker;
use gtk4::gio;
use std::{
    fs::File,
    io::{Read, Write},
    os::{fd::AsRawFd, unix::fs::FileExt as _},
    path::{Path, PathBuf},
    sync::Mutex,
};

#[cfg(test)]
#[path = "../../../tests/desktop/imports.rs"]
pub(in crate::desktop) mod tests;

const MIB: usize = 1024 * 1024;
const MAX_BYTES: usize = 512 * MIB;
const MAX_FILES: usize = 512;
const MAX_BATCH: usize = 64;
const FULL: &str = "File limit reached. Choose fewer or smaller files or reopen the window.";
const UNREADABLE: &str = "Could not read the selection. Choose local files you can open.";
const NO_SPACE: &str = "Could not copy the selection. Check available disk space.";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Default)]
pub(in crate::desktop) struct Budget {
    storage: Mutex<Usage>,
    readers: Mutex<usize>,
}

// A cancelled read from a mounted provider can still block in the kernel.
struct Reader {
    budget: Arc<Budget>,
    cancel: gio::Cancellable,
}

impl Reader {
    fn start(budget: &Arc<Budget>, cancel: &gio::Cancellable) -> Option<Arc<Self>> {
        let mut active = budget.readers.lock().unwrap();
        if *active >= 4 {
            return None;
        }
        *active += 1;
        Some(Arc::new(Self {
            budget: budget.clone(),
            cancel: cancel.clone(),
        }))
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        *self.budget.readers.lock().unwrap() -= 1;
    }
}

#[derive(Default, Clone, Copy)]
struct Usage {
    files: usize,
    bytes: usize,
}

struct Reservation {
    group: Arc<Budget>,
    window: Usage,
    used: Usage,
}

impl Reservation {
    fn charge(&mut self, files: usize, bytes: usize) -> Result<()> {
        if files > MAX_FILES - self.window.files - self.used.files
            || bytes > MAX_BYTES - self.window.bytes - self.used.bytes
        {
            return Err(FULL);
        }
        let mut total = self.group.storage.lock().unwrap();
        if files > 2 * MAX_FILES - total.files || bytes > 2 * MAX_BYTES - total.bytes {
            return Err("Close another window with attachments or choose smaller files.");
        }
        total.files += files;
        total.bytes += bytes;
        self.used.files += files;
        self.used.bytes += bytes;
        Ok(())
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        let mut total = self.group.storage.lock().unwrap();
        total.files -= self.used.files;
        total.bytes -= self.used.bytes;
    }
}

struct Copies {
    file: File,
    _reservation: Reservation,
}

#[derive(Clone)]
pub(in crate::desktop) struct Preview {
    copies: Arc<Copies>,
    offset: u64,
    size: usize,
}

impl Preview {
    pub(in crate::desktop) fn decode(self) -> Option<api::Raster> {
        if self.size > 8 * MIB {
            return None;
        }
        let mut bytes = vec![0; self.size];
        self.copies
            .file
            .read_exact_at(&mut bytes, self.offset)
            .ok()?;
        api::raster(&bytes).ok()
    }
}

struct Batch {
    entries: Vec<(String, Preview)>,
    wire: String,
    summary: String,
}

fn regular(path: &Path) -> Result<File> {
    use rustix::fs::{open, Mode, OFlags};
    // Inspect the pinned object before opening it for I/O. A FIFO must never
    // wait for a writer, and a renamed path must not switch the source.
    let flags = OFlags::PATH | OFlags::CLOEXEC | OFlags::NOFOLLOW;
    let pin = File::from(open(path, flags, Mode::empty()).map_err(|_| UNREADABLE)?);
    if !pin.metadata().is_ok_and(|m| m.is_file()) {
        return Err(UNREADABLE);
    }
    File::open(format!("/proc/self/fd/{}", pin.as_raw_fd())).map_err(|_| UNREADABLE)
}

fn copy(
    paths: Vec<PathBuf>,
    mut reservation: Reservation,
    cancel: &gio::Cancellable,
) -> Result<Batch> {
    if paths.is_empty() || paths.len() > MAX_BATCH {
        return Err("Choose between one and 64 files.");
    }
    reservation.charge(paths.len(), 0)?;
    let folder = glib::user_cache_dir();
    std::fs::create_dir_all(&folder).map_err(|_| NO_SPACE)?;
    let mut file = tempfile::tempfile_in(folder).map_err(|_| NO_SPACE)?;
    let key = glib::uuid_string_random();
    let mut records = Vec::new();
    let mut fields = Vec::new();
    let mut buf = vec![0; 64 * 1024];
    for (index, path) in paths.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(UNREADABLE);
        }
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(UNREADABLE)?;
        let mut source = regular(path)?;
        let offset = reservation.used.bytes;
        let mut mime = None;
        loop {
            if cancel.is_cancelled() {
                return Err(UNREADABLE);
            }
            let n = source.read(&mut buf).map_err(|_| UNREADABLE)?;
            reservation.charge(0, n)?;
            mime.get_or_insert_with(|| {
                let (kind, _) = gio::content_type_guess(Some(name), &buf[..n]);
                gio::content_type_get_mime_type(&kind)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| "application/octet-stream".into())
            });
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n]).map_err(|_| NO_SPACE)?;
        }
        let size = reservation.used.bytes - offset;
        let id = format!("app:/tmp/picked/{key}/{index}");
        fields.extend([id.clone(), name.to_owned(), mime.unwrap(), size.to_string()]);
        records.push((id, offset as u64, size));
    }
    let summary = if records.len() == 1 {
        fields[1].clone()
    } else {
        format!("{} files selected", records.len())
    };
    let copies = Arc::new(Copies {
        file,
        _reservation: reservation,
    });
    let entries = records
        .into_iter()
        .map(|(key, offset, size)| {
            (
                key,
                Preview {
                    copies: copies.clone(),
                    offset,
                    size,
                },
            )
        })
        .collect();
    Ok(Batch {
        entries,
        wire: fields.join("\0"),
        summary,
    })
}

enum Step {
    Read(Vec<PathBuf>),
    Done(Result<Batch>, Arc<Reader>),
}

pub(in crate::desktop) struct Request {
    pub target: Target,
    pub field: Arc<Picker>,
    cancel: gio::Cancellable,
    step: Step,
    reply: futures_channel::oneshot::Sender<Result<String>>,
}

#[derive(Default)]
pub(in crate::desktop) struct Store {
    pub previews: HashMap<String, Preview>,
    used: Usage,
    reading: std::sync::Weak<Reader>,
    private: Option<Arc<Budget>>,
}

impl Store {
    pub(in crate::desktop) fn revoke(&mut self) {
        // A blocked read or decode still owns its reservation across account changes.
        self.previews.clear();
        self.used = Usage::default();
        if let Some(reader) = self.reading.upgrade() {
            reader.cancel.cancel();
        }
    }

    pub(in crate::desktop) fn handle(
        &mut self,
        request: Request,
        tx: &Sender<Action>,
        port: Option<&windows::Port>,
        host: &mut impl backend::Backend,
    ) -> std::result::Result<bool, String> {
        let Request {
            target,
            field,
            cancel,
            step,
            reply,
        } = request;
        if cancel.is_cancelled() {
            return Ok(false);
        }
        match step {
            Step::Read(paths) => {
                if self.reading.upgrade().is_some() {
                    let _ = reply.send(Err("Wait for the previous import to finish."));
                    return Ok(false);
                }
                let group = match port {
                    Some(port) => port.files.clone(),
                    None => self.private.get_or_insert_default().clone(),
                };
                let Some(busy) = Reader::start(&group, &cancel) else {
                    let _ = reply.send(Err("Wait for an import to finish in another window."));
                    return Ok(false);
                };
                self.reading = Arc::downgrade(&busy);
                let reservation = Reservation {
                    group,
                    window: self.used,
                    used: Usage::default(),
                };
                let tx = tx.clone();
                let _ = thread::Builder::new().spawn(move || {
                    let result = copy(paths, reservation, &cancel);
                    let step = Step::Done(result, busy);
                    let _ = tx.send(Action::Files(Box::new(Request {
                        target,
                        field,
                        cancel,
                        step,
                        reply,
                    })));
                });
            }
            Step::Done(result, busy) => {
                if !self.reading.ptr_eq(&Arc::downgrade(&busy)) {
                    return Ok(false);
                }
                let batch = match result {
                    Ok(batch) => batch,
                    Err(error) => {
                        let _ = reply.send(Err(error));
                        return Ok(false);
                    }
                };
                if !host.pick_files(target, &batch.wire)? {
                    let _ = reply.send(Err("This control cannot receive the selection."));
                    return Ok(false);
                }
                self.used.files += batch.entries.len();
                for (id, preview) in batch.entries {
                    self.used.bytes += preview.size;
                    self.previews.insert(id, preview);
                }
                let _ = reply.send(Ok(batch.summary));
                return Ok(true);
            }
        }
        Ok(false)
    }
}

pub(super) struct Chooser {
    button: glib::WeakRef<Button>,
    name: RefCell<String>,
    selected: RefCell<String>,
    active: RefCell<Option<gio::Cancellable>>,
}

impl Chooser {
    pub(super) fn new(button: &Button) -> Self {
        Self {
            button: button.downgrade(),
            name: Default::default(),
            selected: Default::default(),
            active: Default::default(),
        }
    }

    pub(super) fn update(&self, name: &str) {
        self.name
            .replace(if name.is_empty() { "Choose file" } else { name }.to_owned());
        self.caption();
    }

    fn caption(&self) {
        let Some(button) = self.button.upgrade() else {
            return;
        };
        let name = self.name.borrow();
        let selected = self.selected.borrow();
        let busy = self.active.borrow().is_some();
        let caption = if busy {
            "Cancel selection"
        } else if selected.is_empty() {
            name.as_str()
        } else {
            selected.as_str()
        };
        if button.label().as_deref() != Some(caption) {
            button.set_label(caption);
            button.reset_relation(gtk4::AccessibleRelation::LabelledBy);
            if let Some(label) = button.child().and_downcast::<Label>() {
                label.set_ellipsize(pango::EllipsizeMode::Middle);
                label.set_single_line_mode(true);
            }
        }
        button.update_property(&[
            Property::Label(if busy { caption } else { &name }),
            Property::Description(&selected),
            Property::HasPopup(true),
        ]);
        button.update_state(&[gtk4::accessible::State::Busy(busy)]);
    }

    pub(super) fn cancel(&self) {
        let active = self.active.take();
        if let Some(cancel) = active {
            cancel.cancel();
            self.caption();
        }
    }

    fn finish(&self, cancel: &gio::Cancellable, result: Result<Option<String>>) {
        if self.active.borrow().as_ref() != Some(cancel) {
            return;
        }
        self.active.take();
        if let Ok(Some(name)) = result.as_ref() {
            self.selected.replace(name.clone());
        }
        self.caption();
        if let Err(message) = result {
            if let Some(window) = self
                .button
                .upgrade()
                .and_then(|b| b.root())
                .and_downcast::<Window>()
            {
                gtk4::AlertDialog::builder()
                    .message(message)
                    .build()
                    .show(Some(&window));
            }
        }
    }

    pub(super) fn open(
        self: &Rc<Self>,
        parent: &Window,
        field: Arc<Picker>,
        target: Target,
        tx: Sender<Action>,
    ) {
        if self.active.borrow().is_some() {
            self.cancel();
            return;
        }
        let Some(options) = field.file.as_ref() else {
            return;
        };
        let dialog = dialog(&options.accept, &self.name.borrow());
        let multiple = options.multiple;
        let cancel = gio::Cancellable::new();
        self.active.replace(Some(cancel.clone()));
        self.caption();
        let owner = self.clone();
        let token = cancel.clone();
        let selected = move |selection: std::result::Result<Result<Vec<PathBuf>>, glib::Error>| {
            if token.is_cancelled() {
                return;
            }
            let paths = match selection {
                Err(e)
                    if e.matches(gtk4::DialogError::Dismissed)
                        || e.matches(gtk4::DialogError::Cancelled) =>
                {
                    return owner.finish(&token, Ok(None))
                }
                Err(_) => return owner.finish(&token, Err(UNREADABLE)),
                Ok(Err(message)) => return owner.finish(&token, Err(message)),
                Ok(Ok(paths)) => paths,
            };
            let (reply, rx) = futures_channel::oneshot::channel();
            let job = Request {
                target,
                field,
                cancel: token.clone(),
                step: Step::Read(paths),
                reply,
            };
            let _ = tx.send(Action::Files(Box::new(job)));
            glib::spawn_future_local(async move {
                let result = rx
                    .await
                    .unwrap_or(Err("The selection is no longer available."));
                owner.finish(&token, result.map(Some));
            });
        };
        if multiple {
            dialog.open_multiple(Some(parent), Some(&cancel), move |answer| {
                selected(answer.map(|files| {
                    if files.n_items() as usize > MAX_BATCH {
                        return Err("Choose at most 64 files.");
                    }
                    (0..files.n_items())
                        .map(|i| {
                            files
                                .item(i)
                                .and_downcast::<gio::File>()
                                .and_then(|f| f.path())
                                .ok_or(UNREADABLE)
                        })
                        .collect()
                }));
            });
        } else {
            dialog.open(Some(parent), Some(&cancel), move |answer| {
                selected(answer.map(|f| f.path().map(|p| vec![p]).ok_or(UNREADABLE)));
            });
        }
    }
}

fn dialog(accept: &str, name: &str) -> gtk4::FileDialog {
    let dialog = gtk4::FileDialog::builder().modal(true).title(name).build();
    if !accept.is_empty() {
        let preferred = gtk4::FileFilter::new();
        preferred.set_name(Some(accept));
        for token in accept.split(',').map(str::trim) {
            if let Some(ext) = token.strip_prefix('.') {
                preferred.add_suffix(ext);
            } else if token == "*/*" {
                preferred.add_pattern("*");
            } else if token.contains('/') {
                preferred.add_mime_type(token);
            }
        }
        let any = gtk4::FileFilter::new();
        any.set_name(Some("All files"));
        any.add_pattern("*");
        let filters = gio::ListStore::new::<gtk4::FileFilter>();
        filters.append(&preferred);
        filters.append(&any);
        dialog.set_filters(Some(&filters));
        dialog.set_default_filter(Some(&preferred));
    }
    dialog
}
