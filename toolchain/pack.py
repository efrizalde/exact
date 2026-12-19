#!/usr/bin/env python3
"""Pack a clean local commit into a core and hash-pinned optional parts."""
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import platform
import posixpath
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent.parent
BUILD_DIRECTORY = "target"
BUILD_PROFILE = "release"
WINDOWS_X64 = "x86_64-pc-windows-msvc"
WASM_TARGET = "wasm32-unknown-unknown"

@contextmanager
def locked_origin(origin):
    acquired = False
    try:
        with (origin / ".pack.lock").open("a+b") as lock:
            if os.name == "nt":
                import msvcrt
                lock.seek(0)
                msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(lock, fcntl.LOCK_EX)
            acquired = True
            yield
    except OSError as error:
        if acquired:
            raise
        raise SystemExit(f"toolchain.origin-lock: check origin access and retry after other packs finish: {error}")

def command(*args):
    return subprocess.check_output(args, cwd=ROOT, text=True).strip()

def clean():
    if command("git", "status", "--porcelain"):
        raise SystemExit("toolchain.dirty-tree: commit the tree before packing it")

def build_targets():
    system, machine = platform.system(), platform.machine()
    if system == "Windows" and machine.lower() in ("amd64", "x86_64"):
        return (WINDOWS_X64,) * 2
    if system == "Linux" and machine in ("x86_64", "aarch64"):
        return f"{machine}-unknown-linux-gnu", f"{machine}-unknown-linux-musl"
    if (system, machine) == ("Darwin", "arm64"):
        return ("aarch64-apple-darwin",) * 2
    raise SystemExit(f"toolchain.unsupported-host: cannot pack on {system} {machine}")

def build_products(root, core_target, bootstrap_target):
    directory = root / BUILD_DIRECTORY
    def product(target, name):
        return directory / target / BUILD_PROFILE / (name + ".exe" if target == WINDOWS_X64 else name)
    return product(core_target, "exact"), product(bootstrap_target, "exact-bootstrap")

def has_arm64_slice(path):
    arm64 = 0x0100000C
    with path.open("rb") as file:
        magic = int.from_bytes(file.read(4), "big")
        if magic in (0xCFFAEDFE, 0xFEEDFACF):
            order = "little" if magic == 0xCFFAEDFE else "big"
            return int.from_bytes(file.read(4), order) == arm64
        if magic in (0xCAFEBABE, 0xBEBAFECA, 0xCAFEBABF, 0xBFBAFECA):
            order = "big" if magic in (0xCAFEBABE, 0xCAFEBABF) else "little"
            size = 20 if magic in (0xCAFEBABE, 0xBEBAFECA) else 32
            for _ in range(int.from_bytes(file.read(4), order)):
                arch = file.read(size)
                if len(arch) != size:
                    break
                if int.from_bytes(arch[:4], order) == arm64:
                    return True
    return False

OTOOL_VERSIONS = re.compile(r" \(compatibility version [^()]*\)$")

def darwin_libraries(path, output):
    """The install names `otool -L` lists, each kept byte for byte between its tab and version suffix."""
    raw = output[:-1] if output.endswith("\n") else output
    lines = raw.split("\n") if raw else []
    if not lines or "\r" in lines[0] or not lines[0].endswith(":"):
        raise SystemExit(
            f"toolchain.binary-linkage: unexpected otool output for {path}; "
            "verify the Mach-O binary with /usr/bin/otool -L and rebuild cleanly"
        )
    libraries = []
    for line in lines[1:]:
        if not line.startswith("\t") or "\r" in line or not OTOOL_VERSIONS.search(line[1:]):
            raise SystemExit(
                f"toolchain.binary-linkage: unexpected otool line {line!r} for {path}; "
                "verify the Mach-O binary with /usr/bin/otool -L and rebuild cleanly"
            )
        name = OTOOL_VERSIONS.sub("", line[1:])
        if not name:
            raise SystemExit(
                f"toolchain.binary-linkage: unexpected otool line {line!r} for {path}; "
                "verify the Mach-O binary with /usr/bin/otool -L and rebuild cleanly"
            )
        libraries.append(name)
    if not libraries:
        raise SystemExit(
            f"toolchain.binary-linkage: {path} reported no Mach-O library dependencies; "
            "verify the binary with /usr/bin/otool -L and rebuild cleanly"
        )
    return libraries

