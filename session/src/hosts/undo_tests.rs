use super::*;
use exact_session_host::{lease::Holder, About, Applied, InPlaceStyle, ReplayHost, StyleChange};
use exact_session_web::Web;
use std::{fs, sync::atomic::AtomicBool};

const DESIGN: &str = "forma spacing\n\ntheme\n  space = 8px\n";
const SOURCE: &str = "component App\n  view\n    column padding=12 gap=\"space\" testId=\"pane\"\n      text \"First\"\n      text \"Second\"\n";

struct App(tempfile::TempDir);

impl App {
    fn new() -> Self {
        let app = Self(tempfile::tempdir().unwrap());
        let root = app.path();
        fs::create_dir(root.join("session")).unwrap();
        fs::write(root.join("app.contract"), SOURCE).unwrap();
        fs::write(root.join("app.forma"), DESIGN).unwrap();
        fs::write(
            root.join("app.json"),
            r#"{"name":"Spacing","app":{"id":"dev.exact.spacing","name":"Spacing"}}"#,
        )
        .unwrap();
        app
    }

    fn path(&self) -> &Path {
        self.0.path()
    }

    fn source(&self) -> String {
        fs::read_to_string(self.path().join("app.contract")).unwrap()
    }

    fn running(&self) -> Running {
        self.running_with(|web| Box::new(web))
    }

    fn running_with(
        &self,
        wrap: impl Fn(Web) -> Box<dyn InPlaceStyle> + Send + Sync + 'static,
    ) -> Running {
        self.running_at(self.path(), wrap)
    }

    fn running_at(
        &self,
        app: &Path,
        wrap: impl Fn(Web) -> Box<dyn InPlaceStyle> + Send + Sync + 'static,
    ) -> Running {
        let hosts = Hosts::default().carrier_with_in_place_style(
            "web",
            Arc::new(move |app, dir| Ok(wrap(Web::launch_at(app, dir)?))),
        );
        let mut running = Running::new(hosts, &self.path().join("session"), Some(app), None);
        running
            .record(
                "web",
                serde_json::to_value(Record::Open("/".into())).unwrap(),
            )
            .unwrap();
        running
    }
}

#[derive(Clone, Copy, Debug)]
enum Case {
    Repeated,
    Moved,
    Expectation,
    Journal,
    Order,
}

fn style(running: &mut Running, value: &str) -> String {
    let Said::Edited { edit, .. } = running
        .edit_style(
            "web",
            Some("pane".into()),
            "padding".into(),
            StyleChange::Set(value.into()),
            None,
            None,
        )
        .unwrap()
    else {
        panic!("the fixture must accept its source edit")
    };
    edit
}

fn token(running: &mut Running) -> String {
    let Said::Edited { edit, .. } = running
        .edit_token(
            "web",
            Record::SetToken {
                name: "space".into(),
                value: "24px".into(),
                range: None,
            },
            None,
        )
        .unwrap()
    else {
        panic!("the fixture must accept its design edit")
    };
    edit
}

fn undo(running: &mut Running, expect: Option<&str>) -> Said {
    running.undo("web", expect).unwrap()
}

fn refusal(answer: Said, want: &str) -> Result<(), String> {
    let id = match answer {
        Said::Host(reply) => {
            serde_json::from_value::<Answer>(reply)
                .unwrap()
                .result
                .unwrap_err()
                .id
        }
        Said::Edited { .. } => "accepted undo".into(),
        other => panic!("unexpected undo reply {other:?}"),
    };
    if id == want {
        Ok(())
    } else {
        Err(format!("expected {want}, got {id}"))
    }
}

