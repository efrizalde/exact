use crate::{build::Product, root, run, sdk_tool, strings, tool_command, Failure, Result, SUITE};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    io::{BufRead, BufReader, Read, Seek},
    path::PathBuf,
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::{
        mpsc::{self, Receiver},
        Mutex,
    },
    time::{Duration, Instant},
};

/// The app's entry events, its refusal line, and the system's request to confirm an open.
const EVENTS: &str = "(subsystem == \"org.exact.skeleton\" OR subsystem == \"org.exact.launch\") OR eventMessage BEGINSWITH \"Exact refused\" OR (process == \"SpringBoard\" AND eventMessage CONTAINS \"Received request to activate alertItem\")";

/// One event observed while a URL was opened.
#[derive(Debug)]
pub enum Seen {
    /// The app logged this JSON event, from this PID.
    App(Value, i32),
    /// The app logged a refusal line.
    Refusal(String),
    /// SpringBoard presented this alert before the app was called.
    SystemAlert(String),
}

/// A log stream on the simulator, started before the action it observes.
pub struct Events {
    child: Child,
    lines: Receiver<String>,
}

impl Events {
    /// Waits for the next event, bounded by a timeout that names what it waited for.
    pub fn next(&self, until: Instant, waiting_for: &str) -> Result<Seen> {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let line = self
                .lines
                .recv_timeout(left)
                .map_err(|_| format!("no {waiting_for} was logged before the timeout"))?;
            let Ok(event) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let message = event["eventMessage"].as_str().unwrap_or_default();
            if matches!(
                event["subsystem"].as_str(),
                Some("org.exact.skeleton" | "org.exact.launch")
            ) {
                let pid = event["processID"].as_i64().unwrap_or(0) as i32;
                let value = serde_json::from_str(message)
                    .map_err(|e| format!("app event is not JSON ({e}): {message}"))?;
                return Ok(Seen::App(value, pid));
            }
            if message.starts_with("Exact refused") {
                return Ok(Seen::Refusal(message.into()));
            }
            if message.contains("alertItem") {
                return Ok(Seen::SystemAlert(message.into()));
            }
        }
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The simulator commands used by a lease must end even when CoreSimulator stalls.
pub fn simctl(args: &[&str]) -> Result<String> {
    let booting = args.starts_with(&["bootstatus"]);
    let seconds = if booting { 90 } else { 30 };
    simctl_with_limit(args, Duration::from_secs(seconds))
}

fn simctl_with_limit(args: &[&str], limit: Duration) -> Result<String> {
    let mut command = tool_command("xcrun");
    command.arg("simctl").args(args).current_dir(root());
    let stage = args.join(" ");
    let out = simctl_until(command, &stage, limit)?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(Failure::Internal(format!(
            "simctl {stage} refused ({}):\n{stdout}\n{stderr}",
            out.status
        )));
    }
    Ok(stdout.trim().into())
}

fn simctl_until(mut command: Command, stage: &str, limit: Duration) -> Result<Output> {
    let capture = || tempfile::tempfile().map_err(|e| format!("capture simctl {stage}: {e}"));
    let mut stdout = capture()?;
    let mut stderr = capture()?;
    let mut child = command
        .stdout(stdout.try_clone().map_err(|e| e.to_string())?)
        .stderr(stderr.try_clone().map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| {
            Failure::environment(format!("cannot start simctl {stage}: {e}; check Xcode"))
        })?;
    let status = wait_for_simctl(&mut child, stage, limit)?;
    let read = |file: &mut fs::File| {
        let mut bytes = Vec::new();
        file.rewind()
            .and_then(|_| file.read_to_end(&mut bytes))
            .map_err(|e| format!("read simctl {stage}: {e}"))?;
        Ok::<_, String>(bytes)
    };
    Ok(Output {
        status,
        stdout: read(&mut stdout)?,
        stderr: read(&mut stderr)?,
    })
}

