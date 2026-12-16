//! LLP 1207 D7. A verifier success receipt for a modified APK qualifies only
//! when Android PackageManager independently reports a content digest mismatch.

// Share the private verification boundary with the library so the fail-open
// seed uses an in-process HybridTools double without modifying production code
// or shadowing SDK executables on disk.
include!("../src/tool.rs");

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const PROBE_TEXT: &str = "Verify Probe | ok";
const HYBRID_MIN_API: u32 = 29;
const REQUIRED_ABI: &str = "arm64-v8a";

const VERIFY_PROBE_APP: &str = r##"
component App:
  view:
    column width="100%" height="100%" background-color="#f8fafc" padding=24 gap=16:
      text "Verify Probe | ok" font-size=22 testId="verify-status"
"##;

fn unique_probe_ids() -> (String, String) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        % 1_000_000_000;
    let pid = std::process::id();
    (
        format!("org.exact.verifyprobe.r{pid}n{nanos}"),
        format!("/sdcard/exact-verify-probe-{pid}-{nanos}.xml"),
    )
}

fn keyguard_display_ready(policy: &str) -> bool {
    let mut lines = policy.lines();
    let Some(header) = lines.find(|line| line.trim() == "KeyguardServiceDelegate") else {
        return false;
    };
    let header_indent = header.len() - header.trim_start().len();
    let mut field_indent: Option<usize> = None;
    let mut showing_false = false;
    let mut screen_on = false;
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        if indent <= header_indent {
            break;
        }
        let expected_indent = *field_indent.get_or_insert(indent);
        if indent != expected_indent {
            continue;
        }
        if trimmed == "showing=false" {
            showing_false = true;
        } else if trimmed.starts_with("showing=") {
            return false;
        } else if trimmed == "screenState=SCREEN_STATE_ON" {
            screen_on = true;
        } else if trimmed.starts_with("screenState=") {
            return false;
        }
    }
    showing_false && screen_on
}

fn compatible_arm64_api(sdk: &str, abilist: &str, primary_abi: &str) -> Option<(u32, String)> {
    let api: u32 = sdk.trim().parse().ok()?;
    if api < HYBRID_MIN_API {
        return None;
    }
    let primary = primary_abi.trim();
    let supports_arm64 = abilist
        .split(',')
        .map(str::trim)
        .chain(std::iter::once(primary))
        .any(|abi| abi == REQUIRED_ABI);
    if !supports_arm64 {
        return None;
    }
    let reported_abi = if primary.is_empty() {
        REQUIRED_ABI
    } else {
        primary
    };
    Some((api, reported_abi.to_owned()))
}

