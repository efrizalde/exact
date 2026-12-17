//! Document viewport declarations and their shape projections.

use super::topology::Field;
use super::{
    keyed, platform, platforms, topology, value, viewport_placeholder, viewport_size, Checked,
    Plan, VIEWPORT_PLACEHOLDER_REFUSAL,
};
use exact_plan::TypeKind;
use exact_plan_analysis::viewport_reads::Reads;

pub(crate) fn viewport_field(name: &str) -> bool {
    viewport_size(name).is_some()
        || name == "pointer"
        || constant_field(name)
        || Field::named(name).is_some()
}

pub(crate) fn viewport_admit(
    plan: &Plan,
    embedded: bool,
) -> Result<(), (exact_plan::StrId, String)> {
    for row in plan.resources.iter().filter(|r| platform(plan, r)) {
        if matches!(plan.str(row.source), "exactGeometry" | "exactNativeChain") {
            geometry_platform(plan, row).map_err(|why| (row.name, why))?;
            continue;
        }
        if plan.str(row.source) == exact_plan_analysis::page::SOURCE {
            page_platform(plan, row).map_err(|why| (row.name, why))?;
            continue;
        }
        if embedded && plan.str(row.source) == crate::wall_time::SOURCE {
            return Err((
                row.name,
                "Publish a standalone document to read exactTime() in the browser.".into(),
            ));
        }
        if embedded {
            return Err((row.name, "an embedded mount does not measure itself yet; publish a standalone document to read viewport width and height".into()));
        }
        if plan.str(row.source) == crate::wall_time::SOURCE {
            crate::wall_time::admit(plan, row).map_err(|why| (row.name, why))?;
            continue;
        }
        if viewport_placeholder(row) {
            return Err((row.name, VIEWPORT_PLACEHOLDER_REFUSAL.into()));
        }
        for field in plan.type_(row.ty).fields.iter() {
            let name = plan.str(plan.field(field).name);
            if matches!(
                name,
                "accessibilityTextSize"
                    | "arrangementAvailable"
                    | "prefersReducedMotion"
                    | "prefersReducedTransparency"
            ) && plan.type_(plan.field(field).ty).kind != TypeKind::Bool
            {
                return Err((row.name, format!("declare viewport.{name} as bool")));
            }
            if name == "devicePixelRatio" {
                let ty = plan.type_(plan.field(field).ty);
                if ty.kind != TypeKind::Number
                    && !(ty.kind == TypeKind::Option
                        && ty
                            .elem
                            .is_some_and(|id| plan.type_(id).kind == TypeKind::Number))
                {
                    return Err((
                        row.name,
                        "declare viewport.devicePixelRatio as number or number?".into(),
                    ));
                }
            }
            if matches!(
                Field::named(name),
                Some(Field::KeyboardHeight | Field::SafeArea(..))
            ) && plan.type_(plan.field(field).ty).kind != TypeKind::Number
            {
                return Err((row.name, format!("declare viewport.{name} as number")));
            }
            if matches!(name, "prefersColorScheme" | "displayMode" | "screenReader")
                && plan.type_(plan.field(field).ty).kind != TypeKind::String
            {
                return Err((row.name, format!("declare viewport.{name} as string")));
            }
            if !viewport_field(name) {
                return Err((
                    row.name,
                    format!(
                        "viewport.{name} is not provided on the web yet; use width, height or pointer, or remove this field until its web slice is provided"
                    ),
                ));
            }
        }
    }
    Ok(())
}

// The data bake may stamp host answers as initial values and store readers.
// Publish the platform declarations the compiler supplied, then settle them
// on the document's own runner before painting and on its carrier at activation.
pub(crate) fn preserve_viewport_rows<T, E>(
    plan: &mut exact_plan::Plan,
    specialize: impl FnOnce(&mut exact_plan::Plan) -> Result<T, E>,
) -> Result<T, E> {
    let declarations: std::collections::BTreeMap<_, _> = plan
        .resources
        .iter()
        .filter(|row| platform(plan, row))
        .map(|row| (row.name, (row.initial, row.initial_args, row.reader)))
        .collect();
    let result = specialize(plan)?;
    if declarations.is_empty() {
        return Ok(result);
    }
    for row in &mut plan.resources {
        if let Some(&(initial, args, reader)) = declarations.get(&row.name) {
            (row.initial, row.initial_args, row.reader) = (initial, args, reader);
        }
    }
    Ok(result)
}

fn shared_viewport(plan: &Plan) -> bool {
    plan.resources
        .iter()
        .filter(|row| platform(plan, row))
        .nth(1)
        .is_some()
}

