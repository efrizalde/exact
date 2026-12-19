//! Sign the two prepared generations at the delivery boundary (LLP 1209.002.000 D3).
#[allow(dead_code)]
#[path = "../../../delivery/tests/common/mod.rs"]
pub(super) mod common;

use common::{blob, Fixture, SCHEMA};
use exact_delivery::host::{HostSession, SignedUpdateMetadata};
use exact_delivery::{encode_hex, PriorTermination};
use exact_op::Verdict;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

pub const CHECK: &str = "exact push --check --bootstrap delivery.json --recovery prior/update.json --candidate next/manifest.json";
pub(super) const STAGE: &str = "exact push --stage --bootstrap delivery.json --recovery prior/update.json --candidate next/update.json --out stage";
const STATE: &[u8] = br#"{"collections":{},"byte_store":{"min_reader_version":1,"written_version":1},"game_save":null}"#;
const PLAN: &[u8] = b"component Hello:\n  view:\n    text \"Hello world\"\n";

#[derive(Clone)]
pub struct Pair {
    files: Vec<(String, Vec<u8>)>,
    now: u64,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

pub(super) fn linux_bootstrap(f: &mut Fixture) -> serde_json::Value {
    let now = now();
    f.root.issued_at = now - 15;
    f.root.expires_at = now + 3600;
    serde_json::json!({
        "domain": f.root.domain,
        "channel": f.root.channel,
        "origin": "https://updates.example/app",
        "root_version": f.root.version,
        "root_text": String::from_utf8(f.bootstrap().root_bytes).unwrap(),
        "target": "linux",
        "runtime_abi": 1,
        "plan_format": exact_plan::FORMAT_VERSION,
        "schema_version": SCHEMA
    })
}

impl Pair {
    fn at(
        now: u64,
        target: &str,
        recovery_seq: u64,
        sequence: u64,
        wrong_base: bool,
        state: &[u8],
    ) -> Self {
        let mut f = Fixture::new();
        f.root.issued_at = now - 15;
        f.root.expires_at = now + 3600;
        f.envelope.target = target.into();
        let bootstrap = serde_json::to_vec(&serde_json::json!({
            "domain": f.root.domain,
            "channel": f.root.channel,
            "origin": "https://updates.example/app",
            "root_version": f.root.version,
            "root_text": String::from_utf8(f.bootstrap().root_bytes).unwrap(),
            "target": target,
            "runtime_abi": f.envelope.runtime_abi,
            "plan_format": f.envelope.plan_format,
            "schema_version": SCHEMA,
            "grants": f.envelope.grants,
            "linked_capabilities": f.envelope.linked_capabilities
        }))
        .unwrap();
        let initial: &[u8] = if wrong_base {
            b"other plan"
        } else {
            b"initial plan"
        };
        Self::signed(
            &f,
            now,
            bootstrap,
            [
                (
                    recovery_seq,
                    &[("evolution.json", STATE), ("hello.plan", initial)],
                ),
                (sequence, &[("evolution.json", state), ("hello.plan", PLAN)]),
            ],
        )
    }

    pub(super) fn signed(
        f: &Fixture,
        now: u64,
        bootstrap: Vec<u8>,
        generations: [(u64, &[(&str, &[u8])]); 2],
    ) -> Self {
        let mut files = vec![("delivery.json".into(), bootstrap.clone())];
        for (dir, (seq, assets)) in ["prior", "next"].into_iter().zip(generations) {
            let then = if dir == "prior" { now - 10 } else { now };
            let signed = f.signed_with(
                seq,
                &f.manifest(assets),
                |t| {
                    t.issued_at = then - 2;
                    t.expires_at = now + 600;
                },
                |t| {
                    t.issued_at = then - 1;
                    t.expires_at = if dir == "prior" { then + 2 } else { now + 600 };
                },
            );
            files.push((format!("{dir}/manifest.json"), signed.manifest.clone()));
            let metadata = SignedUpdateMetadata {
                root_chain: vec![],
                timestamp: Some(String::from_utf8(signed.timestamp).unwrap()),
                targets: String::from_utf8(signed.targets).unwrap(),
                manifest: String::from_utf8(signed.manifest).unwrap(),
            };
            files.push((
                format!("{dir}/update.json"),
                serde_json::to_vec(&metadata).unwrap(),
            ));
            for (_, data) in assets {
                files.push((
                    format!("{dir}/blobs/{}", encode_hex(blob(data).sha256)),
                    data.to_vec(),
                ));
            }
        }
        Self { files, now }
    }

