#!/usr/bin/env python3
"""Attach out-of-band row-recycling checks and W1 reset seeds during test builds."""
import json
import os
from pathlib import Path
import sys

args = sys.argv[1:]


def run_xcrun():
    os.execvpe(
        "xcrun",
        ["xcrun", *args],
        {**os.environ, "PATH": os.environ["EXACT_ROW_RECYCLE_TOOL_PATH"]},
    )


if args[2:3] != ["swiftc"] or "-o" not in args:
    run_xcrun()

fixtures = Path(os.environ["EXACT_ROW_RECYCLE_FIXTURES"])
original = {Path(arg).name: Path(arg) for arg in args if arg.endswith(".swift")}
if "Links.swift" not in original or "RowRecycle.swift" not in original:
    run_xcrun()

staged = Path(args[args.index("-o") + 1]).parent.parent / "row-recycle-probe"
staged.mkdir(exist_ok=True)
config_path = os.environ.get("EXACT_ROW_RECYCLE_CONFIG")
config = json.loads(Path(config_path).read_text()) if config_path else {}
mode = config.get("mode", os.environ.get("EXACT_ROW_RECYCLE_MODE", ""))
seed = config.get("seed", os.environ.get("EXACT_ROW_RECYCLE_SEED", ""))


def edit(name, changes):
    if name not in original:
        sys.exit(f"{name}: missing source required by row-recycle probe")
    source = original[name]
    text = source.read_text()
    for anchor, replacement in changes:
        count = text.count(anchor)
        if count != 1:
            sys.exit(
                f"{name}: expected one row-recycle anchor {anchor!r}, found {count}"
            )
        text = text.replace(anchor, replacement)
    copy = staged / name
    copy.write_text(text)
    args[args.index(str(source))] = str(copy)
    original[name] = copy


links_text = original["Links.swift"].read_text()
empty_hook = "@inline(__always) func attachAcceptanceSuites() {}"
open_hook = "func attachAcceptanceSuites() {"
if links_text.count(empty_hook) == 1:
    edit(
        "Links.swift",
        [(empty_hook, "func attachAcceptanceSuites() { attachRowRecycleChecks(self) }")],
    )
elif links_text.count(open_hook) == 1:
    edit("Links.swift", [(open_hook, open_hook + "\n    attachRowRecycleChecks(self)\n")])
else:
    sys.exit("Links.swift: expected one attachAcceptanceSuites declaration")

args.append(str(fixtures / "RowChecks.swift"))

recycle_edits = [
    (
        "        (views[new], view.tag) = (view, Int(new))",
        "        (views[new], view.tag) = (view, Int(new))\n        rowRecycleChecks?.adopted(view, as: new)",
    ),
]
if mode == "no-recycle":
    recycle_edits.append(
        (
            "    guard revision.header.whole == 0, !revision.replaces.isEmpty, !removed.isEmpty else {",
            "    if !revision.replaces.isEmpty { return [] }\n    guard revision.header.whole == 0, !revision.replaces.isEmpty, !removed.isEmpty else {",
        )
    )
elif mode == "field-pair":
    recycle_edits.extend(
        [
            (
                "    guard revision.header.whole == 0, !revision.replaces.isEmpty, !removed.isEmpty else {",
                "    guard revision.header.whole == 0, !removed.isEmpty else {",
            ),
            (
                "    for pair in revision.replaces {",
                "    for pair in rowRecycleBoundaryPairs(self, snapshot, revision, removed) {",
            ),
        ]
    )
elif mode != "":
    sys.exit(f"unknown EXACT_ROW_RECYCLE_MODE {mode!r}")

recycle_seeds = {
    "press": (
        "      if control.isTracking { control.cancelTracking(with: nil) }",
        "      // Seeded: leave UIKit tracking the old touch.",
    ),
    "highlight": (
        "      (control.isHighlighted, control.isSelected) = (false, false)",
        "      // Seeded: preserve old highlight and selection.",
    ),
    "access": (
        "    (view.accessibilityIdentifier, view.accessibilityElements) = (nil, nil)\n    if #available(iOS 17.0, *) { view.automationElements = nil }",
        "    view.accessibilityIdentifier = nil\n    // Seeded: preserve old accessibility and automation children.",
    ),
    "adopt-rebuilt": (
        "        (views[new], view.tag) = (view, Int(new))\n        rowRecycleChecks?.adopted(view, as: new)",
        "        // Seeded: report the adoption, then mount a freshly made view instead.\n"
        "        view.removeFromSuperview()\n        rowRecycleChecks?.adopted(view, as: new)",
    ),
    "unchecked-index": (
        "    for n in revision.nodes where rows.updateValue(n, forKey: n.node) != nil { return [] }",
        "    // Seeded: index the records unchecked; a second record of one node traps.\n"
        "    rowRecycleReachedUncheckedIndex(revision)\n"
        "    rows = Dictionary(uniqueKeysWithValues: revision.nodes.map { ($0.node, $0) })",
    ),
    "early-mutation": (
        "    return result\n",
        "    // Seeded: blank the leaving pictures before the snapshot validates the revision.\n"
        "    if revision.header.base != snapshot.header.revision {\n"
        "      for (old, _) in result { (views[old] as? UIImageView)?.image = nil }\n"
        "    }\n"
        "    return result\n",
    ),
}
if seed in recycle_seeds:
    recycle_edits.append(recycle_seeds[seed])
edit("RowRecycle.swift", recycle_edits)

# The malformed check mounts a holding host in release as in development.
edit(
    "Applier.swift",
    [
        (
            "  #if DEVELOPMENT || ACCEPTANCE\n    init(frame: CGRect, holding: Snapshot) {",
            "  #if true\n    init(frame: CGRect, holding: Snapshot) {",
        )
    ],
)