def check_darwin_libraries(path, output):
    for library in darwin_libraries(path, output):
        normalized = posixpath.normpath(library)
        if ".." in Path(library).parts or not normalized.startswith(
            ("/usr/lib/", "/System/Library/Frameworks/")
        ):
            raise SystemExit(
                f"toolchain.binary-linkage: {path} links non-system library {library!r}; "
                "rebuild without Homebrew or third-party dynamic libraries"
            )


def verify_darwin_binary(path, *, target_error=None):
    if not has_arm64_slice(path):
        raise SystemExit(
            target_error
            or f"toolchain.binary-target: {path} has no arm64 Mach-O slice; "
            "build or install an aarch64-apple-darwin binary"
        )
    lipo = subprocess.run(["/usr/bin/lipo", "-archs", str(path)], capture_output=True, text=True)
    archs = lipo.stdout.split() if lipo.returncode == 0 else []
    if not archs:
        raise SystemExit(
            f"toolchain.binary-target: lipo -archs failed for {path}: {lipo.stderr.strip()}; "
            "inspect the binary with /usr/bin/lipo -info and rebuild an aarch64-apple-darwin Mach-O"
        )
    if "arm64" not in archs:
        raise SystemExit(
            target_error
            or f"toolchain.binary-target: {path} has no arm64 Mach-O slice (lipo lists {' '.join(archs)}); "
            "build or install an aarch64-apple-darwin binary"
        )
    for arch in archs:
        otool = subprocess.run(
            ["/usr/bin/otool", "-arch", arch, "-L", str(path)],
            capture_output=True,
            text=True,
        )
        if otool.returncode != 0:
            raise SystemExit(
                f"toolchain.binary-linkage: otool -arch {arch} -L failed for {path}: {otool.stderr.strip()}; "
                "inspect the Mach-O slices with /usr/bin/otool -L and rebuild cleanly"
            )
        check_darwin_libraries(path, otool.stdout)
    signed = subprocess.run(
        ["/usr/bin/codesign", "--verify", "--strict", str(path)],
        capture_output=True,
        text=True,
    )
    if signed.returncode != 0:
        raise SystemExit(
            f"toolchain.binary-signature: {path} failed Mach-O code signature verification: "
            f"{signed.stderr.strip()}; re-sign or rebuild the binary on Apple Silicon"
        )


def copy_browser(root, browser, tracked):
    pending = [root / name for name in (
        "session/web/helper.mjs", "tools/browser/app.schema.json", "plan/tables/format.json")]
    copied = set()
    while pending:
        path = pending.pop().resolve()
        if path in copied:
            continue
        name = path.relative_to(root).as_posix()
        if name not in tracked:
            raise SystemExit(f"toolchain.runtime-input: untracked dependency {name}")
        copied.add(path)
        destination = browser / name
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, destination)
        for spec in re.findall(r'''(?:from\s*|import\s*\(\s*|import\s*)['"]([^'"]+)['"]''', path.read_text(encoding="utf-8")):
            if spec.startswith("."):
                dependency = (path.parent / spec).resolve()
                if not dependency.is_file():
                    raise SystemExit(f"toolchain.runtime-input: missing dependency {spec}")
                pending.append(dependency)

EXTERNAL_PARTS_ALLOWED = frozenset({
    "ios-host",
    "ios-dev-host",
    "ios-sim-host",
    "android-host",
    "debug-symbols",
})

