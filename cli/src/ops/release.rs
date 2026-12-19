//! Release distribution, setup, offline symbolication, and exact2 migration CLI handlers
//! (`LLP 1209.002` D1–D3, `LLP 1209.004` D1–D2, `LLP 1209.008` D1/D4).

#[path = "sets.rs"]
mod sets;
#[path = "store.rs"]
mod store;
pub use store::publish;

use super::check_admit::{self as admit, check_source_fix, source_finding};
use exact_apple_stamp::classify::{classify, ClassifyRequest, DevelopmentHost};
use exact_apple_stamp::host_manifest::{HostPackManifest, HostPartPin, HOST_MANIFEST_REL_PATH};
use exact_apple_stamp::plist::BundleOverrides;
use exact_apple_stamp::stamp::{
    assemble, ArchiveBundle, LinkModules, SignBundle, StampRequest, Tools,
};
use exact_apple_stamp::{SdkTarget, StepEvent};
use exact_apple_tool::build::module_pack;
use exact_delivery::{
    check_beta_ota_evolution, symbolicate as resolve_fault, EvolutionManifest, FaultRecord,
    SymbolArchive,
};
use exact_diag::{ids, Applicability, Diagnostic, Fix};
use exact_op::{Outcome, Request};
use exact_toolchain_api::{
    plan_host_target, DistributionProfile, HostEnvironment, ReleasePlatform, Target,
    BETA_OS_SUPPORT_POLICY, STABILITY_INVENTORY, TARGET,
};
use serde_json::json;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

// Setup must also work in the clean toolchain without launching developer tools.
fn has_macos_sdk(developer: &Path) -> bool {
    let sdk = "Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk";
    developer.join(sdk).is_dir() || developer.join("Contents/Developer").join(sdk).is_dir()
}

fn detect_host_env(target: ReleasePlatform) -> HostEnvironment {
    let has_xcode = cfg!(target_os = "macos")
        && match target {
            ReleasePlatform::Macos => {
                let selected = Path::new("/var/db/xcode_select_link");
                match std::env::var_os("DEVELOPER_DIR").filter(|dir| !dir.is_empty()) {
                    Some(dir) => has_macos_sdk(Path::new(&dir)),
                    None if selected.is_symlink() => has_macos_sdk(selected),
                    None => has_macos_sdk(Path::new("/Applications/Xcode.app")),
                }
            }
            ReleasePlatform::Ios => Path::new("/Applications/Xcode.app").exists(),
            _ => false,
        };
    let has_android_sdk = target == ReleasePlatform::Android
        && exact_toolchain_api::android_sdk::root().is_some_and(|root| {
            exact_toolchain_api::android_sdk::resolve_platform_jar(&root, true).is_ok()
        });
    let has_remote_ios_host = std::env::var_os("EXACT_REMOTE_IOS_HOST").is_some();
    HostEnvironment {
        has_xcode,
        has_android_sdk,
        has_remote_ios_host,
        game_module: false,
    }
}

fn current_target() -> Target {
    Target::parse(TARGET).unwrap_or(Target::MacArm64)
}

fn host_unavailable(refusal: exact_toolchain_api::Refusal) -> Outcome {
    Outcome::refused(vec![Diagnostic::new(
        ids::BUILD_HOST_UNAVAILABLE,
        refusal.reason,
    )
    .actual(refusal.code)
    .fix(Fix::command(
        "Check build prerequisites on this host",
        Applicability::PossiblyWrong,
        ["exact", "setup", "--check", "--json"],
    ))])
}

/// `exact setup [--check]`: verifies developer host triple and Web/iOS/Android build readiness.
pub fn setup(request: &Request) -> Outcome {
    let host = current_target();
    let mut targets = serde_json::Map::new();
    let mut lines = vec![format!("setup ({})", host.tag())];
    for (name, platform) in [
        ("web", ReleasePlatform::Web),
        ("ios", ReleasePlatform::Ios),
        ("macos", ReleasePlatform::Macos),
        ("linux", ReleasePlatform::Linux),
        ("android", ReleasePlatform::Android),
    ] {
        let row = match plan_host_target(host, platform, detect_host_env(platform)) {
            Ok(mode) => {
                let mode = json!(mode);
                let tag = mode
                    .as_str()
                    .expect("host build modes serialize as strings");
                lines.push(format!("  {name} ready ({tag})"));
                json!({ "ready": true, "mode": mode, "remedy": null })
            }
            Err(refusal) => {
                lines.push(format!("  {name} unavailable — {}", refusal.reason));
                json!({ "ready": false, "mode": null, "remedy": refusal.reason })
            }
        };
        let row = if name == "linux" && row["ready"] == true {
            use exact_linux_api::Provider::*;
            if let Err(message) = [Plain, Local, Reads]
                .into_iter()
                .try_for_each(|kind| super::linux::probe(kind).map(drop))
            {
                lines.pop();
                lines.push(format!("  linux unavailable — {message}"));
                json!({"ready":false,"mode":null,"remedy":message})
            } else {
                row
            }
        } else {
            row
        };
        targets.insert(name.to_owned(), row);
    }
    Outcome::new(
        json!({ "host": host.tag(), "check_only": request.flag("check"), "scope": "host-prerequisites", "targets": targets }),
        lines.join("\n"),
    )
}

/// Emits one structured NDJSON build-step progress event on `stderr` (`LLP 1172.010` E5, `LLP 1242` D6).
fn emit_step_event(event: &StepEvent) {
    if let Ok(line) = serde_json::to_string(event) {
        let mut err = std::io::stderr().lock();
        let _ = writeln!(err, "{line}");
        let _ = err.flush();
    }
}

/// Refusal emitted when code signing is requested on a host without Apple `/usr/bin/codesign`.
pub fn signing_unavailable(host_tag: &str) -> Diagnostic {
    Diagnostic::new(
        ids::BUILD_SIGNING_UNAVAILABLE,
        format!(
            "Apple codesign is unavailable on `{host_tag}`; pass `--unsigned` to emit an unsigned .app bundle and entitlements.plist"
        ),
    )
    .lost("No iOS app bundle was produced.")
    .fix(Fix::command(
        "Stamp an unsigned development .app bundle",
        Applicability::PossiblyWrong,
        ["exact", "build", "ios", "--unsigned"],
    ))
}

