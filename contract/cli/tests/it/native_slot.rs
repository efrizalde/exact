//! The native slot's choice asks again when a direct dependency gains an
//! `exact.json`, and not when the dependency writes its own build output.

use std::path::{Path, PathBuf};

struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("exact-native-slot-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn write(&self, name: &str, source: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, source).unwrap();
        path
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Whether writing `file` reruns a build script that printed `stdout`: Cargo
/// compares every file under a watched path, and a managed bake also compares
/// whether each optional input exists.
fn reruns(stdout: &str, managed: bool, file: &Path) -> bool {
    stdout.lines().any(|line| {
        let watch = line.strip_prefix("cargo:rerun-if-changed=");
        let optional = line
            .strip_prefix("cargo:metadata=exact-optional-input=")
            .filter(|_| managed);
        watch.is_some_and(|w| file.starts_with(w)) || optional.is_some_and(|o| file == Path::new(o))
    })
}

#[test]
fn a_dependency_gaining_exact_json_chooses_again_and_its_build_output_does_not() {
    const CHILD: &str = "EXACT_NATIVE_SLOT_WATCH_TEST";
    if let Some(root) = std::env::var_os(CHILD) {
        let selection = contract::native::native_slot(Path::new(&root)).unwrap();
        for path in selection.watched {
            println!("cargo:rerun-if-changed={}", path.display());
        }
        return;
    }
    let dir = Dir::new("watch");
    dir.write("app/package.json", r#"{"dependencies":{"plain":"1.0.0"}}"#);
    dir.write(
        "app/node_modules/plain/package.json",
        r#"{"name":"plain","version":"1.0.0"}"#,
    );
    let app = dir.0.join("app");
    let pkg = app.join("node_modules/plain");
    for managed in [true, false] {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "native_slot::a_dependency_gaining_exact_json_chooses_again_and_its_build_output_does_not",
                "--nocapture",
            ])
            .env(CHILD, &app)
            .env("OUT_DIR", dir.0.join("out"))
            .env("CARGO_MANIFEST_DIR", &app)
            .env_remove("EXACT_BAKE_PACKAGE_DIR");
        if managed {
            command.env("EXACT_BAKE_PACKAGE_DIR", &app);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(
            reruns(&stdout, managed, &pkg.join("exact.json")),
            "managed: {managed}: adding exact.json must choose again: {stdout}"
        );
        assert!(
            reruns(&stdout, managed, &pkg.join("package.json")),
            "{stdout}"
        );
        if managed {
            for output in ["target/debug/build/out.rlib", ".exact/web/app.js"] {
                assert!(
                    !reruns(&stdout, managed, &pkg.join(output)),
                    "the package's own {output} must not choose again: {stdout}"
                );
            }
        }
    }
}