def load_external_parts(external_dir, origin, core_dir):
    """Verify external cross-host part descriptors, copy their verified archives into
    `origin`, and embed compact `share/host-manifests/<part>.json` copies into `core_dir`
    (LLP 1242 D1)."""
    root = Path(external_dir)
    if not root.is_dir():
        raise SystemExit(f"toolchain.external-part-invalid: {root} is not a directory")
    parts, pins = {}, {}
    manifest_dir = core_dir / "share" / "host-manifests"
    for descriptor_path in sorted(root.glob("*.json")):
        try:
            desc = json.loads(descriptor_path.read_text(encoding="utf-8"))
            name = desc["name"]
            digest = desc["hash"]
            archive_bytes = desc["archive_bytes"]
            manifest = desc.get("manifest")
        except (OSError, ValueError, KeyError, TypeError) as error:
            raise SystemExit(
                f"toolchain.external-part-invalid: {descriptor_path.name}: {error}"
            )
        if name not in EXTERNAL_PARTS_ALLOWED or name in parts:
            raise SystemExit(
                f"toolchain.external-part-invalid: {descriptor_path.name}: unsupported or duplicate part {name!r}"
            )
        if not isinstance(digest, str) or not re.fullmatch("[0-9a-f]{64}", digest):
            raise SystemExit(
                f"toolchain.external-part-invalid: {descriptor_path.name}: invalid archive sha256"
            )
        if type(archive_bytes) is not int or archive_bytes < 1:
            raise SystemExit(
                f"toolchain.external-part-invalid: {descriptor_path.name}: invalid archive_bytes"
            )
        archive = root / f"{digest}.tar.gz"
        if archive.is_symlink() or not archive.is_file():
            raise SystemExit(
                f"toolchain.external-part-invalid: {descriptor_path.name}: missing archive {archive.name}"
            )
        blob = archive.read_bytes()
        if len(blob) != archive_bytes or hashlib.sha256(blob).hexdigest() != digest:
            raise SystemExit(
                f"toolchain.external-part-invalid: {descriptor_path.name}: archive bytes or sha256 mismatch"
            )
        destination = origin / f"{digest}.tar.gz"
        if not destination.exists():
            temporary = origin / f".{digest}.tar.gz.new"
            temporary.write_bytes(blob)
            temporary.replace(destination)
        else:
            existing = destination.read_bytes()
            if len(existing) != archive_bytes or hashlib.sha256(existing).hexdigest() != digest:
                raise SystemExit(
                    f"toolchain.external-part-invalid: origin archive {destination.name} differs from verified hash"
                )
        parts[name] = {"hash": digest, "archive_bytes": archive_bytes}
        pins[name] = {"sha256": digest, "archive_bytes": archive_bytes}
        if manifest is not None:
            if not isinstance(manifest, dict):
                raise SystemExit(
                    f"toolchain.external-part-invalid: {descriptor_path.name}: manifest must be a JSON object"
                )
            manifest_dir.mkdir(parents=True, exist_ok=True)
            content = json.dumps(manifest, sort_keys=True, indent=2) + "\n"
            (manifest_dir / f"{name}.json").write_bytes(content.encode("utf-8"))
    return parts, pins

def host_env(target, env):
    if target != WINDOWS_X64:
        return env
    # Cargo gives encoded flags precedence over RUSTFLAGS. Keep the caller's flags
    # and link the runtime only for the native programs shipped in the pack.
    key, separator = ("CARGO_ENCODED_RUSTFLAGS", "\x1f") if "CARGO_ENCODED_RUSTFLAGS" in env else ("RUSTFLAGS", " ")
    flags = env.get(key, "")
    return {**env, key: (flags + separator if flags else "") + "-Ctarget-feature=+crt-static"}