fn load_host_metadata_for_plan(
    request: &Request,
    sdk: SdkTarget,
) -> Result<(HostPackManifest, Option<HostPartPin>), String> {
    if let Some(dir) = request.string("host-pack") {
        let path = request.cwd.join(dir).join(HOST_MANIFEST_REL_PATH);
        let manifest = HostPackManifest::load_metadata_only(&path).map_err(|e| e.to_string())?;
        return Ok((manifest, None));
    }
    if let Some(root) = std::env::var_os("EXACT_TOOLCHAIN_ROOT").map(PathBuf::from) {
        let core = exact_toolchain::manifest(&root).map_err(|e| e.to_string())?;
        let part_name = sdk.part_name();
        let pin = core.parts.get(part_name).map(|p| HostPartPin {
            part: part_name.into(),
            sha256: p.sha256.clone(),
            archive_bytes: p.archive_bytes,
        });
        let embedded = root.join(format!("share/host-manifests/{part_name}.json"));
        if embedded.is_file() {
            let m = HostPackManifest::load_metadata_only(&embedded).map_err(|e| e.to_string())?;
            return Ok((m, pin));
        }
        if let (Some(cache), Some(part)) = (root.parent(), core.parts.get(part_name)) {
            let cached = cache.join(&part.sha256).join(HOST_MANIFEST_REL_PATH);
            if cached.is_file() {
                let m = HostPackManifest::load_metadata_only(&cached).map_err(|e| e.to_string())?;
                return Ok((m, pin));
            }
        }
        return Ok((HostPackManifest::default_for(sdk), pin));
    }
    Ok((HostPackManifest::default_for(sdk), None))
}

fn resolve_host_pack_for_stamp(
    request: &Request,
    sdk: SdkTarget,
) -> Result<(PathBuf, Option<String>, Option<HostPartPin>), String> {
    if let Some(dir) = request.string("host-pack") {
        let core_commit = std::env::var_os("EXACT_TOOLCHAIN_ROOT")
            .map(PathBuf::from)
            .map(|root| exact_toolchain::manifest(&root).map(|m| m.commit))
            .transpose()
            .map_err(|e| e.to_string())?;
        return Ok((request.cwd.join(dir), core_commit, None));
    }
    let Some(root) = std::env::var_os("EXACT_TOOLCHAIN_ROOT").map(PathBuf::from) else {
        return Err(
            "no `--host-pack <dir>` supplied and no packed toolchain in `EXACT_TOOLCHAIN_ROOT`"
                .into(),
        );
    };
    let core = exact_toolchain::manifest(&root).map_err(|e| e.to_string())?;
    let usage = match sdk {
        SdkTarget::Device => exact_toolchain::Use::IosDeviceStamp,
        SdkTarget::Simulator => exact_toolchain::Use::IosSimStamp,
    };
    let part_name = sdk.part_name();
    let pin = core.parts.get(part_name).map(|p| HostPartPin {
        part: part_name.into(),
        sha256: p.sha256.clone(),
        archive_bytes: p.archive_bytes,
    });
    emit_step_event(&StepEvent::start("fetch-host"));
    let t = Instant::now();
    let installed = exact_toolchain::install_core_parts(&root, &core, usage, &request.cwd)
        .map_err(|e| e.to_string())?;
    let entry = installed
        .get(part_name)
        .ok_or_else(|| format!("toolchain did not install `{part_name}`"))?;
    let status = if entry.fetched_bytes > 0 {
        "rebuilt"
    } else {
        "reused"
    };
    emit_step_event(&StepEvent::done(
        "fetch-host",
        status,
        t.elapsed().as_millis() as u64,
    ));
    Ok((entry.directory.clone(), Some(core.commit), pin))
}

