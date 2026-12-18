use std::fs;
use std::path::Path;

pub(crate) const READOUT_BAR_SEEDS: &[(&str, &str, &str)] = &[
    (
        "if (item.flags & chromeReadoutFlag) != 0 {",
        "if false && (item.flags & chromeReadoutFlag) != 0 {",
        "passive status readout must mount both leading and trailing custom views",
    ),
    (
        "guard item.customView == nil else { return }",
        "",
        "refreshChromeBadges must preserve passive readout hidesSharedBackground",
    ),
    (
        "let spec = isReadout ? \"0:0:\\(label.utf8.count):\\(label)\" : rawSpec",
        "let spec = rawSpec",
        "live text update on status readout must not rebuild UIBarButtonItem",
    ),
    (
        "for id in Array(itemsByNode.keys) where retained?.contains(id) == false || !isLiveNode(id) {",
        "for id in Array(itemsByNode.keys) where !isLiveNode(id) {",
        "pruning dead controller must evict readout ownership",
    ),
    (
        "      return keep\n    }\n    let retained: Set<UInt32>? =",
        "      if !keep { for item in entry.signature.leading + entry.signature.trailing { itemsByNode.removeValue(forKey: item.id) } }\n      return keep\n    }\n    let retained: Set<UInt32>? =",
        "pruning dead controller must preserve replacement controller readout ownership",
    ),
];

pub(crate) fn run_seeds(
    seeds: &[(&str, &str, &str)],
    stdout: &str,
    chrome_src: &str,
    badge_src: &str,
    chrome_path: &Path,
    badge_path: &Path,
    seed: &Path,
    mutant: &Path,
    compile_chrome: impl Fn(&Path, &Path, &Path),
    run_on_sim: impl Fn(&Path) -> std::process::Output,
) {
    for &(from, to, failure) in seeds.iter().chain(READOUT_BAR_SEEDS.iter()) {
        if (from == "touched.contains(title.subtitle)"
            || from == "guard item.customView == nil else { return }")
            && !stdout.contains("CHROME_NATIVE_SUBTITLE")
        {
            continue;
        }
        let (source, other) = if chrome_src.contains(from) {
            (chrome_src, badge_path)
        } else {
            (badge_src, chrome_path)
        };
        assert_eq!(source.matches(from).count(), 1, "{from}");
        fs::write(seed, source.replace(from, to)).unwrap();
        compile_chrome(seed, other, mutant);
        let result = run_on_sim(mutant);
        let error = String::from_utf8_lossy(&result.stderr);
        assert!(
            !result.status.success() && error.contains(failure),
            "bar seed {from:?} should fail at {failure}: {error}"
        );
    }
}
