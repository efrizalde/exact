#![cfg(feature = "ibex-carrier")]

use exact_apple_session::ibex_carrier::{
    exact_ibex_carrier_call, exact_ibex_carrier_create, exact_ibex_carrier_error,
    exact_ibex_carrier_free, exact_ibex_carrier_pump_session, AppleIbexCarrier,
};
use exact_engine_api::Reply;
use exact_js_api::EngineConfig;
use exact_js_ibex_compile::compile_module;
use exact_plan::Value;

const CONTRACT: &str = r#"
component AppleCarrierCheck
  state text = "hello"
  resource count = countChars(text) as shape number else empty()
  view
    text `Count: ${count}`
"#;

const MODULE: &str = r#"
export function countChars(text: string): number {
  if (text === "spin") {
    while (true) {}
  }
  return text.length * 2;
}
"#;

#[test]
fn apple_session_ibex_carrier_executes_precompiled_ibc_and_recovers_from_timeout() {
    let plan_bytes = contract::compile(CONTRACT)
        .expect("compile contract")
        .encode();
    let ibc = compile_module("app.ts", MODULE).expect("compile .ibc");

    // 1. Rust session-owned API + Pair C template bursts + timeout containment recovery.
    let cfg = EngineConfig {
        runaway_timeout_ms: 40,
        ..EngineConfig::default()
    };
    let mut carrier =
        AppleIbexCarrier::open(&plan_bytes, ibc.bytes.clone(), cfg).expect("open apple carrier");
    let args = Value::list(vec![Value::str("exact")]).to_bytes();
    match carrier.call("countChars", &args) {
        Reply::Called(Ok(bytes)) => {
            assert_eq!(Value::from_bytes(&bytes).unwrap(), Value::Number(10.0));
        }
        other => panic!("unexpected reply: {other:?}"),
    }

    let spin_args = Value::list(vec![Value::str("spin")]).to_bytes();
    match carrier.call("countChars", &spin_args) {
        Reply::Called(Err(failure)) => {
            assert!(
                failure.message.contains("time") || failure.message.contains("timeout"),
                "expected timeout fault, got: {}",
                failure.message
            );
        }
        other => panic!("expected timeout refusal, got {other:?}"),
    }

    // Subsequent call automatically replaces the retired runtime and succeeds.
    match carrier.call("countChars", &args) {
        Reply::Called(Ok(bytes)) => {
            assert_eq!(Value::from_bytes(&bytes).unwrap(), Value::Number(10.0));
        }
        other => panic!("expected post-timeout recovery, got {other:?}"),
    }

    // 2. C-ABI entrypoints used by Swift/Obj-C hosts.
    unsafe {
        let handle = exact_ibex_carrier_create(
            plan_bytes.as_ptr(),
            plan_bytes.len(),
            ibc.bytes.as_ptr(),
            ibc.bytes.len(),
        );
        assert!(!handle.is_null());
        let src = b"countChars";
        let mut out_ptr: *const u8 = std::ptr::null();
        let mut out_len: usize = 0;
        let ok = exact_ibex_carrier_call(
            handle,
            src.as_ptr(),
            src.len(),
            args.as_ptr(),
            args.len(),
            &mut out_ptr,
            &mut out_len,
        );
        assert!(ok, "expected C-ABI ibex call to succeed");
        let reply_bytes = std::slice::from_raw_parts(out_ptr, out_len);
        assert_eq!(Value::from_bytes(reply_bytes).unwrap(), Value::Number(10.0));

        let bad_src = b"missingExport";
        let ok_bad = exact_ibex_carrier_call(
            handle,
            bad_src.as_ptr(),
            bad_src.len(),
            args.as_ptr(),
            args.len(),
            &mut out_ptr,
            &mut out_len,
        );
        assert!(!ok_bad);
        let mut err_len = 0;
        let err_ptr = exact_ibex_carrier_error(handle, &mut err_len);
        let err_msg = std::str::from_utf8(std::slice::from_raw_parts(err_ptr, err_len)).unwrap();
        assert!(
            err_msg.contains("missingExport"),
            "unexpected error: {err_msg}"
        );
        assert!(!exact_ibex_carrier_pump_session(
            std::ptr::null_mut(),
            handle
        ));
        exact_ibex_carrier_free(handle);
    }
}

