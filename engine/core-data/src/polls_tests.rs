use super::*;

#[test]
fn beat_after_handles_large_clocks_and_small_periods_without_overflow_or_hang() {
    const MAX_CLOCK: f64 = 9_007_199_254_740_991.0;

    // Ordinary advance still lands on the first beat strictly after cutoff.
    assert_eq!(beat_after(10.0, 10.0, 10.0), 20.0);
    assert_eq!(beat_after(10.0, 10.0, 35.0), 40.0);
    assert_eq!(beat_after(10.0, 10.0, 40.0), 50.0);

    // Case A: small positive period at large wall/MAX_CLOCK timestamp where
    // (cutoff - nominal) / period exceeds u64::MAX (or saturates u64).
    let huge = beat_after(0.0, 1e-4, MAX_CLOCK);
    assert!(huge == f64::INFINITY || huge > MAX_CLOCK);
    let wall = beat_after(0.0, 1e-4, 1.7e12);
    assert!(wall == f64::INFINITY || wall > 1.7e12, "wall={wall}");
    // Representable step count at a realistic 1e12 ms timestamp with 1 ms period advances cleanly.
    let ms_wall = beat_after(0.0, 1.0, 1.7e12);
    assert_eq!(ms_wall, 1.7e12 + 1.0);
    let tiny = beat_after(0.0, 1e-10, MAX_CLOCK);
    assert!(tiny == f64::INFINITY || tiny > MAX_CLOCK);

    // Case B: ULP precision stall at MAX_CLOCK where adding `period` cannot advance f64.
    let ulp_stall = beat_after(0.5, 0.5, MAX_CLOCK);
    assert_eq!(ulp_stall, f64::INFINITY);

    // Overflowing period returns INFINITY cleanly (which `Samples::due` filters out).
    assert_eq!(beat_after(f64::MAX, f64::MAX, f64::MAX), f64::INFINITY);
}
