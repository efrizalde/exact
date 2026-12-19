use super::*;
use crate::delivery::ASSET;
use crate::verify::verify;

pub(crate) fn elf(alignment: u64) -> Vec<u8> {
    let mut bytes = vec![0; 177];
    bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    bytes[16..18].copy_from_slice(&3u16.to_le_bytes());
    bytes[18..20].copy_from_slice(&183u16.to_le_bytes());
    bytes[20..24].copy_from_slice(&1u32.to_le_bytes());
    bytes[32..40].copy_from_slice(&64u64.to_le_bytes());
    bytes[52..54].copy_from_slice(&64u16.to_le_bytes());
    bytes[54..56].copy_from_slice(&56u16.to_le_bytes());
    bytes[56..58].copy_from_slice(&2u16.to_le_bytes());
    bytes[64..68].copy_from_slice(&1u32.to_le_bytes());
    bytes[96..104].copy_from_slice(&176u64.to_le_bytes());
    bytes[104..112].copy_from_slice(&176u64.to_le_bytes());
    bytes[112..120].copy_from_slice(&16384u64.to_le_bytes());
    bytes[120..124].copy_from_slice(&1u32.to_le_bytes());
    bytes[128..136].copy_from_slice(&176u64.to_le_bytes());
    bytes[136..144].copy_from_slice(&16560u64.to_le_bytes());
    bytes[152..160].copy_from_slice(&1u64.to_le_bytes());
    bytes[160..168].copy_from_slice(&1u64.to_le_bytes());
    bytes[168..176].copy_from_slice(&alignment.to_le_bytes());
    bytes
}

fn archive(method: u16, alignment: u64, signed: bool) -> Vec<u8> {
    archive_with_descriptor(method, alignment, signed, false)
}

fn archive_with_descriptor(method: u16, alignment: u64, signed: bool, descriptor: bool) -> Vec<u8> {
    archive_with_entries(method, alignment, signed, descriptor, &[])
}

fn archive_with_entries(
    method: u16,
    alignment: u64,
    signed: bool,
    descriptor: bool,
    extra: &[(&str, &[u8])],
) -> Vec<u8> {
    let elf = elf(alignment);
    let mut stored = vec![
        ("AndroidManifest.xml", &b"manifest"[..], 0),
        ("resources.arsc", &b"resource table"[..], 0),
        ("classes.dex", &b"dex"[..], 0),
        ("assets/hello.plan", &b"plan"[..], 0),
        ("lib/arm64-v8a/libhello_android.so", &elf[..], method),
    ];
    stored.extend(extra.iter().map(|&(name, payload)| (name, payload, 0)));
    zip(&stored, signed, descriptor.then_some(PLAN))
}

/// A ZIP of `stored` entries, each with its method, with signature framing when `signed`
/// and a data descriptor after the entry named `descriptor`.
pub(crate) fn zip(
    stored: &[(&str, &[u8], u16)],
    signed: bool,
    descriptor: Option<&str>,
) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut directory = Vec::new();
    let count = stored.len() as u16;
    for &(name, payload, method) in stored {
        let compressed = if method == 8 {
            let size = payload.len() as u16;
            [
                &[1][..],
                &size.to_le_bytes(),
                &(!size).to_le_bytes(),
                payload,
            ]
            .concat()
        } else {
            payload.to_vec()
        };
        let crc = payload.iter().fold(!0u32, |mut crc, &byte| {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0xedb88320 & 0u32.wrapping_sub(crc & 1));
            }
            crc
        });
        let mut common = Vec::new();
        common.extend_from_slice(&20u16.to_le_bytes());
        let descriptor = descriptor == Some(name);
        let flags = if descriptor { 8u16 } else { 0 };
        common.extend_from_slice(&flags.to_le_bytes());
        common.extend_from_slice(&method.to_le_bytes());
        common.extend_from_slice(&[0; 4]);
        common.extend_from_slice(&(!crc).to_le_bytes());
        common.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        common.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        common.extend_from_slice(&(name.len() as u16).to_le_bytes());
        common.extend_from_slice(&0u16.to_le_bytes());

        directory.extend_from_slice(b"PK\x01\x02\x14\0");
        directory.extend_from_slice(&common);
        directory.extend_from_slice(&[0; 10]);
        directory.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(b"PK\x03\x04");
        bytes.extend_from_slice(&common);
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(&compressed);
        if descriptor {
            bytes.extend_from_slice(b"PK\x07\x08");
            bytes.extend_from_slice(&[0; 12]);
        }
    }
    if signed {
        // Only the framing is synthetic. The SDK check supplies the signature verdict.
        bytes.extend_from_slice(&24u64.to_le_bytes());
        bytes.extend_from_slice(&24u64.to_le_bytes());
        bytes.extend_from_slice(b"APK Sig Block 42");
    }
    let offset = bytes.len() as u32;
    bytes.extend_from_slice(&directory);
    bytes.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&(directory.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&offset.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes
}