fn build_ios(request: &Request, profile: DistributionProfile, release: bool) -> Outcome {
    let sdk = match SdkTarget::parse(request.string("sdk").unwrap_or("device")) {
        Ok(s) => s,
        Err(e) => {
            return Outcome::refused(vec![Diagnostic::new(ids::BUILD_STAMP_REFUSED, e.message)
                .lost("No iOS build plan or bundle was produced.")
                .fix(Fix::command(
                    "Use --sdk device or --sdk simulator",
                    Applicability::None,
                    ["exact", "help", "build"],
                ))]);
        }
    };
    let unsigned = request.flag("unsigned");
    let allow_unpinned = request.flag("allow-unpinned-host-pack");
    let host_target = current_target();
    let env = detect_host_env(ReleasePlatform::Ios);

    let dev_pack = match (!release)
        .then(|| load_host_metadata_for_plan(request, sdk))
        .transpose()
    {
        Ok(v) => v,
        Err(e) => {
            return Outcome::refused(vec![Diagnostic::new(ids::BUILD_STAMP_REFUSED, e)
                .lost("No iOS build plan or bundle was produced.")
                .fix(Fix::command(
                    "Inspect host pack manifest or omit --host-pack",
                    Applicability::None,
                    ["exact", "help", "build"],
                ))]);
        }
    };

    let classification = match classify(&ClassifyRequest {
        app_dir: &request.cwd,
        overrides: BundleOverrides {
            bundle_id: request.string("bundle-id"),
            version: request.string("version"),
            build_number: request.string("build-number"),
        },
        sdk,
        host_target,
        host_env: env,
        development_host: dev_pack.as_ref().map(|(manifest, pin)| DevelopmentHost {
            manifest,
            part_pin: pin.as_ref(),
        }),
    }) {
        Ok(c) => c,
        Err(e) if e.code == "stamp.compile-failed" => return source_finding("ios", e.message),
        Err(e) => {
            return Outcome::refused(vec![Diagnostic::new(ids::BUILD_STAMP_REFUSED, e.message)
                .lost("No iOS build plan or bundle was produced.")
                .fix(Fix::command(
                    "Inspect app.contract and app.json",
                    Applicability::None,
                    ["exact", "build", "ios", "--plan", "--json"],
                ))]);
        }
    };

    let module_link = classification.module_link
        && matches!(
            profile,
            DistributionProfile::AppDrop | DistributionProfile::Direct
        );
    let archive = sdk == SdkTarget::Device && profile == DistributionProfile::AppDrop;
    if release || request.flag("plan") {
        let flavor = classification.flavor;
        let mut summary = if module_link {
            format!("build ios --plan ({}): link local Swift providers with the installed module SDK and Xcode",sdk.as_str())
        } else if let Some(host) = classification
            .host
            .as_ref()
            .filter(|_| classification.stampable)
        {
            format!(
                "build ios --plan ({}, {}): stampable onto {}",
                flavor.as_str(),
                sdk.as_str(),
                host.host_id
            )
        } else {
            format!(
                "build ios --plan ({}, {}): native binary required ({} blocker(s))",
                flavor.as_str(),
                sdk.as_str(),
                classification.native_reasons.len()
            )
        };
        for reason in &classification.native_reasons {
            if reason.kind == "svg_bake_refused"
                && reason.detail.contains(exact_vector::lower::SERIES_HINT)
            {
                summary.push('\n');
                summary.push_str(&reason.detail);
            }
        }
        return Outcome::new(
            json!({
                "target": "ios",
                "release": release,
                "flavor": flavor.as_str(),
                "sdk": sdk.as_str(),
                "profile": profile.as_str(),
                "build_mode": classification.build_mode,
                "permits_native_code_ota": profile.permits_native_code_ota(),
                "distributable": false,
                "stampable": classification.stampable,
                "module_link": module_link,
                "plan_digest": classification.plan_digest,
                "host": classification.host,
                "native_reasons": classification.native_reasons,
                "grants": classification.grants,
                "entitlements": classification.entitlements,
                "privacy_manifest": classification.privacy_manifest,
                "symbol_archive": classification.symbol_archive,
            }),
            summary,
        );
    }

    if !classification.stampable && !module_link {
        let detail = classification
            .native_reasons
            .iter()
            .map(|r| format!("{}: {}", r.kind, r.detail))
            .collect::<Vec<_>>()
            .join("; ");
        return Outcome::refused(vec![Diagnostic::new(
            ids::BUILD_STAMP_REFUSED,
            format!("app is not stampable onto prebuilt iOS development host: {detail}"),
        )
        .lost("No iOS development bundle was stamped.")
        .fix(Fix::command(
            "Inspect structured blockers with --plan --json",
            Applicability::None,
            ["exact", "build", "ios", "--plan", "--json"],
        ))]);
    }

    if (module_link || archive) && !cfg!(target_os = "macos") {
        return Outcome::refused(vec![Diagnostic::new(
            ids::BUILD_HOST_UNAVAILABLE,
            "Local Swift modules and AppDrop device archives require macOS with Xcode.",
        )]);
    }

    if !unsigned && !cfg!(target_os = "macos") {
        return Outcome::refused(vec![signing_unavailable(host_target.tag())]);
    }

    let (host_pack_dir, expected_commit, resolved_pin) =
        match resolve_host_pack_for_stamp(request, sdk) {
            Ok(v) => v,
            Err(e) => {
                return Outcome::refused(vec![Diagnostic::new(ids::BUILD_STAMP_REFUSED, e)
                    .lost("No iOS development bundle was stamped.")
                    .fix(Fix::command(
                        "Supply --host-pack <dir> or run from a packed toolchain",
                        Applicability::None,
                        ["exact", "help", "build"],
                    ))]);
            }
        };

    let out_dir = request
        .string("out")
        .map(|p| request.cwd.join(p))
        .unwrap_or_else(|| {
            request
                .cwd
                .join(format!(".exact/build/ios/{}", sdk.as_str()))
        });

    let sign = |bundle: &Path, entitlements: &Path| {
        if module_link {
            exact_apple_tool::build::native_views::sign_frameworks(bundle, "-", false)
                .map_err(|e| exact_apple_stamp::StampError::new("stamp.signing", e))?;
        }
        let mut signer = std::process::Command::new("/usr/bin/codesign");
        signer.args(["--force", "--sign", "-"]);
        // Simulator reads entitlements from the linker sections. Signing with
        // the device entitlement file can make the installed app unlaunchable.
        if sdk == SdkTarget::Device {
            signer.arg("--entitlements").arg(entitlements);
        }
        let status = signer
            .arg(bundle)
            .status()
            .map_err(|e| exact_apple_stamp::StampError::new("stamp.signing", e.to_string()))?;
        if !status.success() {
            return Err(exact_apple_stamp::StampError::new(
                "stamp.signing",
                format!("codesign exited with {status}"),
            ));
        }
        Ok(())
    };
    let stamped = match assemble(
        &StampRequest {
            app_dir: &request.cwd,
            host_pack_dir: &host_pack_dir,
            out_dir: &out_dir,
            sdk,
            host_target,
            host_env: env,
            expected_commit: expected_commit.as_deref(),
            allow_unpinned_host_pack: allow_unpinned,
            bundle_id_override: request.string("bundle-id"),
            version_override: request.string("version"),
            build_number_override: request.string("build-number"),
            part_pin: resolved_pin.as_ref(),
        },
        |ev| emit_step_event(&ev),
        Tools {
            link: module_link.then_some(&module_pack::link as &LinkModules),
            sign: (!unsigned).then_some(&sign as &SignBundle),
            archive: archive.then_some(&module_pack::archive as &ArchiveBundle),
        },
    ) {
        Err(e) if e.code == "stamp.signing" => {
            return Outcome::refused(vec![Diagnostic::new(
                ids::BUILD_SIGNING_UNAVAILABLE,
                e.to_string(),
            )
            .lost("The build was not published.")
            .fix(Fix::command(
                "Stamp an unsigned development bundle",
                Applicability::PossiblyWrong,
                ["exact", "build", "ios", "--unsigned"],
            ))])
        }
        Ok(res) => res,
        Err(e) => {
            return Outcome::refused(vec![Diagnostic::new(
                ids::BUILD_STAMP_REFUSED,
                e.to_string(),
            )
            .lost("No iOS development bundle was stamped.")
            .fix(Fix::command(
                "Inspect host pack and app plan with --plan --json",
                Applicability::None,
                ["exact", "build", "ios", "--plan", "--json"],
            ))]);
        }
    };

    Outcome::new(
        json!({
            "target": "ios",
            "release": false,
            "flavor": "development",
            "sdk": sdk.as_str(),
            "profile": profile.as_str(),
            "build_mode": if module_link {"local-xcode"}else{"local-stamp"},
            "permits_native_code_ota": profile.permits_native_code_ota(),
            "distributable": false,
            "stampable": stamped.classification.stampable,
            "module_link": module_link,
            "ipa": stamped.product.ipa,
            "plan_digest": stamped.classification.plan_digest,
            "host": stamped.classification.host,
            "native_reasons": [],
            "grants": stamped.classification.grants,
            "entitlements": stamped.classification.entitlements,
            "privacy_manifest": stamped.classification.privacy_manifest,
            "symbol_archive": stamped.classification.symbol_archive,
            "signed": stamped.product.signed,
            "unpinned_host_pack": stamped.product.unpinned_host_pack,
            "bundle": stamped.bundle_path.display().to_string(),
            "entitlements_path": stamped.entitlements_path.display().to_string(),
            "cohort_path": stamped.cohort_path.display().to_string(),
            "product_path": stamped.product_path.display().to_string(),
            "build_record_path": stamped.build_record_path.display().to_string(),
            "steps": stamped.build_record.steps,
        }),
        format!(
            "build ios ({}, {}): {} {}",
            sdk.as_str(),
            if stamped.product.signed {
                "signed"
            } else {
                "unsigned"
            },
            if module_link { "linked" } else { "stamped" },
            stamped
                .product
                .ipa
                .as_ref()
                .unwrap_or(&stamped.bundle_path)
                .display()
        ),
    )
}

fn profile_refusal(raw: &str, refusal: exact_toolchain_api::Refusal) -> Outcome {
    let finding = Diagnostic::new(ids::CLI_ARGUMENT_MALFORMED, refusal.reason).actual(raw);
    Outcome::refused(vec![finding])
}

