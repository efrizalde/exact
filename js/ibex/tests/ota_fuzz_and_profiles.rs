//! LLP 1208 D5 Bar 3, 6, and 8 verification:
//! - `requires` runtime profile enforcement (`requires ⊆ target_profile`).
//! - Source-mapped JS/TS stack traces preserving file, line, and column frames.
//! - Deterministic Unix-epoch host clock (`Date.now()` / `new Date()`) across Pair C template resets.
//! - Seam semantic parity on getters, mutated shapes, and thrown exceptions.

use exact_js_api::{
    BytecodeFormat, CallSignature, CompiledModule, EngineConfig, JsEngine, RuntimeFault,
    StatelessGrants,
};
use exact_js_ibex::{verify_ibc_bytes, IbexEngine};
use exact_js_ibex_compile::compile_module;
use exact_js_value::slab::{
    encode_rows_with_meta, ColumnKind, RowMeta as ValueRowMeta, SlabLayout, StringOffsetUnit,
};
use exact_js_value::Shape;
use exact_plan::Value as PlanValue;
use ibex_bc::{CapManifest, FuncBuild, ModuleBuilder, Opcode, PROFILE_INTL};
use ibex_compile::{compile_module_with_exports, CompileOptions};
use ibex_seam::slab::{SharedBytes, SlabFieldKind, StringOffsetMode, TypedSlab, TypedSlabSchema};
use ibex_vm::modules_rt::RuntimeProfile;
use std::rc::Rc;

#[test]
fn seeded_mismatched_ibc_profile_refused_before_execution() {
    // A valid `.ibc` module with `requires = PROFILE_INTL` (malformed artifacts are
    // `ibc_fuzz.rs`'s).
    let mut mb = ModuleBuilder::new();
    let entry_name = mb.intern_string("<entry>");
    mb.set_cap_manifest(CapManifest {
        required_profiles: PROFILE_INTL,
        capabilities: Vec::new(),
    });
    let code = vec![Opcode::RetUndef as u8];
    let fid = mb.add_function(FuncBuild {
        name_str: entry_name,
        num_regs: 1,
        num_params: 0,
        num_upvalues: 0,
        num_ics: 0,
        flags: 0,
        code,
        handlers: Vec::new(),
    });
    mb.set_entry(fid.into());
    let intl_mod = CompiledModule {
        name: "intl_req.ibc".into(),
        format: BytecodeFormat::Ibex,
        bytes: mb.finish().into(),
    };

    // Core-only VM MUST refuse loading the module BEFORE any bytecode runs.
    let mut core_engine = IbexEngine::new(EngineConfig::default())
        .expect("core engine")
        .with_runtime_profile(RuntimeProfile::CORE);
    let err = core_engine
        .call_stateless(&intl_mod, "run", &[], None)
        .expect_err("core profile must refuse PROFILE_INTL module");
    match err {
        RuntimeFault::InvalidBytecode { detail } => {
            assert!(
                detail.contains("missing runtime profile") && detail.contains("intl"),
                "expected missing intl profile refusal, got: {detail}"
            );
        }
        other => panic!("expected InvalidBytecode profile refusal, got: {other:?}"),
    }

    // Profile with PROFILE_INTL accepts module load (fails only because export `run` is absent).
    let mut intl_engine = IbexEngine::new(EngineConfig::default())
        .expect("intl engine")
        .with_runtime_profile(RuntimeProfile::new(PROFILE_INTL));
    let err2 = intl_engine
        .call_stateless(&intl_mod, "run", &[], None)
        .expect_err("module has no export run");
    assert!(
        !matches!(err2, RuntimeFault::InvalidBytecode { .. }),
        "module must pass profile verification when PROFILE_INTL is enabled; got {err2:?}"
    );
}

#[test]
fn source_mapped_typescript_stack_traces_preserve_file_line_and_col() {
    let ts_src = r#"function innerBoom(label: string): never {
    throw new Error("boom:" + label);
}
function middleStep(x: string): string {
    return innerBoom(x);
}
export function run(x: string): string {
    try {
        return middleStep(x);
    } catch (e: any) {
        return String(e && e.stack ? e.stack : e);
    }
}
"#;
    let module = compile_module("app/logic.ts", ts_src).expect("compile_module");
    let mut engine = IbexEngine::new(EngineConfig::default()).expect("engine");
    let out = engine
        .call_stateless(&module, "run", &[PlanValue::str("disk")], None)
        .expect("call catches and returns stack");
    let decoded = PlanValue::from_bytes(&out.value_bytes).expect("decode reply");
    let stack = decoded.as_str().expect("string stack");
    assert!(
        stack.contains("Error: boom:disk"),
        "missing error message in stack: {stack}"
    );
    assert!(
        stack.contains("innerBoom") && stack.contains("middleStep"),
        "missing function names in stack: {stack}"
    );
    assert!(
        stack.contains("app/logic.ts:2:"),
        "missing source-mapped file:line:col in stack: {stack}"
    );
}

#[test]
fn deterministic_unix_epoch_host_clock_survives_pair_c_template_resets() {
    let module = compile_module(
        "clock.ts",
        r#"
        export function run(): string {
            return Date.now() + "|" + new Date().toISOString();
        }
        "#,
    )
    .expect("compile clock")
    .with_grants(StatelessGrants::CLOCK);
    let fixed_ms = 1_700_000_000_000i64; // 2023-11-14T22:13:20.000Z
    let mut engine = IbexEngine::new(EngineConfig::default())
        .expect("engine")
        .with_fixed_now_ms(fixed_ms);

    for _ in 0..5 {
        let out = engine
            .call_stateless(&module, "run", &[], None)
            .expect("clock call");
        assert!(engine.last_used_template());
        let decoded = PlanValue::from_bytes(&out.value_bytes).expect("decode");
        assert_eq!(
            decoded.as_str(),
            Some("1700000000000|2023-11-14T22:13:20.000Z")
        );
    }

    // Advance the deterministic clock and verify the next template-reset call observes it.
    engine.set_fixed_now_ms(Some(fixed_ms + 60_000));
    let out = engine
        .call_stateless(&module, "run", &[], None)
        .expect("advanced clock call");
    assert!(engine.last_used_template());
    let decoded = PlanValue::from_bytes(&out.value_bytes).expect("decode");
    assert_eq!(
        decoded.as_str(),
        Some("1700000060000|2023-11-14T22:14:20.000Z")
    );
}