const LIMIT: Sizes = Sizes {
    apk: 4096,
    library: 4096,
    dex: 4096,
    resources: 4096,
    plan: 4096,
    signature: 4096,
    zip_overhead: 4096,
};

fn badging(min: u32) -> Result<(String, String)> {
    Ok((
        format!(
        "package: name='com.exact.hello' versionCode='1'\nminSdkVersion:'{min}'\n\
         targetSdkVersion:'36'\nlaunchable-activity: name='com.exact.hello.MainActivity' label=''\n"
    ),
        manifest_tree("false"),
    ))
}

pub(crate) fn manifest_tree(extraction: &str) -> String {
    format!(
        r#"N: android=http://schemas.android.com/apk/res/android (line=1)
  E: manifest (line=1)
      E: application (line=3)
        A: http://schemas.android.com/apk/res/android:extractNativeLibs(0x010104ea)={extraction}
          E: activity (line=4)
"#
    )
}

#[test]
fn verifies_the_control_and_accounts_for_all_bytes() {
    let bytes = archive(0, 16384, true);
    let sizes = verify(&bytes, Product::Hello, LIMIT, false, || badging(31)).unwrap();
    assert_eq!(sizes.apk, bytes.len() as u64);
    assert_eq!(sizes.library, 177);
    assert_eq!(sizes.dex, 3);
    assert_eq!(sizes.resources, 22);
    assert_eq!(sizes.plan, 4);
    assert_eq!(sizes.signature, 32);
    assert_eq!(
        sizes.apk,
        sizes.library
            + sizes.dex
            + sizes.resources
            + sizes.plan
            + sizes.signature
            + sizes.zip_overhead
    );
}

fn refusal(bytes: &[u8], ceiling: Sizes, min: u32, reason: &str) {
    let error = verify(bytes, Product::Hello, ceiling, false, || badging(min)).unwrap_err();
    assert!(error.contains(reason), "expected {reason:?}, got {error:?}");
    println!("seed refused: {error}");
}

#[test]
fn seeded_deflated_library_is_refused() {
    refusal(
        &archive(8, 16384, true),
        LIMIT,
        31,
        "library must be stored",
    );
}

#[test]
fn seeded_four_kib_load_is_refused() {
    refusal(&archive(0, 4096, true), LIMIT, 31, "PT_LOAD #1");
}

#[test]
fn seeded_apk_over_ceiling_is_refused() {
    let bytes = archive(0, 16384, true);
    let ceiling = Sizes {
        apk: bytes.len() as u64 - 1,
        ..LIMIT
    };
    refusal(&bytes, ceiling, 31, "apk exceeds its ledger ceiling");
}

#[test]
fn seeded_unsigned_apk_is_refused() {
    refusal(&archive(0, 16384, false), LIMIT, 31, "APK signature");
}

#[test]
fn seeded_wrong_min_sdk_is_refused() {
    refusal(&archive(0, 16384, true), LIMIT, 30, "minSdk must be 31");
}

#[test]
fn seeded_internal_agent_driver_is_refused_before_strip() {
    let production = "0000000000004000 t exact_android_session::app_create";
    assert!(crate::verify::no_driver(production).is_ok());
    for symbol in [
        "0000000000004050 t exact_runner::agent::handle",
        "0000000000004050 T exact_session::test_driver::run",
    ] {
        let error = crate::verify::no_driver(&format!("{production}\n{symbol}")).unwrap_err();
        assert!(error.contains(symbol), "{error}");
    }
}

#[test]
fn seeded_zip_descriptor_is_refused() {
    let bytes = archive_with_descriptor(0, 16384, true, true);
    refusal(&bytes, LIMIT, 31, "ZIP data descriptor");
}

