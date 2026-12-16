//! LLP 1248 Wave 1 full-graph Plan-byte identity & refusal-ID equivalence gate (`D3`, `W1`, `W4`):
//! - Verifies `apps/hello`, `apps/notes`, `apps/shop`, `apps/caltrain`, `apps/duo-lab`,
//!   `apps/notes/release`, and `apps/web-fixture` compile to **bit-identical Plan bytes**
//!   when their entire source graph is converted to Contract Slate v1!
//!   The `module.contract` of a local module the app registers is copied unchanged.
//! - Verifies `semantics/corpus/refused-*.contract` produces identical refusal diagnostic IDs
//!   after Slate conversion.

use contract_syntax::fmt_slate::format_slate;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The interfaces of the local modules an app registers: `modules/<slug>/module.contract` at the
/// app root for each `local/<slug>` in `app.json`'s `packages`, where `use … from "local/<slug>"`
/// resolves. The module schema reader parses them, not the Contract parser, so they have no Slate
/// form. Any other `module.contract` is a Contract source.
fn local_module_manifests(app_root: &Path) -> Vec<PathBuf> {
    let Ok(bytes) = std::fs::read(app_root.join("app.json")) else {
        return Vec::new();
    };
    let manifest: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let ids: Vec<&str> = match &manifest["packages"] {
        serde_json::Value::Array(ids) => ids.iter().filter_map(|id| id.as_str()).collect(),
        serde_json::Value::Object(ids) => ids.keys().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    ids.into_iter()
        .filter_map(|id| exact_module_schema::local::slug(id).ok())
        .map(|slug| app_root.join("modules").join(slug).join("module.contract"))
        .collect()
}

/// Copy the app at `src_dir`, converting each Contract source to Slate.
fn copy_and_convert_dir(src_dir: &Path, dst_dir: &Path) {
    copy_and_convert(src_dir, dst_dir, &local_module_manifests(src_dir));
}

fn copy_and_convert(src_dir: &Path, dst_dir: &Path, manifests: &[PathBuf]) {
    std::fs::create_dir_all(dst_dir).unwrap();
    for entry in std::fs::read_dir(src_dir).unwrap().flatten() {
        let p = entry.path();
        let name = entry.file_name();
        let target = dst_dir.join(&name);
        if p.is_dir() {
            if name == "target" || name == "dist" || name == ".git" {
                continue;
            }
            copy_and_convert(&p, &target, manifests);
        } else if p.extension().and_then(|s| s.to_str()) == Some("contract")
            && !manifests.contains(&p)
        {
            let text = std::fs::read_to_string(&p).unwrap();
            let converted = format_slate(&text)
                .unwrap_or_else(|e| panic!("format_slate failed on {}: {e}", p.display()));
            std::fs::write(&target, converted).unwrap();
        } else if p.is_file() {
            std::fs::copy(&p, &target).unwrap();
        }
    }
}

#[test]
fn llp1248_wave1_copies_only_registered_local_module_manifests_unchanged() {
    let legacy = "component Hello\n  view\n    text \"Hello world\"\n";
    let slate = format_slate(legacy).unwrap();
    assert_ne!(
        slate, legacy,
        "the legacy source must change under conversion"
    );
    let manifest = "module:\n  async normalize(value: string) -> string\n";
    assert!(
        format_slate(manifest).is_err(),
        "a module interface is not Contract source"
    );

    let tmp = std::env::temp_dir().join(format!("exact-llp1248-w1-local-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let (src, dst) = (tmp.join("src"), tmp.join("dst"));
    let write = |rel: &str, text: &str| {
        let path = src.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "app.json",
        r#"{ "packages": ["local/item-code", "local/NOT_SLUG"] }"#,
    );
    write("app.contract", legacy);
    write("modules/item-code/module.contract", manifest);
    // Contract sources at paths that resemble a local module's interface.
    let sources = [
        // No `local/cart` in `packages`.
        "modules/cart/module.contract",
        // In `packages`, but not a local module slug.
        "modules/NOT_SLUG/module.contract",
        // A registered slug, but not under the app root's `modules`.
        "features/modules/item-code/module.contract",
        "modules/item-code/nested/module.contract",
    ];
    for rel in sources {
        write(rel, legacy);
    }

    copy_and_convert_dir(&src, &dst);
    let read = |rel: &str| std::fs::read_to_string(dst.join(rel)).unwrap();
    assert_eq!(read("modules/item-code/module.contract"), manifest);
    assert_eq!(read("app.contract"), slate);
    for rel in sources {
        assert_eq!(read(rel), slate, "{rel} must be converted");
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn llp1248_wave1_bit_identical_plans_across_flagship_apps() {
    let entries = [
        ("apps/hello", "app.contract"),
        ("apps/notes", "app.contract"),
        ("apps/shop", "app.contract"),
        ("apps/caltrain", "app.contract"),
        ("apps/duo-lab", "app.contract"),
        ("apps/navigation-forms", "app.contract"),
        ("apps/product-tabs", "app.contract"),
        ("apps/forma-starter", "app.contract"),
        ("apps/sdui-demo", "app.contract"),
        ("apps/tier2-text", "app.contract"),
        ("apps/web-fixture", "app.contract"),
        ("apps/web-fixture/counter", "app.contract"),
        ("apps/web-fixture/products", "app.contract"),
        ("apps/web-fixture/long-list", "app.contract"),
    ];
    let tmp = std::env::temp_dir().join(format!("exact-llp1248-w1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    for (idx, (app_rel, entry_file)) in entries.iter().enumerate() {
        let src_dir = root().join(app_rel);
        let before = contract::compile_path(&src_dir.join(entry_file))
            .unwrap_or_else(|e| panic!("baseline compile failed on {app_rel}/{entry_file}: {e:?}"));
        let dst_dir = tmp.join(format!("app-{idx}"));
        copy_and_convert_dir(&src_dir, &dst_dir);
        let after = contract::compile_path(&dst_dir.join(entry_file))
            .unwrap_or_else(|e| panic!("Slate compile failed on {app_rel}/{entry_file}: {e:?}"));
        let before_bytes = before.encode();
        let after_bytes = after.encode();
        assert_eq!(
            before_bytes,
            after_bytes,
            "Plan bytes diverged on {app_rel}/{entry_file}: legacy {} B vs Slate {} B",
            before_bytes.len(),
            after_bytes.len()
        );
        println!(
            "  OK {app_rel}/{entry_file}: bit-identical Plan ({} B)",
            after_bytes.len()
        );
    }

    // Also verify EXCL collection envelopes (`apps/notes/fixtures/local` and `apps/notes/release`) are bit-identical!
    for (idx, app_rel) in ["apps/notes/fixtures/local", "apps/notes/release"]
        .iter()
        .enumerate()
    {
        let src_dir = root().join(app_rel);
        let before = contract::compile_path_collection_mapped(&src_dir.join("app.contract"))
            .unwrap_or_else(|e| panic!("baseline EXCL compile failed on {app_rel}: {e:?}"));
        let dst_dir = tmp.join(format!("excl-{idx}"));
        copy_and_convert_dir(&src_dir, &dst_dir);
        let after = contract::compile_path_collection_mapped(&dst_dir.join("app.contract"))
            .unwrap_or_else(|e| panic!("Slate EXCL compile failed on {app_rel}: {e:?}"));
        assert_eq!(
            before.envelope,
            after.envelope,
            "EXCL bytes diverged on {app_rel}: legacy {} B vs Slate {} B",
            before.envelope.len(),
            after.envelope.len()
        );
        println!(
            "  OK {app_rel}/app.contract: bit-identical EXCL envelope ({} B)",
            after.envelope.len()
        );
    }

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn llp1248_wave1_refused_corpus_keeps_identical_diagnostic_ids() {
    let dir = root().join("semantics/corpus");
    let mut checked = 0usize;
    let mut failures = Vec::new();
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|n| n.starts_with("refused-") && n.ends_with(".contract"))
                {
                    out.push(p);
                }
            }
        }
    }
    let mut files = Vec::new();
    walk(&dir, &mut files);
    files.sort();
    for path in files {
        let src = std::fs::read_to_string(&path).unwrap();
        let Ok(slate) = format_slate(&src) else {
            continue;
        };
        let r1 = contract::compile(&src).err().map(|e| e.id);
        let r2 = contract::compile(&slate).err().map(|e| e.id);
        if r1 != r2 {
            failures.push(format!(
                "{}: legacy {:?} vs Slate {:?}",
                path.display(),
                r1,
                r2
            ));
        } else {
            checked += 1;
        }
    }
    assert!(
        checked >= 6,
        "expected >= 6 refused-*.contract files checked, got {checked}"
    );
    assert!(
        failures.is_empty(),
        "refusal diagnostic drift:\n{}",
        failures.join("\n")
    );
    println!("  OK semantics/corpus refused-*.contract: {checked} identical diagnostic IDs");
}