fn projected_viewport(plan: &Plan, reads: &Reads, gated: bool) -> bool {
    shared_viewport(plan)
        || !crate::wall_time::reads(plan).is_empty()
        || !topology::Watches::new(reads).is_empty()
        || gated
}

fn constant_field(name: &str) -> bool {
    matches!(
        name,
        "screenReader" | "accessibilityTextSize" | "arrangementAvailable"
    )
}

fn sampled_fields(reads: &Reads) -> impl Iterator<Item = &'static str> + '_ {
    exact_plan_analysis::viewport::FIELDS
        .iter()
        .copied()
        .filter(|name| !constant_field(name) && reads.reads(name))
}

fn viewport_sample(name: &str) -> Option<String> {
    if let Some(field) = Field::named(name) {
        Some(field.read())
    } else if name == "pointer" {
        Some("platformPointerValue()".into())
    } else {
        viewport_size(name).map(str::to_owned)
    }
}

fn declaration_reads(plan: &Plan, row: &exact_plan::ResourcesRow) -> Reads {
    let Some(field) = plan.type_(row.ty).fields.iter().next() else {
        return Reads::default();
    };
    // Keep resource ids and executable bodies. The reader recognizes viewport
    // rows by source name, so it can classify this declaration in isolation.
    let mut isolated = (**plan).clone();
    for other in &mut isolated.resources {
        if other.name != row.name && platform(plan, other) {
            other.source = plan.field(field).name;
        }
    }
    Reads::of(&isolated)
}

fn page_platform(plan: &Plan, row: &exact_plan::ResourcesRow) -> Checked<String> {
    let shape = plan.type_(row.ty);
    if shape.kind != TypeKind::Record
        || !row.args.is_empty()
        || !row.each.is_empty()
        || row.keep
        || row.reader
        || row.initial.len != 0
        || viewport_placeholder(row)
        || !row.gate.is_empty()
    {
        return Err("Use an unconditional exactPage() resource with a record shape on web.".into());
    }
    let mut read = vec![];
    let mut defaults = vec![];
    let mut valid = format!("Array.isArray(v)&&v.length==={}", shape.fields.len);
    for (i, id) in shape.fields.iter().enumerate() {
        let field = plan.field(id);
        let name = plan.str(field.name);
        let (sample, default) = match (name, plan.type_(field.ty).kind) {
            ("platform", TypeKind::String) => ("'web'", "'web'"),
            ("visibilityState", TypeKind::String) => ("document.visibilityState", "'visible'"),
            ("navigationType", TypeKind::String) => (
                "performance.getEntriesByType?.('navigation')[0]?.type??'navigate'",
                "''",
            ),
            ("canShare", TypeKind::Bool) => ("typeof navigator.share==='function'", "false"),
            ("hasFocus", TypeKind::Bool) => ("document.hasFocus()", "true"),
            ("onLine", TypeKind::Bool) => ("navigator.onLine", "true"),
            _ => return Err(format!("Unsupported exactPage() field or type: {name}")),
        };
        read.push(sample);
        defaults.push(default);
        if name == "platform" {
            valid.push_str(&format!("&&v[{i}]==='web'"));
        } else {
            valid.push_str(&format!("&&typeof v[{i}]===typeof {default}"));
        }
    }
    Ok(format!("{{platform:{{read:()=>[{}],key:JSON.stringify,valid:v=>{valid}}},value:[{}],enabled:true,pending:false,failed:false,failure:null,active:null,gate:()=>true}}",read.join(","),defaults.join(",")))
}

// A document has no native view hierarchy. Preserve absent readings and
// the declared field order without issuing requests or measuring the DOM.
fn geometry_platform(plan: &Plan, row: &exact_plan::ResourcesRow) -> Checked<String> {
    let absent = exact_core_plan::unmounted_geometry(plan, row)
        .ok_or("Use a literal target and optional geometry fields")?;
    let sample = value(&absent)?;
    Ok(format!("(missing=>({{platform:{{read:()=>missing,key:()=>0,valid:v=>Array.isArray(v)&&v.length===missing.length&&missing.every((x,i)=>v[i]===x)}},value:missing,enabled:true,pending:false,failed:false,failure:null,active:null,gate:()=>true}}))({sample})"))
}