#[test]
fn seam_parity_getter_exception_and_mutated_shape() {
    let module = compile_module(
        "parity.ts",
        r#"
        export function run(mode: string): any {
            if (mode === "getter_throws") {
                return {
                    get value() {
                        throw new RangeError("getter-boom");
                    }
                };
            }
            const o: any = { a: 1, b: "ok" };
            delete o.a;
            o.c = true;
            o.a = 42;
            return o;
        }
        "#,
    )
    .expect("compile parity");
    let mut engine = IbexEngine::new(EngineConfig::default()).expect("engine");

    // 1. Throwing getter propagates cleanly through ordinary [[Get]] in seam reply encoding.
    let sig = CallSignature {
        args: vec![Shape::String],
        result: Some(Shape::record(vec![("value".into(), Shape::Number)])),
    };
    let err = engine
        .call_stateless(
            &module,
            "run",
            &[PlanValue::str("getter_throws")],
            Some(&sig),
        )
        .expect_err("throwing getter must propagate error");
    assert!(
        err.to_string().contains("getter-boom"),
        "expected getter exception detail, got: {err}"
    );

    // 2. Dictionary/mutated shape reads match declared fields accurately.
    let mut_sig = CallSignature {
        args: vec![Shape::String],
        result: Some(Shape::record(vec![
            ("a".into(), Shape::Number),
            ("b".into(), Shape::String),
        ])),
    };
    let out = engine
        .call_stateless(
            &module,
            "run",
            &[PlanValue::str("mutated_shape")],
            Some(&mut_sig),
        )
        .expect("mutated shape read");
    let decoded = PlanValue::from_bytes(&out.value_bytes).expect("decode");
    assert_eq!(
        decoded,
        PlanValue::record(vec![PlanValue::Number(42.0), PlanValue::str("ok")])
    );
}

#[test]
fn source_map_v3_vlq_remaps_minified_bundle_frames_to_original_ts() {
    // Explicit and inline ECMA-426 source maps for a single-line bundle.
    fn vlq(n: i64) -> String {
        const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut v = if n < 0 { ((-n) << 1) | 1 } else { n << 1 } as u64;
        let mut out = String::new();
        loop {
            let mut digit = (v & 31) as usize;
            v >>= 5;
            if v > 0 {
                digit |= 32;
            }
            out.push(B64[digit] as char);
            if v == 0 {
                break;
            }
        }
        out
    }
    fn b64_encode(input: &[u8]) -> String {
        const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in input.chunks(3) {
            let b0 = chunk[0] as u32;
            let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
            let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
            let n = (b0 << 16) | (b1 << 8) | b2;
            out.push(B64[((n >> 18) & 63) as usize] as char);
            out.push(B64[((n >> 12) & 63) as usize] as char);
            out.push(if chunk.len() > 1 {
                B64[((n >> 6) & 63) as usize] as char
            } else {
                '='
            });
            out.push(if chunk.len() > 2 {
                B64[(n & 63) as usize] as char
            } else {
                '='
            });
        }
        out
    }

    let bundle = "function innerFail(){throw new Error(\"mapped-boom\");}export function run(){try{innerFail();}catch(e){return String(e.stack);}}";
    // Map gen col 0 -> src 0, orig line 41 (1-based 42), orig col 4 (1-based 5).
    let seg_explicit = format!("{}{}{}{}", vlq(0), vlq(0), vlq(41), vlq(4));
    let explicit_map = format!(
        r#"{{"version":3,"sources":["src/handler.ts"],"names":[],"mappings":"{seg_explicit}"}}"#
    );
    let opts = CompileOptions {
        filename: "dist/bundle.js".into(),
        return_module_namespace: true,
        source_map: Some(explicit_map),
        ..CompileOptions::default()
    };
    let mod_explicit = CompiledModule {
        name: opts.filename.clone(),
        format: BytecodeFormat::Ibex,
        bytes: compile_module_with_exports(bundle, &opts)
            .expect("compile with explicit source map"),
    };
    let mut engine = IbexEngine::new(EngineConfig::default()).expect("engine");
    let out = engine
        .call_stateless(&mod_explicit, "run", &[], None)
        .expect("call succeeds");
    let decoded = PlanValue::from_bytes(&out.value_bytes).expect("decode");
    let stack = decoded.as_str().expect("string stack");
    assert!(
        stack.contains("src/handler.ts:42:5"),
        "expected explicit Source Map v3 frame src/handler.ts:42:5, got: {stack}"
    );

    // 2. Inline data-URI sourceMappingURL parsed automatically by compile_module.
    let seg_inline = format!("{}{}{}{}", vlq(0), vlq(0), vlq(18), vlq(8));
    let inline_map = format!(
        r#"{{"version":3,"sources":["src/inline.ts"],"names":[],"mappings":"{seg_inline}"}}"#
    );
    let inline_src = format!(
        "{bundle}\n//# sourceMappingURL=data:application/json;base64,{}\n",
        b64_encode(inline_map.as_bytes())
    );
    let mod_inline = compile_module("dist/inline.js", &inline_src).expect("compile inline map");
    let out2 = engine
        .call_stateless(&mod_inline, "run", &[], None)
        .expect("call succeeds");
    let decoded2 = PlanValue::from_bytes(&out2.value_bytes).expect("decode");
    let stack2 = decoded2.as_str().expect("string stack");
    assert!(
        stack2.contains("src/inline.ts:19:9"),
        "expected inline Source Map v3 frame src/inline.ts:19:9, got: {stack2}"
    );
}

