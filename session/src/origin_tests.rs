//! The origin session's engine and writer driven as the session's thread drives them, through
//! a door that counts what reaches the writer: queued adds persist, the end commits what it
//! posted and joins its writer. Seeds: a session that ends without joining its writer, and
//! an end that does not wait for its posts. The counted law runs through the product's own
//! loop (`served`).

use super::origin::{collection_directory, launch, Collected, Door};
use super::*;
use exact_collection_api::{Row, Value as Field};
use exact_collection_door::{
    collection_id, CollectionOp, CollectionReply, CollectionWork, Edit, EditDelivery, EditReply,
    OperationId, Write,
};
use exact_engine_api::{Acknowledgement, Answered, Node, Question};
use exact_engine_origin::{descriptor, shape_id, CollectionCapability};
use exact_partition_writer::{Answer, NotPosted, Partition, Posted, Step, Worker, Writer};
use std::cell::Cell;
use std::rc::Rc;

pub(super) mod closed;
mod declared;
mod given_back;
mod manifest;
mod native;
mod paged;
mod served;
mod shape;

const APP: &str = "dev.exact.notes";
/// A bound that only ends a hung test.
const BOUND: Duration = Duration::from_secs(120);

fn app() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/origin-notes")
}

/// What reached the writer through the door, and what the loop did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Count {
    posts: u64,
    pumps: u64,
    answers: u64,
    wakes: u64,
}

impl std::ops::Sub for Count {
    type Output = Count;
    fn sub(self, o: Count) -> Count {
        Count {
            posts: self.posts - o.posts,
            pumps: self.pumps - o.pumps,
            answers: self.answers - o.answers,
            wakes: self.wakes - o.wakes,
        }
    }
}

type Shared = Rc<Cell<Count>>;

fn bump(count: &Shared, f: impl FnOnce(&mut Count)) {
    let mut c = count.get();
    f(&mut c);
    count.set(c);
}

/// The writer, with each post and pump counted.
struct Counting(Worker<CollectionCapability>, Shared);

impl Door for Counting {
    fn post(
        &self,
        work: Posted<CollectionCapability>,
    ) -> Result<(), Box<NotPosted<CollectionCapability>>> {
        bump(&self.1, |c| c.posts += 1);
        Door::post(&self.0, work)
    }
    fn pumped(&self) {
        bump(&self.1, |c| c.pumps += 1);
        self.0.pumped()
    }
    fn close(&self) -> Result<usize, exact_partition_writer::Refused> {
        self.0.close()
    }
}

/// The seed: a writer the session never drops, so its thread keeps the directory's lease.
struct Leaked(std::mem::ManuallyDrop<Worker<CollectionCapability>>, Shared);

impl Door for Leaked {
    fn post(
        &self,
        work: Posted<CollectionCapability>,
    ) -> Result<(), Box<NotPosted<CollectionCapability>>> {
        bump(&self.1, |c| c.posts += 1);
        Door::post(&*self.0, work)
    }
    fn pumped(&self) {
        self.0.pumped()
    }
    /// Nothing: a close would end the thread and give up the lease this seed keeps.
    fn close(&self) -> Result<usize, exact_partition_writer::Refused> {
        Ok(0)
    }
}

/// One launch: the engine over its door, and the session's inbox its writer wakes.
struct Hostless<D: Door> {
    engine: Collected<D>,
    inbox: mpsc::Receiver<Msg>,
    count: Shared,
}

fn launched<D: Door>(
    data: &Path,
    door: impl FnOnce(Worker<CollectionCapability>, Shared) -> D,
) -> Result<Hostless<D>, String> {
    launched_at(&app(), data, door)
}

/// [`launched`] for the app at `app`.
fn launched_at<D: Door>(
    app: &Path,
    data: &Path,
    door: impl FnOnce(Worker<CollectionCapability>, Shared) -> D,
) -> Result<Hostless<D>, String> {
    let (tell, inbox) = mpsc::channel();
    let count = Shared::default();
    let shared = count.clone();
    let engine = launch(
        &inbox,
        tell,
        app,
        Some(data.into()),
        || Ok(()),
        |w| door(w, shared),
    )?;
    let mut me = Hostless {
        engine,
        inbox,
        count,
    };
    me.engine.open("/").map_err(|e| format!("{e:?}"))?;
    me.present();
    me.settle();
    Ok(me)
}