pub(crate) fn platform_row(plan: &Plan, row: &exact_plan::ResourcesRow) -> Checked<String> {
    if matches!(plan.str(row.source), "exactGeometry" | "exactNativeChain") {
        return geometry_platform(plan, row);
    }
    if plan.str(row.source) == exact_plan_analysis::page::SOURCE {
        return page_platform(plan, row);
    }
    if plan.str(row.source) == crate::wall_time::SOURCE {
        return crate::wall_time::row(plan, row, sampled_fields(plan.viewport_reads()).count());
    }
    for (invalid, message) in [
        (!row.args.is_empty(), "exactViewport takes no arguments. Call exactViewport() without arguments"),
        (row.keep, "exactViewport cannot use keep. Remove keep to read the current document"),
        (row.reader, "exactViewport cannot use a store reader. Declare a resource answered by exactViewport()"),
        (row.initial.len != 0, "exactViewport cannot use an initial value. Remove it to let the document answer"),
        (viewport_placeholder(row), VIEWPORT_PLACEHOLDER_REFUSAL),
        (!row.each.is_empty(), "exactViewport cannot be a request family. Declare it inside the component mounted by the keyed view"),
    ] {
        if invalid {
            return Err(message.into());
        }
    }
    if plan.type_(row.ty).kind != TypeKind::Record {
        return Err("exactViewport answers a record; declare a shape with the fields read".into());
    }
    let mut values = Vec::new();
    let mut names = Vec::new();
    let shared = shared_viewport(plan);
    let all = plan.viewport_reads();
    let projected = projected_viewport(plan, all, !shared && gated_viewport(plan));
    let isolated = shared.then(|| declaration_reads(plan, row));
    let reads = isolated.as_ref().unwrap_or(all);
    let baked = exact_plan_analysis::viewport::Viewport::default();
    let optional_density = plan
        .type_(row.ty)
        .fields
        .iter()
        .map(|id| plan.field(id))
        .any(|field| {
            plan.str(field.name) == "devicePixelRatio"
                && plan.type_(field.ty).kind == TypeKind::Option
        });
    let default = |name: &str| match name {
        // Browsers have no native accessibility text categories.
        "accessibilityTextSize" | "arrangementAvailable" => Ok("false".to_owned()),
        _ if matches!(Field::named(name), Some(Field::SafeArea(..))) => Ok("0".to_owned()),
        "devicePixelRatio" if !optional_density => Ok("1".to_owned()),
        _ => value(&baked.field(name).expect("admitted viewport fact")),
    };
    for f in plan.type_(row.ty).fields.iter() {
        let name = plan.str(plan.field(f).name);
        names.push(name);
        if constant_field(name) {
            values.push(default(name)?);
            continue;
        }
        let sample = viewport_sample(name).ok_or_else(|| {
            format!("viewport.{name} is not provided on the web yet; use width, height or pointer")
        })?;
        let read = if projected && reads.reads(name) {
            let index = sampled_fields(all)
                .position(|field| field == name)
                .expect("selected viewport fact");
            format!("facts?facts[{index}]:{}", default(name)?)
        } else if !reads.reads(name) {
            default(name)?
        } else {
            sample
        };
        values.push(read);
    }
    let mut keys = Vec::new();
    for (index, name) in names.iter().enumerate().filter(|(_, n)| reads.reads(n)) {
        let input = format!("v[{index}]");
        if Field::named(name).is_some() {
            if let Some(comparisons) = reads.comparisons_for(name) {
                for comparison in comparisons {
                    keys.push(topology::viewport_comparison(
                        comparison.op,
                        &comparison.constant,
                        &input,
                    )?);
                }
            } else {
                keys.push(input);
            }
        } else if let Some(media) = reads.media_for(name) {
            for m in media {
                keys.push(topology::viewport_comparison(m.op, &m.constant, &input)?);
            }
        } else {
            keys.push(input);
        }
    }
    let gate = row
        .gate
        .iter()
        .map(|a| crate::resource::expr(plan, plan.arg(a).expr))
        .collect::<Checked<Vec<_>>>()?;
    let gate = gate.first().map(String::as_str).unwrap_or("true");
    let body = values.join(",");
    let key = keys.join(",");
    let key = if plan.facts.development {
        format!("($work.viewportKeys=($work.viewportKeys||0)+1,JSON.stringify([{key}]))")
    } else {
        format!("JSON.stringify([{key}])")
    };
    let (initial, enabled) =
        if let Some((baked, enabled)) = plan.facts.viewport_bake.get(&row.name.0) {
            (value(baked)?, *enabled)
        } else {
            let values = names
                .iter()
                .map(|name| default(name))
                .collect::<Checked<Vec<_>>>()?;
            (format!("[{}]", values.join(",")), true)
        };
    let mut valid = "Number.isInteger(n)&&n>=0".to_owned();
    let mut args = "n";
    for (i, name) in names.iter().enumerate() {
        let check = match *name {
            "pointer" => "n==='fine'||n==='coarse'||n==='none'".to_owned(),
            "screenReader" => "n==='unknown'".to_owned(),
            "accessibilityTextSize" | "arrangementAvailable" => "n===false".to_owned(),
            "devicePixelRatio" if optional_density => {
                "n===null||(Number.isFinite(n)&&n>0)".to_owned()
            }
            _ => match Field::named(name) {
                Some(field) => field.valid("n"),
                None => continue,
            },
        };
        valid = format!("i==={i}?{check}:{valid}");
        args = "(n,i)";
    }
    let value_valid = format!("v.every({args}=>{valid})");
    let validation = format!(
        "Array.isArray(v)&&v.length==={}&&{value_valid}",
        names.len()
    );
    let inputs = if projected {
        "(facts=platformFacts)"
    } else {
        "()"
    };
    Ok(format!(
        "{{platform:{{read:{inputs}=>[{body}],key:v=>{key},valid:v=>{validation}}},value:{initial},enabled:{enabled},pending:false,failed:false,failure:null,active:null,gate:()=>{gate}}}"
    ))
}

