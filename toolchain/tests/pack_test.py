"""The local origin keeps complete records and every part they still reference."""
import contextlib
import hashlib
import importlib.util
import json
import os
import re
import shutil
import subprocess
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.dont_write_bytecode = True

spec = importlib.util.spec_from_file_location("pack", Path(__file__).parents[1] / "pack.py")
pack = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pack)

class PackHost(unittest.TestCase):
    def test_module_guide_examples_ship_with_the_core(self):
        with tempfile.TemporaryDirectory() as tmp:
            tracked = set(pack.command("git", "ls-files").splitlines())
            root = Path(tmp) / "core"
            pack.stage_module_guide(root, tracked)
            guide = root / "examples/modules/AUTHORING.md"
            self.assertTrue(guide.is_file())
            for doc in (root / "examples").rglob("*.md"):
                for ref in re.findall(r"\]\((\.\./[^)]+)\)", doc.read_text()):
                    self.assertTrue((doc.parent / ref.split("#")[0]).exists(), (doc, ref))
            self.assertTrue((root / "examples/apps/stocktake/modules/camera/apple/Camera.swift").is_file())
            self.assertFalse(list(root.rglob("*.jar")))

    def test_mobile_variants_are_verified_and_indexed(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            kits = root / "kits"
            for tag in ("a", "b"):
                kit = kits / tag
                kit.mkdir(parents=True)
                for tool in ("contract", "exact-core-link", "exact-android-tool", "android-link"):
                    (kit / tool).write_text(tool)
                (kit / "commit").write_text("expected")
                (kit / "recipe").write_text(tag * 64)
                (kit / "selection").write_text("same flags\n")
                (kit / "libexact_android.so").write_text(tag)
            part = root / "part"
            pack.stage_android(part, kits, "expected")
            self.assertEqual(len(list(part.rglob("android-link"))), 1)
            self.assertEqual(sorted(p.read_text() for p in part.rglob("*.so")), ["a", "b"])
            (kits / "b/contract").write_text("changed")
            with self.assertRaisesRegex(SystemExit, "tool"):
                pack.stage_android(root / "mixed", kits, "expected")
            (kits / "b/contract").write_text("contract")
            (kits / "b/recipe").write_text("a" * 64)
            with self.assertRaisesRegex(SystemExit, "duplicate"):
                pack.stage_android(root / "duplicate", kits, "expected")

    def test_mac_archive_is_bound_to_its_builder(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            kit = root / "pack"
            kit.mkdir()
            cli = root / "exact"
            cli.write_bytes(b"cli")
            (kit / "host.a").write_bytes(b"code")
            recipe = "9" * 64
            (kit / "host.json").write_text(json.dumps(dict(
                format=1, builder=hashlib.sha256(b"cli").hexdigest(), recipe=recipe,
                archive=hashlib.sha256(b"code").hexdigest())))
            pack.stage_mac_hosts(root / "part", kit, cli)
            self.assertEqual((root / "part/macos" / recipe / "host.a").read_bytes(), b"code")
            cli.write_bytes(b"changed")
            with self.assertRaisesRegex(SystemExit, "builder"):
                pack.stage_mac_hosts(root / "wrong", kit, cli)
            cli.write_bytes(b"cli")
            (kit / "host.a").write_bytes(b"different")
            with self.assertRaisesRegex(SystemExit, "archive"):
                pack.stage_mac_hosts(root / "bad", kit, cli)

    def test_module_builder_inputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            core = Path(tmp) / "core"
            pack.stage_mac_sources(core)
            for name in ["modules/apple-runtime/ExactSDK.swift", "host/macos/swift/SessionView.swift",
                         "apple/include/Session.h", "apple/swift/Clock.c"]:
                self.assertEqual((core / name).read_bytes(), (pack.ROOT / name).read_bytes())
            self.assertFalse(list(core.rglob("*.rs")))
            kit = Path(tmp) / "kit"
            kit.mkdir()
            (kit / "commit").write_text("wrong")
            with self.assertRaisesRegex(SystemExit, "revision"):
                pack.stage_android(core, kit, "expected")
            (kit / "commit").write_text("expected")
            for name in ("contract", "exact-core-link", "exact-android-tool", "android-link",
                         "libexact_android.so", "recipe", "selection", "debug.keystore"):
                (kit / name).write_text(name)
            (kit / "recipe").write_text("a" * 64)
            pack.stage_android(core, kit, "expected")
            self.assertEqual((core / "bin/android/contract").read_text(), "contract")
            for name in ("android/hybrid/build.sh", "android/hybrid/compile/ExactProtocol.kt",
                         "android/hybrid/compile/ImageResultsStub.kt"):
                self.assertEqual((core / name).read_bytes(), (pack.ROOT / name).read_bytes())
            self.assertFalse(list(core.rglob("debug.keystore")))

    @unittest.skipUnless(os.name == "nt", "Windows byte-range lock")
    def test_windows_origin_lock_excludes_another_writer_until_close(self):
        import msvcrt
        with tempfile.TemporaryDirectory() as tmp, patch.object(Path, "home", return_value=Path(tmp)), \
                patch.object(sys, "argv", ["pack.py", tmp]), patch.object(pack, "pack", return_value={}) as build, \
                patch.object(pack, "retain") as retain, patch("builtins.print"):
            path = Path(tmp) / ".pack.lock"
            path.write_bytes(b"lock")
            with path.open("r+b") as first:
                msvcrt.locking(first.fileno(), msvcrt.LK_NBLCK, 1)
                with self.assertRaisesRegex(SystemExit, "toolchain.origin-lock"):
                    pack.main()
                build.assert_not_called()
                retain.assert_not_called()

            def competing_writer(origin, keep):
                with path.open("r+b") as second, self.assertRaises(PermissionError):
                    msvcrt.locking(second.fileno(), msvcrt.LK_NBLCK, 1)

            retain.side_effect = competing_writer
            pack.main()
            retain.assert_called_once()

    def test_seeded_unsupported_host_is_named(self):
        with patch.object(pack.platform, "system", return_value="Darwin"), patch.object(
                pack.platform, "machine", return_value="x86_64"):
            with self.assertRaisesRegex(SystemExit, "toolchain.unsupported-host: .*Darwin x86_64"):
                pack.build_targets()

    def test_products_are_where_cargo_writes_them(self):
        root = Path("checkout")
        executable, launcher = pack.build_products(root, "core-triple", "bootstrap-triple")
        self.assertEqual(executable.relative_to(root).parts, ("target", "core-triple", "release", "exact"))
        self.assertEqual(launcher.relative_to(root).parts, ("target", "bootstrap-triple", "release", "exact-bootstrap"))

    @staticmethod
    def stage_motion(root):
        module = root / pack.BUILD_DIRECTORY / pack.WASM_TARGET / pack.BUILD_PROFILE / "exact_web_motion.wasm"
        module.parent.mkdir(parents=True, exist_ok=True)
        module.write_bytes(b"\0asm\1\0\0\0")
        return module

    def test_windows_host_flags_leave_wasm_inputs_alone(self):
        env = {"RUSTFLAGS": "-Cdebuginfo=0"}
        host = pack.host_env(pack.WINDOWS_X64, env)
        self.assertEqual(host["RUSTFLAGS"], "-Cdebuginfo=0 -Ctarget-feature=+crt-static")
        self.assertEqual(env, {"RUSTFLAGS": "-Cdebuginfo=0"})
        self.assertEqual(pack.host_env(pack.WINDOWS_X64, {})["RUSTFLAGS"], "-Ctarget-feature=+crt-static")

    def test_builds_ignore_inherited_cross_targets(self):
        mac = "aarch64-apple-darwin"
        windows = "x86_64-pc-windows-msvc"
        thin_arm = "cffaedfe0c000001" + "00" * 24
        thin_x86 = "cffaedfe07000001" + "00" * 24
        fat_x86 = "01000007" + "00" * 16
        fat_arm = "0100000c" + "00" * 16
        for system, machine, core, bootstrap, header, arm in (
                ("Windows", "AMD64", windows, windows, "", True),
                ("Darwin", "arm64", mac, mac, thin_arm, True),
                ("Darwin", "arm64", mac, mac, "cafebabe00000002" + fat_x86 + fat_arm, True),
                ("Darwin", "arm64", mac, mac, thin_x86, False),
                ("Darwin", "arm64", mac, mac, "cafebabe00000001" + fat_x86, False),
                ("Linux", "aarch64", "aarch64-unknown-linux-gnu", "aarch64-unknown-linux-musl", "", True),
                ("Linux", "x86_64", "x86_64-unknown-linux-gnu", "x86_64-unknown-linux-musl", "", True)):
            with self.subTest(system=system, machine=machine, header=header), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                for name in ("apps/hello", "apps/notes", "origin", "cli"):
                    (root / name).mkdir(parents=True)
                (root / "cli/REFERENCE.md").touch()
                bun = root / "bun"
                bun.write_bytes(bytes.fromhex(header))
                for target in ("", core, bootstrap):
                    for product in pack.build_products(root, target, target):
                        product.parent.mkdir(parents=True, exist_ok=True)
                        product.write_bytes(bytes.fromhex(thin_arm) if system == "Darwin" else target.encode())
                motion = self.stage_motion(root)
                events = []
                def fake_command(*args):
                    if args[-1:] == ("target",):
                        events.append(("bootstrap-target", args[0]))
                    return "1" if args[1] == "show" else "a" * 40
                def fake_run(argv, **kwargs):
                    if argv[:2] == ["/usr/bin/lipo", "-archs"]:
                        events.append(("lipo", argv[2]))
                        archs = "x86_64 arm64\n" if Path(argv[2]).name == "bun" and header.startswith("cafebabe") else "arm64\n"
                        return subprocess.CompletedProcess(argv, 0, archs, "")
                    if argv[:2] == ["/usr/bin/otool", "-arch"]:
                        events.append(("otool", argv[4], argv[2]))
                        return subprocess.CompletedProcess(
                            argv, 0, f"{argv[4]}:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)\n", ""
                        )
                    if argv[:3] == ["/usr/bin/codesign", "--verify", "--strict"]:
                        events.append(("codesign", argv[3]))
                    return subprocess.CompletedProcess(argv, 0, "", "")
                with patch.dict(os.environ, {"CARGO_BUILD_TARGET": "x", "CROSS_COMPILE": "prefix-",
                                            "CARGO_ENCODED_RUSTFLAGS": "-Cdebuginfo=0"}), \
                        patch.object(pack.platform, "system", return_value=system), \
                        patch.object(pack.platform, "machine", return_value=machine), \
                        patch.object(pack, "ROOT", root), patch.object(pack, "clean"), \
                        patch.object(pack, "command", side_effect=fake_command), patch.object(pack, "copy_browser"), \
                        patch.object(pack.shutil, "which", return_value=bun) as lookup, \
                        patch.object(pack.subprocess, "run", side_effect=fake_run) as run, \
                        patch.object(pack.subprocess, "check_output", return_value=json.dumps({"hash": "a" * 64, "archive_bytes": 1})), \
                        patch.object(pack.shutil, "copyfile", wraps=pack.shutil.copyfile) as copy:
                    if not arm:
                        with self.assertRaisesRegex(SystemExit, r"toolchain.bun-target: .*[/\\]bun.*arm64"):
                            pack.pack(root / "origin")
                        self.assertFalse((root / "origin/exact-bootstrap").exists())
                        continue
                    pack.pack(root / "origin")
                cargo_calls = [call for call in run.call_args_list if call.args[0][0] == "cargo"]
                self.assertEqual(len(cargo_calls), 3)
                wasm = cargo_calls[2].args[0]
                self.assertEqual((wasm[1], wasm[wasm.index("--target") + 1], wasm[wasm.index("-p") + 1]),
                                 ("rustc", pack.WASM_TARGET, "exact-web-motion"))
                self.assertNotIn("CARGO_BUILD_TARGET", cargo_calls[2].kwargs["env"])
                flags = "-Cdebuginfo=0"
                self.assertEqual(cargo_calls[2].kwargs["env"]["CARGO_ENCODED_RUSTFLAGS"], flags)
                if system == "Windows":
                    flags += "\x1f-Ctarget-feature=+crt-static"
                for built, target, binary in zip(cargo_calls, (core, bootstrap), ("exact", "exact-bootstrap")):
                    self.assertEqual(built.kwargs["env"]["CARGO_ENCODED_RUSTFLAGS"], flags)
                    words = built.args[0]
                    for flag, value in (("--target", target), ("--bin", binary), ("--profile", "release"),
                                        ("--target-dir", str(root / "target"))):
                        self.assertEqual(words[words.index(flag) + 1], value)
                    for name in ("CARGO_BUILD_TARGET", "CROSS_COMPILE"):
                        self.assertNotIn(name, built.kwargs["env"])
                executable, launcher = pack.build_products(root, core, bootstrap)
                staged, = [call.args[1] for call in copy.call_args_list if call.args[0] == launcher]
                stage = staged.parent
                self.assertEqual(stage.parent, root / "target")
                self.assertTrue(stage.name.startswith("toolchain-stage-"), stage)
                self.assertFalse(stage.exists(), "the private stage outlived its pack")
                suffix = ".exe" if system == "Windows" else ""
                lookup.assert_called_once_with("bun" + suffix)
                self.assertEqual(executable.name, "exact" + suffix)
                self.assertEqual(launcher.name, "exact-bootstrap" + suffix)
                self.assertEqual(staged.name, launcher.name)
                packed_exact = stage / "core/bin" / executable.name
                packed_bun = stage / "javascript/bin" / ("bun" + suffix)
                copy.assert_any_call(motion, stage / "web-motion/motion.wasm")
                copy.assert_any_call(executable, packed_exact)
                copy.assert_any_call(bun, packed_bun)
                self.assertEqual((root / "origin" / launcher.name).read_bytes(), launcher.read_bytes())
                self.assertIn(("bootstrap-target", str(staged)), events)
                otool_paths = {call.args[0][4] for call in run.call_args_list if call.args[0][:2] == ["/usr/bin/otool", "-arch"]}
                codesign_paths = {call.args[0][3] for call in run.call_args_list if call.args[0][:3] == ["/usr/bin/codesign", "--verify", "--strict"]}
                lipo_paths = {call.args[0][2] for call in run.call_args_list if call.args[0][:2] == ["/usr/bin/lipo", "-archs"]}
                if system == "Darwin":
                    expected = {str(staged), str(packed_bun), str(packed_exact)}
                    self.assertEqual(lipo_paths, expected)
                    self.assertEqual(otool_paths, expected)
                    self.assertEqual(codesign_paths, expected)
                    self.assertLess(
                        events.index(("codesign", str(staged))),
                        events.index(("bootstrap-target", str(staged))),
                    )
                    if header.startswith("cafebabe"):
                        bun_arches = {e[2] for e in events if e[0] == "otool" and e[1] == str(packed_bun)}
                        self.assertEqual(bun_arches, {"x86_64", "arm64"})
                else:
                    self.assertEqual(lipo_paths, set())
                    self.assertEqual(otool_paths, set())
                    self.assertEqual(codesign_paths, set())

    def test_seeded_non_system_darwin_linkage_is_refused(self):
        good = (
            "/tmp/exact:\n"
            "\t/System/Library/Frameworks/Security.framework/Versions/A/Security (compatibility version 1.0.0)\n"
            "\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)\n"
        )
        pack.check_darwin_libraries(Path("/tmp/exact"), good)
        for bad in (
            "/opt/homebrew/lib/libssl.3.dylib",
            "/usr/local/lib/libfoo.dylib",
            "@rpath/libcustom.dylib",
            "/usr/lib/../local/lib/libfoo.dylib",
            "/System/Library/Frameworks/../../opt/homebrew/lib/libx.dylib",
        ):
            with self.subTest(library=bad):
                with self.assertRaisesRegex(
                    SystemExit,
                    f"toolchain.binary-linkage: .*{re.escape(bad)}.*rebuild without Homebrew or third-party",
                ):
                    pack.check_darwin_libraries(Path("/tmp/exact"), f"{good}\t{bad} (compatibility version 1.0.0)\n")
        for empty in ("", "/tmp/exact:\n", "/tmp/exact:\n   \n", "/tmp/exact:\n/usr/lib/libSystem.B.dylib\n"):
            with self.subTest(output=empty):
                with self.assertRaisesRegex(SystemExit, "toolchain.binary-linkage: .*rebuild cleanly"):
                    pack.check_darwin_libraries(Path("/tmp/exact"), empty)

    def test_seeded_install_name_is_read_exactly(self):
        # A leading space makes a relative install name; " (" can sit inside a directory name.
        versions = " (compatibility version 1.0.0, current version 1.0.0)"
        names = (" /usr/lib/libSystem.B.dylib", "/usr/lib/foo (1)/../../opt/homebrew/lib/libevil.dylib")
        output = "/tmp/exact:\n" + "".join(f"\t{name}{versions}\n" for name in names)
        self.assertEqual(pack.darwin_libraries(Path("/tmp/exact"), output), list(names))
        for name in names:
            with self.subTest(library=name):
                with self.assertRaisesRegex(
                    SystemExit, f"toolchain.binary-linkage: .*{re.escape(repr(name))}.*rebuild without Homebrew"
                ):
                    pack.check_darwin_libraries(Path("/tmp/exact"), f"/tmp/exact:\n\t{name}{versions}\n")
        def stripped(path, output):  # the seed: the parse that trimmed spaces and split at the first " ("
            return [line.strip().split(" (", 1)[0] for line in output.splitlines()[1:] if line.strip()]
        with patch.object(pack, "darwin_libraries", stripped):
            for name in names:
                pack.check_darwin_libraries(Path("/tmp/exact"), f"/tmp/exact:\n\t{name}{versions}\n")
        # An embedded line break or carriage return inside an install name must be refused, not split away.
        leading_newline = f"/tmp/exact:\n\t\n\t/usr/lib/libSystem.B.dylib{versions}\n"
        for injected in (
            leading_newline,
            f"/tmp/exact:\n\t/opt/homebrew/lib/evil.dylib\n\t/usr/lib/libSystem.B.dylib{versions}\n",
            f"/tmp/exact:\n\t/usr/lib/libSystem.B.dylib\r{versions}\n",
        ):
            with self.subTest(injected=injected):
                with self.assertRaisesRegex(SystemExit, "toolchain.binary-linkage: .*rebuild cleanly"):
                    pack.check_darwin_libraries(Path("/tmp/exact"), injected)
        with patch.object(pack, "darwin_libraries", stripped):
            pack.check_darwin_libraries(Path("/tmp/exact"), leading_newline)

    def test_seeded_invalid_darwin_signature_and_arch_are_refused(self):
        thin_arm = bytes.fromhex("cffaedfe0c000001" + "00" * 24)
        thin_x86 = bytes.fromhex("cffaedfe07000001" + "00" * 24)
        fat_both = bytes.fromhex("cafebabe00000002" + "01000007" + "00" * 16 + "0100000c" + "00" * 16)
        with tempfile.TemporaryDirectory() as tmp:
            binary = Path(tmp) / "exact-bootstrap"
            binary.write_bytes(thin_x86)
            with self.assertRaisesRegex(SystemExit, "toolchain.binary-target: .*arm64.*aarch64-apple-darwin"):
                pack.verify_darwin_binary(binary)
            binary.write_bytes(thin_arm)
            def bad_codesign(argv, **kwargs):
                if argv[:2] == ["/usr/bin/lipo", "-archs"]:
                    return subprocess.CompletedProcess(argv, 0, "arm64\n", "")
                if argv[:2] == ["/usr/bin/otool", "-arch"]:
                    return subprocess.CompletedProcess(
                        argv, 0, f"{binary}:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)\n", ""
                    )
                return subprocess.CompletedProcess(argv, 1, "", "code object is not signed at all")
            with patch.object(pack.subprocess, "run", side_effect=bad_codesign):
                with self.assertRaisesRegex(
                    SystemExit, "toolchain.binary-signature: .*code object is not signed.*re-sign or rebuild"
                ):
                    pack.verify_darwin_binary(binary)
            # Universal binary: clean arm64 slice + non-system x86_64 slice must be refused.
            binary.write_bytes(fat_both)
            def bad_x86_slice(argv, **kwargs):
                if argv[:2] == ["/usr/bin/lipo", "-archs"]:
                    return subprocess.CompletedProcess(argv, 0, "arm64 x86_64\n", "")
                if argv[:3] == ["/usr/bin/otool", "-arch", "arm64"]:
                    return subprocess.CompletedProcess(
                        argv, 0, f"{binary}:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)\n", ""
                    )
                if argv[:3] == ["/usr/bin/otool", "-arch", "x86_64"]:
                    return subprocess.CompletedProcess(
                        argv, 0, f"{binary}:\n\t/opt/homebrew/lib/libssl.3.dylib (compatibility version 3.0.0)\n", ""
                    )
                return subprocess.CompletedProcess(argv, 0, "", "")
            with patch.object(pack.subprocess, "run", side_effect=bad_x86_slice):
                with self.assertRaisesRegex(
                    SystemExit, "toolchain.binary-linkage: .*/opt/homebrew/lib/libssl.3.dylib.*rebuild without Homebrew"
                ):
                    pack.verify_darwin_binary(binary)
            # arm64e shares arm64's CPU type in the header; only lipo names the subtype.
            binary.write_bytes(bytes.fromhex("cffaedfe0c00000102000000" + "00" * 20))
            self.assertTrue(pack.has_arm64_slice(binary))
            def arm64e_only(argv, **kwargs):
                if argv[:2] == ["/usr/bin/lipo", "-archs"]:
                    return subprocess.CompletedProcess(argv, 0, "arm64e\n", "")
                raise AssertionError(f"inspected an arm64e-only binary: {argv}")
            with patch.object(pack.subprocess, "run", side_effect=arm64e_only):
                with self.assertRaisesRegex(SystemExit, "toolchain.binary-target: .*no arm64 Mach-O slice .*arm64e"):
                    pack.verify_darwin_binary(binary)
                with self.assertRaisesRegex(SystemExit, "toolchain.bun-target: install arm64 Bun"):
                    pack.verify_darwin_binary(binary, target_error="toolchain.bun-target: install arm64 Bun")

    def test_seeded_pack_refuses_bad_darwin_linkage_before_writing_origin(self):
        mac = "aarch64-apple-darwin"
        thin_arm = bytes.fromhex("cffaedfe0c000001" + "00" * 24)
        for bad_suffix in ("exact-bootstrap", "bin/exact"):
            with self.subTest(bad=bad_suffix), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                for name in ("apps/hello", "apps/notes", "origin", "cli"):
                    (root / name).mkdir(parents=True)
                (root / "cli/REFERENCE.md").touch()
                bun = root / "bun"
                bun.write_bytes(thin_arm)
                for product in pack.build_products(root, mac, mac):
                    product.parent.mkdir(parents=True, exist_ok=True)
                    product.write_bytes(thin_arm)
                ran_bootstrap_target = False
                def fake_command(*args):
                    nonlocal ran_bootstrap_target
                    if args[-1:] == ("target",):
                        ran_bootstrap_target = True
                        return mac
                    return "a" * 40
                def fake_run(argv, **kwargs):
                    if argv[:2] == ["/usr/bin/lipo", "-archs"]:
                        return subprocess.CompletedProcess(argv, 0, "arm64\n", "")
                    if argv[:2] == ["/usr/bin/otool", "-arch"]:
                        dep = "/opt/homebrew/lib/libssl.3.dylib" if Path(argv[4]).as_posix().endswith(bad_suffix) else "/usr/lib/libSystem.B.dylib"
                        return subprocess.CompletedProcess(
                            argv, 0, f"{argv[4]}:\n\t{dep} (compatibility version 1.0.0)\n", ""
                        )
                    return subprocess.CompletedProcess(argv, 0, "", "")
                with patch.object(pack.platform, "system", return_value="Darwin"), \
                        patch.object(pack.platform, "machine", return_value="arm64"), \
                        patch.object(pack, "ROOT", root), patch.object(pack, "clean"), \
                        patch.object(pack, "command", side_effect=fake_command), patch.object(pack, "copy_browser"), \
                        patch.object(pack.shutil, "which", return_value=bun), \
                        patch.object(pack.subprocess, "run", side_effect=fake_run):
                    with self.assertRaisesRegex(SystemExit, "toolchain.binary-linkage: .*/opt/homebrew/lib/libssl.3.dylib"):
                        pack.pack(root / "origin")
                self.assertFalse((root / "origin/exact-bootstrap").exists())
                if bad_suffix == "exact-bootstrap":
                    self.assertFalse(ran_bootstrap_target)

    def test_seeded_concurrent_packs_keep_private_stages(self):
        """A second pack that runs while the first archives cannot change what the first verified."""
        mac = "aarch64-apple-darwin"
        thin_arm = bytes.fromhex("cffaedfe0c000001" + "00" * 24)

        class Stop(Exception):
            pass

        def interleave(root):
            for name in ("apps/hello", "apps/notes", "cli", "first-origin", "second-origin"):
                (root / name).mkdir(parents=True)
            (root / "cli/REFERENCE.md").touch()
            for product in pack.build_products(root, mac, mac):
                product.parent.mkdir(parents=True, exist_ok=True)
                product.write_bytes(thin_arm)
            self.stage_motion(root)
            buns = [root / name for name in ("first-bun", "second-bun")]
            for bun in buns:
                bun.write_bytes(thin_arm + bun.name.encode())
            which = [buns[0]]
            verified, seen = [], []
            def fake_run(argv, **kwargs):
                if argv[:2] == ["/usr/bin/lipo", "-archs"]:
                    return subprocess.CompletedProcess(argv, 0, "arm64\n", "")
                if argv[:2] == ["/usr/bin/otool", "-arch"]:
                    return subprocess.CompletedProcess(
                        argv, 0, f"{argv[4]}:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)\n", ""
                    )
                if argv[:3] == ["/usr/bin/codesign", "--verify", "--strict"] and Path(argv[3]).name == "bun":
                    verified.append(Path(argv[3]).read_bytes())
                return subprocess.CompletedProcess(argv, 0, "", "")
            def fake_check_output(args, **kwargs):
                if not seen:
                    seen.append(None)
                    which[0] = buns[1]
                    with self.assertRaises(Stop):
                        pack.pack(root / "second-origin")
                    seen[0] = (Path(args[0]).is_file(), (Path(args[2]).parent / "javascript/bin/bun").read_bytes())
                raise Stop
            with patch.object(pack.platform, "system", return_value="Darwin"), \
                    patch.object(pack.platform, "machine", return_value="arm64"), \
                    patch.object(pack, "ROOT", root), patch.object(pack, "clean"), \
                    patch.object(pack, "command", side_effect=lambda *args: mac if args[-1:] == ("target",) else "a" * 40), \
                    patch.object(pack, "copy_browser"), \
                    patch.object(pack.shutil, "which", side_effect=lambda name: which[0]), \
                    patch.object(pack.subprocess, "run", side_effect=fake_run), \
                    patch.object(pack.subprocess, "check_output", side_effect=fake_check_output):
                with self.assertRaises(Stop):
                    pack.pack(root / "first-origin")
            ran, archived = seen[0]
            return ran, archived, verified[0], buns[0].read_bytes()

        with tempfile.TemporaryDirectory() as tmp:
            ran, archived, verified, first = interleave(Path(tmp))
            self.assertTrue(ran, "the first pack's bootstrap was removed under it")
            self.assertEqual(archived, verified)
            self.assertEqual(archived, first)
            self.assertEqual(list((Path(tmp) / "target").glob("toolchain-stage*")), [])

        @contextlib.contextmanager
        def shared(prefix, dir):  # the seed: one staging directory per checkout
            stage = Path(dir) / "toolchain-stage"
            shutil.rmtree(stage, ignore_errors=True)
            stage.mkdir()
            yield str(stage)
        with tempfile.TemporaryDirectory() as tmp, patch.object(pack.tempfile, "TemporaryDirectory", shared):
            _, archived, verified, first = interleave(Path(tmp))
            self.assertEqual(verified, first)
            self.assertNotEqual(archived, first, "the seed did not share the stage")

class Retention(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="origin-", dir=Path.home())
        self.origin = Path(self.tmp.name) / "pack"
        (self.origin / "commits").mkdir(parents=True)
    def tearDown(self):
        self.tmp.cleanup()
    def blob(self, data):
        digest = hashlib.sha256(data.encode()).hexdigest()
        (self.origin / (digest + ".tar.gz")).write_text(data)
        return digest
    def record(self, letter, sequence, shared):
        commit = letter * 40
        digest = self.blob("core-" + letter)
        record = dict(commit=commit, hash=digest, packed_sequence=sequence, target="x86_64-unknown-linux-gnu",
                      parts={"javascript": {"hash": shared}})
        (self.origin / "commits" / (commit + ".json")).write_text(json.dumps(record))
        return record
    def test_foreign_target_leaves_the_origin_unchanged(self):
        row = self.record("a", 1, self.blob("runtime"))
        (self.origin / "pack.json").write_text(json.dumps(row))
        (self.origin / "exact-bootstrap").write_bytes(b"Linux bootstrap")
        (self.origin / ".pack.lock").write_bytes(b"lock")
        root = Path(self.tmp.name) / "checkout"
        mac = "aarch64-apple-darwin"
        thin_arm = bytes.fromhex("cffaedfe0c000001" + "00" * 24)
        for path in (*pack.build_products(root, mac, mac), root / "cli/REFERENCE.md",
                     root / "apps/hello/app.json", root / "apps/notes/app.json", root / "bun"):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(thin_arm)
        def snapshot():
            return {p.relative_to(self.origin): p.read_bytes() for p in self.origin.rglob("*") if p.is_file()}
        before = snapshot()
        def command(*args):
            return {("git", "rev-parse", "HEAD"): row["commit"], ("git", "ls-files"): "",
                    ("git", "status", "--porcelain"): "",
                    ("target",): mac}[args[-1:] if args[-1] == "target" else args]
        def fake_run(argv, **kwargs):
            if argv[:2] == ["/usr/bin/lipo", "-archs"]:
                return subprocess.CompletedProcess(argv, 0, "arm64\n", "")
            if argv[:2] == ["/usr/bin/otool", "-arch"]:
                return subprocess.CompletedProcess(
                    argv, 0, f"{argv[4]}:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)\n", ""
                )
            return subprocess.CompletedProcess(argv, 0, "", "")
        try:
            with patch.object(sys, "argv", ["pack.py", str(self.origin)]), patch.object(pack, "command", command), \
                    patch.object(pack, "build_targets", return_value=(mac, mac)), \
                    patch.object(pack.subprocess, "run", side_effect=fake_run), patch.object(pack, "ROOT", root), \
                    patch.object(pack, "copy_browser"), patch.object(pack.shutil, "which", return_value=root / "bun"), \
                    patch.object(pack.subprocess, "check_output", side_effect=AssertionError("archive write attempted")):
                with self.assertRaisesRegex(SystemExit, "x86_64-unknown-linux-gnu.*aarch64-apple-darwin.*separate origin"):
                    pack.main()
        finally:
            self.assertEqual(before, snapshot())
    def test_last_two_records_keep_their_shared_part(self):
        shared = self.blob("shared-runtime")
        rows = [self.record(c, i, shared) for i, c in enumerate("abc", 1)]
        pack.retain(self.origin, 2)
        self.assertEqual({p.stem for p in (self.origin / "commits").glob("*.json")}, {"b" * 40, "c" * 40})
        self.assertEqual({p.name for p in self.origin.glob("*.tar.gz")}, {x + ".tar.gz" for x in [shared, rows[1]["hash"], rows[2]["hash"]]})
        pack.retain(self.origin, 5)
        self.assertTrue((self.origin / (shared + ".tar.gz")).is_file())
    def test_seeded_missing_part_refuses_before_any_deletion(self):
        shared = self.blob("runtime")
        self.record("a", 1, shared)
        self.record("b", 2, shared)
        (self.origin / (shared + ".tar.gz")).unlink()
        before = {p.name for p in self.origin.iterdir()}
        with self.assertRaisesRegex(SystemExit, "record-invalid"):
            pack.retain(self.origin, 1)
        self.assertEqual(before, {p.name for p in self.origin.iterdir()})
    def test_seeded_invalid_record_is_not_silently_discarded(self):
        (self.origin / "commits/broken.json").write_text("{}")
        with self.assertRaisesRegex(SystemExit, "record-invalid"):
            pack.retain(self.origin, 3)
    def test_seeded_nonpositive_retention_is_refused(self):
        for keep in [0, -1]:
            with self.assertRaisesRegex(SystemExit, "retention-invalid"):
                pack.retain(self.origin, keep)

class ReadingCounts(unittest.TestCase):
    def setUp(self):
        spec = importlib.util.spec_from_file_location("reading", Path(__file__).parents[1] / "reading.py")
        self.reading = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.reading)

    @unittest.skipUnless(sys.platform == "linux", "requires the Linux reading")
    def test_linux_probe_reaches_pin_validation(self):
        result = subprocess.run([sys.executable, self.reading.__file__, ".", "invalid", "--probe"],
                                capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 1)
        self.assertIn("toolchain.pin-invalid:", result.stderr)

    def test_seeded_refused_or_missing_runs_never_qualify(self):
        reading = self.reading
        self.assertEqual(reading.REPEATS, 15)
        good = {mode: 15 for mode in reading.MODES}
        self.assertTrue(reading.counts_qualify(good))
        for mode in reading.MODES:
            for count in [0, 1, 14]:
                seed = dict(good, **{mode: count})
                self.assertFalse(reading.counts_qualify(seed))
            seed = dict(good)
            del seed[mode]
            self.assertFalse(reading.counts_qualify(seed))

    def test_full_hello_fails_when_the_seeded_bar_is_missed(self):
        output = {"stage_failures": {}, "summary": {"browser_cold": {
            "through_show": {"p50_s": 1}, "through_close": {"p50_s": 61}, "total": {"p50_s": 61},
        }}}
        self.reading.reading_verdict(output, True, full_hello=True)
        self.assertTrue(output["reading_passed"], "the bar ends before close")
        with patch.object(self.reading, "WEB_BAR_SECONDS", 0):
            self.reading.reading_verdict(output, True, full_hello=True)
            self.assertFalse(output["web_60s_bar"])
            self.assertFalse(output["reading_passed"])
            self.reading.reading_verdict(output, True, full_hello=False)
            self.assertTrue(output["reading_passed"])

    def test_seeded_missing_verification_fact_refuses_the_row(self):
        def row(facts, expected=None):
            stdout = json.dumps({"verdict": "pass", "result": {"claims": [
                {"fact": fact, "verdict": "held"} for fact in facts]}})
            results = {"verify": {"exit": 0, "stdout": stdout, "stderr": ""}}
            self.reading.public_results(results, expected)
            return results["verify"]

        first = row(["A", "B"])
        self.assertTrue(first["matches"])
        expected = set(first["claims"]["held"])
        self.assertTrue(row(["B", "A"], expected)["matches"])
        seed = row(["A"], expected)
        self.assertFalse(seed["matches"])
        self.assertEqual(seed["missing_facts"], ["B"])
        self.assertFalse(row(["A", "C"], expected)["matches"])

@unittest.skipUnless(sys.platform == "darwin", "requires the macOS sandbox")
class MacIsolation(unittest.TestCase):
    def test_seeded_bootstrap_change_is_refused_before_any_row(self):
        spec = importlib.util.spec_from_file_location("reading", Path(__file__).parents[1] / "reading.py")
        reading = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(reading)
        with tempfile.TemporaryDirectory() as tmp:
            origin = Path(tmp)
            chrome = origin / "Chrome.app/Contents/MacOS/Chrome"
            chrome.parent.mkdir(parents=True)
            chrome.touch()
            chrome.parents[1].joinpath("Info.plist").write_bytes(
                reading.plistlib.dumps({"CFBundleShortVersionString": "fixture"}))
            bootstrap = b"packed bootstrap"
            (origin / "pack.json").write_text(json.dumps({
                "hash": "b" * 64, "bootstrap_sha256": hashlib.sha256(bootstrap).hexdigest(),
                "commit": "c" * 40, "target": "aarch64-apple-darwin",
            }))
            (origin / "exact-bootstrap").write_bytes(bootstrap + b"!")
            with patch.object(sys, "argv", ["reading.py", str(origin), "packed", "--probe"]), \
                    patch.dict(os.environ, {"CHROME": str(chrome)}), \
                    patch.object(reading, "mac_load", return_value=(0, 0)):
                with self.assertRaisesRegex(SystemExit, "toolchain.bootstrap-mismatch: .*exact-bootstrap"):
                    reading.main()

    def test_reading_refuses_an_old_pack_before_using_the_current_bootstrap(self):
        with tempfile.TemporaryDirectory() as tmp:
            origin = Path(tmp)
            (origin / "commits").mkdir()
            (origin / "pack.json").write_text(json.dumps({"hash": "b" * 64}))
            (origin / "commits" / ("c" * 40 + ".json")).write_text(json.dumps({"hash": "a" * 64}))
            result = subprocess.run([sys.executable, pack.ROOT / "toolchain/reading.py", origin, "a" * 64, "--probe"],
                                    env=dict(os.environ, CHROME=str(origin / "missing")), capture_output=True, text=True)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("the origin's bootstrap belongs to its current pack", result.stderr)

    def test_seeded_compiler_execution_refuses_the_reading(self):
        spec = importlib.util.spec_from_file_location("reading", Path(__file__).parents[1] / "reading.py")
        reading = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(reading)
        compiler = Path(subprocess.check_output(["xcrun", "--find", "clang"], text=True).strip()).resolve()
        with tempfile.TemporaryDirectory(dir="/private/tmp") as tmp:
            root = Path(tmp)
            home = root / "home"
            home.mkdir()
            env = {"HOME": str(home), "PATH": str(root), "TMPDIR": str(root)}
            clean = reading.mac_sandbox(root, ["/bin/cat"])
            reading.canaries(env, clean)
            checked = reading.compiler_canary(clean, env)
            ps = subprocess.check_output([*clean, "/bin/ps", "-p", str(os.getpid()), "-o", "pid="], env=env)
            self.assertEqual(int(ps), os.getpid())
            seeded = reading.mac_sandbox(root, ["/bin/cat", compiler])
            with self.assertRaisesRegex(RuntimeError, "compiler executed"):
                reading.compiler_canary(seeded, env)
            independent = root / "clang"
            shutil.copyfile("/usr/bin/true", independent)
            independent.chmod(0o755)
            seeded = reading.mac_sandbox(root, ["/bin/cat", independent])
            with patch.dict(os.environ, {"PATH": str(root) + os.pathsep + os.environ["PATH"]}):
                with self.assertRaisesRegex(RuntimeError, "compiler executed .*[/]clang"):
                    reading.compiler_canary(seeded, env)
            self.assertGreaterEqual(checked, 2)

class RuntimeInputs(unittest.TestCase):
    def test_real_import_and_missing_wire_table_seed(self):
        import subprocess
        with tempfile.TemporaryDirectory(prefix="browser-", dir=Path.home()) as tmp:
            target = Path(tmp)
            tracked = set(subprocess.check_output(["git", "ls-files"], cwd=pack.ROOT, text=True).splitlines())
            pack.copy_browser(pack.ROOT, target, tracked)
            module = (target / "tools/browser/launch.mjs").as_uri()
            args = ["bun", "-e", "await import(" + json.dumps(module) + ");process.stdout.write('ready')"]
            valid = subprocess.run(args, capture_output=True, text=True)
            self.assertEqual(valid.returncode, 0, valid.stderr)
            self.assertEqual(valid.stdout, "ready")
            self.assertTrue((target / "session/web/helper.mjs").is_file())
            self.assertTrue((target / "tools/browser/app.schema.json").is_file())
            self.assertTrue((target / "plan/tables/format.json").is_file())
            helper = (target / "session/web/helper.mjs").as_uri()
            (target / "tools/browser/launch.mjs").unlink()
            seed = subprocess.run(
                ["bun", "-e", "await import(" + json.dumps(helper) + ")"],
                capture_output=True,
                text=True,
            )
            self.assertNotEqual(seed.returncode, 0)
            self.assertIn("launch.mjs", seed.stderr)

class ExternalParts(unittest.TestCase):
    def test_external_parts_copies_blob_embeds_manifest_and_refuses_tampering(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ext = root / "external"
            origin = root / "origin"
            core = root / "core"
            for d in (ext, origin, core):
                d.mkdir(parents=True)
            blob = b"fake-tar-gz-bytes"
            digest = hashlib.sha256(blob).hexdigest()
            (ext / f"{digest}.tar.gz").write_bytes(blob)
            manifest = {"schema_version": 1, "target": "aarch64-apple-ios", "hosts": [{"id": "dev-device"}]}
            (ext / "ios-dev-host.json").write_text(json.dumps({
                "name": "ios-dev-host",
                "hash": digest,
                "archive_bytes": len(blob),
                "manifest": manifest,
            }))
            parts, pins = pack.load_external_parts(ext, origin, core)
            self.assertEqual(parts["ios-dev-host"], {"hash": digest, "archive_bytes": len(blob)})
            self.assertEqual(pins["ios-dev-host"], {"sha256": digest, "archive_bytes": len(blob)})
            self.assertTrue((origin / f"{digest}.tar.gz").is_file())
            embedded = (core / "share/host-manifests/ios-dev-host.json").read_bytes()
            self.assertEqual(json.loads(embedded), manifest)
            self.assertTrue(embedded.endswith(b"\n"))
            self.assertNotIn(b"\r", embedded)

            # Seeded tamper: mutating the archive bytes fails closed.
            (ext / f"{digest}.tar.gz").write_bytes(b"tampered")
            with self.assertRaisesRegex(SystemExit, "toolchain.external-part-invalid: .*mismatch"):
                pack.load_external_parts(ext, origin, core)

            # Seeded unknown part name fails closed.
            (ext / f"{digest}.tar.gz").write_bytes(blob)
            (ext / "ios-dev-host.json").write_text(json.dumps({
                "name": "rogue-part",
                "hash": digest,
                "archive_bytes": len(blob),
            }))
            with self.assertRaisesRegex(SystemExit, "toolchain.external-part-invalid: .*rogue-part"):
                pack.load_external_parts(ext, origin, core)

    def test_managed_compiler_joins_only_releases_that_supply_it(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            tool = root / "exact-bootstrap"
            tool.write_bytes(b"bootstrap")
            prepared = root / "managed"
            compiler = prepared / "rust/bin/rustc"
            compiler.parent.mkdir(parents=True)
            compiler.write_bytes(b"compiler")

            wasm = Path("lib/rustlib") / pack.WASM_TARGET
            for mode in ["without", "with", "refused", "windows"]:
                target = pack.WINDOWS_X64 if mode == "windows" else "x86_64-unknown-linux-gnu"
                evaluator = None
                if mode == "windows":
                    std = prepared / "rust" / wasm / "lib/libstd-pin.rlib"
                    std.parent.mkdir(parents=True)
                    std.write_bytes(b"wasm")
                    host = Path("rust/lib/rustlib") / target / "lib/libstd-pin.rlib"
                    (prepared / host).parent.mkdir(parents=True)
                    (prepared / host).write_bytes(b"host")
                    evaluator = (tool, [])
                stage, origin = root / mode, root / mode / "origin"
                origin.mkdir(parents=True)
                previous = origin / tool.name
                previous.write_bytes(b"previous bootstrap")
                args = [str(origin)] + ([] if mode == "without" else ["--managed-rust", str(prepared)])
                *_, selected = pack.parse_cli(args)
                pins = {}

                def archive(argv, **kwargs):
                    directory, name = Path(argv[2]), argv[6]
                    self.assertEqual(argv[4], "any" if name == "web-motion" else target)
                    self.assertIn("--verify-payload", argv)
                    if name == "web-bake":
                        self.assertEqual((directory / wasm / "lib/libstd-pin.rlib").read_bytes(), b"wasm")
                    if name == "managed-rust":
                        if mode == "windows":
                            self.assertFalse((directory / "rust" / wasm).exists())
                            self.assertEqual((directory / host).read_bytes(), b"host")
                        self.assertEqual((directory / "rust/bin/rustc").read_bytes(), b"compiler")
                        if mode == "refused":
                            raise subprocess.CalledProcessError(1, argv)
                    if name == "core":
                        self.assertFalse((directory / "rust").exists())
                        pins.update(json.loads(Path(argv[7]).read_bytes()))
                    return json.dumps({"hash": hashlib.sha256(name.encode()).hexdigest(), "archive_bytes": 42})

                def command(*args):
                    return target if args[1] == "target" else "1"

                with patch.object(pack, "command", command), patch.object(pack, "copy_browser"), \
                     patch.object(pack.shutil, "which", return_value=str(tool)), \
                     patch.object(pack.subprocess, "check_output", archive):
                    if mode == "refused":
                        with self.assertRaises(subprocess.CalledProcessError):
                            pack.pack_staged(origin, stage, "c" * 40, target, tool, tool, tool, managed_rust=selected)
                        self.assertEqual(previous.read_bytes(), b"previous bootstrap")
                        self.assertFalse((origin / "pack.json").exists())
                        continue
                    record = pack.pack_staged(origin, stage, "c" * 40, target, tool, tool, tool,
                                              managed_rust=selected, web_bake=evaluator)
                if mode == "windows":
                    self.assertEqual(std.read_bytes(), b"wasm")
                    self.assertIn("web-bake", pins)
                self.assertEqual(pins.keys(), record["parts"].keys())
                self.assertEqual("managed-rust" in pins, mode in ("with", "windows"))
                if selected:
                    part = record["parts"]["managed-rust"]
                    self.assertEqual(pins["managed-rust"], {"sha256": part["hash"], "archive_bytes": part["archive_bytes"]})

    def test_wasm_sysroot_selects_host_evaluator_and_only_target_libraries(self):
        for target, suffix in (("aarch64-apple-darwin", ""), (pack.WINDOWS_X64, ".exe")):
            with self.subTest(target=target):
                self.check_web_bake(target, suffix)

    def check_web_bake(self, target, suffix):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder).resolve()
            compiler = root / "managed"
            env = {"CARGO_BUILD_BUILD_DIR": str(root / "builder-cache")}
            run = lambda: pack.build_web_bake(compiler, target, root / "bootstrap", ["cargo", "build"], env)
            self.assertIsNone(run())
            std = compiler / "rust/lib/rustlib" / pack.WASM_TARGET / "lib"
            std.mkdir(parents=True)
            (std / "libstd-pin.rlib").touch()
            with self.assertRaisesRegex(SystemExit, "toolchain.web-bake-incomplete"):
                run()
            for relative in ("bin/cargo", f"lib/rustlib/{target}/bin/rust-lld"):
                binary = compiler / "rust" / (relative + suffix)
                binary.parent.mkdir(parents=True)
                binary.touch(mode=0o755)
            directory = root / "target" / pack.WASM_TARGET / "web"
            plan = directory / "libexact_plan.rlib"
            dep = directory / "deps/libexact_num-pin.rlib"

            def artifacts(argv, *, env, **kwargs):
                output = Path(argv[argv.index("--target-dir") + 1])
                intermediates = Path(env["CARGO_BUILD_BUILD_DIR"])
                files = [output / pack.WASM_TARGET / "web/libexact_plan.rlib",
                         intermediates / pack.WASM_TARGET / "web/deps/libexact_num-pin.rlib",
                         intermediates / "web/libserde.rlib", plan.with_suffix(".rmeta")]
                return json.dumps({"reason": "compiler-artifact", "filenames": list(map(str, files))})

            with patch.object(pack, "ROOT", root), patch.object(pack, "command") as verify, \
                    patch.object(pack.subprocess, "run") as native, patch.object(pack.subprocess, "check_output", side_effect=artifacts) as build:
                helper, libraries = run()
                verify.assert_called_once_with(str(root / "bootstrap"), "verify-payload", "managed-rust", target, str(compiler))
                self.assertEqual(libraries, [plan, dep])
                self.assertEqual(helper, root / pack.BUILD_DIRECTORY / target / pack.BUILD_PROFILE / ("exact-web-bake" + suffix))
                expected = {**env, "RUSTFLAGS": "-Ctarget-feature=+crt-static"} if suffix else env
                self.assertEqual(native.call_args.kwargs["env"], expected)
                self.assertNotIn("RUSTFLAGS", build.call_args.kwargs["env"])
                self.assertEqual(build.call_args.kwargs["env"]["RUSTC"], str(compiler / ("rust/bin/rustc" + suffix)))
                build.side_effect = None
                build.return_value = json.dumps({"reason": "build-finished"})
                with self.assertRaisesRegex(SystemExit, "Cargo did not report"):
                    run()

    def test_parse_cli_version_label_validates_semver(self):
        hourly, selected, ext, ver, _ = pack.parse_cli(["/tmp/origin", "--version", "1.2.3-rc.1"])
        self.assertFalse(hourly)
        self.assertEqual(selected, "/tmp/origin")
        self.assertIsNone(ext)
        self.assertEqual(ver, "1.2.3-rc.1")
        with self.assertRaisesRegex(SystemExit, "toolchain.version-invalid"):
            pack.parse_cli(["/tmp/origin", "--version", "not-semver"])

if __name__ == "__main__":
    unittest.main()
