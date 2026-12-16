use exact_loop::checks::{check_cached, default_deny, CheckOptions};
use exact_loop::hourly::{hourly_with_selection, Pruning, Tier};
use exact_loop::queue::{self, QueueVerdict, SubmitOptions};
use exact_loop::{gate_report, GateOptions};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

const USAGE: &str = "usage: gate [--all] [--base REF] [--budget-ms N] [--build-budget-ms N] | gate selections [--margin-ms N] | gate measure ROW... [--check] | gate check [--range A..B] [--summary] | exact-loop locks | exact-loop defects [--platform PLATFORM] [--id ID] [--record FILE] | queue check BRANCH [--message-file FILE] [--admission] | queue submit BRANCH --message-file FILE | hourly [--tier hourly|daily|all] [--only UNIT[,UNIT…]] [--no-prune | --prune-only] (use separate checkouts for concurrent runs)";

fn execute() -> Result<serde_json::Value, String> {
    let mut args = std::env::args().skip(1).peekable();
    let mut operation = args.next().ok_or(USAGE)?;
    if operation == "defects" {
        return exact_loop::defects::run(
            &std::env::current_dir().map_err(|e| e.to_string())?,
            &args.collect::<Vec<_>>(),
        );
    }
    if operation == "locks" && args.peek().is_none() {
        return exact_loop::lockfiles::check(&std::env::current_dir().map_err(|e| e.to_string())?);
    }
    if operation == "hourly" && args.peek().is_some_and(|arg| arg == "refresh-apple-trace") {
        args.next();
        return exact_loop::hourly::refresh_apple_trace(
            &std::env::current_dir().map_err(|e| e.to_string())?,
            &args.collect::<Vec<_>>(),
        );
    }
    if operation == "gate"
        && args.peek().is_some_and(|a| a == "check" || a == "measure" || a == "selections")
    {
        operation = args.next().unwrap();
    }
    if operation == "selections" {
        let margin = match args.next().as_deref() {
            None => None,
            Some("--margin-ms") => Some(
                args.next()
                    .ok_or("--margin-ms needs a value")?
                    .parse()
                    .map_err(|_| "--margin-ms needs an integer")?,
            ),
            _ => return Err("selections [--margin-ms N]".into()),
        };
        if args.next().is_some() {
            return Err("selections [--margin-ms N]".into());
        }
        return exact_loop::measure::selections(
            &std::env::current_dir().map_err(|e| e.to_string())?,
            margin,
        );
    }
    if operation == "measure" {
        let args: Vec<_> = args.collect();
        let ids: Vec<_> = args.iter().filter(|a| a.as_str() != "--check").cloned().collect();
        return exact_loop::measure::measure(
            &std::env::current_dir().map_err(|e| e.to_string())?,
            &ids,
            args.iter().any(|a| a == "--check"),
        );
    }
    let (branch, dry) = if operation == "queue" {
        let dry = match args.next().as_deref() {
            Some("check") => true,
            Some("submit") => false,
            _ => return Err(USAGE.into()),
        };
        (Some(args.next().ok_or("queue needs a branch")?), dry)
    } else {
        (None, false)
    };
    let current = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut options = GateOptions {
        root: current.clone(),
        base: "main".into(),
        cache: std::env::var_os("EXACT3_GATE_CACHE").map(PathBuf::from).unwrap_or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_default()
                .join(".cache/exact3/gate")
        }),
        build_budget: Duration::from_secs(1200),
        budget: Duration::from_secs(30),
        deny: default_deny(),
        all: false,
        remeasure: None,
        build_files: exact_loop::BUILD_FILES,
    };
    let mut range = None;
    let mut message = None;
    let mut owner = branch.as_ref().and_then(|b| b.strip_prefix("lane/")).map(str::to_string);
    let mut owner_override = None;
    let mut summary = false;
    let mut admission = false;
    let mut pruning = Pruning::BeforeRun;
    let mut only = Vec::new();
    let mut tier = Tier::Hourly;
    let mut tiers = 0;
    while let Some(arg) = args.next() {
        if operation == "hourly" && matches!(arg.as_str(), "--no-prune" | "--prune-only") {
            if pruning != Pruning::BeforeRun {
                return Err("hourly accepts one of --no-prune and --prune-only".into());
            }
            pruning = if arg == "--no-prune" { Pruning::Skip } else { Pruning::Only };
            continue;
        }
        if arg == "--admission" {
            if !dry {
                return Err("--admission requires queue check".into());
            }
            admission = true;
            continue;
        }
        if matches!((operation.as_str(), arg.as_str()), ("check", "--summary") | ("gate", "--all"))
        {
            summary |= arg == "--summary";
            options.all |= arg == "--all";
            continue;
        }
        let value = args.next().ok_or_else(|| format!("{arg} needs a value"))?;
        match (operation.as_str(), arg.as_str()) {
            (_, "--root") => options.root = value.into(),
            (_, "--cache") => options.cache = current.join(value),
            ("queue", "--deny") => options.deny = Some(value.into()),
            ("gate" | "check", "--deny") => options.deny = Some(current.join(value)),
            ("gate", "--base") => options.base = value,
            ("gate", "--remeasure") => options.remeasure = Some(value),
            ("gate", "--budget-ms" | "--build-budget-ms") => {
                let ms = value
                    .parse::<u64>()
                    .map_err(|_| format!("{arg} requires a positive integer"))?;
                if ms == 0 || ms > 3_600_000 {
                    return Err(format!("{arg} must be within 1..3600000"));
                }
                if arg == "--build-budget-ms" {
                    options.build_budget = Duration::from_millis(ms);
                } else {
                    options.budget = Duration::from_millis(ms);
                }
            }
            ("check", "--range") => range = Some(value),
            ("queue", "--message") => message = Some(value),
            ("queue", "--message-file") => {
                message = Some(std::fs::read_to_string(value).map_err(|e| e.to_string())?)
            }
            ("queue", "--owner") => owner = Some(value),
            ("hourly", "--only") => {
                if value.is_empty() || value.starts_with("--") {
                    return Err(format!("{arg} needs a value"));
                }
                only.push(value);
            }
            ("hourly", "--tier") => {
                (tier, tiers) = (Tier::parse(&value)?, tiers + 1);
                if tiers > 1 {
                    return Err("hourly accepts one --tier".into());
                }
            }
            ("queue", "--owner-override") => owner_override = Some(value),
            _ => return Err(format!("unknown option {arg} for {operation}; {USAGE}")),
        }
    }
    match operation.as_str() {
        "gate" => Ok(serde_json::to_value(gate_report(&options)).unwrap()),
        "check" => {
            let check = CheckOptions { root: options.root, range, deny: options.deny };
            let mut value = serde_json::to_value(check_cached(&check, &options.cache)?).unwrap();
            if summary {
                value.as_object_mut().unwrap().remove("findings");
            }
            Ok(value)
        }
        "queue" => {
            let use_tip_message = dry && message.is_none();
            let options = SubmitOptions {
                root: options.root,
                branch: branch.unwrap(),
                message: message.unwrap_or_default(),
                owner: owner.unwrap_or_default(),
                owner_override,
                cache: options.cache,
                deny: options.deny,
            };
            let result = if admission {
                queue::check_admission(&options, use_tip_message)
            } else if dry {
                queue::check(&options, use_tip_message)
            } else {
                queue::submit(&options)
            };
            if result.landed.is_none() || result.cost.units_run != 0 {
                for miss in result.budget_misses.iter().filter(|miss| miss.stale_declaration()) {
                    let Ok(unit) = shlex::try_quote(&miss.unit) else { continue };
                    eprintln!(
                        "{} used {} ms processor time (declared {} ms). Run scripts/gate measure {unit}",
                        miss.unit, miss.observed_ms, miss.measured_ms
                    );
                }
            }
            if result.landed.is_some() {
                report_landing(&result);
            }
            Ok(serde_json::to_value(&result).unwrap())
        }
        "hourly" => {
            let Some((record, path)) =
                hourly_with_selection(&options.root, &options.cache, pruning, (tier, &only))?
            else {
                if pruning == Pruning::Only {
                    return Ok(serde_json::Value::Null);
                }
                if tier != Tier::Hourly {
                    return Ok(format!("hourly: no {} commands are due here", tier.name()).into());
                }
                return Ok("hourly: no commands are due on Linux".into());
            };
            let mut value = serde_json::to_value(&record).unwrap();
            value["path"] = path.to_string_lossy().into();
            Ok(value)
        }
        _ => Err(USAGE.into()),
    }
}

