use super::{command_refusal, emit, uses_open_url};
use exact_core_plan::{AdmissionHost, HOST_COMMANDS};

fn compile(call: &str) -> exact_plan::Plan {
    contract::compile(&format!(
        "component App:\n  action go:\n    {call}\n  view:\n    column:\n      text \"Status\" id=\"status\"\n      button press=go:\n        text \"Open\"\n"
    ))
    .unwrap()
}

fn uikit_mask(plan: &exact_plan::Plan) -> u32 {
    let product = exact_core_link::emit_uikit(plan, false, false, true, false).unwrap();
    let mask = product.split_once("property_mask: ").unwrap().1;
    mask.split(',').next().unwrap().parse().unwrap()
}

#[test]
fn apple_hosts_admit_a_url_open_that_waits_for_no_reply() {
    let open = compile("openURL(\"https://example.com/\")");
    let reply = compile("openURL(\"https://example.com/\", \"status\")");
    let hello = contract::compile_path(&crate::root().join("apps/hello/app.contract")).unwrap();
    let missing = |host: AdmissionHost, plan: &exact_plan::Plan| {
        let admission = exact_core_link::DYNAMIC.admit_on(host, plan, |_, _| {});
        admission.unwrap().missing
    };
    for host in [
        AdmissionHost::UIKit,
        AdmissionHost::AppKit,
        AdmissionHost::AndroidCanvas,
    ] {
        assert!(!missing(host, &open).contains_key("command.openURL"));
        let refused = missing(host, &reply);
        assert!(refused.contains_key("command.openURL.reply"), "{refused:?}");
        assert!(!refused.contains_key("command.openURL"), "{refused:?}");
    }
    let error = exact_core_link::admit_ios(&reply, false).unwrap_err();
    assert!(error.contains("command.openURL.reply"), "{error}");
    for plan in [&open, &reply] {
        assert!(missing(AdmissionHost::Portable, plan).contains_key("command.openURL"));
        let terminal =
            exact_core_link::terminal().admit_on(AdmissionHost::Portable, plan, |_, _| {});
        let gaps = terminal.unwrap().missing;
        assert!(
            !gaps.keys().any(|key| key.starts_with("command.openURL")),
            "{gaps:?}"
        );
    }
    exact_core_link::admit_ios(&open, false).unwrap();
    assert_ne!(uikit_mask(&open) & HOST_COMMANDS, 0);
    assert_eq!(uikit_mask(&hello) & HOST_COMMANDS, 0);
    let product = exact_core_link::emit_appkit(&open, false, false, true, false).unwrap();
    let mask = product.split_once("property_mask: ").unwrap().1;
    let mask: u32 = mask.split(',').next().unwrap().parse().unwrap();
    assert_ne!(mask & HOST_COMMANDS, 0);
    assert!(
        exact_core_link::emit_appkit(&reply, false, false, true, false)
            .unwrap_err()
            .contains("command.openURL.reply")
    );
}

#[test]
fn only_a_plan_that_opens_a_url_links_its_hook_and_the_command_drain() {
    let open = compile("openURL(\"exact3:///\")");
    let reply = compile("openURL(\"exact3:///\", \"status\")");
    let hello = contract::compile_path(&crate::root().join("apps/hello/app.contract")).unwrap();
    assert!(uses_open_url(&open));
    assert!(!uses_open_url(&reply) && !uses_open_url(&hello));
    for (plan, selected) in [(&open, true), (&hello, false)] {
        let (mut header, mut registry, mut sources) = (String::new(), String::new(), Vec::new());
        let open_url = uses_open_url(plan);
        emit(
            None,
            super::Commands {
                open_url,
                ..Default::default()
            },
            &mut sources,
            &mut header,
            &mut registry,
        );
        let linked = |name| sources.iter().any(|path| path.ends_with(name));
        assert_eq!(linked("OpenURL.swift"), selected);
        assert_eq!(linked("FieldCommands.swift"), selected);
        assert_eq!(
            header.contains("exact_session_take_host_commands"),
            selected
        );
        assert_eq!(
            registry.contains("exact_session_acknowledge_host_commands"),
            selected
        );
    }
}

#[test]
fn every_ios_check_refuses_the_reply_form_and_opens_outside_the_captured_session() {
    let open = compile("openURL(\"https://example.com/\")");
    let reply = compile("openURL(\"https://example.com/\", \"status\")");
    let share = compile("share(text=\"Hi\")");
    let key = |plan, canvas, origin| command_refusal(plan, canvas, origin).map(|(key, _)| key);
    for (canvas, origin) in [(false, false), (true, false), (false, true)] {
        assert_eq!(key(&reply, canvas, origin), Some("command.openURL.reply"));
    }
    assert_eq!(key(&open, false, false), None);
    assert_eq!(key(&share, false, false), None);
    for (canvas, origin) in [(true, false), (false, true)] {
        assert_eq!(key(&open, canvas, origin), Some("command.openURL"));
        assert_eq!(key(&share, canvas, origin), Some("command.share"));
    }

    // The resident preflight stamps a cached host, which never links a reply.
    let app = crate::root().join(format!("target/resident-open-url-{}", std::process::id()));
    std::fs::create_dir_all(&app).unwrap();
    std::fs::copy(
        crate::root().join("apps/hello/app.json"),
        app.join("app.json"),
    )
    .unwrap();
    let mut errors = Vec::new();
    for call in [
        "openURL(\"exact3:///\")",
        "openURL(\"exact3:///\", \"status\")",
    ] {
        let source = format!(
            "component App:\n  action go:\n    {call}\n  view:\n    column:\n      text \"Status\" id=\"status\"\n      button press=go:\n        text \"Open\"\n"
        );
        std::fs::write(app.join("app.contract"), source).unwrap();
        errors.push(super::super::resident::Resident::preflight("open-url", &app).err());
    }
    std::fs::remove_dir_all(app).unwrap();
    assert!(errors[0].is_none(), "{:?}", errors[0]);
    let error = errors[1].as_ref().unwrap().to_string();
    assert!(error.contains("call openURL(url)"), "{error}");
}
