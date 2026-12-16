//! Developer trial for Inventory and Studio write recovery (LLP 1231.000 D7).
//! Only the test service speaks this protocol. No installed host links it.

#[cfg(target_os = "linux")]
fn main() -> Result<(), String> {
    trial::run()
}
#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
mod trial {
    use exact_data_actor_api::{DurableOpId, StrictState};
    use exact_engine_api::{FailureKind, Reply, Work};
    use exact_linux::{desktop, Http, HttpAnswer};
    use exact_store_api::{Batch, Durability, Operation, Store, StoreDirectory};
    use exact_store_sqlite::{Sqlite, SqliteDirectory};
    use serde_json::{json, Value};
    use std::{io::Read, path::PathBuf, sync::mpsc, time::Duration};

    const KEY: &[u8] = b"inventory-save";
    const STUDIO: &str = "http://127.0.0.1:4740";
    const SOURCE: &str = "http://127.0.0.1:43189/api/items";
    type Result<T, E = String> = std::result::Result<T, E>;

    struct Client {
        root: PathBuf,
        origin: String,
        agent: ureq::Agent,
    }

    fn error(e: impl std::fmt::Debug) -> String {
        format!("{e:?}")
    }
    fn store(db: &mut Sqlite, record: &Value) -> Result<()> {
        let op = if record.is_null() {
            Operation::Delete(KEY.into())
        } else {
            Operation::Put(KEY.into(), serde_json::to_vec(record).map_err(error)?)
        };
        db.commit(&Batch::new([op]).map_err(error)?, Durability::Strict)
            .map_err(error)
    }

    impl Client {
        fn pending(&self) -> Result<(Sqlite, Option<Value>)> {
            let db = SqliteDirectory.open(&self.root, 1).map_err(error)?;
            let pending = db
                .get(KEY)
                .map_err(error)?
                .map(|v| serde_json::from_slice(&v))
                .transpose()
                .map_err(error)?;
            Ok((db, pending))
        }

        fn read(&self, path: &str) -> Result<Value> {
            let mut response = self
                .agent
                .get(format!("{}{path}", self.origin))
                .call()
                .map_err(error)?;
            if response.status() != 200 {
                return Err("trial read failed".into());
            }
            let bytes = response
                .body_mut()
                .with_config()
                .limit(65536)
                .read_to_vec()
                .map_err(error)?;
            serde_json::from_slice(&bytes).map_err(error)
        }

        fn outcome(
            &self,
            db: &mut Sqlite,
            record: &mut Value,
            mut response: ureq::http::Response<ureq::Body>,
            state: StrictState,
        ) -> Result<Value> {
            let bytes = response
                .body_mut()
                .with_config()
                .limit(65536)
                .read_to_vec()
                .map_err(error)?;
            let result: Value = serde_json::from_slice(&bytes).map_err(error)?;
            if response.status() != 200
                || result["instance"] != record["instance"]
                || result["key"] != record["key"]
            {
                return Err("save unresolved".into());
            }
            let confirmed = match result["outcome"].as_str() {
                Some("applied") => true,
                Some("sealed") => false,
                _ => return Err("save unresolved".into()),
            };
            match state {
                StrictState::UnknownExternalAttempt { .. } if !confirmed => {
                    state.reconcile_reverted()
                }
                StrictState::UnknownExternalAttempt { .. } => state.reconcile_settled(),
                _ => state.on_external_settled(),
            }
            .map_err(error)?;
            record["outcome"] = result["outcome"].clone();
            store(db, record)?;
            if confirmed {
                Ok(result["item"].clone())
            } else {
                Ok(Value::Null)
            }
        }

        fn save(&self, method: &str, path: &str, bytes: &[u8]) -> Result<Value> {
            let (mut db, pending) = self.pending()?;
            if pending.is_some() {
                return Err("resolve and acknowledge the previous save first".into());
            }
            let instance = self.read("/instance")?;
            if instance.as_str().is_none_or(str::is_empty) {
                return Err("trial service unavailable".into());
            }
            let mut nonce = [0; 8];
            std::fs::File::open("/dev/urandom")
                .and_then(|mut r| r.read_exact(&mut nonce))
                .map_err(error)?;
            let id = u64::from_le_bytes(nonce);
            let accepted = StrictState::begin(DurableOpId(id));
            let mut record = json!({"key":id.to_string(),"instance":instance,"outcome":"pending"});
            // A crash after this commit leaves a possibly issued operation. The
            // service must seal the key even if the request never reached it.
            store(&mut db, &record)?;
            let state = accepted
                .on_store_commit_ok(1)
                .and_then(StrictState::authorize_external_attempt)
                .map_err(error)?;
            let url = format!("{}{path}", self.origin);
            let send = match method {
                "PATCH" => self.agent.patch(url),
                "POST" => self.agent.post(url),
                _ => unreachable!(),
            };
            let result = send
                .header("Content-Type", "application/json")
                .header("Idempotency-Key", id.to_string())
                .header("Trial-Instance", instance.as_str().unwrap())
                .send(bytes);
            let response = match result {
                Ok(r) => r,
                Err(e) => {
                    state.on_external_ack_lost().map_err(error)?;
                    return Err(error(e));
                }
            };
            self.outcome(&mut db, &mut record, response, state)
        }

