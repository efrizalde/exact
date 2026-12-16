//! Session-owned Linux module services (LLP 1231.000 D29).
use crate::{Answer, Calls};
pub use exact_module_door::CallContext;
use exact_module_schema::{
    local::{linux_access, LinuxAccess},
    ExecutionAffinity, ModuleSchema, Target,
};
use exact_plan::{Plan, Value};
pub use serde_json::Value as Json;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use exact_module_door::{
    lease::{Admission, HostCoordinatorRegistry},
    Binding, CallOrigin, ModuleDoor, PermissionState, SessionGrants,
};
use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        mpsc::{sync_channel, SyncSender},
        Mutex,
    },
    thread,
};

pub struct Context {
    pub call: CallContext,
    data_dir: Option<Arc<Path>>,
    cancelled: Arc<AtomicBool>,
}

impl Context {
    /// The package owns this directory. Merely resolving the path creates no files.
    pub fn data_dir(&self) -> Result<&Path, String> {
        self.data_dir
            .as_deref()
            .ok_or_else(|| "set HOME or XDG_DATA_HOME to an absolute path".into())
    }

    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
}

pub type Fields = BTreeMap<String, Json>;

/// The generated adapter converts fields to the provider's native argument type.
pub trait Service: Send {
    fn invoke(&mut self, context: &Context, operation: &str, args: &Fields)
        -> Result<Json, String>;
}

pub struct Package {
    pub(crate) schema: ModuleSchema,
    open: Box<dyn FnOnce() -> Box<dyn Service> + Send>,
}

impl Package {
    pub fn linked(
        bytes: &[u8],
        open: impl FnOnce() -> Box<dyn Service> + Send + 'static,
    ) -> Result<Self, String> {
        let schema = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        Ok(Self {
            schema,
            open: Box::new(open),
        })
    }
}

#[cfg(test)]
mod tests;

const CAPACITY: usize = 32;

struct Export {
    data_dir: Option<Arc<Path>>,
    package: String,
    operation: String,
    access: LinuxAccess,
    fields: Vec<String>,
    present: bool,
    result: Option<Arc<[String]>>,
}

impl Export {
    fn arguments(&self, args: &[Value]) -> Result<Fields, String> {
        let fields: &[Value] = match args {
            [Value::Record(fields)] => fields,
            [] => &[],
            _ => return Err("a module call takes one record".into()),
        };
        if fields.len() != self.fields.len() {
            return Err("module argument count changed".into());
        }
        self.fields
            .iter()
            .zip(fields)
            .map(|(key, v)| {
                let value = match v {
                    Value::Bool(b) => Json::Bool(*b),
                    Value::Number(n) if n.is_finite() => Json::from(*n),
                    _ => Json::from(v.as_str().ok_or("expected a scalar module argument")?),
                };
                Ok((key.clone(), value))
            })
            .collect()
    }
}

struct Job {
    key: u64,
    context: Context,
    operation: String,
    arguments: Fields,
}

struct Pending {
    id: u64,
    present: bool,
    cancelled: Arc<AtomicBool>,
    answer: Option<Answer>,
    result: Option<Arc<[String]>>,
}

struct Session {
    door: ModuleDoor,
    leases: HostCoordinatorRegistry,
    pending: BTreeMap<u64, Pending>,
}

impl Session {
    fn admit(
        &mut self,
        export: &Export,
        key: u64,
        arguments: Fields,
        activated: bool,
        foreground: bool,
    ) -> Result<Job, String> {
        if export.present && self.pending.values().any(|p| p.present) {
            return Err("Linux editor busy".into());
        }
        self.door.clear_trace();
        if self.pending.len() >= CAPACITY || self.pending.contains_key(&key) {
            return Err("Linux module workers are busy".into());
        }
        let (call, admission) = self
            .door
            .admit_call(
                &mut self.leases,
                &export.package,
                &export.operation,
                &arguments,
                key,
                CallOrigin::App,
                activated,
                foreground,
                false,
                None,
                export.present.then_some(key),
            )
            .map_err(|e| format!("{e:?}"))?;
        if !matches!(admission, Admission::Acquired(_)) {
            self.door.cancel_call(&mut self.leases, call.request_id);
            return Err("Linux provider could not acquire its lease".into());
        }
        Ok(Job {
            key,
            context: Context {
                call,
                data_dir: export.data_dir.clone(),
                cancelled: Arc::default(),
            },
            operation: export.operation.clone(),
            arguments,
        })
    }

    fn retire(&mut self, key: u64) -> bool {
        if let Some(p) = self.pending.get_mut(&key) {
            if let Some(answer) = p.answer.take() {
                p.cancelled.store(true, Ordering::Release);
                self.door.cancel_call(&mut self.leases, p.id);
                answer.discard();
                return p.present;
            }
        }
        false
    }