fn check(case: Case, seeded: bool) -> Result<(), String> {
    let app = App::new();
    let mut running = app.running();
    let first = style(
        &mut running,
        if matches!(case, Case::Repeated) {
            "12"
        } else {
            "16"
        },
    );
    match case {
        Case::Repeated => {
            assert!(matches!(
                undo(&mut running, Some(&first)),
                Said::Edited { .. }
            ));
            let held = running.held.get_mut("web").unwrap();
            if seeded {
                held.edits.last_mut().unwrap().head = Some(0);
            }
            refusal(undo(&mut running, None), ids::SESSION_NOTHING_TO_UNDO.name)
        }
        Case::Moved => {
            let moved = app.source().replace("Second", "Saved outside the session");
            fs::write(app.path().join("app.contract"), &moved).unwrap();
            if seeded {
                // The carrier and saved digest both incorrectly treat the external save
                // as the after-image of the edit.
                let mut web =
                    Web::launch_at(app.path(), &app.path().join("session/changed")).unwrap();
                web.send(Record::Open("/".into())).result.unwrap();
                let held = running.held.get_mut("web").unwrap();
                held.host = Launched::InPlace(Box::new(web));
                let Some(UndoEdit::Splice(saved)) = &mut held.edits[0].source else {
                    panic!("a style edit has an inverse");
                };
                saved.splice.after_sha256 = contract::plan_digest(moved.as_bytes());
            }
            let answer = undo(&mut running, None);
            if app.source() != moved {
                return Err("undo overwrote a moved file".into());
            }
            refusal(answer, ids::SESSION_SOURCE_MOVED.name)
        }
        Case::Expectation => {
            let latest = style(&mut running, "24");
            let expect = (!seeded).then_some(first.as_str());
            let sent = running.sent;
            refusal(undo(&mut running, expect), ids::SESSION_EXPECTATION.name)?;
            assert_eq!(running.sent, sent, "a refusal does not wake host waits");
            assert!(matches!(
                undo(&mut running, Some(&latest)),
                Said::Edited { .. }
            ));
            Ok(())
        }
        Case::Journal => {
            let prior = running.held["web"].journal.len();
            let sent = running.sent;
            let Said::Edited { undid, host, .. } = undo(&mut running, Some(&first)) else {
                panic!("the journal fixture must accept the inverse")
            };
            assert_eq!(undid.as_deref(), Some(&*first));
            assert_eq!(running.sent, sent + 1, "an accepted undo wakes host waits");
            assert!(matches!(
                serde_json::from_value::<Answer>(host)
                    .unwrap()
                    .result
                    .unwrap(),
                Answered::StyleSet(Applied::Kept)
            ));
            if seeded {
                running.held.get_mut("web").unwrap().truncate_journal(prior);
            }
            let checkpoint = running.checkpoint("web");
            if checkpoint
                .split('.')
                .next()
                .unwrap()
                .parse::<usize>()
                .unwrap()
                != prior + 1
            {
                return Err("undo must advance the checkpoint once".into());
            }
            running.reopen("web", &checkpoint).unwrap();
            assert_eq!(app.source(), SOURCE);
            Ok(())
        }
        Case::Order => {
            let latest = token(&mut running);
            if seeded {
                running
                    .held
                    .get_mut("web")
                    .unwrap()
                    .edits
                    .last_mut()
                    .unwrap()
                    .head = Some(0);
            }
            let Said::Edited { undid, .. } = undo(&mut running, None) else {
                panic!("both files still hold their accepted edit")
            };
            if undid.as_deref() != Some(&*latest) {
                return Err("undo took back the wrong edit".into());
            }
            assert!(app.source().contains("padding=16"));
            Ok(())
        }
    }
}

#[test]
#[ignore = "undo journal seeds use the resident Chromium carrier"]
fn seeded_undo_journal_accepts_only_the_next_current_edit() {
    for (case, expected) in [
        (
            Case::Repeated,
            "expected session.nothing-to-undo, got accepted undo",
        ),
        (Case::Moved, "undo overwrote a moved file"),
        (
            Case::Expectation,
            "expected session.expectation, got accepted undo",
        ),
        (Case::Journal, "undo must advance the checkpoint once"),
        (Case::Order, "undo took back the wrong edit"),
    ] {
        assert_eq!(check(case, false), Ok(()), "{case:?}");
        assert_eq!(check(case, true).unwrap_err(), expected, "{case:?}");
        eprintln!("{case:?}: {expected}");
    }
}

enum Boundary {
    CrossInverse,
    SaveBeforeStage(PathBuf, Arc<AtomicBool>),
    SaveBeforeCommit(PathBuf),
    OutsideDesign { offered: bool },
}

struct EditBoundary {
    web: Web,
    boundary: Boundary,
}

impl Host for EditBoundary {
    fn about(&self) -> &About {
        self.web.about()
    }

    fn send(&mut self, record: Record) -> Answer {
        self.web.send(record)
    }
}

impl InPlaceStyle for EditBoundary {
    fn edit_holder(&self) -> &Holder {
        self.web.edit_holder()
    }

    fn send_style(&mut self, record: Record, source: CheckedStyle<'_>) -> Answer {
        self.web.send_style(record, source)
    }

    fn send_token(&mut self, record: Record, checked: CheckedToken<'_>) -> Answer {
        if let Boundary::OutsideDesign { offered } = &mut self.boundary {
            assert!((checked.claim)());
            (checked.stage)(DESIGN, &DESIGN.replace("8px", "24px")).unwrap();
            *offered = true;
            Answer {
                at: self.web.send(Record::Url).at,
                result: Ok(Answered::TokenSet(Applied::Kept)),
            }
        } else {
            self.web.send_token(record, checked)
        }
    }

