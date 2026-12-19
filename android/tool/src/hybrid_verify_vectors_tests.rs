//! Compiled-plan and seeded-failure verification tests for `assets/vectors.bin`.

use crate::hybrid_verify::{verify_hybrid_with, HybridExpectation, HybridVerifyOptions};
use crate::hybrid_verify_tests::{
    build_zip, compile_android_plan_bytes, minimal_dex, minimal_plan_bytes, MockTools,
};
use crate::tests::elf;
use crate::PAGE;

fn svg_plan_and_baked() -> (Vec<u8>, Vec<u8>) {
    let plan_bytes = compile_android_plan_bytes(
        r##"component App:
  state label = "Chart"
  view:
    main:
      svg viewBox="0 0 16 16" width=16 height=16 aria-label=label:
        rect x=1 y=1 width=14 height=14 fill="#2563eb"
"##,
    );
    let plan = exact_plan::Plan::decode(&plan_bytes).expect("decode compiled svg plan");
    let baked = exact_vector::bake_android(&plan).expect("bake compiled svg plan");
    assert!(baked.len() > 4, "svg plan must bake at least one record");
    (plan_bytes, baked)
}

#[test]
fn vectors_bin_verified_against_compiled_svg_and_non_svg_plans() {
    let so = elf(PAGE);
    let dex = minimal_dex("Lexact/android/ExactActivity;");
    let exp = HybridExpectation {
        package: "com.exact.vectors".into(),
        min_sdk: 29,
        world: None,
        allow_cleartext: false,
    };
    let check = |apk: &[u8]| {
        verify_hybrid_with(
            apk,
            &HybridVerifyOptions::default(),
            &exp,
            &MockTools::plain("com.exact.vectors", false),
        )
    };
    let make = |plan: &[u8], vecs: Option<(&[u8], u16)>| {
        let mut entries: Vec<(&str, &[u8], u16)> = vec![
            ("AndroidManifest.xml", b"manifest", 0),
            ("resources.arsc", b"res", 0),
            ("classes.dex", &dex, 0),
            ("assets/app.plan", plan, 0),
            ("lib/arm64-v8a/libexact_android.so", &so, 0),
        ];
        if let Some((vb, method)) = vecs {
            entries.push(("assets/vectors.bin", vb, method));
        }
        build_zip(&entries, true)
    };

    let plain_plan = minimal_plan_bytes();
    let (svg_plan, baked_vb) = svg_plan_and_baked();

    // 1. Real compiled non-SVG plan WITHOUT vectors.bin must pass.
    check(&make(plain_plan, None)).expect("plain compiled plan without vectors.bin must pass");

    // 2. Real compiled non-SVG plan WITH vectors.bin must fail (P9).
    let err = check(&make(plain_plan, Some((&baked_vb, 0)))).unwrap_err();
    assert!(err.contains("non-vector plan"), "{err}");

    // 3. Real compiled SVG plan WITHOUT vectors.bin must fail.
    let err = check(&make(&svg_plan, None)).unwrap_err();
    assert!(err.contains("vectors.bin is missing"), "{err}");

    // 4. Real compiled SVG plan WITH matching baked vectors.bin must pass.
    assert!(
        check(&make(&svg_plan, Some((&baked_vb, 0))))
            .expect("svg plan with canonical baked vectors.bin must pass")
            .resources
            >= baked_vb.len() as u64
    );

    // 5. Real compiled SVG plan WITH valid-framed but stale/mismatched vectors.bin must fail.
    let mut stale_vb = Vec::new();
    stale_vb.extend_from_slice(&1u32.to_le_bytes());
    stale_vb.extend_from_slice(&999u32.to_le_bytes());
    stale_vb.extend_from_slice(&6u32.to_le_bytes());
    stale_vb.extend_from_slice(&[0u8; 6]);
    let err = check(&make(&svg_plan, Some((&stale_vb, 0)))).unwrap_err();
    assert!(err.contains("does not match canonical bake"), "{err}");

    // 6. Compressed, empty, zero-record, and truncated vectors.bin fail closed.
    let err = check(&make(&svg_plan, Some((&baked_vb, 8)))).unwrap_err();
    assert!(
        err.contains("vectors.bin") && err.contains("uncompressed"),
        "{err}"
    );
    let err = check(&make(&svg_plan, Some((b"", 0)))).unwrap_err();
    assert!(
        err.contains("vectors.bin") && err.contains("empty"),
        "{err}"
    );
    let err = check(&make(&svg_plan, Some((&0u32.to_le_bytes(), 0)))).unwrap_err();
    assert!(err.contains("vectors.bin") && err.contains("zero"), "{err}");
    let err = check(&make(&svg_plan, Some((&baked_vb[..baked_vb.len() - 1], 0)))).unwrap_err();
    assert!(
        err.contains("vectors.bin") && err.contains("truncated"),
        "{err}"
    );

    // 7. Malformed assets/app.plan fails closed (P13).
    let err = check(&make(b"NOT-A-VALID-PLAN", None)).unwrap_err();
    assert!(err.contains("decode failed"), "{err}");
}