#[test]
fn hardened_ibc_verifier_refuses_unknown_flags_pool_overflow_and_odd_utf16() {
    let valid = compile_module(
        "hardened.ts",
        r#"export function run(): string { return "café 🚀"; }"#,
    )
    .expect("compile hardened");
    assert!(verify_ibc_bytes(&valid.bytes).is_ok());

    // 1. Unknown header flag bit (offset 6..8 is u16 flags).
    let mut bad_flags = valid.bytes.to_vec();
    let flags = u16::from_le_bytes([bad_flags[6], bad_flags[7]]) | 0x0080;
    bad_flags[6..8].copy_from_slice(&flags.to_le_bytes());
    let err = verify_ibc_bytes(&bad_flags).expect_err("unknown flags must be refused");
    assert!(
        matches!(err, RuntimeFault::InvalidBytecode { ref detail } if detail.contains("header.flags")),
        "unexpected error for bad flags: {err:?}"
    );

    // 2. Oversized num_consts (> 65536) at header offset 28..32.
    let mut bad_consts = valid.bytes.to_vec();
    bad_consts[28..32].copy_from_slice(&65_537u32.to_le_bytes());
    let err = verify_ibc_bytes(&bad_consts).expect_err("pool > 65536 must be refused");
    assert!(
        matches!(err, RuntimeFault::InvalidBytecode { ref detail } if detail.contains("header.pool_limit")),
        "unexpected error for pool overflow: {err:?}"
    );

    // 3. Odd byte length on a UTF-16 string entry.
    let mut odd_utf16 = valid.bytes.to_vec();
    let strings_off = u32::from_le_bytes(odd_utf16[16..20].try_into().unwrap()) as usize;
    let num_strings = u32::from_le_bytes(odd_utf16[20..24].try_into().unwrap()) as usize;
    let mut mutated = false;
    // After the overflow count and data length, one directory word per string: a UTF-16
    // bit, a 23-bit offset and an 8-bit byte length (255 names an overflow entry).
    for i in 0..num_strings {
        let entry_off = strings_off + 8 + i * 4;
        let word = u32::from_le_bytes(odd_utf16[entry_off..entry_off + 4].try_into().unwrap());
        let byte_len = word >> 24;
        if word & 1 != 0 && (2..255).contains(&byte_len) {
            let odd = (word & 0x00ff_ffff) | ((byte_len - 1) << 24);
            odd_utf16[entry_off..entry_off + 4].copy_from_slice(&odd.to_le_bytes());
            mutated = true;
            break;
        }
    }
    assert!(
        mutated,
        "expected at least one UTF-16 string in compiled module"
    );
    let err = verify_ibc_bytes(&odd_utf16).expect_err("odd-length UTF-16 string must be refused");
    assert!(
        matches!(err, RuntimeFault::InvalidBytecode { ref detail } if detail.contains("utf16_align")),
        "unexpected error for odd UTF-16: {err:?}"
    );
}

#[test]
fn ibex_seam_typed_slab_parity_matches_exact_js_value_utf8_and_utf16() {
    // Reject duplicate column names in ibex-seam schema.
    assert!(TypedSlabSchema::new(
        1,
        vec![
            ("id".into(), SlabFieldKind::F64, false),
            ("id".into(), SlabFieldKind::Str, false),
        ],
    )
    .is_err());

    let schema_id = 0xe0c0_0001u64;
    let layout = SlabLayout::from_fields(
        Some(schema_id),
        vec![
            ("id".into(), ColumnKind::String, false),
            ("body".into(), ColumnKind::String, false),
            ("timestamp".into(), ColumnKind::I64, false),
            ("score".into(), ColumnKind::F64, false),
            ("reactions".into(), ColumnKind::U32, false),
            ("edited".into(), ColumnKind::Bool, false),
            ("replyTo".into(), ColumnKind::String, true),
        ],
    )
    .unwrap();
    let seam_schema = TypedSlabSchema::new(
        schema_id,
        vec![
            ("id".into(), SlabFieldKind::Str, false),
            ("body".into(), SlabFieldKind::Str, false),
            ("timestamp".into(), SlabFieldKind::I64, false),
            ("score".into(), SlabFieldKind::F64, false),
            ("reactions".into(), SlabFieldKind::U32, false),
            ("edited".into(), SlabFieldKind::Bool, false),
            ("replyTo".into(), SlabFieldKind::Str, true),
        ],
    )
    .unwrap();
    assert_eq!(layout.row_stride(), seam_schema.row_stride as usize);

    let rows = vec![
        PlanValue::record(vec![
            PlanValue::str("m1"),
            PlanValue::str("Hello 🚀 café 日本語!"),
            PlanValue::Number(1_733_270_400_000.0),
            PlanValue::Number(99.5),
            PlanValue::Number(4.0),
            PlanValue::Bool(true),
            PlanValue::Option(None),
        ]),
        PlanValue::record(vec![
            PlanValue::str("m2"),
            PlanValue::str("🚀"),
            PlanValue::Number(-42.0),
            PlanValue::Number(1.25),
            PlanValue::Number(0.0),
            PlanValue::Bool(false),
            PlanValue::Option(Some(Rc::new(PlanValue::str("m1")))),
        ]),
    ];
    let metas = [
        ValueRowMeta {
            key_hash: 1001,
            row_rev: 10,
            flags: 0,
        },
        ValueRowMeta {
            key_hash: 1002,
            row_rev: 11,
            flags: 3,
        },
    ];

    for (unit, seam_mode) in [
        (StringOffsetUnit::Utf8Bytes, StringOffsetMode::Utf8Bytes),
        (
            StringOffsetUnit::Utf16CodeUnits,
            StringOffsetMode::Utf16CodeUnits,
        ),
    ] {
        let bytes = encode_rows_with_meta(&rows, Some(&metas), 42, &layout, unit).unwrap();
        let slab = TypedSlab::from_shared_bytes(SharedBytes::from_vec(bytes), 1024 * 1024)
            .expect("ibex-seam opens exact-js-value IBSL v1 slab");
        assert_eq!(slab.schema_id(), schema_id);
        assert_eq!(slab.slab_id(), 42);
        assert_eq!(slab.row_count(), 2);
        assert_eq!(slab.string_offset_mode(), seam_mode);
        let m0 = slab.row_meta(0).unwrap();
        assert_eq!((m0.key_hash, m0.row_rev, m0.flags), (1001, 10, 0));
        let m1 = slab.row_meta(1).unwrap();
        assert_eq!((m1.key_hash, m1.row_rev, m1.flags), (1002, 11, 3));

        let r0 = slab.row_view(&seam_schema, 0).unwrap();
        assert_eq!(r0.get_i64(2), Some(1_733_270_400_000));
        assert_eq!(r0.get_f64(3), Some(99.5));
        assert_eq!(r0.get_u32(4), Some(4));
        assert_eq!(r0.get_bool(5), Some(true));
        assert!(r0.is_null(6));

        let r1 = slab.row_view(&seam_schema, 1).unwrap();
        assert_eq!(r1.get_i64(2), Some(-42));
        if seam_mode == StringOffsetMode::Utf8Bytes {
            assert_eq!(r0.get_str(0), Some("m1"));
            assert_eq!(r0.get_str(1), Some("Hello 🚀 café 日本語!"));
            assert_eq!(r1.get_str(1), Some("🚀"));
            assert_eq!(r1.get_str(6), Some("m1"));
        } else {
            // "🚀" is 2 UTF-16 code units.
            assert_eq!(r1.get_str_span(1).map(|(_, len)| len), Some(2));
        }
    }

    // Zero-length UTF-16 slice pointing inside a surrogate pair ("🚀" at row 1 col 1) must be refused
    // when materializing into the VM through ibex-seam.
    let mut utf16 = encode_rows_with_meta(
        &rows,
        Some(&metas),
        42,
        &layout,
        StringOffsetUnit::Utf16CodeUnits,
    )
    .unwrap();
    let rows_off = u32::from_le_bytes(utf16[40..44].try_into().unwrap()) as usize;
    let body_slot = rows_off + layout.row_stride() + layout.columns()[1].byte_offset;
    let start_cu = u32::from_le_bytes(utf16[body_slot..body_slot + 4].try_into().unwrap());
    // Point 1 code unit into the 2-code-unit surrogate pair with length 0.
    utf16[body_slot..body_slot + 4].copy_from_slice(&(start_cu + 1).to_le_bytes());
    utf16[body_slot + 4..body_slot + 8].copy_from_slice(&0u32.to_le_bytes());
    let slab = TypedSlab::from_shared_bytes(SharedBytes::from_vec(utf16), 1024 * 1024).unwrap();
    let mut vm = ibex_vm::Vm::new(ibex_vm::VmConfig::default()).unwrap();
    let reg = seam_schema.register_in_vm(&mut vm).unwrap();
    assert!(
        slab.materialize_row_to_js(&mut vm, &reg, 1).is_err(),
        "zero-length UTF-16 slice splitting a surrogate pair must be refused"
    );
}