    fn finish(
        &mut self,
        key: u64,
        mut result: Result<Json, String>,
    ) -> Option<(Answer, Result<Value, String>)> {
        let p = self.pending.remove(&key)?;
        let answer = p.answer?;
        if let Err(e) = self.door.deliver_reply(&mut self.leases, p.id, &result) {
            self.door.cancel_call(&mut self.leases, p.id);
            result = Err(format!("module reply refused: {e:?}"));
        }
        let value = result.and_then(|value| match p.result {
            None => scalar(value),
            Some(names) => {
                let Json::Object(mut fields) = value else {
                    return Err("expected a record reply".into());
                };
                if fields.len() != names.len() {
                    return Err("unexpected field in Linux module reply".into());
                }
                names
                    .iter()
                    .map(|name| scalar(fields.remove(name).ok_or("missing reply field")?))
                    .collect::<Result<Vec<_>, _>>()
                    .map(Value::record)
            }
        });
        Some((answer, value))
    }
}

fn scalar(value: Json) -> Result<Value, String> {
    match value {
        Json::Null => Ok(Value::Unit),
        Json::String(s) => Ok(Value::from(s)),
        Json::Bool(b) => Ok(Value::Bool(b)),
        Json::Number(n) => n
            .as_f64()
            .map(Value::Number)
            .ok_or_else(|| "invalid module number".into()),
        _ => Err("unsupported Linux module result".into()),
    }
}

fn complete(shared: &Mutex<Session>, key: u64, result: Result<Json, String>) {
    let finished = shared.lock().unwrap().finish(key, result);
    if let Some((answer, result)) = finished {
        answer.give(result);
    }
}

struct Worker {
    open: Option<Box<dyn FnOnce() -> Box<dyn Service> + Send>>,
    tx: Option<SyncSender<Job>>,
    retired: Arc<AtomicBool>,
}

impl Worker {
    fn sender(&mut self, shared: Arc<Mutex<Session>>) -> Result<&SyncSender<Job>, String> {
        if self.retired.load(Ordering::Acquire) {
            return Err("Linux provider retired".into());
        }
        if let Some(open) = self.open.take() {
            let (tx, rx) = sync_channel::<Job>(CAPACITY);
            let retired = self.retired.clone();
            thread::Builder::new()
                .name("linux-module".into())
                .spawn(move || {
                    let mut factory = Some(open);
                    let mut service = None;
                    for job in rx {
                        // A retired call keeps its place until execution or dequeue has ended.
                        let reply = if job.context.cancelled() || retired.load(Ordering::Acquire) {
                            Err("Linux provider retired".into())
                        } else {
                            catch_unwind(AssertUnwindSafe(|| {
                                let instance =
                                    service.get_or_insert_with(|| factory.take().unwrap()());
                                instance.invoke(&job.context, &job.operation, &job.arguments)
                            }))
                            .unwrap_or_else(|_| {
                                retired.store(true, Ordering::Release);
                                Err("Linux provider panicked".into())
                            })
                        };
                        complete(&shared, job.key, reply);
                    }
                })
                .map_err(|e| e.to_string())?;
            self.tx = Some(tx);
        }
        self.tx
            .as_ref()
            .ok_or_else(|| "Linux provider unavailable".into())
    }
}

pub(crate) enum Notice {
    Open(Presentation),
    Cancel(u64),
}

pub(crate) struct Presentation {
    shared: Arc<Mutex<Session>>,
    pub package: String,
    pub operation: String,
    pub access: LinuxAccess,
    pub arguments: Fields,
    pub key: u64,
    cancelled: Arc<AtomicBool>,
    pub retired: Arc<AtomicBool>,
}

impl Presentation {
    pub fn live(&self) -> bool {
        !self.cancelled.load(Ordering::Acquire) && !self.retired.load(Ordering::Acquire)
    }

    pub fn finish(self, result: Result<Json, String>) {
        complete(&self.shared, self.key, result);
    }
}

pub struct Services {
    pub(crate) foreground: Arc<AtomicBool>,
    present: Option<Box<dyn Fn(Notice) -> bool + Send>>,
    shared: Arc<Mutex<Session>>,
    exports: BTreeMap<String, Export>,
    workers: BTreeMap<String, Worker>,
}

impl Services {
    pub(crate) fn connect(&mut self, send: Box<dyn Fn(Notice) -> bool + Send>) {
        self.present = Some(send);
    }

    #[cfg(feature = "providers")]
    pub(crate) fn retirement(&self, package: &str) -> Result<Arc<AtomicBool>, String> {
        self.workers
            .get(package)
            .map(|worker| worker.retired.clone())
            .ok_or_else(|| format!("missing Linux owner {package}"))
    }