def build_web_bake(managed_rust, target, bootstrap, build, env):
    if managed_rust is None:
        return None
    compiler = Path(managed_rust).resolve() / "rust"
    target_lib = compiler / "lib/rustlib" / WASM_TARGET
    if not target_lib.exists():
        return None
    suffix = ".exe" if target == WINDOWS_X64 else ""
    commands = [compiler / "bin" / ("cargo" + suffix),
                compiler / "lib/rustlib" / target / "bin" / ("rust-lld" + suffix)]
    if not all(path.is_file() and os.access(path, os.X_OK) for path in commands) or not any((target_lib / "lib").glob("libstd-*.rlib")):
        raise SystemExit("toolchain.web-bake-incomplete: stage Cargo, the host rust-lld and the wasm32-unknown-unknown standard library with the managed compiler")
    command(str(bootstrap), "verify-payload", "managed-rust", target, str(compiler.parent))
    subprocess.run([*build, "--target", target, "-p", "exact-web-bake", "--bin", "exact-web-bake"],
                   cwd=ROOT, env=host_env(target, env), check=True)
    products = ROOT / BUILD_DIRECTORY
    # Cargo puts the top-level rlib in its target directory and dependencies in its build directory.
    compiler_env = dict(env, RUSTC=str(compiler / "bin" / ("rustc" + suffix)),
                        CARGO_BUILD_BUILD_DIR=str(products))
    output = subprocess.check_output(["cargo", "build", "--locked", "--target-dir", str(products),
                                      "--profile", "web", "--target", WASM_TARGET, "-p", "exact-plan",
                                      "--lib", "--message-format=json-render-diagnostics"],
                                     cwd=ROOT, env=compiler_env, text=True)
    libraries = []
    for line in output.splitlines():
        artifact = json.loads(line)
        if artifact.get("reason") == "compiler-artifact":
            libraries.extend(path for name in artifact["filenames"]
                             if (path := Path(name)).suffix == ".rlib" and path.is_relative_to(products / WASM_TARGET))
    if "libexact_plan.rlib" not in {path.name for path in libraries}:
        raise SystemExit("toolchain.web-bake-incomplete: Cargo did not report the target exact-plan library")
    helper = products / target / BUILD_PROFILE / ("exact-web-bake" + suffix)
    return helper, libraries

def pack(origin, hourly=False, external_parts=None, version=None, managed_rust=None):
    core_target, bootstrap_target = build_targets()
    executable, bootstrap = build_products(ROOT, core_target, bootstrap_target)
    build = ["cargo", "build", "--target-dir", str(ROOT / BUILD_DIRECTORY), "--locked", "--profile", BUILD_PROFILE]
    bootstrap_flags = ["--config", f'target.{bootstrap_target}.linker="rust-lld"'] if bootstrap_target != core_target else []
    clean()
    commit = command("git", "rev-parse", "HEAD")
    if hourly and commit != command("git", "rev-parse", "main"):
        raise SystemExit("toolchain.not-main: run the hourly pack on the integrated main tree")
    env = os.environ.copy()
    env.pop("CARGO_BUILD_TARGET", None)
    env.pop("CROSS_COMPILE", None)
    env.setdefault("CARGO_BUILD_JOBS", "48")
    subprocess.run([*build, "--target", core_target,
                    "-p", "exact-cli", "--bin", executable.stem], cwd=ROOT, env=host_env(core_target, env), check=True)
    subprocess.run([*build, "--target", bootstrap_target, *bootstrap_flags,
                    "-p", "exact-toolchain", "--bin", bootstrap.stem], cwd=ROOT, env=host_env(bootstrap_target, env), check=True)
    subprocess.run(["cargo", "rustc", *build[2:], "--target", WASM_TARGET, "-p", "exact-web-motion",
                    "--lib", "--crate-type", "cdylib"], cwd=ROOT, env=env, check=True)
    motion_module = ROOT / BUILD_DIRECTORY / WASM_TARGET / BUILD_PROFILE / "exact_web_motion.wasm"
    web_bake = build_web_bake(managed_rust, core_target, bootstrap, build, env)
    clean()
    if commit != command("git", "rev-parse", "HEAD"):
        raise SystemExit("toolchain.tree-moved: retry packing the committed tree")
    # Each run verifies, runs and archives its own copies of the three binaries, so another
    # pack or build in this checkout cannot replace one between its check and its use.
    with tempfile.TemporaryDirectory(prefix="toolchain-stage-", dir=ROOT / BUILD_DIRECTORY) as stage:
        return pack_staged(
            origin,
            Path(stage),
            commit,
            core_target,
            executable,
            bootstrap,
            motion_module,
            web_bake=web_bake,
            external_parts=external_parts,
            version=version,
            managed_rust=managed_rust,
        )

