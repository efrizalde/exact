use super::rem_f64;

#[test]
fn rem_f64_matches_fmod_on_integers_signs_and_edges() {
    let cases: &[f64] = &[
        0.0,
        -0.0,
        1.0,
        -1.0,
        2.0,
        -2.0,
        3.0,
        -3.0,
        5.0,
        -5.0,
        6.0,
        -6.0,
        17.0,
        -17.0,
        0.5,
        -0.5,
        2.5,
        -2.5,
        9_007_199_254_740_991.0,
        -9_007_199_254_740_991.0,
        9_007_199_254_740_992.0,
        -9_007_199_254_740_992.0,
        1e20,
        -1e20,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NAN,
    ];
    for &a in cases {
        for &b in cases {
            let got = rem_f64(a, b);
            let want = a % b;
            if want.is_nan() {
                assert!(got.is_nan(), "expected NaN for {a:?} % {b:?}, got {got:?}");
            } else {
                assert_eq!(
                    got.to_bits(),
                    want.to_bits(),
                    "mismatch for {a:?} % {b:?}: got {got:?} ({:#x}), want {want:?} ({:#x})",
                    got.to_bits(),
                    want.to_bits(),
                );
            }
        }
    }
}
