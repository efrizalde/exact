// Keep the seed, worker and resource reply on the same path as an app-owned store.
use exact_engine_api::{CallFailure, CallFailureKind, Reply};
use exact_plan::Value;
use std::path::PathBuf;

pub struct Store(Vec<Value>);

impl Store {
    pub fn open(_dir: PathBuf) -> Result<Self, String> {
        let senders = [
            "Operations",
            "Travel",
            "Research",
            "Logistics",
            "Facilities",
        ];
        let subjects = [
            "Visit schedule",
            "Invoice",
            "Field report",
            "Agenda",
            "Team update",
        ];
        let threads = (0..100_000)
            .map(|i| {
                Value::record(vec![
                    Value::Number(i as f64),
                    senders[i % senders.len()].into(),
                    format!("{} #{i}", subjects[(i / 3) % subjects.len()]).into(),
                    format!("Please review the attached notes from meeting {i}.").into(),
                    Value::Bool(i % 3 == 0),
                ])
            })
            .collect();
        Ok(Self(threads))
    }

    pub fn call(&mut self, source: &str, args: &[u8]) -> Reply {
        let invalid = || {
            Reply::Called(Err(CallFailure::new(
                CallFailureKind::BadArguments,
                "Expected a mailbox and a bounded offset",
            )))
        };
        let Ok(Value::List(args)) = Value::from_bytes(args) else {
            return invalid();
        };
        let [Value::Number(split), Value::Number(offset)] = args.as_ref() else {
            return invalid();
        };
        if source != "mailWindow"
            || ![0., 1.].contains(split)
            || !(0.0..=49_800.).contains(offset)
            || offset.fract() != 0.
        {
            return invalid();
        }
        let base = *split as usize * 50_000 + *offset as usize;
        Reply::Called(Ok(Value::list(self.0[base..base + 200].to_vec()).to_bytes()))
    }
}
