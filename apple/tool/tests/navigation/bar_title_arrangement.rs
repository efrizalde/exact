use std::fs;
use std::path::Path;

pub(crate) fn verify(
    repo_root: &Path,
    tmp_dir: &Path,
    stdout: &str,
    harness: &str,
    sources: &[&Path],
    mutant: &Path,
    compile_swift: impl Fn(&[&Path], &[&str], &Path),
    run_on_sim: impl Fn(&Path) -> std::process::Output,
) {
    let arr_host = fs::read_to_string(repo_root.join("apple/swift/ArrangementHost.swift")).unwrap();
    assert_eq!(
        arr_host.matches("syncBlankLargeTitle(host, owner,").count(),
        2,
        "ArrangementHost must sync blank large title after apply and release"
    );
    assert!(
        arr_host.contains(
            "let entry = host.entryByNode[pair.ownerNode],\n        host.controllers[entry.visit] === owner"
        ),
        "ArrangementHost.remove must verify live owner identity before syncing blank title"
    );
    if !stdout.contains("CHROME_ARRANGEMENT_REQUIRES_IOS_27_1") {
        let omitted = harness.replace("syncBlankLargeTitle(session, owner, 20)", "");
        assert_ne!(omitted, harness);
        let omitted_harness = tmp_dir.join("HarnessNoArrSync.swift");
        fs::write(&omitted_harness, omitted).unwrap();
        let mut files: Vec<&Path> = sources.to_vec();
        files.push(&omitted_harness);
        compile_swift(&files, &["TEXT_STYLES", "BUTTON"], mutant);
        let res = run_on_sim(mutant);
        let err = String::from_utf8_lossy(&res.stderr);
        assert!(
            !res.status.success()
                && err.contains("arrangement large mode must reserve blank largeTitle"),
            "omitting post-mode projection must fail: {err}"
        );
    }
}