def stage_module_guide(core, tracked):
    # Keep the example paths relative to the guide, including its widget links.
    guides = {
        "modules/AUTHORING.md", "apps/shop/app.contract",
        "toolchain/README.md", "toolchain/guides/store.md",
        "android/hybrid/tests/assistive/README.md", "android/hybrid/tests/apps.rs",
        "llp/1172.008.002-reusing-the-native-host.rfc.md",
    }
    examples = (
        "apps/shop/modules/", "apps/stocktake/",
        "android/hybrid/tests/fixtures/scanner/",
        "android/hybrid/tests/fixtures/camera-scanner/",
        "android/hybrid/tests/fixtures/native-calls-demo/",
    )
    for name in sorted(tracked):
        if name in guides or name.startswith(examples):
            dest = core / "examples" / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / name, dest)

def stage_mac_sources(core):
    # The imported archive supplies the engine. Xcode still builds the app's Swift surface.
    for pattern in (
        "host/macos/swift/*.swift", "apple/include/*.h", "apple/swift/Clock.c",
        "apple/native-views/*.swift", "modules/apple-runtime/*.swift",
        "apple/transport/Carrier.*", "apple/worker/CoreTextMeasure.swift",
        "apple/vectors/swift/VectorRecord.swift", "apple/clipboard/ClipboardCommands.swift",
        "modules/packages/webview/swift/ExactWebView.swift",
    ):
        for source in ROOT.glob(pattern):
            dest = core / source.relative_to(ROOT)
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, dest)

def host_variants(directory, marker):
    if (directory / marker).is_file():
        return [directory]
    variants = sorted(p for p in directory.iterdir() if p.is_dir())
    if not variants:
        raise SystemExit(f"toolchain.host-empty: no host exports in {directory}")
    return variants

def stage_mac_hosts(part, directory, executable):
    builder = hashlib.sha256(executable.read_bytes()).hexdigest()
    index = []
    for kit in host_variants(directory, "host.json"):
        record = json.loads((kit / "host.json").read_text())
        recipe = record["recipe"]
        if record["format"] != 1 or record["builder"] != builder:
            raise SystemExit("toolchain.macos-builder: use the CLI being packed to export the host")
        if not re.fullmatch("[0-9a-f]{64}", recipe) or recipe in index:
            raise SystemExit("toolchain.macos-recipe: invalid or duplicate host recipe")
        archive = kit / "host.a"
        if hashlib.sha256(archive.read_bytes()).hexdigest() != record["archive"]:
            raise SystemExit("toolchain.macos-archive: the exported host archive changed")
        dest = part / "macos" / recipe
        dest.mkdir(parents=True)
        for name in ("host.a", "host.json"):
            shutil.copyfile(kit / name, dest / name)
        index.append(recipe)
    (part / "macos/index.json").write_text(json.dumps(sorted(index)))

def stage_android(core, directory, commit):
    tools = core / "bin/android"
    for kit in host_variants(directory, "commit"):
        if (kit / "commit").read_text().strip() != commit:
            raise SystemExit("toolchain.android-revision: rebuild the Android kit for this revision")
        recipe = (kit / "recipe").read_text().strip()
        flags = (kit / "selection").read_text().rstrip("\n")
        selection = hashlib.sha256(flags.encode()).hexdigest()
        for name in ("contract", "exact-core-link", "exact-android-tool", "android-link"):
            dest = (tools / selection if name == "android-link" else tools) / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            if dest.exists() and dest.read_bytes() != (kit / name).read_bytes():
                raise SystemExit(f"toolchain.android-tools: incompatible tool {name} in host exports")
            shutil.copyfile(kit / name, dest)
            dest.chmod(0o755)
        dest = core / "android/hosts" / selection / recipe
        if not re.fullmatch("[0-9a-f]{64}", recipe) or dest.exists():
            raise SystemExit("toolchain.android-recipe: invalid or duplicate host recipe")
        dest.mkdir(parents=True)
        shutil.copyfile(kit / "libexact_android.so", dest / "libexact_android.so")
    for name in ("android/hybrid/build.sh", "android/hybrid/compile/ExactProtocol.kt",
                 "android/hybrid/compile/ImageResultsStub.kt",
                 "modules/packages/clipboard/android/ClipboardText.kt"):
        dest = core / name
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(ROOT / name, dest)
    app = Path("android/hybrid/app")
    for source in (ROOT / app).rglob("*"):
        if source.is_file() and source.suffix in (".kt", ".pro", ".xml"):
            dest = core / source.relative_to(ROOT)
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, dest)