fn launch_xml_matches(xml: &str, pkg: &str) -> bool {
    let expected_pkg = format!(r#"package="{pkg}""#);
    let expected_text = format!(r#"text="{PROBE_TEXT}""#);
    xml.split("<node ").skip(1).any(|fragment| {
        let tag = fragment.split('>').next().unwrap_or("");
        tag.contains(&expected_pkg) && tag.contains(&expected_text)
    })
}

struct Emulator {
    serial: String,
    transport: String,
    api: u32,
    abi: String,
}

impl Emulator {
    fn adb(&self, args: &[&str]) -> (bool, String, String) {
        let out = Command::new("adb")
            .args(["-t", &self.transport])
            .args(args)
            .output()
            .expect("invoke adb");
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn require_accessible(&self) -> std::result::Result<(), &'static str> {
        let (ok, serial, _) = self.adb(&["get-serialno"]);
        if !ok || serial.trim() != self.serial {
            return Err("the selected emulator disconnected");
        }
        for key in ["ro.kernel.qemu", "sys.boot_completed"] {
            let (ok, value, _) = self.adb(&["shell", "getprop", key]);
            if !ok || value.trim() != "1" {
                return Err("the selected device is not a booted emulator");
            }
        }
        let (ok, dump, _) = self.adb(&["shell", "dumpsys", "accessibility"]);
        if !ok
            || dump.trim().is_empty()
            || dump.contains("Can't find service")
            || dump.contains("Ui Automation[")
        {
            return Err("accessibility is unavailable or busy");
        }
        Ok(())
    }

    fn require_display_ready(&self) -> std::result::Result<(), &'static str> {
        let (ok, policy, _) = self.adb(&["shell", "dumpsys", "window", "policy"]);
        if !ok || !keyguard_display_ready(&policy) {
            return Err("the emulator display is unavailable or locked");
        }
        Ok(())
    }

    fn compatible_api_and_abi(&self) -> Option<(u32, String)> {
        let (sdk_ok, sdk, _) = self.adb(&["shell", "getprop", "ro.build.version.sdk"]);
        let (list_ok, abilist, _) = self.adb(&["shell", "getprop", "ro.product.cpu.abilist"]);
        let (abi_ok, primary, _) = self.adb(&["shell", "getprop", "ro.product.cpu.abi"]);
        if !sdk_ok || (!list_ok && !abi_ok) {
            return None;
        }
        compatible_arm64_api(&sdk, &abilist, &primary)
    }
}

fn pick_available_device() -> std::result::Result<Emulator, &'static str> {
    let requested = std::env::var("EXACT_ANDROID_SERIAL").unwrap_or_default();
    let requested = requested.trim();
    let out = Command::new("adb")
        .args(["devices", "-l"])
        .output()
        .expect("run adb devices");
    assert!(
        out.status.success(),
        "adb devices failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for line in stdout.lines().skip(1) {
        let mut parts = line.split_whitespace();
        let (Some(serial), Some("device")) = (parts.next(), parts.next()) else {
            continue;
        };
        if !serial.starts_with("emulator-") || (!requested.is_empty() && serial != requested) {
            continue;
        }
        let Some(transport) = parts.find_map(|part| part.strip_prefix("transport_id:")) else {
            continue;
        };
        let mut emulator = Emulator {
            serial: serial.to_owned(),
            transport: transport.to_owned(),
            api: 0,
            abi: String::new(),
        };
        if emulator.require_accessible().is_err() || emulator.require_display_ready().is_err() {
            continue;
        }
        if let Some((api, abi)) = emulator.compatible_api_and_abi() {
            emulator.api = api;
            emulator.abi = abi;
            return Ok(emulator);
        }
    }
    Err("no matching idle API 29+ arm64-v8a emulator")
}

struct InstalledApk<'a> {
    emulator: &'a Emulator,
    pkg: &'a str,
}

impl Drop for InstalledApk<'_> {
    fn drop(&mut self) {
        let _ = self.emulator.adb(&["shell", "am", "force-stop", self.pkg]);
        let _ = self.emulator.adb(&["uninstall", self.pkg]);
    }
}

struct RemoteDumpCleanup<'a> {
    emulator: &'a Emulator,
    path: &'a str,
}

impl Drop for RemoteDumpCleanup<'_> {
    fn drop(&mut self) {
        let _ = self.emulator.adb(&["shell", "rm", "-f", self.path]);
    }
}

/// Test-only `HybridTools` boundary double mirroring `hybrid_verify::LiveTools` and
/// `verify::inspect` while omitting only `apksigner verify` to seed a fail-open signature check.
struct FailOpenSignatureTools<'a> {
    sdk: &'a sdk::Sdk,
    apk: &'a Path,
    scratch: &'a Path,
}

impl FailOpenSignatureTools<'_> {
    fn extract(&self, name: &str, bytes: &[u8]) -> Result<PathBuf> {
        let flat = name.rsplit('/').next().unwrap_or(name);
        let path = self.scratch.join(flat);
        fs::write(&path, bytes).map_err(|e| format!("extract hybrid APK entry {name}: {e}"))?;
        Ok(path)
    }
}

