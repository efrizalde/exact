//! The same release job for one surface, a ring or a whole fleet (LLP 1265.006).
use super::{blob, encode_hex, now, Fixture, SignedUpdateMetadata, Verdict, SCHEMA, STATE};
use crate::support::Scratch;
use serde_json::{json, Value};
use std::{fs, path::Path, time::Instant};

fn write(dir: &Path, name: &str, value: &Value) {
    fs::write(dir.join(name), serde_json::to_vec(value).unwrap()).unwrap();
}

fn candidate(f: &Fixture, dir: &Path, route: &str, sequence: u64, shared: &[u8], at: u64) {
    let assets = [
        ("evolution.json", STATE),
        ("checkout.plan", shared),
        ("brand", route.as_bytes()),
    ];
    for (_, data) in assets {
        let file = dir.join("blobs").join(encode_hex(blob(data).sha256));
        if !file.exists() {
            fs::write(file, data).unwrap();
        }
    }
    let signed = f.signed_with(
        sequence,
        &f.manifest(&assets),
        |t| {
            t.issued_at = at - 2;
            t.expires_at = at + 3000;
        },
        |t| {
            t.issued_at = at - 1;
            t.expires_at = at + 3000;
        },
    );
    let head = SignedUpdateMetadata {
        root_chain: vec![],
        timestamp: Some(String::from_utf8(signed.timestamp).unwrap()),
        targets: String::from_utf8(signed.targets).unwrap(),
        manifest: String::from_utf8(signed.manifest).unwrap(),
    };
    fs::write(
        dir.join(format!("{route}-{sequence}.json")),
        serde_json::to_vec(&head).unwrap(),
    )
    .unwrap();
}

fn inputs(n: usize) -> (Scratch, Value) {
    materialize(n, [b"builtin", b"shared", b"revised"])
}

fn materialize(n: usize, plans: [&[u8]; 3]) -> (Scratch, Value) {
    let mut f = Fixture::new();
    let dir = Scratch::new(&[]);
    fs::create_dir(dir.0.join("blobs")).unwrap();
    let at = now();
    f.root.issued_at = at - 60;
    f.root.expires_at = at + 3600;
    f.envelope.target = "macos-arm64".into();
    let mut fleet = vec![];
    let mut changes = vec![];
    for i in 0..n {
        let route = format!("shop-{i}");
        f.root.domain = format!("{route}.example");
        let boot = format!("{route}-delivery.json");
        write(
            &dir.0,
            &boot,
            &json!({
                "domain": f.root.domain, "channel": f.root.channel,
                "origin": format!("https://updates.example/live/{route}.json"),
                "root_version": f.root.version,
                "root_text": String::from_utf8(f.bootstrap().root_bytes).unwrap(),
                "target": f.envelope.target, "runtime_abi": f.envelope.runtime_abi,
                "plan_format": f.envelope.plan_format, "schema_version": SCHEMA,
                "grants": f.envelope.grants, "linked_capabilities": f.envelope.linked_capabilities
            }),
        );
        for (j, payload) in plans.iter().enumerate() {
            candidate(&f, &dir.0, &route, j as u64 + 1, payload, at);
        }
        if n <= 3 {
            candidate(&f, &dir.0, &route, 4, plans[1], at);
        }
        let recovery = format!("{route}-1.json");
        let digest = |name: &str| encode_hex(blob(&fs::read(dir.0.join(name)).unwrap()).sha256);
        fleet.push(json!({"route":route,"bootstrap":boot,"recovery":recovery,
            "bootstrap_sha256":digest(&boot),"recovery_sha256":digest(&recovery)}));
        changes.push(json!({"route":route,"candidate":format!("{route}-2.json")}));
    }
    write(&dir.0, "fleet.json", &json!(fleet));
    (
        dir,
        json!({"fleet":"fleet.json","changes":changes,"exclude":[]}),
    )
}

fn run(dir: &Path, plan: &Value, expect: Option<&str>, pass: bool) -> Value {
    issue(dir, plan, expect, pass, "")
}

fn issue(dir: &Path, plan: &Value, expect: Option<&str>, pass: bool, extra: &str) -> Value {
    write(dir, "set.json", plan);
    let mode = expect.map_or("--check".to_string(), |s| format!("--publish --expect {s}"));
    let args = format!("push --set set.json --out origin {mode} {extra}")
        .split_whitespace()
        .map(String::from)
        .collect::<Vec<_>>();
    let env = exact_cli::run(&args, dir);
    assert_eq!(env.verdict == Verdict::Pass, pass, "{env:?}");
    if pass {
        assert_eq!(env.result["plan_decoding"], "pending");
        assert!(env.text.contains("Plan decoding pending"));
    }
    env.result
}

