#[path = "hourly/mod.rs"]
mod hourly;
use exact_apple_tool::{
    build::{self, Options, Product},
    root, Result,
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs, io,
    os::{fd::AsRawFd, unix::process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    time::Instant,
};

fn files(base: &Path, dir: &Path, result: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(base, &path, result);
        } else {
            result.insert(
                path.strip_prefix(base).unwrap().display().to_string(),
                format!("{:x}", Sha256::digest(fs::read(path).unwrap())),
            );
        }
    }
}
fn compare(left: &serde_json::Value, right: &serde_json::Value) -> Vec<String> {
    let mut errors = vec![];
    for app in ["hello", "notes"] {
        let a = &left[app]["files"];
        let b = &right[app]["files"];
        for key in a
            .as_object()
            .unwrap()
            .keys()
            .chain(b.as_object().unwrap().keys())
        {
            if a[key] != b[key] {
                errors.push(format!("{app}/{key}: {} != {}", a[key], b[key]));
            }
        }
    }
    errors.sort();
    errors.dedup();
    errors
}
#[test]
fn changed_bundle_byte_is_refused() {
    let original = serde_json::json!({"hello":{"files":{"Hello":"a","hello.plan":"b"}},"notes":{"files":{"Hello":"c"}}});
    assert!(compare(&original, &original).is_empty());
    for file in ["Hello", "hello.plan"] {
        let mut seed = original.clone();
        seed["hello"]["files"][file] = "changed-byte".into();
        assert_eq!(compare(&original, &seed).len(), 1);
    }
}

#[cfg(target_os = "macos")]
fn install_icon_link_tools(tools: &Path) {
    use std::os::unix::fs::PermissionsExt;

    // Run the direct linker and bundle ledger with stand-ins for the native tools.
    let tool = |name: &str, body: &str| {
        let path = tools.join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    };
    tool(
        "cargo",
        r#"
touch "$EXACT_APPLE_TOOLS/session.a"
printf '{"reason":"compiler-artifact","target":{"name":"exact_apple_session"},"filenames":["%s/session.a"]}\n' "$EXACT_APPLE_TOOLS"
"#,
    );
    tool(
        "codesign",
        r#"
if [ -f "$4/Assets.car" ]; then
    name=$(plutil -extract CFBundleIcons.CFBundlePrimaryIcon.CFBundleIconName raw -o - "$4/Info.plist")
    test "$name" = AppIcon
fi
"#,
    );
    tool(
        "xcrun",
        r#"
case "$1" in
  actool)
    while [ "$#" -gt 0 ]; do
      case "$1" in
        --platform) platform=$2 ;;
        --minimum-deployment-target) minimum=$2 ;;
        --app-icon) name=$2 ;;
        *.xcassets) catalog=$1 ;;
        --compile) bundle=$2 ;;
      esac
      shift
    done
    cmp icon.png "$catalog/$name.appiconset/Icon.png"
    touch "$bundle/StandaloneIcon.png"
    if [ -f omit-catalog ]; then exit 0; fi
    echo "$platform $minimum" > "$bundle/Assets.car" ;;
  --sdk)
    if [ "$3" = --show-sdk-path ]; then echo "$EXACT_APPLE_TOOLS"; exit 0; fi
    sdk=$2
    compiler=$3
    while [ "$1" != -o ]; do shift; done
    if [ "$sdk" = iphonesimulator ]; then echo org.exact.skeleton > "$2"; else touch "$2"; fi
    if [ "$compiler" = swiftc ]; then touch "$(dirname "$2")/../link.map"; fi ;;
  nm|strip|swiftc) ;;
  *) exit 1 ;;
esac
"#,
    );
}