#[test]
fn android_piece_ceilings_are_independent() {
    let table: toml::Value = toml::from_str(include_str!("../../../pieces.toml")).unwrap();
    let pieces = table["piece"].as_array().unwrap();
    for (path, bound, un_grown) in [
        // Opt-in delivery, gesture commits, and runtime vector bounds grow android (LLP 1172.014, LLP 1215.003, LLP 1210.000); module
        // manifests, the game package held in the natural orientation, and the verifier's local-dev origin asset, the world table, opt-in world asset bundles and the platform's sound library grow the tool's (LLP 1183.014 N7, N13, LLP 1224.000 D3, LLP 1225.001 D2, LLP 1226.001 D3);
        // embedded HUD JNI bridge, transactional PostInbox/handleLock, controller decoding/HapticInbox and each contact's farthest pending move grow
        // android/shell (LLP 1221.000 D4.3, LLP 1225.004 D1/D4, LLP 1226.002 D3, LLP 1183.014 N6).
        // Expanded WGSL marker refusal in hybrid_verify adds +10 to android/tool (LLP 1233.000 D1.6).
        // Hybrid SDK 37+ platform fallback (+50), bundled local image asset verification (+40),
        // and capabilities = true world_table + vector-swarm bundle verification (+26, LLP 1239 D3) grow android/tool.
        // PostInbox close lifecycle fix + regression test grow android/shell (+22, LLP 1239 D3).
        // EXLS v1 gen-launch-exls CLI & hybrid_verify validation grow android/tool (+37, LLP 1240.002 D3).
        // ExactWorldGlyphs P9 DEX isolation check (+7, LLP 1244 D1), chronobounce bundle dispatch (+1),
        // bundled .mp4/.m4v verification (+38, LLP 1042), bundled .ttf/.otf + font-stacks.json verification (+48, LLP 1019),
        // --expect-dynamic-colours P9 packaged .dynsym/DEX verification (+238, LLP 1095), and
        // Android native-view confined staging, entry codegen, and DEX/.dynsym verification grow android/tool (LLP 1024);
        // session-owned ExactWorldGlyphs + JNI OsTextCallbacks (+436, LLP 1244 D1) grow android/shell.
        ("android", 2895, false),
        ("android/tool", 5625, false),
        ("android/hello", 85, true),
        ("android/shell", 5308, false),
    ] {
        let row = pieces
            .iter()
            .find(|row| row["path"].as_str() == Some(path))
            .unwrap();
        let grow: i64 = row
            .get("grow")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .map(|entry| entry[0].as_integer().unwrap())
            .sum();
        assert_eq!(
            row["ceiling"].as_integer().map(|base| base + grow),
            Some(bound),
            "{path}"
        );
        if un_grown {
            assert!(row.get("grow").is_none(), "{path} has a grow entry");
        }
    }
}

#[test]
fn seeded_sdk_signature_failure_refuses_an_apk_with_signature_framing() {
    let error = verify(
        &archive(0, 16384, true),
        Product::Hello,
        LIMIT,
        false,
        || Err("APK signature: digest does not verify".into()),
    )
    .unwrap_err();
    assert_eq!(error, "APK signature: digest does not verify");
}

#[test]
fn seeded_component_over_ceiling_is_refused_even_when_the_apk_fits() {
    let limit = Sizes { dex: 2, ..LIMIT };
    refusal(
        &archive(0, 16384, true),
        limit,
        31,
        "dex exceeds its ledger ceiling",
    );
}

#[test]
fn seeded_native_library_extraction_is_refused() {
    let bytes = archive(0, 16384, true);
    let (badge, _) = badging(31).unwrap();
    for tree in [
        manifest_tree("true"),
        "      E: application (line=3)".into(),
        r#"      E: application (line=3)
          E: activity (line=4)
            A: http://schemas.android.com/apk/res/android:extractNativeLibs(0x010104ea)=false
"#
        .into(),
    ] {
        let error = verify(&bytes, Product::Hello, LIMIT, false, || {
            Ok((badge.clone(), tree))
        })
        .unwrap_err();
        assert!(
            error.contains("extractNativeLibs must be explicitly false"),
            "{error}"
        );
        println!("seed refused: {error}");
    }
}

#[test]
fn seeded_ledger_ceiling_off_its_step_is_refused() {
    let ledger = include_str!("../../ledger.toml");
    crate::ledger::Ledger::read(ledger).unwrap();
    let wrong_step = ledger.replacen("dex = 4096", "dex = 4097", 1);
    let error = crate::ledger::Ledger::read(&wrong_step).err().unwrap();
    assert!(error.contains("hello.dex ceiling 4097 B"), "{error}");
    println!("seed refused: {error}");
}