    fn send_inverse(&mut self, record: Record, splice: &SourceSplice) -> Answer {
        let mut answer = self.web.send_inverse(record, splice);
        if let Boundary::SaveBeforeCommit(path) = &self.boundary {
            save_outside(path);
        }
        if matches!(self.boundary, Boundary::CrossInverse) {
            self.web.decide_edit(false).unwrap();
            answer.result = Ok(match answer.result.unwrap() {
                Answered::StyleSet(applied) => Answered::TokenSet(applied),
                Answered::TokenSet(applied) => Answered::StyleSet(applied),
                other => panic!("unexpected inverse reply {other:?}"),
            });
        }
        answer
    }

    fn ready(&mut self) -> Result<(), String> {
        self.web.ready()?;
        if let Boundary::SaveBeforeStage(path, armed) = &self.boundary {
            if armed.swap(false, Ordering::Relaxed) {
                save_outside(path);
            }
        }
        Ok(())
    }

    fn decide_edit(&mut self, accept: bool) -> Result<Option<Revisions>, String> {
        if let Boundary::OutsideDesign { offered } = &mut self.boundary {
            if std::mem::take(offered) {
                return Ok(None);
            }
        }
        self.web.decide_edit(accept)
    }

    fn position(&mut self, selection: bool) -> Result<Reopened, String> {
        self.web.position(selection)
    }

    fn replay_checkpoint(&mut self, replay: &mut ReplayHost<'_>) -> Result<(), String> {
        self.web.replay_checkpoint(replay)
    }

    fn replay_style_at(&mut self, record: Record, place: &Place) -> Answer {
        self.web.replay_style_at(record, place)
    }
}

#[test]
#[ignore = "uses the resident Chromium carrier"]
fn a_token_reply_cannot_accept_a_style_inverse() {
    crossed_inverse(false);
}

#[test]
#[ignore = "uses the resident Chromium carrier"]
fn a_style_reply_cannot_accept_a_token_inverse() {
    crossed_inverse(true);
}

fn crossed_inverse(token_edit: bool) {
    let app = App::new();
    let mut running = app.running_with(|web| {
        Box::new(EditBoundary {
            web,
            boundary: Boundary::CrossInverse,
        })
    });
    if token_edit {
        token(&mut running);
    } else {
        style(&mut running, "16");
    }
    let source = app.source();
    let design = fs::read(app.path().join("app.forma")).unwrap();
    let checkpoint = running.checkpoint("web");
    let journal = running.held["web"].journal.len();
    let sent = running.sent;
    let answer = running.undo("web", None);
    let case = if token_edit {
        "token inverse with style reply"
    } else {
        "style inverse with token reply"
    };
    assert_eq!(app.source(), source, "{case} changed source: {answer:?}");
    assert_eq!(
        fs::read(app.path().join("app.forma")).unwrap(),
        design,
        "{case} changed design: {answer:?}"
    );
    assert_eq!(
        running.held["web"].journal.len(),
        journal,
        "{case} changed journal"
    );
    assert_eq!(
        running.checkpoint("web"),
        checkpoint,
        "{case} changed checkpoint"
    );
    assert_eq!(running.sent, sent);
    let Said::Host(result) = answer.unwrap() else {
        panic!("{case} did not return a protocol refusal");
    };
    let reply: Answer = serde_json::from_value(result).unwrap();
    let diagnostic = reply.result.unwrap_err();
    assert_eq!(diagnostic.id, ids::SESSION_REFUSED.name);
    assert!(
        diagnostic
            .message
            .starts_with("The host answered `undo` with"),
        "{diagnostic:?}"
    );
    assert!(
        matches!(running.held.get_mut("web").unwrap().send(Record::Url).result, Ok(Answered::Url(url)) if url == "/")
    );
}

fn select_design(app: &Path, design: &Path) {
    let manifest = app.join("app.json");
    let mut json: serde_json::Value =
        serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    json["forma"] = serde_json::json!(design);
    fs::write(manifest, serde_json::to_vec(&json).unwrap()).unwrap();
}

