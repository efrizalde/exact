//! Launch of the core product beside its seed (LLP 1190 C8): one round and one set of
//! statistics for a simulator and for a phone, and the phone's two commands. The tool
//! stages two unsigned bundles and launches two installed products; it signs and installs
//! nothing.
use crate::{build, failure, tool_command, Failure, Result};
use exact_diag::ids;
use exact_op::Outcome;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::mpsc,
    time::{Duration, Instant},
};

/// The pairs a reading retains. One pair before them is discarded: an installed product's
/// first launch also pays for its installation.
pub const ROUNDS: usize = 10;

/// What the host's mark bounds, in the words of every reading.
pub const BOUNDARY: &str = "process start to the targetTimestamp of the first display-link callback after the first content commit; an in-process proxy, not the presented frame";

/// The environment variable that names the phone, by identifier.
pub const PHONE: &str = "EXACT_PHONE";

/// The one refusal of a launch that reported no mark, whatever refused it.
pub const REFUSED: &str =
    "the phone refused the launch, or the app ended before its mark; unlock the phone, check the cable and that both products are installed";

/// The refusal of a launch that reported its mark and did not end well.
const FAILED: &str =
    "a launch ended with an error after its mark, so its round is refused; run the reading again";
const UNENDED: &str =
    "a launched app did not end itself after its mark, so its round is refused; end it on the phone and run the reading again";

/// The refusal of a console that does not carry exactly one whole mark.
const CUT: &str = "the console cut a launch mark; run the reading again";
const SECOND: &str = "the console carried more than one launch mark; run the reading again";

/// What precedes a mark on the console (`apple/swift/Observation.swift`).
const MARK: &str = "exact-launch-mark ";

/// The two products of a pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arm {
    Core,
    Current,
}

impl Arm {
    pub fn name(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Current => "current",
        }
    }

    /// What the product's own property list says it is.
    pub fn product(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Current => "core-seed",
        }
    }
}

/// One process's report of its first content: every field is its own device's clock.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub product: String,
    /// The launch the process says it is.
    pub launch: String,
    pub process_start: f64,
    pub present_target: f64,
    pub ms: f64,
}

/// One launch of a reading, in the order it was made. Round 0 is discarded.
#[derive(Clone, Debug)]
pub struct Launch {
    pub round: usize,
    pub arm: Arm,
    /// The name the launch was asked for under.
    pub asked: String,
    pub mark: Mark,
}

impl Mark {
    /// The mark `product` reports of `launch`, refused where it disagrees with itself.
    pub fn read(value: &Value, product: &str, launch: &str) -> Result<Mark> {
        let number = |field: &str| {
            value[field]
                .as_f64()
                .filter(|n| n.is_finite() && *n > 0.)
                .ok_or_else(|| Failure::from(format!("the launch mark has no {field}")))
        };
        let mark = Mark {
            product: product.into(),
            launch: launch.into(),
            process_start: number("processStartUnix")?,
            present_target: number("presentTargetUnix")?,
            ms: number("launchProxyMs")?,
        };
        if ((mark.present_target - mark.process_start) * 1000. - mark.ms).abs() > 0.01 {
            return Err("the launch mark's difference is not its two times'".into());
        }
        Ok(mark)
    }
}

/// The order of a reading's launches. Within a pair it alternates, so that neither product
/// always follows the other's exit.
pub fn schedule() -> Vec<(usize, Arm)> {
    (0..=ROUNDS)
        .flat_map(|round| {
            let order = match round % 2 {
                1 => [Arm::Core, Arm::Current],
                _ => [Arm::Current, Arm::Core],
            };
            order.map(|arm| (round, arm))
        })
        .collect()
}

