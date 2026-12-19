#[path = "support/lookup.rs"]
mod lookup;
use exact_toolchain::{
    component_entry, digest, install_pinned, Component, Fetch, File, Manifest, TARGET,
};
use flate2::{write::GzEncoder, Compression};
use lookup::{core_entry, core_name};
use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    process::{Command, Output},
    time::Instant,
};

#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};

const LINUX: &str = "x86_64-unknown-linux-gnu";
const MAC: &str = "aarch64-apple-darwin";
const BOOTSTRAP: &str = env!("CARGO_BIN_EXE_exact-bootstrap");
const CORE: &[u8] = b"#!/bin/sh\nprintf 'target fixture ran\\n'\n";

fn stage(root: &Path) {
    for dir in ["origin", "app"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    lookup::stage(&root.join("input").join(core_entry()));
}

fn launch(root: &Path, hash: &str, flags: &[&str], lookup: &str) -> Output {
    fs::write(
        root.join("app/app.json"),
        serde_json::json!({"toolchain": format!("sha256:{hash}")}).to_string(),
    )
    .unwrap();
    Command::new(BOOTSTRAP)
        .arg(root.join("app"))
        .arg(root.join("origin"))
        .arg(root.join("cache"))
        .arg("--airgapped-origin")
        .args(flags)
        .args(["--", lookup])
        .env("PATH", root.join("app"))
        .env("EXACT_TOOLCHAIN_WORK_COUNTS", "1")
        .output()
        .unwrap()
}

// The temp directory, pin and archive names are ASCII even when Windows writes
// the user's profile path in the console code page.
fn assert_lookup(output: &Output, root: &Path, hash: &str, entry: &str) {
    assert!(output.status.success(), "{output:?}");
    let expected = Path::new(root.file_name().unwrap())
        .join("cache")
        .join(hash)
        .join(entry);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut matches = stdout.lines();
    assert!(
        matches
            .next()
            .is_some_and(|found| Path::new(found).ends_with(&expected))
            && matches.next().is_none(),
        "expected one match for {}, got {stdout:?}",
        expected.display(),
    );
}

fn packed(root: &Path, target: &str) -> Output {
    let parts = root.join("parts.json");
    fs::write(&parts, "{}").unwrap();
    Command::new(BOOTSTRAP)
        .arg("pack")
        .arg(root.join("input"))
        .args(["a".repeat(40), target.into()])
        .arg(root.join("origin"))
        .arg("core")
        .arg(parts)
        .output()
        .unwrap()
}

// A valid pinned archive except for its chosen target field.
fn archived(root: &Path, target: Option<&str>) -> String {
    let mut manifest = serde_json::to_value(Manifest {
        version: 2,
        commit: "a".repeat(40),
        target: target.unwrap_or_default().into(),
        files: BTreeMap::from([(
            "bin/exact".into(),
            File {
                sha256: digest(CORE),
                bytes: CORE.len() as u64,
                executable: true,
            },
        )]),
        component: Component::Core,
        parts: BTreeMap::new(),
    })
    .unwrap();
    if target.is_none() {
        manifest.as_object_mut().unwrap().remove("target");
    }
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    for (name, data, mode) in [
        ("bin/exact", CORE, 0o755),
        (
            "manifest.json",
            &serde_json::to_vec(&manifest).unwrap(),
            0o644,
        ),
    ] {
        let mut header = tar::Header::new_ustar();
        header.set_size(data.len() as u64);
        header.set_mode(mode);
        header.set_cksum();
        tar.append_data(&mut header, name, data).unwrap();
    }
    let bytes = tar.into_inner().unwrap().finish().unwrap();
    let hash = digest(&bytes);
    fs::write(root.join("origin").join(format!("{hash}.tar.gz")), bytes).unwrap();
    hash
}

#[test]
fn native_pack_launches() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    stage(root);
    let pack = packed(root, TARGET);
    assert!(
        pack.status.success(),
        "{}",
        String::from_utf8_lossy(&pack.stderr)
    );
    let record: serde_json::Value = serde_json::from_slice(&pack.stdout).unwrap();
    let hash = record["hash"].as_str().unwrap();
    let run = launch(root, hash, &[], core_name());
    assert_lookup(&run, root, hash, core_entry());
}