fn check(dir: &Path, plan: &Value) -> String {
    run(dir, plan, None, true)["comparison"]
        .as_str()
        .unwrap()
        .into()
}

#[test]
fn release_set_switches_together_and_preserves_in_flight_reads() {
    let (dir, mut plan) = inputs(2);
    let dir = &dir.0;
    let current = dir.join("origin/current");
    let receipt = check(dir, &plan);
    assert!(!dir.join("origin").exists());
    let mut broken = plan.clone();
    broken["changes"].as_array_mut().unwrap().pop();
    run(dir, &broken, None, false);
    broken["changes"]
        .as_array_mut()
        .unwrap()
        .push(plan["changes"][0].clone());
    run(dir, &broken, None, false);
    plan["changes"][1]["candidate"] = json!("shop-1-3.json");
    run(dir, &plan, Some(&receipt), false);
    assert!(!current.exists());
    plan["changes"][1]["candidate"] = json!("shop-1-2.json");
    run(dir, &plan, Some(&receipt), true);
    let before = fs::read_link(&current).unwrap();
    assert_eq!(run(dir, &plan, Some(&receipt), true)["state"], "unchanged");
    assert_eq!(fs::read_link(&current).unwrap(), before);
    assert_eq!(fs::read_dir(current.join("blobs")).unwrap().count(), 4);
    let old = fs::read(current.join("shop-0.json")).unwrap();
    for i in 0..2 {
        plan["changes"][i]["candidate"] = json!(format!("shop-{i}-3.json"));
    }
    let next = check(dir, &plan);
    let blob_path = dir.join("blobs").join(encode_hex(blob(b"revised").sha256));
    fs::write(&blob_path, b"invalid").unwrap();
    run(dir, &plan, Some(&next), false);
    assert_eq!(fs::read_link(&current).unwrap(), before);
    fs::write(blob_path, b"revised").unwrap();
    run(dir, &plan, Some(&next), true);
    assert_ne!(fs::read_link(&current).unwrap(), before);
    assert_ne!(fs::read(current.join("shop-0.json")).unwrap(), old);
    assert_eq!(
        fs::read(
            current
                .join("blobs")
                .join(encode_hex(blob(b"shared").sha256))
        )
        .unwrap(),
        b"shared"
    );
}

#[test]
fn disjoint_rings_can_advance_and_an_overlap_needs_new_approval() {
    let (dir, plan) = inputs(2);
    let dir = &dir.0;
    run(dir, &plan, Some(&check(dir, &plan)), true);
    let ring = |i: usize, n: usize| {
        json!({"fleet":"fleet.json","changes":[{
        "route":format!("shop-{i}"),"candidate":format!("shop-{i}-{n}.json")
    }],"exclude":[format!("shop-{}",1-i)]})
    };
    let a = check(dir, &ring(0, 3));
    let b = check(dir, &ring(1, 3));
    let rollback = check(dir, &ring(0, 4));
    run(dir, &ring(0, 3), Some(&a), true);
    run(dir, &ring(1, 3), Some(&b), true);
    run(dir, &ring(0, 4), Some(&rollback), false);
    run(dir, &ring(0, 4), Some(&check(dir, &ring(0, 4))), true);
    for (i, n) in [(0, 4), (1, 3)] {
        assert_eq!(
            fs::read(dir.join(format!("origin/current/shop-{i}.json"))).unwrap(),
            fs::read(dir.join(format!("shop-{i}-{n}.json"))).unwrap()
        );
    }
}