#[test]
fn hello_artifact_comes_from_cargo_for_this_package() {
    use std::path::Path;

    let workspace = Path::new("/workspace");
    let manifest = "android/hello/Cargo.toml";
    let artifact = "/assigned/cross/release/libhello_android.so";
    let unrelated = serde_json::json!({
        "reason": "compiler-artifact",
        "manifest_path": "/workspace/unrelated/Cargo.toml",
        "target": {"name": "hello_android"},
        "filenames": ["/unrelated/libhello_android.so"]
    });
    let hello = serde_json::json!({
        "reason": "compiler-artifact",
        "manifest_path": workspace.join(manifest),
        "target": {"name": "hello_android"},
        "filenames": [artifact, "/assigned/cross/release/libhello_android.d"]
    });
    assert_eq!(
        crate::build::hello_artifact(workspace, manifest, &format!("{unrelated}\n{hello}"))
            .unwrap(),
        Path::new(artifact)
    );
    assert!(crate::build::hello_artifact(workspace, manifest, &unrelated.to_string()).is_err());
    assert!(
        crate::build::hello_artifact(workspace, manifest, &format!("{hello}\n{hello}")).is_err()
    );
}

#[test]
fn the_admitted_plan_is_the_one_hello_build_script_reports() {
    let record = |digest: &str| {
        serde_json::json!({
            "reason": "build-script-executed",
            "env": [["EXACT_ANDROID_PLAN_SHA256", digest]]
        })
    };
    let other = serde_json::json!({"reason": "build-script-executed", "env": [["OTHER", "ab"]]});
    let artifact = serde_json::json!({
        "reason": "compiler-artifact",
        "env": [["EXACT_ANDROID_PLAN_SHA256", "cd"]]
    });
    let admitted = |lines: &[&serde_json::Value]| {
        let text: Vec<String> = lines.iter().map(ToString::to_string).collect();
        crate::build::admitted_plan(&text.join("\n"))
    };
    assert_eq!(admitted(&[&other, &record("ab"), &artifact]).unwrap(), "ab");
    // An old build script reports no plan, and two reports name no one plan.
    assert!(admitted(&[&other, &artifact]).is_err());
    assert!(admitted(&[&record("ab"), &record("ab")]).is_err());
}

#[test]
fn activity_templates_use_physical_newlines() {
    let source = include_str!("activity.rs");
    assert!(
        !source.contains(r"\n"),
        "use physical newlines in Activity templates"
    );
}

#[test]
fn seeded_delivery_asset_and_exports_are_admitted_only_when_selected() {
    let bootstrap = br#"{"domain":"app"}"#;
    let plain = archive(0, 16384, true);
    let opted = archive_with_entries(0, 16384, true, false, &[(ASSET, bootstrap)]);
    let with = verify(&opted, Product::Hello, LIMIT, true, || badging(31)).unwrap();
    let without = verify(&plain, Product::Hello, LIMIT, false, || badging(31)).unwrap();
    assert_eq!(with.plan, without.plan + bootstrap.len() as u64);
    let error = verify(&opted, Product::Hello, LIMIT, false, || badging(31)).unwrap_err();
    assert!(
        error.contains("unexpected APK entry assets/delivery.json"),
        "{error}"
    );
    println!("seed refused: {error}");
    let error = verify(&plain, Product::Hello, LIMIT, true, || badging(31)).unwrap_err();
    assert!(error.contains("APK entries are missing"), "{error}");
    println!("seed refused: {error}");

    let core = [
        "Java_dev_exact_core_ExactJni_appCreate",
        "Java_dev_exact_core_ExactJni_appDestroy",
        "Java_dev_exact_core_ExactJni_sessionAcknowledge",
        "Java_dev_exact_core_ExactJni_sessionCreate",
        "Java_dev_exact_core_ExactJni_sessionDestroy",
        "Java_dev_exact_core_ExactJni_sessionDrain",
        "Java_dev_exact_core_ExactJni_sessionPostInput",
        "Java_dev_exact_core_ExactJni_sessionRevisionRange",
        "Java_dev_exact_core_SceneCatalogueJni_fingerprint",
    ];
    let java = include_str!("../../session/java/dev/exact/core/ExactDelivery.java");
    let delivery: Vec<_> = java
        .split("static native ")
        .skip(1)
        .map(|rest| {
            rest.split('(')
                .next()
                .unwrap()
                .split_whitespace()
                .last()
                .unwrap()
        })
        .map(|name| format!("Java_dev_exact_core_ExactDelivery_{name} T 0 0"))
        .collect();
    assert_eq!(delivery.len(), 19);
    let plain_exports = core.map(|name| format!("{name} T 0 0")).join("\n");
    let opted_exports = format!("{plain_exports}\n{}", delivery.join("\n"));
    crate::verify::exports(&plain_exports, false).unwrap();
    crate::verify::exports(&opted_exports, true).unwrap();
    let error = crate::verify::exports(&opted_exports, false).unwrap_err();
    assert!(error.contains("ExactDelivery_nativeOpen"), "{error}");
    println!("seed refused: {error}");
    assert!(crate::verify::exports(&plain_exports, true).is_err());
}