#[cfg(feature = "intl")]
#[test]
fn intl_date_time_format_resolved_options() {
    use exact_js_intl_pack::{pack_base, PackFilter};

    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US", "de-DE", "ar-EG", "fr-FR", "ja-JP"]),
        calendars: Some(&["gregory", "buddhist"]),
    })
    .expect("pack date locales");
    let mut engine = IbexEngine::new(EngineConfig::default())
        .expect("engine")
        .with_intl_postcard(&blob)
        .expect("attach icu.postcard");
    let module = compile_module(
        "intl_date.js",
        r#"
        export function check() {
            const zone = new Intl.DateTimeFormat("en-US", {timeZone: "UTC"}).resolvedOptions().timeZone;
            const options = {timeZone: "America/New_York"};
            const ny = new Intl.DateTimeFormat("en-us-x-test", options);
            options.timeZone = "Asia/Tokyo";
            const tokyo = new Intl.DateTimeFormat("en-US", options);
            const method = Intl.DateTimeFormat.prototype.resolvedOptions;
            if (ny.resolvedOptions !== method || method.call(tokyo).timeZone !== "Asia/Tokyo") {
                throw Error("resolvedOptions must use the receiver");
            }
            const number = new Intl.NumberFormat("en-US");
            if (Object.keys(ny).length || Object.keys(number).length) {
                throw Error("enumerable formatter methods");
            }
            for (const [fn, receiver] of [
                [method, Object.create(Intl.DateTimeFormat.prototype)],
                [method, Object.create(ny)], [method, new Proxy(ny, {})],
                [method, number], [number.resolvedOptions, ny], [ny.formatToParts, number],
            ]) {
                try { fn.call(receiver); } catch (e) {
                    if (e instanceof TypeError) continue;
                    throw e;
                }
                throw Error("accepted an incompatible formatter");
            }
            const parts = ny.formatToParts.call(tokyo, {valueOf() {
                return tokyo.resolvedOptions().timeZone === "Asia/Tokyo" ? 0 : NaN;
            }});
            if (parts.map(p => p.value).join("") !== tokyo.format(0)) {
                throw Error("formatToParts must use the receiver");
            }
            const copy = ny.resolvedOptions();
            copy.timeZone = "UTC";
            const resolve = (locale, opts) => new Intl.DateTimeFormat(locale, opts).resolvedOptions();
            return [
                zone, ny.format(0), tokyo.format(0), tokyo.resolvedOptions().timeZone,
                JSON.stringify(ny.resolvedOptions()),
                JSON.stringify(resolve("en-US", {weekday: "short", month: "long", day: "numeric"})),
                JSON.stringify(resolve("fr-FR", {weekday: "narrow"})),
                JSON.stringify(resolve("ja-JP", {weekday: "long", year: "numeric", month: "short", day: "numeric"})),
                JSON.stringify(resolve("en-US", {year: "numeric", month: "2-digit", day: "2-digit"})),
                JSON.stringify(resolve("en-US-u-hc-h23", {timeStyle: "medium"})),
                JSON.stringify(resolve("fr-FR-u-co-emoji-nu-invalid")),
                JSON.stringify(resolve("de-DE", {timeStyle: "short"})),
                JSON.stringify(resolve("ar-EG", {timeStyle: "medium"})),
                JSON.stringify(resolve("en-US-u-ca-buddhist-nu-thai", {dateStyle: "long", timeZone: "Etc/UTC"})),
                JSON.stringify(resolve("en-US", {dateStyle: "full", timeStyle: "long", timeZone: "us/eastern"})),
            ].join("\n");
        }
        "#,
    )
    .expect("compile module");

    // Node with TZ=UTC. Property order and omitted fields are observable.
    let expected = r#"UTC