#[test]
#[ignore = "explicit 15,000-route local publication measurement"]
fn fifteen_thousand_signed_routes() {
    let start = Instant::now();
    let (dir, mut plan) = inputs(15_000);
    let pin = whole_fleet(&dir.0);
    let signed = start.elapsed();
    let approval = issue(&dir.0, &plan, None, true, &pin);
    let checked = start.elapsed();
    issue(&dir.0, &plan, approval["comparison"].as_str(), true, &pin);
    let published = start.elapsed();
    let public = dir.0.join("origin/current");
    assert_eq!(fs::read_dir(&public).unwrap().count(), 15_001);
    assert_eq!(fs::read_dir(public.join("blobs")).unwrap().count(), 15_002);
    for i in 0..15_000 {
        assert_eq!(
            fs::read(public.join(format!("shop-{i}.json"))).unwrap(),
            fs::read(dir.0.join(format!("shop-{i}-2.json"))).unwrap()
        );
    }
    eprintln!(
        "sign and write {signed:?}, check {:?}, publish {:?}, read back {:?}",
        checked - signed,
        published - checked,
        start.elapsed() - published
    );
    for (i, change) in plan["changes"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        change["candidate"] = json!(format!("shop-{i}-3.json"));
    }
    let second = Instant::now();
    let approval = issue(&dir.0, &plan, None, true, &pin);
    let checked = second.elapsed();
    issue(&dir.0, &plan, approval["comparison"].as_str(), true, &pin);
    let published = second.elapsed();
    assert_eq!(fs::read_dir(public.join("blobs")).unwrap().count(), 15_003);
    for i in 0..15_000 {
        assert_eq!(
            fs::read(public.join(format!("shop-{i}.json"))).unwrap(),
            fs::read(dir.0.join(format!("shop-{i}-3.json"))).unwrap()
        );
    }
    eprintln!(
        "second check {checked:?}, publish {:?}, read back {:?}",
        published - checked,
        second.elapsed() - published
    );
    let size = std::process::Command::new("du")
        .arg("-sk")
        .arg(dir.0.join("origin"))
        .output()
        .unwrap();
    eprintln!(
        "two origin snapshots KiB {}",
        String::from_utf8_lossy(&size.stdout)
            .split_whitespace()
            .next()
            .unwrap()
    );
}

