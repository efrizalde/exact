use super::*;
use exact_engine_api::Cause;
use std::time::{Duration, Instant};

/// A timer due 100 ms after launch.
const TIMER: &str = r#"component App:
  state phase = "ready"
  action finish:
    phase = "done"
  task later mount:
    after(100, finish)
  view:
    text phase testId="phase"
"#;

/// The `clock` step the parser makes of `arg`.
fn clock(arg: &str) -> Step {
    let source = format!("test \"clock\"\n  clock {arg}\n");
    contract::tests(&source).unwrap().remove(0).steps.remove(0)
}

fn turns(client: &Client) -> Vec<exact_engine_api::Turn> {
    match call(client, Op::Turns(0)).unwrap() {
        Answer::Turns(turns) => turns,
        _ => panic!("the session did not list its turns"),
    }
}

#[test]
fn a_real_clock_step_fires_a_timer_at_its_time() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), TIMER).unwrap();
    // The first step ends with spaces, which the parser drops from its argument.
    std::fs::write(
        dir.0.join("app.test.contract"),
        "test \"a timer fires as real time passes\":\n  clock +60 real  \n  expect text \"phase\" == \"ready\"\n  clock +40 real\n  expect text \"phase\" == \"done\"\n  clock +0 real\n  expect text \"phase\" == \"done\"\n",
    )
    .unwrap();
    let outcome = exact_test(&dir.0, "app.test.contract");
    assert!(outcome.findings.is_empty(), "{:?}", outcome.findings);
    assert_eq!(outcome.text, "1 tests, 0 failed");
}

#[test]
fn a_real_clock_step_moves_the_clock_in_slices_while_its_time_passes() {
    let dir = Dir::fresh().unwrap();
    std::fs::write(dir.0.join("app.contract"), TIMER).unwrap();
    let mode = CompileMode::Development;
    let tests = parse(&dir.0, "test \"open\"\n  at \"/\"\n", mode).unwrap();
    run(
        &dir.0,
        crate::built_carrier(),
        &tests[0],
        mode,
        |client, result| {
            assert!(result.failures.is_empty(), "{result:?}");
            let started = Instant::now();
            run_step(client, &clock("+60 real"))?;
            assert!(started.elapsed() >= Duration::from_millis(60));
            let seen = turns(client);
            let slices: Vec<f64> = (seen.iter())
                .filter_map(|turn| match &turn.cause {
                    Cause::Event(Event::Clock { by_ms }) => *by_ms,
                    _ => None,
                })
                .collect();
            assert_eq!(slices, [50., 10.]);
            assert_eq!(crate::cli::clock_time(&seen), 60.);

            // A wait over a day is refused before the clock moves.
            let refused = run_step(client, &clock("+86400001 real")).unwrap_err();
            assert_eq!(
                refused,
                "the test's real wait of 86400001 ms is over 86400000 ms"
            );
            assert_eq!(turns(client).len(), seen.len());
            Ok(())
        },
    )
    .unwrap();
}

#[test]
fn a_clock_interval_is_read_as_the_parser_writes_it() {
    let read = [
        ("+20", (20., false)),
        ("+20 real", (20., true)),
        ("+0 real", (0., true)),
        ("+0.5 real", (0.5, true)),
    ];
    for (arg, want) in read {
        assert_eq!(interval(arg), Some(want), "{arg:?}");
    }
    let refused = [
        "+-1 real",
        "+-0 real",
        "++100 real",
        "+-0",
        "++100",
        "+NaN real",
        "+inf real",
        "+20 real ",
        "+20  real",
        "+20real",
        "+20 fake",
        "+20 real real",
        "+ real",
        "20 real",
        "real",
        "500",
        "held",
    ];
    let read: Vec<_> = (refused.iter())
        .filter(|arg| interval(arg).is_some())
        .collect();
    assert!(read.is_empty(), "{read:?}");
}