impl<D: Door> Hostless<D> {
    fn present(&mut self) {
        while let Some(revision) = self.engine.take_revision().unwrap() {
            let h = revision.header;
            let shown = Acknowledgement::new(h.session, h.revision, h.generation);
            assert_eq!(self.engine.acknowledge(shown), Verdict::Accepted);
        }
    }

    /// Wake and pump, as the session's loop does, until every post is answered.
    fn settle(&mut self) {
        while self.count.get().posts > self.count.get().answers {
            match self.inbox.recv_timeout(BOUND) {
                Ok(Msg::Collected) => {
                    let answers = self.engine.pump() as u64;
                    bump(&self.count, |c| {
                        (c.wakes, c.answers) = (c.wakes + 1, c.answers + answers)
                    });
                    self.present();
                }
                Ok(_) => {}
                Err(e) => panic!("no wake within {BOUND:?}: {e:?}"),
            }
        }
    }

    fn node(&mut self, test_id: &str) -> Node {
        let find = Question::Find {
            test_id: test_id.into(),
        };
        match self.engine.sync(find) {
            Ok(Answered::Node(Some(node))) => node,
            other => panic!("find {test_id}: {other:?}"),
        }
    }

    fn typed(&mut self, title: &str) {
        let typed = self.engine.dispatch_type("draft", title.into());
        assert_eq!(typed, Ok(Some(false)));
        self.present();
    }

    fn add(&mut self, title: &str) {
        self.typed(title);
        let node = self.node("add");
        assert_eq!(self.engine.post(Event::Press { node }), Verdict::Queued);
        assert_eq!(self.engine.run(), Verdict::Accepted);
        self.present();
    }

    /// The presented window, as (key, title) pairs.
    fn window(&self) -> Vec<(String, String)> {
        let Some(exact_plan::Value::List(rows)) = self.engine.collecting().slot("notes") else {
            panic!("the window is a list");
        };
        (rows.iter())
            .map(|row| match row {
                exact_plan::Value::Record(f) => (
                    f[0].as_str().unwrap().to_owned(),
                    f[1].as_str().unwrap().to_owned(),
                ),
                other => panic!("a row: {other:?}"),
            })
            .collect()
    }
}

/// A directory whose collection holds `rows` notes keyed `r00000000…`, eight to an edit:
/// one strict commit for each.
fn seeded(rows: usize) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let compiled = contract::compile_path_collection_mapped(&app().join("app.contract")).unwrap();
    let schema = descriptor(&compiled.plan, APP).unwrap();
    let partition = Partition {
        origin_links: None,
        schema: &schema,
        app_id: APP,
        name: "notes",
    };
    let path = dir.path().canonicalize().unwrap();
    let directory = collection_directory(APP, "notes")();
    let mut writer = Writer::launch(directory, &path, partition).unwrap();
    let writer_epoch = writer.epoch();
    let mut run = |op| {
        let posted = writer.post(Posted::Origin(CollectionWork { capability: (), op }));
        if let Some(Answer::Origin { reply, .. }) = posted.unwrap() {
            return reply;
        }
        loop {
            if let Step::Answered(Answer::Origin { reply, .. }) = writer.step() {
                return reply;
            }
        }
    };
    let (app_id, name) = (APP.into(), "notes".into());
    let CollectionReply::Opened(Ok(head)) = run(CollectionOp::Open { app_id, name }) else {
        panic!("the seeding writer opens the collection");
    };
    let shape = shape_id(&compiled.plan).unwrap();
    let row = |i: usize| Row {
        shape,
        version: 1,
        fields: vec![
            Field::Text(format!("r{i:08}")),
            Field::Text(format!("note {i}")),
        ],
    };
    let collection = collection_id(APP, "notes").unwrap();
    let mut head = head;
    for (counter, chunk) in (0..rows).collect::<Vec<_>>().chunks(8).enumerate() {
        let edit = Edit {
            collection,
            op: OperationId {
                epoch: writer_epoch,
                counter: counter as u64 + 1,
            },
            expected_head: head,
            writes: chunk.iter().map(|&i| Write::Put(row(i))).collect(),
        };
        let committed = run(CollectionOp::Edit(edit));
        let CollectionReply::Edited(EditDelivery::Answer(EditReply::Committed {
            head: next, ..
        })) = committed
        else {
            panic!("seeding: {committed:?}");
        };
        head = next;
    }
    dir
}