        fn recover(&self, ack: Option<&str>) -> Result<()> {
            let (mut db, record) = self.pending()?;
            let mut record = record.ok_or("no operation")?;
            let key = record["key"].as_str().ok_or("missing key")?.to_owned();
            if let Some(id) = ack {
                if key != id || !matches!(record["outcome"].as_str(), Some("applied" | "sealed")) {
                    return Err("acknowledgment needs the settled operation key".into());
                }
                return store(&mut db, &Value::Null);
            }
            if record["outcome"] == "pending" {
                if self.read("/instance")? != record["instance"] {
                    return Err("service changed".into());
                }
                let state = StrictState::UnknownExternalAttempt {
                    op_id: DurableOpId(key.parse().map_err(error)?),
                    attempt_id: 1,
                };
                let response = self
                    .agent
                    .post(format!("{}/resolve", self.origin))
                    .header(
                        "Trial-Instance",
                        record["instance"].as_str().ok_or("missing instance")?,
                    )
                    .header("Idempotency-Key", key)
                    .send_empty()
                    .map_err(error)?;
                self.outcome(&mut db, &mut record, response, state)?;
            }
            println!("{record}");
            Ok(())
        }

        fn request(&self, method: &str, url: &str, body: &[u8]) -> Result<Reply> {
            let value = if let Some(path) = url.strip_prefix(STUDIO) {
                let card = path
                    .strip_prefix("/select/")
                    .or_else(|| path.strip_prefix("/deselect/"))
                    .is_some_and(|name| {
                        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric())
                    });
                match method {
                    "GET" if path == "/board" => self.read(path)?,
                    "POST" if path == "/edit" || card => self.save(method, path, body)?,
                    _ => return Err("unsupported board request".into()),
                }
            } else {
                let rest = url.strip_prefix(SOURCE).ok_or("unknown trial source")?;
                let item = rest
                    .strip_prefix('/')
                    .is_some_and(|s| s.parse::<u32>().is_ok());
                let path = format!("/api/items{rest}");
                match method {
                    "GET" if rest.is_empty() || item => self.read(&path)?,
                    "PATCH" if item => self.save(method, &path, body)?,
                    _ => return Err("unsupported trial request".into()),
                }
            };
            Ok(Reply::Response {
                status: if value.is_null() { 409 } else { 200 },
                headers: vec![("content-type".into(), "application/json".into())],
                body: serde_json::to_vec(&value).map_err(error)?,
            })
        }
    }

    struct Job {
        method: String,
        url: String,
        body: Vec<u8>,
        answer: HttpAnswer,
    }
    struct Service(mpsc::SyncSender<Job>);
    fn refused(message: String) -> Reply {
        Reply::Failed {
            kind: FailureKind::Refused,
            message,
        }
    }
    impl Http for Service {
        fn submit(&mut self, work: &Work<exact_core_engine::Capability>, answer: HttpAnswer) {
            let job = Job {
                method: work.method.clone(),
                url: work.url.clone(),
                body: work.body.clone(),
                answer,
            };
            if let Err(e) = self.0.try_send(job) {
                let job = match e {
                    mpsc::TrySendError::Disconnected(j) | mpsc::TrySendError::Full(j) => j,
                };
                job.answer.give(refused("trial queue unavailable".into()));
            }
        }
    }
    pub fn run() -> Result<()> {
        let mut args = std::env::args().skip(1);
        let root = PathBuf::from(args.next().ok_or("supply a trial store directory")?);
        let port: u16 = args
            .next()
            .ok_or("supply a test server port")?
            .parse()
            .map_err(error)?;
        let client = Client {
            root,
            origin: format!("http://127.0.0.1:{port}"),
            agent: ureq::Agent::config_builder()
                .proxy(None)
                .max_redirects(0)
                .timeout_global(Some(Duration::from_secs(6)))
                .build()
                .into(),
        };
        let (name, source) = match args.next().as_deref() {
            Some("--recover") => return client.recover(None),
            Some("--ack") => return client.recover(Some(&args.next().ok_or("supply a key")?)),
            Some("--studio") => (
                "studio",
                include_str!("../../../../apps/studio/app.contract"),
            ),
            Some(_) => return Err("unexpected trial arguments".into()),
            None => (
                "inventory",
                include_str!("../../../../apps/navigation-forms/app.contract"),
            ),
        };
        let plan = contract::compile(source).map_err(error)?;
        let app = exact_linux_api::App {
            world: None,
            regions: None,
            name: if name == "studio" {
                "Studio trial"
            } else {
                "Inventory trial"
            }
            .into(),
            id: format!("org.exact.trial.{name}"),
            dev: true,
            workspace: None,
            binding: None,
            payload: None,
            images: Default::default(),
            vectors: Default::default(),
        };
        desktop::present(app, plan, false, move |_| {
            let (tx, rx) = mpsc::sync_channel::<Job>(16);
            std::thread::spawn(move || {
                for job in rx {
                    if !job.answer.closed() {
                        job.answer.give(
                            client
                                .request(&job.method, &job.url, &job.body)
                                .unwrap_or_else(refused),
                        );
                    }
                }
            });
            Ok(Service(tx))
        })
    }
}
