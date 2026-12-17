use super::*;

#[test]
fn host_reuse_imports_transport_only_with_its_host() {
    let work = tempfile::tempdir().unwrap();
    let out = work.path();
    for name in ["ExactModules", "ExactAppModules", "ExactRegistration"] {
        fs::write(out.join(format!("{name}.swiftinterface")), "").unwrap();
    }
    let flags = strings(&["swiftc", "-I", out.to_str().unwrap(), "-cache-compile-job"]);
    let mut with_transport = flags.clone();
    with_transport.extend(strings(&["-D", "TRANSPORT"]));
    // AppKit builds its own TransportHost.swift with the carrier source.
    let sources = [out.join("TransportHost.swift")];
    let imports = |args: &[String], module: &str| {
        let (command, _) = host_command(out, args, &sources).unwrap();
        command
            .windows(2)
            .filter(|pair| pair[0] == "-I" && pair[1] != "-Xcc")
            .find_map(|pair| fs::read(Path::new(&pair[1]).join(module)).ok())
    };
    let transport = "ExactTransport.swiftmodule";
    let provider = "LocalSecret.swiftmodule";
    fs::write(out.join(provider), "private").unwrap();
    for version in ["first", "second"] {
        fs::write(out.join(transport), version).unwrap();
        assert_eq!(
            imports(&with_transport, transport),
            Some(version.as_bytes().to_vec())
        );
        assert_eq!(imports(&with_transport, provider), None);
        assert_eq!(imports(&flags, transport), None);
    }
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "uses the installed Swift driver and macOS SDK"]
fn host_reuse_tracks_transitive_headers_and_private_imports() {
    let work = tempfile::tempdir().unwrap();
    let out = work.path();
    let text = out.to_str().unwrap();
    let src = out.join("Host.swift");
    fs::write(
        &src,
        r#"
import ExactRegistration
#if canImport(LocalSecret)
#error("provider visible to host")
#endif
@main struct App { static func main() { print(answer()) } }
"#,
    )
    .unwrap();
    fs::write(out.join("Bridge.h"), "#include <Indirect.h>\n").unwrap();
    let second = out.join("second");
    fs::create_dir(&second).unwrap();
    let header = |path: &Path, n| {
        fs::write(
            path.join("Indirect.h"),
            format!("static inline int answer(void) {{ return {n}; }}\n"),
        )
        .unwrap()
    };
    header(&second, 1);
    let private = out.join("Secret.swift");
    fs::write(&private, "public enum Secret {}").unwrap();
    for name in [
        "ExactModules",
        "ExactAppModules",
        "ExactRegistration",
        "LocalSecret",
    ] {
        run(
            "xcrun",
            &strings(&[
                "swiftc",
                "-swift-version",
                "6",
                "-emit-module",
                "-module-name",
                name,
                "-enable-library-evolution",
                "-emit-module-interface-path",
                out.join(format!("{name}.swiftinterface")).to_str().unwrap(),
                "-emit-module-path",
                out.join(format!("{name}.swiftmodule")).to_str().unwrap(),
                private.to_str().unwrap(),
            ]),
        )
        .unwrap();
    }
    let flags = strings(&[
        "--sdk",
        "macosx",
        "swiftc",
        "-module-name",
        "ExactHost",
        "-parse-as-library",
        "-whole-module-optimization",
        "-I",
        text,
        "-I",
        second.to_str().unwrap(),
        "-import-objc-header",
        out.join("Bridge.h").to_str().unwrap(),
    ]);
    let help = run("xcrun", &strings(&["swiftc", "-help-hidden"])).unwrap();
    let mut previous = None;
    for n in [1, 1, 2, 3, 3] {
        if n == 2 {
            header(&second, 2);
        }
        if n == 3 {
            header(out, 3);
        }
        let (command, object) = host_command(out, &flags, std::slice::from_ref(&src)).unwrap();
        let trace = command.iter().any(|s| s == "-cache-compile-job")
            && help.split_whitespace().any(|f| f == "-Rcache-compile-job");
        let output = crate::tool_command("xcrun")
            .args(command)
            .arg("-module-cache-path")
            .arg(swift_module_cache(out))
            .args(trace.then_some("-Rcache-compile-job"))
            .current_dir(crate::root())
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{log}");
        if trace {
            let replay = log
                .lines()
                .any(|l| l.contains("cache hit for input file") && l.contains("Host.swift"));
            assert_eq!(replay, previous == Some(n), "{log}");
        }
        previous = Some(n);
        let exe = out.join("program");
        run(
            "xcrun",
            &strings(&[
                "swiftc",
                object.to_str().unwrap(),
                "-o",
                exe.to_str().unwrap(),
            ]),
        )
        .unwrap();
        assert_eq!(run(exe.to_str().unwrap(), &[]).unwrap(), n.to_string());
        fs::write(object, b"bad").unwrap();
    }
    let valid = fs::read(&src).unwrap();
    fs::write(&src, "invalid swift {").unwrap();
    assert!(host_object(out, &flags, std::slice::from_ref(&src)).is_err());
    fs::write(&src, valid).unwrap();
    host_object(out, &flags, &[src]).unwrap();
}