#[test]
fn live_mount_refuses_busy_stale_and_migrating_replacements() {
    use exact_delivery::{host::HostSession, ActiveRelease, Error, PriorTermination};
    use std::io::Read;
    let compile = |slot: &str| {
        let source = format!("component App:\n  state {slot} = 0\n  view:\n    text {slot}\n");
        let app = Scratch::new(&[("app.contract", source.as_bytes())]);
        exact_macos::build::compile_app_plan(&app.0).unwrap().1
    };
    let builtin = compile("builtin");
    let shared = compile("shared");
    let revised = compile("revised");
    let (dir, plan) = materialize(1, [&builtin, &shared, &revised]);
    let dir = &dir.0;
    run(dir, &plan, Some(&check(dir, &plan)), true);
    let embedded = dir.join("embedded");
    fs::create_dir(&embedded).unwrap();
    fs::write(embedded.join("checkout.plan"), &builtin).unwrap();
    fs::write(embedded.join("evolution.json"), STATE).unwrap();
    let launch = |store: &str, state: &[u8]| {
        HostSession::launch_bootstrap_assets_json(
            &fs::read(dir.join("shop-0-delivery.json")).unwrap(),
            dir.join(store),
            embedded.clone(),
            &serde_json::to_vec(
                &json!({"checkout.plan":blob(&builtin),"evolution.json":blob(state)}),
            )
            .unwrap(),
            PriorTermination::Unknown,
        )
        .unwrap()
    };
    let stage = |host: &mut HostSession, path: &str| {
        let head = dir.join(path);
        let (id, missing) = host
            .stage_metadata_json(&fs::read(&head).unwrap(), now())
            .unwrap();
        for b in missing {
            let file = fs::File::open(
                head.parent()
                    .unwrap()
                    .join("blobs")
                    .join(encode_hex(b.sha256)),
            )
            .unwrap();
            host.stage_blob_reader(id, b.sha256, file).unwrap();
        }
        host.activate(id, || Some(now())).unwrap();
        id
    };
    let mut host = launch("store", STATE);
    let pinned = launch("store", STATE);
    let public = "origin/current/shop-0.json";
    let mut view = ("builtin".to_owned(), 3);
    let prepare = |generation: &exact_delivery::Generation, old: &(String, i32)| {
        let mut bytes = vec![];
        generation
            .open_asset("checkout.plan")?
            .read_to_end(&mut bytes)?;
        let plan = exact_plan::Plan::decode(&bytes).map_err(|e| Error::Envelope(e.to_string()))?;
        Ok((plan.str(plan.slots[0].name).to_owned(), old.1))
    };
    host.mark_first_pixel(0).unwrap();
    host.mark_healthy(30_100).unwrap();
    let id = stage(&mut host, public);
    assert!(host
        .adopt_live(id, &mut view, |_, _| Err(Error::BootStage))
        .is_err());
    assert_eq!(host.active_release(), ActiveRelease::Embedded);
    assert_eq!(view.0, "builtin");
    let retired = host.adopt_live(id, &mut view, prepare).unwrap();
    assert_eq!(retired.0, "builtin");
    assert_eq!(view, ("shared".to_owned(), 3));
    assert_eq!(pinned.open_asset("checkout.plan").unwrap(), builtin);
    assert_eq!(host.active_release(), ActiveRelease::Staged(id));
    host.mark_first_pixel(40_000).unwrap();
    host.mark_healthy(70_100).unwrap();
    let previous = host.boot_id().unwrap();
    let second = stage(&mut host, "shop-0-3.json");
    assert!(host.adopt_live(id, &mut view, prepare).is_err());
    let prior_slot = host.crash_marker_slot();
    let fallback = host.adopt_live(second, &mut view, prepare).unwrap();
    assert!(!prior_slot.is_armed());
    assert!(host.crash_marker_slot().is_armed());
    assert_ne!(host.boot_id(), Some(previous));
    assert_eq!(view.0, "revised");
    host.mark_first_pixel(80_000).unwrap();
    assert_eq!(
        host.report_unhealthy("render", 80_001).unwrap(),
        ActiveRelease::Staged(id)
    );
    view = fallback;
    assert_eq!(view, ("shared".to_owned(), 3));
    assert_eq!(host.open_asset("checkout.plan").unwrap(), shared);

    let mut first = launch("first", STATE);
    first.mark_first_pixel(0).unwrap();
    first.mark_healthy(30_100).unwrap();
    let first_id = stage(&mut first, public);
    let mut child = ("builtin".to_owned(), 7);
    let fallback = first.adopt_live(first_id, &mut child, prepare).unwrap();
    assert_eq!(child.0, "shared");
    assert_eq!(
        first
            .report_unhealthy("first frame refused", 31_000)
            .unwrap(),
        ActiveRelease::Embedded
    );
    child = fallback;
    assert_eq!(child, ("builtin".to_owned(), 7));
    assert_eq!(first.open_asset("checkout.plan").unwrap(), builtin);
    assert_eq!(
        launch("first", STATE).active_release(),
        ActiveRelease::Embedded
    );

    let mut ordinary = launch("cold", STATE);
    let cold_id = stage(&mut ordinary, public);
    drop(ordinary);
    let mut cold = launch("cold", STATE);
    assert_eq!(cold.active_release(), ActiveRelease::Staged(cold_id));
    assert!(matches!(
        cold.report_unhealthy("not live", 1),
        Err(Error::BootStage)
    ));

    let mut racing = launch("race", STATE);
    let mut peer = launch("race", STATE);
    racing.mark_first_pixel(0).unwrap();
    racing.mark_healthy(30_100).unwrap();
    let id = stage(&mut racing, public);
    let before = view.clone();
    assert!(racing
        .adopt_live(id, &mut view, |generation, old| {
            stage(&mut peer, "shop-0-3.json");
            prepare(generation, old)
        })
        .is_err());
    assert_eq!(view, before);
    assert_eq!(racing.active_release(), ActiveRelease::Embedded);

    let different = br#"{"collections":{},"byte_store":{"min_reader_version":1,"written_version":2},"game_save":null}"#;
    fs::write(embedded.join("evolution.json"), different).unwrap();
    let mut incompatible = launch("different", different);
    incompatible.mark_first_pixel(0).unwrap();
    incompatible.mark_healthy(30_100).unwrap();
    let id = stage(&mut incompatible, public);
    assert!(incompatible
        .adopt_live(id, &mut view, |_, _| panic!("migration attempted"))
        .is_err());
}

fn whole_fleet(dir: &Path) -> String {
    let sha = encode_hex(blob(&fs::read(dir.join("fleet.json")).unwrap()).sha256);
    format!("--fleet-sha256 {sha}")
}

#[test]
fn whole_fleet_requires_independent_pins_and_no_exclusions() {
    let (dir, plan) = inputs(2);
    let dir = &dir.0;
    let pin = whole_fleet(dir);
    let receipt = issue(dir, &plan, None, true, &pin);
    run(dir, &plan, receipt["comparison"].as_str(), false);
    let mut partial = plan.clone();
    partial["changes"].as_array_mut().unwrap().pop();
    partial["exclude"] = json!(["shop-1"]);
    issue(dir, &partial, None, false, &pin);
    let mut fleet: Value =
        serde_json::from_slice(&fs::read(dir.join("fleet.json")).unwrap()).unwrap();
    fleet[1]["bootstrap_sha256"] = json!("wrong");
    write(dir, "fleet.json", &fleet);
    issue(dir, &plan, None, false, &pin);
    issue(dir, &plan, None, false, &whole_fleet(dir));
    fleet[1]["bootstrap_sha256"] = Value::Null;
    write(dir, "fleet.json", &fleet);
    issue(dir, &plan, None, false, &whole_fleet(dir));
    assert!(!dir.join("origin/current").exists());
}

