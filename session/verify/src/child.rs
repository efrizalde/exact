//! A walk in a release build, where a panic ends the process (`panic = "abort"`): the
//! resident session asks a child `exact --session` for the app to walk, through the requests it
//! answers itself. The child writes each fork to a journal before and after it runs, and each
//! panic's replay once it stands before its last input. When the child ends inside a fork,
//! the session names that fork's inputs with the message the child printed; inside a replay,
//! the replay ended its session as it must. Either way the session starts another child,
//! which takes what the journal names instead of running it, until one answers.
use crate::replay::Reached;
use exact_session::api::{Answer, Op, OpenVerdict, VerifyRequest, LONGEST_WAIT_MS};
use exact_session::client::Client;
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// The variable naming a child's journal: where it is set, the walk runs in this process.
pub const JOURNAL: &str = "EXACT_VERIFY_JOURNAL";

/// What a journal says, and where this process writes it.
#[derive(Default)]
pub struct Journal {
    file: Option<File>,
    /// Each fork whose process ended, by its inputs, with the message it printed.
    panicked: BTreeMap<String, String>,
    /// Each panic's replay whose process ended at its last input, with what it reached.
    ended: BTreeMap<String, Reached>,
}

impl Journal {
    /// The journal `JOURNAL` names, read; none where it is not set.
    pub fn from_env() -> Result<Journal, String> {
        let Some(path) = std::env::var_os(JOURNAL) else {
            return Ok(Journal::default());
        };
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut journal = Journal::default();
        for line in text.lines() {
            match line.split('\t').collect::<Vec<_>>()[..] {
                ["panicked", path, message] => {
                    journal.panicked.insert(path.into(), message.into());
                }
                ["ended", path, key, checkpoint, inputs] => {
                    let key = key.parse().map_err(|_| format!("a journal line `{line}`"))?;
                    let inputs = inputs.split('\x1f').map(String::from).collect();
                    let reached = Reached { key, checkpoint: checkpoint.into(), inputs };
                    journal.ended.insert(path.into(), reached);
                }
                _ => {}
            }
        }
        let file = OpenOptions::new().append(true).create(true).open(&path);
        journal.file = Some(file.map_err(|e| format!("the walk's journal: {e}"))?);
        Ok(journal)
    }

    fn write(&self, line: &str) {
        if let Some(mut file) = self.file.as_ref() {
            // A journal that cannot be written loses only the naming of a later panic.
            let _ = writeln!(file, "{line}");
        }
    }

    /// The message of a fork that ended an earlier child.
    pub fn panicked(&self, path: &str) -> Option<&String> {
        self.panicked.get(path)
    }

    /// Before a fork runs, and after it returns.
    pub fn fork(&self, path: &str) {
        self.write(&format!("fork\t{}", one_line(path)));
    }
    pub fn done(&self) {
        self.write("done");
    }

    /// What a panic's replay reached before its last input, in an earlier child.
    pub fn ended(&self, path: &str) -> Option<&Reached> {
        self.ended.get(path)
    }

    /// A panic's replay stands before its last input, which must end the process.
    pub fn reached(&self, path: &str, r: &Reached) {
        let inputs = r.inputs.join("\x1f");
        self.write(&format!("reached\t{}\t{}\t{}\t{inputs}", one_line(path), r.key, r.checkpoint));
    }
}

fn one_line(text: &str) -> String {
    text.replace(['\t', '\n', '\r', '\x1f'], " ")
}