#[test]
fn ibex_carrier_pumps_session_app_calls_end_to_end() {
    use exact_apple_session::{core_engine, Session, DEFAULT_VIEWPORT};
    use exact_engine_api::Platform;
    use exact_scene::Metrics;

    struct Fixed;
    impl Platform for Fixed {
        fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
            Metrics {
                width: (text.chars().count() as f32) * size * 0.6,
                height: size * 1.2,
                baseline: size,
            }
        }
    }

    let plan_bytes = contract::compile(CONTRACT)
        .expect("compile contract")
        .encode();
    let ibc = compile_module("app.ts", MODULE).expect("compile .ibc");
    let engine = core_engine(&plan_bytes, 1, Box::new(Fixed), DEFAULT_VIEWPORT).unwrap();
    let mut session = Session::prepared::<true>(engine).unwrap();
    let mut carrier =
        AppleIbexCarrier::open(&plan_bytes, ibc.bytes, EngineConfig::default()).unwrap();

    let delivered = unsafe {
        exact_ibex_carrier_pump_session(
            (&mut session as *mut Session).cast(),
            (&mut carrier as *mut AppleIbexCarrier).cast(),
        )
    };
    assert!(delivered, "expected initial app-source call to be pumped");
    assert!(
        !unsafe {
            exact_ibex_carrier_pump_session(
                (&mut session as *mut Session).cast(),
                (&mut carrier as *mut AppleIbexCarrier).cast(),
            )
        },
        "second pump with no new calls must be idle"
    );
    let rev = session.take().expect("revision after ibex call delivery");
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&rev).unwrap();
    assert!(
        snapshot
            .tables()
            .sides
            .texts
            .values()
            .any(|(_, t)| t == "Count: 10"),
        "expected delivered ibex answer in scene texts, got {:?}",
        snapshot.tables().sides.texts
    );
}