/// A note added in one launch is in the window of the next on the same directory, launched
/// right after the first ends; the window equals the sorted model.
fn relaunched<D: Door>(
    door: fn(Worker<CollectionCapability>, Shared) -> D,
) -> Result<Vec<(String, String)>, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap();
    let mut first = launched(&path, door)?;
    for n in 1..=8 {
        first.add(&format!("queued {n}"));
    }
    first.settle();
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let mut model: Vec<_> = (first.engine.collecting().draws().iter())
        .zip(1..)
        .map(|(draw, n)| (hex(&draw.bytes), format!("queued {n}")))
        .collect();
    model.sort();
    assert_eq!(first.window(), model, "eight adds queued, then settled");
    drop(first);
    let second = launched(&path, Counting)?;
    assert_eq!(second.window(), model, "relaunched");
    Ok(second.window())
}

#[test]
fn eight_queued_adds_equal_the_model_and_persist() {
    assert_eq!(relaunched(Counting).map(|w| w.len()), Ok(8));
}

#[test]
fn a_session_that_ends_without_joining_its_writer_is_refused() {
    let leak = |worker, count| Leaked(std::mem::ManuallyDrop::new(worker), count);
    let refused = relaunched(leak).expect_err("the lease is still held");
    assert!(refused.contains("cannot open"), "{refused}");
}

/// The writer behind a door that, once `holding`, keeps each post until the next pump: what
/// an end that does not wait for its posts loses, it loses every time.
struct Held {
    worker: Worker<CollectionCapability>,
    count: Shared,
    holding: Rc<Cell<bool>>,
    held: std::cell::RefCell<Vec<Posted<CollectionCapability>>>,
}

impl Door for Held {
    fn post(
        &self,
        work: Posted<CollectionCapability>,
    ) -> Result<(), Box<NotPosted<CollectionCapability>>> {
        bump(&self.count, |c| c.posts += 1);
        if !self.holding.get() {
            return Door::post(&self.worker, work);
        }
        self.held.borrow_mut().push(work);
        Ok(())
    }
    fn pumped(&self) {
        self.worker.pumped();
        for work in self.held.take() {
            self.worker.post(work).unwrap();
        }
    }
    fn close(&self) -> Result<usize, exact_partition_writer::Refused> {
        self.worker.close()
    }
}

/// The titles the next launch shows after a launch that added a note and ended at once;
/// `discard` is the seed, an end that does not wait for what it posted.
fn ended_at_once(discard: bool) -> Vec<String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().canonicalize().unwrap();
    let holding = Rc::new(Cell::new(false));
    let hold = holding.clone();
    let door = move |worker, count| Held {
        worker,
        count,
        holding: hold,
        held: Default::default(),
    };
    let mut first = launched(&path, door).unwrap();
    holding.set(true);
    first.add("ended at once");
    assert_eq!(first.engine.outstanding, 1, "the add's edit is posted");
    if discard {
        first.engine.outstanding = 0;
    }
    drop(first);
    let second = launched(&path, Counting).unwrap();
    second
        .window()
        .into_iter()
        .map(|(_, title)| title)
        .collect()
}

#[test]
fn an_add_the_session_ends_on_is_committed() {
    assert_eq!(ended_at_once(false), ["ended at once"]);
}

#[test]
fn an_end_that_does_not_wait_for_its_posts_is_refused() {
    assert_eq!(ended_at_once(true), Vec::<String>::new());
}

#[test]
fn launch_admits_flat_and_projected_account_envelopes_before_refusing_the_directory() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../contract/tests/fixtures/account");
    let source = std::fs::read_to_string(fixture.join("app.contract")).unwrap();
    let manifest = std::fs::read(fixture.join("app.json")).unwrap();
    assert_eq!(source.matches("order (id)").count(), 1);
    for (order, projected) in [("order (id)", false), ("order (title desc)", true)] {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().canonicalize().unwrap();
        let entry = app.join("app.contract");
        std::fs::write(&entry, source.replace("order (id)", order)).unwrap();
        std::fs::write(app.join("app.json"), &manifest).unwrap();
        let compiled = contract::compile_path_collection_mapped(&entry).unwrap();
        assert_eq!(
            compiled.plan.declaration().projected_order().is_some(),
            projected
        );
        for (data, parent) in [
            (Some(app.join("stores/notes")), app.join("stores")),
            (None, app.join(".exact/data")),
        ] {
            let (send, receive) = mpsc::channel();
            let reason = launch(&receive, send, &app, data, || Ok(()), |writer| writer)
                .err()
                .expect("an installation directory must refuse the account");
            assert!(reason.contains("account-capable directory"), "{reason}");
            assert!(!parent.exists());
        }
    }
}