/// The walk for `app` in children of this process, in session mode.
pub fn served(app: &Path, request: VerifyRequest) -> Result<OpenVerdict, String> {
    let exe = std::env::current_exe().map_err(|e| format!("this process's binary: {e}"))?;
    let dir = crate::replay::Dir(crate::replay::fresh()?);
    let journal = dir.0.join("journal");
    let mut run = 0;
    loop {
        run += 1;
        let session = dir.0.join(format!("session-{run}"));
        let printed = dir.0.join(format!("stderr-{run}"));
        std::fs::create_dir(&session).map_err(|e| e.to_string())?;
        let stderr = File::create(&printed).map_err(|e| e.to_string())?;
        let mut child = Command::new(&exe)
            .arg("--session")
            .args([app.as_os_str(), session.as_os_str()])
            .env(JOURNAL, &journal)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .spawn()
            .map_err(|e| format!("start a child session: {e}"))?;
        let mut ready = String::new();
        let stdout = child.stdout.take().ok_or("the child's output")?;
        let _ = BufReader::new(stdout).read_line(&mut ready);
        let answered = match ready.trim() {
            "ready" => walked(&session, request.clone()),
            other => Err(format!("the child session said `{other}`")),
        };
        if let Ok(verdict) = answered {
            let _ = exact_session::close(&session);
            let _ = child.wait();
            return Ok(verdict);
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        let printed = std::fs::read_to_string(&printed).unwrap_or_default();
        if !noted(&journal, &printed)? {
            let why = answered.err().unwrap_or_default();
            return Err(format!(
                "the walk's process ended ({status}) outside a fork: {why}; it printed {printed:?}"
            ));
        }
    }
}

/// Ask the child to walk and wait for its receipt.
fn walked(session: &Path, request: VerifyRequest) -> Result<OpenVerdict, String> {
    let client = Client::connect(session).map_err(|e| e.to_string())?;
    let handle = match client.call(Op::StartVerify(request)) {
        Ok(Answer::Handle(h)) => h.handle,
        other => return Err(format!("the child answered the walk with {other:?}")),
    };
    match client.call(Op::WaitHandle { handle, within_ms: LONGEST_WAIT_MS }) {
        Ok(Answer::OpenDone(verdict)) => Ok(verdict),
        other => Err(format!("the child's walk ended with {other:?}")),
    }
}

/// Name, in the journal, what the child that printed `printed` ended in: its last fork that
/// did not return, or its panic's replay that reached the state before its last input. False
/// when it ended in neither.
fn noted(journal: &Path, printed: &str) -> Result<bool, String> {
    let text = std::fs::read_to_string(journal).unwrap_or_default();
    let line = match text.lines().last() {
        Some(last) => match last.split_once('\t') {
            Some(("fork", path)) => format!("panicked\t{path}\t{}", one_line(&message(printed))),
            Some(("reached", rest)) => format!("ended\t{rest}"),
            _ => return Ok(false),
        },
        None => return Ok(false),
    };
    let mut file = OpenOptions::new().append(true).open(journal).map_err(|e| e.to_string())?;
    writeln!(file, "{line}").map_err(|e| e.to_string())?;
    Ok(true)
}

/// The message a panic printed: the lines after `panicked at …:` up to the backtrace note.
fn message(printed: &str) -> String {
    let Some((_, after)) = printed.rsplit_once("panicked at ") else {
        return "a panic without a message".into();
    };
    let lines = after.lines().skip(1).take_while(|l| !l.starts_with("note:"));
    let text = lines.collect::<Vec<_>>().join(" ");
    match text.trim() {
        "" => "a panic without a message".into(),
        t => t.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A journal holding `lines`, in a directory removed when dropped.
    fn journal(lines: &str) -> (PathBuf, crate::replay::Dir) {
        let dir = crate::replay::Dir(crate::replay::fresh().unwrap());
        let at = dir.0.join("journal");
        std::fs::write(&at, lines).unwrap();
        (at, dir)
    }

    const PRINTED: &str = "thread '<unnamed>' panicked at session/verify/src/seed.rs:24:25:\nrouter URL is refused: the location table refuses it\nnote: run with `RUST_BACKTRACE=1`\n";

    #[test]
    fn a_child_that_ended_in_a_fork_names_it_with_its_message() {
        let (at, _dir) = journal("fork\topen /\ndone\nfork\topen /items/1; press node 26\n");
        assert!(noted(&at, PRINTED).unwrap());
        let last = std::fs::read_to_string(&at).unwrap();
        let named = "panicked\topen /items/1; press node 26\trouter URL is refused: the location table refuses it";
        assert_eq!(last.lines().last(), Some(named));
    }

    #[test]
    fn a_child_that_ended_in_a_replay_records_what_it_reached() {
        let (at, _dir) =
            journal("fork\topen /\ndone\nreached\topen /; back\t7\t1.ab\topen /\x1fback\n");
        assert!(noted(&at, "").unwrap());
        let text = std::fs::read_to_string(&at).unwrap();
        assert_eq!(text.lines().last(), Some("ended\topen /; back\t7\t1.ab\topen /\x1fback"));
    }

    #[test]
    fn a_child_that_ended_outside_both_is_not_named() {
        let (at, _dir) = journal("fork\topen /\ndone\n");
        assert!(!noted(&at, PRINTED).unwrap());
    }
}
