//! The sign-in link unit (LLP 1172.009 E5). An app whose `app.json` selects `oauth2-pkce` links
//! `exact-apple-auth` beside its archive, compiles `AuthHost.swift`, and its `Links.swift`
//! carries the sign-in hooks for its callback. Every other app gets none of these, so its
//! session view's private fallbacks compile to nothing (P9).
use super::*;

/// The C declarations of the sign-in link unit, kept beside its source.
pub(super) const C_HEADER: &str = include_str!("../../../auth/include/exact_apple_auth.h");
const HOOKS: &str = include_str!("../../../auth/swift/Hooks.swift");
const EXAMPLE: &str = "\"com.example.app:/oauth\"";

/// The callback of an app whose manifest signs in, with the unit's header and host source
/// added; an app that does not sign in gets nothing.
pub(super) fn prepare(
    manifest: &contract::Manifest,
    header: &mut String,
    sources: &mut Vec<PathBuf>,
) -> Result<Option<String>> {
    let Some(auth) = manifest.auth()? else {
        return Ok(None);
    };
    header.push_str(C_HEADER);
    sources.push(root().join("apple/auth/swift/AuthHost.swift"));
    Ok(Some(auth.callback))
}

/// The hooks `Links.swift` carries for an app signing in on `callback`.
pub(super) fn hooks(callback: &str) -> String {
    HOOKS.replace(EXAMPLE, &format!("{callback:?}"))
}

/// The hooks' C entry the account door's host calls, kept by the link as the unit's root.
pub(super) const START: &str = "_exact_apple_auth_start";

/// Appends the sign-in link unit and the Security framework its Keychain store calls, and keeps
/// the door's C entry, which reaches the sheet, its framework and the Rust launch check.
pub(super) fn link(args: &mut Vec<String>, auth: bool, simulator: bool) -> Result<()> {
    if auth {
        let archive = delivery::build_archive(catalogue::target(simulator), "auth", None)?;
        args.extend(strings(&[
            "-framework",
            "Security",
            "-Xlinker",
            "-u",
            "-Xlinker",
            START,
        ]));
        args.push(archive.display().to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CALLBACK: &str = "com.exact.notebook:/oauth";

    type Select = fn(&contract::Manifest, &mut String, &mut Vec<PathBuf>) -> Result<Option<String>>;

    /// What of the sign-in unit an app built from `app` would carry: its header, its host
    /// source, and its `Links.swift` hooks. Empty for an app that does not sign in.
    fn sign_in_code(app: &Path, select: Select) -> Vec<String> {
        let manifest = contract::Manifest::read(app).unwrap();
        let (mut header, mut sources) = (String::new(), Vec::new());
        let auth = select(&manifest, &mut header, &mut sources).unwrap();
        let mut links = String::new();
        swift_hooks::SwiftHooks {
            auth: auth.as_deref().map(hooks),
            ..Default::default()
        }
        .emit(&mut links);
        let names = |text: &str| {
            ["AuthHost", "AuthenticationServices", "exact_apple_auth"]
                .into_iter()
                .any(|name| text.contains(name))
        };
        let mut found: Vec<String> = sources
            .iter()
            .filter(|path| path.starts_with(root().join("apple/auth")))
            .map(|path| path.display().to_string())
            .collect();
        found.extend(names(&header).then(|| "Links.h".to_owned()));
        found.extend(names(&links).then(|| "Links.swift".to_owned()));
        found
    }

    fn signing_in() -> tempfile::TempDir {
        let app = tempfile::tempdir().unwrap();
        let manifest = root().join("contract/tests/fixtures/account/app.json");
        fs::copy(manifest, app.path().join("app.json")).unwrap();
        app
    }

    #[test]
    fn an_app_that_does_not_sign_in_carries_no_sign_in_code() {
        for app in ["hello", "notes", "notes/fixtures/local"] {
            let found = sign_in_code(&root().join("apps").join(app), prepare);
            assert!(found.is_empty(), "{app} carries {found:?}");
        }
    }

    #[test]
    fn seeded_c_a_selection_that_ignores_the_manifest_is_caught() {
        fn always(
            _: &contract::Manifest,
            header: &mut String,
            sources: &mut Vec<PathBuf>,
        ) -> Result<Option<String>> {
            header.push_str(C_HEADER);
            sources.push(root().join("apple/auth/swift/AuthHost.swift"));
            Ok(Some(CALLBACK.into()))
        }
        let found = sign_in_code(&root().join("apps/hello"), always);
        assert_eq!(found.len(), 3, "{found:?}");
    }

    #[test]
    fn an_app_that_signs_in_links_the_unit_with_its_own_callback() {
        let app = signing_in();
        let found = sign_in_code(app.path(), prepare);
        assert_eq!(found.len(), 3, "{found:?}");
        let manifest = contract::Manifest::read(app.path()).unwrap();
        let (mut header, mut sources) = (String::new(), Vec::new());
        let callback = prepare(&manifest, &mut header, &mut sources)
            .unwrap()
            .unwrap();
        assert_eq!(callback, CALLBACK);
        let hooks = hooks(&callback);
        assert!(hooks.contains("AuthHost(callback: \"com.exact.notebook:/oauth\""));
        assert!(!hooks.contains(EXAMPLE) && HOOKS.matches(EXAMPLE).count() == 1);
        assert!(hooks.contains("func closeAuthHost(_ view: SessionView)"));
        assert!(hooks.contains(&format!("@_cdecl(\"{}\")", &START[1..])));
    }

    /// The build reads the manifest before it selects anything, so a callback the manifest
    /// refuses stops it there, with the remedy.
    #[test]
    fn a_manifest_whose_callback_is_refused_stops_the_build() {
        let app = signing_in();
        let path = app.path().join("app.json");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, text.replace(CALLBACK, "https://example.com/oauth")).unwrap();
        let refused = contract::Manifest::read(app.path()).unwrap_err();
        assert!(refused.contains("com.example.app:/oauth"), "{refused}");
    }

    #[test]
    fn an_app_that_does_not_sign_in_links_nothing_more() {
        let mut args = vec!["swiftc".to_owned()];
        link(&mut args, false, true).unwrap();
        assert_eq!(args, ["swiftc"]);
    }
}