pub(super) fn platform_wire(plan: &Plan, mut runtime: String) -> Checked<String> {
    if !platforms(plan) {
        return Ok(runtime);
    }
    let read_fields = plan.viewport_reads();
    let topology = topology::Watches::new(read_fields);
    let gated = gated_viewport(plan);
    let projected = projected_viewport(plan, read_fields, gated);
    let transactional_sample = projected && gated;
    let replace = crate::active::events::replace_once;
    runtime = replace(
        &runtime,
        "resources:resources.map(r=>({...r}))",
        "resources:resources.map(r=>({...r,...(r.platform?{platform:{...r.platform}}:{})}))",
    )?;
    runtime = replace(
        &runtime,
        "if(hidden)return 'OwnerGone';if(entry.status!==",
        "if(entry.platform)return platformDeliver(entry,reply);if(hidden)return 'OwnerGone';if(entry.status!==",
    )?;
    runtime = replace(
        &runtime,
        "function gates(){",
        "function gates(){platformReplay();",
    )?;
    if keyed(plan) {
        runtime = replace(
            &runtime,
            "do{changed=false;",
            "do{changed=false;for(const i of platformRows){const row=resources[i],before=row.enabled;platformGate(row,forced.has(i));if(row.enabled!==before)changed=true;}",
        )?;
    }
    if transactional_sample {
        runtime = replace(
            &runtime,
            "const saved=snapshot();",
            "const saved=snapshot();const savedProjection=platformNeedsProjection;",
        )?;
        runtime = replace(
            &runtime,
            "commitView();",
            "commitView();platformTurnFacts=undefined;",
        )?;
        runtime = replace(
                &runtime,
                "putBack(saved);forced.clear();",
                "platformTurnFacts=undefined;platformNeedsProjection=savedProjection;putBack(saved);forced.clear();",
            )?;
        runtime.push_str(
            "let platformNeedsProjection=false,platformSampling=false,platformTurnFacts;\n",
        );
    }
    let pointer = crate::viewport_pointer::subscriber(plan, read_fields);
    let resize = read_fields.reads("width") || read_fields.reads("height");
    let scalar_resize = resize && !projected && !gated;
    runtime.push_str(&platform_helpers(
        PLATFORM_RUNTIME,
        plan.facts.development,
        projected,
        gated,
        scalar_resize,
    )?);
    let initializers = plan.slots.iter().map(|slot| slot.init).collect::<Vec<_>>();
    if sampled_fields(&Reads::of_codes(plan, &initializers, &[]))
        .next()
        .is_some()
    {
        // Adoption names the baked DOM. Initialize live state during the
        // first platform turn, against that turn's accepted observation.
        let snapshot = if plan.facts.development {
            "globalThis.exactSessionCold?null:snapshot()"
        } else {
            "snapshot()"
        };
        let ranges = if crate::viewport_list::enabled(plan) {
            "viewportRegions.clear();"
        } else {
            ""
        };
        let cached = if plan.facts.covered_regions.get() {
            "bindingCache.clear();regionCache.clear();if(typeof deriveCache!=='undefined')deriveCache.clear();"
        } else {
            ""
        };
        use std::fmt::Write;
        writeln!(runtime, "let platformBeforeAdoption={snapshot};function platformFirst(){{putBack(platformBeforeAdoption);platformBeforeAdoption=null;{ranges}{cached}platformSample(true);}}").unwrap();
    } else {
        runtime.push_str("function platformFirst(){platformSample(true);}\n");
    }
    let wall = crate::wall_time::reads(plan);
    let page = plan.resources.iter().any(|row| {
        plan.str(row.source) == exact_plan_analysis::page::SOURCE
            && plan.type_(row.ty).fields.iter().any(|id| {
                matches!(
                    plan.str(plan.field(id).name),
                    "hasFocus" | "visibilityState" | "onLine"
                )
            })
    });
    if projected {
        runtime.push_str("let platformFacts;\n");
        let mut values = sampled_fields(read_fields)
            .filter_map(viewport_sample)
            .collect::<Vec<_>>();
        if !wall.is_empty() {
            runtime.push_str(&crate::wall_time::sample(plan));
            values.push("...wallFacts()".into());
        }
        if page {
            values.push("document.hasFocus(),document.visibilityState,navigator.onLine".into());
        }
        let values = values.join(",");
        use std::fmt::Write;
        writeln!(runtime, "function platformMeasure(){{return [{values}];}}").unwrap();
    }
    runtime.push_str(PLATFORM_SAMPLE_START);
    if projected {
        if plan.facts.development {
            runtime.push_str(PLATFORM_SAMPLE_COUNT);
        }
        runtime.push_str("const facts=platformMeasure();if(!first&&equal(facts,platformFacts)");
        if gated {
            runtime.push_str("&&!platformNeedsProjection");
        }
        runtime.push_str(")return;platformFacts=facts;");
        if gated {
            runtime.push_str("platformNeedsProjection=false;");
        }
    }
    runtime.push_str(if scalar_resize {
        PLATFORM_SAMPLE_SINGLE
    } else {
        PLATFORM_SAMPLE_ROWS
    });
    // A shared carrier publishes a new value only when that row's key changes.
    // Replaying equal comparisons would dirty the row on a sibling's turn.
    if !projected && !gated {
        runtime.push_str("platformLatest.set(index,value);");
    }
    runtime.push_str("if(first||row.platform.key(value)!==");
    if gated {
        runtime.push_str("(row.platform.gateFrom===platformLatest.get(index)?row.platform.gateKey:platformAttempted.get(index))");
    } else {
        runtime.push_str("platformAttempted.get(index)");
    }
    runtime.push_str(")values.push([index,value]);}if(first||values.length)");
    if projected && gated {
        runtime.push_str("{platformSampling=true;try{");
    }
    runtime.push_str(
        "complete(platformCapability,{first,kind:'Platform',sequence:++platformSequence,values});",
    );
    if projected && gated {
        runtime.push_str("}finally{platformSampling=false;}}");
    }
    runtime.push_str("}\n");
    if topology.is_empty() {
        runtime.push_str(PLATFORM_CHANGED);
    } else {
        // On restore the browser can update its facts after the pageshow task.
        runtime.push_str("function platformChanged(restore){if(!r.isConnected)platformRetire();if(hidden)return;if(restore===true&&platformFrame!==null){cancelAnimationFrame(platformFrame);platformFrame=null;}if(platformFrame===null)platformFrame=requestAnimationFrame(()=>{if(restore===true&&r.isConnected){");
        topology.refresh(&mut runtime);
        runtime.push_str("}platformSample();});}\n");
    }
    runtime.push_str("r._viewportReveal?.();");
    if resize {
        runtime.push_str("addEventListener('resize',platformChanged);");
    }
    if let Some(pointer) = &pointer {
        runtime.push_str(pointer);
    }
    topology.install(&mut runtime, "platformTopologyChanged");
    if !topology.is_empty() {
        runtime.push_str("function platformTopologyChanged(){platformChanged();}");
    }
    let wall_events = crate::wall_time::events(plan);
    if let Some(events) = &wall_events {
        runtime.push_str(events);
    }
    if page {
        // A hidden document may stop delivering animation frames.
        runtime.push_str("const pageEvents=['focus','blur','visibilitychange','online','offline'],pageChanged=()=>platformSample();for(const e of pageEvents)(e==='visibilitychange'?document:window).addEventListener(e,pageChanged);");
    }
    runtime.push_str(PLATFORM_RETIRE);
    if page {
        runtime.push_str("for(const e of pageEvents)(e==='visibilitychange'?document:window).removeEventListener(e,pageChanged);");
    }
    if wall_events.is_some() {
        runtime.push_str("wallStop();");
    }
    if plan.facts.development {
        runtime.push_str("hostRetireStyles?.();");
    }
    if resize {
        runtime.push_str("removeEventListener('resize',platformChanged);");
    }
    if pointer.is_some() {
        runtime.push_str("for(const [,list]of platformPointer)list.removeEventListener('change',platformChanged);");
    }
    topology.close(&mut runtime, "platformTopologyChanged");
    runtime.push_str(if plan.facts.development {
        PLATFORM_LIFETIME
    } else {
        PLATFORM_LIFETIME_RELEASE
    });
    if !topology.is_empty() {
        runtime.push_str("true");
    }
    runtime.push_str(PLATFORM_LIFETIME_END);
    let routed = plan.router.is_some()
        && !crate::control::admission::outside(plan)
        && (plan.facts.development || crate::routes::enabled(plan))
        && plan.facts.cold_region.is_none();
    // Repaint the rolled-back view without publishing its route a second time.
    let repaint = if routed {
        "publishing++;try{commitView()}finally{publishing--;}"
    } else {
        "commitView();"
    };
    runtime = replace(
        &runtime,
        "putBack(saved);forced.clear();",
        &format!("putBack(saved);prepared=view();{repaint}forced.clear();"),
    )?;
    Ok(runtime)
}
const PLATFORM_SAMPLE_COUNT: &str = "$work.viewportSamples=($work.viewportSamples||0)+1;";