fn wait_for_simctl(child: &mut Child, stage: &str, limit: Duration) -> Result<ExitStatus> {
    let until = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < until => std::thread::sleep(Duration::from_millis(20)),
            result => {
                let killed = child.kill();
                child
                    .wait()
                    .map_err(|e| format!("reap simctl {stage}: {e}"))?;
                if let Err(error) = result {
                    return Err(format!("inspect simctl {stage}: {error}").into());
                }
                if let Err(error) = killed {
                    if error.kind() != std::io::ErrorKind::InvalidInput {
                        return Err(format!("stop stalled simctl {stage}: {error}").into());
                    }
                }
                return Err(Failure::environment(format!(
                    "simctl {stage} exceeded its {limit:?} deadline; inspect CoreSimulator"
                )));
            }
        }
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
pub struct SimulatorPin<'a> {
    pub runtime: &'a str,
    pub device_type: &'a str,
}

/// The common simulator selection used by the tool and session pool.
pub const INVENTORY_ARGS: &[&str] = &["list", "devicetypes", "runtimes", "-j"];

pub fn pin() -> SimulatorPin<'static> {
    serde_json::from_str(include_str!("../simulator-pin.json")).expect("valid simulator pin")
}

// A repeated key can turn a malformed inventory into a missing runtime or hide
// an availability error. Check keys as serde decodes them, before building each map.
struct InventoryValue(Value);

impl<'de> serde::Deserialize<'de> for InventoryValue {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> std::result::Result<Self, D::Error> {
        use serde::de::{Error, MapAccess, SeqAccess, Visitor};
        use std::result::Result;

        struct Inventory;
        impl<'de> Visitor<'de> for Inventory {
            type Value = Value;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("simctl inventory with unique keys")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut entries: M) -> Result<Value, M::Error> {
                let mut map = serde_json::Map::new();
                while let Some(key) = entries.next_key::<String>()? {
                    if map.contains_key(&key) {
                        return Err(M::Error::custom(format!(
                            "duplicate JSON object key {key:?}"
                        )));
                    }
                    map.insert(key, entries.next_value::<InventoryValue>()?.0);
                }
                Ok(Value::Object(map))
            }

            fn visit_seq<S: SeqAccess<'de>>(self, mut items: S) -> Result<Value, S::Error> {
                let mut rows = Vec::new();
                while let Some(InventoryValue(row)) = items.next_element()? {
                    rows.push(row);
                }
                Ok(Value::Array(rows))
            }

            fn visit_str<E>(self, s: &str) -> Result<Value, E> {
                Ok(s.into())
            }
            fn visit_bool<E>(self, b: bool) -> Result<Value, E> {
                Ok(b.into())
            }
            fn visit_unit<E>(self) -> Result<Value, E> {
                Ok(Value::Null)
            }
            fn visit_u64<E>(self, n: u64) -> Result<Value, E> {
                Ok(n.into())
            }
            fn visit_i64<E>(self, n: i64) -> Result<Value, E> {
                Ok(n.into())
            }
            fn visit_f64<E>(self, n: f64) -> Result<Value, E> {
                Ok(n.into())
            }
        }
        de.deserialize_any(Inventory).map(InventoryValue)
    }
}

fn field<'a>(row: &'a Value, key: &str) -> Result<&'a str> {
    row[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| format!("simctl inventory requires a nonempty string for {key}").into())
}