    pub(crate) fn start(
        plan: &Plan,
        packages: Vec<Package>,
        grants: SessionGrants,
        app_dir: Option<&Path>,
    ) -> Result<Self, String> {
        let mut exports = BTreeMap::new();
        let mut workers = BTreeMap::new();
        let mut schemas = Vec::new();
        for Package { schema, open } in packages {
            let package = &schema.package_id;
            let access = linux_access(&schema)?;
            let slug = exact_module_schema::local::slug(package)?;
            let data_dir = app_dir.map(|dir| Arc::<Path>::from(dir.join("modules").join(slug)));
            if workers.contains_key(package) {
                return Err(format!("invalid Linux module {package}"));
            }
            for row in plan
                .modules
                .iter()
                .filter(|m| plan.str(m.package) == package)
            {
                let source = plan.str(plan.sources[row.source.0 as usize].name);
                let op = schema
                    .operations
                    .iter()
                    .find(|o| o.name == plan.str(row.declared))
                    .ok_or_else(|| format!("unlinked Linux operation {source}"))?;
                if row.live {
                    return Err(format!("unsupported Linux operation {source}"));
                }
                let mut fields = op.args.iter().map(|a| a.name.clone()).collect::<Vec<_>>();
                fields.sort();
                let result = match &op.result {
                    exact_module_schema::TypeRef::Named { name } => {
                        let shape = schema
                            .shapes
                            .iter()
                            .find(|s| s.name == *name)
                            .ok_or_else(|| format!("missing Linux result shape {name}"))?;
                        // Contract imports module shapes in field name order.
                        let mut names: Vec<_> =
                            shape.fields.iter().map(|f| f.name.clone()).collect();
                        names.sort();
                        Some(names.into())
                    }
                    _ => None,
                };
                exports.insert(
                    source.to_string(),
                    Export {
                        data_dir: data_dir.clone(),
                        package: package.clone(),
                        operation: op.name.clone(),
                        access,
                        fields,
                        present: op.affinity == ExecutionAffinity::Main,
                        result,
                    },
                );
            }
            workers.insert(
                package.clone(),
                Worker {
                    open: Some(open),
                    tx: None,
                    retired: Arc::default(),
                },
            );
            schemas.push(schema);
        }
        if exports.len() != plan.modules.len() {
            return Err("unlinked or duplicate Linux operation".into());
        }
        let mut door = ModuleDoor::new(1, 1, Target::Linux, schemas, grants, false)?;
        for id in workers.keys() {
            door.bind_package(
                id,
                "default",
                Binding::Real,
                ["core".into()].into(),
                true,
                PermissionState::Granted,
            )
            .map_err(|e| format!("{e:?}"))?;
        }
        let shared = Arc::new(Mutex::new(Session {
            door,
            leases: Default::default(),
            pending: BTreeMap::new(),
        }));
        Ok(Self {
            foreground: Arc::default(),
            present: None,
            shared,
            exports,
            workers,
        })
    }
}

impl Calls for Services {
    fn cancellable() -> bool {
        true
    }

    fn cancel(&mut self, key: u64) {
        let presented = self.shared.lock().unwrap().retire(key);
        if presented {
            if let Some(send) = &self.present {
                send(Notice::Cancel(key));
            }
        }
    }

    fn call(&mut self, source: &str, args: &[Value], answer: Answer) {
        let key = answer.key();
        let prepare = || {
            let export = self
                .exports
                .get(source)
                .ok_or("unknown Linux module operation")?;
            let fields = export.arguments(args)?;
            self.shared
                .lock()
                .unwrap()
                .admit(
                    export,
                    key,
                    fields,
                    answer.activated,
                    self.foreground.load(Ordering::Acquire),
                )
                .map(|job| (export, job))
        };
        let (export, job) = match prepare() {
            Ok(request) => request,
            Err(e) => return answer.give(Err(e)),
        };
        self.shared.lock().unwrap().pending.insert(
            key,
            Pending {
                id: job.context.call.request_id,
                present: export.present,
                cancelled: job.context.cancelled.clone(),
                answer: Some(answer),
                result: export.result.clone(),
            },
        );
        if export.present {
            let request = Presentation {
                shared: self.shared.clone(),
                package: export.package.clone(),
                access: export.access,
                operation: job.operation,
                arguments: job.arguments,
                key,
                cancelled: job.context.cancelled,
                retired: self.workers[&export.package].retired.clone(),
            };
            if !self
                .present
                .as_ref()
                .is_some_and(|send| send(Notice::Open(request)))
            {
                complete(&self.shared, key, Err("Linux editor unavailable".into()));
            }
            return;
        }
        let dispatched = self
            .workers
            .get_mut(&export.package)
            .unwrap()
            .sender(self.shared.clone())
            .and_then(|tx| {
                tx.try_send(job)
                    .map_err(|_| "Linux module dispatch unavailable".into())
            });
        if let Err(e) = dispatched {
            complete(&self.shared, key, Err(e));
        }
    }
}

impl Drop for Services {
    fn drop(&mut self) {
        let mut session = self.shared.lock().unwrap();
        for key in session.pending.keys().copied().collect::<Vec<_>>() {
            session.retire(key);
        }
        let Session { door, leases, .. } = &mut *session;
        door.destroy(leases);
    }
}