fn gated_viewport(plan: &Plan) -> bool {
    plan.resources
        .iter()
        .any(|row| platform(plan, row) && !row.gate.is_empty())
        || plan
            .mutation_refreshes
            .iter()
            .any(|refresh| platform(plan, &plan.resources[refresh.resource.0 as usize]))
        || viewport_refresh_action(plan)
}

fn viewport_refresh_action(plan: &Plan) -> bool {
    let actions = plan
        .handlers
        .iter()
        .map(|h| h.action)
        .chain(plan.timers.iter().map(|timer| timer.action))
        .chain(plan.mutations.iter().filter_map(|mutation| mutation.then));
    actions.into_iter().any(|id| {
        exact_plan::bytecode::instructions(plan.code(plan.action(id).body))
            .flatten()
            .any(|i| {
                i.op == exact_plan::Opcode::Refresh
                    && platform(plan, &plan.resources[i.args[0] as usize])
            })
    })
}

fn platform_helpers(
    source: &str,
    development: bool,
    projected: bool,
    gated: bool,
    scalar_resize: bool,
) -> Checked<String> {
    let mut source = source.to_owned();
    for (anchor, hook) in [
        (
            "/*platform.sample*/",
            if development && !projected {
                PLATFORM_SAMPLE_COUNT
            } else {
                ""
            },
        ),
        (
            "/*platform.turn-facts*/",
            if projected && gated {
                "platformTurnFacts=platformSampling?platformFacts:undefined;"
            } else {
                ""
            },
        ),
        (
            "/*platform.gate-read*/",
            if projected && gated {
                "const facts=platformTurnFacts??=platformMeasure(),value=row.platform.read(facts);"
            } else {
                "const value=platformRead(row);"
            },
        ),
        (
            "/*platform.gate-dirty*/",
            if projected && gated {
                "platformNeedsProjection||=!equal(facts,platformFacts);"
            } else {
                ""
            },
        ),
        (
            "/*platform.capability*/",
            if development {
                "capabilities.push(platformCapability);"
            } else {
                ""
            },
        ),
        (
            "/*platform.indices*/",
            if scalar_resize {
                ""
            } else {
                ",platformIndices=new Set(platformRows)"
            },
        ),
        (
            "/*platform.index-invalid*/",
            if scalar_resize {
                "v[0]!==platformRows[0]"
            } else {
                "!platformIndices.has(v[0])"
            },
        ),
        (
            "/*platform.replay*/",
            if gated {
                "const latest=platformLatest.get(i);if(row.platform.gateFrom!==latest){row.platform.observed=latest;delete row.platform.gateFrom;delete row.platform.gateKey;}"
            } else {
                "row.platform.observed=platformLatest.get(i);"
            },
        ),
        (
            "/*platform.gate*/",
            if gated {
                "row.platform.gateFrom=platformLatest.get(resources.indexOf(row));row.platform.gateKey=row.platform.key(value);"
            } else {
                "platformLatest.set(resources.indexOf(row),value);"
            },
        ),
    ] {
        source = crate::active::events::replace_once(&source, anchor, hook)?;
    }
    Ok(source)
}
// The latest validated platform observation survives a refused publication.
// Ordinary turns settle it; repeated resize pixels retry only a changed class.
// W10: E event frames sample the document at most E times. Only K changed
// classes deliver, at most K turns. A changed fact read by C mounted bindings
// causes at most C evaluations and C writes.
// Binding and region inputs exclude every unrelated binding from evaluation.
// A gate stages its value and key in the row's transaction snapshot. A later
// delivery supersedes that sample by replacing the row's carrier observation.
const PLATFORM_RUNTIME: &str = r#"