def pack_staged(origin, stage, commit, core_target, executable, built_bootstrap, motion_module, external_parts=None, version=None, managed_rust=None, web_bake=None):
    bootstrap = stage / built_bootstrap.name
    shutil.copyfile(built_bootstrap, bootstrap)
    bootstrap.chmod(0o755)
    if core_target == "aarch64-apple-darwin":
        verify_darwin_binary(bootstrap)
    target = command(str(bootstrap), "target")
    old = records(origin)
    current = origin / "pack.json"
    try:
        targets = [row["target"] for _, row in old]
        if current.exists():
            targets.append(json.loads(current.read_text(encoding="utf-8"))["target"])
    except (OSError, ValueError, KeyError, TypeError) as error:
        raise SystemExit(f"toolchain.record-invalid: repair the origin's pack records: {error}")
    for existing in targets:
        if existing != target:
            raise SystemExit(f"toolchain.origin-target: origin holds {existing}, cannot pack {target}; use a separate origin")
    core, javascript, browser = [stage / name for name in ("core", "javascript", "browser")]
    for root in (core, javascript, browser):
        root.mkdir()
    (core / "bin").mkdir()
    packed_exact = core / "bin" / executable.name
    shutil.copyfile(executable, packed_exact)
    packed_exact.chmod(0o755)
    if core_target == "aarch64-apple-darwin":
        stage_mac_sources(core)
    # Only the browser session driver runs JavaScript; static builds measure Brotli in process.
    bun_name = "bun.exe" if core_target == WINDOWS_X64 else "bun"
    bun = shutil.which(bun_name)
    if not bun:
        raise SystemExit("toolchain.bun-missing: install Bun before packing")
    (javascript / "bin").mkdir()
    packed_bun = javascript / "bin" / bun_name
    shutil.copyfile(bun, packed_bun)
    packed_bun.chmod(0o755)
    if core_target == "aarch64-apple-darwin":
        verify_darwin_binary(
            packed_bun,
            target_error=f"toolchain.bun-target: {bun} has no arm64 Mach-O slice; install arm64 Bun and put it on PATH",
        )
        verify_darwin_binary(packed_exact)
    tracked = set(command("git", "ls-files").splitlines())
    copy_browser(ROOT, browser, tracked)
    stage_module_guide(core, tracked)
    for app in ("hello", "notes"):
        destination = core / "examples" / app
        destination.mkdir(parents=True)
        for path in sorted((ROOT / "apps" / app).iterdir()):
            if path.suffix in (".contract", ".json", ".forma"):
                shutil.copyfile(path, destination / path.name)
    declarations = Path("modules/registry/declarations")
    (core / declarations).mkdir(parents=True)
    for path in sorted((ROOT / declarations).glob("*.json")):
        shutil.copyfile(path, core / declarations / path.name)
    (core / "docs").mkdir()
    shutil.copyfile(ROOT / "cli/REFERENCE.md", core / "docs/REFERENCE.md")
    if core_target == WINDOWS_X64:
        for name, root in (("core", core), ("javascript", javascript)):
            try:
                command(str(bootstrap), "verify-payload", name, target, str(root))
            except subprocess.CalledProcessError as error:
                raise SystemExit(error.returncode) from None
    motion = stage / "web-motion"
    motion.mkdir()
    shutil.copyfile(motion_module, motion / "motion.wasm")
    def component(root, name, parts):
        pins = stage / "parts.json"
        pins.write_text(json.dumps(parts))
        part_target = "any" if name == "web-motion" else target
        args = [str(bootstrap), "pack", str(root), commit, part_target, str(origin), name, str(pins), "--verify-payload"]
        first = json.loads(subprocess.check_output(args, text=True))
        second = json.loads(subprocess.check_output(args, text=True))
        if first != second:
            raise SystemExit("toolchain.not-reproducible: two packs of the same prepared tree differ")
        return first
    inputs = {"javascript": javascript, "browser": browser, "web-motion": motion}
    if kit := os.environ.get("EXACT_ANDROID_KIT"):
        inputs["android-builder"] = stage / "android-builder"
        stage_android(inputs["android-builder"], Path(kit), commit)
    if hosts := os.environ.get("EXACT_MACOS_HOSTS"):
        inputs["macos-host"] = stage / "macos-host"
        stage_mac_hosts(inputs["macos-host"], Path(hosts), packed_exact)
    if web_bake is not None:
        helper, libraries = web_bake
        evaluator = stage / "web-bake"
        libexec = evaluator / "libexec"
        libexec.mkdir(parents=True)
        shutil.copyfile(helper, libexec / helper.name)
        (libexec / helper.name).chmod(0o755)
        lib = evaluator / "lib" / WASM_TARGET
        lib.mkdir(parents=True)
        for path in libraries:
            shutil.copyfile(path, lib / path.name)
        inputs["web-bake"] = evaluator
    if managed_rust is not None:
        prepared = Path(managed_rust)
        if not prepared.is_dir():
            raise SystemExit(f"toolchain.managed-rust-missing: stage the compiler pack at {prepared}")
        if core_target == WINDOWS_X64 and web_bake is not None:
            # Both standard libraries together exceed the archive limit. Keep the
            # publisher's sysroot intact for subsequent builds.
            prepared = shutil.copytree(prepared, stage / "managed-rust", symlinks=True)
            target_lib = evaluator / "lib/rustlib" / WASM_TARGET
            target_lib.parent.mkdir()
            (prepared / "rust/lib/rustlib" / WASM_TARGET).rename(target_lib)
        inputs["managed-rust"] = prepared
    parts = {name: component(directory, name, {}) for name, directory in inputs.items()}
    pins = {name: {"sha256": p["hash"], "archive_bytes": p["archive_bytes"]} for name, p in parts.items()}
    if external_parts is not None:
        ext_parts, ext_pins = load_external_parts(external_parts, origin, core)
        parts.update(ext_parts)
        pins.update(ext_pins)
    packed = component(core, "core", pins)
    packed.update(commit=commit, tree=command("git", "rev-parse", commit + "^{tree}"),
                  committed_at=int(command("git", "show", "-s", "--format=%ct", commit)),
                  target=target, bootstrap_bytes=bootstrap.stat().st_size, bootstrap_sha256=hashlib.sha256(bootstrap.read_bytes()).hexdigest(), parts=parts,
                  reproducible=True, rust=command("rustc", "--version"), bun=command(str(packed_bun), "--version"))
    if version is not None:
        packed["version"] = version
    packed["packed_sequence"] = max((r[1]["packed_sequence"] for r in old), default=0) + 1
    (origin / "commits").mkdir(exist_ok=True)
    record = origin / "commits" / f"{commit}.json"
    temporary = record.with_suffix(".new")
    record_bytes = (json.dumps(packed, indent=2) + "\n").encode("utf-8")
    temporary.write_bytes(record_bytes)
    staged_bootstrap = origin / f".{bootstrap.name}.new"
    shutil.copyfile(bootstrap, staged_bootstrap)
    staged_bootstrap.chmod(0o755)
    staged_bootstrap.replace(origin / bootstrap.name)
    temporary.replace(record)
    temporary = origin / ".pack.json"
    temporary.write_bytes(record_bytes)
    temporary.replace(origin / "pack.json")
    return packed

