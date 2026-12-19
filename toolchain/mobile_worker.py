"""Prepare immutable native inputs on a trusted checkout (LLP 1265.000)."""
import argparse
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
from xml.etree import ElementTree as XML
from zipfile import ZipFile, ZipInfo, ZIP_DEFLATED

import mobile_release as release
from mobile_release import check, run, ANDROID

ROOT = Path(__file__).resolve().parent.parent


def latest(folder):
    versions = [p for p in folder.iterdir() if re.fullmatch(r"(android-)?\d+(\.\d+)*", p.name)]
    check(versions, "no stable Android SDK in " + str(folder))
    return max(versions, key=lambda p: tuple(map(int, p.name.removeprefix("android-").split("."))))


def add_bytes(archive, name, data, executable=False):
    # Do not let filesystem timestamps or the worker umask change the approval.
    entry = ZipInfo(name)
    entry.create_system = 3
    entry.external_attr = (0o100755 if executable else 0o100644) << 16
    archive.writestr(entry, data, compress_type=ZIP_DEFLATED)


def module(raw, work, dest, meta, icon):
    sdk = Path(release.require("ANDROID_HOME"))
    aapt = latest(sdk / "build-tools") / "aapt2"
    framework = latest(sdk / "platforms") / "android.jar"
    XML.register_namespace("android", ANDROID[1:-1])
    manifest = XML.parse(raw / "AndroidManifest.xml")
    root = manifest.getroot()
    root.set("package", meta["id"])
    root.set(ANDROID + "versionCode", meta["build"])
    root.set(ANDROID + "versionName", meta["version"])
    app = root.find("application")
    app.set(ANDROID + "label", meta["name"])
    resources = []
    if icon:
        res = work / "res/drawable-nodpi"
        res.mkdir(parents=True)
        shutil.copyfile(icon, res / "app_icon.png")
        resources.append(work / "compiled.zip")
        run(aapt, "compile", "--dir", res.parent, "-o", resources[0])
        app.set(ANDROID + "icon", "@drawable/app_icon")
    if (raw / "resources.zip").exists():
        resources.extend(["--stable-ids", raw / "resource-ids.txt", raw / "resources.zip"])
    xml = work / "AndroidManifest.xml"
    manifest.write(xml, encoding="utf-8", xml_declaration=True)
    proto = work / "resources.apk"
    run(aapt, "link", "--proto-format", "-I", framework, "--manifest", xml,
        "-A", raw / "assets", "-o", proto, *resources)
    write_module(raw, proto, dest, meta)


def write_module(raw, proto, dest, meta):
    world = meta.get("world")
    with ZipFile(dest / "base.zip", "x", ZIP_DEFLATED) as base, ZipFile(proto) as apk:
        for name in apk.namelist():
            path = "manifest/" + name if name == "AndroidManifest.xml" else name
            add_bytes(base, path, apk.read(name))
        for path in sorted((raw / "dex").glob("classes*.dex")):
            add_bytes(base, path.relative_to(raw).as_posix(), path.read_bytes())
        for lib in release.android_libraries(world).values():
            add_bytes(base, lib, (raw / lib).read_bytes())
            symbol = dest / release.symbol_path(lib)
            symbol.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(raw / "unstripped" / symbol.name, symbol)
    mapping = raw / "unstripped/mapping.txt"
    if mapping.exists():
        shutil.copyfile(mapping, dest / "symbols/mapping.txt")
    meta.update(release.android_input(dest, world))


def android(app, work, dest, meta, icon):
    check(meta["rehearsal"] or icon, "supply --icon with a PNG for distribution")
    world = release.android_world(app)
    if world:
        meta["world"] = world
    raw = work / "raw"
    subprocess.run([ROOT / "android/hybrid/build.sh", app, "--profile", "release", "--core",
                    "--name", "Exact", "--out", work / "unused.apk", "--play-input", raw],
                   cwd=ROOT, stdout=sys.stderr, check=True)
    module(raw, work, dest, meta, icon)


