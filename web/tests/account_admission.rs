use exact_static_web::{build, Build};

const WEB_MANIFEST: &str = r#"{"name":"Test","app":{"id":"exact.test","name":"Test"}}"#;
const AUTH_MANIFEST: &str = include_str!("../../contract/tests/fixtures/account/app.json");
const ACCOUNT: &str = "type Account = {\n  state: string,\n}\ncomponent App:\n  resource account = exactAccount() as shape Account\n  view:\n    text account.state\n";

fn refuses_account(source: &str, manifest: &str, construct: &str) {
    for development in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path();
        let out = app.join("site");
        std::fs::write(app.join("app.contract"), source).unwrap();
        std::fs::write(app.join("app.json"), manifest).unwrap();
        let result = build(&Build {
            app: app.into(),
            out: out.clone(),
            development,
            fragment: None,
        });
        assert_eq!(
            result.findings.len(),
            1,
            "{construct}: {:?}",
            result.findings
        );
        let diagnostic = &result.findings[0];
        assert!(
            diagnostic.message.contains(construct)
                && diagnostic.message.contains("account sign-in"),
            "{diagnostic:?}"
        );
        assert!(
            format!("{diagnostic:?}").contains("native host"),
            "{diagnostic:?}"
        );
        // The native remedy is not the web's.
        assert!(
            !diagnostic.message.contains("Add an `auth` block"),
            "{diagnostic:?}"
        );
        assert!(!out.exists());
    }
}

#[test]
fn web_refuses_auth_manifest_and_exact_account_by_name() {
    refuses_account(
        "component App\n  view\n    text \"Hello\"\n",
        AUTH_MANIFEST,
        "auth",
    );
    refuses_account(ACCOUNT, WEB_MANIFEST, "exactAccount");
}

#[test]
fn web_refuses_exact_account_with_an_extra_resource() {
    let before_view = "  view:\n";
    assert_eq!(ACCOUNT.matches(before_view).count(), 1);
    let account = ACCOUNT.replacen(
        before_view,
        "  resource extra = appSource() as shape Account\n  view:\n",
        1,
    );
    refuses_account(&account, WEB_MANIFEST, "exactAccount");
}

#[test]
fn web_admits_the_page_without_the_account_resource_and_with_legacy_scope() {
    let source = ACCOUNT
        .replace("  resource account = exactAccount() as shape Account\n", "")
        .replace("text account.state", "text \"Hello\"");
    let mut scoped: serde_json::Value = serde_json::from_str(WEB_MANIFEST).unwrap();
    scoped["auth"] = serde_json::json!({"scope": "atproto"});
    for manifest in [WEB_MANIFEST.to_string(), scoped.to_string()] {
        for development in [true, false] {
            let temp = tempfile::tempdir().unwrap();
            let app = temp.path();
            let out = app.join("site");
            std::fs::write(app.join("app.contract"), &source).unwrap();
            std::fs::write(app.join("app.json"), &manifest).unwrap();
            let result = build(&Build {
                app: app.into(),
                out: out.clone(),
                development,
                fragment: None,
            });
            assert!(result.findings.is_empty(), "{:?}", result.findings);
            assert!(std::fs::read_to_string(out.join("index.html"))
                .unwrap()
                .contains(">Hello<"));
        }
    }
}

#[test]
fn web_refusal_preserves_the_previous_publication() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    let out = app.join("site");
    let plain = "component App:\n  view:\n    text \"auth and exactAccount\"\n";
    std::fs::write(app.join("app.contract"), plain).unwrap();
    let manifest = app.join("app.json");
    std::fs::write(
        &manifest,
        r#"{"name":"Test","app":{"id":"exact.test","name":"Test"}}"#,
    )
    .unwrap();
    let build = || {
        build(&Build {
            app: app.into(),
            out: out.clone(),
            development: false,
            fragment: None,
        })
    };
    let outcome = build();
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    let index = out.join("index.html");
    let saved = std::fs::read(&index).unwrap();
    std::fs::write(
        &manifest,
        include_str!("../../contract/tests/fixtures/account/app.json"),
    )
    .unwrap();
    let refusal = build();
    assert_eq!(refusal.findings.len(), 1);
    assert_eq!(refusal.findings[0].id, "web.static-required");
    assert!(
        refusal.findings[0].range.is_none(),
        "{:?}",
        refusal.findings[0]
    );
    assert!(refusal.findings[0].message.contains("`auth`"));
    assert_eq!(std::fs::read(index).unwrap(), saved);
}

const COOKIE_SOURCE: &str = include_str!("auth-cookie/app.contract");
const COOKIE_MANIFEST: &str = include_str!("auth-cookie/app.json");

