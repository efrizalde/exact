//! Deadlines use the runner's gate/key transition (LLP 1172.011 E10).
use crate::{expr::Scope, plan::Plan, resource};
use exact_plan::{Opcode, Stdlib};

const HOOKS: [&str; 4] = [
    "/*clock.sample*/()=>performance.now()",
    "/*clock.prepare*/",
    "/*clock.release*/",
    "/*clock.retire*/",
];
const START: &str = "if(document.prerendering)document.addEventListener('prerenderingchange',startClock,{once:true});else startClock();";

pub(crate) fn enabled(plan: &Plan) -> bool {
    !plan.timers.is_empty()
}

pub(crate) fn requirement(plan: &Plan, snapshot: bool) -> Option<&'static str> {
    if snapshot && enabled(plan) {
        return Some("a timer in a build-time snapshot");
    }
    plan.timers.iter().find_map(|t| {
        if t.wait != 0 {
            Some("a timer with a wait policy")
        } else if t.tolerance_ms != 0 {
            Some("a timer with wake tolerance")
        } else {
            None
        }
    })
}

fn reads(plan: &Plan, body: exact_plan::Code) -> bool {
    crate::active::walk(plan, vec![body])
        .iter()
        .any(|op| op.op == Opcode::Call && op.args[0] == Stdlib::PerformanceNow as u64)
}

pub(crate) fn action_clock(plan: &Plan) -> bool {
    *plan.facts.action_clock.get_or_init(|| {
        if !exact_plan::bytecode::instructions(&plan.code_bytes())
            .flatten()
            .any(|op| op.op == Opcode::Call && op.args[0] == Stdlib::PerformanceNow as u64)
        {
            return false;
        }
        plan.view_handlers()
            .map(|h| h.action)
            .chain(plan.mutations.iter().filter_map(|m| m.then))
            .any(|id| reads(plan, plan.action(id).body))
    })
}

pub(crate) fn cold_origin(plan: &Plan, timers: &[usize]) -> String {
    let reads = |timer: &exact_plan::TimersRow| reads(plan, plan.action(timer.action).body);
    if plan.timers.iter().any(reads) && !timers.iter().any(|&i| reads(&plan.timers[i])) {
        format!(
            "{{function startClock(){{if(r._exactClockOrigin===undefined)r._exactClockOrigin=globalThis.exactClock?.now()??performance.now();}}{START}}}"
        )
    } else {
        String::new()
    }
}

pub(crate) fn handoff(indices: &[usize]) -> String {
    let indices = serde_json::to_string(indices).unwrap();
    format!(
        "regionState.clock=(A,K,n)=>{{const from=c.now();{indices}.forEach((j,i)=>{{A[j].k=T[i].k===null?null:K[j];A[j].at=n+Math.max(0,T[i].at-from)}});}};"
    )
}

pub(crate) fn wire(
    plan: &Plan,
    runtime: String,
    delivery: bool,
    handoff: bool,
) -> Result<String, String> {
    let runtime = elapsed_runtime(plan, runtime)?;
    if !enabled(plan) {
        return Ok(runtime
            .replace("/*clock.sample*/", "")
            .replace(HOOKS[1], "")
            .replace(HOOKS[2], "")
            .replace(HOOKS[3], ""));
    }
    for &anchor in &HOOKS[usize::from(!delivery)..] {
        let count = runtime.matches(anchor).count();
        if count != 1 {
            return Err(format!(
                "Timer hook {anchor} occurs {count} times; restore exactly one hook in the emitted runtime"
            ));
        }
    }
    let mut rows = Vec::new();
    let mut keys = Vec::new();
    let mut reads_clock = false;
    let frames = plan.timers.iter().any(|t| t.frame);
    for t in &plan.timers {
        let body = plan.action(t.action).body;
        let timer_clock = reads(plan, body);
        reads_clock |= timer_clock;
        let mut scope = Scope::default();
        scope.timer_clock = timer_clock;
        rows.push(format!(
            "{{d:{},{}k:null,at:Infinity,f:({})=>{{{}{}}}}}",
            if t.frame {
                "Infinity".into()
            } else {
                t.interval_ms.to_string()
            },
            if t.frame {
                "frame:true,epoch:0,"
            } else if t.once || t.change {
                ""
            } else {
                "repeat:true,"
            },
            crate::window_mode::argument(plan),
            if timer_clock && t.frame {
                "const $clockAt=frameNow-$clockOrigin;"
            } else if timer_clock {
                "const $clockAt=c.now()-$clockOrigin;"
            } else {
                ""
            },
            crate::expr::lower(plan, body, &scope)?
        ));
        let gate = resource::expr(plan, t.gate)?;
        keys.push(if t.keyed {
            format!("({gate})?({}):null", resource::expr(plan, t.key)?)
        } else {
            format!("({gate})||null")
        });
    }
    let runtime = if delivery {
        runtime.replace(HOOKS[0], "c.now")
    } else {
        runtime
    };
    let keys = format!("[{}]", keys.join(","));
    let timing = if handoff { "clockKeys()" } else { &keys };
    let runtime = runtime
        .replace(
            HOOKS[2],
            if reads_clock {
                "armClock(timing);"
            } else {
                "tick(timing);"
            },
        )
        .replace(HOOKS[3], retire(frames))
        .replace(HOOKS[1], &format!("const timing={timing};"));
    let mut helper = if plan.timers.iter().any(|t| !t.once && !t.change && !t.frame) {
        interval(include_str!("clock.js"))?
    } else {
        include_str!("clock.js").into()
    };
    if frames {
        let replace = crate::active::events::replace_once;
        helper = replace(&helper, "t.k=k;", "if(t.frame)t.epoch++;t.k=k;")?;
        helper = replace(&helper, "const t=T.reduce", "syncFrames();const t=T.reduce")?;
        helper.push_str(include_str!("clock-frame.js"));
    }
    let origin = if reads_clock {
        format!(
            concat!(
                "let $clockOrigin,prerenderTiming;",
                "function startClock(){{if(prerenderTiming&&(hidden||!r.isConnected))return;",
                "$clockOrigin=r._exactClockOrigin??=c.now();",
                "if(prerenderTiming)tick(prerenderTiming);prerenderTiming=undefined;}}",
                "function armClock(timing){{if(document.prerendering)prerenderTiming=timing;else tick(timing);}}",
                "{}",
            ),
            START
        )
    } else {
        String::new()
    };
    let bridge = if handoff {
        format!("const clockKeys=()=>{keys};")
    } else {
        String::new()
    };
    Ok(format!(
        "const T=[{}];{helper}{origin}{bridge}{runtime}",
        rows.join(",")
    ))
}