#[test]
fn linux_archive_keeps_its_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let core = tmp.path().join("input/bin/exact");
    fs::create_dir_all(core.parent().unwrap()).unwrap();
    fs::write(&core, CORE).unwrap();
    #[cfg(unix)]
    fs::set_permissions(core, fs::Permissions::from_mode(0o755)).unwrap();
    let pack = packed(tmp.path(), LINUX);
    if cfg!(windows) {
        assert!(!pack.status.success());
        assert!(String::from_utf8_lossy(&pack.stderr).contains("toolchain.unsupported-host"));
        return;
    }
    assert!(pack.status.success(), "{pack:?}");
    let record: serde_json::Value = serde_json::from_slice(&pack.stdout).unwrap();
    assert_eq!(
        record["hash"],
        "8b8929b461ed6378ceeac000dfab349d3c708ad3e782126bf8722de89d984e1c"
    );
}

#[test]
fn seeded_foreign_target_is_named_before_core_runs() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    stage(root);
    let foreign = if TARGET == MAC { LINUX } else { MAC };
    let hash = archived(root, Some(foreign));
    let remedy = "run the bootstrap built for the pack's target or pin a pack built for this host";
    let assert_refused = |flags: &[&str]| {
        let run = launch(root, &hash, flags, core_name());
        let refusal = String::from_utf8_lossy(&run.stderr);
        assert!(
            run.status.code() == Some(3)
                && run.stdout.is_empty()
                && refusal.contains(foreign)
                && refusal.contains(TARGET)
                && refusal.contains(remedy),
            "{run:?}"
        );
    };
    assert_refused(&[]);
    assert!(!root.join("cache").join(&hash).exists());
    assert!(!root.join("app/.exact").exists());
    // A copied, complete entry has the same admission rule as a fetching launch.
    let other_app = root.join("other");
    fs::create_dir(&other_app).unwrap();
    install_pinned(
        &Fetch {
            hash: hash.clone(),
            target: foreign.into(),
            origin: root.join("origin").to_str().unwrap().into(),
            cache: root.join("cache"),
        },
        &other_app,
        false,
        true,
    )
    .unwrap();
    assert_refused(&[]);
    assert_refused(&["--verify"]);
    assert!(!root.join("app/.exact").exists());
}

#[test]
#[cfg(debug_assertions)]
fn warm_admission_hashes_no_payload() {
    for size in [8192, 65536] {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        stage(root);
        fs::write(root.join("input/payload"), vec![b'x'; size]).unwrap();
        let pack = packed(root, TARGET);
        assert!(pack.status.success(), "{pack:?}");
        let record: serde_json::Value = serde_json::from_slice(&pack.stdout).unwrap();
        let hash = record["hash"].as_str().unwrap();
        let cold = launch(root, hash, &[], core_name());
        assert_lookup(&cold, root, hash, core_entry());
        let started = Instant::now();
        let warm = launch(root, hash, &[], core_name());
        let elapsed = started.elapsed();
        assert!(warm.status.success(), "{warm:?}");
        assert_eq!(warm.stdout, cold.stdout);
        let work = String::from_utf8_lossy(&warm.stderr);
        assert!(work.contains("fetched_bytes=0"), "{work}");
        assert!(
            !work.contains("toolchain-hash "),
            "warm admission hashed payload: {work}"
        );
        println!("{size} retained bytes: 0 payload bytes hashed, {elapsed:?}");
    }
}

#[test]
fn seeded_unknown_or_missing_target_is_named() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    stage(root);
    let unknown = "unknown-fixture-target";
    let pack = packed(root, unknown);
    assert!(!pack.status.success());
    assert!(
        String::from_utf8_lossy(&pack.stderr).contains(unknown),
        "{pack:?}"
    );
    for (target, name) in [(Some(unknown), unknown), (None, "missing field `target`")] {
        let run = launch(root, &archived(root, target), &[], core_name());
        assert!(!run.status.success() && run.stdout.is_empty(), "{run:?}");
        assert!(
            String::from_utf8_lossy(&run.stderr).contains(name),
            "{run:?}"
        );
    }
}

