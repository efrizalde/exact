"""Worker and publisher invariants. Run with python3 toolchain/tests/mobile_products.py."""
import hashlib
import json
import shlex
from pathlib import Path
import sys
import tarfile
import tempfile
from types import SimpleNamespace
from unittest.mock import patch
import unittest
from zipfile import ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import mobile_release as release
import mobile_worker as worker
import expo_handoff as expo


class Products(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.app = self.root / "shop"
        self.app.mkdir()
        (self.app / "app.contract").write_text("component Shop:\n  view:\n    text \"Hi\"\n")
        (self.app / "app.json").write_text('{"app":{"id":"dev.exact.shop","name":"Shop"}}')
        self.source = release.source_id(self.app)

    def test_input_must_bind_approved_source_and_every_byte(self):
        prepared = self.root / "worker"
        prepared.mkdir()
        (prepared / "base.zip").write_bytes(b"first")
        approval = release.seal(prepared, {"source": self.source, "platform": "android"})
        release.verify(prepared, approval)
        for name in ("base.zip", "extra", "input.json"):
            p = prepared / name
            saved = p.read_bytes() if p.exists() else None
            p.write_bytes(b"changed")
            with self.assertRaises(ValueError):
                release.verify(prepared, approval)
            if saved is None:
                p.unlink()
            else:
                p.write_bytes(saved)
        with self.assertRaises(ValueError):
            release.verify(prepared, "0" * 64)
        (self.app / "app.contract").write_text("different")
        self.assertNotEqual(self.source, release.source_id(self.app))

    def test_links_are_refused(self):
        (self.app / "other.contract").symlink_to("app.contract")
        with self.assertRaises(ValueError):
            release.source_id(self.app)

    def test_archive_rejects_duplicate_and_escaping_paths(self):
        for name in ["../escape", "/absolute", "two/../entries", r"a\b"]:
            archive = self.root / "bad.zip"
            with ZipFile(archive, "w") as z:
                z.writestr(name, b"bad")
            with self.assertRaises(ValueError):
                release.members(archive)
        with self.assertWarns(UserWarning):
            with ZipFile(archive, "w") as z:
                z.writestr("same", b"one")
                z.writestr("same", b"two")
        with self.assertRaises(ValueError):
            release.members(archive)

    def test_no_overwrite_on_failure_or_success(self):
        out = self.root / "new"
        with self.assertRaises(ValueError):
            with release.publish(out) as d:
                (d / "app.aab").write_bytes(b"partial")
                raise ValueError("stop")
        self.assertFalse(out.exists())
        out.mkdir()
        with self.assertRaises(FileExistsError):
            with release.publish(out):
                self.fail("must refuse existing destinations")

    def test_preview_does_not_accept_a_simulator_or_empty_ipa(self):
        p = self.root / "preview.ipa"
        with ZipFile(p, "w") as z:
            z.writestr("Payload/Fake.app/Info.plist", b"fake")
        with self.assertRaises(ValueError):
            expo.preview(p)

    def test_submission_names_an_explicit_artifact_and_profile(self):
        command = expo.submit_command("android", "Shop.aab")
        self.assertEqual(command[command.index("--profile") + 1], "exact")
        self.assertEqual(command[command.index("--path") + 1], "Shop.aab")
        self.assertNotIn("--latest", command)


    def fake_receipt(self, platform="android", rehearsal=False):
        root = self.root / platform
        root.mkdir()
        name = "app.aab" if platform == "android" else "app.ipa"
        (root / name).write_bytes(b"synthetic package")
        (root / "symbols.zip").write_bytes(b"synthetic symbols")
        record = dict(platform=platform, id="dev.exact.shop", version="1.0", build="2",
                      product="android" if platform == "android" else "ios-archive",
                      schema=1, plan="plan", native="identity", rehearsal=rehearsal,
                      source="private", files=release.inventory(root))
        data = release.encode(record)
        (root / "receipt.json").write_bytes(data)
        return SimpleNamespace(input=root, expect=release.digest(data), service="submit",
                               project_id="11111111-1111-4111-8111-111111111111",
                               slug="sample", app_id=record["id"], asc_id=None,
                               out=self.root / (platform + "-submit"))

    def test_refuse_rehearsal_and_mismatched_app_or_symbols(self):
        with self.assertRaisesRegex(ValueError, "rehearsal"):
            expo.prepare(self.fake_receipt(rehearsal=True))
        args = self.fake_receipt("ios")
        with self.assertRaisesRegex(ValueError, "App Store Connect"):
            expo.prepare(args)
        args.asc_id = "123456"
        args.app_id = "other"
        with self.assertRaisesRegex(ValueError, "app ID"):
            expo.prepare(args)
        args.app_id = "dev.exact.shop"
        for name in ("symbols.zip", "app.ipa"):
            file = args.input / name
            saved = file.read_bytes()
            file.write_bytes(b"changed")
            with self.assertRaises(ValueError):
                expo.observe(args.input, args.expect)
            with self.assertRaises(ValueError):
                expo.prepare(args)
            self.assertFalse(args.out.exists())
            file.write_bytes(saved)
        self.assertNotIn("source", expo.observe(args.input, args.expect))
        result = expo.prepare(args)
        self.assertEqual(result["status"], "recipe")
        self.assertEqual(result["argv"][-1], "app.ipa")

    def test_source_archive_receipt_requires_signed_evidence_and_hands_off_only_the_ipa(self):
        args = self.fake_receipt("ios")
        args.asc_id = "123456"
        path = args.input / "receipt.json"
        record = json.loads(path.read_bytes())
        record.update(product="ios", team="T", certificate="a" * 64)
        path.write_bytes(release.encode(record))
        args.expect = release.sha(path)
        with self.assertRaises(ValueError):
            expo.prepare(args)
        path.unlink()
        (args.input / "signed.xcarchive.zip").write_bytes(b"archive")
        record.update(files=release.inventory(args.input))
        path.write_bytes(release.encode(record))
        args.expect = release.sha(path)
        recipe = expo.prepare(args)
        self.assertEqual(recipe["argv"], [
            "eas", "submit", "--platform", "ios", "--profile", "exact",
            "--no-auto-testflight-setup", "--path", "app.ipa",
        ])
        config = json.loads((args.out / "eas.json").read_bytes())
        self.assertEqual(config["submit"]["exact"]["ios"], {"ascAppId": "123456"})
        self.assertEqual(set(recipe["files"]), {"eas.json", "app.json", "package.json", "app.ipa"})

    @unittest.skipUnless(release.shutil.which("keytool") and release.shutil.which("java"), "needs a JDK")
    def test_android_readiness_requires_the_effective_private_key_password(self):
        tool = self.root / "tool.jar"
        tool.write_bytes(b"fixture")
        store = self.root / "store.jks"
        env = dict(EXACT_STORE_ALIAS="upload", EXACT_STORE_PASSWORD="test-store",
                   EXACT_KEY_PASSWORD="test-key", EXACT_STORE_KEYSTORE=str(store),
                   EXACT_BUNDLETOOL=str(tool))
        with patch.dict(release.os.environ, env), patch.object(release, "BUNDLETOOL", release.sha(tool)):
            args = ["-alias", "upload", "-storepass:env", "EXACT_STORE_PASSWORD", "-keystore", store]
            release.run("keytool", "-genkeypair", *args, "-storetype", "JKS", "-keyalg", "RSA",
                        "-keypass:env", "EXACT_KEY_PASSWORD", "-dname", "CN=Test")
            cert = release.run("keytool", "-exportcert", *args, binary=True)
            settings = release.os.environ
            settings["EXACT_STORE_CERT_SHA256"] = release.digest(cert)
            self.assertTrue(release.readiness("android", {"rehearsal": True})["ready"])
            for password in ("", "wrong-key"):
                settings["EXACT_KEY_PASSWORD"] = password
                report = release.readiness("android", {"rehearsal": True})
                self.assertFalse(report["ready"])
                self.assertIn("EXACT_KEY_PASSWORD", report["blockers"][0])
                self.assertNotIn("test-store", str(report))
                self.assertNotIn("wrong-key", str(report))
            public = self.root / "cert.der"
            public.write_bytes(cert)
            store.unlink()
            release.run("keytool", "-importcert", *args, "-file", public, "-noprompt")
            report = release.readiness("android", {"rehearsal": True})
            self.assertFalse(report["ready"])
            self.assertIn("EXACT_STORE_ALIAS", report["blockers"][0])

    def test_pinned_apple_profile_has_exact_grants_and_one_identity(self):
        _, meta = self.prepared("ios")
        meta["product"] = "ios"
        grants = {"application-identifier": "T.dev.exact.shop",
                  "com.apple.developer.team-identifier": "T", "get-task-allow": False}
        future = release.datetime.datetime(2099, 1, 1)
        profile = dict(TeamIdentifier=["T"], Name="Distribution", UUID="U",
                       ExpirationDate=future, Entitlements=grants, DeveloperCertificates=[b"leaf"])
        env = dict(EXACT_APPLE_TEAM="T", EXACT_APPLE_PROFILE="U",
                   EXACT_STORE_CERT_SHA256=release.digest(b"leaf"))
        folder = self.root / "Library/MobileDevice/Provisioning Profiles"
        folder.mkdir(parents=True)
        (folder / "store.mobileprovision").touch()
        selector = hashlib.sha1(b"leaf").hexdigest().upper()
        names = f'  1) {selector} "Apple Distribution: Example (T)"'
        with patch.dict(release.os.environ, env, clear=True), patch.object(Path, "home", return_value=self.root), \
             patch.object(release, "read_profile", return_value=profile), \
             patch.object(release, "run", return_value=names) as run:
            self.assertEqual(release.apple_identity(meta)[2:4], (grants, selector))
            uuid = "11111111-1111-4111-8111-aaaaaaaaaaaa"
            with patch.dict(release.os.environ, {"EXACT_APPLE_PROFILE": uuid}):
                with patch.dict(profile, Name=uuid):
                    with self.assertRaisesRegex(ValueError, "profile"):
                        release.apple_identity(meta)
                    with self.assertRaisesRegex(ValueError, "profile"):
                        release.profile_grants(profile, meta)
                with patch.dict(profile, UUID=uuid.upper()):
                    self.assertEqual(release.apple_identity(meta)[2:4], (grants, selector))
            ios = names.replace("Apple Distribution", "iPhone Distribution")
            run.return_value = ios
            self.assertEqual(release.apple_identity(meta)[2:4], (grants, selector))
            for bad in (ios.replace("iPhone Distribution", "iPhone Developer"),
                        names.replace("Apple Distribution", "Apple Development"),
                        ios.replace(selector, "0" * 40), ios + "\n" + names):
                run.return_value = bad
                with self.assertRaises(ValueError):
                    release.apple_identity(meta)
            run.return_value = names
            for change in (dict(TeamIdentifier=["wrong"]), dict(UUID="wrong"),
                           dict(ProvisionedDevices=[]), dict(ProvisionsAllDevices=True),
                           dict(ExpirationDate=release.datetime.datetime(2000, 1, 1))):
                with self.assertRaises(ValueError):
                    release.profile_grants(dict(profile, **change), meta)
            for key, value in (("get-task-allow", True), ("application-identifier", "T.*"),
                               ("keychain-access-groups", ["different"])):
                other = dict(profile, Entitlements={**grants, key: value})
                with self.assertRaises(ValueError):
                    release.profile_grants(other, meta)
            shared = {**grants, "keychain-access-groups": ["T.shared"]}
            profile["Entitlements"] = shared
            imported = dict(meta, product="ios-archive")
            with patch.object(release.shutil, "which", return_value="installed"):
                self.assertFalse(release.readiness("ios", meta)["ready"])
                self.assertTrue(release.readiness("ios", imported)["ready"])
                shared["get-task-allow"] = True
                self.assertFalse(release.readiness("ios", imported)["ready"])
            profile["Entitlements"] = grants
            run.return_value = ""
            with self.assertRaisesRegex(ValueError, "private key"):
                release.apple_identity(meta)
            profile["DeveloperCertificates"] = [b"wrong"]
            with self.assertRaisesRegex(ValueError, "SHA256"):
                release.apple_identity(meta)

    def test_import_checks_embedded_profile_and_signed_grants_separately(self):
        meta = dict(product="ios-archive", id="dev.exact.shop")
        grants = {"application-identifier": "T.dev.exact.shop", "keychain-access-groups": ["T.shared"],
                  "com.apple.developer.team-identifier": "T", "get-task-allow": False}
        signed = dict(grants)
        profile = dict(TeamIdentifier=["T"], UUID="U", Name="Store", DeveloperCertificates=[b"leaf"],
                       Entitlements=grants, ExpirationDate=release.datetime.datetime(2099, 1, 1))
        env = dict(EXACT_APPLE_TEAM="T", EXACT_APPLE_PROFILE="U",
                   EXACT_STORE_CERT_SHA256=release.digest(b"leaf"))

        def codesign(tool, mode, option, *args, **kwargs):
            self.assertEqual(tool, "codesign")
            if option == "--entitlements":
                return release.plistlib.dumps(signed)
            if option.startswith("--extract-certificates="):
                Path(option.split("=", 1)[1] + "0").write_bytes(b"leaf")

        with patch.dict(release.os.environ, env, clear=True), \
             patch.object(release, "run", side_effect=codesign), \
             patch.object(release, "check_distribution_leaf"), \
             patch.object(release, "read_profile", return_value=profile):
            release.distribution(self.root, meta)
            profile["UUID"] = "other"
            with self.assertRaisesRegex(ValueError, "unexpected App Store profile"):
                release.distribution(self.root, meta)
            profile["UUID"] = "U"
            for source in (grants, signed):
                source["get-task-allow"] = True
                with self.assertRaisesRegex(ValueError, "debug grants"):
                    release.distribution(self.root, meta)
                source["get-task-allow"] = False

    def test_distribution_certificate_uses_the_common_name(self):
        for label in ("Apple Distribution", "iPhone Distribution"):
            subject = f"subject=\n    CN={label}: Example (T)\n    OU=T"
            with patch.object(release, "run", return_value=subject):
                release.check_distribution_leaf(self.root / "leaf")
        for subject in ("CN=iPhone Developer: Example (T)\n    O=Apple Distribution: Example",
                        "CN=Apple Development: iPhone Distribution: Example",
                        "CN=Apple Distribution: Example\n    CN=iPhone Developer: Example"):
            with patch.object(release, "run", return_value=subject), self.assertRaises(ValueError):
                release.check_distribution_leaf(self.root / "leaf")

    def test_source_export_rechecks_signed_archive_and_exported_resources(self):
        root, meta = self.prepared("ios")
        meta["product"] = "ios"
        app = root / "App.xcarchive/Products/Applications/Hello.app"
        app.mkdir(parents=True)
        (root / "App.xcarchive/dSYMs").mkdir()
        info = {"CFBundleExecutable": "Hello"}
        approved = dict(info, NSMicrophoneUsageDescription="Record a note.")
        resources = {"launch.exls": b"approved", "PrivacyInfo.xcprivacy": b"approved",
                     "Info.plist": release.plistlib.dumps(approved)}
        for name, data in resources.items():
            (app / name).write_bytes(data)
        expected = (meta["native"], meta["plan"])

        def export(*argv):
            self.assertEqual(argv[:2], ("xcodebuild", "-exportArchive"))
            options = release.plistlib.loads(argv[-1].read_bytes())
            self.assertEqual(options["signingCertificate"], "pinned")
            self.assertEqual(options["provisioningProfiles"], {meta["id"]: "UUID"})
            dest = argv[argv.index("-exportPath") + 1]
            dest.mkdir()
            with ZipFile(dest / "App.ipa", "w") as z:
                for name, data in dict(resources, Hello=b"binary").items():
                    z.writestr("Payload/Hello.app/" + name, data)

        env = dict(EXACT_APPLE_TEAM="T", EXACT_STORE_CERT_SHA256="a" * 64,
                   EXACT_APPLE_PROFILE="UUID")
        with patch.dict(release.os.environ, env, clear=True), \
             patch.object(release, "sign_archive", return_value=("pinned", "UUID")), \
             patch.object(release, "apple_archive", return_value=expected) as archive, \
             patch.object(release, "apple_product", return_value=expected) as product, \
             patch.object(release, "run", side_effect=export) as command:
            archive.side_effect = [expected, ("wrong", expected[1])]
            with self.assertRaisesRegex(ValueError, "signing changed"):
                release.sign_apple(root, meta, self.root, self.root)
            command.assert_not_called()
            archive.side_effect = None
            for name in (*resources, "plan", "ok"):
                work = self.root / name
                work.mkdir()
                if name in resources:
                    original = resources[name]
                    resources[name] = release.plistlib.dumps(info) if name == "Info.plist" else b"changed"
                product.return_value = ("wrong", "wrong") if name == "plan" else expected
                if name == "ok":
                    result = release.sign_apple(root, meta, work, work)
                    self.assertEqual(result["team"], "T")
                    self.assertTrue((work / "signed.xcarchive.zip").is_file())
                else:
                    with self.assertRaisesRegex(ValueError, "export changed"):
                        release.sign_apple(root, meta, work, work)
                if name in resources:
                    resources[name] = original
            imported = self.root / "imported"
            imported.mkdir()
            selected = (None, {"UUID": "UUID"}, None, "pinned", "iPhone Distribution: Example")
            with patch.object(release, "apple_identity", return_value=selected):
                release.sign_apple(root, dict(meta, product="ios-archive"), imported, imported)
            self.assertFalse((imported / "signed.xcarchive.zip").exists())

    def test_eas_worker_publishes_an_export_and_draft_together(self):
        root, meta = self.prepared("android")
        (root / "base.zip").write_bytes(b"module")
        approval = release.seal(root, meta)
        policy = self.root / "destination.json"
        cert = "f" * 64
        policy.write_bytes(release.encode(dict(projectId="11111111-1111-4111-8111-111111111111",
                                               slug="shop", appId=meta["id"], certificateSHA256=cert)))
        out = self.root / "published"

        def stage(output, digest=approval):
            return expo.for_cli(self.app, "android", root, digest, output, "1.0", "1", policy, False)

        def sign(cmd, **options):
            self.assertEqual(options["env"]["EXACT_STORE_CERT_SHA256"], cert)
            self.assertEqual(options["cwd"], self.app)
            self.assertEqual(cmd[2], release.__file__)
            self.assertEqual(cmd[3:6], ["android", root, approval])
            if cmd[-1] == "inspect":
                return SimpleNamespace(returncode=0, stdout=b'{"ready": true}', stderr=b"")
            dest = Path(cmd[6])
            dest.mkdir()
            (dest / "app.aab").write_bytes(b"signed")
            (dest / "symbols.zip").write_bytes(b"symbols")
            result = dict(meta, schema=1, certificate=cert, files=release.inventory(dest))
            receipt = dest / "receipt.json"
            receipt.write_bytes(release.encode(result))
            result["receipt_sha256"] = release.sha(receipt)
            return SimpleNamespace(returncode=0, stdout=release.encode(result), stderr=b"")

        with patch.dict(release.os.environ, {}, clear=True), \
             patch.object(expo.subprocess, "run", side_effect=sign) as run:
            with patch.dict(release.os.environ, {"EXACT_STORE_CERT_SHA256": "0" * 64}), \
                 self.assertRaisesRegex(ValueError, "conflicts"):
                stage(out)
            with self.assertRaisesRegex(ValueError, "approval"):
                stage(out, "a" * 64)
            with self.assertRaisesRegex(ValueError, "outside"):
                stage(self.app / "publish")
            run.assert_not_called()
            self.assertTrue(stage("")["ready"])
            self.assertFalse(out.exists())
            with patch.object(expo, "submit", side_effect=ValueError("copy failed")), \
                 self.assertRaisesRegex(ValueError, "copy failed"):
                stage(out)
            self.assertFalse(out.exists())
            result = stage(out)
            self.assertNotIn("EXACT_STORE_CERT_SHA256", release.os.environ)
        self.assertEqual(result["receipt_sha256"], release.sha(out / "export/receipt.json"))
        self.assertEqual(result["submission"]["files"], release.inventory(out / "submit"))
        self.assertEqual((out / "submit/app.aab").read_bytes(), b"signed")
        self.assertFalse((out / "submit/symbols.zip").exists())
        settings = json.loads((out / "submit/eas.json").read_bytes())
        self.assertEqual(settings["submit"]["exact"]["android"],
                         {"track": "internal", "releaseStatus": "draft"})

    def test_eas_destination_can_replay_only_an_approved_release(self):
        args = self.fake_receipt("ios")
        path = args.input / "receipt.json"
        record = json.loads(path.read_bytes())
        record.update(team="ABCDEFGHIJ", certificate="a" * 64, source=self.source)
        path.write_bytes(release.encode(record))
        target = dict(projectId=args.project_id, slug=args.slug, appId=args.app_id, ascAppId="123456",
                      appleTeamId=record["team"], certificateSHA256=record["certificate"],
                      profileUUID="11111111-1111-4111-8111-111111111111")
        policy = self.root / "destination.json"

        def stage(binding, output="", platform="ios", approval=release.sha(path)):
            policy.write_bytes(release.encode(binding))
            return expo.for_cli(self.app, platform, args.input, approval, str(output), "1.0", "2",
                                policy, True)

        for key, wrong in [("projectId", "x"), ("appId", "other.app"), ("ascAppId", "0"),
                           ("appleTeamId", "ABCDEFGHIH"), ("certificateSHA256", "b" * 64),
                           ("groups", ["staff"]), ("profileUUID", "not-a-uuid")]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                stage({**target, key: wrong}, args.out)
            self.assertFalse(args.out.exists())
        with self.assertRaises(ValueError):
            stage(target, args.out, "android")
        with self.assertRaises(ValueError):
            stage(target, args.out, approval="b" * 64)
        self.assertTrue(stage(target)["ready"])
        self.assertFalse(args.out.exists())
        result = stage(target, args.out)
        self.assertEqual(result["argv"][-3:], ["--no-auto-testflight-setup", "--path", "app.ipa"])
        self.assertEqual(set(result["files"]), {"app.json", "package.json", "eas.json", "app.ipa"})
        self.assertEqual(result["expect"], release.digest(release.encode(release.inventory(args.out))))
        self.assertEqual((args.out / "app.ipa").read_bytes(), (args.input / "app.ipa").read_bytes())
        with self.assertRaises(FileExistsError):
            stage(target, args.out)
        (args.input / "app.ipa").write_bytes(b"changed")
        with self.assertRaises(ValueError):
            stage(target)

    def test_isolated_internal_submission_profile(self):
        args = self.fake_receipt()
        args.project_id = "wrong"
        with self.assertRaises(ValueError):
            expo.prepare(args)
        args.project_id = "11111111-1111-4111-8111-111111111111"
        recipe = expo.prepare(args)
        self.assertEqual(recipe["argv"], [
            "eas", "submit", "--platform", "android", "--profile", "exact", "--path", "app.aab",
        ])
        self.assertEqual(set(recipe["files"]), {"eas.json", "app.json", "package.json", "app.aab"})
        config = json.loads((args.out / "eas.json").read_bytes())
        self.assertEqual(config["submit"]["exact"]["android"]["track"], "internal")
        self.assertEqual(config["submit"]["exact"]["android"]["releaseStatus"], "draft")
        check_args = SimpleNamespace(service="verify", input=args.out, expect=recipe["expect"])
        self.assertEqual(expo.prepare(check_args)["status"], "verified")
        (args.out / "app.json").write_text("{}")
        with self.assertRaises(ValueError):
            expo.prepare(check_args)

    def test_apple_worker_builds_from_the_checkout_and_leaves_archive_icons_to_xcode(self):
        # A job can start outside the checkout with a different default Rust.
        with patch("mobile_worker.subprocess.run") as invocation:
            invocation.return_value = SimpleNamespace(returncode=1, stdout=b"")
            with self.assertRaisesRegex(ValueError, "device host"):
                worker.ios_payload(self.app, self.root, self.root, {"product": "ios-payload"})
            self.assertEqual(invocation.call_args.kwargs["cwd"], worker.ROOT)
            self.assertIn(self.app / "app.contract", invocation.call_args.args[0])
            self.assertEqual(invocation.call_args.kwargs["env"].get("EXACT_DEVICE_ICON_OWNER"), "linker")
            with self.assertRaisesRegex(ValueError, "device host"):
                worker.device_product(self.app, self.root, {"product": "ios"})
            self.assertEqual(invocation.call_args.kwargs["env"].get("EXACT_DEVICE_ICON_OWNER"), "xcode")

    def test_module_digest_ignores_workspace_and_packaging_time(self):
        variants = []
        for name in ("direct", "hosted"):
            path = self.root / (name + ".zip")
            with ZipFile(path, "x") as archive:
                worker.add_bytes(archive, "assets/app.plan", b"same plan")
            variants.append(path.read_bytes())
            with ZipFile(path) as archive:
                self.assertEqual(archive.infolist()[0].date_time, (1980, 1, 1, 0, 0, 0))
        self.assertEqual(*variants)

    def test_worker_snapshot_is_explicit_and_never_includes_dotfiles(self):
        (self.app / ".env").write_bytes(b"excluded")
        (self.app / "private.p12").write_bytes(b"excluded")
        selected = expo.source_inventory(self.app)
        self.assertEqual(selected["excluded"], 2)
        args = SimpleNamespace(service="exact-build", input=self.app, out=self.root / "archive",
                               expect=selected["source"])
        result = expo.prepare(args)
        self.assertEqual(result["status"], "blocked")
        with tarfile.open(args.out / "app.tar.gz") as tar:
            self.assertEqual(set(tar.getnames()), {"app.contract", "app.json"})
        args.out = self.root / "job"
        args.service = "build"
        args.platform = "android"
        args.version = "1.2.0"
        args.build_number = "2"
        args.sdk_url = "https://example.org/sdk.tar.gz?private=1"
        args.sdk_sha256 = "f" * 64
        args.project_id = "11111111-1111-4111-8111-111111111111"
        args.slug = "sample"
        with self.assertRaises(ValueError):
            expo.prepare(args)
        args.sdk_url = "https://example.org/sdk.tar.gz"
        result = expo.prepare(args)
        self.assertNotIn("argv", result)
        profile = json.loads((args.out / "eas.json").read_text())["build"]["exact"]
        self.assertTrue(profile["withoutCredentials"])
        job = (args.out / ".eas/build/exact.yml").read_text()
        self.assertIn("--rehearsal", job)
        self.assertIn(args.sdk_sha256, job)
        self.assertNotIn("submit", job)
        args.out = self.root / "changed"
        (self.app / "app.contract").write_bytes(b"different")
        with self.assertRaises(ValueError):
            expo.prepare(args)
        self.assertFalse(args.out.exists())

    def test_static_export_never_copies_a_checkout_or_credentials(self):
        args = SimpleNamespace(input=self.app, out=self.root / "dist", service="hosting",
                               slug="shop", project_id="11111111-1111-4111-8111-111111111111")
        (self.app / "index.html").write_text("web")
        (self.app / ".env").write_text("excluded")
        self.assertNotIn(".env", expo.source_inventory(self.app)["files"])
        args.expect = release.digest(release.encode(release.inventory(self.app)))
        with self.assertRaises(ValueError):
            expo.prepare(args)
        for n in ["app.contract", "app.json", ".env"]:
            (self.app / n).unlink()
        with self.assertRaises(ValueError):
            expo.prepare(args)
        args.expect = release.digest(release.encode(release.inventory(self.app)))
        self.assertNotIn("--prod", expo.prepare(args)["argv"])

    def test_update_rejects_changed_head_missing_blob_and_unlisted_file(self):
        root = self.root / "stage"
        (root / "blobs").mkdir(parents=True)
        manifest = {"assets": {"p": {"sha256": list(hashlib.sha256(b"p").digest()), "bytes": 1}}}
        head = release.encode({"manifest": json.dumps(manifest), "targets": "t", "timestamp": "s"})
        (root / "candidate.json").write_bytes(head)
        args = SimpleNamespace(service="update", input=root, out=self.root / "static",
                               expect="0" * 64)
        with self.assertRaisesRegex(ValueError, "head"):
            expo.prepare(args)
        args.expect = release.digest(head)
        with self.assertRaisesRegex(ValueError, "blob"):
            expo.prepare(args)
        blob = root / "blobs" / release.digest(b"p")
        blob.write_bytes(b"q")
        with self.assertRaisesRegex(ValueError, "blob"):
            expo.prepare(args)
        blob.write_bytes(b"p")
        (root / "other").touch()
        with self.assertRaisesRegex(ValueError, "unexpected"):
            expo.prepare(args)
        self.assertFalse(args.out.exists())
        (root / "other").unlink()
        expo.prepare(args)
        self.assertEqual((args.out / "update.json").read_bytes(), head)

    def test_android_manifest_cannot_drift(self):
        xml = ('<manifest xmlns:android="http://schemas.android.com/apk/res/android" '
               'package="dev.exact.shop" android:versionCode="1" android:versionName="1.0">'
               '<uses-sdk android:targetSdkVersion="36"/><application android:label="Shop"/>'
               '</manifest>')
        meta = dict(id="dev.exact.shop", name="Shop", version="1.0", build="1", rehearsal=True)
        release.android_manifest(xml, meta)
        with self.assertRaises(ValueError):
            release.android_manifest(xml, dict(meta, rehearsal=False))
        for old, bad in [("36", "28"), ("dev.exact.shop", "dev.other"), ("1.0", "1.1"),
                         ("<application ", '<application android:debuggable="true" '),
                         ("<application ", '<application android:usesCleartextTraffic="true" ')]:
            with self.assertRaises(ValueError):
                release.android_manifest(xml.replace(old, bad), meta)
        game = dict(meta, world="plant-life")
        vulkan = ('<uses-feature android:name="android.hardware.vulkan.version" '
                  'android:required="true" android:version="0x00401000"/>')
        xml = xml.replace("<uses-sdk ", '<uses-sdk android:minSdkVersion="33" ')
        xml = xml.replace("<application ", vulkan + "<application ")
        release.android_manifest(xml, game)
        for old, bad in [(vulkan, ""), ("33", "29"), ("0x00401000", "0x00400000"), ("true", "false")]:
            with self.subTest(old=old), self.assertRaises(ValueError):
                release.android_manifest(xml.replace(old, bad), game)

    def test_ci_plans_the_exact_inputs_it_exports(self):
        guide = Path(__file__).resolve().parents[1] / "guides/ci-release.yml"
        lines = guide.read_text().replace("\\\n", " ").splitlines()
        commands = [shlex.split(line) for line in lines if "--store-input" in line]
        self.assertEqual(len(commands), 4)
        for plan, export in zip(commands[:2], commands[2:]):
            plan.remove("--plan")
            self.assertEqual(plan, export)
            platform = plan[plan.index("build") + 1].upper()
            self.assertIn(platform + "_WORKER_SIGNATURE", plan[0])
            for option, suffix in (("--store-input", "INPUT"), ("--expect", "APPROVAL"),
                                   ("--out", "OUT")):
                self.assertEqual(plan[plan.index(option) + 1],
                                 "${" + platform + "_STORE_" + suffix + ":?}")

    def prepared(self, platform):
        root = self.root / platform
        root.mkdir()
        meta = dict(id="dev.exact.shop", name="Shop", platform=platform, version="1.0",
                    build="1", rehearsal=False, source=self.source, compiler="a" * 40,
                    plan=release.digest(b"plan"), product="android" if platform == "android"
                    else "ios-archive", native="b" * 40 if platform == "android"
                    else "12345678-1234-1234-1234-123456789ABC")
        return root, meta

    def preview(self, root, meta, out="", mode="plan"):
        (root / "input.json").unlink(missing_ok=True)
        approval = release.seal(root, meta)
        with patch.object(Path, "cwd", return_value=self.app), \
             patch.dict(release.os.environ, {}, clear=True), \
             patch.object(release, "run", side_effect=AssertionError("unexpected SDK or signer")):
            return release.main(meta["platform"], root, approval, out, "", "", mode)

    def preview_module(self, root, meta, entries, out=""):
        with ZipFile(root / "base.zip", "w") as z:
            for name, data in entries.items():
                z.writestr(name, data)
        return self.preview(root, meta, out)

    def test_plan_refuses_approved_but_unusable_android_modules(self):
        root, meta = self.prepared("android")
        with self.assertRaisesRegex(ValueError, "base.zip"):
            self.preview(root, meta)
        symbols = root / "symbols/arm64-v8a/libexact_android.so"
        symbols.parent.mkdir(parents=True)
        symbols.write_bytes(b"symbols")
        inputs = {"assets/app.plan": b"plan"}
        with self.assertRaisesRegex(ValueError, "base module"):
            self.preview_module(root, meta, inputs)
        inputs.update(dict.fromkeys(("manifest/AndroidManifest.xml", "resources.pb",
                                     "dex/classes.dex", release.LIB), b"file"))
        with self.assertRaisesRegex(ValueError, "arm64"):
            self.preview_module(root, meta, {**inputs, "assets/launch.exls": b"launch"})
        with patch.object(release, "elf", return_value=(meta["native"], "code")):
            for change in (dict(native="c" * 40), dict(plan="d" * 64)):
                with self.assertRaisesRegex(ValueError, "plan or native"):
                    self.preview(root, dict(meta, **change))
            with self.assertRaisesRegex(ValueError, "output"):
                self.preview(root, meta, self.app / "nested")
            with self.assertRaises(FileExistsError):
                self.preview(root, meta, self.root)
            for extra, value, reason in [("assets/world.name", b"plant-life", "world"),
                                         (release.SURFACE, b"renderer", "base module"),
                                         ("assets/launch.exls", b"", "empty")]:
                with self.assertRaisesRegex(ValueError, reason):
                    self.preview_module(root, meta, {**inputs, extra: value})
            out = self.root / "new" / "publish"
            result = self.preview_module(root, meta, inputs, out)
            self.assertFalse(out.parent.exists())
            self.assertIn("native-symbols", result["checked"])
            self.assertIn("signing", result["pending"])
            self.assertFalse(result["store_qualified"])
            self.assertNotIn("files", result)

    def test_play_requires_the_declared_world_and_its_own_symbols(self):
        root, meta = self.prepared("android")
        self.app = worker.ROOT / "apps/plant-life"
        meta.update(id="org.exact3.plant_life", name="Plant Life", source=release.source_id(self.app),
                    world="plant-life")
        raw = self.root / "raw"
        surface = "lib/arm64-v8a/libexact_surface.so"
        for name, data in [(release.LIB, b"host"), (surface, b"renderer"), ("dex/classes.dex", b"dex"),
                           ("unstripped/libexact_android.so", b"host-debug"),
                           ("unstripped/libexact_surface.so", b"renderer-debug")]:
            (raw / name).parent.mkdir(parents=True, exist_ok=True)
            (raw / name).write_bytes(data)
        proto = self.root / "resources.apk"
        with ZipFile(proto, "w") as z:
            for name, data in [("AndroidManifest.xml", b"manifest"), ("resources.pb", b"resources"),
                               ("assets/app.plan", b"plan"), ("assets/world.name", b"plant-life"),
                               ("assets/plant-life.shaders", b"shaders"), ("assets/plant-life.assets", b"art")]:
                z.writestr(name, data)

        def elf(data, symbols):
            self.assertEqual(symbols, data.endswith(b"-debug"))
            code = data.removesuffix(b"-debug")
            return ("b" * 40 if code == b"host" else "c" * 40, release.digest(code))

        with patch.object(release, "elf", elf):
            worker.write_module(raw, proto, root, meta)
            self.assertEqual(self.preview(root, meta)["surface"], "c" * 40)
            with ZipFile(root / "base.zip") as z:
                complete = {n: z.read(n) for n in z.namelist()}
            for missing in (surface, "assets/world.name", "assets/plant-life.shaders", "assets/plant-life.assets"):
                with self.subTest(missing=missing), self.assertRaisesRegex(ValueError, missing):
                    self.preview_module(root, meta, {k: v for k, v in complete.items() if k != missing})
            for name, value in [("assets/world.name", b"drift"), ("assets/plant-life.assets", b""),
                                ("assets/other.shaders", b"extra"), ("lib/arm64-v8a/other.so", b"code")]:
                with self.subTest(name=name), self.assertRaises(ValueError):
                    self.preview_module(root, meta, {**complete, name: value})
            with self.assertRaisesRegex(ValueError, "plan or native"):
                self.preview_module(root, dict(meta, surface="d" * 40), complete)
            debug = root / "symbols/arm64-v8a/libexact_surface.so"
            for wrong in (b"host-debug", b"other-code-debug"):
                debug.write_bytes(wrong)
                with self.assertRaisesRegex(ValueError, "symbol mismatch"):
                    self.preview(root, meta)
            debug.unlink()
            with self.assertRaisesRegex(ValueError, "symbols"):
                self.preview(root, meta)
            with self.assertRaisesRegex(ValueError, "world differs"):
                self.preview(root, {k: v for k, v in meta.items() if k not in ("surface", "world")})

    def declare_apple_purposes(self, meta, purposes):
        manifest = self.app / "app.json"
        config = json.loads(manifest.read_bytes())
        config["apple"] = {"permissions": purposes}
        manifest.write_bytes(release.encode(config))
        meta["source"] = release.source_id(self.app)

    def test_plan_checks_apple_archive_before_requesting_signing_tools(self):
        root, meta = self.prepared("ios")
        archive = root / "App.xcarchive"
        app = archive / "Products/Applications/Shop.app"
        app.mkdir(parents=True)
        plist = release.plistlib.dumps
        (archive / "Info.plist").write_bytes(plist({
            "ApplicationProperties": {"ApplicationPath": "Applications/Shop.app"}}))
        info = dict(CFBundleIdentifier=meta["id"], CFBundleVersion="1",
                    CFBundleShortVersionString="1.0", CFBundlePackageType="APPL",
                    CFBundleExecutable="Shop", CFBundleIcons={"CFBundlePrimaryIcon": {}})
        (app / "Info.plist").write_bytes(plist(info))
        (app / "PrivacyInfo.xcprivacy").write_bytes(plist({}))
        (app / "_CodeSignature").mkdir()
        for name in ("Shop", "hello.plan", "launch.exls", "Assets.car",
                     "embedded.mobileprovision", "_CodeSignature/CodeResources"):
            (app / name).write_bytes(b"plan")
        with self.assertRaisesRegex(ValueError, "dSYM"):
            self.preview(root, meta)
        dwarf = archive / "dSYMs/Shop.app.dSYM/Contents/Resources/DWARF/Shop"
        dwarf.parent.mkdir(parents=True)
        dwarf.write_bytes(b"debug info")
        result = self.preview(root, meta)
        self.assertIn("archive-layout", result["checked"])
        self.assertIn("native-uuid", result["pending"])
        self.assertIn("signing", result["pending"])
        for change, reason in ((dict(plan="c" * 64), "plan"), (dict(build="2"), "identity"),
                               (dict(store_qualified=True), "metadata")):
            with self.assertRaisesRegex(ValueError, reason):
                self.preview(root, dict(meta, **change))
        for path in (dwarf, app / "Shop", app / "Assets.car", app / "embedded.mobileprovision",
                     app / "launch.exls", app / "_CodeSignature/CodeResources"):
            content = path.read_bytes()
            path.write_bytes(b"")
            with self.assertRaises(ValueError, msg=str(path)):
                self.preview(root, meta)
            path.write_bytes(content)
        (app / "launch.exls").unlink()
        self.declare_apple_purposes(meta, {"NSCameraUsageDescription": " Scan items. "})
        with self.assertRaisesRegex(ValueError, "NSCameraUsageDescription"):
            self.preview(root, meta)
        info["NSCameraUsageDescription"] = "Scan items."
        (app / "Info.plist").write_bytes(plist(info))
        self.assertIn("archive-layout", self.preview(root, meta)["checked"])
        (archive / "Info.plist").write_bytes(plist({
            "ApplicationProperties": {"ApplicationPath": "Applications/Other.app"}}))
        with self.assertRaisesRegex(ValueError, "archive path"):
            self.preview(root, meta)

    def unsigned_archive(self):
        root, meta = self.prepared("ios")
        meta.update(product="ios", rehearsal=True)
        archive = root / "App.xcarchive"
        app = archive / "Products/Applications/Hello.app"
        app.mkdir(parents=True)
        plist = release.plistlib.dumps
        (archive / "Info.plist").write_bytes(plist({
            "ArchiveVersion": 2, "ApplicationProperties": {"ApplicationPath": "Applications/Hello.app"}}))
        info = dict(CFBundleIdentifier=meta["id"], CFBundleVersion="1",
                    CFBundleShortVersionString="1.0", CFBundlePackageType="APPL",
                    CFBundleExecutable="Hello", CFBundleIcons={"CFBundlePrimaryIcon": {
                        "CFBundleIconName": "AppIcon"}}, DTPlatformName="iphoneos",
                    DTSDKName="iphoneos27.2", MinimumOSVersion="16.0",
                    DTPlatformBuild="test", DTXcode="2720")
        (app / "Info.plist").write_bytes(plist(info))
        (app / "PrivacyInfo.xcprivacy").write_bytes(plist({}))
        for name in ("Hello", "hello.plan", "launch.exls", "Assets.car"):
            (app / name).write_bytes(b"plan")
        dwarf = archive / "dSYMs/Hello.app.dSYM/Contents/Resources/DWARF/Hello"
        dwarf.parent.mkdir(parents=True)
        dwarf.write_bytes(b"debug info")
        return root, meta, app, info

    def test_store_checks_declared_apple_purposes_without_a_provider(self):
        root, meta, app, info = self.unsigned_archive()
        key = "NSMicrophoneUsageDescription"
        self.declare_apple_purposes(meta, {key: "Record a probe note."})
        meta["rehearsal"] = False

        out = self.root / "export"
        for mode in ("plan", "inspect", "export"):
            with self.subTest(mode=mode), self.assertRaisesRegex(ValueError, f"missing.*{key}.*ios-archive"):
                self.preview(root, meta, out if mode == "export" else "", mode)
        self.assertFalse(out.exists())
        plist = app / "Info.plist"
        info[key] = "An old purpose."
        plist.write_bytes(release.plistlib.dumps(info))
        with self.assertRaisesRegex(ValueError, f"differs.*{key}"):
            self.preview(root, meta)
        info[key] = "Record a probe note."
        plist.write_bytes(release.plistlib.dumps(info))
        self.assertIn("bundle-metadata", self.preview(root, meta)["checked"])

    def test_unsigned_archive_has_its_own_inspection_and_cannot_sign_a_rehearsal(self):
        root, meta, app, info = self.unsigned_archive()
        result = self.preview(root, meta)
        self.assertTrue(result["rehearsal"])
        self.assertIn("archive-layout", result["checked"])
        self.assertIn("signing", result["pending"])
        with self.assertRaisesRegex(ValueError, "rehearsal"):
            release.sign_apple(root, meta, self.root, self.root)
        nested = "nested code.*ios-archive.*externally signed App Store.*ios-payload.*unsigned IPA.*AppDrop"
        for path, reason in (("embedded.mobileprovision", "unsigned"),
                             ("_CodeSignature/CodeResources", "unsigned"),
                             ("Frameworks/Unknown.framework/Other", nested),
                             ("PlugIns/Extra.appex/Extra", nested)):
            extra = app / path
            extra.parent.mkdir(exist_ok=True, parents=True)
            extra.write_bytes(b"extra")
            with self.assertRaisesRegex(ValueError, reason, msg=path):
                self.preview(root, meta)
            extra.unlink()
        info["DTPlatformName"] = "iphonesimulator"
        (app / "Info.plist").write_bytes(release.plistlib.dumps(info))
        with self.assertRaises(ValueError):
            self.preview(root, meta)

    def test_cloud_apk_uses_rehearsal_module_without_signing_material(self):
        root, meta = self.prepared("android")
        (root / "base.zip").write_bytes(b"module")
        (root / "symbols").mkdir()
        (root / "symbols/mapping.txt").write_text("private")
        args = SimpleNamespace(input=root, expect=release.seal(root, meta), service="build-apk",
                               app_id=meta["id"], project_id="11111111-1111-4111-8111-111111111111",
                               slug="sample", out=self.root / "job")
        with self.assertRaisesRegex(ValueError, "rehearsal"):
            expo.prepare(args)
        (root / "input.json").unlink()
        args.expect = release.seal(root, dict(meta, rehearsal=True))
        with patch.object(release, "android_product") as validate:
            result = expo.prepare(args)
            validate.assert_called_once()
        self.assertEqual(set(result["files"]), {"app.json", "eas.json", "package.json",
                                                ".eas/build/exact.yml", "base.zip", "package-lock.json"})
        job = (args.out / ".eas/build/exact.yml").read_text()
        self.assertIn(release.sha(root / "base.zip"), job)
        self.assertIn(release.BUNDLETOOL, job)
        config = json.loads((args.out / "eas.json").read_text())
        self.assertTrue(config["build"]["exact"]["withoutCredentials"])
        self.assertNotIn("submit", config)
        self.assertNotIn("--auto-submit", result["argv"])

    def test_signing_readiness_reports_all_remedies_without_secrets(self):
        with patch.dict(release.os.environ, {"EXACT_STORE_PASSWORD": "sentinel-private"}, clear=True), \
             patch.object(release.shutil, "which", return_value=None), \
             patch.object(release, "run", side_effect=AssertionError("unexpected tool")):
            android = release.readiness("android")
            ios = release.readiness("ios")
        for report, names in [(android, ("EXACT_STORE_KEYSTORE", "EXACT_STORE_ALIAS",
                                         "EXACT_BUNDLETOOL", "jarsigner")),
                              (ios, ("EXACT_APPLE_TEAM", "EXACT_APPLE_PROFILE", "xcodebuild"))]:
            self.assertFalse(report["ready"])
            text = json.dumps(report)
            self.assertNotIn("sentinel-private", text)
            for name in names + ("EXACT_STORE_CERT_SHA256",):
                self.assertIn(name, text)

    def test_source_archive_refuses_presigning_and_background_modes(self):
        with self.assertRaisesRegex(ValueError, "unsigned"):
            release.require_simple_app({"CFBundleExecutable": "Hello"}, signed=False,
                                       entries=["Hello", "_CodeSignature/CodeResources"])
        with self.assertRaisesRegex(ValueError, "capabilities"):
            release.require_simple_app({"UIBackgroundModes": ["remote-notification"]},
                                       signed=False, entries=[])

    def test_wrong_version_and_payload_cannot_enter_signer(self):
        for product in ("android", "ios-payload"):
            root = self.root / product
            root.mkdir()
            meta = dict(id="dev.exact.shop", name="Shop", version="1.0", build="1", rehearsal=True,
                        source=self.source, product=product, platform=product.split("-")[0])
            approval = release.seal(root, meta)
            with self.assertRaises(ValueError):
                release.approve(self.app, root, approval, meta["platform"], "1.0", "2")

    def test_device_archive_project_uses_product_executable_and_app_scheme(self):
        info = {"CFBundleExecutable": "Plant Life", "MinimumOSVersion": "17.0"}
        meta = {"id": "org.example.plant-life"}
        project = worker.archive_project(self.root, info, meta)
        pbx = release.plistlib.loads((project / "project.pbxproj").read_bytes())
        objects = pbx["objects"].values()
        file_ref = next(o for o in objects if o.get("isa") == "PBXFileReference"
                        and o.get("explicitFileType") == "wrapper.application")
        target = next(o for o in objects if o.get("isa") == "PBXNativeTarget")
        config = pbx["objects"][pbx["objects"][target["buildConfigurationList"]]["buildConfigurations"][0]]
        self.assertEqual(file_ref["path"], "Plant Life.app")
        self.assertEqual(target["name"], "App")
        self.assertEqual(target["productName"], "Plant Life")
        self.assertEqual(config["buildSettings"]["PRODUCT_NAME"], "Plant Life")

        copied = self.root / "Plant Life.app"
        copied.mkdir()
        (copied / "Info.plist").write_bytes(release.plistlib.dumps(info))
        privacy = self.root / "PrivacyInfo.xcprivacy"
        privacy.write_bytes(release.plistlib.dumps({}))
        with self.assertRaisesRegex(ValueError, "unexpected device executable"):
            worker.package_device(copied, self.root, self.root / "work", self.root / "dest",
                                  meta, self.root / "icon.png", privacy)
        (copied / "Plant Life").write_bytes(b"bin")
        (copied / "Info.plist").write_bytes(
            release.plistlib.dumps(dict(info, MinimumOSVersion="bad"))
        )
        with self.assertRaisesRegex(ValueError, "invalid device version"):
            worker.package_device(copied, self.root, self.root / "work", self.root / "dest",
                                  meta, self.root / "icon.png", privacy)
        (copied / "Info.plist").write_bytes(release.plistlib.dumps(info))
        (copied / "Assets.car").write_bytes(b"prelinked icon")
        with self.assertRaisesRegex(ValueError, "prelinked"):
            worker.package_device(copied, self.root, self.root / "work", self.root / "dest",
                                  meta, self.root / "icon.png", privacy)


if __name__ == "__main__":
    unittest.main()