/// `exact build [host] [--release] [--plan] [--unsigned] ...`: classifies or builds a target artifact.
pub fn build(request: &Request) -> Outcome {
    let Some(warning) = super::check::build_grant_warning(request) else {
        return build_target(request);
    };
    if request.flag("strict") {
        return Outcome::refused(vec![warning]);
    }
    let mut outcome = build_target(request);
    outcome.findings.push(warning);
    outcome
}

fn build_target(request: &Request) -> Outcome {
    let host_str = request.host.as_deref().unwrap_or("web");
    let platform = match host_str {
        "web" => ReleasePlatform::Web,
        "ios" => ReleasePlatform::Ios,
        "android" => ReleasePlatform::Android,
        "macos" => ReleasePlatform::Macos,
        "windows" => ReleasePlatform::Windows,
        "linux" => return super::linux::build(request),
        other => {
            return Outcome::refused(vec![Diagnostic::new(
                ids::CLI_HOST_UNSUPPORTED,
                format!("unsupported build target `{other}`"),
            )]);
        }
    };
    let profile_raw = request.string("profile").unwrap_or("direct");
    let profile = match DistributionProfile::parse(profile_raw) {
        Ok(p) => p,
        Err(refusal) => return profile_refusal(profile_raw, refusal),
    };
    let release = request.flag("release");
    let dmg = request.flag("dmg");
    let sign_identity = request
        .string("sign-identity")
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if (dmg
        || request.string("sign-identity").is_some()
        || request.string("notary-profile").is_some()
        || request.flag("export-host-pack"))
        && platform != ReleasePlatform::Macos
    {
        return Outcome::refused(vec![Diagnostic::new(
            ids::CLI_HOST_UNSUPPORTED,
            "`--dmg`, `--notary-profile`, `--export-host-pack` and `--sign-identity` require host `macos`",
        )
        .lost("No build was started.")
        .expected("`exact build macos --release [--dmg] [--sign-identity <identity>]`")]);
    }
    if request.string("store-input").is_some() || request.string("expect").is_some() {
        return store::export(request, platform, profile);
    }
    if platform == ReleasePlatform::Web {
        return build_web(request, profile, release);
    }
    if platform == ReleasePlatform::Macos {
        return build_macos(request, profile, release, dmg, sign_identity);
    }
    if platform == ReleasePlatform::Windows {
        return usage("No Windows packager is available in this toolchain.");
    }
    build_mobile(request, platform, profile, release)
}

fn usage(message: impl Into<String>) -> Outcome {
    Outcome::refused(vec![Diagnostic::new(ids::CLI_UNEXPECTED_ARGUMENT, message)
        .lost("No build was started.")
        .fix(Fix::command(
            "Inspect build options",
            Applicability::None,
            ["exact", "help", "build"],
        ))])
}

fn build_mobile(
    request: &Request,
    platform: ReleasePlatform,
    profile: DistributionProfile,
    release: bool,
) -> Outcome {
    let ios = platform == ReleasePlatform::Ios;
    let app_drop = profile == DistributionProfile::AppDrop
        && (!ios
            || SdkTarget::parse(request.string("sdk").unwrap_or("device")).ok()
                == Some(SdkTarget::Device));
    if (ios && profile == DistributionProfile::Play)
        || (!ios && profile == DistributionProfile::AppStore)
        || (!release && profile != DistributionProfile::Direct && !app_drop)
    {
        return usage("Use app-store for an iOS release, play for an Android release, direct for development, or app-drop for device IPAs and Android APKs.");
    }
    if ios && release && request.string("sdk").is_some_and(|sdk| sdk != "device") {
        return usage("An iOS release requires --sdk device.");
    }
    if !ios
        && (request.flag("unsigned")
            || request.flag("allow-unpinned-host-pack")
            || ["host-pack", "sdk", "bundle-id", "version", "build-number"]
                .iter()
                .any(|arg| request.string(arg).is_some()))
    {
        return usage("Android plans do not accept Apple SDK, stamp or bundle options.");
    }
    if ios && !release {
        return build_ios(request, profile, false);
    }
    if !ios && !request.flag("plan") && !request.cwd.join("app.contract").is_file() {
        if let Err(e) = plan_host_target(current_target(), platform, detect_host_env(platform)) {
            return host_unavailable(e);
        }
    }
    let check = super::check::check_source(request, "app.contract", false, None);
    if exact_op::Verdict::of(&check.findings, request.flag("strict")) != exact_op::Verdict::Pass {
        return Outcome::refused(check.findings);
    }
    let mut outcome = if ios {
        build_ios(request, profile, true)
    } else {
        if let Err(message) = contract::Manifest::read(&request.cwd) {
            return source_finding("android", message);
        }
        Outcome::new(
            json!({
                "target":"android","profile":profile.as_str(),"release":release,
                "permits_native_code_ota":profile.permits_native_code_ota(),
                "distributable":false, "privacy_manifest":null, "symbol_archive":null,
            }),
            String::new(),
        )
    };
    if !outcome.findings.is_empty() {
        return outcome;
    }
    let (format, missing) = match (platform, profile) {
        (ReleasePlatform::Ios, DistributionProfile::AppStore) => (
            "ipa",
            "Supply a prepared device archive with --store-input and its approved digest with --expect.",
        ),
        (ReleasePlatform::Ios, DistributionProfile::AppDrop) => (
            "ipa",
            "An iOS release requires a per-app catalogue link. Check preview support with exact build ios --profile app-drop --plan --json. If a native binary is required, follow the ios-payload and appdrop steps in toolchain/guides/store.md on a Mac.",
        ),
        (ReleasePlatform::Ios, _) => (
            "ipa",
            "Building an iOS release from source for this profile requires a per-app catalogue link.",
        ),
        (_, DistributionProfile::Play) => (
            "aab",
            "Supply a Play module with --store-input and --expect.",
        ),
        _ => ("apk", "The Android APK packager is unavailable."),
    };
    let host = request.host.unwrap();
    let local_apk = !ios && (profile == DistributionProfile::Direct || app_drop);
    let mut blockers = Vec::new();
    if !local_apk {
        blockers.push(missing.to_owned());
    } else if std::env::var_os("EXACT_TOOLCHAIN_ROOT").is_some() {
        if request.flag("plan") {
            if let Err(message) = installed_builder(request, exact_toolchain::Use::AndroidBuild) {
                blockers.push(message);
            }
        }
    } else if !android_builder_root()
        .join("android/hybrid/build.sh")
        .is_file()
    {
        blockers.push("The Android builder is missing from this toolchain.".to_owned());
    }
    let mode = match plan_host_target(current_target(), platform, detect_host_env(platform)) {
        Ok(mode) => Some(mode),
        Err(e) => {
            blockers.push(e.reason);
            None
        }
    };
    if local_apk && blockers.is_empty() {
        if !request.flag("plan") {
            return build_android(request, release, profile, json!(mode), check.findings)
                .unwrap_or_else(|message| {
                    Outcome::refused(vec![Diagnostic::new(
                        ids::BUILD_PRODUCER_UNAVAILABLE,
                        message,
                    )
                    .lost("No new Android APK was published.")])
                });
        }
        outcome.text = "Android local APK builder detected. Signing uses a test key.".into();
        outcome.result["state"] = json!("prepared");
        outcome.result["format"] = json!("apk");
        outcome.result["build_mode"] = json!(mode);
        outcome.result["blockers"] = json!([]);
        outcome.findings = check.findings;
        return outcome;
    }
    let missing = &blockers[0];
    if !request.flag("plan") {
        let mut fix = vec!["exact", "build", host, "--plan", "--json"];
        if release {
            fix.extend(["--release", "--profile", profile.as_str()]);
        }
        let id = if ios && profile != DistributionProfile::AppStore {
            ids::BUILD_RELEASE_REQUIRES_CATALOGUE_LINK
        } else {
            ids::BUILD_PRODUCER_UNAVAILABLE
        };
        return Outcome::refused(vec![Diagnostic::new(id, missing.clone())
            .lost("No package or symbol archive was produced.")
            .fix(Fix::command(
                "Inspect the build plan",
                Applicability::None,
                fix,
            ))]);
    }
    outcome.text = format!(
        "build {host} --plan ({}, {format}): blocked. {}",
        profile.as_str(),
        blockers.join(" ")
    );
    outcome.result["state"] = json!("blocked");
    outcome.result["format"] = json!(format);
    outcome.result["blockers"] = json!(blockers);
    outcome.result["build_mode"] = json!(mode);
    outcome.findings = check.findings;
    outcome
}

