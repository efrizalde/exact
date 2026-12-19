use std::fs;
use std::path::{Path, PathBuf};

pub const CLOCK: &str = include_str!("FoldClock.swift");
pub const STRIPS: &str = concat!(
    include_str!("../../../swift/ScrollPositionAxes.swift"),
    include_str!("../../../swift/ScrollPosition.swift"),
    include_str!("../ScrollPositionScene.swift"),
    include_str!("InsetStrips.swift"),
    include_str!("CompactStrip.swift"),
);

pub fn viewport_seeds(
    compile: &dyn Fn(&str, &str, &str) -> PathBuf,
) -> [(PathBuf, &'static str, bool); 41] {
    [
        (
            "indicator_keyboard",
            "old.keyboard ? CGFloat(old.keyboardDepth) : nil, CGFloat(bottom)",
            "old.keyboard ? old.indicators.bottom : nil, indicators.bottom",
            "changing the indicator policy reclaimed a manual scroll",
        ),
        (
            "clipped_title",
            "bar.setNeedsLayout()",
            "_ = bar",
            "contained list clipped the large title without a bar layout",
        ),
        (
            "title_on_resize",
            "previousTop != newValue.minY",
            "true",
            "bottom clearance invalidated the large title",
        ),
        (
            "title_on_sibling",
            "controller.contentScrollView(for: .top) === self",
            "true",
            "unselected list invalidated the large title",
        ),
        (
            "display_change",
            "old.width == size.height && old.height == size.width",
            "true",
            "a display change became a rotation",
        ),
        (
            "plain_resize",
            "!transform.isIdentity && ",
            "",
            "a plain resize became a rotation",
        ),
        (
            "double_exchange",
            "let before = beforeExchange ?? after",
            "let before = after",
            "inset exchange moved",
        ),
        (
            "cross_axis_exchange",
            "shift.x == 0 ? after.left : before.left",
            "before.left",
            "credited inset exchange moved",
        ),
        (
            "missing_side_unit",
            "(value * 64).rounded() == (edge * 64).rounded()",
            "abs(value - edge) <= 1.0 / 64",
            "a missing layout unit counted as full clearance",
        ),
        (
            "repeated_list_credit",
            "let paid = listCredits[id]",
            "let paid = scrollPaddingHook(self, snapshot!.header.revision, id)?.credit",
            "repeated gallery clearance reads",
        ),
        (
            "short_list_strip",
            "parent.contentSize.width <= parent.bounds.width,",
            "parent.contentSize.width <= parent.bounds.width, parent.contentSize.height > parent.bounds.height,",
            "a fitting list clipped the gallery at the safe edge",
        ),
        (
            "wide_list_strip",
            "parent.contentSize.width <= parent.bounds.width,",
            "true,",
            "a scrolling parent lent its horizontal clearance",
        ),
        (
            "staged_strip",
            "sides == .zero || limit < saved.x || nearEnd",
            "sides == .zero",
            "sidebar resize expected 21.0",
        ),
        (
            "early_strip_end",
            " || nearEnd {",
            " {",
            "sidebar resize expected 21.0 at 22.0",
        ),
        (
            "near_strip_end",
            "guard moved || previous != nil else { return }",
            "guard moved else { return }",
            "sidebar resize expected 21.0 at 21.",
        ),
        (
            "idle_strip",
            "guard moved || previous != nil else { return }",
            "if !moved && previous == nil { contentOffset.x = bounds.minX }",
            "idle gallery wrote its offset",
        ),
        (
            "gallery_end",
            "prior.sameCardsAtEnd,",
            "false,",
            "taller gallery misplaced reader at 40.0",
        ),
        (
            "gallery_append",
            "right && sameChildren &&",
            "right &&",
            "taller gallery misplaced reader at 110.0",
        ),
        (
            "trailing_strip",
            "guard next.width != bounds.width",
            "guard next.width > bounds.width",
            "sidebar resize expected 56.0",
        ),
        (
            "fitted_strip",
            "if leavingFit && canRestoreStrip",
            "if leavingFit && false",
            "sidebar resize expected 0.0",
        ),
        (
            "reset_strip",
            "strip.rememberStripReader(.init(strip))",
            "_ = strip",
            "sidebar resize expected 0.0 at 40.0 points of travel, got 21.0",
        ),
        (
            "compact_rotation",
            "guard fitting || scrolled,",
            "guard fitting,",
            "compact gallery at width 648.0 expected 10.0, got 0.0",
        ),
        (
            "compact_padding",
            "saved.size == contentSize || fits,",
            "saved.size == contentSize,",
            "compact gallery at width 375.0 expected 54.0, got 0.0",
        ),
        (
            "fresh_strip",
            "guard fitting || scrolled,",
            "guard scrolled,",
            "sidebar resize expected 0.0 at 40.0 points of travel, got 40.0",
        ),
        (
            "lost_inspector",
            "target.offset.y = held.y - prior.leading.y",
            "target.offset.y = prior.offset.y",
            "the returning list lost",
        ),
        (
            "fitting_inspector",
            "let clamped = prior.atBottom",
            "let clamped = prior.bottom",
            "a fitting inspector lost the reader",
        ),
        (
            "staged_inspector",
            "guard let held = saved else",
            "guard let held = saved, entry.column != 3 else",
            "the narrower inspector lost its recovered travel",
        ),
        (
            "padded_inspector",
            "scrollInsets.inspectorReader = saved",
            "scrollInsets.inspectorReader = nil",
            "inspector padding lost the reader",
        ),
        (
            "changed_inspector",
            "scroll.contentSize.height == prior.size.height + growth",
            "growth.isFinite",
            "the returning list followed an append",
        ),
        (
            "inspector_frame",
            "let resized = reflow || prior.height != scroll.bounds.height",
            "let resized = reflow",
            "inspector height 564.0 expected 33.0",
        ),
        (
            "inspector_extent",
            "guard positions[id] == nil else { return }",
            "",
            "an append during resize restored the previous reader",
        ),
        (
            "handoff_inspector",
            "&& route.flatMap({ entryByNode[$0] })?.column == 3",
            "",
            "owner change lost the sheet position",
        ),
        (
            "local_inspector",
            "positions[id] ?? (attached ? .init(scroll) : nil)",
            "positions[id]",
            "local clearance 34.0 expected 20.0",
        ),
        (
            "native_inspector",
            "clamped || atExpected",
            "clamped || (atExpected && scroll.contentInsetAdjustmentBehavior != .always)",
            "native clearance 34.0 left",
        ),
        (
            "interior_inspector",
            "target.bottom = !resized && held.followsEnd",
            "target.bottom = !resized",
            "local clearance 34.0 expected 7.0",
        ),
        (
            "end_inspector",
            "limit > 0.5 || (saved?.followsEnd ?? prior.bottom)",
            "limit > 0.5",
            "local clearance 180.0 expected 166.0",
        ),
        (
            "moved_inspector",
            "prior.atBottom && distance <= reader.expected + 0.5",
            "prior.atBottom",
            "the sheet overrode a move to the new end",
        ),
        (
            "repeat_inspector",
            "!sameLayoutLength(restored.x, current.x) || !sameLayoutLength(restored.y, current.y)",
            "position.bottom || restored != current",
            "repeated clearance rewrote the origin",
        ),
        (
            "extra_native",
            "if reported == Float(paid) { return 0 }",
            "if reported == Float(paid) { return paid == 0 ? 0 : CGFloat(reported.ulp) }",
            "withdrawal discarded another writer's contribution",
        ),
        (
            "past_inspector_end",
            "guard let held = saved else",
            "guard let held = saved, resized || !prior.bottom || !held.followsEnd else",
            "native clearance 15.0 left 20.0 from 108.0, expected 1.0",
        ),
        (
            "short_inspector",
            "guard let held = saved else",
            "guard let held = saved, resized else",
            "an inset did not recover travel from a fitting list",
        ),
    ]
    .map(|(name, old, new, expected)| (compile(name, old, new), expected, false))
}

/// Compile each W1 seeded mutation of `FoldHost.swift` and `ContentOwners.swift`.
pub fn compile_seeds(
    tmp: &Path,
    fold_src: &str,
    fold_path: &Path,
    owners: &str,
    owner_path: &Path,
    compile: &dyn Fn(&Path, &Path),
) -> Vec<(PathBuf, &'static str, bool)> {
    let mut seeds = Vec::new();
    for (name, old, new, expected, ios_27_1_only) in [
        (
            "s1_fold_host_seed_regions",
            "out.present = true",
            "out.present = false",
            "ExactLayoutRegions.present = true",
            false,
        ),
        (
            "s1_fold_host_seed_horiz",
            "if let ys = ySplit, ys.start > 0, ys.end < h {",
            "if false, let ys = ySplit, ys.start > 0, ys.end < h {",
            "tabletop",
            false,
        ),
        (
            "s1_fold_host_seed_anim",
            "animations: layout)",
            "animations: {})\n  layout()",
            "the button laid out outside",
            true,
        ),
        (
            "s1_fold_host_seed_size_guard",
            "guard abs(previous.width - sample.width) < 1 && abs(previous.height - sample.height) < 1 else {",
            "if false {",
            "orientation change animated",
            false,
        ),
        (
            "s1_fold_host_seed_paint_spring",
            "layer.add(animation, forKey: key)",
            "_ = animation",
            "FoldHost.applyLayout missed paint layer springs",
            true,
        ),
        (
            "s1_fold_host_seed_settle_displayed",
            "displayed = (sample.fold, sample.width, sample.height)",
            "_ = sample",
            "settleDisplayed left a stale fold transition armed",
            false,
        ),
        (
            "s1_fold_host_seed_clear_unchanged_pos",
            "    removeVerified(live, from: layer)\n    return ([:], from)",
            "    return ([:], from)",
            "FoldHost.applyLayout did not clear unchanged position spring",
            true,
        ),
        (
            "s1_fold_host_seed_instant_frame",
            "return object.superview !== target || replaced.contains(id)",
            "return false",
            "instantFrame gating failed",
            true,
        ),
        (
            "s1_fold_host_seed_visible_ancestor",
            "cur = v.superview",
            "cur = nil",
            "hidden ancestor wrapper ran a fold spring",
            true,
        ),
        (
            "s1_fold_host_seed_reconcile",
            "      reconcileActiveTargets()",
            "",
            "unanimated horizontal edit did not cancel superseded horizontal fold spring",
            true,
        ),
        (
            "s1_fold_host_seed_paint_tree_sublayers",
            "cancelTrackedLayer(sub, verticalOnly: verticalOnly)",
            "_ = sub",
            "cancelPaintTree left border sublayer spring running",
            true,
        ),
        (
            "s1_fold_host_seed_vertical_only_keeps_x",
            "keyPath: \"position.x\", current: layer.position.x, from: startX,",
            "keyPath: \"position.x\", current: layer.position.x, from: layer.position.x,",
            "verticalOnly height handoff dropped horizontal fold springs",
            true,
        ),
        (
            "s1_fold_host_seed_vertical_drag_claim",
            "verticalDragHolds[key] = VerticalDragHold(view: view, node: node)",
            "_ = (key, view, node)",
            "mid-hold fold animated vertical geometry during active vertical drag",
            true,
        ),
        (
            "s1_fold_host_seed_keep_horizontal_on_repeat",
            "equal(current, savedTarget)",
            "false",
            "repeated verticalOnly cancel restarted horizontal fold springs",
            true,
        ),
        (
            "s1_fold_host_seed_superseded_width_split",
            "let startW = hasSize ? fromSize.width : layer.bounds.size.width",
            "let startW = fromSize.width",
            "vertical handoff restarted a superseded width spring",
            true,
        ),
        (
            "s1_fold_host_seed_parent_child_isolation",
            "where activeTargets[ObjectIdentifier(sub)]?.paintRoot == rootKey {",
            "{",
            "parent policy cancellation removed independent child fold spring",
            true,
        ),
        (
            "s1_fold_host_seed_foreign_paint_key",
            "if let existing = layer.animation(forKey: key), owned[key] !== existing {",
            "if false, let existing = layer.animation(forKey: key), owned[key] !== existing {",
            "schedulePaint overwrote or removed foreign animation reusing a fold key",
            true,
        ),
        (
            "s1_fold_host_seed_tx_delegate_filter",
            "let del = a.delegate, (del as AnyObject) === txDelegate",
            "let _ = txDelegate as Any?",
            "verticalOnly cancel removed synchronous position-preview animation",
            true,
        ),
        (
            "s1_fold_host_seed_keep_horizontal_on_second_fold",
            "        activeTargets[id] = Self.scheduleHorizontalOnly(\n          layer, fromPosition: before.position, fromSize: before.size,\n          existing: existing, paintRoot: paintRoot, duration: duration)",
            "        if let existing { Self.removeVerified(existing.posAnims, from: layer) }\n        activeTargets[id] = Self.scheduleHorizontalOnly(\n          layer, fromPosition: before.position, fromSize: before.size,\n          existing: nil, paintRoot: paintRoot, duration: duration)",
            "pre-commit second Y-only fold dropped or restarted horizontal springs while held",
            true,
        ),
        (
            "s1_fold_host_seed_height_policy_retarget",
            "heightPolicy(node) || isVerticallyHeld(node: node, view: viewForNode(node))",
            "isVerticallyHeld(node: node, view: viewForNode(node))",
            "pre-commit height-policy Y-only fold restarted horizontal springs",
            true,
        ),
    ] {
        let src = fold_src.replacen(old, new, 1);
        assert_ne!(src, fold_src, "missing W1 anchor {old:?}");
        let path = tmp.join(format!("{name}.swift"));
        let out = tmp.join(name);
        fs::write(&path, src).unwrap();
        compile(&path, &out);
        seeds.push((out, expected, ios_27_1_only));
    }
    for (name, old, new, expected) in [
        (
            "resize_without_rotation",
            "host.rotatingFrom != nil && ",
            "",
            "nonrotating resize forced an owner report",
        ),
        (
            "late_owner",
            "OwnerReport.forContent(content).deliver(content)",
            "host.scheduleOwnerReport(content)",
            "rotation waited for the next turn",
        ),
        (
            "window_regions",
            "FoldHost.sampleRegions(of: content)",
            "FoldHost.sampleRegions(of: self)",
            "wrong controller regions",
        ),
        (
            "window_depth",
            "content.bounds.intersection(content.convert(rect, from: host)).height",
            "content.convert(content.bounds, to: host).intersection(rect).height",
            "keyboard depth outside sheet coordinates",
        ),
    ] {
        let src = owners.replace(old, new);
        assert_ne!(src, owners, "missing W1 anchor {old:?}");
        fs::write(owner_path, src).unwrap();
        let out = tmp.join(name);
        compile(fold_path, &out);
        seeds.push((out, expected, false));
    }
    seeds
}

/// Compile the production `ApplierApply.swift` + `FoldHost.swift` mount/reversal probe and its
/// paired W1 seeds forcing `instantFrame = false` and bypassing `applyFoldLayout`.
pub fn compile_applier_probe(
    tmp: &Path,
    root: &Path,
    sdk: &str,
    triple: &str,
    fold_path: &Path,
) -> (PathBuf, Vec<(PathBuf, &'static str, bool)>) {
    let applier_src = fs::read_to_string(root.join("apple/swift/ApplierApply.swift")).unwrap();
    let applier_path = tmp.join("ApplierApply.swift");
    let no_test_ids = root.join("apple/swift/NoTestIdentifiers.swift");
    let probe_path = root.join("apple/tool/tests/navigation/FoldApplierProbe.swift");
    let links_path = tmp.join("FoldLinks.swift");
    fs::write(&applier_path, &applier_src).unwrap();
    let applier = include_str!("../../../swift/Applier.swift");
    let start = applier.find("  func childPositions<").unwrap();
    let end = applier[start..].find("  func placeLayer(").unwrap();
    let ordering = &applier[start..start + end];
    let extents = &applier[applier.find("    func preGrowScrollExtents").unwrap()..];
    let (extents, _) = extents.split_once("\n  #endif\n}").unwrap();
    let hooks = exact_apple_tool::build::emit_fold_hooks(true);
    fs::write(
        &links_path,
        format!("{hooks}\nextension SessionView {{\n{ordering}\n{extents}}}\n"),
    )
    .unwrap();

    let compile = |files: &[&Path], out: &Path| {
        let mut args = vec![
            "--sdk".to_owned(),
            "iphonesimulator".to_owned(),
            "swiftc".to_owned(),
            "-parse-as-library".to_owned(),
            "-sdk".to_owned(),
            sdk.to_owned(),
            "-target".to_owned(),
            triple.to_owned(),
            "-swift-version".to_owned(),
            "5".to_owned(),
            "-D".to_owned(),
            "SCROLL".to_owned(),
            "-D".to_owned(),
            "TYPOGRAPHY".to_owned(),
            "-Xcc".to_owned(),
            "-DNATIVE_HINTS".to_owned(),
            "-I".to_owned(),
            tmp.to_str().unwrap().to_owned(),
            "-I".to_owned(),
            root.join("apple/include").to_str().unwrap().to_owned(),
            "-import-objc-header".to_owned(),
            tmp.join("ProbeBridge.h").to_str().unwrap().to_owned(),
        ];
        let clock = probe_path.with_file_name("FoldClock.swift");
        args.push(clock.to_str().unwrap().to_owned());
        for file in files {
            args.push(file.to_str().unwrap().to_owned());
        }
        args.push(tmp.join("stubs.o").to_str().unwrap().to_owned());
        args.push("-o".to_owned());
        args.push(out.to_str().unwrap().to_owned());
        let res = std::process::Command::new("xcrun")
            .args(&args)
            .output()
            .expect("run swiftc");
        assert!(
            res.status.success(),
            "FoldApplierProbe swiftc failed:\n{}",
            String::from_utf8_lossy(&res.stderr)
        );
    };

    let base_bin = tmp.join("fold_applier_probe");
    compile(
        &[
            &applier_path,
            fold_path,
            &links_path,
            &no_test_ids,
            &probe_path,
        ],
        &base_bin,
    );

    let mut seeds = Vec::new();
    for (name, old, new, expected) in [
        (
            "vertical_rows_only",
            "old.x != n.x || old.y != n.y",
            "old.x == n.x && old.y != n.y",
            "side change reconfigured 514 direct rows",
        ),
        (
            "reuse_narrow_label",
            "old.width == n.width, old.height == n.height,",
            "old.height == n.height,",
            "the narrower label needs a content update",
        ),
        (
            "snap_owner",
            "let animateFrames = inheritResize",
            "let animateFrames = false",
            "rotation snapped to final width",
        ),
        (
            "animate_ordinary_placement",
            "let animateFrames = inheritResize",
            "let animateFrames = true",
            "an ordinary placement inherited a rotation",
        ),
        (
            "fold_applier_seed_instant_frame",
            "let instantFrame = foldInstantFrame(self, id, object, target)",
            "let instantFrame = false",
            "fresh button animated from zero frame",
        ),
        (
            "fold_applier_seed_bypass_wrapper",
            "applyFoldLayout(self, enabled: prevAnim && !whole, frames: frames, replaced: replacedSet) {",
            "do {",
            "button never displayed intermediate presentation width during fold",
        ),
    ] {
        assert_eq!(
            applier_src.matches(old).count(),
            1,
            "missing ApplierApply W1 anchor {old:?}"
        );
        let seed_path = tmp.join(format!("{name}.swift"));
        fs::write(&seed_path, applier_src.replacen(old, new, 1)).unwrap();
        let out = tmp.join(name);
        compile(
            &[
                &seed_path,
                fold_path,
                &links_path,
                &no_test_ids,
                &probe_path,
            ],
            &out,
        );
        seeds.push((out, expected, true));
    }
    // Also verify omitting the reversal apply or disabling its animation fails FoldApplierProbe.
    let probe_src = fs::read_to_string(&probe_path).unwrap();
    for (name, old, new, expected) in [
        (
            "explicit_strip_height",
            "width: 840, height: 0",
            "width: 840, height: 183.390625",
            "strip gained travel from pixel alignment",
        ),
        (
            "fold_applier_seed_skip_reverse",
            "sendFold(active: false)\n    _ = try! hostView.apply(r3)",
            "sendFold(active: false)",
            "button never displayed increasing intermediate width during reversal",
        ),
        (
            "fold_applier_seed_unanimated_reverse",
            "sendFold(active: false)\n    _ = try! hostView.apply(r3)",
            "sendFold(active: false)\n    UIView.performWithoutAnimation { _ = try! hostView.apply(r3) }",
            "button never displayed increasing intermediate width during reversal",
        ),
    ] {
        assert_eq!(
            probe_src.matches(old).count(),
            1,
            "missing FoldApplierProbe anchor {old:?}"
        );
        let seed_probe = tmp.join(format!("{name}.swift"));
        fs::write(&seed_probe, probe_src.replacen(old, new, 1)).unwrap();
        let out = tmp.join(name);
        compile(
            &[
                &applier_path,
                fold_path,
                &links_path,
                &no_test_ids,
                &seed_probe,
            ],
            &out,
        );
        seeds.push((out, expected, true));
    }
    (base_bin, seeds)
}