#[cfg(target_os = "macos")]
#[test]
fn direct_links_publish_only_the_declared_app_icon() {
    let temp = tempfile::tempdir().unwrap();
    let tools = temp.path();
    install_icon_link_tools(tools);
    let app = tools.join("food");
    fs::create_dir(&app).unwrap();
    fs::copy(
        root().join("apps/frame/assets/frame.png"),
        app.join("icon.png"),
    )
    .unwrap();
    let source = app.join("app.contract");
    fs::write(&source, "component App:\n  view:\n    text \"Food\"\n").unwrap();

    let write_icon = |size: &str| {
        let json = serde_json::json!({
            "app": {"name": "Food", "id": "io.example.food"},
            "icons": [{"src": "icon.png", "sizes": size, "type": "image/png"}],
            "host": {"ios": {"minimumOS": "17.0"}}
        });
        fs::write(app.join("app.json"), json.to_string()).unwrap();
    };
    let link = |target: &str, owner: &str| {
        Command::new(env!("CARGO_BIN_EXE_exact-apple-tool"))
            .current_dir(&app)
            .args(["build", target, "core", "--app"])
            .arg(if target == "device" {
                Path::new("app.contract")
            } else {
                &source
            })
            .env(
                "PATH",
                std::env::join_paths([tools, Path::new("/usr/bin"), Path::new("/bin")]).unwrap(),
            )
            .env("EXACT_APPLE_TOOLS", tools)
            .env("EXACT_HOURLY_PRODUCTS", tools)
            .env("EXACT_DEVICE_ICON_OWNER", owner)
            .env_remove("EXACT_DEVICE_DSYM")
            .env_remove("EXACT_HOURLY_SHARED_PRODUCTS")
            .output()
            .unwrap()
    };
    let build = |target: &str, owner: &str| {
        let output = link(target, owner);
        assert!(output.status.success(), "{output:?}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        PathBuf::from(report["result"]["bundle"].as_str().unwrap())
    };
    let check = |target: &str, sdk: &str| {
        let bundle = build(target, "linker");
        let plist = fs::read_to_string(bundle.join("Info.plist")).unwrap();
        assert!(
            plist.contains("<key>CFBundleIconName</key><string>AppIcon</string>"),
            "{plist}"
        );
        let catalog = fs::read_to_string(bundle.join("Assets.car")).unwrap();
        assert_eq!(catalog.trim(), format!("{sdk} 17.0"));
        assert!(bundle.join("StandaloneIcon.png").is_file());
        bundle
    };

    write_icon("1024x1024");
    let simulator = check("simulator", "iphonesimulator");
    let device = check("device", "iphoneos");

    fs::write(app.join("omit-catalog"), "").unwrap();
    let failure = link("device", "linker");
    assert!(!failure.status.success());
    assert!(String::from_utf8_lossy(&failure.stdout).contains("did not produce an app icon"));
    assert!(!device.join("StandaloneIcon.png").exists());

    let check_no_icon = |bundle: &Path| {
        assert!(!bundle.join("Assets.car").exists());
        assert!(!bundle.join("StandaloneIcon.png").exists());
        assert!(!fs::read_to_string(bundle.join("Info.plist"))
            .unwrap()
            .contains("CFBundleIcons"));
    };
    assert_eq!(build("device", "xcode"), device);
    check_no_icon(&device);
    write_icon("512x512");
    assert_eq!(build("simulator", "linker"), simulator);
    check_no_icon(&simulator);
}

#[test]
#[ignore = "builds the real device catalogues and captures complete unsigned bundles"]
fn capture_device_products() -> Result<()> {
    let Some(destination) = std::env::var_os("EXACT_PATH_PRODUCTS") else {
        return Ok(());
    };
    let started = Instant::now();
    build::prebuild(false)?;
    let elapsed = started.elapsed();
    eprintln!("second checkout catalogue: {elapsed:?}");
    if std::env::var_os("EXACT_TEST_WARM_CATALOGUE").is_some() {
        assert!(
            elapsed < std::time::Duration::from_secs(20),
            "warm catalogue took {elapsed:?}"
        );
        assert!(
            !root().join("target/skelios/catalogue-build").exists(),
            "the warm checkout compiled archives"
        );
    }
    let started = Instant::now();
    let destination = Path::new(&destination);
    let mut products = write_device_products(destination)?;
    let session = build::catalogue_archive(false, "rust", "session")?;
    let catalogue = session.ancestors().nth(4).unwrap();
    let mut archives = BTreeMap::new();
    files(catalogue, catalogue, &mut archives);
    archives.remove("stamp");
    products["archives"] = serde_json::json!(archives);
    fs::write(destination, serde_json::to_vec_pretty(&products).unwrap()).unwrap();
    eprintln!(
        "second checkout links and bundle hashes: {:?}",
        started.elapsed()
    );
    Ok(())
}

fn write_device_products(destination: &Path) -> Result<serde_json::Value> {
    let mut products = serde_json::json!({});
    for app in ["hello", "notes"] {
        let product: Product = build::build_app(
            Options {
                simulator: false,
                development: false,
                reference: false,
            },
            app,
        )?;
        fs::copy(
            &product.executable,
            destination.with_extension(format!("{app}.bin")),
        )
        .unwrap();
        let mut hashes = BTreeMap::new();
        files(&product.bundle, &product.bundle, &mut hashes);
        products[app] = serde_json::json!({"product":product,"files":hashes});
    }
    fs::write(destination, serde_json::to_vec_pretty(&products).unwrap()).unwrap();
    Ok(products)
}
fn checked(command: &mut Command) {
    let status = command.status().unwrap();
    assert!(status.success(), "{command:?}: {status}");
}
#[cfg(target_os = "macos")]
fn catalogue_log(log: &str, restored: usize, total: usize) -> std::result::Result<(), String> {
    let wanted = format!("Apple device catalogue restored {restored}/{total} archives");
    let mut builds: Vec<_> = log
        .lines()
        .filter_map(|line| line.strip_prefix("Apple device catalogue builds "))
        .map(|path| path.rsplit('/').next().unwrap())
        .collect();
    let count = builds.len();
    if count != total - restored || log.lines().filter(|line| *line == wanted).count() != 1 {
        return Err(format!(
            "expected {wanted:?} and {} builds; saw {count} builds",
            total - restored
        ));
    }
    if (restored, total) == (1, 7) {
        builds.sort_unstable();
        if builds
            != [
                "libexact_apple_image_reports.a",
                "libexact_apple_images.a",
                "libexact_apple_images_shown.a",
                "libexact_apple_inputs.a",
                "libexact_apple_shown.a",
                "libexact_apple_transport.a",
            ]
        {
            return Err(format!(
                "wrong base archives built after the carrier edit: {builds:?}"
            ));
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[test]
fn catalogue_log_refuses_an_archive_build_on_a_warm_checkout() {
    let warm = "Apple device catalogue restored 50/50 archives";
    catalogue_log(warm, 50, 50).unwrap();
    let seed = format!(
        "Apple device catalogue builds rust/aarch64-apple-ios/release/libexact_apple_session.a\n{warm}"
    );
    assert!(catalogue_log(&seed, 50, 50)
        .unwrap_err()
        .contains("saw 1 builds"));
    assert!(catalogue_log("Finished release in 85s", 50, 50)
        .unwrap_err()
        .contains("restored 50/50"));
}

#[cfg(target_os = "macos")]
#[test]
fn carrier_check_refuses_a_build_of_the_unchanged_session() {
    let seed = "\
Apple device catalogue builds libexact_apple_image_reports.a
Apple device catalogue builds libexact_apple_images.a
Apple device catalogue builds libexact_apple_images_shown.a
Apple device catalogue builds libexact_apple_inputs.a
Apple device catalogue builds libexact_apple_shown.a
Apple device catalogue builds libexact_apple_session.a
Apple device catalogue restored 1/7 archives";
    let control = seed.replace("libexact_apple_session.a", "libexact_apple_transport.a");
    catalogue_log(&control, 1, 7).unwrap();
    assert!(catalogue_log(seed, 1, 7)
        .unwrap_err()
        .contains("wrong base archives"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_missing_catalogue_seed_preserves_the_unavailable_exit() {
    use std::os::unix::process::ExitStatusExt;
    assert!(catalogue_unavailable(std::process::ExitStatus::from_raw(
        77 << 8
    )));
    assert!(!catalogue_unavailable(std::process::ExitStatus::from_raw(
        91 << 8
    )));
}

#[cfg(target_os = "macos")]
fn catalogue_unavailable(status: std::process::ExitStatus) -> bool {
    status.code() == Some(77)
}

#[cfg(target_os = "macos")]
fn compiler_probe(command: &mut Command, target: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let probe = target.join("catalogue-probe");
    fs::create_dir_all(&probe).unwrap();
    let cargo = probe.join("cargo");
    fs::write(&cargo, "#!/bin/sh\nif [ \"$1\" = rustc ]; then\n  echo 'a warm catalogue attempted to compile an archive' >&2; exit 91\nfi\nexec \"$EXACT_TEST_CATALOGUE_CARGO\" \"$@\"\n").unwrap();
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).unwrap();
    let real = exact_apple_tool::run(
        "sh",
        &exact_apple_tool::strings(&["-c", "command -v cargo"]),
    )
    .unwrap();
    let path = std::env::var_os("PATH").unwrap();
    let path =
        std::env::join_paths(std::iter::once(probe).chain(std::env::split_paths(&path))).unwrap();
    command
        .env("EXACT_TEST_CATALOGUE_CARGO", real)
        .env("PATH", path);
}

#[cfg(target_os = "macos")]
fn capture_reuse(
    checkout: &Checkout,
    snapshot: &Path,
    phase: &str,
    hashes: &Path,
) -> std::process::Output {
    let target = checkout.path.join("target");
    let mut cargo = checkout.command("cargo");
    cargo
        .env("CARGO_TARGET_DIR", &target)
        .env("EXACT_HOURLY_PRIVATE_TARGET", &target)
        .args([
            "test",
            "--offline",
            "-p",
            "exact-apple-tool",
            "--lib",
            "--no-run",
            "--message-format=json",
        ]);
    let output = cargo.output().unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let binaries: Vec<_> = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| {
            let artifact: serde_json::Value = serde_json::from_str(line).unwrap();
            (artifact["target"]["name"] == "exact_apple_tool"
                && artifact["profile"]["test"] == true)
                .then(|| artifact["executable"].as_str().unwrap().to_owned())
        })
        .collect();
    let [binary] = binaries.as_slice() else {
        panic!("expected one catalogue test executable, got {binaries:?}");
    };
    let mut command = checkout.command(binary);
    command
        .args([
            "--ignored",
            "--exact",
            "--nocapture",
            "build::catalogue::tests::capture_reuse_catalogue",
        ])
        .env("EXACT_TEST_CATALOGUE_SNAPSHOT", snapshot)
        .env("EXACT_TEST_CATALOGUE_HASHES", hashes)
        .env_remove("EXACT_TEST_CATALOGUE_FROM_MACHINE")
        .env("CARGO_TARGET_DIR", &target)
        .env("EXACT_HOURLY_PRIVATE_TARGET", &target)
        .env("EXACT_HOURLY_NATIVE_CACHE", "1")
        .env("CARGO_NET_OFFLINE", "true");
    if phase == "original" {
        command.env("EXACT_TEST_CATALOGUE_FROM_MACHINE", "1");
    } else {
        command.env("EXACT_APPLE_CATALOGUE_CACHE", snapshot);
    }
    if phase != "edited" {
        compiler_probe(&mut command, &target);
    }
    let started = Instant::now();
    let output = command.output().unwrap();
    eprintln!("{phase} device catalogue: {:?}", started.elapsed());
    eprintln!("{}", String::from_utf8_lossy(&output.stderr));
    output
}

fn capture(checkout: &Checkout, destination: &Path, cache: &Path) -> serde_json::Value {
    let target = checkout.path.join("target");
    let mut command = checkout.command("cargo");
    command
        .args([
            "test",
            "-p",
            "exact-apple-tool",
            "--test",
            "product_paths",
            "capture_device_products",
            "--",
            "--ignored",
            "--exact",
            "--nocapture",
        ])
        .env("EXACT_PATH_PRODUCTS", destination)
        .env("EXACT_APPLE_CATALOGUE_CACHE", cache)
        .env_remove("EXACT_HOURLY_PRODUCTS")
        .env_remove("EXACT_HOURLY_SHARED_PRODUCTS")
        .env_remove("EXACT_HOURLY_PREBUILT")
        .env_remove("EXACT_HOURLY_PUBLISHES")
        .env_remove("EXACT_HOURLY_SWIFT_CACHE")
        .env("CARGO_TARGET_DIR", &target)
        .env("EXACT_HOURLY_PRIVATE_TARGET", &target)
        .env("EXACT_HOURLY_NATIVE_CACHE", "1")
        .env("CARGO_NET_OFFLINE", "true");
    let output = command.output().unwrap();
    let log = String::from_utf8_lossy(&output.stderr);
    eprintln!("{log}");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    serde_json::from_slice(&fs::read(destination).unwrap()).unwrap()
}
struct Checkout {
    path: PathBuf,
    lock: fs::File,
}
impl Checkout {
    fn new(root: &Path, temp: &Path) -> io::Result<Self> {
        Self::named(root, temp, "device-path-check-with-a-longer-worktree-name")
    }

    fn named(root: &Path, temp: &Path, name: &str) -> io::Result<Self> {
        let temp = temp.canonicalize()?;
        if temp.starts_with(root) {
            return Err(io::Error::other(
                "set TMPDIR to a directory outside the repository",
            ));
        }
        let key = Sha256::digest(root.as_os_str().as_encoded_bytes());
        let path = temp.join(format!("{name}-{key:x}"));
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(path.with_extension("lock"))?;
        lock.lock()?;
        Self::remove_tree(&path)?;
        Ok(Self { path, lock })
    }

    fn command(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.current_dir(&self.path);
        // A surviving build child holds the lease if its test process is interrupted.
        let fd = self.lock.as_raw_fd();
        unsafe {
            command.pre_exec(move || {
                if libc::fcntl(fd, libc::F_SETFD, 0) == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        command
    }

    fn remove_tree(path: &Path) -> io::Result<()> {
        match fs::remove_dir_all(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
}
impl Drop for Checkout {
    fn drop(&mut self) {
        if let Err(error) = Self::remove_tree(&self.path) {
            eprintln!("remove temporary checkout {}: {error}", self.path.display());
        }
    }
}

#[test]
fn checkout_stays_outside_the_repository_and_recovers_an_interruption() {
    let root = root();
    if let Some(temp) = std::env::var_os("EXACT_PATH_INTERRUPTED_CHECKOUT") {
        let checkout = Checkout::new(&root, Path::new(&temp)).unwrap();
        fs::create_dir(&checkout.path).unwrap();
        fs::write(checkout.path.join("unfinished"), b"checkout contents").unwrap();
        std::process::exit(0);
    }
    let error = Checkout::new(&root, &root).err().unwrap();
    assert!(error.to_string().contains("outside the repository"));
    let temp = std::env::temp_dir().join(format!("exact-path-check-seed-{}", std::process::id()));
    fs::create_dir(&temp).unwrap();
    let path = Checkout::new(&root, &temp).unwrap().path.clone();
    checked(
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "checkout_stays_outside_the_repository_and_recovers_an_interruption",
            ])
            .env("EXACT_PATH_INTERRUPTED_CHECKOUT", &temp),
    );
    assert!(path.join("unfinished").is_file());
    assert!(!path.canonicalize().unwrap().starts_with(&root));
    let checkout = Checkout::new(&root, &temp).unwrap();
    assert!(
        !path.exists(),
        "the interrupted checkout survived reclamation"
    );
    fs::create_dir(&path).unwrap();
    drop(checkout);
    assert!(!path.exists(), "checkout survived the normal exit");
    fs::remove_dir_all(temp).unwrap();
}

#[test]
#[ignore = "hourly: builds device products in two checkout paths and compares every bundle file"]
fn device_products_ignore_checkout_path() -> Result<()> {
    compare_device_checkouts()
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "hourly: restores the machine device catalogue in another checkout"]
fn device_products_reuse_checkout_catalogue() -> Result<()> {
    let root = root();
    let revision = exact_apple_tool::run("git", &["rev-parse".into(), "HEAD".into()])?;
    let temp = std::env::temp_dir();
    let first = Checkout::named(&root, &temp, "catalogue-source").unwrap();
    populate(&first, &root, &revision);
    let store = first.path.join("target/catalogue-store");
    let original_hashes = first.path.join("target/original-archives.json");
    let original = capture_reuse(&first, &store, "original", &original_hashes);
    if catalogue_unavailable(original.status) {
        drop(first);
        std::process::exit(77);
    }
    let count = if std::env::var_os("EXACT_TEST_CATALOGUE_BASE_ONLY").is_some() {
        7
    } else {
        50
    };
    check_capture(original, count, count);

    edit_carrier(&first);
    let edited_hashes = first.path.join("target/edited-archives.json");
    check_capture(
        capture_reuse(&first, &store, "edited", &edited_hashes),
        1,
        7,
    );

    let second = Checkout::named(&root, &temp, "catalogue-restore-with-a-longer-name").unwrap();
    populate(&second, &root, &revision);
    edit_carrier(&second);
    let restored_hashes = second.path.join("target/restored-archives.json");
    check_capture(
        capture_reuse(&second, &store, "restored", &restored_hashes),
        7,
        7,
    );

    let read = |path| -> BTreeMap<String, String> {
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
    };
    let original = read(original_hashes);
    let edited = read(edited_hashes);
    let restored = read(restored_hashes);
    assert_eq!(edited, restored, "restored edited archive digests");
    assert_eq!(
        original["libexact_apple_session.a"], edited["libexact_apple_session.a"],
        "the independent session changed"
    );
    assert_ne!(
        original["libexact_apple_transport.a"], edited["libexact_apple_transport.a"],
        "the carrier edit did not change transport bytes"
    );
    Ok(())
}

#[cfg(target_os = "macos")]
fn check_capture(output: std::process::Output, restored: usize, total: usize) {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
    catalogue_log(&String::from_utf8_lossy(&output.stderr), restored, total).unwrap();
}

#[cfg(target_os = "macos")]
fn edit_carrier(checkout: &Checkout) {
    let source = checkout.path.join("apple/transport/carrier.rs");
    let pending = source.with_extension("updated");
    let bytes = fs::read_to_string(&source).unwrap();
    let body = "\n    BODY_CEILING\n";
    assert_eq!(bytes.matches(body).count(), 1);
    let bytes = bytes.replace(body, "\n    BODY_CEILING - 1\n");
    fs::write(&pending, bytes).unwrap();
    fs::rename(pending, &source).unwrap();
    fs::File::open(&source)
        .unwrap()
        .set_times(
            fs::FileTimes::new()
                .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(86_400)),
        )
        .unwrap();
}

fn compare_device_checkouts() -> Result<()> {
    let root = root();
    let revision = exact_apple_tool::run("git", &["rev-parse".into(), "HEAD".into()])?;
    let output_root = std::env::var_os("EXACT_HOURLY_PRIVATE_TARGET")
        .map_or_else(|| root.join("target"), PathBuf::from);
    let out = output_root.join("path-products");
    fs::create_dir_all(&out).unwrap();
    let started = Instant::now();
    let checkout = Checkout::new(&root, &std::env::temp_dir()).unwrap();
    populate(&checkout, &root, &revision);
    let fixtures = out.join(format!("fixtures-{}", std::process::id()));
    fs::create_dir_all(&fixtures).unwrap();
    let _cleanup = TestBuild(fixtures.clone());
    let cache = fixtures.join("store");
    eprintln!(
        "second checkout source preparation: {:?}",
        started.elapsed()
    );
    let started = Instant::now();
    hourly::catalogue(false)?;
    eprintln!("first checkout catalogue: {:?}", started.elapsed());
    let left = write_device_products(&out.join("original.json"))?;
    let right = capture(&checkout, &checkout.path.join("products.json"), &cache);
    let path = checkout.path.clone();
    drop(checkout);
    assert!(
        !path.try_exists().unwrap(),
        "temporary checkout survived the comparison"
    );
    for (app, exe) in [("hello", "Hello"), ("notes", "Notes")] {
        eprintln!(
            "{app}: original {} longer {}",
            left[app]["files"][exe], right[app]["files"][exe]
        );
    }
    let errors = compare(&left, &right);
    assert!(errors.is_empty(), "{}", errors.join("\n"));
    Ok(())
}

fn populate(checkout: &Checkout, root: &Path, revision: &str) {
    checked(
        checkout
            .command("git")
            .current_dir(root)
            .args(["clone", "--shared", "--no-checkout", "--quiet", "--"])
            .arg(root)
            .arg(&checkout.path),
    );
    assert!(!checkout.path.canonicalize().unwrap().starts_with(root));
    checked(
        checkout
            .command("git")
            .args(["checkout", "--quiet", "--detach", revision]),
    );
    // Check the working tree, including an uncommitted change under review.
    let patch = Command::new("git")
        .args(["diff", "--binary", revision])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(patch.status.success());
    if !patch.stdout.is_empty() {
        let path = checkout.path.join(".git/device-path-working.patch");
        fs::write(&path, patch.stdout).unwrap();
        checked(checkout.command("git").arg("apply").arg(&path));
        fs::remove_file(path).unwrap();
    }
}

struct TestBuild(PathBuf);

impl Drop for TestBuild {
    fn drop(&mut self) {
        if let Err(error) = Checkout::remove_tree(&self.0) {
            eprintln!("remove catalogue test store {}: {error}", self.0.display());
        }
    }
}

/// Hello linked for a phone by the core product's recipe: one build, with its stripped
/// bytes and the forbidden-object reading of the link map that build wrote (LLP 1190 C8).
/// The map is read before another build starts, and says which executable it is of.
fn linked(product: Product) -> Result<(Product, exact_apple_tool::ledger::Forbidden)> {
    let map = product.bundle.parent().unwrap().join("link.map");
    let bytes = fs::read(&map).map_err(|e| format!("read {}: {e}", map.display()))?;
    let text = String::from_utf8_lossy(&bytes);
    let of = text.lines().next().and_then(|l| l.strip_prefix("# Path: "));
    assert_eq!(
        of.map(Path::new),
        Some(product.executable.as_path()),
        "the link map beside {} is another link's",
        product.identifier
    );
    let read = exact_apple_tool::ledger::forbidden(&bytes);
    println!(
        "C8 {}: {} B stripped\n{}{}\n{}",
        product.identifier,
        product.executable_bytes,
        read.table(),
        read.findings().join("\n"),
        read.named_only().join("\n")
    );
    Ok((product, read))
}

#[test]
#[ignore = "compares a stripped device build with the parent revision's Hello executable"]
fn stripped_hello_adds_zero_wall_clock_bytes() -> Result<()> {
    let baseline: u64 = std::env::var("EXACT_WALL_CLOCK_HELLO_BASELINE")
        .expect("supply the parent's device core Hello executable_bytes")
        .parse()
        .unwrap();
    let hello = build::build_core(Options {
        simulator: false,
        development: false,
        reference: false,
    })?;
    assert_eq!(hello.executable_bytes, baseline, "stripped Hello changed");
    let map = exact_apple_tool::ledger::product_link_map(&hello)?;
    for symbol in exact_apple_tool::ledger::live_symbols(&map)? {
        let name = String::from_utf8_lossy(symbol);
        for forbidden in [
            "wall_clock",
            "localtime_r",
            "CFTimeZoneCopyDefault",
            "CFTimeZoneGetName",
            "CFLocaleCopyCurrent",
            "CFLocaleGetIdentifier",
        ] {
            assert!(!name.contains(forbidden), "{name}");
        }
    }
    Ok(())
}

/// The two clauses of LLP 1190 C8 on one pair of builds, each product built once: stripped
/// Hello on the core is at most 2,000,000 B, and its release link holds no forbidden
/// object, contribution or reachable sentinel entry point. The seed is the same build on
/// the current engine, which is over the bound and which the forbidden-object gate
/// refuses in every group and by every sentinel. Each clause is reported, and the test
/// fails by any.
#[test]
#[ignore = "links Hello for a device on the current engine and on the core"]
fn hello_on_the_core_meets_the_device_budget() -> Result<()> {
    const BOUND: u64 = 2_000_000;
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let (seed, refused) = linked(build::build_core_seed(options)?)?;
    let (core, held) = linked(build::build_core(options)?)?;
    let refused = refused.findings();
    assert!(seed.executable_bytes > BOUND, "{}", seed.executable_bytes);
    for (group, _) in exact_apple_tool::ledger::FORBIDDEN {
        let held = refused
            .iter()
            .any(|row| row.starts_with(&format!("contribution of {group}:")));
        assert!(held, "the current engine's link holds no {group}");
    }
    for (group, fragment) in exact_apple_tool::ledger::SENTINELS {
        let reached = format!("sentinel of {group}: {fragment} in ");
        assert!(
            refused.iter().any(|row| row.starts_with(&reached)),
            "the current engine's link reaches no {fragment}"
        );
    }
    let mut failures = held.findings();
    if core.executable_bytes > BOUND {
        let bytes = core.executable_bytes;
        failures.insert(0, format!("Hello on the core is {bytes} B, over {BOUND} B"));
    }
    println!(
        "C8 bytes clause: {} B against {BOUND} B; forbidden clause: {} findings",
        core.executable_bytes,
        held.findings().len()
    );
    assert!(failures.is_empty(), "{failures:#?}");
    Ok(())
}

/// Notes linked for a device on the incremental core links neither the interim engine nor
/// the copied runner nor any link registry row, while the paired seed links all three.
#[test]
#[ignore = "links Notes for a device on the current engine and on the core"]
fn notes_on_the_core_links_without_the_interim_engine() -> Result<()> {
    let options = Options {
        simulator: false,
        development: false,
        reference: false,
    };
    let (seed, refused) = linked(build::build_app_core_seed(options, "notes")?)?;
    let (core, held) = linked(build::build_app_core(options, "notes")?)?;
    let is_copied = |row: &String| row.contains("exact_runner") || row.contains("_exact_links_");
    let seed_copied: Vec<_> = refused.findings().into_iter().filter(is_copied).collect();
    assert!(
        !seed_copied.is_empty(),
        "the current engine's Notes link should reach exact_runner/_exact_links_"
    );
    let core_copied: Vec<_> = held.findings().into_iter().filter(is_copied).collect();
    println!(
        "Notes device stripped: core={} B, interim={} B, delta={} B",
        core.executable_bytes,
        seed.executable_bytes,
        core.executable_bytes as i64 - seed.executable_bytes as i64
    );
    assert!(
        core_copied.is_empty(),
        "Notes on the core still linked copied engine symbols: {core_copied:#?}"
    );
    Ok(())
}