    pub fn valid() -> Self {
        Self::at(now(), "android-arm64", 1, 2, false, STATE)
    }

    pub fn inputs(&self) -> Vec<(&str, &[u8])> {
        self.files
            .iter()
            .map(|(p, b)| (p.as_str(), b.as_slice()))
            .collect()
    }
}

#[test]
fn ios_check_accepts_a_forma_length_alias_to_the_base_scale() {
    let app = include_bytes!("../../../engine/core-products/fixtures/length-alias/app.contract");
    let design = include_bytes!("../../../engine/core-products/fixtures/length-alias/app.forma");
    let files = [
        ("app.contract", app.as_slice()),
        ("app.forma", design.as_slice()),
    ];
    let (out, _) = super::run("exact check ios", &files);
    assert_eq!(out.verdict, Verdict::Pass, "{:?}", out.findings);
}

#[test]
fn the_staged_generation_opens_in_the_delivery_client() {
    assert!(exact_plan::Plan::decode(PLAN).is_err());
    for target in ["ios-arm64", "android-arm64"] {
        let pair = Pair::at(now(), target, 1, 2, false, STATE);
        let (check, _) = super::run(CHECK, &pair.inputs());
        assert_eq!(check.verdict, Verdict::Pass, "{:?}", check.findings);
        let command = format!(
            "{STAGE} --expect {}",
            check.result["comparison"].as_str().unwrap()
        );
        let (env, dir) = super::run(&command, &pair.inputs());
        assert_eq!(env.verdict, Verdict::Pass, "{:?}", env.findings);
        for receipt in [&check, &env] {
            assert_eq!(receipt.result["plan_decoding"], "pending");
            assert!(receipt.text.contains("Plan decoding pending"));
        }
        assert_eq!(env.result["state"], "staged");
        assert_eq!(env.result["release"]["sequence"], 2);
        assert_eq!(env.result["recovery"]["sequence"], 1);
        assert_eq!(env.result["target"], target);
        assert_eq!(env.artifacts.len(), 3);
        for artifact in &env.artifacts {
            let bytes = fs::read(dir.0.join(&artifact.path)).unwrap();
            assert_eq!(artifact.bytes, bytes.len() as u64);
            assert_eq!(artifact.revision, encode_hex(blob(&bytes).sha256));
        }
        let delivery = fs::read(dir.0.join("delivery.json")).unwrap();
        assert_eq!(
            env.result["bootstrap_sha256"],
            encode_hex(blob(&delivery).sha256)
        );
        let embedded = dir.0.join("embedded");
        fs::create_dir(&embedded).unwrap();
        let launch = || {
            HostSession::launch_bootstrap_assets_json(
                &delivery,
                dir.0.join("store"),
                embedded.clone(),
                b"{}",
                PriorTermination::Unknown,
            )
            .unwrap()
        };
        let mut host = launch();
        let head = fs::read(dir.0.join("stage/candidate.json")).unwrap();
        let origin = dir.0.join("static");
        let handoff =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../toolchain/expo_handoff.py");
        let prepared = std::process::Command::new("python3")
            .arg("-B")
            .arg(handoff)
            .arg("update")
            .arg(dir.0.join("stage"))
            .args(["--expect", &encode_hex(blob(&head).sha256), "--out"])
            .arg(&origin)
            .output()
            .unwrap();
        assert!(prepared.status.success(), "{:?}", prepared);
        let published = fs::read(origin.join("update.json")).unwrap();
        assert_eq!(head, published);
        let (id, blobs) = host.stage_metadata_json(&published, pair.now).unwrap();
        for b in blobs {
            let file = fs::File::open(origin.join("blobs").join(encode_hex(b.sha256))).unwrap();
            host.stage_blob_reader(id, b.sha256, file).unwrap();
        }
        host.activate(id, || Some(pair.now)).unwrap();
        drop(host);
        assert_eq!(launch().open_asset("hello.plan").unwrap(), PLAN);
        let argv = command
            .split_whitespace()
            .skip(1)
            .map(str::to_string)
            .collect::<Vec<_>>();
        let second = exact_cli::run(&argv, &dir.0);
        assert_ne!(second.verdict, Verdict::Pass);
        assert!(second.artifacts.is_empty());
        assert_eq!(fs::read(dir.0.join("stage/candidate.json")).unwrap(), head);
    }
}

#[test]
fn staging_refuses_changed_bytes_stale_recovery_and_incompatible_writes() {
    let incompatible = String::from_utf8(STATE.to_vec())
        .unwrap()
        .replace("written_version\":1", "written_version\":2");
    let pair = Pair::valid();
    let invalid = Pair::at(pair.now, "ios-arm64", 1, 2, false, incompatible.as_bytes());
    let (refused, _) = super::run(CHECK, &invalid.inputs());
    assert_ne!(refused.verdict, Verdict::Pass);
    assert!(refused.artifacts.is_empty());

    let checked = |pair: &Pair| {
        let (check, _) = super::run(CHECK, &pair.inputs());
        assert_eq!(check.verdict, Verdict::Pass, "{:?}", check.findings);
        format!(
            "{STAGE} --expect {}",
            check.result["comparison"].as_str().unwrap()
        )
    };
    let refuse_stage = |pair: &Pair, command: &str| {
        let (env, dir) = super::run(command, &pair.inputs());
        assert_ne!(env.verdict, Verdict::Pass);
        assert_ne!(env.exit_code, 4);
        assert!(env.artifacts.is_empty());
        assert!(!dir.0.join("stage").exists());
    };

    // Each signed refusal uses the digest of its own compatible preflight.
    let reversed = Pair::at(pair.now, "ios-arm64", 2, 1, false, STATE);
    refuse_stage(&reversed, &checked(&reversed));
    let expired = Pair::at(pair.now - 700, "android-arm64", 1, 2, false, STATE);
    refuse_stage(&expired, &checked(&expired));

    // Change only one input after checking the exact same bytes.
    let command = checked(&pair);
    let other = Pair::at(pair.now, "android-arm64", 1, 2, true, STATE);
    refuse_stage(&other, &command);
    for name in [
        "next/update.json",
        "prior/update.json",
        "delivery.json",
        "next/blobs/",
        "prior/blobs/",
    ] {
        let mut pair = pair.clone();
        let bytes = &mut pair
            .files
            .iter_mut()
            .rev()
            .find(|(p, _)| p.starts_with(name))
            .unwrap()
            .1;
        bytes.push(b'!');
        refuse_stage(&pair, &command);
    }
}

#[test]
fn unsigned_preflight_names_the_exact_manifest_for_the_signer() {
    let data = Pair::valid();
    let cmd = CHECK;
    let (env, dir) = super::run(cmd, &data.inputs());
    assert_eq!(env.verdict, Verdict::Pass, "{:?}", env.findings);
    assert!(env.artifacts.is_empty());
    assert_eq!(env.result["state"], "checked");
    assert!(env.result["release"].is_null());
    let bytes = fs::read(dir.0.join("next/manifest.json")).unwrap();
    assert_eq!(
        env.result["manifest_sha256"],
        encode_hex(blob(&bytes).sha256)
    );
    assert_eq!(env.result["manifest_bytes"], bytes.len() as u64);
    let other = Pair::at(data.now, "android-arm64", 1, 2, true, STATE);
    assert_ne!(
        super::run(cmd, &other.inputs()).0.result["comparison"],
        env.result["comparison"]
    );
    assert_ne!(
        super::run(&format!("{cmd} --stage --out stage"), &data.inputs())
            .0
            .verdict,
        Verdict::Pass
    );
}

#[test]
fn apple_collection_preflight_selects_the_standalone_product() {
    let source = include_bytes!("../../../apps/notes/release/app.contract").as_slice();
    let manifest = include_bytes!("../../../apps/notes/release/app.json").as_slice();
    let unsigned = include_bytes!("../../../apps/notes/fixtures/local/app.json").as_slice();
    let local = include_bytes!("../../../apps/notes/fixtures/local/app.contract").as_slice();
    let account = [("app.contract", source), ("app.json", manifest)];
    let bundled = [account[0], account[1], ("app.ibc", &b"fixture"[..])];
    let local_app = [("app.contract", local), ("app.json", unsigned)];
    for (files, reason) in [
        (
            local_app.as_slice(),
            "Ordinary Apple builds do not yet carry origin collections",
        ),
        (bundled.as_slice(), "bundled `app.ibc`"),
    ] {
        let (out, _) = super::run("exact check ios", files);
        let finding = out
            .findings
            .iter()
            .find(|d| d.message.contains(reason))
            .unwrap_or_else(|| panic!("{reason}: {:?}", out.findings));
        assert_eq!(out.verdict, Verdict::Findings);
        let range = finding.range.as_ref().unwrap();
        assert_eq!(range.file, "app.contract");
        assert!(files[0].1[range.start..].starts_with(b"collection notes"));
    }
    let (supported, _) = super::run("exact check ios", &account);
    assert_eq!(supported.verdict, Verdict::Pass, "{supported:?}");

    let (supported, local_scratch) = super::run("exact check macos", &local_app);
    assert_eq!(supported.verdict, Verdict::Pass, "{supported:?}");
    let (_, _, envelope) = exact_macos::build::compile_app_or_origin(&local_scratch.0).unwrap();
    let compiled =
        contract::compile_path_collection_mapped(&local_scratch.0.join("app.contract")).unwrap();
    assert_eq!(envelope.as_ref(), Some(&compiled.envelope));

    let (refused, account_scratch) = super::run("exact check macos", &account);
    assert_eq!(refused.verdict, Verdict::Findings, "{refused:?}");
    let finding = refused
        .findings
        .iter()
        .find(|f| f.message.contains("requires an account-capable directory"))
        .unwrap();
    let range = finding.range.as_ref().unwrap();
    assert_eq!(range.file, "app.contract");
    assert!(source[range.start..].starts_with(b"collection notes"));
    let build = exact_macos::build::compile_app_or_origin(&account_scratch.0).unwrap_err();
    assert_eq!(build, finding.message);
}

#[cfg(unix)]
#[path = "sets.rs"]
mod sets;

#[test]
fn ios_delivery_check_requires_signed_delivery_and_takes_no_origin() {
    let source = b"component App:\n  action check:\n    deliveryCheck()\n  view:\n    button \"Check\" press=check\n";
    let pair = Pair::at(now(), "ios-arm64", 1, 2, false, STATE);
    let signed = pair
        .inputs()
        .into_iter()
        .find(|f| f.0 == "delivery.json")
        .unwrap()
        .1;
    use super::run;
    let check = |app: &[u8], bootstrap: Option<&[u8]>| {
        let mut files = vec![("app.contract", app)];
        if let Some(bytes) = bootstrap {
            files.push(("delivery.json", bytes));
        }
        run("exact check ios", &files).0
    };
    let valid = check(source, Some(signed));
    assert_eq!(valid.exit_code, 0, "{:?}", valid.findings);
    for bootstrap in [None, Some(&b"{}"[..])] {
        let refused = check(source, bootstrap);
        assert_eq!(refused.exit_code, 1);
        let error = super::finding(&refused, "command.deliveryCheck").unwrap();
        assert!(error.message.contains("delivery.json"), "{error:?}");
        assert_eq!(
            super::finding_sites(&refused, "command.deliveryCheck"),
            [("app.contract", 3)]
        );
    }
    let status = b"type Update = { checkStatus: string }\ncomponent App:\n  resource update = exactDelivery() as shape Update\n  view:\n    text update.checkStatus\n";
    assert_eq!(check(status, Some(signed)).exit_code, 0);
    let refused = check(status, None);
    let error = super::finding(&refused, "resource.exactDelivery").unwrap();
    assert!(error.message.contains("delivery.json"), "{error:?}");
    let argument = String::from_utf8_lossy(source)
        .replace("deliveryCheck()", "deliveryCheck(\"https://example.com/\")");
    assert_eq!(check(argument.as_bytes(), Some(signed)).exit_code, 1);
    assert_eq!(
        run("exact check macos", &[("app.contract", source)])
            .0
            .exit_code,
        1
    );
}