#[cfg(target_os = "macos")]
#[test]
fn swift_ibex_carrier_host_runs_real_app_ts_off_main_thread() {
    use std::ffi::{c_char, c_void, CString};
    use std::{fs, path::Path, process::Command};

    extern "C" {
        fn dlopen(path: *const c_char, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;
        fn dlerror() -> *const c_char;
    }

    type SwiftVerify = unsafe extern "C" fn(
        *const u8,
        usize,
        *const u8,
        usize,
        *const u8,
        usize,
        *mut u8,
        usize,
    ) -> isize;

    let plan_bytes = contract::compile(
        "component Notes\n  state body = \"hi\"\n  resource out = formatNote(body) as shape string else empty()\n  view\n    text out\n",
    )
    .expect("compile notes contract")
    .encode();
    let ibc = compile_module(
        "app.ts",
        "let turns = 0;\nexport function formatNote(body: string): string { turns += 1; return `${turns}:${body.toUpperCase()}`; }\n",
    )
    .expect("compile notes app.ts");

    let dir = std::env::temp_dir().join(format!("exact-swift-ibex-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let header = dir.join("Links.h");
    fs::write(
        &header,
        "#include <stdbool.h>\n#include <stddef.h>\n#include <stdint.h>\n\
void *exact_ibex_carrier_create(const uint8_t *plan, size_t plan_len, const uint8_t *ibc, size_t ibc_len);\n\
bool exact_ibex_carrier_call(void *handle, const uint8_t *source, size_t source_len, const uint8_t *args, size_t args_len, const uint8_t **out_ptr, size_t *out_len);\n\
const uint8_t *exact_ibex_carrier_error(void *handle, size_t *out_len);\n\
void exact_ibex_carrier_free(void *handle);\n\
bool exact_ibex_carrier_pump_session(void *session, void *carrier);\n",
    )
    .unwrap();
    let harness = dir.join("Harness.swift");
    fs::write(
        &harness,
        "import Foundation\n\
@_cdecl(\"exact_swift_verify_ibex_carrier\")\n\
public func exactSwiftVerifyIbexCarrier(\n\
  _ planPtr: UnsafePointer<UInt8>, _ planLen: Int,\n\
  _ ibcPtr: UnsafePointer<UInt8>, _ ibcLen: Int,\n\
  _ argsPtr: UnsafePointer<UInt8>, _ argsLen: Int,\n\
  _ outPtr: UnsafeMutablePointer<UInt8>, _ outCap: Int\n\
) -> Int {\n\
  let host = IbexCarrierHost(\n\
    plan: Data(bytes: planPtr, count: planLen),\n\
    ibc: Data(bytes: ibcPtr, count: ibcLen))\n\
  let args = Data(bytes: argsPtr, count: argsLen)\n\
  guard let first = try? host.callSync(\"formatNote\", args: args),\n\
        let second = try? host.callSync(\"formatNote\", args: args),\n\
        first == second, first.count <= outCap\n\
  else { host.close(); return -1 }\n\
  do { _ = try host.callSync(\"missingExport\", args: args); host.close(); return -2 } catch {}\n\
  host.close()\n\
  do { _ = try host.callSync(\"formatNote\", args: args); return -3 } catch {}\n\
  first.copyBytes(to: outPtr, count: first.count)\n\
  return first.count\n\
}\n",
    )
    .unwrap();

    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let swift_host = manifest.join("swift/IbexCarrier.swift");
    let cache = manifest.join("../target/swift-cache");
    let library = dir.join("ibex_host.dylib");
    let s = |p: &Path| p.display().to_string();
    let out = Command::new("xcrun")
        .args([
            "swiftc",
            "-emit-library",
            "-parse-as-library",
            "-module-name",
            "ExactIbexHostCheck",
            "-Xlinker",
            "-undefined",
            "-Xlinker",
            "dynamic_lookup",
        ])
        .args(["-import-objc-header", &s(&header)])
        .args(["-module-cache-path", &s(&cache), "-o", &s(&library)])
        .args([s(&swift_host), s(&harness)])
        .output()
        .expect("xcrun swiftc runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let args = Value::list(vec![Value::str("hello")]).to_bytes();
    let mut reply = vec![0u8; 256];
    let n = unsafe {
        let handle = dlopen(CString::new(s(&library)).unwrap().as_ptr(), 2);
        if handle.is_null() {
            let err = dlerror();
            let msg = if err.is_null() {
                "unknown dlopen error".to_owned()
            } else {
                std::ffi::CStr::from_ptr(err).to_string_lossy().into_owned()
            };
            panic!("Swift ibex dylib loads: {msg}");
        }
        let sym = dlsym(
            handle,
            CString::new("exact_swift_verify_ibex_carrier")
                .unwrap()
                .as_ptr(),
        );
        assert!(!sym.is_null(), "Swift ibex entrypoint resolves");
        let verify: SwiftVerify = std::mem::transmute(sym);
        verify(
            plan_bytes.as_ptr(),
            plan_bytes.len(),
            ibc.bytes.as_ptr(),
            ibc.bytes.len(),
            args.as_ptr(),
            args.len(),
            reply.as_mut_ptr(),
            reply.len(),
        )
    };
    let _ = fs::remove_dir_all(&dir);
    assert!(n > 0, "Swift IbexCarrierHost verification failed: {n}");
    assert_eq!(
        Value::from_bytes(&reply[..n as usize]).unwrap(),
        Value::str("1:HELLO")
    );
}

#[test]
fn chained_http_reply_triggers_dependent_ibex_carrier_resource_and_applier_pumps_in_take() {
    use exact_engine_api::{Engine, Reply};

    unsafe extern "C" fn measure_stub(
        _: *const u8,
        len: usize,
        _: f32,
        _: f32,
        out: *mut exact_scene::Metrics,
    ) {
        *out = exact_scene::Metrics {
            width: (len as f32) * 8.0,
            height: 20.0,
            baseline: 16.0,
        };
    }

    let contract_src = r#"
type Payload = {
  count: number,
}
type Summary = {
  label: string,
}
source fetchCount() -> Payload:
  url "http://127.0.0.1:4747/count"

component App:
  resource payload = fetchCount() as shape Payload else empty()
  resource summary = formatCount(payload.count) as shape Summary else empty()
  view:
    text summary.label
"#;
    let ts_src = r#"
export function formatCount(count: number): { label: string } {
  return { label: `items=${count}` };
}
"#;
    let plan_bytes = contract::compile(contract_src).expect("compile").encode();
    let ibc = compile_module("app.ts", ts_src).expect("compile ibc");
    let raw = unsafe {
        exact_apple_session::exact_session_create(
            plan_bytes.as_ptr(),
            plan_bytes.len(),
            1,
            390.0,
            844.0,
            16.0,
            Some(measure_stub),
            std::ptr::null_mut(),
        )
    };
    assert!(!raw.is_null());
    let session = unsafe { &mut *raw.cast::<exact_apple_session::Session>() };
    assert!(session.open("/"));
    let mut carrier =
        AppleIbexCarrier::open(&plan_bytes, ibc.bytes, EngineConfig::default()).unwrap();

    // Initial pump answers formatCount(0) before HTTP arrives.
    assert!(exact_apple_session::ibex_carrier::pump_session_calls(
        session,
        &mut carrier
    ));
    let rev1 = session.take().expect("initial revision");
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&rev1).unwrap();
    assert!(
        snapshot
            .tables()
            .sides
            .texts
            .values()
            .any(|(_, t)| t == "items=0"),
        "expected initial ibex output 'items=0', got {:?}",
        snapshot.tables().sides.texts
    );
    let ack1 = exact_engine_api::Acknowledgement {
        session: rev1.header.session,
        revision: rev1.header.revision,
        generation: rev1.header.generation,
    };
    assert!(session.acknowledge_revision(ack1));

    // Deliver the async HTTP reply; this schedules a chained app-source call to formatCount(7).
    let work = session.engine().unwrap().take_work();
    assert_eq!(work.len(), 1);
    let verdict = session.engine().unwrap().deliver(
        &work[0].capability,
        Reply::Response {
            status: 200,
            headers: vec![],
            body: br#"{"count":7}"#.to_vec(),
        },
    );
    assert_eq!(verdict, exact_engine_api::Verdict::Accepted);

    // Pumping ibex-carrier before taking the next revision answers the chained call.
    assert!(
        exact_apple_session::ibex_carrier::pump_session_calls(session, &mut carrier),
        "dependent app.ts resource must be pumped after HTTP delivery"
    );
    let rev2 = session
        .take()
        .expect("revision after HTTP + chained ibex pump");
    assert!(rev2.header.revision > rev1.header.revision);
    snapshot.apply(&rev2).unwrap();
    assert!(
        snapshot
            .tables()
            .sides
            .texts
            .values()
            .any(|(_, t)| t == "items=7"),
        "expected chained ibex output 'items=7' after HTTP delivery, got {:?}",
        snapshot.tables().sides.texts
    );

    // Source contract: ApplierTake.swift must call pumpIbexCarrier(self) inside take() after the
    // acknowledgement/session guard, rearm the host wake unconditionally afterward (so newly
    // enabled tasks are armed even without a visual revision), and run before both
    // exact_canvas_take and exact_session_take.
    let applier_take = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/swift/ApplierTake.swift"
    ))
    .unwrap();
    let take_body = applier_take
        .split("func take() {")
        .nth(1)
        .expect("func take()");
    let guard_pos = take_body
        .find("guard acknowledgement == nil, let session = session else")
        .expect("take() must guard acknowledgement and session");
    let pump_pos = take_body
        .find("pumpIbexCarrier(self)")
        .expect("take() must pump ibex carrier");
    let canvas_take_pos = take_body
        .find("exact_canvas_take(session)")
        .expect("exact_canvas_take(session)");
    let session_take_pos = take_body
        .find("exact_session_take(session)")
        .expect("exact_session_take(session)");
    let between_pump_and_take = &take_body[pump_pos..canvas_take_pos];
    let post_pump_rearm = between_pump_and_take.contains("rearmWakeIfClock()")
        || between_pump_and_take.contains("wake.rearm(self)");
    assert!(
        guard_pos < pump_pos
            && pump_pos < canvas_take_pos
            && pump_pos < session_take_pos
            && post_pump_rearm,
        "pumpIbexCarrier(self) must run after acknowledgement/session guard, rearm wake after pump, and run before exact_canvas_take / exact_session_take"
    );

    unsafe {
        exact_apple_session::exact_session_free(raw);
    }
}

#[cfg(any(target_os = "macos", feature = "app-modules"))]
fn worker_session(plan: &[u8]) -> exact_apple_session::Session {
    use exact_apple_session::{core_engine, Session, DEFAULT_VIEWPORT};
    use exact_engine_api::Platform;
    use exact_scene::Metrics;

    struct Fixed;
    impl Platform for Fixed {
        fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
            Metrics {
                width: text.len() as f32 * size,
                height: size,
                baseline: size,
            }
        }
    }
    Session::prepared::<true>(core_engine(plan, 1, Box::new(Fixed), DEFAULT_VIEWPORT).unwrap())
        .unwrap()
}