/// Builds `source` with `manifest` in both modes: the findings, and each page's text.
fn publish(source: &str, manifest: &str) -> Vec<Result<String, Vec<exact_diag::Diagnostic>>> {
    [true, false]
        .into_iter()
        .map(|development| {
            let temp = tempfile::tempdir().unwrap();
            let app = temp.path();
            let out = app.join("site");
            std::fs::write(app.join("app.contract"), source).unwrap();
            std::fs::write(app.join("app.json"), manifest).unwrap();
            let result = build(&Build {
                app: app.into(),
                out: out.clone(),
                development,
                fragment: None,
            });
            if result.findings.is_empty() {
                Ok(std::fs::read_to_string(out.join("index.html")).unwrap())
            } else {
                assert!(!out.exists());
                Err(result.findings)
            }
        })
        .collect()
}

fn with_web(key: &str, value: &str) -> String {
    let mut manifest: serde_json::Value = serde_json::from_str(COOKIE_MANIFEST).unwrap();
    manifest["auth"]["web"][key] = value.into();
    manifest.to_string()
}

/// With `auth.web`, the page asks its own origin who is signed in and sends the session
/// cookie with its requests; it carries the account runtime and reads no secret.
#[test]
fn web_admits_a_cookie_session_and_carries_the_account_runtime() {
    for page in publish(COOKIE_SOURCE, COOKIE_MANIFEST) {
        let page = page.unwrap();
        for text in [
            "url:\"/auth/session\"",
            "url:\"/auth/sign-out\"",
            "redirect:'error',credentials:'same-origin'",
            "options.cache='no-store'",
            "const login=request.login;",
            "new BroadcastChannel('exact-auth:'+accountApp+':'+accountIssuer)",
            "const session=accountId()",
            "accountIssuer=\"http://127.0.0.1:8787\"",
            "accountRows=[0,1]",
            "accountScoped=[2,3]",
        ] {
            assert_eq!(page.matches(text).count(), 1, "{text}");
        }
        assert!(page.contains("accountValid(raw);"));
        for text in [
            "credentials:'omit'",
            "session=crypto.randomUUID()",
            "localStorage",
            "sessionStorage",
            "indexedDB",
            "{secret:",
        ] {
            assert!(!page.contains(text), "{text}");
        }
    }
}

/// Every other page keeps its bytes: no account runtime, and requests without credentials.
#[test]
fn a_page_without_web_sign_in_carries_no_account_runtime() {
    let plain = COOKIE_SOURCE
        .replace(
            "  resource account = exactAccount() as shape Account\n",
            "  state account = Account(state=\"signed-in\", subject=\"\", error=\"\")\n",
        )
        .replace(
            "  resource who = exactAccount() as shape Who\n",
            "  state who = Who(subject=\"\")\n",
        )
        .replace(
            "    send signInAttempt = exactSignIn()\n",
            "    account = account\n",
        )
        .replace(
            "    send signOutAttempt = exactSignOut()\n",
            "    account = account\n",
        );
    assert!(!plain.contains("exactAccount") && !plain.contains("exactSign"));
    for page in publish(&plain, COOKIE_MANIFEST) {
        let page = page.unwrap();
        assert!(page.contains("credentials:'omit'"));
        for text in [
            "accountValid",
            "exactAccount",
            "BroadcastChannel",
            "no-store",
        ] {
            assert!(!page.contains(text), "{text}");
        }
    }
    // A header a cookie session reserves stays the author's here: the page sends no cookie.
    for page in publish(&unconfirmed(&plain).0, COOKIE_MANIFEST) {
        assert!(page.unwrap().contains("eXaCt-LoGiN"));
    }
}

/// An endpoint on another origin, under a script or data scheme, or outside its path is
/// refused at build, with nothing written (P13).
#[test]
fn web_refuses_an_auth_endpoint_off_the_page_origin() {
    for key in ["session", "signIn", "signOut"] {
        for url in [
            "https://elsewhere.example/auth/session",
            "//elsewhere.example/auth/session",
            "javascript:alert(1)",
            "data:text/html,signed-in",
            "/auth/../session",
            "/auth/%2e%2e/session",
            "auth/session",
            "/auth/session#signed-in",
        ] {
            for page in publish(COOKIE_SOURCE, &with_web(key, url)) {
                let findings = page.unwrap_err();
                assert!(
                    findings
                        .iter()
                        .any(|d| d.message.contains(&format!("/auth/web/{key}"))
                            || d.message.contains(&format!("auth.web.{key}"))),
                    "{key} {url}: {findings:?}"
                );
            }
        }
    }
}

