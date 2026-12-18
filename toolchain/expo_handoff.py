"""Prepare optional service inputs without network access (LLP 1265)."""
import argparse
import gzip
import io
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
from types import SimpleNamespace
from uuid import UUID
from zipfile import BadZipFile, ZipFile

import mobile_release as release
from mobile_release import check, encode, inventory, members, only, publish, sha


def preview(path, record=None):
    names = members(path)
    check(sum(bool(re.fullmatch(r"Payload/[^/]+\.app/Info\.plist", n)) for n in names) == 1
          and all(n.startswith("Payload/") for n in names)
          and any(n.endswith(".app/hello.plan") for n in names), "expected an unsigned device IPA")
    with tempfile.TemporaryDirectory() as tmp:
        with ZipFile(path) as z:
            z.extractall(tmp)
        app = only(Path(tmp) / "Payload", "*.app")
        check(record and record["product"] == "ios-payload", "missing unsigned worker record")
        identity = release.apple_product(app, record, signed=False)
        check(identity == (record["native"], record["plan"]), "preview product mismatch")
    return ["npx", "appdrop", path.name]


def submit_command(platform, filename):
    command = ["eas", "submit", "--platform", platform, "--profile", "exact"]
    if platform == "ios":
        command.append("--no-auto-testflight-setup")
    return command + ["--path", filename]


def receipt(root, approval):
    files = inventory(root)
    check(files.pop("receipt.json", {}).get("sha256") == approval, "release receipt mismatch")
    data = (root / "receipt.json").read_bytes()
    check(release.digest(data) == approval, "release receipt changed")
    meta = json.loads(data)
    check(meta["schema"] == 1 and meta["files"] == files, "changed artifact or symbol archive")
    platform = meta["platform"]
    check(platform in ("android", "ios"), "unsupported store")
    name = "app.aab" if platform == "android" else "app.ipa"
    products = ("android",) if platform == "android" else ("ios-archive", "ios")
    check(name in files and "symbols.zip" in files and meta["product"] in products,
          "missing package or symbols")
    if meta["product"] == "ios":
        check("signed.xcarchive.zip" in files and meta.get("team")
              and re.fullmatch("[a-f0-9]{64}", meta.get("certificate", "")),
              "missing signed Apple archive or certificate evidence")
    return meta, name


def validate_project(project_id, slug):
    check(str(UUID(project_id)) == project_id and re.fullmatch(r"[a-zA-Z0-9_-]+", slug),
          "supply the exact Expo project UUID and slug")


def project(dest, project_id, slug, meta=None):
    validate_project(project_id, slug)
    config = {"name": slug, "slug": slug, "extra": {"eas": {"projectId": project_id}}}
    if meta:
        config["version"] = meta["version"]
        if meta["platform"] == "android":
            config["android"] = {"package": meta["id"], "versionCode": int(meta["build"])}
        else:
            config["ios"] = {"bundleIdentifier": meta["id"], "buildNumber": meta["build"]}
    (dest / "app.json").write_bytes(encode({"expo": config}))
    (dest / "package.json").write_bytes(encode({"private": True, "name": "exact-handoff",
                                              "version": "1.0.0"}))


def submit(args, dest):
    meta, name = receipt(args.input, args.expect)
    check(meta["rehearsal"] is False, "cannot submit a rehearsal")
    check(meta["id"] == args.app_id, "store app ID mismatch")
    project(dest, args.project_id, args.slug, meta)
    platform = meta["platform"]
    if platform == "android":
        check(args.asc_id is None, "App Store Connect ID on Android")
        config = {"track": "internal", "releaseStatus": "draft"}
    else:
        check(re.fullmatch(r"[1-9][0-9]*", args.asc_id or ""), "supply the App Store Connect ID")
        config = {"ascAppId": args.asc_id}
    eas = {"submit": {"exact": {platform: config}}}
    (dest / "eas.json").write_bytes(encode(eas))
    shutil.copyfile(args.input / name, dest / name)
    check(sha(dest / name) == meta["files"][name]["sha256"], "package changed during copy")
    return submit_command(platform, name)


