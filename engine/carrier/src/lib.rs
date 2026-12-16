//! An app's data crate as a process of its own (LLP 1172.005 E20). The session builds the
//! crate into a small executable over [`serve`] ([`built`]), starts it ([`Carrier`]), asks
//! it each call the engine releases, and delivers each answer through the engine's door.
//! The engine's thread runs no app code, and a function that panics, or a carrier that
//! dies, fails its calls and not the session.
//!
//! Both ends of the pipe are here: one line per call each way, an answer marked with
//! [`MARK`], so that what the app's own code prints is never read as an answer.
#![forbid(unsafe_code)]
mod build;
mod process;
use exact_data_seam::{DataError, DataSource, Value};
use exact_engine_api::{CallFailure, CallFailureKind, Reply};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};

pub use build::{built, built_drawing, built_drawing_in, built_queries, drawing_module, patches};
pub use process::{Carrier, Heard};

#[cfg(exact_canvas_draw)]
pub fn serve_drawing(data: impl DataSource) {
    println!(
        "{}",
        serde_json::to_string(&data.canvas_surfaces()).expect("drawer roster encodes")
    );
}

/// The start of each line that carries an answer.
pub const MARK: &str = "exact-carrier ";

/// A call as the session asks it: a key unique while the carrier runs, the source's name,
/// and its arguments as one list in the plan's value encoding.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Asked {
    pub key: u64,
    pub source: String,
    pub args: Vec<u8>,
}

/// The answer to the call asked with `key`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Answered {
    pub key: u64,
    pub reply: Reply,
}

/// An app's data source, answering calls by name. A carrier owns it and runs it off the
/// engine's thread; the engine never holds it, and it holds no engine.
pub struct Adapter<D>(pub D);

impl<D: DataSource> Adapter<D> {
    /// Run `source`'s function on `args` and give the reply to deliver. A function that
    /// returns an error or panics gives a failure that names the source.
    pub fn answer(&mut self, source: &str, args: &[u8]) -> Reply {
        let failed = |kind, why: &dyn std::fmt::Display| {
            let message = format!("{source}: {why}");
            Reply::Called(Err(CallFailure::new(kind, message)))
        };
        let args = match Value::from_bytes(args) {
            Ok(Value::List(args)) => args,
            _ => {
                return failed(
                    CallFailureKind::BadArguments,
                    &"the arguments are not one list value",
                )
            }
        };
        let ran = catch_unwind(AssertUnwindSafe(|| self.0.query(source, &args)));
        match ran {
            Ok(Ok(value)) => Reply::Called(Ok(value.to_bytes())),
            Ok(Err(error)) => failed(kind(&error), &error),
            Err(panic) => {
                let said = (panic.downcast_ref::<&str>().map(|s| s.to_string()))
                    .or_else(|| panic.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                failed(
                    CallFailureKind::Unavailable,
                    &format!("the function panicked: {said}"),
                )
            }
        }
    }
}

fn kind(error: &DataError) -> CallFailureKind {
    match error {
        DataError::UnknownSource(_) => CallFailureKind::UnknownSource,
        DataError::BadArguments(_) => CallFailureKind::BadArguments,
        _ => CallFailureKind::Unavailable,
    }
}

/// A carrier's `main`: answer each call read from standard input, in order, on standard
/// output, until the input closes.
pub fn serve<D: DataSource>(data: D) {
    serve_on(data, std::io::stdin().lock(), std::io::stdout().lock());
}

/// [`serve`] over any input and output. A line that is not a call ends it, said on
/// standard error: the session then fails what it asked and starts another.
pub fn serve_on<D: DataSource>(data: D, input: impl BufRead, mut output: impl Write) {
    let mut adapter = Adapter(data);
    for line in input.lines() {
        let asked = line.map_err(|e| e.to_string());
        let asked =
            asked.and_then(|l| serde_json::from_str::<Asked>(&l).map_err(|e| e.to_string()));
        let asked = match asked {
            Ok(asked) => asked,
            Err(e) => return eprintln!("the carrier read a line that is not a call: {e}"),
        };
        let reply = adapter.answer(&asked.source, &asked.args);
        let answered = Answered {
            key: asked.key,
            reply,
        };
        let line = serde_json::to_string(&answered).expect("an answer encodes");
        // On a line of its own, even after something the app printed without ending a line.
        if write!(output, "\n{MARK}{line}\n")
            .and_then(|()| output.flush())
            .is_err()
        {
            return;
        }
    }
}

/// A call's arguments as JSON, as a listing shows them.
pub fn args_json(args: &[u8]) -> String {
    let mut out = String::new();
    match Value::from_bytes(args) {
        Ok(value) => exact_data_seam::encoding::untyped_json(&value, &mut out),
        Err(e) => out = format!("(not a value: {e})"),
    }
    out
}

#[cfg(exact_canvas_draw)]
mod drawing;
#[cfg(exact_canvas_draw)]
pub use drawing::{DrawCarrier, DrawWork};

#[cfg(exact_canvas_draw)]
pub use exact_data_seam::DataSource as DrawingSource;