// A plan only inspects the pin. The actual build resolves it against the
// origin and cache chosen by the bootstrap, before starting any host tools.
fn installed_builder(
    request: &Request,
    usage: exact_toolchain::Use,
) -> Result<Option<PathBuf>, String> {
    let Some(root) = std::env::var_os("EXACT_TOOLCHAIN_ROOT").map(PathBuf::from) else {
        return Ok(None);
    };
    let core = exact_toolchain::manifest(&root).map_err(|e| e.to_string())?;
    let [name] = exact_toolchain::parts_for(usage) else {
        return Err("Expected a single native builder part.".into());
    };
    let name = *name;
    if !core.parts.contains_key(name) {
        if usage == exact_toolchain::Use::AndroidBuild
            && root.join("android/hybrid/build.sh").is_file()
        {
            return Ok(Some(root));
        }
        return Err(format!(
            "This toolchain omits {name}. Select a toolchain release that includes {name}."
        ));
    }
    if request.flag("plan") {
        return Ok(None);
    }
    let mut installed = exact_toolchain::install_core_parts(&root, &core, usage, &request.cwd)
        .map_err(|e| e.to_string())?;
    installed
        .remove(name)
        .map(|part| Some(part.directory))
        .ok_or_else(|| format!("No installed {name} for this toolchain."))
}

