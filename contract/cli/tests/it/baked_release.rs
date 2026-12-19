//! A source can adopt the compiled rows and answer edits through a mutation
//! (LLP 1027 D11). Once the last reader releases the compiled record, its
//! replaced rows are freed. A later read recovers the record from the plan.

use crate::exact_runner::Kernel;
use crate::exact_runner::{DataError, DataSource, Items, Runner, Value};
use exact_kernel_style::PropId;

const SRC: &str = r#"
type Row = {
  id: string,
  text: string,
}
type Feed = {
  rows: Row[],
}

component App:
  state peek = false
  resource initial = feed() as shape Feed
  mutation changed as shape Feed
  derive feed = match changed { case some(m) => m, case none => initial }
  derive baked = peek ? initial.rows.length : 0
  action edit:
    send changed = edit()
  action reload:
    refresh initial
  action look:
    peek = true

  view:
    column:
      text `${baked}` testId="baked"
      for r in feed.rows key=r.id:
        text r.text
"#;

fn row(id: usize, text: &str) -> Value {
    Value::record(vec![Value::str(&id.to_string()), Value::str(text)])
}

/// The feed, and after adopting the runner's copy, its edits: each `edit`
/// replaces the first row and shares the rest.
#[derive(Default)]
struct Feed {
    rows: Vec<Value>,
    edits: usize,
}

impl Feed {
    fn value(&self) -> Value {
        Value::record(vec![Value::list(self.rows.clone())])
    }
}

impl DataSource for Feed {
    fn query(&mut self, source: &str, _: &[Value]) -> Result<Value, DataError> {
        if self.rows.is_empty() {
            self.rows = (0..3).map(|i| row(i, "baked")).collect();
        }
        match source {
            "feed" => Ok(self.value()),
            "edit" => {
                self.edits += 1;
                self.rows[0] = row(0, &format!("edit {}", self.edits));
                Ok(self.value())
            }
            other => Err(DataError::UnknownSource(other.into())),
        }
    }

    fn adopt(&mut self, source: &str, _: &[Value], value: &Value) {
        if let ("feed", Value::Record(fields)) = (source, value) {
            if let Value::List(rows) = &fields[0] {
                self.rows = rows.to_vec();
            }
        }
    }
}

/// The resource's first row, held here: its count says whether the runner's
/// decoded record still holds it (the record is the row's only other
/// holder once the row is off screen). Holding the row leaves the record's
/// own count, the one the runner reads before releasing it, alone.
fn first_row(r: &Runner<Feed>) -> Items {
    let Some(Value::Record(record)) = r.resource("initial") else {
        panic!("a record")
    };
    let Value::List(rows) = &record[0] else {
        panic!("a list")
    };
    let Value::Record(first) = &rows[0] else {
        panic!("a row")
    };
    first.clone()
}

/// Whether anything besides this handle holds `row`.
fn alive(row: &Items) -> bool {
    Items::strong_count(row) > 1
}

fn text(r: &Runner<Feed>, id: &str) -> String {
    let k = r.kernel();
    let key = k.find_by_test_id(id)[0];
    k.node_by_key(key)
        .unwrap()
        .props
        .str(PropId::Text)
        .unwrap()
        .to_string()
}

