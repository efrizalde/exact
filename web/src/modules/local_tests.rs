use std::{fs, path::Path};

fn build_pair(root: &Path, stamp: &str) -> std::path::PathBuf {
    let app = root.join("app");
    fs::create_dir_all(&app).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"example.widgets","name":"Widgets"},"packages":["local/one","local/two","local/unused"],"grants":["media.camera","media.microphone"]}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        r#"use read as left, meter-view as left-meter from "local/one"
use read as right, meter-view as right-meter from "local/two"

component App:
  state last = "Waiting"
  action sample:
    left(label="L")
    right(label="R")
    left-meter.focus(target="first")
  action accepted(value: string):
    last = value
  view:
    column:
      left-meter id="first" label="L" changed=accepted height=60
      Meter(prefix="R")
      button "Sample" press=sample
      text last
component Meter(prefix: string):
  state latest = ""
  action accepted(value: string):
    latest = prefix + value
  view:
    column:
      right-meter label=prefix changed=accepted height=60
      text latest
"#,
    )
    .unwrap();
    for slug in ["one", "two", "unused"] {
        let dir = app.join("modules").join(slug);
        fs::create_dir_all(dir.join("web")).unwrap();
        fs::write(dir.join("module.contract"), "module:\n  async read(label: string) -> unit\n  view meter-view:\n    prop label: string\n    event changed(value: string)\n    command focus() once\n").unwrap();
        if slug != "two" {
            let capability = if slug == "one" {
                "media.microphone"
            } else {
                "media.camera"
            };
            let file = dir.join("module.contract");
            let src = fs::read_to_string(&file).unwrap();
            fs::write(
                file,
                src.replace("module:", &format!("module:\n  requires {capability}")),
            )
            .unwrap();
        }
        let suffix = if slug == "one" { stamp } else { "stable" };
        fs::write(
            dir.join("web/helper.ts"),
            format!("export const prefix: string = '{slug}-{suffix}';"),
        )
        .unwrap();
        fs::write(
            dir.join("web/index.ts"),
            r#"import { label as chart } from 'charting';
import { prefix } from './helper';
export function read({label}: {label: string}) { document.title += prefix + label }
export const roster = {"meter-view": {view: class {
  constructor({element,props,events}) {
    const button = document.createElement("button")
    button.textContent = chart(prefix + props.label)
    button.onclick = () => events.emit("changed", prefix + props.label)
    element.appendChild(button)
    this.button=button
  }
  command(name) { if(name==="focus") this.button.focus() }
}}}
"#,
        )
        .unwrap();
    }
    // An installed JavaScript dependency has no implicit Contract entry.
    let library = app.join("node_modules/charting");
    fs::create_dir_all(&library).unwrap();
    fs::write(
        app.join("package.json"),
        r#"{"dependencies":{"charting":"1.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        library.join("package.json"),
        r#"{"name":"charting","version":"1.0.0","main":"index.js"}"#,
    )
    .unwrap();
    fs::write(
        library.join("index.js"),
        "export const label = x => 'chart:' + x",
    )
    .unwrap();
    let out = root.join(stamp);
    let result = crate::build(&crate::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        result.verdict,
        exact_op::Verdict::Pass,
        "{:?}",
        result.findings
    );
    out
}