#[cfg(target_os = "macos")]
#[test]
fn mac_worker_wakes_the_owner_and_delivers_a_typed_reply() {
    use exact_apple_session::{
        mac_calls::{
            exact_mac_calls_close, exact_mac_calls_idle, exact_mac_calls_pump,
            exact_mac_calls_start,
        },
        Session,
    };
    use std::{ffi::c_void, sync::mpsc, thread, time::Duration};

    type Signal = mpsc::Sender<thread::ThreadId>;
    unsafe extern "C" fn wake(ctx: *mut c_void, _refused: bool) {
        let _ = (&*ctx.cast::<Signal>()).send(thread::current().id());
    }
    unsafe extern "C" fn release(ctx: *mut c_void) {
        drop(Box::from_raw(ctx.cast::<Signal>()));
    }

    let plan = contract::compile(CONTRACT).unwrap().encode();
    let ibc = compile_module("app.ts", MODULE).unwrap().bytes;
    let (tx, rx) = mpsc::channel::<thread::ThreadId>();
    let worker = unsafe {
        exact_mac_calls_start(
            plan.as_ptr(),
            plan.len(),
            ibc.as_ptr(),
            ibc.len(),
            std::ptr::null(),
            Box::into_raw(Box::new(tx)).cast(),
            wake,
            release,
        )
    };
    assert!(!worker.is_null());
    let mut session = worker_session(&plan);
    let ptr = (&mut session as *mut Session).cast();
    let pump = || assert!(unsafe { exact_mac_calls_pump(worker, ptr) });
    assert!(unsafe { exact_mac_calls_idle(worker) });
    pump();
    assert!(!unsafe { exact_mac_calls_idle(worker) });
    let worker_id = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_ne!(worker_id, thread::current().id());
    pump();
    pump();
    assert!(unsafe { exact_mac_calls_idle(worker) });
    unsafe { exact_mac_calls_close(worker) };
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    // A corrupt update must signal launch failure before any app call is requested.
    unsafe extern "C" fn refused(ctx: *mut c_void, failed: bool) {
        if failed {
            wake(ctx, failed)
        }
    }
    let (tx, rx) = mpsc::channel::<thread::ThreadId>();
    let bad = unsafe {
        exact_mac_calls_start(
            plan.as_ptr(),
            plan.len(),
            ibc.as_ptr(),
            1,
            std::ptr::null(),
            Box::into_raw(Box::new(tx)).cast(),
            refused,
            release,
        )
    };
    assert!(!bad.is_null());
    let result = rx.recv_timeout(Duration::from_secs(5));
    unsafe { exact_mac_calls_close(bad) };
    result.expect("invalid bytecode must not count as a healthy launch");
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&session.take().unwrap()).unwrap();
    assert!(snapshot
        .tables()
        .sides
        .texts
        .values()
        .any(|(_, s)| s == "Count: 10"));
}