#[test]
#[ignore = "uses the resident Chromium carrier"]
fn linked_app_records_the_selected_design_inverse() {
    let app = App::new();
    let design = app.path().join("app.forma").canonicalize().unwrap();
    select_design(app.path(), &design);
    let link = app.path().join("linked-app");
    std::os::unix::fs::symlink(app.path(), &link).unwrap();
    let initial = fs::read(&design).unwrap();
    let mut running = app.running_at(&link, |web| Box::new(web));
    style(&mut running, "16");
    let latest = token(&mut running);
    let answer = undo(&mut running, None);
    assert!(
        matches!(answer, Said::Edited { ref undid, .. } if undid.as_ref() == Some(&latest)),
        "undo missed the linked app's token edit: {answer:?}"
    );
    assert_eq!(fs::read(&design).unwrap(), initial);
    assert!(app.source().contains("padding=16"));
}

#[test]
#[ignore = "uses the resident Chromium carrier"]
fn an_outside_design_edit_blocks_earlier_inverses() {
    let app = App::new();
    let manifest = app.path().join("app.json");
    let normal_manifest = fs::read(&manifest).unwrap();
    let design = app
        .path()
        .join("session")
        .canonicalize()
        .unwrap()
        .join("outside.forma");
    let app_dir = app.path().join("inner-app");
    fs::create_dir(&app_dir).unwrap();
    for file in ["app.contract", "app.json", "app.forma"] {
        fs::copy(app.path().join(file), app_dir.join(file)).unwrap();
    }
    fs::write(&design, DESIGN).unwrap();
    // The static publisher refuses outside inputs. A carrier double offers the token
    // at the checked writer boundary while real Chromium handles the style edits.
    let mut running = app.running_at(&app_dir, |web| {
        Box::new(EditBoundary {
            web,
            boundary: Boundary::OutsideDesign { offered: false },
        })
    });
    style(&mut running, "16");
    select_design(&app_dir, &design);
    token(&mut running);
    fs::write(app_dir.join("app.json"), normal_manifest).unwrap();
    let newer = style(&mut running, "20");
    assert!(matches!(
        undo(&mut running, Some(&newer)),
        Said::Edited { .. }
    ));
    let checkpoint = running.checkpoint("web");
    let journal = running.held["web"].journal.len();
    let source = fs::read(app_dir.join("app.contract")).unwrap();
    let saved = fs::read(&design).unwrap();
    let answer = undo(&mut running, None);
    let Said::Host(result) = answer else {
        panic!("undo reached past the last token edit: {answer:?}");
    };
    let reply: Answer = serde_json::from_value(result).unwrap();
    let diagnostic = reply.result.unwrap_err();
    assert_eq!(diagnostic.id, ids::SESSION_NOTHING_TO_UNDO.name);
    assert!(
        diagnostic
            .message
            .contains("The last edit cannot be taken back"),
        "{diagnostic:?}"
    );
    assert_eq!(running.checkpoint("web"), checkpoint);
    assert_eq!(running.held["web"].journal.len(), journal);
    assert_eq!(fs::read(app_dir.join("app.contract")).unwrap(), source);
    assert_eq!(fs::read(&design).unwrap(), saved);
}

fn save_outside(path: &Path) {
    let text = fs::read_to_string(path)
        .unwrap()
        .replace("Second", "Saved outside");
    fs::write(path, text).unwrap();
}

#[test]
#[ignore = "uses the resident Chromium carrier"]
fn undo_names_a_save_before_staging() {
    check_outside_save(true);
}

#[test]
#[ignore = "uses the resident Chromium carrier"]
fn undo_names_a_save_before_commit() {
    check_outside_save(false);
}

fn check_outside_save(before_stage: bool) {
    let app = App::new();
    let source = app.path().join("app.contract");
    let armed = Arc::new(AtomicBool::new(false));
    let arm_after_edit = armed.clone();
    let mut running = app.running_with(move |web| {
        let boundary = if before_stage {
            Boundary::SaveBeforeStage(source.clone(), armed.clone())
        } else {
            Boundary::SaveBeforeCommit(source.clone())
        };
        Box::new(EditBoundary { web, boundary })
    });
    let edit = style(&mut running, "16");
    arm_after_edit.store(true, Ordering::Relaxed);
    let saved = app.source().replace("Second", "Saved outside");
    let checkpoint = running.checkpoint("web");
    let journal = running.held["web"].journal.len();
    let sent = running.sent;
    let reply = running.undo("web", Some(&edit));
    assert_eq!(app.source(), saved, "undo lost the outside save");
    assert_eq!(running.checkpoint("web"), checkpoint);
    assert_eq!(running.held["web"].journal.len(), journal);
    assert_eq!(running.sent, sent);
    assert!(
        matches!(running.held.get_mut("web").unwrap().send(Record::Url).result, Ok(Answered::Url(url)) if url == "/")
    );
    let answer = reply.expect("the writer must name session.source-moved");
    assert_eq!(refusal(answer, ids::SESSION_SOURCE_MOVED.name), Ok(()));
}