let platformFrame=null,platformSequence=0;

function platformRead(row){/*platform.sample*/return row.platform.read();}
function platformReplay(){/*platform.turn-facts*/for(const i of platformRows){const row=resources[i];/*platform.replay*/row.platform.sequence=platformSequence;if(row.enabled)row.value=row.platform.observed;}}
function platformGate(row,force){const enabled=row.gate();if(enabled&&(!row.enabled||force)){/*platform.gate-read*/if(row.platform.valid(value)){/*platform.gate*//*platform.gate-dirty*/row.platform.observed=value;}}if(enabled)row.value=row.platform.observed;row.enabled=enabled;row.pending=false;row.active=null;}

const platformRows=resources.map((row,index)=>({row,index})).filter(({row})=>row.platform).map(({index})=>index)/*platform.indices*/,platformLatest=new Map(),platformAttempted=new Map();
for(const i of platformRows){const row=resources[i];row.platform.observed=row.value;row.platform.sequence=0;platformLatest.set(i,row.value);platformAttempted.set(i,row.platform.key(row.value));}
const platformCapability=Object.freeze({session,generation,owner,ticket:++ticket,kind:'Subscription'}),platformEntry={platform:true,capability:platformCapability,status:'Subscribed',get sequence(){return resources[platformRows[0]].platform.sequence;}};book.set(platformCapability,platformEntry);/*platform.capability*/
function platformDeliver(entry,reply){if(!r.isConnected)platformRetire();if(hidden||entry.status!=='Subscribed')return 'OwnerGone';if(!Number.isSafeInteger(reply.sequence)||reply.sequence<=entry.sequence)return 'StaleSequence';if(!Array.isArray(reply.values)||reply.values.some(v=>!Array.isArray(v)||v.length!==2||/*platform.index-invalid*/))return 'WrongResource';if(reply.values.some(([i,v])=>!resources[i].platform.valid(v)))return 'Shape';if(!reply.values.length&&!reply.first)return 'Accepted';platformSequence=Math.max(platformSequence,reply.sequence);for(const [i,value]of reply.values){platformLatest.set(i,value.slice());platformAttempted.set(i,resources[i].platform.key(value));}return turn(()=>{});}
"#;
const PLATFORM_SAMPLE_START: &str = "function platformSample(first=false){platformFrame=null;if(!r.isConnected)platformRetire();if(hidden)return;";
const PLATFORM_SAMPLE_ROWS: &str = "const values=[];for(const index of platformRows){const row=resources[index];if(!row.enabled&&!first)continue;const value=platformRead(row);if(!row.platform.valid(value))continue;";
const PLATFORM_SAMPLE_SINGLE: &str = "const [index]=platformRows,row=resources[index],value=platformRead(row),values=[];if(!first&&equal(value,platformLatest.get(index)))return;if(row.platform.valid(value)){";
const PLATFORM_CHANGED: &str = "function platformChanged(){if(!r.isConnected)platformRetire();if(!hidden&&platformFrame===null)platformFrame=requestAnimationFrame(()=>platformSample());}\n";
const PLATFORM_RETIRE: &str = "
function platformRetire(){if(platformEntry.status==='OwnerGone')return;hidden=true;platformEntry.status='OwnerGone';if(platformFrame!==null)cancelAnimationFrame(platformFrame);platformFrame=null;";
const PLATFORM_LIFETIME: &str = r#"removeEventListener('pagehide',platformPageHide);removeEventListener('pageshow',platformPageShow);r.removeEventListener('exact-retire',platformRetire);if(wake!==null)clearTimeout(wake);wake=null;for(const entry of book.values())if(entry.status==='Pending'){entry.status='OwnerGone';entry.controller.abort();}}
const platformPageHide=event=>{if(!event.persisted)platformRetire();},platformPageShow=event=>{if(event.persisted)platformChanged("#;
const PLATFORM_LIFETIME_RELEASE: &str = r#"removeEventListener('pagehide',platformPageHide);removeEventListener('pageshow',platformPageShow);r.removeEventListener('exact-retire',platformRetire);if(wake!==null)clearTimeout(wake);wake=null;for(const entry of book.values())if(entry.status==='Pending'){book.delete(entry.capability);entry.controller.abort();}}
const platformPageHide=event=>{if(!event.persisted)platformRetire();},platformPageShow=event=>{if(event.persisted)platformChanged("#;
const PLATFORM_LIFETIME_END: &str = r#");};
addEventListener('pagehide',platformPageHide);addEventListener('pageshow',platformPageShow);r.addEventListener('exact-retire',platformRetire);
"#;

#[cfg(test)]
mod tests {
    use super::*;
    use exact_plan::{ResourcesId, ResourcesRow};

    fn compiled() -> exact_plan::Plan {
        contract::compile("type Viewport = {\n  width: number,\n}\ncomponent App:\n  resource viewport = exactViewport() as shape Viewport\n  view:\n    text `${viewport.width}`\n").unwrap()
    }

    #[test]
    fn seeded_transactional_sample_requires_commit_and_rollback_hooks() {
        let plan =
            contract::compile(include_str!("../tests/fixtures/viewport/gated.contract")).unwrap();
        let plan = Plan::new(&plan);
        let runtime = crate::mutation::full_transaction();
        assert!(platform_wire(&plan, runtime.clone()).is_ok());
        for anchor in [
            "const saved=snapshot();",
            "commitView();",
            "putBack(saved);forced.clear();",
        ] {
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(platform_wire(&plan, runtime.replace(anchor, &replacement))
                    .unwrap_err()
                    .contains(anchor));
            }
        }
    }

    #[test]
    fn seeded_platform_counter_hooks_require_one_anchor() {
        assert!(platform_helpers(PLATFORM_RUNTIME, true, false, true, false).is_ok());
        for anchor in [
            "/*platform.sample*/",
            "/*platform.capability*/",
            "/*platform.indices*/",
            "/*platform.index-invalid*/",
            "/*platform.turn-facts*/",
            "/*platform.gate-read*/",
            "/*platform.gate-dirty*/",
            "/*platform.replay*/",
            "/*platform.gate*/",
        ] {
            for replacement in [String::new(), anchor.repeat(2)] {
                assert!(platform_helpers(
                    &PLATFORM_RUNTIME.replace(anchor, &replacement),
                    true,
                    false,
                    true,
                    false,
                )
                .is_err());
            }
        }
    }
    #[test]
    fn viewport_refusals_name_the_condition_and_its_fix() {
        type RefusalCase = (fn(&mut ResourcesRow), &'static str, &'static str);

        let compiled = compiled();
        let cases: [RefusalCase; 7] = [
            (|r| r.args.len = 1, "arguments", "Call exactViewport()"),
            (|r| r.keep = true, "keep", "Remove keep"),
            (
                |r| r.reader = true,
                "store reader",
                "answered by exactViewport()",
            ),
            (
                |r| r.initial.len = 1,
                "initial value",
                "let the document answer",
            ),
            (
                |r| r.placeholder = Some(ResourcesId(0)),
                "placeholder",
                "Remove the else clause",
            ),
            (
                |r| r.placeholder_value.len = 1,
                "placeholder",
                "Remove the else clause",
            ),
            (|r| r.each.len = 1, "request family", "inside the component"),
        ];
        for development in [false, true] {
            let mut plan = Plan::new(&compiled);
            plan.facts.development = development;
            platform_row(&plan, &plan.resources[0]).unwrap();
            for (mutate, condition, fix) in cases {
                let mut row = plan.resources[0].clone();
                mutate(&mut row);
                let reason = platform_row(&plan, &row).unwrap_err();
                assert!(
                    reason.contains(condition) && reason.contains(fix),
                    "{reason}"
                );
            }
        }
    }

    #[test]
    fn data_bake_cannot_turn_a_viewport_declaration_into_a_store_reader() {
        let mut plan = compiled();
        let before = plan.resources[0].clone();
        let mut baked = contract::bake(plan.clone(), ()).unwrap();
        assert_ne!(baked.resources[0].initial, before.initial);
        baked.resources[0].reader = true;
        assert!(platform_row(&Plan::new(&baked), &baked.resources[0]).is_err());
        preserve_viewport_rows(&mut plan, |plan| {
            *plan = baked;
            Ok::<_, ()>(())
        })
        .unwrap();
        assert_eq!(plan.resources[0], before);
        platform_row(&Plan::new(&plan), &plan.resources[0]).unwrap();
    }
}