#[test]
fn all_brands_must_have_the_requested_shared_change() {
    let (dir, mut plan) = inputs(2);
    let dir = &dir.0;
    plan["shared"] = json!([{"asset":"checkout.plan","sha256":encode_hex(blob(b"shared").sha256)}]);
    let approved = check(dir, &plan);
    let mut mismatched = plan.clone();
    mismatched["changes"][1]["candidate"] = json!("shop-1-3.json");
    run(dir, &mismatched, None, false);
    run(dir, &mismatched, Some(&approved), false);
    assert!(!dir.join("origin/current").exists());
    let mut swapped = plan.clone();
    swapped["changes"][0]["candidate"] = json!("shop-1-2.json");
    run(dir, &swapped, None, false);
    let mut duplicate = plan.clone();
    duplicate["shared"] = json!([plan["shared"][0], plan["shared"][0]]);
    run(dir, &duplicate, None, false);
    run(dir, &plan, Some(&approved), true);
    let mut next = plan.clone();
    next["shared"] = json!([]);
    for i in 0..2 {
        next["changes"][i]["candidate"] = json!(format!("shop-{i}-3.json"));
    }
    run(dir, &next, Some(&check(dir, &next)), true);
    let mut back = plan.clone();
    for i in 0..2 {
        back["changes"][i]["candidate"] = json!(format!("shop-{i}-4.json"));
    }
    let back_id = check(dir, &back);
    let archived = dir.join("origin/archive").join(encode_hex(
        blob(&fs::read(dir.join("shop-1-2.json")).unwrap()).sha256,
    ));
    fs::write(archived, b"damaged skipped predecessor").unwrap();
    run(dir, &back, Some(&back_id), false);
    assert_eq!(
        fs::read(dir.join("origin/current/shop-1.json")).unwrap(),
        fs::read(dir.join("shop-1-3.json")).unwrap()
    );
}

#[test]
fn partial_archive_is_private_and_reusable_after_an_interrupted_publication() {
    let (dir, mut plan) = inputs(1);
    let dir = &dir.0;
    run(dir, &plan, Some(&check(dir, &plan)), true);
    plan["changes"][0]["candidate"] = json!("shop-0-3.json");
    let approved = check(dir, &plan);
    let origin = dir.join("origin");
    let prior = fs::read_link(origin.join("current")).unwrap();
    let head = fs::read(dir.join("shop-0-3.json")).unwrap();
    let archived = origin.join("archive").join(encode_hex(blob(&head).sha256));
    // A mismatch during the private archive install must leave the pointer alone.
    fs::write(&archived, b"partial").unwrap();
    run(dir, &plan, Some(&approved), false);
    assert_eq!(fs::read_link(origin.join("current")).unwrap(), prior);
    assert_eq!(
        fs::read(origin.join("current/shop-0.json")).unwrap(),
        fs::read(dir.join("shop-0-2.json")).unwrap()
    );

    // Restore the private state left by interruption immediately before the switch.
    fs::write(&archived, &head).unwrap();
    run(dir, &plan, Some(&approved), true);
    assert_eq!(fs::read(origin.join("current/shop-0.json")).unwrap(), head);
    assert_ne!(fs::read_link(origin.join("current")).unwrap(), prior);
}

#[test]
fn an_excluded_route_cannot_be_replaced_by_a_damaged_archive_link() {
    let (dir, plan) = inputs(2);
    let dir = &dir.0;
    run(dir, &plan, Some(&check(dir, &plan)), true);
    let partial = json!({"fleet":"fleet.json","changes":[{"route":"shop-0","candidate":"shop-0-3.json"}],"exclude":["shop-1"]});
    let approved = check(dir, &partial);
    let origin = dir.join("origin");
    let current = origin.join("current");
    let before = fs::read_link(&current).unwrap();
    let public = current.join("shop-1.json");
    let old = fs::read(&public).unwrap();
    let archived = origin.join("archive").join(encode_hex(blob(&old).sha256));
    let other = dir.join("incomplete");
    fs::write(&other, b"damaged").unwrap();
    fs::rename(other, &archived).unwrap();
    assert_eq!(fs::read(&public).unwrap(), old);
    run(dir, &partial, Some(&approved), false);
    assert_eq!(fs::read_link(&current).unwrap(), before);
    assert_eq!(fs::read(&public).unwrap(), old);
    fs::write(archived, &old).unwrap();
    run(dir, &partial, Some(&approved), true);
    assert_eq!(fs::read(&public).unwrap(), old);
}