#[test]
fn undo_without_a_resident_leaves_the_app_directory_untouched() {
    let app = App::new();
    let entries = || {
        fs::read_dir(app.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect::<std::collections::BTreeSet<_>>()
    };
    let before = entries();
    let result = crate::cli::undo(&exact_op::Request {
        verb: "undo",
        host: Some("web"),
        target: None,
        flags: Default::default(),
        args: Default::default(),
        argv: vec!["exact".into(), "undo".into(), "web".into()],
        cwd: app.path().to_owned(),
    });
    assert_eq!(result.findings[0].id, ids::SESSION_NOT_RUNNING.name);
    assert_eq!(
        entries(),
        before,
        "a refused undo changed the app directory"
    );
    assert_eq!(app.source(), SOURCE);
}

#[test]
fn scratch_apps_are_exclusive_and_drop_only_their_own_files() {
    let first = App::new();
    let marker = first.path().join("marker");
    fs::write(&marker, "first app").unwrap();
    let second = App::new();
    if first.path() == second.path() {
        std::mem::forget(second);
        panic!("two fixtures share a scratch directory");
    }
    assert_eq!(fs::read_to_string(marker).unwrap(), "first app");
    let first_path = first.path().to_owned();
    drop(first);
    assert!(!first_path.exists());
    assert_eq!(second.source(), SOURCE);
}

#[derive(Clone, Copy)]
enum ExtraVisit {
    None,
    Journal,
    File,
}

struct CountedInputs {
    source: UndoInputs,
    extra: ExtraVisit,
    entries: usize,
    files: usize,
}

impl InverseInputs for CountedInputs {
    fn journal<'a>(&mut self, journal: &'a [Sent], index: usize) -> &'a Sent {
        if matches!(self.extra, ExtraVisit::Journal) {
            std::hint::black_box(self.source.journal(journal, index - 1));
            self.entries += 1;
        }
        self.entries += 1;
        self.source.journal(journal, index)
    }

    fn file(&mut self, path: &Path) -> std::io::Result<Vec<u8>> {
        if matches!(self.extra, ExtraVisit::File) {
            std::hint::black_box(self.source.file(path)?);
            self.files += 1;
        }
        self.files += 1;
        self.source.file(path)
    }
}

fn check_lookup(running: &mut Running, id: &str, extra: ExtraVisit) -> Result<(), String> {
    let mut inputs = CountedInputs {
        source: UndoInputs,
        extra,
        entries: 0,
        files: 0,
    };
    let started = std::time::Instant::now();
    let answer = running.undo_with("web", Some(id), &mut inputs).unwrap();
    assert!(
        matches!(answer, Said::Edited { ref undid, .. } if undid.as_deref() == Some(id)),
        "{answer:?}"
    );
    eprintln!(
        "undo lookup: journal entries={}, source reads={}, wall time={:.3} ms",
        inputs.entries,
        inputs.files,
        started.elapsed().as_secs_f64() * 1000.0
    );
    if (inputs.entries, inputs.files) != (1, 1) {
        return Err(format!(
            "undo lookup: journal entries={}, source reads={}, expected 1 and 1",
            inputs.entries, inputs.files
        ));
    }
    Ok(())
}

#[test]
#[ignore = "uses the resident Chromium carrier"]
fn inverse_lookup_reads_one_record_and_one_file() {
    let mut failures = Vec::new();
    for earlier in [1, 32] {
        let app = App::new();
        let mut running = app.running();
        for value in 20..20 + earlier {
            style(&mut running, &value.to_string());
        }
        eprintln!("style inverse with {earlier} earlier edits");
        let latest = style(&mut running, "66");
        failures.extend(check_lookup(&mut running, &latest, ExtraVisit::None).err());
        eprintln!("token inverse with {earlier} earlier edits");
        let latest = token(&mut running);
        failures.extend(check_lookup(&mut running, &latest, ExtraVisit::None).err());
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "uses the resident Chromium carrier"]
fn inverse_lookup_bound_refuses_an_extra_visit() {
    let app = App::new();
    let mut running = app.running();
    style(&mut running, "20");
    for (extra, expected) in [
        (
            ExtraVisit::Journal,
            "undo lookup: journal entries=2, source reads=1, expected 1 and 1",
        ),
        (
            ExtraVisit::File,
            "undo lookup: journal entries=1, source reads=2, expected 1 and 1",
        ),
    ] {
        let latest = style(&mut running, "66");
        let failure = check_lookup(&mut running, &latest, extra).unwrap_err();
        assert_eq!(failure, expected);
        eprintln!("{failure}");
    }
}
