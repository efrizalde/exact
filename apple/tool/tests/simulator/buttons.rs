use super::*;
use exact_scene::{flag, Font, Kind, Label, TextColour};

pub fn programs() -> Vec<Value> {
    let mut plain = list();
    plain.items[1].node.kind = Kind::Button as u32;
    plain.items[1].node.width = 117.;
    plain.items[1].node.height = 51.;
    plain.sides.labels.insert(
        1,
        (
            Label {
                node: 1,
                ..Default::default()
            },
            "Accessible action".into(),
        ),
    );
    let mut ink = plain.clone();
    ink.sides.paints.insert(
        1,
        (
            exact_scene::Paint {
                node: 1,
                background_light: 0x334455ff,
                background_dark: 0x334455ff,
                ..Default::default()
            },
            String::new(),
        ),
    );
    ink.sides.colours.insert(
        1,
        (
            TextColour {
                node: 1,
                light: 0xff0000ff,
                dark: 0x00ff00ff,
            },
            String::new(),
        ),
    );
    ink.sides
        .fonts
        .insert(1, (Font { node: 1, size: 23. }, String::new()));
    let mut disabled = ink.clone();
    disabled.items[1].node.flags |= flag::DISABLED;
    let mut fixture = app(
        "native-button-states",
        vec![plain.clone(), ink, disabled, plain],
    );
    fixture["revisions"]
        .as_array_mut()
        .unwrap()
        .push(json!({"environment":{"contentSize":"UICTContentSizeCategoryXXL"}}));
    vec![fixture]
}