fn report_landing(result: &QueueVerdict) {
    let push_ms = (result.phase_seconds["ref_update"] * 1000.0) as u64;
    let gate_and_integration_ms = result.wall_ms - push_ms;
    eprintln!(
        "landed: {} ms, {} units run, {} units reused, {} budget misses (gate and integration {gate_and_integration_ms} ms, push {push_ms} ms)",
        result.wall_ms,
        result.cost.units_run,
        result.cost.units_reused,
        result.budget_misses.len()
    );
    if result.cost.units_run == 0 {
        return;
    }
    let gate = result.gate.as_ref().expect("a landing has an integrated gate verdict");
    let times = gate.verdict.unit_times.iter().map(|time| {
        let cost = UnitCost {
            total_ms: ((time.build_seconds + time.test_seconds) * 1000.0).round() as u64,
            prerequisite_steps_ms: time.prerequisite_steps_ms,
            estimated_waiting_ms: time.estimated_waiting_ms,
        };
        (time.unit.as_str(), cost)
    });
    for (unit, cost) in largest_unit_costs(times) {
        eprintln!(
            "  {unit}: {} ms, of which prerequisite steps {} ms; estimated waiting {} ms",
            cost.total_ms, cost.prerequisite_steps_ms, cost.estimated_waiting_ms
        );
    }
}

