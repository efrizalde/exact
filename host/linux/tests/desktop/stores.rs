use super::*;
use crate::{
    answer::{Mail, Mailbox},
    Answer, Calls,
};
use exact_plan::Value::{self, Bool, Number, Record};
use std::sync::{mpsc, Arc};
use std::time::Duration;

fn calls() -> (
    Arc<Mailbox>,
    impl Fn(&mut dyn Calls, &str, Vec<Value>) -> Result<Value, String>,
) {
    let mail = Arc::new(Mailbox::default());
    let (send, recv) = mpsc::channel();
    mail.wake_with(Box::new(move || {
        let _ = send.send(());
    }));
    let inbox = mail.clone();
    (mail, move |store, name, args| {
        store.call(name, &args, Answer::to(1, inbox.clone()));
        recv.recv_timeout(Duration::from_secs(5)).unwrap();
        let Mail::Called(1, result) = inbox.take().pop().unwrap() else {
            panic!()
        };
        result
            .map(|bytes| Value::from_bytes(&bytes).unwrap())
            .map_err(|e| e.message)
    })
}

fn draft(title: &str) -> Value {
    Value::record(vec![
        Number(0.),
        Number(0.),
        title.into(),
        "body".into(),
        "work".into(),
        "notes".into(),
        Bool(false),
        Bool(false),
    ])
}

#[test]
fn seeded_windows_keep_their_own_drafts_and_never_retry_conflicts() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../apps/fieldbook");
    let plan = contract::compile_path(&root.join("app.contract")).unwrap();
    let binding = api::documents::read(&root, &plan).unwrap().unwrap();
    let module = exact_js_ibex_compile::compile_module(
        "app.ts",
        include_str!("../../../../apps/fieldbook/writing.ts"),
    )
    .unwrap()
    .bytes;
    let library = tempfile::tempdir().unwrap();
    let window = || {
        open(
            library.path().into(),
            plan.clone(),
            module.clone(),
            binding.clone(),
        )
        .unwrap()
    };
    let (mail, ask) = calls();
    let mut left = window();
    let mut right = window();
    let Record(stats) = ask(&mut left, "writingStats", vec!["two words".into()]).unwrap() else {
        panic!()
    };
    assert_eq!(stats[0], Number(2.));
    let version = ask(&mut right, "libraryVersion", vec![]).unwrap();
    let Record(saved) = ask(&mut left, "saveNote", vec![draft("Weekly")]).unwrap() else {
        panic!()
    };
    assert_ne!(ask(&mut right, "libraryVersion", vec![]).unwrap(), version);
    let page = |who: &mut dyn Calls, q: &str| {
        let Record(p) = ask(
            who,
            "listNotes",
            vec!["all".into(), q.into(), Number(0.), saved[0].clone()],
        )
        .unwrap() else {
            panic!()
        };
        p
    };
    let note = page(&mut right, "")[1].clone();
    let Record(current) = ask(&mut left, "saveNote", vec![note.clone()]).unwrap() else {
        panic!()
    };
    let conflict = ask(&mut right, "saveNote", vec![note]).unwrap_err();
    assert!(conflict.contains("changed"), "{conflict}");
    ask(&mut left, "checkpointDraft", vec![draft("Discard")]).unwrap();
    ask(&mut left, "discardDraft", vec![]).unwrap();
    ask(&mut right, "checkpointDraft", vec![draft("Private")]).unwrap();
    assert_eq!(page(&mut window(), "Private")[2], Number(0.));
    ask(&mut left, "removeNote", current.to_vec()).unwrap();
    assert_eq!(page(&mut right, "")[2], Number(0.));
    left.call("checkpointDraft", &[draft("Last")], Answer::to(2, mail));
    drop(left);
    drop(right);
    let (_, ask) = calls();
    let mut reopened = window();
    let Record(page) = ask(
        &mut reopened,
        "listNotes",
        vec!["all".into(), "".into(), Number(0.), Number(0.)],
    )
    .unwrap() else {
        panic!()
    };
    assert_eq!(page[2], Number(2.));
    assert!(format!("{page:?}").contains("Recovered · Last"));
    assert!(format!("{page:?}").contains("Recovered · Private"));
}

#[test]
fn seeded_development_libraries_follow_project_identity() {
    let projects = tempfile::tempdir().unwrap();
    let data = projects.path().join("data");
    let library = |path| development(data.clone(), &projects.path().join(path)).unwrap();
    for name in ["original", "copy"] {
        std::fs::create_dir(projects.path().join(name)).unwrap();
    }
    std::os::unix::fs::symlink("original", projects.path().join("alias")).unwrap();
    assert_eq!(library("original"), library("alias"));
    assert_ne!(library("original"), library("copy"));
    assert!(!data.exists());
}

mod tally {
    include!("tally.rs");
}

#[test]
fn seeded_another_store_uses_the_same_document_worker() {
    use api::documents::{resolve, Adapter};
    const SOURCE: &[u8] = include_bytes!("tally.rs");
    const TALLY: Adapter = Adapter {
        name: "tally",
        version: 2,
        digest: "e5aa94d79ef838d70b16337ddb8e188541b098edc580092bbff54b6fec5427a4",
        schema: "020efe836964af63f7d2eea2011bdb4338ac97fb01af5da702eb9cb52337c62e",
        sources: &["visitCount"],
    };
    let table = [TALLY];
    let selected = serde_json::json!({"host":{"linux":{"store":{
        "adapter":"tally","version":2,"sources":["visitCount"]
    }}}});
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(root.join("store.rs"), SOURCE).unwrap();
    let plan = contract::compile(
        r#"component Counter:
  resource visits = visitCount() as shape number
  resource letters = countLetters("a") as shape number
  view:
    text `${visits} ${letters}`
"#,
    )
    .unwrap();
    let binding = resolve(root, &plan, &selected, &table).unwrap().unwrap();
    let build = |s: &str| {
        exact_js_ibex_compile::compile_module("app.ts", s)
            .unwrap()
            .bytes
    };
    let module = build("export function countLetters(s: string): number { return s.length }");
    let verify = |bytes: &[u8]| {
        api::script::IbexAppCarrier::verify_partition(&plan, bytes, &binding.sources)
    };
    verify(&module).unwrap();
    assert!(verify(&build("export function visitCount(): number { return 4 }")).is_err());
    let (_, ask) = calls();
    let linked = [Linked {
        spec: TALLY,
        mount: |path| {
            let mut store = tally::Store::open(path)?;
            Ok(Box::new(move |name, args| store.call(name, args)))
        },
    }];
    let init = || {
        open_linked(
            root.to_owned(),
            plan.clone(),
            module.clone(),
            binding.clone(),
            &linked,
        )
        .unwrap()
    };
    let mut one = init();
    assert_eq!(ask(&mut one, "visitCount", vec![]).unwrap(), Number(1.));
    assert_eq!(
        ask(&mut one, "countLetters", vec!["abc".into()]).unwrap(),
        Number(3.)
    );
    drop(one);
    assert_eq!(ask(&mut init(), "visitCount", vec![]).unwrap(), Number(2.));
    assert!(binding.validate(&plan).is_err());
    std::fs::write(root.join("store.rs"), "different").unwrap();
    assert!(resolve(root, &plan, &selected, &table).is_err());
}
