#[path = "support/pages.rs"]
mod pages;

use exact_engine_api::{Engine, Reply, Verdict};
use pages::{boot, journey, offline, present, press};

#[test]
fn only_demand_advances_the_live_chain() {
    journey();
}

#[test]
fn window_changes_restart_only_the_feed_that_reads_the_changed_field() {
    let plan = contract::compile(
        r#"
type Window = { hasFocus: bool }
type History = { restores: number }
source load(group: string, after: string) -> string:
  url "https://requests.example/{group}/{after}"
component App:
  resource window = exactPage() as shape Window
  resource history = exactPage() as shape History
  resource stable = load(history.restores == 0 ? "all" : "restored", cursor ?? "first")
    pages cursor: string
    next p => some(p)
    limit 3
  resource local = load(window.hasFocus ? "active" : "inactive", cursor ?? "first")
    pages cursor: string
    next p => some(p)
    limit 3
  action advance:
    more stable
    more local
  view:
    button "More" press=advance testId="more"
"#,
    )
    .unwrap();
    let plan = exact_plan::Plan::decode(&plan.encode()).unwrap();
    let links = exact_core_link::emit(&plan).unwrap();
    assert!(links.contains(".with_page()") && links.contains(".with_pages()"));
    let mut engine = exact_core_engine::CoreEngine::new(plan, 1, pages::host()).unwrap();
    engine.open("/").unwrap();
    present(&mut engine);
    let reply = |cursor: &str| Reply::Response {
        status: 200,
        headers: vec![],
        body: serde_json::to_vec(cursor).unwrap(),
    };
    let heads = engine.take_work();
    assert_eq!(heads.len(), 2);
    for head in heads {
        assert_eq!(
            engine.deliver(&head.capability, reply("next")),
            Verdict::Accepted
        );
        present(&mut engine);
    }
    press(&mut engine, "more");
    let tails = engine.take_work();
    assert_eq!(tails.len(), 2);
    let stable = tails.iter().find(|w| w.url.ends_with("/all/next")).unwrap();
    let local = tails
        .iter()
        .find(|w| w.url.ends_with("/active/next"))
        .unwrap();
    assert_eq!(engine.set_window_focus(false), Verdict::Accepted);
    assert_eq!(engine.take_cancelled(), [local.capability.ticket()]);
    let restarted = engine.take_work();
    assert_eq!(restarted.len(), 1);
    assert!(restarted[0].url.ends_with("/inactive/first"));
    assert_eq!(
        engine.deliver(&local.capability, reply("late")),
        Verdict::Cancelled
    );
    assert_eq!(
        engine.deliver(&stable.capability, reply("last")),
        Verdict::Accepted
    );
    present(&mut engine);
    press(&mut engine, "more");
    let next = engine.take_work();
    assert_eq!(next.len(), 1);
    assert!(next[0].url.ends_with("/all/last"));

    assert_eq!(engine.set_window_page(false, false, 1), Verdict::Accepted);
    assert_eq!(engine.take_cancelled(), [next[0].capability.ticket()]);
    let restored = engine.take_work();
    assert_eq!(restored.len(), 1);
    assert!(restored[0].url.ends_with("/restored/first"));
    assert_eq!(engine.set_window_page(false, false, 1), Verdict::Accepted);
    assert!(engine.take_work().is_empty());
    assert!(engine.take_cancelled().is_empty());
}

#[test]
fn a_signed_zero_input_can_change_the_request() {
    let mut engine = boot(pages::SIGNED_ZERO);
    let first = engine.take_work().pop().unwrap();
    assert!(first.url.ends_with("/pos/first"));
    present(&mut engine);
    press(&mut engine, "flip");
    assert_eq!(engine.take_cancelled(), [first.capability.ticket()]);
    let next = engine.take_work().pop().unwrap();
    assert!(next.url.ends_with("/neg/first"));
}

#[test]
fn an_account_enabled_host_links_page_requests() {
    let plan = contract::compile(pages::APP).unwrap();
    let mut engine =
        exact_core_engine::CoreEngine::new_with_accounts(plan, 1, pages::host()).unwrap();
    engine.open("/").unwrap();
    assert_eq!(engine.take_work().len(), 1);
}