def destination(path, platform, app_id):
    settings = json.loads(path.read_bytes())
    fields = {"projectId", "slug", "appId", "certificateSHA256"}
    if platform == "ios":
        fields.update(("appleTeamId", "ascAppId", "profileUUID"))
    check(isinstance(settings, dict) and set(settings) == fields and
          all(isinstance(v, str) for v in settings.values()),
          "use only the documented EAS destination fields")
    check(settings["appId"] == app_id, "destination does not match the app")
    validate_project(settings["projectId"], settings["slug"])
    check(re.fullmatch("[a-f0-9]{64}", settings["certificateSHA256"]),
          "use the lowercase distribution certificate SHA-256")
    if platform == "ios":
        check(re.fullmatch(r"[1-9][0-9]*", settings["ascAppId"]), "invalid App Store Connect ID")
        check(re.fullmatch("[A-Z0-9]{10}", settings["appleTeamId"]) and
              str(UUID(settings["profileUUID"])) == settings["profileUUID"].lower(),
              "invalid Apple team or profile UUID")
    return settings


def match_export(meta, platform, binding, version, build):
    release.version_check(meta["version"], meta["build"])
    check(meta["platform"] == platform and meta["id"] == binding["appId"],
          "wrong export platform or app")
    check(meta["rehearsal"] is False, "cannot submit a rehearsal")
    check(not version or meta["version"] == version, "wrong export version")
    check(not build or meta["build"] == build, "wrong export build number")
    check(meta["certificate"] == binding["certificateSHA256"], "wrong export certificate")
    if platform == "ios":
        check(meta["team"] == binding["appleTeamId"], "wrong export team")


def publisher(app, platform, root, approval, out, version, build, binding):
    pins = {"EXACT_STORE_CERT_SHA256": binding["certificateSHA256"]}
    if platform == "ios":
        pins.update(EXACT_APPLE_TEAM=binding["appleTeamId"], EXACT_APPLE_PROFILE=binding["profileUUID"])
    for name, expected in pins.items():
        actual = os.environ.get(name, expected)
        matches = actual == expected if name == "EXACT_APPLE_TEAM" else actual.lower() == expected.lower()
        check(matches, f"{name} conflicts with the EAS destination")
    # Set public pins only for this invocation. The publisher owns all key access.
    cmd = [sys.executable, "-I", release.__file__, platform, root, approval, out, version, build,
           "export" if out else "inspect"]
    proc = subprocess.run(cmd, cwd=app, env={**os.environ, **pins}, capture_output=True,
                          stdin=subprocess.DEVNULL)
    check(proc.returncode == 0, proc.stderr.decode(errors="replace").strip() or "publisher failed")
    return json.loads(proc.stdout)


def for_cli(app, platform, root, approval, output, version, build, policy, from_export):
    binding = destination(policy, platform, release.identity(app, platform)[0])
    if output:
        out = Path(output)
        check(not any(out.resolve().is_relative_to(p.resolve()) for p in (app, root)),
              "choose a fresh output outside the app and input")
        release.fresh_output(out)
    if from_export:
        meta, _ = receipt(root, approval)
        match_export(meta, platform, binding, version, build)
        if not output:
            return {"ready": True, "destination": binding, "store_qualified": False,
                    "build": meta["build"], "version": meta["version"]}
    else:
        meta = release.approve(app, root, approval, platform, version, build)
        check(meta["rehearsal"] is False, "cannot submit a rehearsal")
        if not output:
            report = publisher(app, platform, root, approval, "", version, build, binding)
            return dict(report, destination=binding)
    with publish(out) as dest:
        if not from_export:
            result = publisher(app, platform, root, approval, dest / "export", version, build, binding)
            match_export(result, platform, binding, version, build)
            root, approval = dest / "export", result["receipt_sha256"]
        submit_dir = dest if from_export else dest / "submit"
        submit_dir.mkdir(exist_ok=True)
        args = SimpleNamespace(input=root, expect=approval, project_id=binding["projectId"],
                               slug=binding["slug"], app_id=binding["appId"],
                               asc_id=binding.get("ascAppId"))
        argv = submit(args, submit_dir)
        files = inventory(submit_dir)
        recipe = {"argv": argv, "directory": str(out if from_export else out / "submit"),
                  "files": files, "expect": release.digest(encode(files)),
                  "version": meta["version"], "build": meta["build"], "store_qualified": False}
        return recipe if from_export else dict(result, submission=recipe)