impl SimulatorPin<'_> {
    pub fn validate(self, inventory: &str) -> Result<String> {
        let InventoryValue(list) = serde_json::from_str(inventory)
            .map_err(|e| format!("invalid simctl inventory: {e}"))?;
        let includes_device = |row: &Value, key: &str| -> Result<bool> {
            let rows = row[key]
                .as_array()
                .ok_or_else(|| format!("simctl inventory requires a {key} array"))?;
            let mut found = false;
            for device in rows {
                found |= field(device, "identifier")? == self.device_type;
            }
            Ok(found)
        };
        let installed = includes_device(&list, "devicetypes")?;
        let mut builds = BTreeSet::new();
        let mut selection = None;
        let mut unavailable = None;
        for row in list["runtimes"]
            .as_array()
            .ok_or("simctl inventory has no runtime list")?
        {
            let id = field(row, "identifier")?;
            let available = row["isAvailable"]
                .as_bool()
                .ok_or_else(|| format!("simctl runtime {id} requires boolean isAvailable"))?;
            let detail = match &row["availabilityError"] {
                Value::Null => None,
                Value::String(s) => Some(s.trim()).filter(|s| !s.is_empty()),
                _ => {
                    return Err(
                        format!("simctl runtime {id} has non-string availabilityError").into(),
                    )
                }
            };
            if id != self.runtime {
                continue;
            }
            if !available {
                unavailable = unavailable.or(detail);
                continue;
            }
            // The pin names a runtime, so simctl can choose any installed build.
            let version = field(row, "version")?;
            let supported = includes_device(row, "supportedDeviceTypes")?;
            let info = (version, supported);
            if !builds.insert(field(row, "buildversion")?)
                || selection
                    .replace(info)
                    .is_some_and(|previous| previous != info)
            {
                return Err(format!("duplicate or conflicting builds for {id}").into());
            }
        }
        let Some((version, supported)) = selection else {
            if let Some(detail) = unavailable {
                return Err(format!(
                    "simulator runtime {} is unavailable: {detail}",
                    self.runtime
                )
                .into());
            }
            return Err(Failure::environment(format!(
                "simulator requires {}; install it in Xcode Settings > Components",
                self.runtime,
            )));
        };
        if !installed || !supported {
            return Err(Failure::environment(format!(
                "simulator requires {} on {}; install Xcode and the simulator components that support it",
                self.device_type, self.runtime,
            )));
        }
        Ok(format!(
            "Simulator iOS {version} ({}) on {}",
            builds.into_iter().collect::<Vec<_>>().join(", "),
            self.device_type,
        ))
    }

    fn validate_booted(self, inventory: &Value, id: &str) -> Result<()> {
        let booted = inventory["devices"][self.runtime]
            .as_array()
            .is_some_and(|rows| {
                rows.iter().any(|row| {
                    row["udid"] == id
                        && row["state"] == "Booted"
                        && row["deviceTypeIdentifier"] == self.device_type
                })
            });
        if !booted {
            return Err(Failure::environment(format!(
                "test simulator {id} must be a booted {} on {}; point EXACT_TEST_BOOTED_SIMULATOR at that device",
                self.device_type, self.runtime
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod pin_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_failed_probe_keeps_its_status_and_separate_streams() {
        let mut probe = Command::new("/bin/sh");
        probe.args(["-c", "printf ready; printf refused >&2; exit 7"]);
        let output = simctl_until(probe, "spawn probe", Duration::from_secs(5)).unwrap();
        assert_eq!(output.status.code(), Some(7));
        assert_eq!(output.stdout, b"ready");
        assert_eq!(output.stderr, b"refused");
    }

    #[test]
    fn a_stopped_simctl_wait_is_killed_and_reaped_at_the_deadline() {
        let mut child = Command::new("/bin/sh")
            .args([
                "-c",
                "kill -STOP $$; exec /usr/bin/xcrun simctl list devices -j",
            ])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let limit = Duration::from_millis(100);
        let before = Instant::now();
        let error = wait_for_simctl(&mut child, "bootstatus seeded-device -b", limit).unwrap_err();
        assert!(before.elapsed() < Duration::from_secs(5));
        assert!(
            error
                .to_string()
                .contains("bootstatus seeded-device -b exceeded its 100ms deadline"),
            "{error}"
        );
        assert!(child.try_wait().unwrap().is_some());
        assert!(exact_session_host::lease::process_identity(pid)
            .unwrap()
            .is_none());
    }
}

/// Delete a device this caller owns, including one whose boot failed.
pub fn dispose(id: &str) -> Result<()> {
    let shutdown = simctl(&["shutdown", id]);
    simctl(&["delete", id])
        .map(drop)
        .map_err(|delete| match shutdown {
            Ok(_) => delete,
            Err(shutdown) => format!("{shutdown}; {delete}").into(),
        })
}

/// Owns only the simulator it creates and the PIDs it launches on that device.
pub struct Simulator {
    pub id: String,
    owns_device: bool,
    pids: Vec<i32>,
    bundles: Mutex<Vec<PathBuf>>,
    name: String,
    pin: SimulatorPin<'static>,
}

impl Simulator {
    pub fn create() -> Result<Self> {
        Self::named(&format!("applier-{}", std::process::id()))
    }
    pub fn named(session: &str) -> Result<Self> {
        let mut simulator = Self::unbooted(session, true)?;
        if simulator.id.is_empty() {
            simulator.fresh_boot(2)?;
        }
        Ok(simulator)
    }

    /// Own one newly created device, with no borrowed-device or boot-retry path.
    pub fn fresh_named(session: &str) -> Result<Self> {
        let mut simulator = Self::unbooted(session, false)?;
        simulator.create_device()?;
        eprintln!("created {} ({})", simulator.name, simulator.id);
        simulator.boot()?;
        Ok(simulator)
    }

    /// UI tests can start once SpringBoard runs, while a cold device finishes migration.
    pub fn named_for_automation(session: &str) -> Result<Self> {
        let mut simulator = Self::unbooted(session, true)?;
        if !simulator.id.is_empty() {
            return Ok(simulator);
        }
        simulator.create_device()?;
        simctl(&["boot", &simulator.id])?;
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            let state = simctl(&[
                "spawn",
                &simulator.id,
                "launchctl",
                "print",
                "system/com.apple.SpringBoard",
            ]);
            if state
                .as_ref()
                .is_ok_and(|output| output.lines().any(|line| line.trim() == "state = running"))
            {
                return Ok(simulator);
            }
            if Instant::now() >= deadline {
                return Err(Failure::environment(format!(
                    "SpringBoard did not start on {}; inspect CoreSimulator: {:?}",
                    simulator.id,
                    state.err()
                )));
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    }

    fn unbooted(session: &str, allow_borrowed: bool) -> Result<Self> {
        let pin = pin();
        let selection = pin.validate(&simctl(INVENTORY_ARGS)?)?;
        eprintln!("{selection}");
        let id = match allow_borrowed.then(|| std::env::var("EXACT_TEST_BOOTED_SIMULATOR")) {
            Some(Ok(id)) => {
                let raw = simctl(&["list", "devices", "-j"])?;
                let inventory: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                pin.validate_booted(&inventory, &id)?;
                id
            }
            None | Some(Err(std::env::VarError::NotPresent)) => String::new(),
            Some(Err(error)) => {
                return Err(format!("EXACT_TEST_BOOTED_SIMULATOR: {error}").into());
            }
        };
        Ok(Self {
            id,
            owns_device: false,
            pids: Vec::new(),
            bundles: Mutex::new(Vec::new()),
            name: format!("exact3-{session}"),
            pin,
        })
    }

    fn create_device(&mut self) -> Result<()> {
        self.id = simctl(&["create", &self.name, self.pin.device_type, self.pin.runtime])?;
        self.owns_device = true;
        Ok(())
    }

    fn boot(&self) -> Result<()> {
        simctl(&["boot", &self.id])?;
        // The first boot of an owned device also migrates the fresh disk image.
        simctl_with_limit(&["bootstatus", &self.id, "-b"], Duration::from_secs(240))?;
        Ok(())
    }

    fn fresh_boot(&mut self, attempts: usize) -> Result<()> {
        for attempt in 1..=attempts {
            self.create_device()?;
            let Err(error) = self.boot() else {
                return Ok(());
            };
            self.discard()
                .map_err(|cleanup| format!("{error}; cleanup failed: {cleanup}"))?;
            if attempt == attempts {
                return Err(error);
            }
        }
        unreachable!("the second attempt returns")
    }

    fn discard(&mut self) -> Result<()> {
        if self.owns_device && !self.id.is_empty() {
            dispose(&self.id)?;
            eprintln!("deleted {} ({})", self.name, self.id);
            self.id.clear();
        }
        Ok(())
    }

    fn stop_all(&mut self) {
        for pid in std::mem::take(&mut self.pids) {
            let _ = crate::terminate(pid);
        }
    }
    pub fn delete(&mut self) -> Result<()> {
        self.stop_all();
        self.discard()
    }

    /// A probe can fail by design. Keep its exit status and both streams.
    pub fn run_probe(&self, binary: &std::path::Path) -> Result<Output> {
        let mut command = tool_command("xcrun");
        command.args(["simctl", "spawn", &self.id]).arg(binary);
        let stage = format!("spawn {} {}", self.id, binary.display());
        simctl_until(command, &stage, Duration::from_secs(30))
    }

    pub fn install(&self, product: &Product) -> Result<()> {
        self.install_bundle(&product.bundle)?;
        let mut bundles = self
            .bundles
            .lock()
            .map_err(|_| "simulator bundle list was interrupted")?;
        if !bundles.contains(&product.bundle) {
            bundles.push(product.bundle.clone());
        }
        Ok(())
    }

    fn install_bundle(&self, bundle: &std::path::Path) -> Result<()> {
        sdk_tool(
            "xcrun",
            &strings(&[
                "simctl",
                "install",
                &self.id,
                bundle.to_str().ok_or("bundle path is not UTF-8")?,
            ]),
        )?;
        Ok(())
    }

    /// Launches with these arguments and records the PID; it does not wait for the app.
    pub fn start(&mut self, product: &Product, arguments: &[&str]) -> Result<i32> {
        let mut args = strings(&["simctl", "launch", &self.id, &product.identifier]);
        args.extend(arguments.iter().map(|s| s.to_string()));
        let answer = run("xcrun", &args)?;
        let pid: i32 = answer
            .rsplit(':')
            .next()
            .ok_or("launch returned no PID")?
            .trim()
            .parse()
            .map_err(|_| "launch returned an invalid PID")?;
        self.pids.push(pid);
        Ok(pid)
    }

    /// The app's Documents directory, where it writes its tree documents.
    pub fn documents(&self, product: &Product) -> Result<PathBuf> {
        let directory = sdk_tool(
            "xcrun",
            &strings(&[
                "simctl",
                "get_app_container",
                &self.id,
                &product.identifier,
                "data",
            ]),
        )?;
        Ok(PathBuf::from(directory).join("Documents"))
    }

    /// Launches with a tree request and waits for the tree the app writes.
    pub fn launch(
        &mut self,
        product: &Product,
        name: &str,
        arguments: &[&str],
    ) -> Result<(Value, i32)> {
        let documents = self.documents(product)?;
        for stale in [
            name.to_string(),
            format!("after-{name}"),
            format!("{name}.free"),
        ] {
            if documents.join(&stale).exists() {
                fs::remove_file(documents.join(&stale)).map_err(|e| e.to_string())?;
            }
        }
        let pid = self.start(product, &[&["--tree", name], arguments].concat())?;
        Ok((self.tree(product, name, pid)?, pid))
    }

    /// Waits for the tree document `name` from this PID and keeps a copy as evidence.
    pub fn tree(&self, product: &Product, name: &str, pid: i32) -> Result<Value> {
        self.tree_in(&self.documents(product)?, name, pid)
    }

    /// Reads a checkpoint in a container already resolved for this launch.
    pub fn tree_in(&self, documents: &std::path::Path, name: &str, pid: i32) -> Result<Value> {
        let path = documents.join(name);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            if let Ok(bytes) = fs::read(&path) {
                let value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
                let out = root().join("target/skelios/evidence");
                fs::create_dir_all(&out).map_err(|e| e.to_string())?;
                fs::write(out.join(name), bytes).map_err(|e| e.to_string())?;
                return Ok(value);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(Failure::finding(
            format!("PID {pid} wrote no {name} within 30 s; inspect its simulator log"),
            SUITE,
        ))
    }

    /// Lets an app holding two sessions for `name` free the first.
    pub fn free_first(&self, product: &Product, name: &str) -> Result<()> {
        let path = self.documents(product)?.join(format!("{name}.free"));
        fs::write(&path, b"").map_err(|e| format!("write {}: {e}", path.display()).into())
    }

    /// Sets the preferred content size category, which a running app receives as a trait change.
    pub fn content_size(&self, category: &str) -> Result<()> {
        sdk_tool(
            "xcrun",
            &strings(&["simctl", "ui", &self.id, "content_size", category]),
        )
        .map(|_| ())
    }

    /// Streams the app's and the system's events; returns once the stream is filtering.
    pub fn events(&self) -> Result<Events> {
        let mut child = tool_command("xcrun")
            .args([
                "simctl", "spawn", &self.id, "log", "stream", "--style", "ndjson",
            ])
            .args(["--level", "default", "--predicate", EVENTS])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Failure::environment(format!("cannot stream the simulator log: {e}")))?;
        let stdout = child.stdout.take().ok_or("log stream has no output")?;
        let (send, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(|l| l.ok()) {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        let events = Events { child, lines };
        let until = Instant::now() + Duration::from_secs(15);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            match events.lines.recv_timeout(left) {
                Ok(line) if line.starts_with("Filtering the log data") => return Ok(events),
                Ok(_) => {}
                Err(_) => {
                    return Err(Failure::environment(
                        "the simulator's log stream did not start filtering within 15 s",
                    ))
                }
            }
        }
    }

    pub fn open_url(&self, url: &str) -> Result<()> {
        run("xcrun", &strings(&["simctl", "openurl", &self.id, url]))?;
        Ok(())
    }

    /// Records a PID that a URL launch started on this simulator, so that it can be stopped.
    pub fn adopt(&mut self, pid: i32) {
        if pid > 0 && !self.pids.contains(&pid) {
            self.pids.push(pid);
        }
    }

    /// Stops recorded PIDs and reboots this simulator, dismissing any system alert.
    pub fn restart(&mut self) -> Result<()> {
        if !self.owns_device {
            return Err("restart needs a simulator this check created".into());
        }
        self.stop_all();
        simctl(&["shutdown", &self.id])?;
        let Err(error) = self.boot() else {
            return Ok(());
        };
        self.discard()
            .map_err(|cleanup| format!("{error}; cleanup failed: {cleanup}"))?;
        self.fresh_boot(1)?;
        let bundles = self
            .bundles
            .get_mut()
            .map_err(|_| "simulator bundle list was interrupted")?
            .clone();
        for bundle in bundles {
            self.install_bundle(&bundle)?;
        }
        Ok(())
    }

    pub fn stop(&mut self, pid: i32) -> Result<()> {
        let index = self
            .pids
            .iter()
            .position(|p| *p == pid)
            .ok_or("refusing to stop a PID this operation did not launch")?;
        crate::terminate(pid)?;
        self.pids.remove(index);
        Ok(())
    }

    pub fn screenshot(&self, name: &str) -> Result<PathBuf> {
        let path = root().join("target/skelios/evidence").join(name);
        sdk_tool(
            "xcrun",
            &strings(&[
                "simctl",
                "io",
                &self.id,
                "screenshot",
                &path.display().to_string(),
            ]),
        )?;
        Ok(path)
    }
}

impl Drop for Simulator {
    fn drop(&mut self) {
        self.stop_all();
        let _ = self.discard();
    }
}

/// Read leases without touching the devices they name.
pub fn leases(root: &std::path::Path) -> std::result::Result<Vec<Value>, String> {
    let mut leases = vec![];
    for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path().join("lease.json");
        if path.is_file() {
            leases.push(
                serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?,
            )
        }
    }
    Ok(leases)
}

pub fn leases_command() {
    let mut args = std::env::args().skip(1);
    let result = match (args.next().as_deref(), args.next(), args.next()) {
        (Some("leases"), Some(root), None) => leases(std::path::Path::new(&root)),
        _ => Err("use exact-session-ios leases <output-root>".into()),
    };
    match result {
        Ok(leases) => println!("{}", serde_json::to_string(&leases).unwrap()),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}

pub fn record_lease(
    path: &std::path::Path,
    holder: &str,
    device: Option<&str>,
) -> std::result::Result<(), String> {
    let expires = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs()
        + 3600;
    fs::write(path,serde_json::json!({"holder":holder,"pid":std::process::id(),"expires":expires,"device":device}).to_string()).map_err(|e|e.to_string())
}

pub fn claim_lease(path: &std::path::Path, holder: &str) -> std::result::Result<fs::File, String> {
    let file=fs::OpenOptions::new().write(true).create_new(true).open(path).map_err(|e|{
        let held=fs::read_to_string(path).unwrap_or_else(|_|"unreadable lease".into());
        format!("lease {}: {e}; holder and expiry: {held}; wait for its expiry or ask its holder to close",path.display())
    })?;
    if let Err(error) = record_lease(path, holder, None) {
        let _ = fs::remove_file(path);
        return Err(error);
    }
    Ok(file)
}
