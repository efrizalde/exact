use super::*;
use core_foundation_sys::string::CFStringRef;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

unsafe extern "C" {
    fn exact_mac_probe_failure(reason: CFStringRef);
}

const FLAG: &str = "--exact-settings-dir";

fn refuse(reason: &str) {
    let message = CFString::new(reason);
    // SAFETY: Links.swift records the failure synchronously while the string is live.
    unsafe { exact_mac_probe_failure(message.as_concrete_TypeRef()) }
}

pub(super) fn directory() -> Option<PathBuf> {
    argument(FLAG)
}

fn argument(flag: &str) -> Option<PathBuf> {
    let mut args = std::env::args_os().skip_while(|arg| arg != flag).skip(1);
    let path = args.next()?;
    (!path.is_empty()
        && !path.as_encoded_bytes().starts_with(b"--")
        && !args.any(|arg| arg == flag))
    .then(|| path.into())
}

// AppKit checks the launch arguments before the first window creates its session.
#[no_mangle]
pub extern "C" fn exact_mac_prepare_probe_settings() {
    let (Some(_), Some(directory)) = (argument("--exact-probe"), directory()) else {
        return refuse(&format!(
            "provide --exact-probe <report.json> and {FLAG} <dir>"
        ));
    };
    if let Err(error) = fs::create_dir_all(directory) {
        refuse(&format!("choose a directory for {FLAG} ({error})"));
    }
}

pub(super) struct Probe(pub(super) Preferences, pub(super) PathBuf);

impl Probe {
    fn path(&self, plan: &Plan, id: SlotsId) -> Option<PathBuf> {
        let key = self.0.key(plan, id)?;
        // Keep bundle and slot names distinct on case-insensitive volumes.
        let name = format!("{}\0{key}", self.0.bundle);
        let digest = exact_core::sha256(name.as_bytes());
        let file: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
        Some(self.1.join(file))
    }
}

impl RootSettings for Probe {
    fn load(&self, plan: &Plan, id: SlotsId) -> Option<Value> {
        let path = self.path(plan, id)?;
        let mut options = OpenOptions::new();
        options
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let mut bytes = Vec::new();
        let read = options.open(path).and_then(|file| {
            if !file.metadata()?.is_file() {
                return Err(io::Error::other("expected a regular file"));
            }
            file.take(PERSIST_LIMIT as u64 + 1).read_to_end(&mut bytes)
        });
        match read {
            Ok(n) if n <= PERSIST_LIMIT => decode(plan, plan.slot(id).ty, &bytes),
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                refuse(&format!(
                    "could not read {FLAG}, check the settings files ({e})"
                ));
                None
            }
            _ => None,
        }
    }

    fn save(&self, plan: &Plan, id: SlotsId, value: &Value) {
        let Some(path) = self.path(plan, id) else {
            return;
        };
        let mut text = String::new();
        encode(value, &mut text);
        if text.len() > PERSIST_LIMIT {
            refuse(&format!(
                "could not save {FLAG}, keep the value within {PERSIST_LIMIT} bytes"
            ));
        } else if let Err(e) = replace(&path, text.as_bytes()) {
            refuse(&format!(
                "could not save {FLAG}, choose a writable directory ({e})"
            ));
        }
    }
}

fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    // SAFETY: arc4random has no preconditions. create_new refuses any collision.
    let tmp = path.with_extension(unsafe { libc::arc4random() }.to_string());
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let result = file.write_all(bytes).and_then(|_| fs::rename(&tmp, path));
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