def cli():
    platform, root, approval, output, version, build, policy, mode = sys.argv[1:]
    try:
        result = for_cli(Path.cwd(), platform, Path(root), approval, output, version, build,
                         Path(policy), mode == "handoff")
        print(json.dumps(result, sort_keys=True))
    except (ValueError, OSError, KeyError, AttributeError, TypeError, BadZipFile) as error:
        sys.exit(f"EAS preparation stopped: {error}")


def observe(root, approval):
    meta, name = receipt(root, approval)
    event = {key: meta[key] for key in ("platform", "id", "version", "build", "plan",
                                        "native", "rehearsal")}
    event.update(release=approval, architecture="arm64", package=meta["files"][name]["sha256"],
                 symbols=meta["files"]["symbols.zip"]["sha256"])
    if "mapping.txt" in meta["files"]:
        event["mapping"] = meta["files"]["mapping.txt"]["sha256"]
    return event


def hosting(args, dest):
    files = inventory(args.input)
    check("index.html" in files and files["index.html"]["bytes"], "missing index.html")
    extensions = {".js", ".mjs", ".html", ".wasm", ".css", ".woff", ".woff2", ".ico",
                  ".webmanifest", ".svg", ".png", ".jpg", ".jpeg", ".webp", ".avif",
                  ".plan", ".bin", ".exls", ".json", ".txt"}
    for name in files:
        check(not any(p.startswith(".") for p in Path(name).parts)
              and Path(name).suffix.lower() in extensions and
              Path(name).name not in {"app.json", "package.json", "eas.json", "input.json",
                                      "receipt.json", "candidate.json", "update.json"},
              f"unexpected static output ({name})")
    check(release.digest(encode(files)) == args.expect, "review the static inventory digest")
    project(dest, args.project_id, args.slug)
    shutil.copytree(args.input, dest / "dist", symlinks=True)
    check(inventory(dest / "dist") == files, "web export changed")
    return ["eas", "deploy", "--export-dir", "dist"]


def source_inventory(root):
    files = inventory(root)
    check({"app.contract", "app.json"} <= files.keys(), "missing app inputs")
    selected = {name: info for name, info in files.items()
                if (name == "app.json" or name.endswith(".contract")) and
                all(not p.startswith(".") for p in Path(name).parts)}
    return {"files": selected, "excluded": len(files) - len(selected),
            "source": release.digest(encode(selected))}


def archive_sources(root, dest, selected):
    check({"app.json", "app.contract"} <= selected.keys(), "incomplete app")
    path = dest / "app.tar.gz"
    with path.open("xb") as stream, gzip.GzipFile(fileobj=stream, mode="wb", mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode="w", format=tarfile.PAX_FORMAT) as tar:
            for name, blob in sorted(selected.items()):
                data = (root / name).read_bytes()
                check(release.digest(data) == blob["sha256"], "source changed during archiving")
                info = tarfile.TarInfo(name)
                info.size = len(data)
                tar.addfile(info, io.BytesIO(data))
    return sha(path)


def build_lock(dest):
    # The custom build has no JS dependencies. EAS still requires its root lockfile.
    package = json.loads((dest / "package.json").read_bytes())
    root = {key: package[key] for key in ("name", "version")}
    (dest / "package-lock.json").write_bytes(encode(
        dict(root, lockfileVersion=3, requires=True, packages={"": root})))