/// The launches so far follow the schedule, and each is of its own product and
/// process-cold: its process began after the mark of the launch before it. Both times are
/// the launched device's, so no clock is compared with another.
fn admit(launches: &[Launch]) -> Result<()> {
    let schedule = schedule();
    let mut before = f64::NEG_INFINITY;
    for (n, launch) in launches.iter().enumerate() {
        let name = format!("{} of round {}", launch.arm.name(), launch.round);
        if schedule.get(n) != Some(&(launch.round, launch.arm)) {
            return Err(format!("{name} is launch {n}, out of the reading's order").into());
        }
        if launch.mark.launch != launch.asked {
            return Err(Failure::environment(format!(
                "{name} answered with the mark of another launch; run the reading again"
            )));
        }
        if launch.mark.product != launch.arm.product() {
            return Err(Failure::environment(format!(
                "{name} reported a product that is not its own; the two identifiers are in the other order, or one is not a product of the pair"
            )));
        }
        if launch.mark.process_start <= before {
            return Err(Failure::environment(format!(
                "{name} is not process-cold: its process began before the last launch's mark; run the reading again"
            )));
        }
        before = launch.mark.present_target;
    }
    Ok(())
}

/// A name no other reading has, so that a mark answers the reading that asked for it.
fn nonce() -> Result<String> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|e| format!("read a nonce: {e}"))?;
    Ok(format!("{:016x}", u64::from_ne_bytes(bytes)))
}

/// One reading: the discarded pair and ten process-cold ones, each launch made by `launch`
/// under its own name, which the mark it returns must carry.
pub fn read(mut launch: impl FnMut(Arm, &str) -> Result<Mark>) -> Result<Value> {
    let mut launches = Vec::new();
    let nonce = nonce()?;
    for (round, arm) in schedule() {
        let asked = format!("{}-cold-{round}-{nonce}", arm.name());
        let mark = launch(arm, &asked)?;
        launches.push(Launch {
            round,
            arm,
            asked,
            mark,
        });
        admit(&launches)?;
    }
    statistics(&launches)
}

/// The paired statistics of a whole reading.
pub fn statistics(launches: &[Launch]) -> Result<Value> {
    admit(launches)?;
    if launches.len() != schedule().len() {
        let held = launches.len();
        return Err(format!(
            "a reading is {} launches, not {held} launches",
            schedule().len()
        )
        .into());
    }
    let (mut core, mut current) = ([0.; ROUNDS], [0.; ROUNDS]);
    for launch in launches.iter().filter(|launch| launch.round > 0) {
        let times = match launch.arm {
            Arm::Core => &mut core,
            Arm::Current => &mut current,
        };
        times[launch.round - 1] = launch.mark.ms;
    }
    let difference = std::array::from_fn(|n| core[n] - current[n]);
    Ok(
        json!({"core": distribution(&core), "current": distribution(&current),
        "difference": distribution(&difference),
        "boundary": BOUNDARY,
        "pairing": "one discarded pair, then ten process-cold pairs in alternating order; difference is core minus current; spread is max minus min"}),
    )
}

/// The samples in the order they were read, their median and their spread.
pub fn distribution(values: &[f64; ROUNDS]) -> Value {
    let mut sorted = *values;
    sorted.sort_by(f64::total_cmp);
    json!({"samplesMs": values, "medianMs": (sorted[4] + sorted[5]) / 2.,
        "spreadMs": sorted[ROUNDS - 1] - sorted[0]})
}

/// The median of the paired differences is within the pairs' own spread. The proxy is wall
/// time and scatters, in a simulator by tens of milliseconds, so this refuses only a core
/// that launches later by more than the pairs scatter; the counted reading of launch work
/// is the product test's (`engine/core-cost/tests/product.rs`).
pub fn not_slower(reading: &Value) -> std::result::Result<(), String> {
    let median = reading["difference"]["medianMs"].as_f64().unwrap();
    let spread = reading["difference"]["spreadMs"].as_f64().unwrap();
    if median <= spread {
        return Ok(());
    }
    Err(format!(
        "the core launches {median} ms later at the median of pairs spread {spread} ms"
    ))
}

/// The mark on one console line, if the line is one, for the launch that asked for it. A
/// mark ends with its newline, so `line` keeps it.
fn mark_in(line: &str, launch: &str) -> Option<Result<Mark>> {
    let text = &line[line.find(MARK)? + MARK.len()..];
    let value = serde_json::from_str::<Value>(text.trim());
    Some(match value {
        _ if !line.ends_with('\n') => Err(Failure::environment(CUT)),
        Err(_) => Err(Failure::environment(CUT)),
        Ok(value) if value["launch"] != launch => Err(Failure::environment(
            "the console carried the mark of another launch; run the reading again",
        )),
        Ok(value) => {
            let product = value["product"].as_str().unwrap_or_default();
            Mark::read(&value, product, launch)
        }
    })
}