12/31/1969
1/1/1970
Asia/Tokyo
{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"America/New_York","year":"numeric","month":"numeric","day":"numeric"}
{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","weekday":"short","month":"long","day":"numeric"}
{"locale":"fr-FR","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","weekday":"narrow"}
{"locale":"ja-JP","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","weekday":"long","year":"numeric","month":"numeric","day":"numeric"}
{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"2-digit","day":"2-digit"}
{"locale":"en-US-u-hc-h23","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"timeStyle":"medium"}
{"locale":"fr-FR","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","year":"numeric","month":"2-digit","day":"2-digit"}
{"locale":"de-DE","calendar":"gregory","numberingSystem":"latn","timeZone":"UTC","hourCycle":"h23","hour12":false,"timeStyle":"short"}
{"locale":"ar-EG","calendar":"gregory","numberingSystem":"arab","timeZone":"UTC","hourCycle":"h12","hour12":true,"timeStyle":"medium"}
{"locale":"en-US-u-ca-buddhist-nu-thai","calendar":"buddhist","numberingSystem":"thai","timeZone":"UTC","dateStyle":"long"}
{"locale":"en-US","calendar":"gregory","numberingSystem":"latn","timeZone":"America/New_York","hourCycle":"h12","hour12":true,"dateStyle":"full","timeStyle":"long"}"#;
    for _ in 0..2 {
        let out = engine
            .call_stateless(&module, "check", &[], None)
            .expect("check");
        assert_eq!(
            PlanValue::from_bytes(&out.value_bytes).unwrap().text(),
            expected
        );
    }
}

#[cfg(feature = "intl")]
#[test]
fn intl_postcard_provider_drives_js_intl_formatters_across_pair_c_resets() {
    use exact_js_intl_pack::{pack_base, PackFilter};

    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US", "de-DE"]),
        calendars: Some(&["gregory"]),
    })
    .expect("pack en-US/de-DE icu.postcard");

    let module = compile_module(
        "intl_app.ts",
        r#"
        export function formatAll(amount: number, epochMs: number): string {
            const enNum = new Intl.NumberFormat("en-US", {
                style: "decimal",
                minimumFractionDigits: 2,
                maximumFractionDigits: 2,
            }).format(amount);
            const deNum = new Intl.NumberFormat("de-DE", {
                style: "decimal",
                minimumFractionDigits: 2,
                maximumFractionDigits: 2,
            }).format(amount);
            const dt = new Intl.DateTimeFormat("en-US", {
                dateStyle: "medium",
                timeZone: "UTC",
            }).format(epochMs);
            const plural = new Intl.PluralRules("en-US").select(2);
            const list = new Intl.ListFormat("en-US", { type: "conjunction" })
                .format(["a", "b", "c"]);
            const rel = new Intl.RelativeTimeFormat("en-US", { numeric: "auto" })
                .format(-1, "day");
            return [enNum, deNum, dt, plural, list, rel].join("|");
        }
        "#,
    )
    .expect("compile intl_app.ts");

    let mut engine = IbexEngine::new(EngineConfig::default())
        .expect("engine")
        .with_intl_postcard(&blob)
        .expect("attach icu.postcard");

    for _ in 0..3 {
        let out = engine
            .call_stateless(
                &module,
                "formatAll",
                &[PlanValue::Number(1234.5), PlanValue::Number(0.0)],
                None,
            )
            .expect("intl call");
        assert!(engine.last_used_template());
        let text = PlanValue::from_bytes(&out.value_bytes).expect("decode");
        assert_eq!(
            text.as_str(),
            Some("1,234.50|1.234,50|Jan 1, 1970|other|a, b, and c|yesterday")
        );
    }
}