def records(origin):
    rows, errors = [], []
    for path in (origin / "commits").glob("*.json"):
        try:
            row = json.loads(path.read_text(encoding="utf-8"))
            hashes = [row["hash"], *(p["hash"] for p in row["parts"].values())]
            if row["commit"] != path.stem or not re.fullmatch("[0-9a-f]{40}", row["commit"]) or type(row["packed_sequence"]) is not int or row["packed_sequence"] < 1:
                raise ValueError("invalid commit or packing sequence")
            for digest in hashes:
                if not isinstance(digest, str) or not re.fullmatch("[0-9a-f]{64}", digest) or not (origin / (digest + ".tar.gz")).is_file():
                    raise ValueError("missing or invalid referenced archive")
            rows.append((path, row))
        except (OSError, ValueError, KeyError, TypeError) as error:
            errors.append(f"{path.name}: {error}")
    if errors:
        raise SystemExit("toolchain.record-invalid: " + "; ".join(errors) + "; repair the records and referenced archives before retaining")
    return sorted(rows, key=lambda r: (r[1]["packed_sequence"], r[0].name), reverse=True)

def retain(origin, keep):
    if type(keep) is not int or keep < 1:
        raise SystemExit("toolchain.retention-invalid: keep a positive number of packed commits")
    rows = records(origin)
    hashes = set()
    for _, row in rows[:keep]:
        hashes.add(row["hash"])
        hashes.update(p["hash"] for p in row["parts"].values())
    for path, _ in rows[keep:]:
        path.unlink()
    for path in origin.glob("*.tar.gz"):
        if path.name.removesuffix(".tar.gz") not in hashes:
            path.unlink()