fn largest_unit_costs<'a>(
    attempts: impl Iterator<Item = (&'a str, UnitCost)>,
) -> impl Iterator<Item = (&'a str, UnitCost)> {
    let mut costs = HashMap::<&str, UnitCost>::new();
    for (unit, attempt) in attempts {
        let cost = costs.entry(unit).or_default();
        cost.total_ms += attempt.total_ms;
        cost.prerequisite_steps_ms += attempt.prerequisite_steps_ms;
        cost.estimated_waiting_ms += attempt.estimated_waiting_ms;
    }
    let mut largest = [const { None }; 3];
    for (unit, cost) in costs {
        let rank = (cost.total_ms, Reverse(unit));
        if let Some(index) =
            largest.iter().position(|entry| entry.as_ref().is_none_or(|(other, _)| rank > *other))
        {
            largest[index..].rotate_right(1);
            largest[index] = Some((rank, cost));
        }
    }
    largest.into_iter().flatten().map(|((_, Reverse(unit)), cost)| (unit, cost))
}

#[derive(Default)]
struct UnitCost {
    total_ms: u64,
    prerequisite_steps_ms: u64,
    estimated_waiting_ms: u64,
}

#[cfg(test)]
#[test]
fn ranking_visits_each_attempt_once_and_combines_confirmations() {
    use std::cell::Cell;
    use std::time::Instant;

    for size in [4_usize, 32] {
        let names: Vec<_> = (0..size - 1).map(|i| format!("unit-{i:02}")).collect();
        let visits = Cell::new(0);
        let attempts = names.iter().chain(&names[..1]).enumerate().map(|(i, name)| {
            visits.set(visits.get() + 1);
            let total_ms = 10 + i as u64;
            let cost = UnitCost { total_ms, prerequisite_steps_ms: 2, estimated_waiting_ms: 1 };
            (name.as_str(), cost)
        });
        let start = Instant::now();
        let ranked: Vec<_> = largest_unit_costs(attempts.clone()).collect();
        println!("{size} attempts, {} visits, {:?}", visits.get(), start.elapsed());
        let check = |visits| (visits == size).then_some(()).ok_or("attempt visits");
        assert_eq!(check(visits.get()), Ok(()));
        assert_eq!(ranked.len(), 3);
        let (first, cost) = &ranked[0];
        assert_eq!(
            (*first, cost.total_ms, cost.prerequisite_steps_ms, cost.estimated_waiting_ms),
            ("unit-00", 19 + size as u64, 4, 2)
        );

        visits.set(0);
        attempts.clone().for_each(drop);
        assert_eq!(largest_unit_costs(attempts).count(), 3);
        assert_eq!(check(visits.get()), Err("attempt visits"));
    }
}

fn main() {
    let value = execute().unwrap_or_else(|reason| {
        let command = match std::env::args().nth(1).as_deref() {
            Some("hourly") => "scripts/hourly",
            Some("defects") => "exact-loop defects",
            _ => "scripts/gate",
        };
        serde_json::json!({"schema": 1, "passed": false,
            "failures": [{"unit": "operation", "command": command, "reason": format!("check-failed: {reason}")}]})
    });
    if value.is_null() {
        return;
    }
    if let Some(message) = value.as_str() {
        println!("{message}");
        return;
    }
    println!("{value}");
    if let Some(path) = value["record"].as_str().or_else(|| value["gate"]["record"].as_str()) {
        eprintln!("failed qualification record: {path}");
    }
    if value["passed"] != true {
        std::process::exit(value["unavailable_exit"].as_i64().map_or(1, |code| code as i32));
    }
}