edit(
    "ApplierTake.swift",
    [
        (
            "      #else\n        autofocus = try apply(revision)",
            "      #else\n"
            "        if rowRecycleChecks?.interceptRevision(self, revision) == true {\n"
            "          take()\n"
            "          return\n"
            "        }\n"
            "        autofocus = try apply(revision)",
        )
    ],
)

reports_edits = [
    (
        "    reports.pending.removeValue(forKey: id)",
        "    reports.pending.removeValue(forKey: id)\n"
        "    rowRecycleChecks?.recordAfterScrollReset(scroll)",
    ),
    (
        "    let (header, axis) = (snapshot.header, mainAxis(scroll))",
        "    let (header, axis) = (snapshot.header, mainAxis(scroll))\n"
        "    rowRecycleChecks?.recordScrollOffset(scroll, id, CGFloat(axis.offset))",
    ),
]
if seed == "scroll":
    reports_edits.append(
        (
            "    scroll.panGestureRecognizer.isEnabled = false\n"
            "    if #available(iOS 17.4, *) { scroll.stopScrollingAndZooming() }\n"
            "    scroll.setContentOffset(.zero, animated: false)\n"
            "    scroll.panGestureRecognizer.isEnabled = true",
            "    // Seeded: leave inner scroller motion and deceleration active.",
        )
    )
edit("Reports.swift", reports_edits)

if "Hover.swift" in original:
    if seed == "hover":
        edit(
            "Hover.swift",
            [("      hover.entered = false", "      // Seeded: preserve previous hover entered flag.")],
        )
elif seed == "hover":
    sys.exit("hover seed requires Hover.swift")

if "ImageView.swift" in original:
    image_edits = [
        (
            "  func resetRecycledImage() {",
            "  var recycleProbeRequests: [String] = []\n"
            "  func requestRecycleProbeImage() {\n"
            "    requestIfSized(true, in: bounds.size)\n"
            "  }\n"
            "  func recycleProbeImageFace() -> [String: Any] {\n"
            "    [\n"
            "      \"hasPixels\": image != nil, \"source\": source, \"kind\": kind, \"fit\": fit,\n"
            "      \"natural\": [Double(natural.width), Double(natural.height)],\n"
            "      \"extent\": [Double(pixels.width), Double(pixels.height)],\n"
            "      \"mode\": image?.renderingMode.rawValue ?? -1,\n"
            "      \"pixels\": recycleProbePixelBytes(),\n"
            "    ]\n"
            "  }\n"
            "  private func recycleProbePixelBytes() -> String {\n"
            "    guard let image = image?.cgImage else { return \"\" }\n"
            "    let width = image.width\n"
            "    let height = image.height\n"
            "    var bytes = Data(count: width * height * 4)\n"
            "    let rendered = bytes.withUnsafeMutableBytes { data -> Bool in\n"
            "      guard let context = CGContext(\n"
            "        data: data.baseAddress, width: width, height: height, bitsPerComponent: 8,\n"
            "        bytesPerRow: width * 4, space: CGColorSpaceCreateDeviceRGB(),\n"
            "        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue\n"
            "      ) else { return false }\n"
            "      context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))\n"
            "      return true\n"
            "    }\n"
            "    precondition(rendered, \"normalize image pixels into RGBA before comparing\")\n"
            "    return bytes.base64EncodedString()\n"
            "  }\n"
            "  func resetRecycledImage() {",
        ),
        (
            "      assetInterest = loader.loadAsset(source, pixels: size, priority: loadPriority, done: finish)",
            "      recycleProbeRequests.append(\"\\(Int(size.width))x\\(Int(size.height))\")\n"
            "      assetInterest = loader.loadAsset(source, pixels: size, priority: loadPriority) { [weak self] result in\n"
            "        if let self, let checks = findRowRecycleChecks(from: self),\n"
            "          checks.holdImageCompletion(self, result, finish: finish)\n"
            "        {\n"
            "          return\n"
            "        }\n"
            "        finish(result)\n"
            "      }",
        ),
    ]
    if seed == "image":
        image_edits.append(
            (
                "    cancelImage()\n"
                "    source = \"\"\n"
                "    label = nil\n"
                "    kind = 0\n"
                "    fit = 0\n"
                "    loader = nil\n"
                "    onNatural = nil\n",
                "    // Seeded: keep the old request, its callback, its picture and its source.\n",
            )
        )
    if seed == "image-asks":
        image_edits.append(
            (
                "    frame = .zero\n",
                "    // Seeded: keep a stale non-matching frame size from the leaving item.\n"
                "    frame = CGRect(x: 0, y: 0, width: 64, height: 64)\n",
            )
        )
    edit("ImageView.swift", image_edits)
    host_edits = [
        (
            "      self.pendingImageSizes[id] = (r, source)",
            "      self.rowRecycleChecks?.recordImageSize(id)\n"
            "      self.pendingImageSizes[id] = (r, source)",
        )
    ]
    if seed == "image-asks":
        host_edits.append(
            (
                "      (view.superview == nil || view.recycledImage || (n.frame.width > 0 && n.frame.height > 0))",
                "      (view.superview == nil && !view.recycledImage)",
            )
        )
    edit("ImageHost.swift", host_edits)
elif seed in ("image", "image-asks"):
    sys.exit(f"{seed} seed requires ImageView.swift")

known_seeds = set(recycle_seeds) | {"", "scroll", "hover", "image", "image-asks"}
if seed not in known_seeds:
    sys.exit(f"unknown EXACT_ROW_RECYCLE_SEED {seed!r}")

run_xcrun()