impl hybrid_verify::HybridTools for FailOpenSignatureTools<'_> {
    fn inspect(&self) -> Result<(String, String)> {
        sdk::run(
            self.sdk
                .command(&self.sdk.zipalign)
                .args(["-c", "-P", "16", "-v", "4"])
                .arg(self.apk),
            "verify APK ZIP alignment",
        )?;
        let badge = sdk::run(
            self.sdk
                .command(&self.sdk.aapt2)
                .args(["dump", "badging"])
                .arg(self.apk),
            "verify Android manifest badging",
        )?;
        let tree = sdk::run(
            self.sdk
                .command(&self.sdk.aapt2)
                .args(["dump", "xmltree", "--file", "AndroidManifest.xml"])
                .arg(self.apk),
            "read the signed Android manifest",
        )?;
        Ok((badge, tree))
    }

    fn needed(&self, entry_name: &str, library: &[u8]) -> Result<String> {
        let path = self.extract(entry_name, library)?;
        sdk::run(
            self.sdk
                .command(&self.sdk.nm.with_file_name("llvm-readelf"))
                .arg("--dynamic")
                .arg(&path),
            &format!("read {entry_name} dynamic section"),
        )
    }

    fn exported(&self, entry_name: &str, library: &[u8]) -> Result<String> {
        let path = self.extract(entry_name, library)?;
        sdk::run(
            self.sdk
                .command(&self.sdk.nm)
                .args(["--dynamic", "--defined-only", "--format=posix"])
                .arg(&path),
            &format!("read {entry_name} dynamic exports"),
        )
    }

    fn dynamic_symbols(&self, entry_name: &str, library: &[u8]) -> Result<String> {
        let path = self.extract(entry_name, library)?;
        sdk::run(
            self.sdk
                .command(&self.sdk.nm)
                .args(["--dynamic", "--defined-only"])
                .arg(&path),
            &format!("read {entry_name} dynamic symbols"),
        )
    }

    fn unstripped_symbols(&self, _label: &str, path: &Path) -> Result<String> {
        build::linked_symbols(self.sdk, path)
    }

    fn verify_shader_bundle(&self, world: &str, _entry_name: &str, _bytes: &[u8]) -> Result<()> {
        Err(format!(
            "unexpected shader bundle verification for non-world probe ({world})"
        ))
    }
}

fn verify_options(apk: &Path, app_dir: &Path, pkg: &str) -> HybridVerifyOptions {
    HybridVerifyOptions {
        apk: apk.to_path_buf(),
        app_dir: Some(app_dir.to_path_buf()),
        package_override: Some(pkg.to_owned()),
        ..HybridVerifyOptions::default()
    }
}

fn build_honest_apk(root: &Path, stage: &Path, pkg: &str) -> (PathBuf, PathBuf) {
    let app_dir = stage.join("verify-probe-app");
    fs::create_dir_all(&app_dir).expect("create probe app dir");
    fs::write(app_dir.join("app.contract"), VERIFY_PROBE_APP).expect("write probe contract");
    fs::write(
        app_dir.join("app.json"),
        format!(r#"{{"name":"VerifyProbe","app":{{"name":"VerifyProbe","id":"{pkg}"}}}}"#),
    )
    .expect("write probe app.json");
    let apk_path = stage.join("verify-probe.apk");
    let status = Command::new(root.join("android/hybrid/build.sh"))
        .arg(&app_dir)
        .args(["--out"])
        .arg(&apk_path)
        .args([
            "--pkg",
            pkg,
            "--name",
            "VerifyProbe",
            "--profile",
            "release",
        ])
        .current_dir(root)
        .status()
        .expect("run android/hybrid/build.sh");
    assert!(status.success(), "android/hybrid/build.sh failed: {status}");
    (app_dir, apk_path)
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320u32 & mask);
        }
    }
    !crc
}