#[test]
#[ignore = "creates and deletes its own simulator; native face and four seeded mutations"]
fn native_button_face_and_seeds() -> Result<()> {
    build::prebuild(true)?;
    let product = crate::notes_product()?;
    let mut device = Simulator::create()?;
    let cases = programs();
    super::products::install_cases(&mut device, &product, &cases)?;
    let mut failures = vec![];
    for (seed, diagnostic) in [
        ("", ""),
        ("button-ignores-colour", "button-face:"),
        ("button-keeps-enabled-face", "button-face:"),
        ("button-applier-highlight", "button-face:"),
        ("button-intrinsic-frame", "frame:"),
    ] {
        let (record, pid) = device.launch(
            &product,
            &format!("button-{seed}.json"),
            &[
                "--notes-suite",
                "--applier-fixtures",
                "--applier-seed",
                seed,
            ],
        )?;
        device.stop(pid)?;
        let rows = record["fixtures"]
            .as_array()
            .ok_or("button comparison returned no rows")?;
        let errors = super::products::qualify(&cases, rows);
        eprintln!("button seed {seed:?}: {}", errors.join("\n"));
        if seed.is_empty() {
            failures.extend(errors);
        } else if !errors.iter().any(|e| e.contains(diagnostic)) {
            failures.push(format!("button seed {seed} escaped {diagnostic}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    Ok(())
}

#[test]
#[ignore = "renders TypographyLabel inside UIButton and UITextField on a simulator"]
fn typography_label_suppresses_drawing_inside_controls() -> Result<()> {
    let dir = root()
        .join("target/typography-control-probe")
        .join(format!("{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let bundle = dir.join("TypographyProbe.app");
    fs::create_dir_all(&bundle).map_err(|e| e.to_string())?;
    fs::write(dir.join("Scene.h"), exact_scene::TYPOGRAPHY_C_HEADER).map_err(|e| e.to_string())?;
    fs::write(dir.join("SceneReader.swift"), exact_scene::TYPOGRAPHY_SWIFT)
        .map_err(|e| e.to_string())?;

    let id = "org.exact.typography-control-probe".to_string();
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>TypographyProbe</string>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleName</key><string>TypographyProbe</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>MinimumOSVersion</key><string>16.0</string><key>UIDeviceFamily</key><array><integer>1</integer><integer>2</integer></array>
<key>UILaunchScreen</key><dict/>
<key>UIApplicationSceneManifest</key><dict>
  <key>UIApplicationSupportsMultipleScenes</key><false/>
  <key>UISceneConfigurations</key><dict>
    <key>UIWindowSceneSessionRoleApplication</key><array><dict>
      <key>UISceneConfigurationName</key><string>Exact</string>
      <key>UISceneClassName</key><string>UIWindowScene</string>
      <key>UISceneDelegateClassName</key><string>Probe.SceneDelegate</string>
    </dict></array>
  </dict>
</dict>
</dict></plist>"#
    );
    fs::write(bundle.join("Info.plist"), plist).map_err(|e| e.to_string())?;

    let stub_swift = r#"import UIKit
typealias SceneButtonBase = UIButton
final class Snapshot {
    func row<T>(_ id: UInt32, _ table: SceneTable) -> T? { nil }
    func subtree(_ roots: [UInt32]) -> [UInt32] { [] }
    func text(_ id: UInt32) -> String { "" }
    func font(_ id: UInt32) -> Float? { nil }
}
final class SessionView: UIView {
    var snapshot: Snapshot? = Snapshot()
    var views: [UInt32: UIView] = [:]
    var typographyCache: AnyObject?
    func seeded(_ name: String) -> Bool { false }
    func platformFont(_ id: UInt32) -> UIFont { .preferredFont(forTextStyle: .body) }
}
func drawsItsOwnText(_ view: UIView) -> Bool { view is UIButton || view is UITextField }
"#;
    let main_swift = r#"import UIKit

func renderPNG(_ view: UIView) -> Data {
    view.layoutIfNeeded()
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    format.opaque = false
    format.preferredRange = .standard
    return UIGraphicsImageRenderer(size: view.bounds.size, format: format).image {
        view.layer.render(in: $0.cgContext)
    }.pngData()!
}

func nonZeroAlphaPixels(_ view: UIView) -> Int {
    let format = UIGraphicsImageRendererFormat()
    format.scale = 1
    format.opaque = false
    format.preferredRange = .standard
    let img = UIGraphicsImageRenderer(size: view.bounds.size, format: format).image {
        view.layer.render(in: $0.cgContext)
    }
    guard let cg = img.cgImage, let data = cg.dataProvider?.data as Data? else { return -1 }
    let bpp = cg.bitsPerPixel / 8
    var count = 0
    for y in 0..<cg.height {
        for x in 0..<cg.width {
            if data[y * cg.bytesPerRow + x * bpp + bpp - 1] > 0 { count += 1 }
        }
    }
    return count
}

func runChecks(_ rootView: UIView) -> [String] {
    var failures: [String] = []
    let frame = CGRect(x: 0, y: 0, width: 140, height: 44)
    let font = UIFont.systemFont(ofSize: 17)
    let attrs = lineAttributes(font, nil, .center)

    // 1. SceneButton with visible child TypographyLabel matches stock UIButton without hiding subviews.
    let button = SceneButton(type: .system)
    button.frame = frame
    button.setTitle("Save", for: .normal)
    button.titleLabel?.font = font
    rootView.addSubview(button)

    let child = TypographyLabel(frame: CGRect(x: 0, y: 0, width: 140, height: 44))
    child.textColor = .label
    child.attributedText = NSAttributedString(string: "Save", attributes: attrs)
    button.addSubview(child)

    let reference = UIButton(type: .system)
    reference.frame = frame
    reference.setTitle("Save", for: .normal)
    reference.titleLabel?.font = font
    rootView.addSubview(reference)

    let childPixelsInButton = nonZeroAlphaPixels(child)
    if childPixelsInButton != 0 {
        failures.append("TypographyLabel inside UIButton drew \(childPixelsInButton) non-transparent pixels")
    }
    if renderPNG(button) != renderPNG(reference) {
        failures.append("SceneButton with mounted child TypographyLabel differs from stock UIButton")
    }

    // 2. TypographyLabel inside UITextField suppresses drawing.
    let field = UITextField(frame: frame)
    rootView.addSubview(field)
    let fieldChild = TypographyLabel(frame: frame)
    fieldChild.textColor = .label
    fieldChild.attributedText = NSAttributedString(string: "Draft", attributes: attrs)
    field.addSubview(fieldChild)
    let childPixelsInField = nonZeroAlphaPixels(fieldChild)
    if childPixelsInField != 0 {
        failures.append("TypographyLabel inside UITextField drew \(childPixelsInField) non-transparent pixels")
    }

    // 3. Moving TypographyLabel into a plain UIView restores drawing.
    let plain = UIView(frame: frame)
    rootView.addSubview(plain)
    child.removeFromSuperview()
    plain.addSubview(child)
    let childPixelsInPlain = nonZeroAlphaPixels(child)
    if childPixelsInPlain == 0 {
        failures.append("TypographyLabel moved to plain UIView drew zero pixels")
    }
    return failures
}

@main final class AppDelegate: UIResponder, UIApplicationDelegate {
    func application(_ app: UIApplication, configurationForConnecting s: UISceneSession, options: UIScene.ConnectionOptions) -> UISceneConfiguration {
        let cfg = UISceneConfiguration(name: "Exact", sessionRole: s.role)
        cfg.delegateClass = SceneDelegate.self
        return cfg
    }
}
final class SceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    func scene(_ scene: UIScene, willConnectTo session: UISceneSession, options: UIScene.ConnectionOptions) {
        guard let ws = scene as? UIWindowScene else { return }
        let vc = UIViewController()
        vc.view.backgroundColor = .systemBackground
        let w = UIWindow(windowScene: ws)
        w.rootViewController = vc
        self.window = w
        w.makeKeyAndVisible()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) {
            let failures = runChecks(vc.view)
            let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
            let data = try! JSONSerialization.data(withJSONObject: ["failures": failures])
            try! data.write(to: docs.appendingPathComponent("result.json"), options: .atomic)
        }
    }
}
"#;

    fs::write(dir.join("Stub.swift"), stub_swift).map_err(|e| e.to_string())?;
    fs::write(dir.join("ProbeApp.swift"), main_swift).map_err(|e| e.to_string())?;
    let sdk = exact_apple_tool::sdk_tool(
        "xcrun",
        &exact_apple_tool::strings(&["--sdk", "iphonesimulator", "--show-sdk-path"]),
    )?;
    let executable = bundle.join("TypographyProbe");
    exact_apple_tool::run_swift(
        &[
            "swiftc".into(),
            "-sdk".into(),
            sdk,
            "-target".into(),
            "arm64-apple-ios16.0-simulator".into(),
            "-swift-version".into(),
            "5".into(),
            "-module-name".into(),
            "Probe".into(),
            "-D".into(),
            "TYPOGRAPHY".into(),
            "-D".into(),
            "TEXT_STYLES".into(),
            "-D".into(),
            "BUTTON".into(),
            "-D".into(),
            "FIELD".into(),
            "-import-objc-header".into(),
            dir.join("Scene.h").display().to_string(),
            dir.join("SceneReader.swift").display().to_string(),
            root()
                .join("apple/swift/Control.swift")
                .display()
                .to_string(),
            root()
                .join("apple/swift/ButtonCaption.swift")
                .display()
                .to_string(),
            root()
                .join("apple/swift/Button.swift")
                .display()
                .to_string(),
            root()
                .join("apple/swift/TextStyle.swift")
                .display()
                .to_string(),
            root()
                .join("apple/swift/Typography.swift")
                .display()
                .to_string(),
            dir.join("Stub.swift").display().to_string(),
            dir.join("ProbeApp.swift").display().to_string(),
            "-o".into(),
            executable.display().to_string(),
        ],
        &dir,
    )?;
    exact_apple_tool::run(
        "/usr/bin/codesign",
        &[
            "--force".into(),
            "--sign".into(),
            "-".into(),
            bundle.display().to_string(),
        ],
    )?;

    let product = Product {
        bundle: bundle.clone(),
        executable,
        identifier: id,
        executable_bytes: 0,
        bundle_bytes: 0,
        ledger: Default::default(),
    };
    let mut device = Simulator::create()?;
    let outcome = (|| -> Result<()> {
        device.install(&product)?;
        let _ = fs::remove_file(device.documents(&product)?.join("result.json"));
        let pid = device.start(&product, &[])?;
        let record = device.tree(&product, "result.json", pid);
        device.stop(pid)?;
        let record = record?;
        let failures = record["failures"].as_array().ok_or("missing failures")?;
        assert!(
            failures.is_empty(),
            "typography control probe failed: {failures:?}"
        );
        Ok(())
    })();
    let deleted = device.delete();
    let _ = fs::remove_dir_all(&dir);
    outcome?;
    deleted
}