def device_product(app, work, meta):
    symbols = work / "App.app.dSYM"
    env = dict(os.environ, EXACT_DEVICE_DSYM=str(symbols),
               EXACT_DEVICE_ICON_OWNER="xcode" if meta["product"] == "ios" else "linker",
               CARGO_PROFILE_RELEASE_DEBUG="line-tables-only")
    # Resolve the SDK's pinned Rust toolchain even when called from a job directory.
    command = ["cargo", "run", "--offline", "--quiet", "--profile", "host-dev",
               "--manifest-path", ROOT / "Cargo.toml", "-p", "exact-apple-tool",
               "--bin", "exact-apple-tool", "--", "build", "device", "--app",
               app / "app.contract", "core"]
    result = subprocess.run(command, cwd=ROOT, env=env, stdout=subprocess.PIPE)
    if result.returncode:
        sys.stderr.buffer.write(result.stdout)
        raise ValueError("the device host did not produce a payload")
    product = Path(json.loads(result.stdout)["result"]["bundle"])
    release.inventory(product)
    copied = work / "Payload" / product.name
    shutil.copytree(product, copied)
    info = copied / "Info.plist"
    plist = plistlib.loads(info.read_bytes())
    # The skeleton's development URL schemes depend on the checkout directory.
    for group in plist.get("CFBundleURLTypes", []):
        schemes = group.get("CFBundleURLSchemes", [])
        group["CFBundleURLSchemes"] = [s for s in schemes if s != "exact3" and not s.startswith("exact3-")]
    groups = [g for g in plist.get("CFBundleURLTypes", []) if g["CFBundleURLSchemes"]]
    if groups:
        plist["CFBundleURLTypes"] = groups
    else:
        plist.pop("CFBundleURLTypes", None)
    plist.update(CFBundleName=meta["name"], CFBundleIdentifier=meta["id"], CFBundleDisplayName=meta["name"],
                 CFBundleShortVersionString=meta["version"], CFBundleVersion=meta["build"])
    info.write_bytes(plistlib.dumps(plist))
    target = dict(meta, product="ios-payload")
    meta["native"], meta["plan"] = release.apple_product(copied, target, signed=False)
    check(release.uuid(symbols) == meta["native"], "device symbols do not match")
    return copied, symbols


def ios_payload(app, work, dest, meta):
    copied, symbols = device_product(app, work, meta)
    with ZipFile(dest / "symbols.zip", "x") as archive:
        for name in release.inventory(symbols):
            add_bytes(archive, f"{symbols.name}/{name}", (symbols / name).read_bytes())
    with ZipFile(dest / "unsigned.ipa", "x", ZIP_DEFLATED) as z:
        for name in release.inventory(copied):
            path = copied / name
            add_bytes(z, path.relative_to(work).as_posix(), path.read_bytes(), os.access(path, os.X_OK))