struct Phone {
    device: String,
    wait: Duration,
}

impl Phone {
    /// Launches an installed product with its console attached and reads its one mark, both
    /// streams to their end. The app ends itself after it, which ends the command; the
    /// command is ended here only when it outlasts the wait. Nothing it prints is repeated.
    fn launch(&self, mut xcrun: std::process::Command, bundle: &str, launch: &str) -> Result<Mark> {
        let mut child = xcrun
            .args(["devicectl", "device", "process", "launch", "--device"])
            .arg(&self.device)
            .args(["--terminate-existing", "--console", bundle])
            .args(["--", "--launch-mark", launch])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| Failure::environment(format!("cannot start xcrun: {e}; install Xcode")))?;
        let (send, lines) = mpsc::channel();
        let streams: [Option<Box<dyn Read + Send>>; 2] = [
            child.stdout.take().map(|s| Box::new(s) as _),
            child.stderr.take().map(|s| Box::new(s) as _),
        ];
        for stream in streams.into_iter().flatten() {
            let send = send.clone();
            std::thread::spawn(move || {
                let mut stream = BufReader::new(stream);
                loop {
                    let mut line = Vec::new();
                    let read = stream.read_until(b'\n', &mut line);
                    let end = !read.as_ref().is_ok_and(|bytes| *bytes > 0);
                    if send.send(read.map(|_| line)).is_err() || end {
                        break;
                    }
                }
            });
        }
        drop(send);
        let until = Instant::now() + self.wait;
        let mut marks = Vec::new();
        let whole = loop {
            match lines.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Ok(line)) => marks.extend(mark_in(&String::from_utf8_lossy(&line), launch)),
                Err(mpsc::RecvTimeoutError::Disconnected) => break true,
                Ok(Err(_)) | Err(mpsc::RecvTimeoutError::Timeout) => break false,
            }
            if Instant::now() >= until {
                break false;
            }
        };
        let ended = ended(&mut child, until)?;
        let seen = marks.len();
        let marks: Vec<Mark> = marks.into_iter().collect::<Result<_>>()?;
        match (marks.into_iter().next(), ended) {
            (None, _) => Err(Failure::environment(REFUSED)),
            (Some(_), _) if seen > 1 => Err(Failure::environment(SECOND)),
            (Some(_), Some(false)) => Err(Failure::environment(FAILED)),
            (Some(mark), Some(true)) if whole => Ok(mark),
            (Some(_), _) => Err(Failure::environment(UNENDED)),
        }
    }
}

/// Whether the launch command this process started ended well by itself; `None` when it
/// was still running at `until` and was ended here.
fn ended(child: &mut Child, until: Instant) -> Result<Option<bool>> {
    loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(Some(status.success()));
        }
        if Instant::now() >= until {
            let _ = child.kill();
            child.wait().map_err(|e| e.to_string())?;
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether a value is a device identifier and nothing else, as Xcode writes one: groups of
/// hexadecimal digits of these lengths. A phone older than the first two has forty digits.
fn is_identifier(value: &str) -> bool {
    let shapes: [&[usize]; 3] = [&[8, 16], &[8, 4, 4, 4, 12], &[40]];
    let groups: Vec<usize> = value.split('-').map(str::len).collect();
    shapes.contains(&groups.as_slice()) && value.bytes().all(|b| b == b'-' || b.is_ascii_hexdigit())
}

/// The phone's identifier. A name would be a person's, and is refused unrepeated.
fn identifier(value: Option<String>) -> Result<String> {
    value.filter(|value| is_identifier(value)).ok_or_else(|| {
        Failure::environment(format!(
            "{PHONE} names no phone; set it to the phone's identifier, and not to its name or serial"
        ))
    })
}

fn is_bundle_identifier(value: &str) -> bool {
    value.contains('.')
        && !value.starts_with(['-', '.'])
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

/// The phone's two commands. A refusal names the command by its template and never by the
/// arguments it was given: a device's name may be among them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Stage,
    Launch,
}

impl Command {
    /// The phone's command these arguments ask for, wherever among them its verb is.
    pub fn of(args: &[String]) -> Option<Self> {
        args.iter().find_map(|arg| match arg.as_str() {
            "stage" => Some(Self::Stage),
            "launch" => Some(Self::Launch),
            _ => None,
        })
    }

    pub fn verb(self) -> &'static str {
        match self {
            Self::Stage => "stage",
            Self::Launch => "launch",
        }
    }

    /// The command as every output of it names it. Cargo's own line would repeat the
    /// arguments, so it is quiet.
    pub fn template(self) -> Vec<&'static str> {
        let mut words = vec!["cargo", "run", "--quiet", "-p", "exact-apple-tool", "--"];
        words.extend([self.verb(), "device", "core"]);
        words.extend(match self {
            Self::Stage => &["<directory>"][..],
            Self::Launch => &["<core-identifier>", "<core-seed-identifier>"],
        });
        words
    }

    pub fn run(self, args: &[String]) -> Result<Outcome> {
        let template = self.template();
        let usage = |id| {
            let form = template[6..].join(" ");
            Err(Failure::usage(
                id,
                format!("the core pair's command on a phone is {form}"),
            ))
        };
        let words = &template[6..];
        if args.len() < words.len() {
            return usage(ids::CLI_MISSING_ARGUMENT);
        }
        if args.len() > words.len() || args[..3] != words[..3] {
            return usage(ids::CLI_UNEXPECTED_ARGUMENT);
        }
        match self {
            Self::Stage => stage(Path::new(&args[3])),
            Self::Launch => device_core(&args[3], &args[4]),
        }
    }
}