#[cfg(feature = "intl")]
#[test]
fn intl_number_format_resolved_options() {
    use exact_js_intl_pack::{pack_base, PackFilter};

    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US"]),
        calendars: Some(&["gregory"]),
    })
    .expect("pack en-US icu.postcard");
    let module = compile_module(
        "intl_resolved_options.ts",
        r#"
        export function available() { return typeof Intl === "object"; }

        export function precision() {
            return new Intl.NumberFormat("en-US").resolvedOptions().maximumFractionDigits;
        }

        export function check() {
            function expect(actual, expected) {
                if (JSON.stringify(actual) !== JSON.stringify(expected))
                    throw Error(JSON.stringify(actual) + " expected " + JSON.stringify(expected));
            }
            const nf = (options = {}, locale = "en-US") => new Intl.NumberFormat(locale, options);
            expect(nf().resolvedOptions(), {
                locale: "en-US", numberingSystem: "latn", style: "decimal", minimumIntegerDigits: 1,
                minimumFractionDigits: 0, maximumFractionDigits: 3, useGrouping: "auto",
                notation: "standard", signDisplay: "auto", roundingIncrement: 1,
                roundingMode: "halfExpand", roundingPriority: "auto", trailingZeroDisplay: "auto",
            });
            const input = {
                style: "currency", currency: "usd", currencyDisplay: "code", useGrouping: false,
                maximumFractionDigits: 1, roundingMode: "floor", trailingZeroDisplay: "stripIfInteger",
            };
            const price = nf(input, "en-us-x-shop");
            input.maximumFractionDigits = 4;
            const first = price.resolvedOptions();
            first.maximumFractionDigits = 5;
            const { resolvedOptions } = Intl.NumberFormat.prototype;
            const o = resolvedOptions.call(price, 99);
            expect(first === o, false);
            expect([o.locale, o.style, o.currency, o.currencyDisplay, o.currencySign, o.useGrouping],
                ["en-US", "currency", "USD", "code", "standard", false]);
            expect([o.minimumFractionDigits, o.maximumFractionDigits, o.roundingMode, o.trailingZeroDisplay],
                [1, 1, "floor", "stripIfInteger"]);
            const parts = price.formatToParts({ valueOf() {
                return price.resolvedOptions().maximumFractionDigits + 0.29;
            }});
            expect(parts.map(p => p.value).join(""), price.format(1.29));
            expect(nf().formatToParts()[0].type, "nan");
            const limits = options => {
                const r = nf(options).resolvedOptions();
                return [r.minimumFractionDigits, r.maximumFractionDigits];
            };
            expect(limits({ style: "currency", currency: "JPY" }), [0, 0]);
            expect(limits({ style: "currency", currency: "USD" }), [2, 2]);
            expect(limits({ style: "percent" }), [0, 0]);
            expect(limits({ minimumFractionDigits: 5 }), [5, 5]);
            const c = nf({ notation: "compact", compactDisplay: "long" }).resolvedOptions();
            expect([c.maximumFractionDigits, c.minimumSignificantDigits, c.maximumSignificantDigits,
                c.useGrouping, c.notation, c.compactDisplay, c.roundingPriority],
                [0, 1, 2, "min2", "compact", "long", "morePrecision"]);
            expect(nf({}, "en-US-u-nu-thai").resolvedOptions().numberingSystem, "thai");
            expect(nf({}, "en-US-u-nu-foobar").resolvedOptions().locale, "en-US");
            for (const bad of [{}, Object.create(price), new Proxy(price, {}), null]) {
                try { resolvedOptions.call(bad); } catch (e) {
                    if (e instanceof TypeError) continue;
                    throw e;
                }
                throw Error("invalid NumberFormat receiver accepted");
            }
            return true;
        }
        "#,
    )
    .expect("compile intl_resolved_options.ts");
    let mut engine = IbexEngine::new(EngineConfig::default()).expect("engine");
    let before = engine
        .call_stateless(&module, "available", &[], None)
        .unwrap();
    assert_eq!(
        PlanValue::from_bytes(&before.value_bytes).unwrap(),
        PlanValue::Bool(false)
    );
    assert!(engine.last_used_template());
    let mut engine = engine
        .with_intl_postcard(&blob)
        .expect("attach icu.postcard");
    let out = engine
        .call_stateless(&module, "precision", &[], None)
        .unwrap();
    assert_eq!(
        PlanValue::from_bytes(&out.value_bytes).unwrap(),
        PlanValue::Number(3.0)
    );
    let out = engine.call_stateless(&module, "check", &[], None).unwrap();
    assert_eq!(
        PlanValue::from_bytes(&out.value_bytes).unwrap(),
        PlanValue::Bool(true)
    );
    assert!(engine.last_used_template());

    let fresh = compile_module(
        "price.ts",
        r#"
        const price = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" });
        export function digits() { return price.resolvedOptions().maximumFractionDigits; }
        "#,
    )
    .unwrap();
    let out = engine.call_stateless(&fresh, "digits", &[], None).unwrap();
    assert_eq!(
        PlanValue::from_bytes(&out.value_bytes).unwrap(),
        PlanValue::Number(2.0)
    );
    assert!(!engine.last_used_template());
}

#[cfg(feature = "intl")]
#[test]
fn intl_number_format_percent_scaling_and_compact_style_parity() {
    use exact_js_intl_pack::{pack_base, PackFilter};

    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US"]),
        calendars: Some(&["gregory"]),
    })
    .expect("pack en-US icu.postcard");

    let module = compile_module(
        "intl_number_parity.ts",
        r#"
        export function formatParity(): string {
            const pctHalf = new Intl.NumberFormat("en-US", { style: "percent" }).format(0.5);
            const pctNeg = new Intl.NumberFormat("en-US", { style: "percent" }).format(-0.1234);
            const pctFloat = new Intl.NumberFormat("en-US", {
                style: "percent",
                maximumFractionDigits: 20,
            }).format(0.14);
            const pctMax1 = new Intl.NumberFormat("en-US", {
                style: "percent",
                maximumFractionDigits: 1,
            }).format(-0.1234);
            const pctMinMax = new Intl.NumberFormat("en-US", {
                style: "percent",
                minimumFractionDigits: 1,
                maximumFractionDigits: 2,
            }).format(0.5);
            const pctSmall = new Intl.NumberFormat("en-US", {
                style: "percent",
                maximumFractionDigits: 1,
            }).format(0.005);

            const compactUsd = new Intl.NumberFormat("en-US", {
                style: "currency",
                currency: "USD",
                notation: "compact",
            }).format(1200);
            const compactUsdNeg = new Intl.NumberFormat("en-US", {
                style: "currency",
                currency: "USD",
                notation: "compact",
            }).format(-1200);
            const compactUsdCode = new Intl.NumberFormat("en-US", {
                style: "currency",
                currency: "USD",
                currencyDisplay: "code",
                notation: "compact",
            }).format(1200);
            const compactPct = new Intl.NumberFormat("en-US", {
                style: "percent",
                notation: "compact",
            }).format(12);
            const compactPctNeg = new Intl.NumberFormat("en-US", {
                style: "percent",
                notation: "compact",
            }).format(-12);
            const compactPctLong = new Intl.NumberFormat("en-US", {
                style: "percent",
                notation: "compact",
                compactDisplay: "long",
            }).format(12);
            const compactDec = new Intl.NumberFormat("en-US", {
                style: "decimal",
                notation: "compact",
            }).format(1200);

            let missingCurrencyErr = "none";
            try {
                new Intl.NumberFormat("en-US", { style: "currency", notation: "compact" });
            } catch (e) {
                missingCurrencyErr = (e as Error).name;
            }

            let invalidCurrencyErr = "none";
            try {
                new Intl.NumberFormat("en-US", {
                    style: "currency",
                    currency: "INVALID",
                    notation: "compact",
                });
            } catch (e) {
                invalidCurrencyErr = (e as Error).name;
            }

            let badNotationErr = "none";
            try {
                new Intl.NumberFormat("en-US", { notation: "bogus" });
            } catch (e) {
                badNotationErr = (e as Error).name;
            }

            return [
                pctHalf,
                pctNeg,
                pctFloat,
                pctMax1,
                pctMinMax,
                pctSmall,
                compactUsd,
                compactUsdNeg,
                compactUsdCode,
                compactPct,
                compactPctNeg,
                compactPctLong,
                compactDec,
                missingCurrencyErr,
                invalidCurrencyErr,
                badNotationErr,
            ].join("|");
        }
        "#,
    )
    .expect("compile intl_number_parity.ts");

    let mut engine = IbexEngine::new(EngineConfig::default())
        .expect("engine")
        .with_intl_postcard(&blob)
        .expect("attach icu.postcard");

    let out = engine
        .call_stateless(&module, "formatParity", &[], None)
        .expect("formatParity");
    let text = PlanValue::from_bytes(&out.value_bytes).expect("decode");
    assert_eq!(
        text.as_str(),
        Some(
            "50%|-12%|14%|-12.3%|50.0%|0.5%|$1.2K|-$1.2K|USD\u{a0}1.2K|1.2K%|-1.2K%|1.2 thousand%|1.2K|TypeError|RangeError|RangeError"
        )
    );
}

