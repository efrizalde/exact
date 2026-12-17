//! `Info.plist` generation for native macOS `.app` bundles (`LLP 1252` D1/D3).

use crate::MacosAppConfig;

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// Render a well-formed Apple XML `Info.plist` for `config`.
pub fn render_info_plist(config: &MacosAppConfig) -> Result<String, String> {
    render_info_plist_with_fonts(config, false)
}

/// Render `Info.plist`, optionally advertising bundled `Resources/assets/fonts` via
/// `ATSApplicationFontsPath` (`LLP 1019`, `LLP 1252` Slice 1c).
pub fn render_info_plist_with_fonts(
    config: &MacosAppConfig,
    has_bundled_fonts: bool,
) -> Result<String, String> {
    render(config, has_bundled_fonts, "")
}

/// Root menu attributes are literals. Stamp each bundle, including clones of
/// the cached development host, without changing the host executable.
pub(crate) fn render_plan_plist(
    config: &MacosAppConfig,
    has_bundled_fonts: bool,
    plan: &exact_plan::Plan,
) -> Result<String, String> {
    render_plan_permissions(
        config,
        has_bundled_fonts,
        plan,
        &Default::default(),
        &Default::default(),
    )
}

pub(crate) fn render_plan_permissions(
    config: &MacosAppConfig,
    has_bundled_fonts: bool,
    plan: &exact_plan::Plan,
    purposes: &std::collections::BTreeMap<String, String>,
    callbacks: &std::collections::BTreeSet<String>,
) -> Result<String, String> {
    use exact_schema::PropId;
    let mut menus = String::new();
    if !callbacks.is_empty() {
        menus.push_str("  <key>ExactAuthenticationSchemes</key><array>\n");
        for scheme in callbacks {
            menus.push_str(&format!("    <string>{}</string>\n", xml_escape(scheme)));
        }
        menus.push_str("  </array>\n");
    }
    for (name, value) in purposes {
        menus.push_str(&format!(
            "  <key>{}</key>\n  <string>{}</string>\n",
            xml_escape(name),
            xml_escape(value)
        ));
    }
    for binding in plan.bindings.iter() {
        if binding.kind != exact_plan::BindingKind::Prop {
            continue;
        }
        let key = match PropId::from_wire(binding.id) {
            Some(PropId::MenuKeys) => "ExactMenuKeys",
            Some(PropId::MenuRemove) => "ExactMenuRemove",
            _ => continue,
        };
        let value = exact_apple_tool::selection::literal_string(plan, binding.expr)
            .ok_or_else(|| format!("{key} requires a literal"))?;
        if !value.is_empty() {
            menus.push_str(&format!(
                "  <key>{key}</key>\n  <string>{}</string>\n",
                xml_escape(value)
            ));
        }
    }
    render(config, has_bundled_fonts, &menus)
}

fn render(config: &MacosAppConfig, has_bundled_fonts: bool, menus: &str) -> Result<String, String> {
    config.validate()?;
    let exec = xml_escape(&config.executable_name());
    let name = xml_escape(&config.name);
    let id = xml_escape(&config.bundle_id);
    let ver = xml_escape(&config.version);
    let build = xml_escape(&config.build_number);
    let min_os = xml_escape(&config.minimum_os);
    let start_url = xml_escape(&config.start_url);
    let flag = |key: &str, enabled, pad: &str| {
        if enabled {
            format!("{pad}<key>{key}</key>\n{pad}<true/>\n")
        } else {
            String::new()
        }
    };
    let accessory = flag("LSUIElement", config.accessory, "  ");
    let otp = flag(
        "NSAutoFillRequiresTextContentTypeForOneTimeCodeOnMac",
        config.explicit_otp_autofill,
        "  ",
    );
    let keep = flag("keepRunning", config.window.keep_running, "    ");
    let compact = flag("compactToolbar", config.window.compact_toolbar, "    ");
    let mut sizes = String::new();
    for (key, value) in config.window.dimensions() {
        sizes.push_str(&format!("    <key>{key}</key>\n    <real>{value}</real>\n"));
    }
    let fonts = if has_bundled_fonts {
        "  <key>ATSApplicationFontsPath</key>\n  <string>assets/fonts</string>\n"
    } else {
        ""
    };
    let workspace = if let Some(workspace) = &config.workspace {
        let json = xml_escape(&serde_json::to_string(workspace).map_err(|e| e.to_string())?);
        format!(
            r#"  <key>ExactWorkspace</key>
  <string>{json}</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeName</key>
      <string>UTF-8 Text</string>
      <key>CFBundleTypeRole</key>
      <string>Editor</string>
      <key>LSHandlerRank</key>
      <string>Alternate</string>
      <key>NSDocumentClass</key>
      <string>ExactTextDocument</string>
      <key>LSItemContentTypes</key>
      <array><string>public.plain-text</string><string>net.daringfireball.markdown</string></array>
    </dict>
  </array>
"#
        )
    } else {
        String::new()
    };
    let url_types = if config.url_schemes.is_empty() {
        String::new()
    } else {
        let mut s = String::from(
            "  <key>CFBundleURLTypes</key>\n  <array>\n    <dict>\n      <key>CFBundleURLName</key>\n      <string>",
        );
        s.push_str(&id);
        s.push_str("</string>\n      <key>CFBundleURLSchemes</key>\n      <array>\n");
        for scheme in &config.url_schemes {
            s.push_str("        <string>");
            s.push_str(&xml_escape(scheme));
            s.push_str("</string>\n");
        }
        s.push_str("      </array>\n    </dict>\n  </array>\n");
        s
    };
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>{name}</string>
  <key>CFBundleExecutable</key>
  <string>{exec}</string>
  <key>CFBundleIdentifier</key>
  <string>{id}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>{name}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>{ver}</string>
  <key>CFBundleVersion</key>
  <string>{build}</string>
  <key>LSMinimumSystemVersion</key>
  <string>{min_os}</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSPrincipalClass</key>
  <string>NSApplication</string>
{accessory}{otp}{fonts}{workspace}{url_types}{menus}  <key>ExactStartURL</key>
  <string>{start_url}</string>
  <key>ExactWindow</key>
  <dict>
{keep}{compact}{sizes}  </dict>
</dict>
</plist>
"#
    ))
}

pub(crate) fn capture_entitlements(
    purposes: &std::collections::BTreeMap<String, String>,
) -> String {
    let mut xml =
        String::from(r#"<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>"#);
    for (usage, name) in [
        ("NSCameraUsageDescription", "camera"),
        ("NSMicrophoneUsageDescription", "audio-input"),
    ] {
        if purposes.contains_key(usage) {
            xml.push_str(&format!(
                "<key>com.apple.security.device.{name}</key><true/>"
            ));
        }
    }
    xml.push_str("</dict></plist>");
    xml
}