fn android_builder_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn build_android(
    request: &Request,
    release: bool,
    profile: DistributionProfile,
    mode: serde_json::Value,
    findings: Vec<Diagnostic>,
) -> Result<Outcome, String> {
    let app = &request.cwd;
    if !app.join("app.contract").is_file() {
        return Err("Run exact build android in an app directory with app.contract.".into());
    }
    let root = installed_builder(request, exact_toolchain::Use::AndroidBuild)?
        .unwrap_or_else(android_builder_root);
    let builder = root.join("android/hybrid/build.sh");
    if !builder.is_file() {
        return Err("This toolchain has no Android builder. Use a source toolchain with android/hybrid/build.sh and the Android SDK.".into());
    }
    let out = app.join(request.string("out").unwrap_or(".exact/build/android"));
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let staged = tempfile::Builder::new()
        .prefix(".exact-apk-")
        .tempdir_in(&out)
        .map_err(|e| e.to_string())?;
    let apk = staged.path().join("app.apk");
    let built = std::process::Command::new("sh")
        .current_dir(&root)
        .arg(&builder)
        .arg(app)
        .arg("--out")
        .arg(&apk)
        .args([
            "--profile",
            if release { "release" } else { "host-dev" },
            "--core",
        ])
        .output()
        .map_err(|e| format!("Cannot start the Android builder: {e}"))?;
    if !built.status.success() {
        let diagnostic = String::from_utf8_lossy(&built.stderr);
        let lines = diagnostic.lines().rev().take(18).collect::<Vec<_>>();
        return Err(format!(
            "Android build failed ({}).\n{}",
            built.status,
            lines.into_iter().rev().collect::<Vec<_>>().join("\n")
        ));
    }
    let bytes = std::fs::read(&apk).map_err(|e| format!("No verified Android APK: {e}"))?;
    if !bytes.starts_with(b"PK\x03\x04") {
        return Err("The Android builder did not return a packaged APK.".into());
    }
    let dest = out.join("app.apk");
    std::fs::rename(&apk, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let mut result = Outcome::new(
        json!({
            "target": "android", "release": release, "profile": profile.as_str(),
            "build_mode": mode, "bundle": dest, "signing": "local-test",
            "permits_native_code_ota": profile.permits_native_code_ota(),
            "privacy_manifest": null, "symbol_archive": null,
        }),
        format!(
            "Android APK for local testing (test key): {}",
            dest.display()
        ),
    );
    result.findings = findings;
    result.artifacts.push(exact_op::Artifact {
        path: dest.display().to_string(),
        revision: exact_toolchain::digest(&bytes),
        bytes: bytes.len() as u64,
    });
    Ok(result)
}

fn publish_web(options: &exact_static_web::Build, toolchain: &str) -> exact_op::Envelope {
    let recording = exact_static_web::build_record::Recording {
        toolchain,
        previous: None,
    };
    // The bundle command reports artifact revisions, never compressed sizes.
    exact_static_web::build_recorded_with_measure(
        options,
        Some(&recording),
        exact_static_web::Measure::RawOnly,
    )
}

fn build_web(request: &Request, profile: DistributionProfile, release: bool) -> Outcome {
    let mode = match plan_host_target(
        current_target(),
        ReleasePlatform::Web,
        HostEnvironment::default(),
    ) {
        Ok(m) => m,
        Err(e) => {
            return host_unavailable(e);
        }
    };
    let flavor = if release { "release" } else { "development" };
    let mut result = json!({
        "target": "web",
        "release": release,
        "flavor": flavor,
        "sdk": null,
        "profile": profile.as_str(),
        "build_mode": mode,
        "permits_native_code_ota": profile.permits_native_code_ota(),
        "privacy_manifest": null,
        "symbol_archive": null,
        "bundle": null,
    });
    let profile = profile.as_str();
    if request.flag("plan") {
        return Outcome::new(result, format!("build web ({profile}, plan): ok"));
    }
    let out_dir = request
        .string("out")
        .map(|p| request.cwd.join(p))
        .unwrap_or_else(|| request.cwd.join(".exact/build/web"));
    let revision = match crate::build_why::revision() {
        Ok(r) => r,
        Err(message) => {
            return Outcome::refused(vec![
                Diagnostic::new(ids::CLI_INTERNAL, message).lost("No web site was published.")
            ]);
        }
    };
    let options = exact_static_web::Build {
        app: request.cwd.clone(),
        out: out_dir,
        development: !release,
        fragment: None,
    };
    let envelope = publish_web(&options, &revision);
    if envelope.verdict != exact_op::Verdict::Pass {
        return Outcome::refused(envelope.findings);
    }
    result["bundle"] = json!(options.out.display().to_string());
    let mut outcome = Outcome::new(
        result,
        format!("build web ({profile}, {flavor}): {}", envelope.text),
    );
    outcome.artifacts = envelope.artifacts;
    outcome.findings = envelope.findings;
    outcome
}

fn macos_build_refusal(cwd: &Path, failure: exact_macos::build::PresentationFailure) -> Outcome {
    let ctx = admit::AdmissionContext {
        plan: &failure.plan,
        map: &failure.map,
        cwd,
        host: "macos",
    };
    let mut out = Outcome::default();
    for r in failure.refusals {
        let ranges = admit::refusal_ranges(&ctx, r.key.as_deref(), &r.sites);
        let finding = admit::host_finding(r.message, r.key, r.guidance, ranges);
        out.findings.push(finding.fix(check_source_fix("macos")));
    }
    out
}

fn build_macos(
    request: &Request,
    profile: DistributionProfile,
    release: bool,
    dmg: bool,
    sign_identity: Option<&str>,
) -> Outcome {
    let plan_only = request.flag("plan");
    let unsigned = request.flag("unsigned");
    let notary_profile = request.string("notary-profile").map(str::trim);
    let host_pack = request.string("host-pack").map(|dir| request.cwd.join(dir));
    let export_host_pack = request.flag("export-host-pack");
    let malformed = |reason: &str| {
        Outcome::refused(vec![Diagnostic::new(ids::CLI_ARGUMENT_MALFORMED, reason)
            .lost("No macOS release was published.")
            .expected("exact build macos --release [--dmg] [--sign-identity <identity> [--notary-profile <profile>]]")])
    };
    if (dmg || sign_identity.is_some() || notary_profile.is_some()) && !release {
        return malformed("packaging and signing require --release on macOS");
    }
    if request.flag("allow-unpinned-host-pack") || (host_pack.is_some() && export_host_pack) {
        return malformed("choose either --export-host-pack or a matching --host-pack for macOS");
    }
    if (sign_identity.is_some() && unsigned)
        || (request.string("sign-identity").is_some() && matches!(sign_identity, None | Some("-")))
    {
        return malformed("specify a signing identity without --unsigned, or omit --sign-identity for ad hoc signing");
    }
    if notary_profile.is_some()
        && (notary_profile == Some("") || sign_identity.is_none() || profile.as_str() != "direct")
    {
        return malformed(
            "notarization requires --profile direct, --sign-identity and a named Keychain profile",
        );
    }
    let host_target = current_target();
    let env = detect_host_env(ReleasePlatform::Macos);
    let mode = match plan_host_target(host_target, ReleasePlatform::Macos, env) {
        Ok(m) => Some(m),
        Err(_) if plan_only => None,
        Err(e) => {
            return host_unavailable(e);
        }
    };
    let flavor = if release { "release" } else { "development" };
    let builder = if export_host_pack && std::env::var_os("EXACT_TOOLCHAIN_ROOT").is_some() {
        Err("Export a macOS host pack from the source build of this CLI.".into())
    } else if host_pack.is_some() || export_host_pack {
        Ok(host_pack)
    } else {
        installed_builder(request, exact_toolchain::Use::MacosBuild)
            .map(|root| root.map(|dir| dir.join("macos")))
    };
    if plan_only {
        let blockers = builder.err().into_iter().collect::<Vec<_>>();
        let state = if blockers.is_empty() {
            "prepared"
        } else {
            "blocked"
        };
        return Outcome::new(
            json!({
                "target": "macos",
                "release": release,
                "flavor": flavor,
                "sdk": null,
                "profile": profile.as_str(),
                "build_mode": mode,
                "permits_native_code_ota": profile.permits_native_code_ota(),
                "distributable": false,
                "notarized": false,
                "state": state,
                "blockers": blockers,
                "macos_host_pack": null,
                "privacy_manifest": null,
                "symbol_archive": null,
                "dsym_archive": null,
                "dmg": null,
                "dmg_bytes": null,
                "hardened_runtime": sign_identity.is_some(),
                "signed": null,
                "bundle": null,
            }),
            format!(
                "build macos ({}, plan): {state} {}",
                profile.as_str(),
                blockers.join(" ")
            )
            .trim_end()
            .to_owned(),
        );
    }
    if !unsigned && !cfg!(target_os = "macos") {
        return Outcome::refused(vec![signing_unavailable(host_target.tag())]);
    }
    let out_dir = request.string("out").map(|p| request.cwd.join(p));
    let options = exact_macos::MacosBuildOptions {
        release,
        unsigned,
        out_dir: out_dir.clone(),
        bundle_id_override: request.string("bundle-id").map(str::to_owned),
        version_override: request.string("version").map(str::to_owned),
        build_number_override: request.string("build-number").map(str::to_owned),
        signing_identity: sign_identity.map(str::to_owned),
    };
    let host_pack = match builder {
        Ok(pack) => pack,
        Err(message) => {
            return Outcome::refused(vec![Diagnostic::new(
                ids::BUILD_PRODUCER_UNAVAILABLE,
                message,
            )])
        }
    };
    let artifacts = exact_macos::package::ReleaseOptions {
        dmg,
        notary_profile,
        host_pack: host_pack.as_deref(),
        export_host_pack,
    };
    let (product, packaged) =
        match exact_macos::build::build_artifacts(&request.cwd, &options, &artifacts) {
            Ok(p) => p,
            Err(exact_macos::build::BuildError::Admission(reason)) => {
                return source_finding("macos", reason);
            }
            Err(exact_macos::build::BuildError::Presentation(failure)) => {
                return macos_build_refusal(&request.cwd, *failure);
            }
            Err(exact_macos::build::BuildError::Tool(e)) => {
                let id = if e.starts_with(exact_macos::build::HOST_PACK_ERROR) {
                    ids::BUILD_PRODUCER_UNAVAILABLE
                } else {
                    ids::CLI_INTERNAL
                };
                return Outcome::refused(vec![
                    Diagnostic::new(id, e).lost("The macOS build did not complete.")
                ]);
            }
        };
    let pack = if export_host_pack {
        product.bundle.parent().map(|d| d.join("MacHostPack"))
    } else {
        host_pack
    };
    let dsym_path = product
        .dsym_archive
        .as_ref()
        .map(|p| p.display().to_string());
    let dmg_path = packaged.as_ref().map(|p| p.dmg.display().to_string());
    let dmg_bytes = packaged.as_ref().map(|p| p.dmg_bytes);
    let hardened_runtime = packaged
        .as_ref()
        .map(|p| p.hardened_runtime)
        .unwrap_or(product.hardened_runtime);
    let summary = match &dmg_path {
        Some(dmg_file) => format!(
            "build macos ({}, {}): {} + {}",
            flavor,
            if product.signed { "signed" } else { "unsigned" },
            product.bundle.display(),
            dmg_file
        ),
        None => format!(
            "build macos ({}, {}): {}",
            flavor,
            if product.signed { "signed" } else { "unsigned" },
            product.bundle.display()
        ),
    };
    Outcome::new(
        json!({
            "target": "macos",
            "release": release,
            "flavor": flavor,
            "sdk": null,
            "profile": profile.as_str(),
            "build_mode": mode,
            "permits_native_code_ota": profile.permits_native_code_ota(),
            "distributable": notary_profile.is_some(),
            "notarized": notary_profile.is_some(),
            "macos_host_pack": pack,
            "plan_digest": product.plan_digest,
            "privacy_manifest": null,
            "symbol_archive": null,
            "dsym_archive": dsym_path,
            "dmg": dmg_path,
            "dmg_bytes": dmg_bytes,
            "hardened_runtime": hardened_runtime,
            "signed": product.signed,
            "bundle": product.bundle.display().to_string(),
        }),
        summary,
    )
}

/// Validate a profile and optional recovery pair. Only an explicit preflight
/// may pass while this CLI lacks a signed OTA publisher (LLP 1209.002 D2).
fn policy(request: &Request) -> Outcome {
    let profile_raw = request.string("profile").unwrap_or("app-store");
    let profile = match DistributionProfile::parse(profile_raw) {
        Ok(p) => p,
        Err(refusal) => return profile_refusal(profile_raw, refusal),
    };
    if request.path("recovery").is_some() != request.path("candidate").is_some() {
        return Outcome::refused(vec![Diagnostic::new(
            ids::CLI_MISSING_ARGUMENT,
            "Supply both --recovery and --candidate for update admission.",
        )]);
    }
    let mut verdict = "admitted-no-evolution-check";
    if let (Some(rec_path), Some(cand_path)) = (request.path("recovery"), request.path("candidate"))
    {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Receipt {
            State(EvolutionManifest),
            Native(exact_module_schema::local::Release),
        }
        let read = |p: &std::path::Path| -> Result<Receipt, String> {
            let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
            serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", p.display()))
        };
        let (rec, cand) = match (read(&rec_path), read(&cand_path)) {
            (Ok(r), Ok(c)) => (r, c),
            (Err(e), _) | (_, Err(e)) => {
                return Outcome::refused(vec![Diagnostic::new(ids::CLI_ARGUMENT_MALFORMED, e)
                    .fix(Fix::command(
                        "Show OTA manifest options",
                        Applicability::None,
                        ["exact", "help", "push"],
                    ))]);
            }
        };
        let check = match (rec, cand) {
            (Receipt::State(a), Receipt::State(b)) => check_beta_ota_evolution(&a, &b)
                .map(|_| "rollback-safe")
                .map_err(|e| format!("{e:?}")),
            (Receipt::Native(linked), Receipt::Native(candidate)) => {
                linked.check(&candidate).map(|_| "native-surface-contained")
            }
            _ => Err("Compare two ExactModules.json records or two evolution manifests.".into()),
        };
        verdict = match check {
            Ok(v) => v,
            Err(refusal) => {
                let mut out = Outcome::new(
                    json!({
                        "profile": profile.as_str(),
                        "admitted": false,
                        "published": false,
                        "verdict": format!("{refusal}"),
                    }),
                    format!("push refused: {refusal}"),
                );
                out.findings.push(
                    Diagnostic::new(
                        ids::PUSH_EVOLUTION_REFUSED,
                        format!("The candidate failed the compatibility check: {refusal}"),
                    )
                    .fix(Fix::command(
                        "Show OTA check options",
                        Applicability::None,
                        ["exact", "help", "push"],
                    )),
                );
                return out;
            }
        };
    }
    if !request.flag("check") {
        return Outcome::refused(vec![Diagnostic::new(
            ids::PUSH_UNAVAILABLE,
            "This CLI cannot publish over-the-air updates. No update was uploaded.",
        )
        .fix(Fix::command(
            "Check the distribution profile locally without publishing",
            Applicability::PossiblyWrong,
            ["exact", "push", "--check", "--profile", profile.as_str()],
        ))]);
    }
    Outcome::new(
        json!({
            "profile": profile.as_str(),
            "admitted": true,
            "published": false,
            "verdict": verdict,
        }),
        format!(
            "Local check ({}) completed with {verdict}. No update was published.",
            profile.as_str()
        ),
    )
}

/// Compare before signing or stage the signed pair locally (LLP 1209.002.000 D3).
pub fn push(request: &Request) -> Outcome {
    let refuse = |message: String| {
        Outcome::refused(vec![Diagnostic::new(ids::PUSH_UPDATE_REFUSED, message)
            .lost("No update was staged or published.")
            .fix(Fix::command(
                "Inspect the check and stage inputs",
                Applicability::None,
                ["exact", "help", "push"],
            ))])
    };
    if request.path("set").is_some()
        || request.flag("publish")
        || request.string("fleet-sha256").is_some()
    {
        return sets::run(request);
    }
    if request.path("bootstrap").is_none()
        && !request.flag("stage")
        && request.string("expect").is_none()
        && request.string("out").is_none()
    {
        return policy(request);
    }
    if request.string("profile").is_some() {
        return refuse("Use --profile for a policy check without a bootstrap.".into());
    }
    let (Some(bootstrap), Some(recovery), Some(candidate)) = (
        request.path("bootstrap"),
        request.path("recovery"),
        request.path("candidate"),
    ) else {
        return refuse(
            "Supply --bootstrap, --recovery and --candidate for --check or --stage.".into(),
        );
    };
    let (state, stage) = match (
        request.flag("check"),
        request.flag("stage"),
        request.string("expect"),
        request.string("out"),
    ) {
        (true, false, None, None) => ("checked", None),
        (false, true, Some(digest), Some(out)) if !out.trim().is_empty() => {
            ("staged", Some((digest, request.cwd.join(out))))
        }
        _ => return refuse("Use --check alone, or --stage with --expect and --out.".into()),
    };
    let mut plan_decoding = "pending";
    match exact_delivery::prepare::compare_with_linux(
        &bootstrap,
        &recovery,
        &candidate,
        stage,
        |app, old, new| {
            exact_linux_api::delivery::package::compare(app, old, new)?;
            plan_decoding = "passed";
            Ok(())
        },
    ) {
        Ok(receipt) => {
            let text = format!(
                "{state} {} against recovery {} with supplied bootstrap {} (provenance unverified). \
                 Plan decoding {plan_decoding}. Comparison {}",
                receipt.target, receipt.recovery.sequence, receipt.bootstrap_sha256, receipt.comparison
            );
            Outcome {
                result: json!({
                    "state":state,"target":receipt.target,"bootstrap_sha256":receipt.bootstrap_sha256,
                    "bootstrap_provenance":"unverified","recovery":receipt.recovery,"release":receipt.release,
                    "manifest_sha256":receipt.manifest_sha256,"manifest_bytes":receipt.manifest_bytes,
                    "comparison":receipt.comparison,"plan_decoding":plan_decoding
                }),
                text,
                artifacts: receipt
                    .files
                    .into_iter()
                    .map(|(path, blob)| exact_op::Artifact {
                        path: path.display().to_string(),
                        bytes: blob.bytes,
                        revision: exact_delivery::encode_hex(blob.sha256),
                    })
                    .collect(),
                ..Outcome::default()
            }
        }
        Err(e) => refuse(format!("Update comparison refused: {e}")),
    }
}

/// `exact symbolicate <fault-json> --symbols <archive-json>`: resolves release fault envelopes
/// offline using digest-matched sidecar symbol maps (`LLP 1209.004` D1).
pub fn symbolicate(request: &Request) -> Outcome {
    let Some(fault_path) = request.target.as_deref() else {
        return Outcome::refused(vec![Diagnostic::new(
            ids::CLI_MISSING_ARGUMENT,
            "supply a fault record JSON path",
        )]);
    };
    let Some(sym_path) = request.path("symbols") else {
        return Outcome::refused(vec![Diagnostic::new(
            ids::CLI_MISSING_ARGUMENT,
            "supply --symbols <archive-json>",
        )]);
    };
    let fault: FaultRecord = match std::fs::read(request.cwd.join(fault_path))
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(f) => f,
        Err(e) => {
            return Outcome::refused(vec![Diagnostic::new(
                ids::CLI_INTERNAL,
                format!("cannot read fault `{fault_path}`: {e}"),
            )]);
        }
    };
    let archive: SymbolArchive = match std::fs::read(&sym_path)
        .map_err(|e| e.to_string())
        .and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))
    {
        Ok(a) => a,
        Err(e) => {
            return Outcome::refused(vec![Diagnostic::new(
                ids::CLI_INTERNAL,
                format!("cannot read symbols `{}`: {e}", sym_path.display()),
            )]);
        }
    };
    match resolve_fault(&fault, &archive) {
        Ok(resolved) => Outcome::new(
            serde_json::to_value(&resolved).unwrap_or_default(),
            format!("{}: {}", resolved.release_id, resolved.summary),
        ),
        Err(err) => Outcome::refused(vec![Diagnostic::new(
            ids::CLI_INTERNAL,
            format!("symbolication refused: {err:?}"),
        )]),
    }
}