#[test]
fn installed_managed_compiler_is_on_the_bootstrapped_path() {
    use exact_toolchain::{pack_component, Pack, Part};
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    stage(&root);
    let managed = component_entry(Component::ManagedRust, TARGET);
    let compiler = Path::new(managed).file_name().unwrap().to_str().unwrap();
    let stage = root.join("managed");
    lookup::stage(&stage.join(managed));
    let mut request = Pack {
        directory: stage,
        origin: root.join("origin"),
        target: exact_toolchain::TARGET.into(),
        commit: "a".repeat(40),
    };
    let rust = pack_component(&request, Component::ManagedRust, BTreeMap::new()).unwrap();
    request.directory = root.join("input");
    let pins = BTreeMap::from([(
        "managed-rust".into(),
        Part {
            sha256: rust.hash.clone(),
            archive_bytes: rust.archive_bytes,
        },
    )]);
    let core = pack_component(&request, Component::Core, pins).unwrap();
    let (cache, app) = (root.join("cache"), root.join("app"));
    let cold = launch(&root, &core.hash, &[], compiler);
    assert!(!cold.status.success(), "{cold:?}");
    assert!(String::from_utf8_lossy(&cold.stderr).contains("toolchain: fetched_bytes="));
    assert!(!cache.join(&rust.hash).exists());
    let fetch = Fetch {
        hash: rust.hash,
        cache,
        origin: request.origin.display().to_string(),
        target: request.target,
    };
    install_pinned(&fetch, &app, true, true).unwrap();
    let result = launch(&root, &core.hash, &["--verify"], compiler);
    assert_lookup(&result, &root, &fetch.hash, managed);
}

#[test]
fn real_host_bootstrap_binary_passes_payload_verification() {
    let bytes = fs::read(BOOTSTRAP).expect("read compiled exact-bootstrap binary");
    exact_toolchain::payload::verify_host_executable(
        &bytes,
        exact_toolchain::TARGET,
        "bin/exact-bootstrap",
    )
    .expect("real host exact-bootstrap binary must pass ABI verification");

    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir_all(root.join("good/bin")).unwrap();
    let real_bin = root.join("good").join(core_entry());
    // Changing the link count during another test's launch can abort exec on macOS.
    fs::copy(BOOTSTRAP, &real_bin).unwrap();
    #[cfg(unix)]
    assert_eq!(fs::metadata(&real_bin).unwrap().nlink(), 1);

    let verify_ok = Command::new(BOOTSTRAP)
        .args(["verify-payload", "core", exact_toolchain::TARGET])
        .arg(root.join("good"))
        .output()
        .unwrap();
    assert!(
        verify_ok.status.success(),
        "verify-payload should accept real host binary: {}",
        String::from_utf8_lossy(&verify_ok.stderr)
    );

    let managed = root.join("managed");
    let compiler = managed.join(component_entry(Component::ManagedRust, TARGET));
    fs::create_dir_all(compiler.parent().unwrap()).unwrap();
    fs::rename(real_bin, &compiler).unwrap();
    let verify_compiler = || {
        exact_toolchain::payload::verify_directory(
            Component::ManagedRust,
            &managed,
            exact_toolchain::TARGET,
            true,
        )
    };
    #[cfg(unix)]
    {
        fs::set_permissions(&compiler, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            verify_compiler().unwrap_err().code,
            "toolchain.payload-invalid"
        );
        fs::set_permissions(&compiler, fs::Permissions::from_mode(0o755)).unwrap();
    }
    verify_compiler().unwrap();

    // A shell script staged in bin/exact must be refused by verify-payload.
    let invalid = root.join("input").join(core_entry());
    fs::create_dir_all(invalid.parent().unwrap()).unwrap();
    fs::write(invalid, CORE).unwrap();
    let verify_bad = Command::new(BOOTSTRAP)
        .args(["verify-payload", "core", exact_toolchain::TARGET])
        .arg(root.join("input"))
        .output()
        .unwrap();
    assert!(
        !verify_bad.status.success(),
        "verify-payload must refuse dummy shell script"
    );
    assert!(
        String::from_utf8_lossy(&verify_bad.stderr).contains("toolchain.payload-invalid"),
        "{}",
        String::from_utf8_lossy(&verify_bad.stderr)
    );
}