/// A cookie-session page reads no secret: a `{secret:…}` header is refused, since the
/// browser sends the session cookie itself.
#[test]
fn web_refuses_a_secret_header_in_a_cookie_session_app() {
    let source = COOKIE_SOURCE.replace(
        "  url \"http://127.0.0.1:8787/api/me\"\n",
        "  url \"http://127.0.0.1:8787/api/me\"\n  header \"Authorization\" \"Bearer {secret:auth.access_token}\"\n",
    );
    assert_ne!(source, COOKIE_SOURCE);
    for page in publish(&source, COOKIE_MANIFEST) {
        let findings = page.unwrap_err();
        assert!(
            findings
                .iter()
                .any(|d| d.message.contains("source secret header")
                    && d.message.contains("auth.web")
                    && d.message.contains("same-origin")),
            "{findings:?}"
        );
    }
}

const ROUTED: &str = include_str!("auth-cookie/routed.contract");

#[test]
fn routed_sign_in_uses_the_document_account_runtime() {
    refuses_account(ROUTED, WEB_MANIFEST, "exactAccount");
    for source in [
        ROUTED,
        &format!("routes nav:\n  home \"/\" render=build\n{ACCOUNT}"),
    ] {
        for page in publish(source, COOKIE_MANIFEST) {
            let page = page.unwrap();
            assert_eq!(page.matches("r.exactAccount=Object.freeze(").count(), 1);
            assert!(page.contains("credentials:'same-origin'"));
            assert!(!page.contains("credentials:'omit'"));
            assert!(!page.contains("exactLaunchScript"));
            assert!(page.contains("options.cache='no-store'"));
        }
    }
}

#[test]
fn routed_sign_in_requires_a_whole_document_without_kept_answers() {
    let temp = tempfile::tempdir().unwrap();
    let app = temp.path();
    std::fs::write(app.join("app.json"), COOKIE_MANIFEST).unwrap();
    std::fs::write(app.join("app.contract"), ROUTED).unwrap();
    let mut options = Build {
        app: app.into(),
        out: app.join("site"),
        development: false,
        fragment: None,
    };
    let embedded = exact_static_web::build_embed(&options, &Default::default());
    options.fragment = Some("part".into());
    let fragment = build(&options);
    // A large route arm selects the release publisher's split templates.
    let split = r#"routes nav:
  home "/" render=build
  profile "/profile" render=build
type Account = { state: string }
component App:
  resource account = exactAccount() as shape Account
  action follow(url: string):
    nav = go(nav, url)
  view:
    column navigationKey=`${top(nav).id}` navigate=follow:
      text account.state
      link href="/profile":
        text "Open"
      if top(nav).name == "home":
        text "Long"
      if top(nav).name == "profile":
        text "Details"
"#
    .replace("Long", &"x".repeat(1250));
    std::fs::write(app.join("app.contract"), split).unwrap();
    options.fragment = None;
    for (result, reason) in [
        (embedded, "embedding"),
        (fragment, "fragment"),
        (build(&options), "split regions"),
    ] {
        assert!(
            result.findings.iter().any(|d| d.message.contains(reason)),
            "{:?}",
            result.findings
        );
        assert!(!options.out.exists());
    }
    let kept = ROUTED.replace(
        "greeting() as shape Profile",
        "greeting() as shape Profile keep",
    );
    let persisted = ROUTED.replace("state draft = \"\"", "state draft = \"\" persist");
    for (source, reason) in [(kept, "keep"), (persisted, "persist")] {
        for page in publish(&source, COOKIE_MANIFEST) {
            let findings = page.err().expect("a private value can outlive this login");
            assert!(
                findings.iter().any(|d| d.message.contains(reason)),
                "{findings:?}"
            );
        }
    }
}

/// A page that only reads who is signed in, with no send, still carries the account runtime:
/// the session read past every cache, the cross-tab fence and the partition handle. A page
/// that only signs out carries it too, and asks the session itself.
#[test]
fn a_page_reading_or_only_signing_out_carries_the_account_runtime() {
    let reading = "type Account = {\n  state: string,\n  subject: string,\n  error: string,\n}\ncomponent App:\n  resource account = exactAccount() as shape Account\n  view:\n    text account.state\n";
    let leaving = "type AuthOutcome = {\n  ok: bool,\n  code: string,\n  message: string,\n  retryable: bool,\n}\ncomponent App:\n  mutation signOutAttempt as shape AuthOutcome\n  action signOut:\n    send signOutAttempt = exactSignOut()\n  view:\n    button \"Sign out\" press=signOut\n";
    // Large release pages omit the unused resource delivery code.
    let routed = format!(
        "routes nav:\n  home \"/\" render=build\n{}{}",
        leaving.replace("    button", "    column:\n      button"),
        "      text \"Row\"\n".repeat(48),
    );
    for (source, rows) in [
        (reading, "accountRows=[0]"),
        (leaving, "accountRows=[]"),
        (routed.as_str(), "accountRows=[]"),
    ] {
        for page in publish(source, COOKIE_MANIFEST) {
            let page = page.unwrap();
            for text in [
                rows,
                "redirect:'error',credentials:'same-origin'",
                "accountChannel.onmessage=e=>accountHeard(e.data);",
                "r.exactAccount=Object.freeze(",
                "const result=accountReceive(entry,reply,apply);",
            ] {
                assert_eq!(page.matches(text).count(), 1, "{text}");
            }
            assert!(page.contains("cache:'no-store'"));
        }
    }
}