def archive_project(folder, info, meta):
    # Let Xcode produce its own archive and icon metadata. There is no sources or link phase.
    objects = {}

    def add(kind, **fields):
        identifier = f"{len(objects) + 1:024X}"
        objects[identifier] = dict(isa=kind, **fields)
        return identifier

    def configs(**settings):
        config = add("XCBuildConfiguration", name="Release", buildSettings=settings)
        return add("XCConfigurationList", buildConfigurations=[config],
                   defaultConfigurationName="Release", defaultConfigurationIsVisible=0)

    product = info["CFBundleExecutable"]
    app = add("PBXFileReference", explicitFileType="wrapper.application",
              path=f"{product}.app", sourceTree="BUILT_PRODUCTS_DIR")
    assets = add("PBXFileReference", lastKnownFileType="folder.assetcatalog",
                 path="Assets.xcassets", sourceTree="<group>")
    resources = add("PBXResourcesBuildPhase", files=[add("PBXBuildFile", fileRef=assets)],
                    buildActionMask=2147483647, runOnlyForDeploymentPostprocessing=0)
    copy = add("PBXShellScriptBuildPhase", files=[], buildActionMask=2147483647,
               runOnlyForDeploymentPostprocessing=0, alwaysOutOfDate=1,
               shellPath="/bin/sh", name="Copy prelinked device product",
               shellScript='set -eu\n/usr/bin/ditto "$SRCROOT/Files" "$TARGET_BUILD_DIR/$WRAPPER_NAME"\n')
    settings = configs(PRODUCT_NAME=product, PRODUCT_BUNDLE_IDENTIFIER=meta["id"],
                       INFOPLIST_FILE="App.plist", GENERATE_INFOPLIST_FILE="NO",
                       ASSETCATALOG_COMPILER_APPICON_NAME="AppIcon",
                       IPHONEOS_DEPLOYMENT_TARGET=info["MinimumOSVersion"],
                       TARGETED_DEVICE_FAMILY="1,2", SDKROOT="iphoneos", ARCHS="arm64",
                       ALWAYS_SEARCH_USER_PATHS="NO", SKIP_INSTALL="NO", STRIP_INSTALLED_PRODUCT="NO",
                       CODE_SIGNING_ALLOWED="NO", ENABLE_USER_SCRIPT_SANDBOXING="NO")
    target = add("PBXNativeTarget", name="App", productName=product, productReference=app,
                 productType="com.apple.product-type.application", buildConfigurationList=settings,
                 buildPhases=[resources, copy], buildRules=[], dependencies=[])
    products = add("PBXGroup", name="Products", children=[app], sourceTree="<group>")
    group = add("PBXGroup", children=[assets, products], sourceTree="<group>")
    root = add("PBXProject", buildConfigurationList=configs(), developmentRegion="en",
               compatibilityVersion="Xcode 14.0", mainGroup=group, targets=[target],
               projectDirPath="", projectRoot="", productRefGroup=products)
    project = folder / "Device.xcodeproj"
    project.mkdir()
    (project / "project.pbxproj").write_bytes(plistlib.dumps(
        dict(archiveVersion="1", objectVersion="56", objects=objects, rootObject=root)))
    return project


def package_device(copied, symbols, work, dest, meta, icon, privacy):
    info = plistlib.loads((copied / "Info.plist").read_bytes())
    executable = info.get("CFBundleExecutable", "")
    check(isinstance(executable, str) and bool(executable)
          and executable == Path(executable).name and (copied / executable).is_file(),
          "unexpected device executable")
    check(re.fullmatch(r"[0-9]+\.[0-9]+", info["MinimumOSVersion"]), "invalid device version")
    check(not (copied / "Assets.car").exists() and "CFBundleIcons" not in info,
          "a prelinked icon would overwrite the archive icon")
    check(re.fullmatch(r"[A-Za-z0-9.-]+", meta["id"]), "invalid Apple bundle identifier")
    check(isinstance(plistlib.loads(privacy.read_bytes()), dict), "supply a privacy manifest")
    folder = work / "Package"
    files = folder / "Files"
    shutil.copytree(copied, files)
    (files / "Info.plist").unlink()
    info.pop("UIDeviceFamily", None)
    info.setdefault("UISupportedInterfaceOrientations~ipad",
                    ["UIInterfaceOrientation" + v for v in
                     ("Portrait", "PortraitUpsideDown", "LandscapeLeft", "LandscapeRight")])
    (folder / "App.plist").write_bytes(plistlib.dumps(info))
    shutil.copyfile(privacy, files / "PrivacyInfo.xcprivacy")
    catalog = folder / "Assets.xcassets"
    icons = catalog / "AppIcon.appiconset"
    icons.mkdir(parents=True)
    shutil.copyfile(icon, icons / "Icon.png")
    image = run("sips", "-g", "pixelWidth", "-g", "pixelHeight", "-g", "hasAlpha",
                "-g", "format", icons / "Icon.png")
    check(all(row in image.splitlines() for row in ("  pixelWidth: 1024", "  pixelHeight: 1024",
                                                     "  hasAlpha: no", "  format: png")),
          "supply an opaque 1024 by 1024 PNG icon")
    header = {"info": {"author": "xcode", "version": 1}}
    (catalog / "Contents.json").write_bytes(release.encode(header))
    (icons / "Contents.json").write_bytes(release.encode(dict(header, images=[
        dict(filename="Icon.png", idiom="universal", platform="ios", size="1024x1024")])))
    project = archive_project(folder, info, meta)
    archive = dest / "App.xcarchive"
    subprocess.run(["xcodebuild", "-project", project, "-scheme", "App", "-configuration",
                    "Release", "-destination", "generic/platform=iOS", "-archivePath", archive,
                    "-derivedDataPath", work / "DerivedData", "-disableAutomaticPackageResolution",
                    "archive"], cwd=folder, stdout=sys.stderr, check=True)
    app = release.only(archive / "Products/Applications", "*.app")
    for name, blob in release.inventory(files).items():
        check(release.sha(app / name) == blob["sha256"], f"Xcode changed {name}")
    shutil.copytree(symbols, archive / "dSYMs" / (app.name + ".dSYM"))
    check(release.apple_archive(archive, meta, signed=False) == (meta["native"], meta["plan"]),
          "device archive identity changed")