def custom_build(args, dest, source_sha):
    check(all((args.sdk_url, args.sdk_sha256, args.version, args.build_number, args.platform,
               args.project_id, args.slug)), "supply project, platform, version, build number and SDK")
    release.version_check(args.version, args.build_number)
    check(re.fullmatch(r"https://[A-Za-z0-9.-]+/[A-Za-z0-9._/-]+", args.sdk_url)
          and re.fullmatch("[a-f0-9]{64}", args.sdk_sha256), "use a public HTTPS SDK and SHA-256")
    platform = args.platform
    folder = args.input.resolve().name
    check(re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9_.-]*", folder), "use a simple app directory name")
    product = "ios-payload" if platform == "ios" else "android"
    project(dest, args.project_id, args.slug)
    build_lock(dest)
    config = {"withoutCredentials": True, platform: {"config": "exact.yml"}}
    (dest / "eas.json").write_bytes(encode({"build": {"exact": config}}))
    steps = [
        "set -eu",
        "if [ ! -f sdk.tar.gz ]; then",
        f"  curl -fsSL --proto '=https' --proto-redir '=https' -o sdk.tar.gz {args.sdk_url}",
        "fi",
        f"echo '{args.sdk_sha256}  sdk.tar.gz' | shasum -a 256 -c -",
        f"echo '{source_sha}  app.tar.gz' | shasum -a 256 -c -",
        f"mkdir -p sdk source/{folder}",
        "tar -xzf sdk.tar.gz -C sdk",
        f"tar -xzf app.tar.gz -C source/{folder}",
        f"sdk/bin/exact-mobile-worker {product} source/{folder} --version {args.version} "
        f"--build-number {args.build_number} --rehearsal --out prepared > approval.json",
        "tar -czf exact-output.tar.gz prepared approval.json",
    ]
    job = """build:
  name: Exact rehearsal
  steps:
    - eas/checkout
    - run:
        name: Compile the approved source with the pinned worker
        command: |
""" + "".join(f"          {step}\n" for step in steps) + """    - eas/upload_artifact:
        name: Save the unsigned product and evidence
        inputs:
          type: build-artifact
          path: exact-output.tar.gz
"""
    directory = dest / ".eas/build"
    directory.mkdir(parents=True)
    (directory / "exact.yml").write_text(job)


def build_apk(args, dest):
    """Make one independently signed test APK from the approved module, never a store upload."""
    meta = release.verify(args.input, args.expect)
    check(meta["rehearsal"] is True and meta["platform"] == meta["product"] == "android",
          "supply an Android rehearsal input")
    check(meta["id"] == args.app_id, "Android app ID mismatch")
    release.version_check(meta["version"], meta["build"])
    release.android_product(args.input, meta)
    project(dest, args.project_id, args.slug, meta)
    build_lock(dest)
    profile = {"distribution": "internal", "withoutCredentials": True,
               "android": {"config": "exact.yml", "buildType": "apk"}}
    (dest / "eas.json").write_bytes(encode({"cli": {"appVersionSource": "local"},
                                           "build": {"exact": profile}}))
    module = dest / "base.zip"
    shutil.copyfile(args.input / module.name, module)
    checksum = sha(module)
    check(checksum == meta["files"][module.name]["sha256"], "module changed during copy")
    job = f"""build:
  name: Exact Android test package
  steps:
    - eas/checkout
    - run:
        name: Verify module and produce one disposable test APK
        command: |
          set -eu
          echo '{checksum}  base.zip' | sha256sum -c -
          curl -fsSL --proto '=https' --proto-redir '=https' -o tool.jar https://github.com/google/bundletool/releases/download/1.18.3/bundletool-all-1.18.3.jar
          echo '{release.BUNDLETOOL}  tool.jar' | sha256sum -c -
          java -jar tool.jar build-bundle --modules=base.zip --output=test.aab
          java -jar tool.jar validate --bundle=test.aab
          scratch=$(mktemp -d)
          trap 'rm -f "$scratch/test.p12" "$scratch/password" && rmdir "$scratch"' EXIT
          openssl rand -hex 20 > "$scratch/password"
          keytool -genkeypair -keystore "$scratch/test.p12" -storepass:file "$scratch/password" -alias rehearsal -dname CN=Rehearsal -keyalg RSA -validity 3
          java -jar tool.jar build-apks --bundle=test.aab --mode=universal --ks="$scratch/test.p12" --ks-key-alias=rehearsal --ks-pass="file:$scratch/password" --output=test.apks
          unzip -p test.apks universal.apk > test.apk
          test -s test.apk
    - eas/upload_artifact:
        inputs:
          path: test.apk
"""
    directory = dest / ".eas/build"
    directory.mkdir(parents=True)
    (directory / "exact.yml").write_text(job)
    return ["eas", "build", "--platform", "android", "--profile", "exact", "--non-interactive"]


def worker_input(args):
    source = source_inventory(args.input)
    result = {"status": "blocked", "needs": "qualified provider SDK and worker provenance", **source}
    if args.out is None:
        return result
    check(args.expect == source["source"], "approve the exact selected source inventory")
    check(not args.out.resolve().is_relative_to(args.input.resolve()), "use an isolated output")
    with publish(args.out) as dest:
        archive_sha = archive_sources(args.input, dest, source["files"])
        if args.service == "build":
            custom_build(args, dest, archive_sha)
        result.update(archive_sha256=archive_sha, expect=release.digest(encode(inventory(dest))))
    return result