/// The host's load averages over 1, 5 and 15 minutes.
#[cfg(unix)]
fn load() -> Result<[f64; 3]> {
    let mut load = [0.; 3];
    if unsafe { libc::getloadavg(load.as_mut_ptr(), 3) } != 3 {
        return Err("the host reports no load average".into());
    }
    Ok(load)
}

#[cfg(not(unix))]
fn load() -> Result<[f64; 3]> {
    Err(Failure::environment(
        "measuring iPhone launch times requires a Mac with Xcode",
    ))
}

/// A reading's lines, which a person reads.
fn lines_of(load: [f64; 3], reading: &Value) -> Vec<String> {
    let ms = |value: &Value| format!("{:.3} ms", value.as_f64().unwrap_or(f64::NAN));
    let sample = |of: &str, n: usize| ms(&reading[of]["samplesMs"][n]);
    let of = |name: &str, key: &str| {
        let of = &reading[key];
        format!(
            "{name}: median {}, spread {}",
            ms(&of["medianMs"]),
            ms(&of["spreadMs"])
        )
    };
    let mut lines = vec![format!(
        "host load average {:.2} {:.2} {:.2} over 1, 5 and 15 minutes; a reading is meaningful on a quiet machine",
        load[0], load[1], load[2]
    )];
    lines.extend((0..ROUNDS).map(|n| {
        format!(
            "round {}: core {}, core-seed {}, difference {}",
            n + 1,
            sample("core", n),
            sample("current", n),
            sample("difference", n)
        )
    }));
    lines.extend([
        of("core", "core"),
        of("core-seed", "current"),
        of("paired difference, core minus core-seed", "difference"),
        match not_slower(reading) {
            Ok(()) => "the core launches no later than the pairs scatter".into(),
            Err(slower) => slower,
        },
    ]);
    lines
}

/// Launches the two installed observed products on the phone [`PHONE`] names and reports
/// their paired launch. `core` and `seed` are the identifiers the bundles were signed under.
fn device_core(core: &str, seed: &str) -> Result<Outcome> {
    if core == seed || ![core, seed].iter().all(|id| is_bundle_identifier(id)) {
        return Err(Failure::usage(
            ids::CLI_UNEXPECTED_ARGUMENT,
            "the two products are two bundle identifiers; name the core's, then the core-seed's",
        ));
    }
    let phone = Phone {
        device: identifier(std::env::var(PHONE).ok())?,
        wait: Duration::from_secs(60),
    };
    let load = load()?;
    let bundle = |arm| match arm {
        Arm::Core => core,
        Arm::Current => seed,
    };
    let reading = read(|arm, name| phone.launch(tool_command("xcrun"), bundle(arm), name))?;
    let mut outcome = Outcome::new(
        json!({"hostLoadAverage": load, "launchProxy": reading, "lines": lines_of(load, &reading)}),
        "The pair's launch was read on the phone.",
    );
    if let Err(slower) = not_slower(&reading) {
        outcome
            .findings
            .push(failure::check_failed(slower, &Command::Launch.template()));
    }
    Ok(outcome)
}