def prepare(args):
    app = args.app.absolute()
    out = args.out.absolute()
    check(not out.resolve().is_relative_to(app.resolve()), "use an output outside the app")
    release.version_check(args.version, args.build_number)
    platform = args.kind.split("-")[0]
    identifier, label = release.identity(app, platform)
    check(args.rehearsal or args.kind == "ios-payload" or not identifier.startswith("com.example."),
          "example IDs require --rehearsal")
    meta = dict(id=identifier, name=label, version=args.version, build=args.build_number,
                platform=platform, product=args.kind,
                source=release.source_id(app), rehearsal=args.rehearsal or args.kind == "ios-payload",
                compiler=run("git", "-C", ROOT, "rev-parse", "HEAD").strip())
    with release.publish(out) as dest, tempfile.TemporaryDirectory() as tmp:
        if args.kind == "android":
            android(app, Path(tmp), dest, meta, args.icon)
        elif args.kind == "ios":
            copied, symbols = device_product(app, Path(tmp), meta)
            package_device(copied, symbols, Path(tmp), dest, meta, args.icon, args.privacy)
        elif args.kind == "ios-payload":
            ios_payload(app, Path(tmp), dest, meta)
        else:
            check(re.fullmatch("[a-f0-9]{40}", args.compiler), "supply the archive compiler revision")
            meta["compiler"] = args.compiler
            release.inventory(args.archive)
            archive = dest / "App.xcarchive"
            shutil.copytree(args.archive, archive)
            meta["native"], meta["plan"] = release.apple_archive(archive, meta)
            check(meta["plan"] == args.plan_sha256, "archive differs from approved plan")
        check(release.source_id(app) == meta["source"], "app changed during build")
        approval = release.seal(dest, meta)
    print(json.dumps({"expect": approval, "input": str(out), **meta}, sort_keys=True))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="kind", required=True)
    for kind in ("android", "ios", "ios-archive", "ios-payload"):
        sub = subs.add_parser(kind)
        sub.add_argument("app", type=Path)
        sub.add_argument("--version", required=True)
        sub.add_argument("--build-number", required=True)
        sub.add_argument("--out", required=True, type=Path)
        sub.add_argument("--rehearsal", action="store_true")
        if kind == "android":
            sub.add_argument("--icon", type=Path)
        if kind == "ios":
            sub.add_argument("--icon", required=True, type=Path)
            sub.add_argument("--privacy", required=True, type=Path)
        if kind == "ios-archive":
            sub.add_argument("--archive", type=Path, required=True)
            sub.add_argument("--compiler", required=True)
            sub.add_argument("--plan-sha256", required=True)
    try:
        prepare(parser.parse_args())
    except (OSError, KeyError, ValueError, subprocess.CalledProcessError) as error:
        sys.exit(f"Worker stopped: {error}")