/// `exact migrate [path] [--from-exact2] [--stability-inventory]`: reports exact2->exact3
/// migration checklist or the P15 1.0 GA stability inventory (`LLP 1209.008` D1, D3, D4).
pub fn migrate(request: &Request) -> Outcome {
    if request.flag("stability-inventory") {
        return Outcome::new(
            json!({
                "from_exact2": false,
                "stability_inventory": STABILITY_INVENTORY,
                "os_support_policy": BETA_OS_SUPPORT_POLICY,
                "checklist": [],
            }),
            format!(
                "1.0 stability inventory: {} surface families",
                STABILITY_INVENTORY.len()
            ),
        );
    }
    let from_exact2 = request.flag("from-exact2");
    let general = [
        "contract: run `contract migrate <file.contract>` to rewrite retired syntax and type-checked record copies, then `contract check <file.contract> --fix` for other local repairs",
        "data-layer: declare HTTP reads and mutations as Contract `source` blocks (using `{secret:name}` headers), durable local rows as Contract `collection`s, and TypeScript logic as one named export per source in `app.ts` (instead of a single `answer` dispatcher)",
        "persist: declare exact3 persisted slots explicitly (LLP 1209.008 D4)",
        "secret.keep: preserve Keychain/Keystore entries under same bundle ID via recoverable namespace rebinding",
        "storage.fs: copy files by key before atomic activation",
        "storage.sqlite: link opt-in @exact/migrate-v2 only for migration binaries (0 B in steady-state binaries)",
        "ota: ship store binary embedding trust/ root.1 and retire legacy exact2 update directory after first blessed launch",
    ];
    let mut checklist: Vec<String> = general.into_iter().map(String::from).collect();
    if from_exact2 {
        let project = request.cwd.join(request.target.as_deref().unwrap_or("."));
        if let Err(error) = migration_checklist(&project, &mut checklist) {
            return Outcome::refused(vec![Diagnostic::new(
                ids::CHECK_FINDING,
                format!("Cannot inspect {}: {error}", project.display()),
            )]);
        }
    }
    let text = checklist.join("\n");
    Outcome::new(
        json!({
            "from_exact2": from_exact2,
            "stability_inventory": null,
            "os_support_policy": BETA_OS_SUPPORT_POLICY,
            "checklist": checklist,
        }),
        text,
    )
}