#[test]
fn resolved_module_slices_join_the_linked_manifest() {
    use crate::modules_fixture::{notifications_local, RECEIVER};
    let manifest = crate::activity::manifest(Product::Reference, &notifications_local()).unwrap();
    let element = receiver(&manifest, RECEIVER).unwrap();
    assert!(element.contains(r#"android:exported="false""#), "{element}");
    assert!(manifest
        .contains(r#"<uses-permission android:name="android.permission.POST_NOTIFICATIONS" />"#));
    // Hello reaches no module, so its Activity's manifest is linked unchanged.
    let hello = crate::activity::manifest(Product::Hello, &[]).unwrap();
    assert!(!hello.contains("<receiver") && !hello.contains("<uses-permission"));
}

#[test]
fn seeded_manifest_without_the_slice_contributions_is_refused() {
    use crate::modules_fixture::RECEIVER;
    let manifest = crate::activity::manifest(Product::Reference, &[]).unwrap();
    assert!(receiver(&manifest, RECEIVER).is_err());
}

/// The `<receiver>` element naming `class` inside the manifest's `<application>`.
fn receiver<'a>(manifest: &'a str, class: &str) -> Result<&'a str> {
    let missing = || format!("the manifest registers no receiver {class}:\n{manifest}");
    let open = manifest.find("<application").ok_or_else(missing)?;
    let close = open
        + manifest[open..]
            .find("</application>")
            .ok_or_else(missing)?;
    let application = &manifest[open..close];
    let name = application
        .find(&format!(r#"android:name="{class}""#))
        .ok_or_else(missing)?;
    let start = application[..name].rfind("<receiver").ok_or_else(missing)?;
    let end = start + application[start..].find("/>").ok_or_else(missing)?;
    Ok(&application[start..end])
}

#[test]
fn sdk_platform_jar_prefers_target_sdk_and_falls_back_to_highest_newer_platform() {
    let scratch = tempfile::tempdir().unwrap();
    let sdk = scratch.path();
    let make = |dir: &str| {
        let jar = sdk.join("platforms").join(dir).join("android.jar");
        std::fs::create_dir_all(jar.parent().unwrap()).unwrap();
        std::fs::write(&jar, b"").unwrap();
        jar
    };
    // Only older platform installed -> refused in both strict and fallback modes.
    make("android-35");
    for allow_newer in [false, true] {
        let err = crate::sdk::resolve_platform_jar(sdk, allow_newer).unwrap_err();
        assert!(err.contains("Android SDK platform 36 is missing"), "{err}");
    }

    // SDK 37.0 and 37.2 installed without 36:
    // - Strict pin (Hello/Game builds) still refuses missing TARGET_SDK.
    // - Hybrid verification fallback picks highest valid >= 36, ignoring non-numeric and dirs missing android.jar.
    make("android-37.0");
    let jar_37_2 = make("android-37.2");
    make("android-Baklava");
    std::fs::create_dir_all(sdk.join("platforms/android-38")).unwrap();
    assert!(crate::sdk::resolve_platform_jar(sdk, false).is_err());
    assert_eq!(
        crate::sdk::resolve_platform_jar(sdk, true).unwrap(),
        jar_37_2
    );

    // Exact TARGET_SDK (36) preferred whenever present in both modes.
    let jar_36 = make("android-36");
    assert_eq!(
        crate::sdk::resolve_platform_jar(sdk, false).unwrap(),
        jar_36
    );
    assert_eq!(crate::sdk::resolve_platform_jar(sdk, true).unwrap(), jar_36);
}