def static_generation(root, approval, dest):
    """Expose only the bytes from exact push --stage. The client verifies signatures."""
    files = inventory(root)
    check(files.get("candidate.json", {}).get("sha256") == approval, "wrong signed head")
    head = (root / "candidate.json").read_bytes()
    check(release.digest(head) == approval, "head changed")
    data = json.loads(head)
    check(set(data) <= {"timestamp", "targets", "root_chain", "manifest"} and
          data["targets"] and data["timestamp"], "missing signed metadata")
    assets = json.loads(data["manifest"])["assets"]
    check(assets, "empty generation")
    (dest / "blobs").mkdir()
    declared = set()
    for blob in assets.values():
        digest = bytes(blob["sha256"]).hex()
        name = "blobs/" + digest
        check(len(digest) == 64 and files.get(name) == {"sha256": digest, "bytes": blob["bytes"]},
              "missing or altered blob")
        if name not in declared:
            shutil.copyfile(root / name, dest / name)
            check(sha(dest / name) == digest, "blob changed")
            declared.add(name)
    check(set(files) == declared | {"candidate.json"}, "unexpected staged file")
    (dest / "update.json").write_bytes(head)


def prepare(args):
    kind = args.service
    if kind == "launch":
        return {"status": "onboarding", "url": "https://expo.dev/services/launch"}
    if kind in ("build", "exact-build"):
        return worker_input(args)
    if kind in ("inventory", "verify"):
        files = inventory(args.input)
        approval = release.digest(encode(files))
        if kind == "verify":
            check(approval == args.expect, "directory changed since approval")
            return {"status": "verified", "expect": approval}
        return {"files": files, "expect": approval}
    if kind == "observe":
        return {"status": "local", "correlation": observe(args.input, args.expect)}
    check(not args.out.resolve().is_relative_to(args.input.resolve()), "use an isolated output")
    with publish(args.out) as dest:
        if kind == "update":
            static_generation(args.input, args.expect, dest)
            return {"status": "local", "files": inventory(dest)}
        if kind == "appdrop":
            meta = release.verify(args.input, args.expect)
            path = dest / "unsigned.ipa"
            shutil.copyfile(args.input / path.name, path)
            check(sha(path) == meta["files"][path.name]["sha256"], "payload changed")
            command = preview(path, meta)
        elif kind == "build-apk":
            command = build_apk(args, dest)
        elif kind == "hosting":
            command = hosting(args, dest)
        else:
            command = submit(args, dest)
        files = inventory(dest)
        return {"status": "recipe", "directory": str(args.out), "argv": command,
                "files": files, "expect": release.digest(encode(files))}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="service", required=True)
    subs.add_parser("launch")
    for kind in ("inventory", "verify", "build", "exact-build", "build-apk", "submit", "appdrop", "hosting", "observe", "update"):
        sub = subs.add_parser(kind)
        sub.add_argument("input", type=Path)
        if kind != "inventory":
            sub.add_argument("--expect", required=kind not in ("build", "exact-build"))
        if kind in ("build", "exact-build"):
            sub.add_argument("--out", type=Path)
        if kind == "build":
            sub.add_argument("--platform", choices=["ios", "android"])
            for key in ["version", "build-number", "sdk-url", "sdk-sha256", "project-id", "slug"]:
                sub.add_argument("--" + key)
        if kind in ("build-apk", "submit", "appdrop", "hosting", "update"):
            sub.add_argument("--out", type=Path, required=True)
        if kind in ("build-apk", "submit", "hosting"):
            sub.add_argument("--project-id", required=True)
            sub.add_argument("--slug", required=True)
        if kind in ("build-apk", "submit"):
            sub.add_argument("--app-id", required=True)
        if kind == "submit":
            sub.add_argument("--asc-id")
    try:
        print(json.dumps(prepare(parser.parse_args()), sort_keys=True))
    except (ValueError, OSError, KeyError, TypeError, BadZipFile, plistlib.InvalidFileException) as error:
        sys.exit(f"Handoff stopped: {error}")
