use exact_plan::Value;
use exact_web_bake::{Module, Refusal, Work};

fn module(wat: &str) -> Result<Module, Refusal> {
    let bytes = wat::parse_str(wat).unwrap();
    wasmparser::Validator::new().validate_all(&bytes).unwrap();
    Module::compile(&bytes, &Work::default())
}

#[test]
fn seeded_module_admission_refuses_each_forbidden_feature() {
    for (wasm, id, detail) in [
        (
            r#"(module (import "host" "clock" (func)))"#,
            "web.rust-bake-imports",
            "host.clock",
        ),
        (
            "(module (func) (start 0))",
            "web.rust-bake-start",
            "start function",
        ),
        ("(module (memory 1))", "web.rust-bake-memory", "maximum"),
        ("(module (memory 1 1025))", "web.rust-bake-memory", "64 MiB"),
        (
            "(module (memory 1 1) (table 1 funcref))",
            "web.rust-bake-table",
            "maximum",
        ),
    ] {
        let error = module(wasm).err().expect("forbidden module admitted");
        assert_eq!(error.id, id);
        assert!(error.detail.contains(detail), "{error:?}");
        println!("{id}: {}", error.detail);
    }
}

const REPLY: &str = r#"(module
    (memory (export "memory") 1 1)
    (table 1 1 funcref)
    (func (export "open") (result i32) i32.const 0)
    (func (export "alloc") (param i32) (result i32) i32.const 4096)
    (func (export "free") (param i32 i32))
    (global $calls (mut i32) (i32.const 0))
    (data (i32.const 0) "\01\00")
    (func (export "answer") (param i32 i32 i32) (result i64)
        global.get $calls
        i32.const 1
        i32.add
        global.set $calls
        BODY
    )
)"#;

fn fixture(body: &str) -> Module {
    assert_eq!(REPLY.matches("BODY").count(), 1);
    module(&REPLY.replacen("BODY", body, 1)).unwrap()
}

fn call(name: &str) -> Vec<u8> {
    Value::record(vec![Value::str(name), Value::list(vec![])]).to_bytes()
}

#[test]
fn seeded_preview_refuses_history_trailing_bytes_and_fuel_exhaustion() {
    let request = call("countLetters");
    let work = Work::default();
    let clean = fixture("i64.const 8589934592");
    let mut batch = clean.batch(&work);
    batch.evaluate(&request).unwrap();
    batch.finish().unwrap();
    for (body, id) in [
        (
            "i32.const 1 global.get $calls i32.const 1 i32.gt_u i32.store8 i64.const 8589934592",
            "web.rust-bake-history",
        ),
        ("i64.const 12884901888", "web.rust-bake-reply"),
        ("loop br 0 end unreachable", "web.rust-bake-execution"),
    ] {
        let seed = fixture(body);
        let mut batch = seed.batch(&work);
        let error = batch
            .evaluate(&request)
            .and_then(|_| batch.finish())
            .unwrap_err();
        assert_eq!(error.id, id, "{error:?}");
        assert_eq!(error.source.as_deref(), Some("countLetters"), "{error:?}");
        println!("{id}: {}", error.detail);
    }
}

#[cfg(debug_assertions)]
#[test]
fn seeded_work_acceptance_refuses_extra_instantiation() {
    fn check(tuples: usize, counts: [usize; 3]) -> Result<(), [usize; 3]> {
        (counts == [1, 1, tuples]).then_some(()).ok_or(counts)
    }

    use std::io::Write;
    use std::process::{Command, Stdio};
    use std::time::Instant;

    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/web-fixture/data")
        .canonicalize()
        .unwrap();
    let input = tempfile::tempdir().unwrap();
    std::fs::copy(fixture.join("app.rust.json"), input.path().join("app.json")).unwrap();
    let contract = input.path().join("app.contract");

    for (mode, tuples) in [("plan", 1), ("plan", 8), ("plan", 64), ("queries", 2)] {
        let mut app = String::from("component App\n");
        for tuple in 1..=tuples {
            let value = "b".repeat(tuple);
            app.push_str(&format!(
                "  resource answer{tuple} = countOtherLetters(\"{value}\") as shape number\n"
            ));
        }
        app.push_str("  resource repeat = countOtherLetters(\"b\") as shape number\n");
        app.push_str("  view\n    main\n      text \"${repeat}\"\n");
        for tuple in 1..=tuples {
            app.push_str(&format!("      text \"${{answer{tuple}}}\"\n"));
        }
        std::fs::write(&contract, app).unwrap();
        let plan = contract::compile_path(&contract).unwrap();

        let start = Instant::now();
        let mut child = Command::new(env!("CARGO_BIN_EXE_exact-web-bake"))
            .arg(mode)
            .arg(&fixture)
            .arg("web-fixture-rust-data")
            .env("EXACT_WEB_BAKE_TRACE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(&plan.encode())
            .unwrap();
        let result = child.wait_with_output().unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
        let mut output = result.stdout.splitn(2, |byte| *byte == b'\n');
        let digest: String = serde_json::from_slice(output.next().unwrap()).unwrap();
        assert_eq!(digest.len(), 64);
        let baked = exact_plan::Plan::decode(output.next().unwrap()).unwrap();
        if mode == "queries" {
            assert_eq!(baked.resources.len(), tuples + 1);
            for (row, count) in baked.resources.iter().zip([1, 2, 1]) {
                let args = Value::list(vec![Value::from("b".repeat(count))]);
                assert_eq!(baked.bytes(row.initial_args), args.to_bytes());
                assert_eq!(
                    baked.bytes(row.initial),
                    Value::Number(count as f64).to_bytes()
                );
            }
        } else {
            assert!(baked.resources.is_empty());
            assert!(baked.derives.len() > tuples);
        }
        let trace = String::from_utf8(result.stderr).unwrap();
        let final_record: serde_json::Value =
            serde_json::from_str(trace.lines().last().unwrap()).unwrap();
        let counts = serde_json::from_value(final_record["work"].clone()).unwrap();
        assert_eq!(check(tuples, counts), Ok(()));
        println!(
            "RUST_BAKE_WORK tuples={tuples} counts={counts:?} elapsed_us={}",
            start.elapsed().as_micros()
        );

        let work = Work::default();
        work.built();
        assert_eq!(REPLY.matches("BODY").count(), 1);
        let bytes = wat::parse_str(REPLY.replacen("BODY", "i64.const 8589934592", 1)).unwrap();
        let module = Module::compile(&bytes, &work).unwrap();
        let mut batch = module.batch(&work);
        for tuple in 0..tuples {
            batch.evaluate(&call(&tuple.to_string())).unwrap();
        }
        batch.finish().unwrap();
        assert_eq!(check(tuples, work.counts()), Ok(()));
        let mut extra = module.batch(&work);
        extra.evaluate(&call("extra")).unwrap();
        extra.finish().unwrap();
        assert_eq!(check(tuples, work.counts()), Err([1, 1, tuples + 1]));
        println!("RUST_BAKE_SEED tuples={tuples} refused={:?}", work.counts());
    }
}
