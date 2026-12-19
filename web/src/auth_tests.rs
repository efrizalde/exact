//! The account sources a web build answers from `auth.web` (LLP 1172.009 E5).

const SOURCE: &str = include_str!("../tests/auth-cookie/app.contract");
const MANIFEST: &str = include_str!("../tests/auth-cookie/app.json");

fn compiled(manifest: &str) -> (tempfile::TempDir, exact_plan::Plan) {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("app.contract"), SOURCE).unwrap();
    std::fs::write(temp.path().join("app.json"), manifest).unwrap();
    let entry = temp.path().join("app.contract");
    let (plan, _) = contract::compile_path_mapped_with_omissions(&entry, false).unwrap();
    (temp, plan)
}

/// Each account source becomes a request to its `auth.web` path on the page's own origin; a
/// sign-in and a sign-out carry the header a cross-site form cannot send.
#[test]
fn lower_answers_each_account_source_from_auth_web() {
    let manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    let (_temp, mut plan) = compiled(MANIFEST);
    let before = plan.fetches.len();
    super::lower(&mut plan, &manifest);
    assert_eq!(plan.fetches.len(), before + 3);
    let row = |name| {
        let f = plan.fetch_named(name).unwrap();
        let headers: Vec<_> = plan.fetch_parts(f.headers).collect();
        (plan.str(f.method), plan.str(f.url), headers)
    };
    assert_eq!(row("exactAccount"), ("GET", "/auth/session", vec![]));
    assert_eq!(
        row("exactSignIn"),
        (
            "POST",
            "/auth/sign-in",
            vec![("X-Exact-Account", "exactSignIn")]
        )
    );
    assert_eq!(
        row("exactSignOut"),
        (
            "POST",
            "/auth/sign-out",
            vec![("X-Exact-Account", "exactSignOut")]
        )
    );
    // Lowered twice, the plan keeps one row per source.
    let once = plan.clone();
    super::lower(&mut plan, &manifest);
    assert_eq!(plan, once);
}

/// A manifest without `auth.web`, or a plan that names no account source, is left as it was.
#[test]
fn lower_leaves_other_plans_and_manifests_unchanged() {
    let mut native: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    native["auth"].as_object_mut().unwrap().remove("web");
    let (_temp, mut plan) = compiled(MANIFEST);
    let before = plan.clone();
    super::lower(&mut plan, &native);
    assert_eq!(plan, before);
    let mut plain = contract::compile("component App\n  view\n    text \"Hello\"\n").unwrap();
    let before = plain.clone();
    super::lower(&mut plain, &serde_json::from_str(MANIFEST).unwrap());
    assert_eq!(plain, before);
}

#[test]
fn page_fence_drops_the_previous_login_even_when_the_query_stays_the_same() {
    let auth = include_str!("auth.js");
    assert_eq!(super::account_script(false).unwrap(), auth);
    let auth = super::account_script(true)
        .unwrap()
        .replace("/*account.rows*/[]", "[0]")
        .replace("/*account.scoped*/[]", "[1,2]");
    let transaction = crate::mutation::full_transaction();
    let release = &transaction[transaction.find("function release(").unwrap()
        ..transaction.find("function schedule(").unwrap()];
    let setup = r#"
const r={},BroadcastChannel=class{},addEventListener=()=>{},read=()=>[],restore=()=>{};
const navigator={locks:{request:()=>new Promise(()=>{})}};
const book=new Map(),cancelled=[],forced=new Set(),mutations=[];
const feed=pages({pageLimit:3,gate:()=>true,query:()=>[],request:c=>c,next:v=>v[1]});
const resources=[{gate:()=>true,decode:v=>v},feed,{gate:()=>true,value:'blank',members:[3],initial:()=>'blank'},{value:'old'}];
"#;
    let check = r#"
if(feed.views.size)throw Error('eager account read');
accountSeen({state:'signed-in',subject:'first'},'one');
pageGate(feed,1);
pageAnswer(feed,feed.active,{value:['old','cursor']});
pageDemand(1,'more');
pageGate(feed,1);
const stale=feed.active,capability={ticket:4},controller=new AbortController();
book.set(capability,Object.assign(stale,{capability,controller,status:'Pending'}));
resources[2].value='old';
accountSeen({state:'signed-in',subject:'second'},'two');
if(feed.count||feed.current||feed.cursor!==null||feed.pendingMore||feed.views.size||feed.committed||resources[2].value!=='blank'||resources[3].value!=='blank')throw Error('retained login');
release();
if(!controller.signal.aborted||stale.status!=='Cancelled'||!equal(cancelled,[4]))throw Error('retained request');
pageGate(feed,1);
if(!feed.pending||feed.active.page!==0||feed.active.generation<=stale.generation||!feed.active.forced)throw Error('new head');
pageAnswer(feed,stale,{value:['late',null]});
if(feed.count||!feed.pending)throw Error('stale tail');
pageAnswer(feed,feed.active,{value:['new','cursor']});
accountFence();
pageGate(feed,1);
if(feed.count||feed.active||feed.enabled||feed.current||feed.hasMore||feed.cursor!==null)throw Error('signed out');
"#;
    let pages = crate::resource::sources::page_helpers(false);
    let equal = crate::derive::equality();
    let output = std::process::Command::new("bun")
        .args([
            "-e",
            &format!("{equal}{pages}{release}{setup}{auth}{check}"),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn the_raw_reply_field_has_one_template_location() {
    let manifest = serde_json::from_str(MANIFEST).unwrap();
    let (_temp, mut compiled) = compiled(MANIFEST);
    let template = include_str!("mutation.js");
    let plan = super::Plan::new(&compiled);
    let plain = super::reply_fields(&plan, template).unwrap();
    assert!(!plain.contains("raw:parsed"));

    super::lower(&mut compiled, &manifest);
    let plan = super::Plan::new(&compiled);
    let account = super::reply_fields(&plan, template).unwrap();
    assert_eq!(account.matches("raw:parsed").count(), 1);
    for invalid in [String::new(), super::RAW_REPLY.repeat(2)] {
        assert!(super::reply_fields(&plan, &template.replace(super::RAW_REPLY, &invalid)).is_err());
    }
}
