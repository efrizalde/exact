use std::fs;

use super::{acquire_simulator, compile_tab_bar_host, repo_root, run_on_sim};

const TAB_STACK_PROBE_SWIFT: &str = include_str!("TabStackProbe.swift");

#[test]
fn realized_tab_stacks_stay_attached_and_lazy_tabs_defer_selection() {
    let tab_src = fs::read_to_string(repo_root().join("apple/tabs/TabBarHost.swift")).unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let compile = |src: &str, name: &str| {
        compile_tab_bar_host(
            tmp.path(),
            src,
            TAB_STACK_PROBE_SWIFT,
            name,
            &["NAVIGATION", "NATIVE_HINTS"],
        )
    };
    let bin = compile(&tab_src, "tab_stack");
    let seeds = [
        (
            "uses-inert",
            "snapshot.acceptsTarget(node.node, generation: node.generation),",
            "!snapshot.inert(node.node),",
            "realized tab must allow direct UIKit selection",
        ),
        (
            "row-guard-before-owner",
            "guard outlet == outletNode, let session = sessionView, let scene = session.snapshot,\n        entries.allSatisfy({ $0.presented_stack != 0 })",
            "guard outlet == outletNode, let session = sessionView, let scene = session.snapshot,\n        let bar: ExactSceneTabBar = scene.row(barNode, .tabbar), bar.outlet == outlet,\n        entries.allSatisfy({ $0.presented_stack != 0 })",
            "collapsing 2-tab to 1-tab while selecting B must switch outlet to B's existing navB even without a bar row",
        ),
        (
            "ignores-owner-nav",
            "if let ownerNav = slotControllers.compactMap({ $0.children.first as? UINavigationController })",
            "if false, let ownerNav = slotControllers.compactMap({ $0.children.first as? UINavigationController })",
            "hiding A while selecting B must switch outlet to B's existing navB before presentEntries",
        ),
        (
            "allows-lazy",
            "nav.viewControllers.allSatisfy({ vc in session.controllers.values.contains { $0 === vc } })\n      else { return false }",
            "nav.viewControllers.allSatisfy({ vc in session.controllers.values.contains { $0 === vc } })\n      else { return true }",
            "lazy tab must defer UIKit selection until its stack exists",
        ),
        (
            "ignores-ack",
            "session.acknowledgement == nil,",
            "",
            "unacknowledged turn must defer direct UIKit selection",
        ),
        (
            "ignores-retired",
            "nav.viewControllers.allSatisfy({ vc in session.controllers.values.contains { $0 === vc } })",
            "true",
            "retired controller in inactive slot must defer UIKit selection",
        ),
        (
            "keeps-split-nav",
            "if session.splitColumnCount(outlet) > 1, let outgoing = self.adoptedNav {",
            "if false && session.splitColumnCount(outlet) > 1, let outgoing = self.adoptedNav {",
            "leaving multi-column tab must detach its narrow split nav from slot1",
        ),
        (
            "skips-prepare",
            "if adoptedNav?.parent === slot { return }",
            "return;",
            "tab 1 must receive its own UINavigationController",
        ),
        (
            "leaks-inactive",
            "detachInactiveSlotNavs(except: nil)",
            "let _ = adoptedNav",
            "teardown must detach inactive nav1 and clear its delegate",
        ),
    ];
    let seeded: Vec<_> = seeds
        .iter()
        .map(|(n, old, new, fail)| {
            let src = tab_src.replacen(old, new, 1);
            assert_ne!(src, tab_src, "seed {n}: anchor missing");
            (*n, compile(&src, &format!("tab_stack_{n}")), *fail)
        })
        .collect();
    let Some(sim) = acquire_simulator() else {
        return;
    };
    let res = run_on_sim(&sim, &bin);
    let stdout = String::from_utf8_lossy(&res.stdout);
    if stdout.contains("TAB_STACK_SKIPPED") {
        return;
    }
    assert!(
        res.status.success() && stdout.contains("TAB_STACK_PASSED"),
        "{stdout}\n{}",
        String::from_utf8_lossy(&res.stderr)
    );
    for (name, bin, failure) in seeded {
        let res = run_on_sim(&sim, &bin);
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(
            !res.status.success() && stderr.contains(failure),
            "seed {name}: {stderr}"
        );
    }
}
