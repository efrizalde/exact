//! `exact dev`: local web development server with live reload and interactive
//! platform shortcuts, including human iOS Simulator targets (LLP 1199).

#[cfg(test)]
mod interactive_tests;
mod server;
mod terminal;
pub(super) mod watch;

use exact_apple_tool::{
    build::resident::{Publication, Resident},
    interactive::{self, HumanSimulator, Selection},
};
use exact_diag::{ids, Applicability, Diagnostic, Fix};
use exact_op::{Outcome, Request, Verdict};
use serde_json::{json, Value};
use std::{
    collections::BTreeSet,
    fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use server::DevServer;
use terminal::TerminalGuard;
use watch::{InputWatch, SourceTarget};

const DEV_SESSION: &str = "dev-interactive";
const DEFAULT_IOS_URL: &str = "exact3:///";

pub fn run(request: &Request) -> Outcome {
    let app = request.cwd.clone();
    if !app.join("app.contract").is_file() {
        return Outcome::refused(vec![Diagnostic::new(
            ids::DEV_NO_APP,
            "no `app.contract` in the current directory",
        )
        .lost("The development launcher did not start.")
        .expected("a directory containing `app.contract`")
        .fix(Fix::command(
            "See `exact dev` usage",
            Applicability::None,
            ["exact", "help", "dev"],
        ))]);
    }

    let host = request.host;
    if host == Some("linux") {
        return super::linux::dev(request);
    }
    let pick = request.flag("pick");
    let no_interactive = request.flag("no-interactive");
    let once = request.flag("once");
    let json_flag = request.flag("json");
    let port = request.integer("port").map(|p| p as u16);
    let sim_arg = request.string("sim").map(str::to_string);
    let can_tty = !no_interactive && !once && !json_flag && terminal::interactive_tty();

    if pick
        && (once
            || json_flag
            || no_interactive
            || matches!(host, Some("web") | Some("macos"))
            || !can_tty)
    {
        let reason = match host {
            Some("web") => "`--pick` selects an iOS Simulator and cannot be combined with host `web`",
            Some("macos") => {
                "`--pick` selects an iOS Simulator and cannot be combined with host `macos`"
            }
            _ => "`--pick` requires an interactive terminal (cannot be used with `--once`, `--json`, `--no-interactive`, or non-TTY stdio)",
        };
        return Outcome::refused(vec![refused(reason, Some("--sim <udid|name>"))]);
    }

    if once {
        return run_once(&app, host, sim_arg.as_deref());
    }

    // A save during startup must still be visible to the first poll.
    let mut inputs = InputWatch::new(&app);
    if host == Some("macos") {
        inputs.watch_typescript();
    }
    let mut last_poll = Instant::now();
    let mut interval = poll_interval(host == Some("macos"), Duration::ZERO);

    // `exact dev macos` runs strictly native without starting `DevServer` or invoking
    // `exact-static-web` unless the user explicitly presses `w` (`LLP 1258.002` D1).
    let mut server: Option<DevServer> = if host == Some("macos") {
        None
    } else {
        let mut s = match DevServer::bind(app.clone(), port) {
            Ok(s) => s,
            Err(err) => return Outcome::refused(vec![refused(err, None)]),
        };
        let first = s.rebuild();
        let url = s.url();
        eprintln!("exact dev: serving {url}");
        report_build(&mut inputs, first);
        Some(s)
    };

    let mut term = if can_tty {
        match TerminalGuard::enter() {
            Ok(guard) if guard.is_raw() => Some(guard),
            Ok(_) => None,
            Err(err) => {
                eprintln!("exact dev: interactive keys unavailable ({err})");
                None
            }
        }
    } else {
        None
    };
    let interactive = term.is_some();

    let mut ios = IosRunner::new(app.clone());
    let mut macos = MacosRunner::new(app.clone());
    if let (Some("web"), Some(s)) = (host, server.as_ref()) {
        open_browser(&s.url());
    }
    let launch = match host {
        Some("ios") => ios.launch(sim_arg.as_deref(), pick, &mut term),
        Some("macos") => macos.launch(&mut inputs),
        _ => Ok(()),
    };
    if let Err(err) = launch {
        return Outcome::refused(vec![refused(err, None)]);
    }

    if interactive {
        print_keybar();
    }

    let mut stdin = io::stdin();
    let mut byte = [0u8; 1];

    loop {
        let mut manual = false;
        if interactive {
            match stdin.read(&mut byte) {
                Ok(0) => {
                    // Timeout from `stty min 0 time 1`; not EOF.
                }
                Ok(_) => match byte[0] {
                    b'q' | 0x03 => break,
                    b'w' => {
                        if server.is_none() {
                            match DevServer::bind(app.clone(), port) {
                                Ok(mut s) => {
                                    let first = s.rebuild();
                                    let url = s.url();
                                    eprintln!("exact dev: serving {url}");
                                    report_build(&mut inputs, first);
                                    server = Some(s);
                                }
                                Err(err) => eprintln!("exact dev (web): {err}"),
                            }
                        }
                        if let Some(s) = server.as_ref() {
                            let url = s.url();
                            eprintln!("exact dev: opening {url}");
                            open_browser(&url);
                        }
                    }
                    b'r' => manual = true,
                    b'm' => {
                        inputs.watch_typescript();
                        if let Err(err) = macos.launch(&mut inputs) {
                            eprintln!("exact dev (macOS): {err}");
                        }
                    }
                    b'i' => {
                        if let Err(err) = ios.launch(sim_arg.as_deref(), false, &mut term) {
                            eprintln!("exact dev (iOS): {err}");
                        }
                    }
                    b'I' => {
                        if let Err(err) = ios.launch(None, true, &mut term) {
                            eprintln!("exact dev (iOS): {err}");
                        }
                    }
                    b'l' => {
                        if let Err(err) = ios.toggle_logs() {
                            eprintln!("exact dev (logs): {err}");
                        }
                    }
                    b'?' => print_keybar(),
                    _ => {}
                },
                Err(err) if err.kind() == io::ErrorKind::Interrupted => break,
                Err(_) => break,
            }
        } else {
            thread::sleep(interval.min(Duration::from_millis(200)));
        }

        if manual || last_poll.elapsed() >= interval {
            last_poll = Instant::now();
            let mut scan = last_poll;
            inputs.rebuild(manual, |inputs| {
                eprintln!("exact dev: rebuilding...");
                if let Some(s) = server.as_mut() {
                    report_build(inputs, s.rebuild());
                }
                if let Err(err) = ios.reload() {
                    eprintln!("exact dev (iOS): {err}");
                }
                if let Err(err) = macos.reload(inputs) {
                    eprintln!("exact dev (macOS): {err}");
                }
                scan = Instant::now();
            });
            interval = poll_interval(macos.active, scan.elapsed());
        }
    }

    ios.stop_logs();
    macos.stop();
    if let Some(mut guard) = term.take() {
        guard.restore();
    }
    let sim_value = ios.active_sim.as_ref().map(simulator_json);
    let (url_value, rebuilds, url_note) = match server.take() {
        Some(mut s) => {
            let u = s.url();
            let r = s.rebuilds();
            s.shutdown();
            (json!(u.clone()), r, format!(" ({u})"))
        }
        None => (Value::Null, macos.rebuilds, String::new()),
    };

    let result = json!({
        "url": url_value,
        "host": host,
        "rebuilds": rebuilds,
        "simulator": sim_value,
        "interactive": interactive,
    });
    let text = format!("exact dev: stopped after {rebuilds} build(s){url_note}\n");
    Outcome::new(result, text)
}

// Keep the normal cadence on large trees. InputWatch finishes each
// rebuild with a clean scan, so compiler time never sets the interval.
fn poll_interval(mac: bool, scan: Duration) -> Duration {
    if mac && scan <= Duration::from_millis(1) {
        Duration::from_millis(100)
    } else {
        Duration::from_millis(300)
    }
}

// The gate fingerprints even ignored files below declared app inputs.
pub(crate) fn dev_cache(app: &Path, host: &str) -> PathBuf {
    for apps in app.ancestors().filter(|path| path.ends_with("apps")) {
        let root = apps.parent().unwrap();
        if root.join("loop/tables/units.toml").is_file()
            && root.join("cli/tables/operations.toml").is_file()
        {
            let relative = app.strip_prefix(root).unwrap();
            return root.join("target").join(host).join(relative).join("host");
        }
    }
    app.join(".exact").join(host)
}

fn run_once(app: &Path, host: Option<&str>, sim_arg: Option<&str>) -> Outcome {
    // Pure native `exact dev macos --once`: never invokes `exact-static-web` (`LLP 1258.002` D1).
    if host == Some("macos") {
        let cache = dev_cache(app, "dev-macos");
        if let Err(err) = exact_macos::build::build_or_stamp_dev_host(app, &cache) {
            return Outcome::refused(vec![refused(err, None)]);
        }
        return Outcome::new(
            json!({
                "url": Value::Null,
                "host": host,
                "rebuilds": 1,
                "simulator": Value::Null,
                "interactive": false,
            }),
            "exact dev --once: macOS dev host build passed\n".to_string(),
        );
    }

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let out_dir = dev_cache(app, "dev-web").join(format!("once-{}-{now_ms}", std::process::id()));
    let envelope = exact_static_web::build_unmeasured(&exact_static_web::Build {
        app: app.to_path_buf(),
        out: out_dir.clone(),
        development: true,
        fragment: None,
    });
    let _ = fs::remove_dir_all(&out_dir);
    if envelope.verdict != Verdict::Pass {
        let details: Vec<String> = envelope.findings.iter().map(exact_diag::render).collect();
        let message = if details.is_empty() {
            envelope.text
        } else {
            details.join("\n")
        };
        return Outcome::refused(vec![refused(message, None)]);
    }

    let simulator = if host == Some("ios") {
        match resolve_simulator_noninteractive(app, sim_arg) {
            Ok(sim) => Some(sim),
            Err(err) => return Outcome::refused(vec![refused(err, Some("--sim <udid|name>"))]),
        }
    } else {
        None
    };

    let sim_json = simulator.as_ref().map(simulator_json);
    let text = match &simulator {
        Some(sim) => format!(
            "exact dev --once: web build passed; target simulator {} ({}, {})\n",
            sim.name,
            sim.os_label(),
            sim.udid
        ),
        None => "exact dev --once: web build passed\n".to_string(),
    };
    Outcome::new(
        json!({
            "url": Value::Null,
            "host": host,
            "rebuilds": 1,
            "simulator": sim_json,
            "interactive": false,
        }),
        text,
    )
}

fn resolve_simulator_noninteractive(
    app: &Path,
    sim_arg: Option<&str>,
) -> Result<HumanSimulator, String> {
    let query = sim_arg.map(str::to_string).or_else(|| {
        std::env::var("EXACT_SIM")
            .ok()
            .filter(|s| !s.trim().is_empty())
    });
    let candidates = interactive::list_available().map_err(|e| e.to_string())?;
    let installed = installed_for_app(app, &candidates);
    let remembered = interactive::read_remembered(app);
    match interactive::select_simulator(
        &candidates,
        query.as_deref(),
        &installed,
        remembered.as_deref(),
    ) {
        Selection::Chosen { device, .. } => {
            if query.is_some() {
                let _ = interactive::write_remembered(app, &device.udid);
            }
            Ok(device)
        }
        Selection::Ambiguous(list) => Err(format_ambiguous(&list)),
        Selection::NotFound(msg) => Err(msg),
    }
}

struct IosRunner {
    app: PathBuf,
    run_root: PathBuf,
    generation: u64,
    current: Option<Publication>,
    current_dir: Option<PathBuf>,
    active_sim: Option<HumanSimulator>,
    launched_pid: Option<u32>,
    log_child: Option<Child>,
    logs_enabled: bool,
}

impl IosRunner {
    fn new(app: PathBuf) -> Self {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let root = dev_cache(&app, "dev-ios");
        let run_root = root.join(format!("run-{}-{now_ms}", std::process::id()));
        Self {
            app,
            run_root,
            generation: 0,
            current: None,
            current_dir: None,
            active_sim: None,
            launched_pid: None,
            log_child: None,
            logs_enabled: false,
        }
    }

    fn launch(
        &mut self,
        sim_arg: Option<&str>,
        force_pick: bool,
        term: &mut Option<TerminalGuard>,
    ) -> Result<(), String> {
        preflight_interactive_ios(&self.app)?;
        let query = if force_pick {
            None
        } else {
            sim_arg.map(str::to_string).or_else(|| {
                std::env::var("EXACT_SIM")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            })
        };
        let candidates = interactive::list_available().map_err(|e| e.to_string())?;
        let installed = installed_for_app(&self.app, &candidates);
        let remembered = interactive::read_remembered(&self.app);

        let chosen = if force_pick {
            let sorted = interactive::sort_candidates(&candidates, remembered.as_deref());
            match pick_simulator_interactive(&sorted, remembered.as_deref(), term)? {
                Some(sim) => {
                    let _ = interactive::write_remembered(&self.app, &sim.udid);
                    sim
                }
                None => {
                    eprintln!("exact dev: simulator selection cancelled");
                    return Ok(());
                }
            }
        } else {
            match interactive::select_simulator(
                &candidates,
                query.as_deref(),
                &installed,
                remembered.as_deref(),
            ) {
                Selection::Chosen { device, .. } => {
                    if query.is_some() {
                        let _ = interactive::write_remembered(&self.app, &device.udid);
                    }
                    device
                }
                Selection::Ambiguous(list) => {
                    if term.is_some() {
                        match pick_simulator_interactive(&list, remembered.as_deref(), term)? {
                            Some(sim) => {
                                let _ = interactive::write_remembered(&self.app, &sim.udid);
                                sim
                            }
                            None => {
                                eprintln!("exact dev: simulator selection cancelled");
                                return Ok(());
                            }
                        }
                    } else {
                        return Err(format_ambiguous(&list));
                    }
                }
                Selection::NotFound(msg) => return Err(msg),
            }
        };

        self.active_sim = Some(chosen);
        self.stamp_and_launch()
    }

    fn reload(&mut self) -> Result<(), String> {
        if self.active_sim.is_none() {
            return Ok(());
        }
        preflight_interactive_ios(&self.app)?;
        self.stamp_and_launch()
    }

    fn stamp_and_launch(&mut self) -> Result<(), String> {
        let Some(sim) = self.active_sim.clone() else {
            return Err("no iOS Simulator selected".into());
        };
        prune_stale_ios_runs(self.run_root.parent().unwrap());
        fs::create_dir_all(&self.run_root)
            .map_err(|e| format!("create {}: {e}", self.run_root.display()))?;
        self.generation += 1;
        let gen_dir = self.run_root.join(format!("gen-{}", self.generation));
        eprintln!(
            "exact dev (iOS): stamping and launching on {} ({})...",
            sim.name,
            sim.os_label()
        );
        let publication = Resident::launch_with(DEV_SESSION, &gen_dir, &self.app, |_| Ok(()))
            .map_err(|e| e.to_string())?;
        interactive::boot_and_raise(&sim).map_err(|e| e.to_string())?;
        let pid = interactive::launch_interactive(&sim, &publication, DEFAULT_IOS_URL)
            .map_err(|e| e.to_string())?;

        // Swap the live publication only after stamp, install, and launch succeed so the
        // previous generation stays locked until replaced and no directory deadlock occurs.
        let previous_dir = self.current_dir.replace(gen_dir);
        self.current = Some(publication);
        if let Some(old) = previous_dir {
            let _ = fs::remove_dir_all(old);
        }
        self.launched_pid = pid;
        if self.logs_enabled {
            self.restart_logs()?;
        }
        eprintln!(
            "exact dev (iOS): running on {} ({}){}",
            sim.name,
            sim.os_label(),
            pid.map_or_else(String::new, |p| format!(" [pid {p}]"))
        );
        Ok(())
    }

    fn toggle_logs(&mut self) -> Result<(), String> {
        if self.logs_enabled {
            self.logs_enabled = false;
            self.stop_logs();
            eprintln!("exact dev: iOS logs off");
            Ok(())
        } else {
            if self.active_sim.is_none() {
                return Err("launch iOS first with `i` before streaming logs".into());
            }
            self.logs_enabled = true;
            self.restart_logs()?;
            eprintln!("exact dev: iOS logs on");
            Ok(())
        }
    }

    fn restart_logs(&mut self) -> Result<(), String> {
        self.stop_logs();
        let Some(ref sim) = self.active_sim else {
            return Ok(());
        };
        let child = interactive::spawn_log_stream(&sim.udid, self.launched_pid)
            .map_err(|e| e.to_string())?;
        self.log_child = Some(child);
        Ok(())
    }

    fn stop_logs(&mut self) {
        if let Some(mut child) = self.log_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for IosRunner {
    fn drop(&mut self) {
        self.stop_logs();
    }
}

struct MacosRunner {
    app: PathBuf,
    cache_dir: PathBuf,
    generation: u64,
    rebuilds: u64,
    current_bundle: Option<PathBuf>,
    child: Option<Child>,
    active: bool,
}

impl MacosRunner {
    fn new(app: PathBuf) -> Self {
        let cache_dir = dev_cache(&app, "dev-macos");
        Self {
            app,
            cache_dir,
            generation: 0,
            rebuilds: 0,
            current_bundle: None,
            child: None,
            active: false,
        }
    }

    fn launch(&mut self, inputs: &mut InputWatch) -> Result<(), String> {
        self.active = true;
        self.reload(inputs)
    }

    /// Non-destructive staged reload (`LLP 1258.002` D2, `P13`): stamp, sign, and launch the
    /// next generation bundle BEFORE terminating the running app or deleting the prior bundle.
    fn reload(&mut self, inputs: &mut InputWatch) -> Result<(), String> {
        if !self.active {
            return Ok(());
        }
        eprintln!("exact dev (macOS): stamping and launching native AppKit host...");
        let next_gen = self.generation + 1;
        let mut paths = Vec::new();
        let product = exact_macos::build::build_dev_generation_observing(
            &self.app,
            &self.cache_dir,
            Some(next_gen),
            Some(&mut paths),
        );
        inputs.observe(SourceTarget::Macos, paths, product.is_ok());
        let product = product?;
        let child = match Command::new(&product.executable)
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
        {
            Ok(c) => c,
            Err(e) => {
                Self::prune_generation_bundle(&self.cache_dir, &product.bundle);
                return Err(format!("launch {}: {e}", product.executable.display()));
            }
        };
        let pid = child.id();
        // New generation is live: now stop the old process and clean up its generation directory.
        let prev_child = self.child.replace(child);
        let prev_bundle = self.current_bundle.replace(product.bundle.clone());
        self.generation = next_gen;
        self.rebuilds += 1;
        if let Some(mut old) = prev_child {
            let _ = old.kill();
            let _ = old.wait();
        }
        if let Some(old_bundle) = prev_bundle {
            if old_bundle != product.bundle {
                Self::prune_generation_bundle(&self.cache_dir, &old_bundle);
            }
        }
        eprintln!(
            "exact dev (macOS): running {} [pid {pid}]",
            product.bundle.display()
        );
        Ok(())
    }

    fn prune_generation_bundle(cache_dir: &Path, bundle: &Path) {
        if let Some(parent) = bundle.parent() {
            if parent != cache_dir
                && parent.parent() == Some(cache_dir)
                && parent
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.starts_with("app-gen-"))
            {
                let _ = fs::remove_dir_all(parent);
                return;
            }
        }
        if bundle.parent() == Some(cache_dir)
            && bundle
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.starts_with("ExactDevHost.app.gen-"))
        {
            let _ = fs::remove_dir_all(bundle);
        }
    }

    fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for MacosRunner {
    fn drop(&mut self) {
        self.stop();
    }
}

fn preflight_interactive_ios(app: &Path) -> Result<(), String> {
    Resident::preflight_interactive(DEV_SESSION, app).map_err(|err| err.to_string())
}

fn installed_for_app(app: &Path, candidates: &[HumanSimulator]) -> BTreeSet<String> {
    let booted: Vec<HumanSimulator> = candidates
        .iter()
        .filter(|d| d.is_booted())
        .cloned()
        .collect();
    if booted.len() < 2 {
        return BTreeSet::new();
    }
    let Some(bundle_id) = stamped_bundle_id(app) else {
        return BTreeSet::new();
    };
    interactive::installed_on(&booted, &bundle_id)
}

fn stamped_bundle_id(app: &Path) -> Option<String> {
    let text = fs::read_to_string(app.join("app.json")).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let id = value
        .get("app")
        .and_then(|a| a.get("id"))
        .or_else(|| value.get("id"))
        .and_then(Value::as_str)?;
    Some(format!("org.exact.skeleton.{id}.development.{DEV_SESSION}"))
}

fn pick_simulator_interactive(
    candidates: &[HumanSimulator],
    remembered: Option<&str>,
    term: &mut Option<TerminalGuard>,
) -> Result<Option<HumanSimulator>, String> {
    if candidates.is_empty() {
        return Err(
            "no available iOS 16+ simulator was found; install an iOS simulator runtime in Xcode"
                .into(),
        );
    }
    let prompt_fn = || -> Result<Option<HumanSimulator>, String> {
        let mut err = io::stderr();
        let _ = writeln!(err, "\nSelect an iOS Simulator:");
        for (i, sim) in candidates.iter().enumerate() {
            let mut tags = Vec::new();
            if sim.is_booted() {
                tags.push("booted");
            }
            if remembered == Some(sim.udid.as_str()) {
                tags.push("last");
            }
            let suffix = if tags.is_empty() {
                String::new()
            } else {
                format!(" [{}]", tags.join(", "))
            };
            let _ = writeln!(
                err,
                "  {}) {} ({}){suffix}",
                i + 1,
                sim.name,
                sim.os_label()
            );
        }
        let _ = write!(
            err,
            "Enter 1-{} (default 1, q to cancel): ",
            candidates.len()
        );
        let _ = err.flush();
        let mut line = String::new();
        let stdin = io::stdin();
        let mut lock = stdin.lock();
        if lock.read_line(&mut line).is_err() {
            return Ok(None);
        }
        let trimmed = line.trim();
        if trimmed.eq_ignore_ascii_case("q") {
            return Ok(None);
        }
        if trimmed.is_empty() {
            return Ok(Some(candidates[0].clone()));
        }
        let idx: usize = trimmed
            .parse()
            .map_err(|_| format!("invalid selection `{trimmed}`"))?;
        if idx == 0 || idx > candidates.len() {
            return Err(format!(
                "selection {idx} is out of range 1..={}",
                candidates.len()
            ));
        }
        Ok(Some(candidates[idx - 1].clone()))
    };
    match term {
        Some(guard) => guard.suspend(prompt_fn),
        None => prompt_fn(),
    }
}

fn format_ambiguous(list: &[HumanSimulator]) -> String {
    let lines: Vec<String> = list
        .iter()
        .map(|s| format!("  - {} ({}, {})", s.name, s.os_label(), s.udid))
        .collect();
    format!(
        "multiple iOS Simulators match; pass `--sim <udid|name>` or use `--pick` on a TTY:\n{}",
        lines.join("\n")
    )
}

fn prune_stale_ios_runs(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(rest) = name.strip_prefix("run-") else {
            continue;
        };
        let Some(pid_str) = rest.split('-').next() else {
            continue;
        };
        if let Ok(pid) = pid_str.parse::<u32>() {
            if pid != std::process::id() && !pid_alive(pid) {
                let _ = fs::remove_dir_all(&path);
            }
        }
    }
}

fn pid_alive(pid: u32) -> bool {
    #[cfg(unix)]
    {
        Command::new("/bin/kill")
            .args(["-0", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

fn open_browser(url: &str) {
    let command = match std::env::consts::OS {
        "macos" => "open",
        "linux" => "xdg-open",
        "windows" => "explorer.exe",
        _ => return,
    };
    let _ = Command::new(command)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn report_build(inputs: &mut InputWatch, outcome: server::BuildOutcome) {
    inputs.observe(SourceTarget::Web, outcome.source_paths, outcome.passed);
    if outcome.passed {
        eprintln!("exact dev: built ({})", outcome.revision);
        for warning in &outcome.warnings {
            eprintln!("{warning}");
        }
    } else {
        eprintln!(
            "exact dev: build failed ({}):\n{}",
            outcome.revision, outcome.summary
        );
    }
}

fn print_keybar() {
    eprintln!("keys: w web · i iOS · I pick sim · m macOS · r reload · l logs · ? keys · q quit");
}

fn simulator_json(sim: &HumanSimulator) -> Value {
    json!({
        "udid": sim.udid,
        "name": sim.name,
        "runtime": sim.runtime,
    })
}

fn refused(message: impl Into<String>, hint: Option<&str>) -> Diagnostic {
    let mut diag = Diagnostic::new(ids::DEV_REFUSED, message.into())
        .lost("The development launcher did not complete.");
    if let Some(flag) = hint {
        diag = diag.expected(flag);
    }
    diag.fix(Fix::command(
        "See `exact dev` options",
        Applicability::None,
        ["exact", "help", "dev"],
    ))
}

#[cfg(test)]
#[path = "dev_tests.rs"]
mod dev_tests;