fn elapsed_runtime(plan: &Plan, mut runtime: String) -> Result<String, String> {
    let action = action_clock(plan);
    const ENTRY: &str = "/*clock.entry*/";
    if action {
        runtime = crate::active::events::replace_once(&runtime, ENTRY, "$turnElapsed=undefined;")?;
        runtime.push_str(
            "let $turnElapsed;function actionElapsed(){return $turnElapsed??=sessionElapsed();}\n",
        );
    } else {
        runtime = runtime.replace(ENTRY, "");
        if !crate::wall_time::reads(plan).contains("epochAtZero") {
            return Ok(runtime);
        }
    }
    let clock = if plan.facts.development {
        "globalThis.exactClock?.now()??(globalThis.exactSessionCold?0:performance.now())"
    } else {
        "globalThis.exactClock?.now()??performance.now()"
    };
    runtime.push_str(&format!("function sessionElapsed(){{const now={clock};return document.prerendering?0:now-(r._exactClockOrigin??=now);}}if(document.prerendering)document.addEventListener('prerenderingchange',sessionElapsed,{{once:true}});else sessionElapsed();\n"));
    Ok(runtime)
}

pub(crate) fn retire(frames: bool) -> &'static str {
    if frames {
        "c.clear(h);retireFrames();"
    } else {
        "c.clear(h);"
    }
}

fn interval(source: &str) -> Result<String, String> {
    crate::active::events::replace_once(
        source,
        "t.at=Infinity;turn(t.f);",
        "const at=t.at,key=t.k;t.at=t.repeat?at+t.d:Infinity;turn(t.f);if(t.repeat&&t.k===key&&t.at===at+t.d&&!globalThis.exactClock)t.at=at+(Math.floor((c.now()-at)/t.d)+1)*t.d;",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn seeded_interval_hook_refuses_missing_and_duplicate_firing() {
        let source = include_str!("clock.js");
        let anchor = "t.at=Infinity;turn(t.f);";
        assert!(interval(source).is_ok());
        for replacement in [String::new(), anchor.repeat(2)] {
            assert!(interval(&source.replace(anchor, &replacement)).is_err());
        }
    }
    #[test]
    fn seeded_clock_hooks_refuse_missing_and_duplicate_anchors() {
        let plan = contract::compile_path(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .ancestors()
                .find(|p| p.join("apps/web-fixture/clock/app.contract").is_file())
                .expect("the repository's clock fixture")
                .join("apps/web-fixture/clock/app.contract")
                .as_path(),
        )
        .unwrap();
        let plan = crate::plan::Plan::new(&plan);
        let runtime = include_str!("mutation.js");
        assert!(wire(&plan, runtime.into(), true, false).is_ok());
        for &anchor in if plan.facts.cold_region.is_some() {
            &HOOKS[1..]
        } else {
            &HOOKS[..]
        } {
            for changed in [
                runtime.replace(anchor, ""),
                runtime.replace(anchor, &anchor.repeat(2)),
            ] {
                let error = wire(&plan, changed, true, false).unwrap_err();
                assert!(error.contains(anchor), "{error}");
                assert!(error.contains("exactly one"), "{error}");
            }
        }
    }
}