#[cfg(feature = "app-modules")]
#[test]
fn nested_imports_finish_while_the_scene_and_ordinary_replies_wait() {
    use exact_apple_session::{
        app_modules::{exact_app_modules_live, exact_app_modules_reply, exact_app_modules_take},
        mac_calls::{
            exact_mac_calls_close, exact_mac_calls_idle, exact_mac_calls_pump,
            exact_mac_calls_start, exact_mac_calls_transfer,
        },
        Session,
    };
    use exact_engine_api::{Acknowledgement, Engine};
    use exact_plan::{builder::PlanBuilder, TypeKind};
    use std::{ffi::c_void, ptr::null_mut, sync::mpsc, time::Duration};

    type Signal = mpsc::Sender<bool>;
    unsafe extern "C" fn wake(ctx: *mut c_void, refused: bool) {
        let _ = (&*ctx.cast::<Signal>()).send(refused);
    }
    unsafe extern "C" fn release(ctx: *mut c_void) {
        drop(Box::from_raw(ctx.cast::<Signal>()));
    }
    type Starts = Vec<(u64, Vec<u8>)>;
    unsafe extern "C" fn start(
        ctx: *mut c_void,
        id: u64,
        _: u64,
        _: u64,
        _: u64,
        _: bool,
        target: *const u8,
        len: usize,
        _: *const u8,
        _: usize,
    ) {
        let name = std::slice::from_raw_parts(target, len).to_vec();
        (*ctx.cast::<Starts>()).push((id, name));
    }
    unsafe extern "C" fn cancel(ctx: *mut c_void, id: u64) {
        (*ctx.cast::<Starts>()).push((id, b"cancelled".to_vec()));
    }
    fn raw(session: &mut Session) -> *mut c_void {
        (session as *mut Session).cast()
    }
    fn take(session: &mut Session) -> Starts {
        let mut starts = Starts::new();
        let ctx = (&mut starts as *mut Starts).cast();
        unsafe { exact_app_modules_take(raw(session), ctx, false, start, cancel) };
        starts
    }

    let contract = r#"
component App:
  resource label = title() as shape string else empty()
  resource count = write() as shape number else empty()
  view:
    text `${label}: ${count}`
"#;
    let mut builder = PlanBuilder::from_plan(contract::compile(contract).unwrap());
    let number = builder.primitive(TypeKind::Number);
    let stamp = builder.source("stamp", &[], number);
    builder.module(
        stamp,
        ("probe", "local/probe"),
        "stamp",
        true,
        false,
        "",
        "",
        "",
    );
    let plan = builder.finish().unwrap().encode();
    // The local import bridge needs only one outstanding promise for this loop.
    let source = r#"
let finish;
function stamp() {
  __exact_turn_host("local/probe#stamp", "{}");
  return new Promise(resolve => { finish = resolve; });
}
export function __exactLocalPump() {
  const reply = __exact_turn_host("poll", "");
  if (!reply) return false;
  finish(Number(reply.slice(reply.indexOf(":+") + 2)));
  return true;
}
export function title() { return "Saved"; }
export async function write() {
  let total = 0;
  for (let i = 0; i < 6; i++) total += await stamp();
  return total;
}
"#;
    let ibc = compile_module("app.ts", source).unwrap().bytes;
    let mut session = worker_session(&plan);
    let (tx, rx) = mpsc::channel::<bool>();
    let worker = unsafe {
        exact_mac_calls_start(
            plan.as_ptr(),
            plan.len(),
            ibc.as_ptr(),
            ibc.len(),
            null_mut(),
            Box::into_raw(Box::new(tx)).cast(),
            wake,
            release,
        )
    };
    assert!(!worker.is_null());
    let wait = || assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(false));
    assert!(take(&mut session).is_empty());
    assert!(!unsafe { exact_mac_calls_transfer(worker, raw(&mut session)) });
    assert!(unsafe { exact_mac_calls_pump(worker, raw(&mut session)) });
    let revision = session.take().unwrap();
    let mut snapshot = exact_scene::Snapshot::default();
    snapshot.apply(&revision).unwrap();
    let before = session.engine().unwrap().next_turn_index();

    // The first wake also carries title's ordinary reply. No engine pump until acknowledgement.
    for value in 1..=6 {
        wait();
        assert!(!unsafe { exact_mac_calls_transfer(worker, null_mut()) });
        assert!(unsafe { exact_mac_calls_transfer(worker, raw(&mut session)) });
        assert!(!unsafe { exact_mac_calls_transfer(null_mut(), raw(&mut session)) });
        // The last normal pump can leave an import in the inbox ahead of its wake.
        assert!(unsafe { exact_mac_calls_transfer(worker, raw(&mut session)) });
        let starts = take(&mut session);
        let [(id, target)] = starts.as_slice() else {
            panic!("expected one import at step {value}, got {starts:?}");
        };
        assert_eq!(target, b"local/probe.stamp");
        assert!(unsafe { exact_app_modules_live(raw(&mut session), *id) });
        let body = value.to_string();
        assert!(!unsafe {
            exact_app_modules_reply(raw(&mut session), *id, true, body.as_ptr(), body.len())
        });
        assert!(!unsafe { exact_app_modules_live(raw(&mut session), *id) });
        assert_eq!(session.engine().unwrap().next_turn_index(), before);
    }
    wait();
    assert!(!unsafe { exact_mac_calls_transfer(worker, raw(&mut session)) });
    assert!(!unsafe { exact_mac_calls_idle(worker) });
    assert_eq!(session.engine().unwrap().next_turn_index(), before);
    assert!(session.acknowledge_revision(Acknowledgement {
        session: revision.header.session,
        revision: revision.header.revision,
        generation: revision.header.generation,
    }));
    assert!(unsafe { exact_mac_calls_pump(worker, raw(&mut session)) });
    assert!(unsafe { exact_mac_calls_idle(worker) });
    unsafe { exact_mac_calls_close(worker) };
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    // close clears the Swift handle. A late wake must never use the freed address.
    assert!(!unsafe { exact_mac_calls_transfer(null_mut(), raw(&mut session)) });
    snapshot.apply(&session.take().unwrap()).unwrap();
    assert!(snapshot
        .tables()
        .sides
        .texts
        .values()
        .any(|(_, text)| text == "Saved: 21"));
}