#[cfg(feature = "intl")]
#[test]
fn intl_number_format_honours_rounding_mode() {
    use exact_js_intl_pack::{pack_base, PackFilter};

    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US"]),
        calendars: Some(&["gregory"]),
    })
    .expect("pack en-US icu.postcard");

    let module = compile_module(
        "intl_rounding_mode.ts",
        r#"
        function format(options, value) {
            return new Intl.NumberFormat("en-US", options).format(value);
        }

        export function roundTable(): string {
            const modes = [
                "ceil", "floor", "expand", "trunc", "halfCeil",
                "halfFloor", "halfExpand", "halfTrunc", "halfEven",
            ];
            const values = [1.9, 1.1, -1.1, 1.5, -1.5, 2.5];
            const integer = { maximumFractionDigits: 0 };
            const rows = modes.map(roundingMode => {
                const nf = new Intl.NumberFormat("en-US", { ...integer, roundingMode });
                return roundingMode + "=" + values.map(value => nf.format(value)).join(",");
            });
            const pct = { style: "percent", maximumFractionDigits: 1 };
            rows.push(format({ ...pct, roundingMode: "ceil" }, 0.0141));
            rows.push(format({ ...pct, roundingMode: "floor" }, -0.0141));
            rows.push(format({ style: "currency", currency: "USD", roundingMode: "floor" }, 1.239));
            rows.push(format({ notation: "compact", roundingMode: "ceil" }, 1234));
            rows.push(format({ ...integer, roundingMode: undefined }, 2.5));
            rows.push(format({ ...integer, roundingMode: { toString() { return "floor"; } } }, 2.5));
            for (const mode of ["bogus", null]) {
                try {
                    new Intl.NumberFormat("en-US", { roundingMode: mode });
                    rows.push("accepted");
                } catch (e) {
                    rows.push((e as Error).name);
                }
            }
            return rows.join("|");
        }
        "#,
    )
    .expect("compile intl_rounding_mode.ts");

    let mut engine = IbexEngine::new(EngineConfig::default())
        .expect("engine")
        .with_intl_postcard(&blob)
        .expect("attach icu.postcard");

    let out = engine
        .call_stateless(&module, "roundTable", &[], None)
        .expect("roundTable");
    let text = PlanValue::from_bytes(&out.value_bytes).expect("decode");
    assert_eq!(
        text.as_str(),
        Some(concat!(
            "ceil=2,2,-1,2,-1,3|floor=1,1,-2,1,-2,2|expand=2,2,-2,2,-2,3|",
            "trunc=1,1,-1,1,-1,2|halfCeil=2,1,-1,2,-1,3|halfFloor=2,1,-1,1,-2,2|",
            "halfExpand=2,1,-1,2,-2,3|halfTrunc=2,1,-1,1,-1,2|halfEven=2,1,-1,2,-2,2|",
            "1.5%|-1.5%|$1.23|1.3K|3|2|RangeError|RangeError"
        ))
    );
}

#[cfg(feature = "intl")]
#[test]
fn intl_trailing_zero_display_strip_if_integer_matches_ecma402() {
    use exact_js_intl_pack::{pack_base, PackFilter};

    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US"]),
        calendars: Some(&["gregory"]),
    })
    .expect("pack en-US icu.postcard");

    let module = compile_module(
        "intl_trailing_zero_display.ts",
        r#"
        export function formatTrailingZeros(): string {
            const nf = (trailingZeroDisplay: unknown, options = {}) =>
                new Intl.NumberFormat("en-US", {
                    minimumFractionDigits: 2, trailingZeroDisplay, ...options,
                } as Intl.NumberFormatOptions);
            const invalid = (value: unknown) => {
                try {
                    nf(value);
                    return "accepted";
                } catch (e) {
                    return (e as Error).name;
                }
            };
            const strip = nf("stripIfInteger");
            const usd = nf("stripIfInteger", {
                style: "currency", currency: "USD", roundingMode: "floor",
            });
            const compact = nf("stripIfInteger", { notation: "compact", roundingMode: "ceil" });
            return [
                strip.format(2),
                strip.format(2.5),
                strip.format(2.0001),
                nf("auto").format(2),
                nf(undefined).format(2),
                nf("stripIfInteger", { style: "percent" }).format(2),
                usd.format(2.009),
                usd.format(2.509),
                compact.format(1999.01),
                compact.format(2500),
                invalid("bogus"),
                invalid(null),
            ].join("|");
        }
        "#,
    )
    .expect("compile intl_trailing_zero_display.ts");

    let mut engine = IbexEngine::new(EngineConfig::default())
        .expect("engine")
        .with_intl_postcard(&blob)
        .expect("attach icu.postcard");

    let out = engine
        .call_stateless(&module, "formatTrailingZeros", &[], None)
        .expect("formatTrailingZeros");
    let text = PlanValue::from_bytes(&out.value_bytes).expect("decode");
    assert_eq!(
        text.as_str(),
        Some("2|2.50|2|2.00|2.00|200%|$2|$2.50|2K|2.50K|RangeError|RangeError")
    );
}