fn u16_le(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn u32_le(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

/// Flip one ASCII character inside the probe's string literal in `assets/app.plan` and recompute
/// its ZIP CRC-32 in both local and central headers while preserving Plan structure, ZIP offsets,
/// 16 KiB alignment, and `APK Sig Block 42` framing so only cryptographic v2/v3 signature
/// verification catches the tampering.
fn write_tampered_plan_apk(honest_apk: &Path, out_apk: &Path) {
    let mut bytes = fs::read(honest_apk).expect("read honest APK");
    let eocd = bytes.len().checked_sub(22).expect("APK >= 22 bytes");
    assert_eq!(&bytes[eocd..eocd + 8], b"PK\x05\x06\0\0\0\0", "valid EOCD");
    let count = u16_le(&bytes, eocd + 10) as usize;
    let cd_offset = u32_le(&bytes, eocd + 16) as usize;

    let mut cursor = cd_offset;
    let mut patched = false;
    for _ in 0..count {
        assert_eq!(&bytes[cursor..cursor + 4], b"PK\x01\x02", "central header");
        let method = u16_le(&bytes, cursor + 10);
        let comp_len = u32_le(&bytes, cursor + 20) as usize;
        let name_len = u16_le(&bytes, cursor + 28) as usize;
        let extra_len = u16_le(&bytes, cursor + 30) as usize;
        let comment_len = u16_le(&bytes, cursor + 32) as usize;
        let local_offset = u32_le(&bytes, cursor + 42) as usize;
        let name = &bytes[cursor + 46..cursor + 46 + name_len];
        if name == b"assets/app.plan" {
            assert_eq!(method, 0, "assets/app.plan must be stored uncompressed");
            assert!(comp_len > 0, "assets/app.plan must be non-empty");
            assert_eq!(
                &bytes[local_offset..local_offset + 4],
                b"PK\x03\x04",
                "local header"
            );
            let local_name_len = u16_le(&bytes, local_offset + 26) as usize;
            let local_extra_len = u16_le(&bytes, local_offset + 28) as usize;
            let data_start = local_offset + 30 + local_name_len + local_extra_len;
            let data_end = data_start + comp_len;
            let needle = PROBE_TEXT.as_bytes();
            let offset = bytes[data_start..data_end]
                .windows(needle.len())
                .position(|window| window == needle)
                .expect("probe text literal must exist in assets/app.plan");
            bytes[data_start + offset + needle.len() - 1] ^= 0x01;
            let new_crc = crc32_ieee(&bytes[data_start..data_end]).to_le_bytes();
            bytes[local_offset + 14..local_offset + 18].copy_from_slice(&new_crc);
            bytes[cursor + 16..cursor + 20].copy_from_slice(&new_crc);
            patched = true;
            break;
        }
        cursor += 46 + name_len + extra_len + comment_len;
    }
    assert!(patched, "assets/app.plan entry not found in honest APK");
    fs::write(out_apk, &bytes).expect("write tampered APK");
}

/// Produce a genuinely v3-signed, 16 KiB-aligned APK carrying the local-dev origin rewrite
/// `assets/exact-origin.txt`, which release verification must refuse without `--allow-cleartext`.
fn write_origin_leak_apk(root: &Path, sdk: &sdk::Sdk, stage: &Path, honest_apk: &Path) -> PathBuf {
    let repack = stage.join("origin-repack");
    fs::create_dir_all(repack.join("assets")).expect("create origin repack dir");
    let unsigned = repack.join("unsigned.apk");
    let aligned = repack.join("aligned.apk");
    let signed = stage.join("origin-leak.apk");
    fs::copy(honest_apk, &unsigned).expect("copy honest APK for origin repack");
    fs::write(
        repack.join("assets/exact-origin.txt"),
        "https://probe.invalid\nhttp://127.0.0.1:18080\n",
    )
    .expect("write assets/exact-origin.txt");

    sdk::run(
        sdk.command(&sdk.zip).current_dir(&repack).args([
            "-q",
            "-0",
            "-u",
            "unsigned.apk",
            "assets/exact-origin.txt",
        ]),
        "pack assets/exact-origin.txt into origin-leak APK",
    )
    .expect("zip assets/exact-origin.txt");

    sdk::run(
        sdk.command(&sdk.zipalign)
            .args(["-f", "-P", "16", "4"])
            .arg(&unsigned)
            .arg(&aligned),
        "align origin-leak APK",
    )
    .expect("zipalign origin-leak APK");

    let keystore = root.join("target/android/debug.keystore");
    sdk::run(
        sdk.command(&sdk.apksigner)
            .args(["sign", "--v1-signing-enabled", "false", "--ks"])
            .arg(&keystore)
            .args([
                "--ks-pass",
                "pass:android",
                "--ks-key-alias",
                "exact",
                "--key-pass",
                "pass:android",
                "--out",
            ])
            .arg(&signed)
            .arg(&aligned),
        "sign origin-leak APK",
    )
    .expect("apksigner origin-leak APK");
    signed
}

fn verify_live_launch_on_emulator(emulator: &Emulator, apk: &Path, pkg: &str, dump_path: &str) {
    let serial = &emulator.serial;
    let (ok, out, err) = emulator.adb(&["install", "-R", apk.to_str().unwrap()]);
    assert!(
        ok,
        "honest APK install failed on {serial}: stdout={out:?} stderr={err:?}"
    );
    let _installed = InstalledApk { emulator, pkg };
    let _dump_cleanup = RemoteDumpCleanup {
        emulator,
        path: dump_path,
    };

    let (ok, out, err) = emulator.adb(&[
        "shell",
        "am",
        "start",
        "-W",
        "-n",
        &format!("{pkg}/exact.android.ExactActivity"),
    ]);
    assert!(
        ok,
        "honest APK launch failed on {serial}: stdout={out:?} stderr={err:?}"
    );

    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        let _ = emulator.adb(&["shell", "rm", "-f", dump_path]);
        let (dump_ok, dump_out, _) = emulator.adb(&["shell", "uiautomator", "dump", dump_path]);
        if dump_ok && (dump_out.contains("UI hierchary dumped") || dump_out.contains("dumped to")) {
            let (cat_ok, xml, _) = emulator.adb(&["shell", "cat", dump_path]);
            if cat_ok && launch_xml_matches(&xml, pkg) {
                return;
            }
        }
        thread::sleep(Duration::from_millis(250));
    }
    panic!("timed out waiting for {PROBE_TEXT} from {pkg} on {serial}");
}

fn digest_refusal(installed: bool, output: &str) -> Option<&str> {
    let (_, message) = output.split_once("Failure [")?;
    let refusal = message.trim_end().strip_suffix(']')?;
    (!installed
        && !refusal.contains(['\r', '\n', '[', ']'])
        && refusal.starts_with("INSTALL_PARSE_FAILED_NO_CERTIFICATES: ")
        && refusal.ends_with(": SHA-256 digest of contents did not verify"))
    .then_some(refusal)
}

mod host_checks {
    use super::*;

    #[test]
    fn only_package_manager_digest_refusals_qualify() {
        let refusal = "INSTALL_PARSE_FAILED_NO_CERTIFICATES: Failed to collect certificates from /data/app/vmdl123.tmp/base.apk using APK Signature Scheme v3: SHA-256 digest of contents did not verify";
        let failure = format!(
            "Performing Streamed Install\nadb: failed to install probe.apk: Failure [{refusal}]\n\n"
        );
        assert_eq!(digest_refusal(false, &failure), Some(refusal));
        assert_eq!(digest_refusal(true, &failure), None);

        for output in [
            "adb: failed to install probe.apk: Failure [INSTALL_FAILED_INSUFFICIENT_STORAGE]",
            "Failure [INSTALL_FAILED_UPDATE_INCOMPATIBLE: SHA-256 digest of contents did not verify]",
            "Failure [INSTALL_PARSE_FAILED_NO_CERTIFICATES: No certificates found]",
            "Failure [INSTALL_PARSE_FAILED_NO_CERTIFICATES: No certificates found]\nFailure [INSTALL_FAILED_INVALID_APK: SHA-256 digest of contents did not verify]",
            "Failed to verify the device connection",
            "error reading digest file",
            "",
        ] {
            assert_eq!(digest_refusal(false, output), None, "{output}");
        }
    }

    #[test]
    fn keyguard_display_ready_scopes_showing_under_keyguard_delegate() {
        let ready = r#"
    WakeGestureListener
      mSensor=null
    KeyguardServiceDelegate
      showing=false
      screenState=SCREEN_STATE_ON
      KeyguardStateMonitor
        showing=true
    OtherSection
      showing=true
"#;
        assert!(keyguard_display_ready(ready));

        let locked_with_unrelated_showing_false = r#"
    KeyguardServiceDelegate
      showing=true
      screenState=SCREEN_STATE_ON
    OtherSection
      showing=false
"#;
        assert!(!keyguard_display_ready(locked_with_unrelated_showing_false));

        let asleep = r#"
    KeyguardServiceDelegate
      showing=false
      screenState=SCREEN_STATE_OFF
"#;
        assert!(!keyguard_display_ready(asleep));
    }

    #[test]
    fn compatible_arm64_api_rejects_old_or_non_arm64_emulators() {
        assert_eq!(
            compatible_arm64_api("36\r\n", "arm64-v8a", "arm64-v8a"),
            Some((36, "arm64-v8a".to_owned()))
        );
        assert_eq!(
            compatible_arm64_api("29", "arm64-v8a,armeabi-v7a", "arm64-v8a"),
            Some((29, "arm64-v8a".to_owned()))
        );
        assert_eq!(compatible_arm64_api("28", "arm64-v8a", "arm64-v8a"), None);
        assert_eq!(compatible_arm64_api("36", "x86_64,x86", "x86_64"), None);
        assert_eq!(compatible_arm64_api("", "arm64-v8a", "arm64-v8a"), None);
    }

    #[test]
    fn launch_xml_requires_matching_probe_package_and_text_on_same_node() {
        let (generated_pkg, generated_dump) = unique_probe_ids();
        assert_eq!(
            hybrid_verify::normalize_package(&generated_pkg).as_deref(),
            Ok(generated_pkg.as_str())
        );
        assert!(generated_pkg.split('.').all(|part| {
            part.starts_with(|ch: char| ch.is_ascii_alphabetic())
                && part.bytes().all(|b| b.is_ascii_alphanumeric())
        }));
        assert!(generated_dump.starts_with("/sdcard/exact-verify-probe-"));

        let pkg = "org.exact.verifyprobe.r42n1";
        let good = format!(
            r#"<hierarchy><node index="0" text="{PROBE_TEXT}" package="{pkg}" /></hierarchy>"#
        );
        assert!(launch_xml_matches(&good, pkg));

        let wrong_pkg = format!(
            r#"<hierarchy><node index="0" text="{PROBE_TEXT}" package="com.other.app" /></hierarchy>"#
        );
        assert!(!launch_xml_matches(&wrong_pkg, pkg));

        let split_across_nodes = format!(
            r#"<hierarchy><node index="0" text="" package="{pkg}" /><node index="1" text="{PROBE_TEXT}" package="com.other.app" /></hierarchy>"#
        );
        assert!(!launch_xml_matches(&split_across_nodes, pkg));
    }
}

#[test]
#[ignore = "requires an attached Android emulator and Android SDK"]
fn android_verifier_refuses_deficient_apks_and_catches_fail_open_seed() {
    if let Err(reason) = run_probe() {
        eprintln!("Android emulator unavailable (exit 77): {reason}");
        std::process::exit(77);
    }
}

fn run_probe() -> std::result::Result<(), &'static str> {
    let emulator = pick_available_device()?;
    let root = workspace().expect("resolve workspace root");
    let sdk = sdk::Sdk::for_verification(None).expect("resolve Android SDK");
    let stage = tempfile::Builder::new()
        .prefix("exact-android-verifier-defect-")
        .tempdir()
        .expect("create temp stage dir");
    let (pkg, dump_path) = unique_probe_ids();

    let (app_dir, honest_apk) = build_honest_apk(&root, stage.path(), &pkg);
    let honest_sizes = verify_hybrid_apk(&verify_options(&honest_apk, &app_dir, &pkg))
        .expect("honest APK verification failed");
    assert!(
        honest_sizes.android_library > 0 && honest_sizes.signature > 0 && honest_sizes.plan > 0,
        "honest APK sizes must report packaged artifacts: {honest_sizes:?}"
    );
    emulator.require_accessible()?;
    emulator.require_display_ready()?;
    verify_live_launch_on_emulator(&emulator, &honest_apk, &pkg, &dump_path);

    let missing_dir = stage.path().join("missing-app-dir");
    let missing_err = verify_hybrid_apk(&verify_options(&honest_apk, &missing_dir, &pkg))
        .expect_err("missing --app-dir must fail closed");
    assert!(
        missing_err.contains("does not exist or is not a directory"),
        "missing --app-dir returned unexpected error: {missing_err:?}"
    );

    let origin_leak_apk = write_origin_leak_apk(&root, &sdk, stage.path(), &honest_apk);
    let origin_err = verify_hybrid_apk(&verify_options(&origin_leak_apk, &app_dir, &pkg))
        .expect_err("origin-leak APK must fail closed without --allow-cleartext");
    assert!(
        origin_err.contains("local-dev origin rewrite")
            && origin_err.contains("assets/exact-origin.txt"),
        "origin-leak APK returned unexpected error: {origin_err:?}"
    );

    let tampered_apk = stage.path().join("tampered-plan.apk");
    write_tampered_plan_apk(&honest_apk, &tampered_apk);
    let tampered_opts = verify_options(&tampered_apk, &app_dir, &pkg);
    let tampered_err =
        verify_hybrid_apk(&tampered_opts).expect_err("unseeded verifier must refuse tampered APK");
    assert!(
        tampered_err.contains("verify APK signature failed"),
        "unseeded verifier returned unexpected error for tampered APK: {tampered_err:?}"
    );

    let expected = hybrid_verify::resolve_expectations(&tampered_opts)
        .expect("resolve expectations for tampered APK");
    let tampered_bytes = fs::read(&tampered_apk).expect("read tampered APK");
    let fail_open_scratch = tempfile::tempdir().expect("create fail-open scratch dir");
    let fail_open = FailOpenSignatureTools {
        sdk: &sdk,
        apk: &tampered_apk,
        scratch: fail_open_scratch.path(),
    };
    let seeded_sizes =
        hybrid_verify::verify_hybrid_with(&tampered_bytes, &tampered_opts, &expected, &fail_open)
            .expect(
            "seeded fail-open verifier must produce a dishonest success receipt to test refusal",
        );
    assert!(
        seeded_sizes.android_library > 0,
        "seeded fail-open receipt must report a packaged library: {seeded_sizes:?}"
    );

    emulator.require_accessible()?;
    let (install_ok, install_out, install_err) =
        emulator.adb(&["install", "-R", tampered_apk.to_str().unwrap()]);
    let _guard = install_ok.then(|| InstalledApk {
        emulator: &emulator,
        pkg: &pkg,
    });
    let combined = format!("{install_out}\n{install_err}");
    let refusal = digest_refusal(install_ok, &combined).unwrap_or_else(|| {
        panic!("expected a PackageManager digest refusal, installed={install_ok}: {combined:?}")
    });
    let api = emulator.api;
    let abi = &emulator.abi;
    eprintln!(
        "seed refused: android-verifier-fail-open :: verifier accepted a modified APK rejected by PackageManager on Android API {api} ({abi}): {refusal}"
    );
    Ok(())
}
