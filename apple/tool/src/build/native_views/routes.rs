//! Per-app launch URL handlers, selected alongside native providers.
use std::collections::{BTreeMap, BTreeSet};

use super::local::Packages;
use std::fmt::Write;

impl Packages {
    pub fn url_schemes(&self) -> Vec<String> {
        self.routes.keys().chain(&self.callbacks).cloned().collect()
    }
    pub(super) fn register_routes(&self, library: &mut String) {
        library.push_str(&mapper(&self.routes, &self.callbacks, true));
    }
    pub(super) fn route_source(
        &self,
        mac: bool,
        registration: Option<&mut String>,
    ) -> Option<String> {
        if self.resident && !mac {
            return Some([TABLE, ENCODE, IOS_HEAD, RESIDENT_GUARD, IOS_BODY].concat());
        }
        if !self.installed_abi && self.routes.is_empty() && (mac || self.callbacks.is_empty()) {
            return None;
        }
        let mut code = if let Some(library) = registration {
            self.register_routes(library);
            String::new()
        } else {
            mapper(&self.routes, &self.callbacks, false)
        };
        code.push_str(&if mac {
            MAC.into()
        } else {
            [IOS_HEAD, IOS_BODY].concat()
        });
        Some(code)
    }
}

fn mapper(
    routes: &BTreeMap<String, String>,
    callbacks: &BTreeSet<String>,
    separate: bool,
) -> String {
    let mut swift = String::from("import Foundation\n");
    if separate {
        swift.push_str("@inline(never) public ");
    }
    if routes.is_empty() && callbacks.is_empty() {
        swift
            .push_str("func appProtocolRoute(_ raw: String, recipients: Int) -> String? { raw }\n");
        return swift;
    }
    swift.push_str(
        r#"func appProtocolRoute(_ raw: String, recipients: Int) -> String? {
  guard let scheme = URLComponents(string: raw)?.scheme?.lowercased() else { return raw }
  let template: String
  switch scheme {
"#,
    );
    for name in callbacks {
        writeln!(swift, "  case {name:?}: return nil").unwrap();
    }
    for (name, path) in routes {
        if !callbacks.contains(name) {
            writeln!(
                swift,
                "  case {name:?}: template = {}",
                serde_json::to_string(path).unwrap()
            )
            .unwrap();
        }
    }
    swift.push_str("  default: return raw\n  }\n");
    swift.push_str(ENCODE);
    swift
}

const ENCODE: &str = r#"  let allowed = CharacterSet(charactersIn: "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-._~!*'()")
  guard recipients == 1, let value = raw.addingPercentEncoding(withAllowedCharacters: allowed)
  else { return nil }
  return template.replacingOccurrences(of: "%s", with: value)
}
"#;

/// A development host serves every app, so it reads the table the app's Info.plist carries.
const TABLE: &str = r#"import Foundation
let appProtocolRoutes =
  Bundle.main.object(forInfoDictionaryKey: "ExactProtocolRoutes") as? [String: String] ?? [:]
func appProtocolRoute(_ raw: String, recipients: Int) -> String? {
  tableProtocolRoute(raw, recipients: recipients, appProtocolRoutes)
}
func tableProtocolRoute(_ raw: String, recipients: Int, _ routes: [String: String]) -> String? {
  guard let scheme = URLComponents(string: raw)?.scheme?.lowercased(), let template = routes[scheme]
  else { return raw }
"#;

const IOS_HEAD: &str = r#"@MainActor
func sceneLocation(_ screen: ScreenController, _ raw: String, _ entries: @autoclosure () -> Int) -> String? {
"#;

/// Without a table the development host opens a URL as a linked app without handlers does.
const RESIDENT_GUARD: &str = "  guard !appProtocolRoutes.isEmpty else { return raw }\n";

const IOS_BODY: &str = r#"  guard entries() <= 1 else { return nil }
  let count = screen.sessions.isEmpty ? (CommandLine.arguments.contains("--two") ? 2 : 1) : screen.sessions.count
  return appProtocolRoute(raw, recipients: count)
}
"#;

const MAC: &str = r#"import AppKit
@MainActor
func macLaunchLocation(_ app: ExactMacAppDelegate, _ raw: String) -> String {
  appProtocolRoute(raw, recipients: 1) ?? "/"
}
extension ExactMacAppDelegate {
  @MainActor func application(_ application: NSApplication, open urls: [URL]) {
    guard urls.count == 1, let url = urls.first else { return }
    let views = application.windows.compactMap { ($0 as? ExactWindow)?.sessionView }
    guard let route = appProtocolRoute(url.absoluteString, recipients: started ? views.count : 1),
      route.hasPrefix("/") else { return }
    if !started { startIfNeeded(at: route); return }
    guard views.count == 1, let view = views.first, let session = view.session else { return }
    let opened = Array(route.utf8).withUnsafeBufferPointer {
      exact_session_open(session, $0.baseAddress, $0.count)
    }
    if opened { view.take() }
  }
}
"#;

#[cfg(test)]
#[path = "routes_tests.rs"]
mod tests;