#[cfg(feature = "intl")]
#[test]
fn seeded_intl_error_paths_preserve_gc_roots_bound_sparse_lists_and_enforce_ecma402() {
    use exact_js_intl_pack::{pack_base, PackFilter};

    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US"]),
        calendars: Some(&["gregory"]),
    })
    .expect("pack en-US icu.postcard");

    let module = compile_module(
        "intl_hardening.ts",
        r#"
        export function runChecks(): string {
            const catchName = (fn: () => unknown): string => {
                try {
                    fn();
                    return "ok";
                } catch (e) {
                    return (e as Error).name;
                }
            };

            // 1. Constructor error paths must not leak GC roots (previously SIGABRT).
            const badDateStyle = catchName(() => new Intl.DateTimeFormat("en-US", { dateStyle: "bad" }));
            const badTz = catchName(() => new Intl.DateTimeFormat("en-US", { timeZone: "Bogus/Zone" }));
            const badPlural = catchName(() => new Intl.PluralRules("en-US", { type: "bad" }));
            const badListType = catchName(() => new Intl.ListFormat("en-US", { type: "bad" }));
            const badListStyle = catchName(() => new Intl.ListFormat("en-US", { style: "bad" }));
            const badRelStyle = catchName(() => new Intl.RelativeTimeFormat("en-US", { style: "bad" }));
            const badRelNum = catchName(() => new Intl.RelativeTimeFormat("en-US", { numeric: "bad" }));
            const getterThrows = catchName(() =>
                new Intl.DateTimeFormat("en-US", {
                    get dateStyle(): string {
                        throw new TypeError("getter-boom");
                    },
                } as any)
            );

            // 2. ECMA-402 ToNumber coercion on NumberFormat, PluralRules, RelativeTimeFormat,
            //    default maxFractionDigits = 3, and non-finite affixes / PluralRules.select(NaN).
            const nf = new Intl.NumberFormat("en-US");
            const numStr = nf.format("42" as any);
            const numNull = nf.format(null as any);
            const numDefaultMax = nf.format(1.23456);
            const usdInf = new Intl.NumberFormat("en-US", {
                style: "currency",
                currency: "USD",
            }).format(Infinity);
            const pctInf = new Intl.NumberFormat("en-US", {
                style: "percent",
            }).format(-Infinity);
            const pluralNan = new Intl.PluralRules("en-US").select(NaN);
            const pluralStr = new Intl.PluralRules("en-US").select("1" as any);
            const relStr = new Intl.RelativeTimeFormat("en-US").format("2" as any, "day");

            // 3. ListFormat enforces ECMA-402 iterable protocol + string element check.
            const lf = new Intl.ListFormat("en-US");
            const listUndef = lf.format(undefined as any);
            const listSet = lf.format(new Set(["x", "y"]) as any);
            const listObjErr = catchName(() => lf.format({ 0: "a", length: 1 } as any));
            const listNonStrErr = catchName(() => lf.format(["a", 1] as any));
            let iterClosed = false;
            const customBadIter = {
                [Symbol.iterator]() {
                    return {
                        next() {
                            return { done: false, value: 123 };
                        },
                        return() {
                            iterClosed = true;
                            return { done: true, value: undefined };
                        },
                    };
                },
            };
            const listCloseErr = catchName(() => lf.format(customBadIter as any));

            // 4. Sparse array with huge length fails cleanly on non-string hole (undefined)
            //    without pre-allocating a multi-GiB Vec on the host!
            const sparse: any[] = [];
            sparse.length = 4_000_000_000;
            const sparseErr = catchName(() => lf.format(sparse));

            return [
                badDateStyle,
                badTz,
                badPlural,
                badListType,
                badListStyle,
                badRelStyle,
                badRelNum,
                getterThrows,
                numStr,
                numNull,
                numDefaultMax,
                usdInf,
                pctInf,
                pluralNan,
                pluralStr,
                relStr,
                listUndef,
                listSet,
                listObjErr,
                listNonStrErr,
                listCloseErr,
                String(iterClosed),
                sparseErr,
            ].join("|");
        }
        "#,
    )
    .expect("compile intl_hardening.ts");

    let mut engine = IbexEngine::new(EngineConfig {
        memory_limit_bytes: 16 * 1024 * 1024,
        ..EngineConfig::default()
    })
    .expect("engine")
    .with_intl_postcard(&blob)
    .expect("attach icu.postcard");

    let out = engine
        .call_stateless(&module, "runChecks", &[], None)
        .expect("intl hardening checks run without abort or OOM");
    let text = PlanValue::from_bytes(&out.value_bytes).expect("decode");
    assert_eq!(
        text.as_str(),
        Some(
            "RangeError|RangeError|RangeError|RangeError|RangeError|RangeError|RangeError|TypeError|42|0|1.235|$∞|-∞%|other|one|in 2 days||x and y|TypeError|TypeError|TypeError|true|TypeError"
        )
    );
}

#[cfg(feature = "intl")]
#[test]
fn seeded_intl_cache_stays_bounded_across_high_cardinality_locales() {
    use exact_js_intl_catalogue::MAX_FORMATTER_CACHE_ENTRIES;
    use exact_js_intl_pack::{pack_base, PackFilter};

    let blob = pack_base(&PackFilter {
        locales: Some(&["en-US"]),
        calendars: Some(&["gregory"]),
    })
    .expect("pack en-US icu.postcard");

    let module = compile_module(
        "intl_cache_bound.ts",
        r#"
        export function churn(n: number): string {
            let last = "";
            for (let i = 0; i < n; i++) {
                last = new Intl.NumberFormat("en-US-x-t" + i).format(i);
            }
            return last;
        }
        "#,
    )
    .expect("compile intl_cache_bound.ts");

    let mut engine = IbexEngine::new(EngineConfig::default())
        .expect("engine")
        .with_intl_postcard(&blob)
        .expect("attach icu.postcard");

    let out = engine
        .call_stateless(&module, "churn", &[PlanValue::Number(200.0)], None)
        .expect("churn succeeds");
    assert_eq!(
        PlanValue::from_bytes(&out.value_bytes).unwrap().as_str(),
        Some("199")
    );
    let (nums, dts, plurals, lists, rels) = engine.intl_provider().unwrap().cache_len();
    assert_eq!(
        nums, 1,
        "private-use -x-* variants must canonicalize to 1 cache entry"
    );
    assert!(nums <= MAX_FORMATTER_CACHE_ENTRIES);
    assert!(dts <= MAX_FORMATTER_CACHE_ENTRIES);
    assert!(plurals <= MAX_FORMATTER_CACHE_ENTRIES);
    assert!(lists <= MAX_FORMATTER_CACHE_ENTRIES);
    assert!(rels <= MAX_FORMATTER_CACHE_ENTRIES);
}