/// The refusal of a staging directory, which it does not name.
fn unfit(why: &str) -> Failure {
    Failure::usage(
        ids::CLI_UNEXPECTED_ARGUMENT,
        format!("the staging directory {why}; name an empty or new directory outside every application bundle"),
    )
}

/// Where a directory is, every ancestor that is a link resolved, refused inside an
/// application bundle: the next build of that bundle would count what it holds.
fn destination(directory: &Path) -> Result<PathBuf> {
    let refuse = |why: &str| Err(unfit(why));
    let mut existing = std::path::absolute(directory).map_err(|e| e.to_string())?;
    let mut new = Vec::new();
    let mut to = loop {
        if let Ok(resolved) = existing.canonicalize() {
            break resolved;
        }
        // What is there and does not resolve is a link to nothing; what has no name is `..`.
        let name = existing.file_name().map(|name| name.to_owned());
        match name.filter(|_| existing.symlink_metadata().is_err()) {
            Some(name) => new.push(name),
            None => return refuse("does not resolve"),
        }
        existing.pop();
    };
    to.extend(new.iter().rev());
    let bundle = |at: &Path| {
        at.extension()
            .is_some_and(|kind| kind.eq_ignore_ascii_case("app"))
            || at.join("Info.plist").exists()
    };
    if to.ancestors().any(bundle) {
        return refuse("is inside an application bundle");
    }
    if to.exists() && !fs::read_dir(&to).is_ok_and(|mut held| held.next().is_none()) {
        return refuse("holds something");
    }
    Ok(to)
}

/// Fills `to`, a directory made for it, with what `bundle` holds.
fn copy_into(bundle: &Path, to: &Path) -> Result<()> {
    let at = |path: &Path, e: std::io::Error| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        format!("cannot stage {name}: {e}")
    };
    for entry in fs::read_dir(bundle).map_err(|e| at(bundle, e))? {
        let from = entry.map_err(|e| at(bundle, e))?.path();
        let to = to.join(from.file_name().ok_or("a bundle entry has no name")?);
        if from.is_dir() {
            fs::create_dir(&to).map_err(|e| at(&from, e))?;
            copy_into(&from, &to)?;
        } else {
            fs::copy(&from, &to).map_err(|e| at(&from, e))?;
        }
    }
    Ok(())
}

/// Builds the observed pair for a device and puts the two unsigned bundles in `directory`.
fn stage(directory: &Path) -> Result<Outcome> {
    let directory = destination(directory)?;
    put(&directory, &build::build_observed_pair()?)
}

/// Puts a built pair in `directory`. Both bundles are created before either is filled, and
/// each creation fails on an entry of its name, a link included. The directory is said
/// nowhere: its name may be a phone's.
fn put(directory: &Path, pair: &[build::Product; 2]) -> Result<Outcome> {
    let names = [Arm::Core, Arm::Current].map(|arm| format!("{}.app", arm.product()));
    fs::create_dir_all(directory).map_err(|e| format!("cannot make the staging directory: {e}"))?;
    for (n, name) in names.iter().enumerate() {
        if let Err(e) = fs::create_dir(directory.join(name)) {
            for made in &names[..n] {
                let _ = fs::remove_dir(directory.join(made));
            }
            return Err(match e.kind() {
                std::io::ErrorKind::AlreadyExists => unfit(&format!("holds {name}")),
                _ => format!("cannot stage {name}: {e}").into(),
            });
        }
    }
    for (name, product) in names.iter().zip(pair) {
        copy_into(&product.bundle, &directory.join(name))?;
    }
    let [core, current] =
        std::array::from_fn(|n| json!({"bundle": names[n], "identifier": pair[n].identifier}));
    let lines = [0, 1].map(|n| format!("staged {} as {}", names[n], pair[n].identifier));
    Ok(Outcome::new(
        json!({"core": core, "current": current, "lines": lines}),
        "The observed pair is staged, unsigned.",
    ))
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