/// A snapshot publication settles its requests at build and publishes the page without the
/// live runtime. A page with web sign-in is refused there too, so no account value is baked
/// into a page that lacks the account runtime and its fence.
#[test]
fn web_refuses_account_sign_in_in_a_snapshot_publication() {
    // The build runner asks the session again after its answer and a snapshot answers a URL
    // once, so the read is gated off and settles without a request.
    let reading = "routes nav:\n  home \"/\" render=build\ntype Account = {\n  state: string,\n  subject: string,\n  error: string,\n}\ncomponent App:\n  state ask = false\n  resource account = exactAccount() when ask as shape Account else empty(state=\"\", subject=\"\", error=\"\")\n  view:\n    text \"Hello\"\n";
    let mut manifest: serde_json::Value = serde_json::from_str(COOKIE_MANIFEST).unwrap();
    manifest["web"] = serde_json::json!({"url_states": ["/"], "snapshots": {}});
    for page in publish(reading, &manifest.to_string()) {
        let findings = page.unwrap_err();
        assert!(
            findings.iter().any(|d| d.message.contains("snapshot")),
            "{findings:?}"
        );
    }
}

#[test]
fn cookie_account_replies_keep_the_raw_record_with_retained_numeric_rows() {
    let text = r#"text profile.subject testId="profile""#;
    assert_eq!(COOKIE_SOURCE.matches(text).count(), 1);
    let source = COOKIE_SOURCE.replacen(
        text,
        r#"text (match parseNumber(profile.subject) { case some(number) => number.toString(), case none => "" }) testId="profile""#,
        1,
    );
    for page in publish(&source, COOKIE_MANIFEST) {
        let page = page.unwrap();
        for hook in [
            "return {value:$retain(row.value,row.decode(parsed)),raw:parsed};",
            "accountConfirm(request,answer.raw",
            "accountContinue(answer.raw)",
            "redirect:'error',credentials:'same-origin'",
        ] {
            assert_eq!(page.matches(hook).count(), 1, "{hook}");
        }
    }
}

/// `source` with a declared `Exact-Login` header, `source` with an event stream's handler,
/// and the manifest that declares that stream.
fn unconfirmed(source: &str) -> (String, String, String) {
    let mut streams: serde_json::Value = serde_json::from_str(COOKIE_MANIFEST).unwrap();
    streams["event_streams"] = serde_json::json!({"hello":{"on_event":"record"}});
    let reserved = source.replace(
        "source greeting() -> Profile:",
        "source greeting() -> Profile:\n  header \"eXaCt-LoGiN\" \"none\"",
    );
    let callbacks = source.replace(
        "component Notebook:",
        "component Notebook:\n  action record:\n    refresh hello",
    );
    assert!(reserved != source && callbacks != source);
    (reserved, callbacks, streams.to_string())
}

/// A cookie session binds every request to the login generation (LLP 1172.009 E5): the build
/// refuses a source that sets the reserved header itself and a transport whose answers cannot
/// confirm it. Contract has no source form for the other transports that carry no header.
#[test]
fn cookie_sessions_require_a_source_that_can_confirm_the_login() {
    for source in [ROUTED, COOKIE_SOURCE] {
        for transport in ["EventSource", "WebSocket", "beacon", "navigation"] {
            let input = source.replace(
                "source greeting() -> Profile:",
                &format!("source greeting() -> Profile:\n  {transport} \"/events\""),
            );
            for page in publish(&input, COOKIE_MANIFEST) {
                let findings = page.expect_err("unsupported source transport");
                assert!(
                    findings.iter().any(|d| d.message.contains(transport)),
                    "{findings:?}"
                );
            }
        }
        let (reserved, callbacks, streams) = unconfirmed(source);
        for (input, manifest, reason) in [
            (reserved, COOKIE_MANIFEST.to_owned(), "reserved"),
            (callbacks, streams, "event_streams"),
        ] {
            for result in publish(&input, &manifest) {
                let findings = result.err().expect("unconfirmed source admitted");
                assert!(
                    findings
                        .iter()
                        .any(|d| d.message.contains("Exact-Login") && d.message.contains(reason)),
                    "{findings:?}"
                );
            }
        }
    }
}