fn migration_checklist(project: &Path, checklist: &mut Vec<String>) -> std::io::Result<()> {
    let policy = contract::WorkspacePolicy::new(project, 16 * 1024 * 1024, usize::MAX)?;
    for issue in contract::Manifest::authored_diagnostics(&policy) {
        checklist.push(format!("app.json#{}: {}", issue.pointer, issue.remedy));
    }
    let (_, files, truncated) = policy.list_contract_files(None, usize::MAX, 128, usize::MAX)?;
    let mut session = contract::CompileSession::with_workspace_policy(policy.clone());
    let mut edits = Vec::new();
    let mut has_tasks = false;
    for file in files {
        let (path, _, source) = policy.read_relative_file(&file, policy.max_file_bytes())?;
        has_tasks |= source.contains("task");
        match session.migrate_path_source(&path, &source) {
            Ok(after) if after != source => {
                checklist.push(format!("{file}: ready for `contract migrate`."));
                edits.push((path, source, after));
            }
            Err(errors) => checklist.extend(errors.into_iter().map(|error| {
                format!(
                    "{file}:{}:{}: {}",
                    error.span.line, error.span.col, error.message
                )
            })),
            Ok(_) => {}
        }
    }
    if has_tasks {
        checklist.extend(session.migration_task_warnings(policy.root(), edits));
    }
    if truncated {
        checklist.push("The directory walk reached its depth limit. Run the checklist in the remaining subdirectory.".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