#[test]
fn seeded_elf64_multiple_pt_dynamic_headers_are_refused() {
    // Minimal ELF64 with 1 PT_LOAD + 2 PT_DYNAMIC program headers:
    // header 0 has DT_RPATH (15), header 1 has only DT_NULL (0).
    let mut elf = vec![0u8; 512];
    elf[0..4].copy_from_slice(b"\x7fELF");
    elf[4] = 2; // ELFCLASS64
    elf[5] = 1; // ELFDATA2LSB
    elf[6] = 1; // EV_CURRENT
    elf[16..18].copy_from_slice(&3u16.to_le_bytes()); // ET_DYN
    elf[18..20].copy_from_slice(&62u16.to_le_bytes()); // EM_X86_64
    elf[20..24].copy_from_slice(&1u32.to_le_bytes()); // EV_CURRENT
    elf[32..40].copy_from_slice(&64u64.to_le_bytes()); // e_phoff = 64
    elf[54..56].copy_from_slice(&56u16.to_le_bytes()); // e_phentsize = 56
    elf[56..58].copy_from_slice(&3u16.to_le_bytes()); // e_phnum = 3

    let write_phdr =
        |buf: &mut [u8], idx: usize, p_type: u32, off: u64, vaddr: u64, sz: u64, align: u64| {
            let base = 64 + idx * 56;
            buf[base..base + 4].copy_from_slice(&p_type.to_le_bytes());
            buf[base + 8..base + 16].copy_from_slice(&off.to_le_bytes());
            buf[base + 16..base + 24].copy_from_slice(&vaddr.to_le_bytes());
            buf[base + 32..base + 40].copy_from_slice(&sz.to_le_bytes());
            buf[base + 40..base + 48].copy_from_slice(&sz.to_le_bytes());
            buf[base + 48..base + 56].copy_from_slice(&align.to_le_bytes());
        };
    write_phdr(&mut elf, 0, 1, 0, 0, 512, 4096); // PT_LOAD
    write_phdr(&mut elf, 1, 2, 256, 256, 32, 8); // PT_DYNAMIC 0 (DT_RPATH + DT_NULL)
    write_phdr(&mut elf, 2, 2, 320, 320, 16, 8); // PT_DYNAMIC 1 (empty DT_NULL)

    // PT_DYNAMIC 0 at 256: DT_RPATH (tag=15, val=0), DT_NULL (tag=0, val=0).
    elf[256..264].copy_from_slice(&15i64.to_le_bytes());
    // PT_DYNAMIC 1 at 320: DT_NULL (tag=0, val=0) already zeroed.

    let err = exact_toolchain::payload::verify_host_executable(
        &elf,
        "x86_64-unknown-linux-gnu",
        "bin/exact",
    )
    .expect_err("multiple PT_DYNAMIC program headers must be refused");
    assert_eq!(err.code, "toolchain.payload-invalid");
    assert!(err.reason.contains("multiple PT_DYNAMIC"), "{}", err.reason);
}

#[test]
fn seeded_native_build_parts_match_the_build_machine() {
    for (name, entry) in [
        ("android-builder", "android/hybrid/build.sh"),
        ("macos-host", "macos/index.json"),
    ] {
        let part = Component::from_part_name(name).expect("native builder part");
        assert_eq!(component_entry(part, MAC), entry);
        assert!(part.accepts_host_target(MAC, MAC).is_ok());
        assert!(part.accepts_host_target(MAC, LINUX).is_err());
        assert!(part
            .accepts_host_target("aarch64-linux-android", MAC)
            .is_err());
        if name == "macos-host" {
            assert!(part.validate_pack_target(LINUX).is_err());
        }
    }
}