#[test]
fn an_adopted_value_replaced_on_screen_is_released_and_reads_the_same() {
    let plan = contract::bake(contract::compile(SRC).unwrap(), Feed::default()).unwrap();
    let baked = Value::from_bytes(plan.bytes(plan.resources[0].initial)).unwrap();
    let mut r = Runner::boot(
        plan.clone(),
        Feed::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let first = first_row(&r);
    let [Value::Record(adopted), _, _] = r.data_ref().rows.as_slice() else {
        panic!("the source adopted all three rows")
    };
    assert!(Items::ptr_eq(&first, adopted));
    // The list shows it: held.
    r.advance(0.).unwrap();
    assert!(alive(&first));

    r.act("edit", vec![]).unwrap();
    // Replaced on screen by the source's edit, which shares rows 1 and 2:
    // the record and the row it replaced are freed.
    assert!(
        !alive(&first),
        "the baked record is released, and the replaced row with it"
    );

    // Read for inspection, it is the same value, decoded again, and
    // released again after the next update.
    assert_eq!(r.snapshot().resource("initial"), Some(&baked));
    assert_eq!(r.resource("initial"), Some(&baked));
    let state: serde_json::Value =
        serde_json::from_str(&crate::exact_runner::agent::state(&r)).unwrap();
    assert_eq!(state["resources"]["initial"]["rows"][0]["text"], "baked");
    let again = first_row(&r);
    r.act("edit", vec![]).unwrap();
    assert!(!alive(&again), "an inspection's copy is released");

    // A reload carries the value as it was compiled.
    let carried = r.carry();
    let reloaded = Runner::boot_carrying(
        plan.clone(),
        Feed::default(),
        Kernel::with_monospace(),
        &carried,
        Default::default(),
        "/",
    )
    .unwrap();
    assert_eq!(reloaded.resource("initial"), Some(&baked));

    // An expression that reads it after the release sees the same value,
    // and keeps it from then on: no decode per evaluation.
    r.act("look", vec![]).unwrap();
    assert_eq!(text(&r, "baked"), "3");
    let kept = first_row(&r);
    r.act("edit", vec![]).unwrap();
    assert!(alive(&kept), "read by an expression: kept");
    assert_eq!(r.resource("initial"), Some(&baked));
}

#[test]
fn a_live_answer_replaces_the_released_compiled_value() {
    let plan = contract::bake(contract::compile(SRC).unwrap(), Feed::default()).unwrap();
    let mut r = Runner::boot(
        plan,
        Feed::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let first = first_row(&r);
    r.act("edit", vec![]).unwrap();
    assert!(!alive(&first));

    let inspected = first_row(&r);
    let same = r.resource("initial").unwrap().clone();
    r.engine.overlay_resources(vec![(0, same)]).unwrap();
    r.advance(0.).unwrap();
    assert!(!alive(&inspected), "an unchanged overlay pinned the row");

    r.act("reload", vec![]).unwrap();
    let live = r.data_ref().value();
    assert_eq!(
        live,
        Value::record(vec![Value::list(vec![
            row(0, "edit 1"),
            row(1, "baked"),
            row(2, "baked")
        ])])
    );
    r.act("edit", vec![]).unwrap();
    assert_eq!(r.resource("initial"), Some(&live));
    assert_eq!(r.snapshot().resource("initial"), Some(&live));
}

#[test]
fn a_value_still_on_screen_is_never_released() {
    let plan = contract::bake(contract::compile(SRC).unwrap(), Feed::default()).unwrap();
    let mut r = Runner::boot(
        plan,
        Feed::default(),
        Kernel::with_monospace(),
        Default::default(),
        "/",
    )
    .unwrap();
    let first = first_row(&r);
    for _ in 0..5 {
        r.act("look", vec![]).unwrap();
        r.advance(100.).unwrap();
    }
    assert!(alive(&first));
}

/// Storage is unavailable at bake; the refusal tells the source to catch it.
#[test]
fn a_source_that_reads_storage_at_bake_is_told_to_catch_it() {
    struct NoStorage;
    impl DataSource for NoStorage {
        fn query(&mut self, _: &str, _: &[Value]) -> Result<Value, DataError> {
            Err(DataError::Unavailable(
                "storage is unavailable during bake".into(),
            ))
        }
    }
    let src = "type Task = {\n  id: string,\n}\ncomponent App:\n  resource tasks = loadTasks() as shape Task[]\n  view:\n    text \"a\"\n";
    let error = contract::bake(contract::compile(src).unwrap(), NoStorage).unwrap_err();
    let message = error.to_string();
    assert!(
        message.starts_with("`tasks` read storage while baking"),
        "{message}"
    );
    assert!(message.contains("`e.code === 'bake'`"), "{message}");
}