#[test]
fn retry_on_a_single_answer_only_repeats_a_failed_request() {
    let mut engine = boot(
        r#"
source one() -> number:
  url "https://requests.example/one"
component App:
  resource single = one()
  action again:
    retry single
  view:
    column:
      text `${pending(single)} ${failed(single)} ${single}`
      button "Retry" press=again testId="again"
"#,
    );
    assert!(present(&mut engine));
    let work = engine.take_work();
    assert_eq!(work.len(), 1);
    press(&mut engine, "again");
    assert!(!present(&mut engine));
    assert!(engine.take_work().is_empty());
    assert_eq!(
        engine.deliver(&work[0].capability, offline()),
        Verdict::Accepted
    );
    assert!(present(&mut engine));
    press(&mut engine, "again");
    assert!(present(&mut engine));
    let retry = engine.take_work();
    assert_eq!(retry.len(), 1);
    assert!(retry[0].forced);
    assert_ne!(work[0].capability.ticket(), retry[0].capability.ticket());
    let ok = Reply::Response {
        status: 200,
        headers: vec![],
        body: b"1".to_vec(),
    };
    assert_eq!(engine.deliver(&retry[0].capability, ok), Verdict::Accepted);
    assert!(present(&mut engine));
    press(&mut engine, "again");
    assert!(!present(&mut engine));
    assert!(engine.take_work().is_empty());
}

#[test]
fn an_app_page_is_never_journaled_as_a_replacement_for_the_chain() {
    use exact_engine_api::Calls;
    use exact_plan::Value;

    let mut engine = boot(
        r#"
type Page = { token: string? }
component App:
  resource feed = fetch(cursor) pages cursor: string next p => p.token limit 3 as shape Page
  action advance:
    more feed
  view:
    column:
      text `${feed.length} ${failedMore(feed)}`
      button "More" press=advance testId="more"
"#,
    );
    assert!(present(&mut engine));
    for attempt in 0..2 {
        if attempt != 0 {
            press(&mut engine, "more");
        }
        let [call] = engine.take_calls().try_into().ok().expect("one call");
        assert!(engine.accepts_reply(&call.capability));
        let page = Value::record(vec![Value::some(Value::str("same"))]);
        assert_eq!(
            engine.deliver(&call.capability, Reply::Called(Ok(page.to_bytes()))),
            Verdict::Accepted
        );
        assert!(!engine.accepts_reply(&call.capability));
        assert!(present(&mut engine));
    }
    assert!(engine
        .turns(0)
        .iter()
        .flat_map(|turn| &turn.writes)
        .all(|write| write.slot != "feed"));
}

#[test]
fn page_share_support_survives_a_focus_change() {
    use exact_plan::Value;
    let mut engine = boot(
        r#"
type PageFacts = { canShare: bool, canShareFiles: bool, hasFocus: bool }
component App:
  resource page = exactPage() as shape PageFacts
  view:
    text (page.canShare ? "Ready" : "Unavailable")
"#,
    );
    present(&mut engine);
    for focused in [true, false, true] {
        assert_eq!(engine.set_window_focus(focused), Verdict::Accepted);
        present(&mut engine);
        let Some(Value::Record(page)) = engine.resource_by_name("page") else {
            panic!("missing page facts");
        };
        let available = cfg!(any(exact_host_appkit, target_os = "ios"));
        assert_eq!(page[0], Value::Bool(available));
        assert_eq!(page[1], Value::Bool(false));
        assert_eq!(page[2], Value::Bool(focused));
    }
}

#[cfg(any(exact_host_appkit, target_os = "ios"))]
#[test]
fn a_button_enabled_by_can_share_delivers_one_request() {
    use exact_core_engine::HostCommand;
    let mut engine = boot(
        r#"
type PageFacts = { canShare: bool }
component App:
  resource page = exactPage() as shape PageFacts
  action send:
    share(title="Example", url="https://example.com/")
  view:
    button "Share" disabled=!page.canShare press=send testId="send"
"#,
    );
    present(&mut engine);
    press(&mut engine, "send");
    present(&mut engine);
    let commands = engine.take_host_commands();
    assert!(matches!(&commands[..], [HostCommand::Share(Some(request))]
        if request.url.as_deref() == Some("https://example.com/")));
}