def parse_cli(argv):
    hourly = False
    usage = "Use pack.py (LOCAL_ORIGIN_DIRECTORY | --hourly) [--external-parts DIR] [--managed-rust DIR] [--version SEMVER]"
    options = {
        "--external-parts": os.environ.get("EXACT_TOOLCHAIN_EXTERNAL_PARTS") or None,
        "--managed-rust": os.environ.get("EXACT_TOOLCHAIN_MANAGED_RUST") or None,
        "--version": None,
    }
    positional = []
    args = iter(argv)
    for arg in args:
        if arg == "--hourly":
            hourly = True
        elif arg in options:
            value = next(args, None)
            if not value or value.startswith("--"):
                raise SystemExit(usage)
            options[arg] = value
        else:
            positional.append(arg)
    version = options["--version"]
    if version is not None and not re.fullmatch(r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?", version):
        raise SystemExit(f"toolchain.version-invalid: {version!r} is not a valid SemVer label")
    if len(positional) != (0 if hourly else 1):
        raise SystemExit(usage)
    selected = os.environ.get("EXACT_TOOLCHAIN_PACK_ORIGIN") if hourly else positional[0]
    return hourly, selected, options["--external-parts"], version, options["--managed-rust"]

def main():
    hourly, selected, external_parts, version, managed_rust = parse_cli(sys.argv[1:])
    if not selected:
        raise SystemExit("toolchain.origin-missing: set EXACT_TOOLCHAIN_PACK_ORIGIN under your home directory")
    origin = Path(selected).resolve()
    if not origin.is_relative_to(Path.home().resolve()):
        raise SystemExit("toolchain.origin-invalid: keep the local origin under your home directory")
    try:
        # Local staging retention only; published origins keep objects per LLP 1172.025.001.
        keep = int(os.environ.get("EXACT_TOOLCHAIN_KEEP", "3"))
        if keep < 1:
            raise ValueError()
    except ValueError:
        raise SystemExit("toolchain.retention-invalid: set EXACT_TOOLCHAIN_KEEP to a positive integer")
    origin.mkdir(parents=True, exist_ok=True)
    with locked_origin(origin):
        packed = pack(origin, hourly, external_parts=external_parts, version=version, managed_rust=managed_rust)
        retain(origin, keep)
    print(json.dumps(packed, indent=2))

if __name__ == "__main__":
    main()