#[test]
fn local_views_and_calls_pin_only_the_reached_packages_and_their_dependencies() {
    let tmp = tempfile::tempdir().unwrap();
    let first = build_pair(tmp.path(), "first");
    let second = build_pair(tmp.path(), "second");
    let asset = |out: &Path, slug: &str| {
        let dir = out.join("exact-pkg/local").join(slug);
        let files = fs::read_dir(dir)
            .unwrap()
            .map(|d| d.unwrap().file_name())
            .collect::<Vec<_>>();
        assert_eq!(files.len(), 1);
        files[0].clone()
    };
    for out in [&first, &second] {
        assert!(!out.join("exact-pkg/local/unused").exists());
        let html = fs::read_to_string(out.join("index.html")).unwrap();
        // The provider sends one string to both handlers. The second
        // handler also reads its child's prefix at the binding site.
        assert_eq!(html.matches(r#"moduleArgs:["string"]"#).count(), 2);
        assert!(html.contains("sha256-"));
        assert!(!html.contains("media.camera"));
        assert!(html.contains("media.microphone"));
        for slug in ["one", "two"] {
            assert!(html.contains(&format!("local-s3-{slug}-meter-view")));
            assert!(html.contains(asset(out, slug).to_str().unwrap()));
        }
    }
    assert_ne!(asset(&first, "one"), asset(&second, "one"));
    assert_eq!(asset(&first, "two"), asset(&second, "two"));
}

#[test]
fn value_snapshot_and_stream_are_both_carried_by_the_session() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let app = root.join("live");
    fs::create_dir_all(app.join("modules/meter/web")).unwrap();
    fs::write(
        app.join("app.json"),
        r#"{"app":{"id":"test.live","name":"Live"},"packages":["local/meter"]}"#,
    )
    .unwrap();
    fs::write(
        app.join("modules/meter/module.contract"),
        "module:\n  value ready: boolean\n  stream samples: string lossless(10)\n",
    )
    .unwrap();
    fs::write(
        app.join("modules/meter/web/index.mjs"),
        r#"export const ready = true;
export async function* samples({signal}) {
  yield "first";
  await new Promise(resolve => setTimeout(resolve, 100));
  yield "second";
  await new Promise(resolve => signal.addEventListener("abort", resolve, {once:true}));
  document.title = "retired";
  yield "late";
}"#,
    )
    .unwrap();
    fs::write(
        app.join("app.contract"),
        r#"use ready, samples from "local/meter"
component App:
  state shown = true
  resource available = ready() as shape bool
  resource last = samples() when shown as shape string else empty()
  action stop:
    shown = false
  view:
    column:
      text (available ? last : "pending")
      button "Stop" press=stop
"#,
    )
    .unwrap();
    let out = root.join("feed");
    let result = crate::build(&crate::Build {
        app,
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        result.verdict,
        exact_op::Verdict::Pass,
        "{:?}",
        result.findings
    );
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(html.contains("moduleSample"));
}

#[test]
fn local_view_ignores_unrelated_dependencies_in_parent_and_app_package_json() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    let probe = root.join("probe");
    fs::create_dir_all(probe.join("modules/meter/web")).unwrap();
    fs::write(
        root.join("package.json"),
        r#"{"name":"parent","dependencies":{"tiny":"1.0.0"}}"#,
    )
    .unwrap();
    fs::write(
        probe.join("app.json"),
        r#"{"name":"Probe","app":{"id":"org.exact.probe","name":"Probe"},"packages":["local/meter"]}"#,
    )
    .unwrap();
    let source = "use meter-view from \"local/meter\"\ncomponent App:\n  view:\n    meter-view label=\"One\" width=100 height=80\n";
    let entry = probe.join("app.contract");
    fs::write(&entry, source).unwrap();
    fs::write(
        probe.join("modules/meter/module.contract"),
        "module:\n  view meter-view:\n    prop label: string\n",
    )
    .unwrap();
    fs::write(
        probe.join("modules/meter/web/index.mjs"),
        "export const roster={\"meter-view\":{view:class{constructor({element,props}){element.textContent=props.label}}}};\n",
    )
    .unwrap();

    // Parent package.json with an unrelated dependency must not break check or build.
    let findings = crate::check_source(&entry, source);
    assert!(findings.is_empty(), "{findings:?}");
    let out = root.join("out-parent");
    let result = crate::build(&crate::Build {
        app: probe.clone(),
        out: out.clone(),
        development: false,
        fragment: None,
    });
    assert_eq!(
        result.verdict,
        exact_op::Verdict::Pass,
        "{:?}",
        result.findings
    );
    let html = fs::read_to_string(out.join("index.html")).unwrap();
    assert!(html.contains("local-s5-meter-meter-view"), "{html}");

    // Creating node_modules/tiny beside the parent manifest also keeps passing.
    fs::create_dir_all(root.join("node_modules/tiny")).unwrap();
    fs::write(
        root.join("node_modules/tiny/package.json"),
        r#"{"name":"tiny","version":"1.0.0"}"#,
    )
    .unwrap();
    let findings = crate::check_source(&entry, source);
    assert!(findings.is_empty(), "{findings:?}");

    // An uninstalled dependency in the app's own package.json keeps its watch sentinel
    // while web check and build skip absent watch paths cleanly.
    fs::write(
        probe.join("package.json"),
        r#"{"name":"probe","dependencies":{"tiny":"1.0.0"}}"#,
    )
    .unwrap();
    let findings = crate::check_source(&entry, source);
    assert!(findings.is_empty(), "{findings:?}");
    let result = crate::build(&crate::Build {
        app: probe.clone(),
        out: root.join("out-own-dep"),
        development: false,
        fragment: None,
    });
    assert_eq!(
        result.verdict,
        exact_op::Verdict::Pass,
        "{:?}",
        result.findings
    );

    // A hoisted plain-JS dependency in an enclosing npm workspace must not leak an outside-app
    // manifest into web publication inputs.
    fs::write(
        root.join("package.json"),
        r#"{"name":"parent","workspaces":["probe"],"dependencies":{"tiny":"1.0.0"}}"#,
    )
    .unwrap();
    let findings = crate::check_source(&entry, source);
    assert!(findings.is_empty(), "{findings:?}");
    let result = crate::build(&crate::Build {
        app: probe,
        out: root.join("out-workspace-hoisted-js"),
        development: false,
        fragment: None,
    });
    assert_eq!(
        result.verdict,
        exact_op::Verdict::Pass,
        "{:?}",
        result.findings
    );
}
