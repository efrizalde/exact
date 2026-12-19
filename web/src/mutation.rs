//! Transactional mutation lowering, compared with the runner (LLP 1172.011 E10).
use crate::plan::Plan;
use crate::{
    census::Census,
    projection::Page,
    resource::{quote, slots, view},
    window_mode,
};
use exact_plan::{Opcode, TypeKind};
type Checked<T> = Result<T, String>;

const COLD_TRANSPORT_MIN_VIEW_ROWS: usize = 1200;
pub(crate) const BIND_STYLE: &str =
    "if(name==='style'){hostBindStyle(node,row.attrs['data-site'],value);continue;}";

pub(crate) fn large_view(shell: &Plan) -> bool {
    shell.nodes.len()
        + shell.regions.len()
        + shell.arms.len()
        + shell
            .bindings
            .iter()
            .filter(|b| !crate::projection::props::hatch(b))
            .count()
        >= COLD_TRANSPORT_MIN_VIEW_ROWS
}

pub(crate) fn script(
    plan: &Plan,
    page: &mut Page,
    census: &mut Census,
    development: bool,
    authored: Option<&Plan>,
) -> Checked<()> {
    use crate::active::events;
    crate::commands::share_dialog_copies(plan, authored)?;
    plan.facts
        .length_stops
        .get_or_init(|| census.length_stops.clone());
    let plan_hover = events::hover(authored.unwrap_or(plan));
    let popovers = crate::commands::popovers(authored.unwrap_or(plan), census.fragment.is_some());
    let cold = plan.facts.cold_region.is_some();
    let detached = census.literal_regions && !census.split_regions;
    let kinds = if cold {
        crate::regions::handlers(plan)
    } else {
        events::kinds(plan)
    };
    let hover = kinds.contains(&exact_plan::EventKind::Hover);
    let retire = (if cold { hover } else { plan_hover })
        || kinds.contains(&exact_plan::EventKind::Resize)
        || kinds.contains(&exact_plan::EventKind::Pointerdown);
    let platform = crate::resource::sources::platforms(plan);
    let no_requests =
        plan.fetches.is_empty() && plan.resources.is_empty() && plan.mutations.is_empty();
    if let Some(why) = crate::admission::auth::refusal(plan, census, true) {
        return Err(why.into());
    }
    let deferred_local = census.split_regions && !cold && no_requests;
    let local = deferred_local
        || crate::tx_opt::no_delivery_routed(plan, development, cold)
        || crate::list_window::enabled(plan) && no_requests && plan.timers.is_empty() && !cold
        || ((!development || crate::window_mode::enabled(plan) && plan.axes.len() == 1)
            && (crate::projection::nodes::controlled(plan)
                || plan.facts.local_style_turn()
                || crate::mode::retained(plan))
            && !crate::commands::enabled(plan)
            && plan.router.is_none_or(|router| {
                plan.facts.local_style_turn()
                    && !crate::routes::enabled(plan)
                    && unread_router(plan, router)
            })
            || crate::commands::selected(plan).scheme && !crate::commands::browser(plan)
            || plan_hover)
            && no_requests
            && (plan.timers.is_empty() || plan_hover)
            && !cold;
    if census.split_regions && local {
        local_request_rows(plan)?;
    }
    if !development
        && plan.router.is_some()
        && !crate::routes::stateful(plan)
        && !platform
        && !local
    {
        return Err("mutation routes".into());
    }
    let (mut reply_source, app_mutations) = host::mutation_sends(plan)?;
    let full_plan;
    let cap_plan = if plan.facts.tx_split {
        full_plan = plan.selection();
        &full_plan
    } else {
        plan
    };
    let (derives, bindings) = crate::bindings::selection(cap_plan);
    plan.facts.derive_cache.set(derives);
    plan.facts.binding_graph.set(
        bindings
            || crate::resource::sources::platforms(cap_plan)
            || crate::mode::retained(cap_plan),
    );
    let instances = crate::bindings::scoped(cap_plan)
        || plan.component_def_frames.iter().any(|df| df.slots.len > 0)
        || authored.map_or_else(
            || {
                cap_plan
                    .slots
                    .iter()
                    .any(|s| s.owner.is_some() && crate::resource::sources::delayed(cap_plan, s))
            },
            crate::routes::expanded,
        );
    let instance_slots = crate::routes::InstanceSlots::select(plan, development, instances)?;
    let flat = !cold
        && !crate::regions::eligible(plan)
        && ((plan.facts.tx_split && !plan.regions.is_empty())
            || plan.regions.iter().enumerate().any(|(id, r)| {
                crate::regions::included(plan, r.parent, r.arm)
                    && (r.kind != exact_plan::RegionKind::When
                        || crate::routes::joined(plan)
                        || plan.facts.binding_graph.get()
                        || census.data_regions && crate::regions::route_test(plan, id).is_some())
            }));
    plan.facts.flat_view.set(flat);
    let reached = slots(plan);
    if let Some(continuation) = authored.filter(|original| original.facts.cold_region.is_some()) {
        if reached != slots(continuation) {
            return Err("Cold entry and continuation have different slot layouts".into());
        }
    }
    let emitted_start = census.emitted_handlers;
    let mut controls = crate::control::Hooks::for_plan(
        authored.unwrap_or(plan),
        plan,
        retire,
        census.fragment.is_some(),
    );
    controls.continuation = census.split_regions;
    controls.presses = page.cold.ordered();
    controls.cold_ime = page.cold.reader;
    if !census.split_regions && !plan.facts.tx_split {
        controls.fresh_only(page.cold_control.is_some(), page.cold);
    }
    controls.adopt_discrete = page.cold.discrete && !controls.activates_early();
    use crate::regions::Edit;
    let mut js = crate::expr::SCRIPT_START.to_owned();
    const ROOT: &str = "const r=document.currentScript.parentElement;";
    // A data split activation runs as a module, which has no current script.
    let data_module = census.data_regions && !cold;
    let module_url = data_module
        || plan
            .facts
            .cold_region
            .as_ref()
            .is_some_and(|cold| cold.module_url);
    let remove = if module_url {
        "regionScript.remove();"
    } else if census.fragment.is_some() {
        "document.currentScript?.remove();"
    } else {
        "document.currentScript.remove();"
    };
    if census.split_regions {
        page.region_edits
            .push(Edit::at(js.len(), ROOT, Some(String::new())));
    }
    if module_url {
        js.push_str("const r=regionScript.parentElement;");
    } else if let Some(id) = &census.fragment {
        let host = quote(id);
        js.push_str(&format!("const r=document.currentScript?.parentElement??document.getElementById({host}).shadowRoot;"));
    } else {
        js.push_str(ROOT);
    }
    if let Some(drag) = crate::height_drag::selected(plan) {
        page.drag_style = drag.style()?;
        drag.script(&mut js);
    }
    let launch = !page.request_head.sources.is_empty();
    let routed = crate::routes::activated(plan, development);
    let standalone = routed
        && census.embed.is_none()
        && local
        && !development
        && census.fragment.is_none()
        && !census.split_regions
        && !census.literal_regions
        && crate::routes::standalone(authored.unwrap_or(plan));
    if standalone {
        js.push_str(&crate::routes::codec::opening(plan));
        js.push_str(&crate::routes::opening_address());
    }
    let routed = routed && !standalone;
    let kept_windows = if routed {
        crate::list_window::kept_ports(
            plan,
            crate::resource::repeat_keys_qualified(plan, instances, census.session_selection),
        )
    } else {
        None
    };
    // Count the authored view before launch sharing and mode-specific lowering.
    let shell = authored.unwrap_or(plan);
    let startup = routed && page.initial_read && !platform && large_view(shell);
    page.startup_boundary = startup;
    if launch {
        js.push_str(&crate::routes::requests::attach_launch(startup));
        if development {
            js.push_str("r.routeRequestWork=launch.work;");
        }
    }
    js.push_str(&page.cold.activation());
    let restore_controls = startup && controls.restores_at_startup();
    controls.startup_restore = restore_controls;
    let bootstrap = controls.bootstrap(startup, page.cold.actions() && page.cold.choice_reader)?;
    if census.split_regions && !controls.retire().is_empty() {
        page.region_edits.push(Edit::template(
            js.len(),
            &bootstrap,
            "r.addEventListener('input',controlObserve,true);",
            "regionListen(r,'input',controlObserve,true);",
        )?);
    }
    if census.split_regions && controls.change {
        page.region_edits.push(Edit::template(
            js.len(), &bootstrap, "const controlOffers=r._controlOffers??=new Set();",
            "const controlOffers=r._controlOffers??new Set();regionSetup.push(()=>{r._controlOffers??=controlOffers;});",
        )?);
    }
    js.push_str(&bootstrap);
    let shape_start = js.len();
    let shapes = plan
        .facts
        .shapes
        .get_or_init(|| crate::shapes::Shapes::select(plan, census));
    let remove_script = page.cold.actions() || crate::projection::nodes::controlled(plan);
    if remove_script {
        if census.split_regions {
            page.region_edits
                .push(Edit::at(js.len(), remove, Some(String::new())));
        }
        js.push_str(remove);
    }
    if development {
        js.push_str(if platform {
            "const $work={derives:{},bindings:0,writes:0,parses:0,turns:0,leafWork:0,rowVisits:0,patchRows:0,domScans:0};r.turnWork=$work;"
        } else {
            "const $work={derives:{},bindings:0,writes:0,parses:0,turns:0,leafWork:0};r.turnWork=$work;"
        });
    }
    let maximum_start = js.len();
    let visit = routed && crate::routes::visit_state(plan);
    let excluded = if visit {
        crate::visit_writes::indices(authored.unwrap_or(plan), reached, &census.visit_excluded)?
    } else {
        Vec::new()
    };
    if visit {
        plan.facts.visit_restored_slots.replace(
            reached
                .iter()
                .copied()
                .enumerate()
                .filter_map(|(index, slot)| excluded.binary_search(&index).is_err().then_some(slot))
                .collect(),
        );
    }
    if let Some(cold) = &plan.facts.cold_region {
        js.push_str(&cold.prelude);
    }
    // A tab panel can contain a stack of visits without its own Back action.
    let tabpanel = crate::output::plan_has_tabpanel(plan);
    let panes =
        crate::routes::joined(plan) && (tabpanel || crate::resource::outlet_key(plan).is_some());
    if routed {
        let split_active = crate::routes::split::active(plan, census);
        let cover = crate::output::covering_script_if(
            panes && !page.covered && census.embed.is_none() && !split_active,
            tabpanel,
        );
        if census.split_regions && !cover.is_empty() {
            page.region_edits.push(Edit::covering(js.len(), &cover));
        }
        js.push_str(&cover);
        let defer_nav = crate::tx_opt::defer_nav_eligible(
            plan,
            development,
            startup,
            visit,
            census.embed.is_some(),
            split_active,
        );
        if !launch && !census.region_template && !defer_nav {
            if census.shared_region_url {
                page.region_edits.push(Edit::route_url(js.len()));
            } else {
                js.push_str(&crate::routes::prelude(plan, true, split_active));
            }
        }
        plan.facts.embed_non_doc.set(
            census
                .embed
                .as_ref()
                .is_some_and(|e| e.history != crate::route_embed::HistoryMode::Document),
        );
        let full_session = crate::routes::session(
            plan,
            local,
            false,
            startup,
            kept_windows.unwrap_or_default(),
        )?;
        let session = if defer_nav {
            crate::tx_opt::cold_nav_core(plan, &full_session)?
        } else {
            full_session
        };
        if census.split_regions {
            let continuation = crate::routes::session(
                plan,
                deferred_local,
                true,
                false,
                kept_windows.unwrap_or_default(),
            )?;
            page.region_edits
                .push(Edit::at(js.len(), &session, Some(continuation)));
        }
        js.push_str(&session);
    }
    let persisted_slots = crate::web_persist::eligible_slots(plan, census, &reached);
    if !persisted_slots.is_empty() {
        js.push_str(&crate::web_persist::runtime(
            plan,
            &persisted_slots,
            census.settings.as_ref(),
        )?);
    }
    for (i, id) in reached.iter().enumerate() {
        census.record(format!("slot {id}"), "script");
        let init = crate::web_persist::wrap_init(
            &persisted_slots,
            i,
            crate::resource::sources::initial(plan, *id, census),
        );
        let declaration = format!("let s{i}={init};");
        if census.split_regions && excluded.binary_search(&i).is_err() {
            page.region_edits.push(Edit::at(
                js.len(),
                &declaration,
                Some(format!(
                    "let s{i}=Object.hasOwn(regionState.slots,{i})?regionState.slots[{i}]:{init};"
                )),
            ));
        }
        js.push_str(&declaration);
    }
    let initializers = crate::resource::sources::root_initializers(plan, census);
    let late = initializers.is_some();
    if let Some(initializers) = initializers {
        js.push_str(&initializers);
    }
    let values = (0..reached.len())
        .map(|i| format!("s{i}"))
        .collect::<Vec<_>>()
        .join(",");
    js.push_str(&format!(
        "const read=()=>[{values}],restore=v=>{{[{values}]=v}}"
    ));
    if !plan.mutations.is_empty() {
        let writes = reached
            .iter()
            .map(|id| {
                plan.mutations
                    .iter()
                    .position(|m| m.slot.0 == *id)
                    .map_or("-1".into(), |i| i.to_string())
            })
            .collect::<Vec<_>>()
            .join(",");
        js.push_str(&format!(",writes=[{writes}]"));
    }
    js.push(';');
    if crate::resource::sources::extended(plan) {
        js.push_str(&crate::resource::sources::helpers(plan));
    }
    let write_start = js.len();
    js.push_str(crate::tx_opt::apply_write(plan, development));
    let write_span = write_start..js.len();
    reply_source |=
        crate::tx_opt::emit_source_tables(plan, development, &reached, page, census, &mut js)?;
    if crate::routes::joined(plan) {
        js.push_str(if crate::expr::indexed(plan) {
            "];const k='';const items=[];const indices=[];"
        } else {
            "];const k='';const items=[];"
        });
    } else {
        js.push_str("];const k='';");
    }
    if routed && !plan.route_guards.is_empty() {
        js.push_str(&crate::routes::emit_guards(plan, &reached)?);
        if !startup {
            js.push_str("routeGuardEnforce();");
        }
    }
    plan.facts.view_each.set(false);
    plan.facts.range_selection.set(false);
    plan.facts.fixed_text_range.set(false);
    plan.facts.fixed_buttons.set(None);
    plan.facts.range_prior.set(false);
    plan.facts.filtered_text.set(false);
    plan.facts.compared_rows.borrow_mut().clear();
    plan.facts.display_rows.borrow_mut().clear();
    plan.facts.filtered_rows.set(false);
    plan.facts.covered_regions.set(false);
    plan.facts.member_collection.set(false);
    plan.facts.member_version.set(false);
    plan.facts.visit_resource_inputs.set(false);
    let head_helpers = plan.facts.expr_helpers.take();
    census.mode_children = false;
    census.list_windows = Default::default();
    let view = view(plan, None, None, census, instances);
    page.view_helpers = plan.facts.expr_helpers.get();
    plan.facts
        .expr_helpers
        .set(head_helpers.union(page.view_helpers));
    census.emitted_component_defs.clear();
    let view_functions = census.view_functions.take();
    let mut view = view?;
    let direct_ranges = plan.facts.range_selection.get()
        || plan.facts.fixed_text_range.get()
        || plan.facts.fixed_buttons.get().is_some()
        || plan.facts.filtered_text.get();
    let root_only = direct_ranges
        && (no_requests || crate::resource::sources::subscription_only(plan))
        && crate::resource::range_rows::root_cache(plan);
    let instances = instances && !root_only;
    let scoped = crate::bindings::scoped(plan) && !root_only;
    let mut head = std::mem::take(&mut js);
    let transport = crate::routes::requests::Transport {
        startup,
        eager: page.request_head.eager,
        development,
        keyed: crate::resource::sources::keyed(plan),
        mutations: !plan.mutations.is_empty(),
        app_mutations,
        modules: !plan.modules.is_empty(),
    };
    if transport.mutations {
        js.push_str(&format!(
            "const sourceNames=[{}],origins=[{}];",
            plan.fetches
                .iter()
                .map(|f| quote(plan.str(plan.sources[f.source.0 as usize].name)))
                .collect::<Vec<_>>()
                .join(","),
            plan.fetches
                .iter()
                .map(|f| quote(plan.str(f.origin)))
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    let (range_validation, mut derive_validation, boot_validation) =
        if plan.facts.derive_cache.get() {
            crate::derive::validation(plan)?
        } else {
            Default::default()
        };
    if plan.facts.tx_split && !plan.derives.is_empty() {
        derive_validation.push_str(crate::region_tx::TX_VAL_MARK);
    }
    js.push_str(&range_validation);
    // The resident browser helper reads the cause on the host wire.
    let reply_cause = development && census.session_selection && reply_source;
    let kept_indices = if !cold && !local && !development {
        crate::web_keep::eligible_indices(plan, census)
    } else {
        Vec::new()
    };
    let has_kept = !kept_indices.is_empty();
    let runtime = if cold {
        include_str!("region-turn.js").to_owned()
    } else {
        let read_only = crate::resource::sources::read_only(plan);
        let template = host::request_template(
            include_str!("mutation.js"),
            !local && !read_only,
            // Keep the scheduler for host-managed pages and work that can land later.
            development
                || routed
                || crate::admission::auth::declared(plan)
                || plan
                    .mutations
                    .iter()
                    .any(|m| m.mode == exact_plan::MutationMode::Queue || m.then.is_some()),
        );
        let template = if !development && read_only {
            events::replace_once(&template, "function schedule(){}", "")?
        } else {
            template
        };
        let template = crate::admission::auth::reply_fields(plan, &template)?;
        let template = reply_recovery(&template, reply_source, reply_cause)?;
        let template = crate::resource::request_mount(&template, plan)?;
        let template = crate::commands::turn_template(plan, &template, popovers)?;
        let template = checkpoint(
            &template,
            local,
            late,
            (instances && instance_slots.snapshot(plan)).then_some(&instance_slots),
        )?;
        let template = plan.facts.replies.transport(template, launch)?;
        transaction_with_requests(
            &template,
            local,
            launch,
            transport,
            crate::resource::sources::extended(plan),
            has_kept,
            plan.facts
                .drawings
                .enabled()
                .then(|| crate::drawing::runtime(&plan.facts.drawings))
                .as_deref()
                .map(|runtime| (runtime, crate::viewport_list::enabled(plan))),
        )?
    };
    let runtime = crate::bindings::cache_turn(plan, &runtime, instances)?;
    let focus = crate::commands::selected(plan).focus;
    let shaped = plan
        .view_nodes()
        .any(|(site, _)| shapes.site(site).is_some());
    let mut adopt_site = page.cold.bind_action(plan, shaped);
    if !controls.ordinary && controls.activates_early() {
        crate::control::admission::writer();
        adopt_site.push_str("if(row.control)controlRow(node,row,false,true);");
    } else if !controls.ordinary && controls.adopt_discrete {
        crate::control::admission::writer();
        adopt_site.push_str("if(row.control===1)controlRow(node,row,false);");
    }
    let offsets = crate::projection::props::offsets(plan);
    if offsets {
        js.push_str(crate::projection::props::SCROLL_OFFSETS);
        adopt_site.push_str("scrollOffsets(node,row.attrs);");
    }
    if focus {
        adopt_site.push_str("rememberFocusRow(node,row);");
    }
    crate::media::push_adopt_hooks(plan, &mut adopt_site);
    if controls.ordinary && restore_controls {
        adopt_site.push_str(
            "if(controlRestored&&row.control)controlRestored.set(node,controlRead(node));",
        );
    }
    adopt_site.push_str(if census.session_selection {
        concat!(
            "if(node.localName!==row.tag||node.dataset.testid!==row.attrs['data-testid'])hostAdoptionAgrees=false;",
            "if(row.attrs['data-site']!==undefined){",
            "if(hostAdoptionAgrees)node.dataset.site=row.attrs['data-site'];",
            "if(node._hostStyleOwner===undefined)node._hostStyleOwner=hostStyleOwner;}"
        )
    } else if development {
        concat!(
            "if(node.localName!==row.tag||node.dataset.testid!==row.attrs['data-testid'])hostAdoptionAgrees=false;",
            "if(hostAdoptionAgrees){if(row.attrs['data-site']!==undefined)node.dataset.site=row.attrs['data-site'];}"
        )
    } else {
        ""
    });
    let adopt_rows = crate::viewport_list::adopt_rows(plan, development, startup);
    // Metadata lives in the document head. It has no cold child in the keyed pane.
    let adopt_rows = if crate::head::enabled(plan) {
        format!("if(parent.children.length!==rows.length)rows=rows.filter(row=>!row.attrs?.['data-head']);{adopt_rows}")
    } else {
        adopt_rows.into()
    };
    let runtime = crate::control_emission::parts(
        &runtime,
        &[
            ("adopt-rows", &adopt_rows),
            (
                "window-adopt",
                if page.window_baked {
                    "&&row.windowPitch===undefined"
                } else {
                    ""
                },
            ),
            ("adopt-site", &adopt_site),
        ],
    )?;
    let runtime = runtime.replace(
        "/*finite*/",
        if crate::resource::guarded(plan, None) {
            include_str!("finite.js")
        } else {
            ""
        },
    );
    let runtime = if routed {
        route_turn(plan, runtime, visit, local)?
    } else {
        runtime
    };
    let has_guards = routed && !plan.route_guards.is_empty();
    let has_settled_guards = has_guards && plan.route_hold_slot().is_some();
    let has_split_push = routed && !plan.route_splits.is_empty();
    let runtime = runtime
        .replace(
            "/*guard.enforce*/",
            if has_guards {
                "routeGuardEnforce();"
            } else {
                ""
            },
        )
        .replace(
            "/*guard.settled*/",
            if has_settled_guards {
                "routeSettled.add(entry.resource);"
            } else {
                ""
            },
        )
        .replace(
            "/*split-push.save*/",
            if has_split_push {
                "splitPush:routeSplitPush,"
            } else {
                ""
            },
        )
        .replace(
            "/*split-push.restore*/",
            if has_split_push {
                "routeSplitPush=saved.splitPush;"
            } else {
                ""
            },
        );
    let runtime = runtime.replace("/*route.prepare*/", "");
    let window_pins = census.mode_children && crate::window_mode::managed_pins(plan);
    let runtime = crate::window_mode::turn(plan, runtime, window_pins)?;
    let runtime = crate::leaf_updates::turn(plan, runtime)?;
    // Direct selection handlers write through to the live slots. A draft would overwrite them.
    let draft = root_only
        && !plan.facts.range_selection.get()
        && crate::resource::transactional(plan)
        && local
        && no_requests
        && !cold
        && !routed
        && !census.split_regions
        && plan.timers.is_empty()
        && !plan_hover
        && range_validation.is_empty();
    let runtime = if draft {
        head.replace_range(write_span, "");
        host::draft(&runtime)?
    } else {
        runtime
    };

    let runtime = events::replace_once(&runtime, "/*turn.validate*/", &derive_validation)?;
    let runtime = if development {
        crate::turn_work::instrument(&runtime)?
    } else {
        runtime.replace(",capabilities=[],work=[],cancelled=[],deliveries=[]", "")
            .replace("capabilities.push(capability);", "")
            .replace("cancelled.push(entry.capability.ticket);", "")
            .replace("work.push({ticket,forced,method:request.method,url:request.url,body:request.body,headers:request.headers});", "")
            .replace("deliveries.push({ticket:capability.ticket,kind:reply.kind||'Response',verdict:result});", "")
            .replace("function complete(capability,reply){const result=deliver(capability,reply);return result;}", "const complete=deliver;")
            .replace("defer=false,", "")
            .replace("defer?'Accepted':", "")
            .replace("hidden||defer||pumping", "hidden||pumping")
            // Retire entries now to keep release scans O(live) (LLP 1247.002 D1).
            .replace(
                "for(const entry of book.values())if(entry.status==='Pending'&&!wanted.includes(entry)){entry.status='Cancelled';",
                "for(const entry of book.values())if(entry.status==='Pending'&&!wanted.includes(entry)){book.delete(entry.capability);",
            )
            .replace("entry.status='Consumed';", "book.delete(capability);")
            .replace(
                "for(const entry of book.values())if(entry.status==='Pending'){entry.status='OwnerGone';",
                "for(const entry of book.values())if(entry.status==='Pending'){book.delete(entry.capability);",
            )
    };
    let numeric = plan.fetches.iter().any(|f| {
        plan.sources[f.source.0 as usize]
            .params
            .iter()
            .any(|p| plan.type_(plan.source_params[p.0 as usize].ty).kind == TypeKind::Number)
    });
    let runtime = if crate::resource::guarded(plan, None) && numeric {
        runtime
    } else {
        runtime.replace("args.forEach(finite);", "")
    };
    let blur = retire && events::focus_loss(&kinds);
    let runtime = crate::active::events::retirement_turn(
        runtime,
        hover,
        blur,
        crate::commands::transactional(plan),
    )?;
    let runtime = crate::commands::scheme_turn(plan, runtime, census.scheme_cookie.as_ref())?;
    let runtime = crate::number_rows::wire(plan, runtime, true)?;
    let delivery = !cold && !local;
    let runtime = if delivery {
        crate::resource::sources::wire(plan, runtime, &instance_slots, late, development)?
    } else {
        runtime
    };
    let runtime = crate::commands::wire(plan, runtime, development, popovers, data_module)?;
    let runtime = crate::world::wire(plan, runtime)?;
    let runtime = crate::media::wire(plan, runtime)?;
    let runtime =
        crate::admission::clock::wire(plan, runtime, delivery, census.split_regions && !cold)?;
    let runtime = if plan.facts.binding_graph.get() {
        if !delivery || plan.resource_pages.is_empty() {
            if flat {
                js.push_str("const cacheEqual=(a,b)=>Object.is(a,b)||(Array.isArray(a)&&Array.isArray(b)&&shapeSameInputs(a,b));");
            } else {
                js.push_str(crate::bindings::EQUALITY);
            }
        }
        let bindings =
            crate::shapes::kept(plan, crate::bindings::runtime(scoped)?, scoped, root_only)?;
        let bindings = crate::bindings::cache_runtime(
            plan,
            bindings,
            census.split_regions || plan.facts.tx_split,
        )?;
        js.push_str(&crate::leaf_updates::runtime(plan, bindings)?);
        crate::bindings::rollback(&runtime, plan.facts.cold_region.is_some())?
    } else {
        runtime
    };
    let runtime = crate::web_persist::wire_commit(!persisted_slots.is_empty(), runtime);
    let runtime = crate::app_data::esm::wire(plan, runtime, delivery)?;
    let runtime = crate::web_keep::wire_runtime(plan, &kept_indices, routed, runtime, &mut head);
    if plan.facts.app_module.enabled() {
        head = crate::app_data::esm::wire_route_gates(head, crate::routes::repeat_page_gates(plan));
    }
    let runtime = if delivery && !plan.resource_pages.is_empty() {
        crate::resource::sources::order_gates(plan, &mut head, runtime)?
    } else {
        runtime
    };
    js.push_str(&crate::app_data::esm::runtime(plan));
    js.push_str(&crate::world::runtime(plan, development));
    js.push_str(&crate::modules::runtime(plan, census));
    js.push_str(&crate::motion::runtime(plan));
    js.push_str(&crate::media::runtime(plan));
    js.push_str(crate::wall_time::elements(plan));
    // A stream callback may be the only reader of a derive.
    crate::live_replies::emit(plan, census, &mut js);
    let has_derives = !plan.facts.derive_functions.borrow().is_empty()
        || (plan.facts.tx_split && !plan.derives.is_empty());
    // A derive can run before the transaction body. Define its helpers beside it.
    let equality = if (!cold || has_derives) && crate::expr::Helper::Equal.needed(plan) {
        crate::derive::equality()
    } else {
        ""
    };
    let runtime = if cold {
        runtime
    } else {
        events::replace_once(
            &runtime,
            "/*turn.equality*/",
            if has_derives { "" } else { equality },
        )?
    };
    let definitions = if !has_derives {
        String::new()
    } else {
        format!(
            "{}{}{}",
            equality,
            crate::derive::runtime(scoped, plan.facts.covered_regions.get(), root_only)?,
            plan.facts
                .derive_functions
                .borrow()
                .values()
                .cloned()
                .collect::<String>()
        )
    };
    js.push_str(&runtime);
    let omit_dead_each = !development
        && !plan
            .regions
            .iter()
            .any(|r| r.kind == exact_plan::RegionKind::Each);
    let needs_each = plan.facts.view_each.get() || plan.facts.filtered_text.get();
    if needs_each || !cold && !direct_ranges && !omit_dead_each {
        let each = crate::resource::RUNTIME
            .lines()
            .find(|s| s.starts_with("function each("))
            .ok_or("Restore the keyed row runtime")?;
        let named =
            flat && (needs_each || plan.facts.tx_split || crate::viewport_list::enabled(plan));
        js.push_str(&crate::resource::each_runtime(plan, each, named)?);
        js.push('\n');
    }
    let viewport_lists = crate::viewport_list::enabled(plan);
    let mode_sheet = census.fragment.is_some() && !census.mode_css.is_empty() && !viewport_lists;
    if mode_sheet {
        js.push_str("const modeSheet=Array.from(r.children).findLast(n=>n.matches('style[data-exact-mode-sheet]'));");
    }
    let count_platform = development && platform;
    let count_scans = count_platform && !viewport_lists;
    let pins = match (census.mode_children, window_pins) {
        (false, _) => "",
        (true, true) => "if(row.pins||row.mode)pinChildren(node,row);",
        (true, false) => "if(row.pins)pinChildren(node,row);",
    };
    // Retained hover targets keep their listener table when the full session takes over.
    let multi = if cold && !plan_hover {
        census.events_multiple
    } else {
        events::multiple(plan)
    };
    let retire_events = if retire { "retireEvents(node);" } else { "" };
    let retire_pins = if window_pins { "dropPins(node);" } else { "" };
    let retire_surfaces = crate::media::retire_surface_hooks(plan);
    let drawing = plan.facts.drawings.enabled();
    let retire_window = if census.list_windows.enabled() {
        "windowDropTree(node);"
    } else {
        ""
    };
    let remove_tree = format!("{retire_window}{retire_pins}{retire_events}{retire_surfaces}");
    let conditional = plan.regions.iter().any(|region| {
        region.kind == exact_plan::RegionKind::When
            && crate::active::reads_state(plan, region.subject)
    });
    // A viewport list places rows through its own cursor, which the stable
    // placement of a focused row does not know.
    let stable = conditional && !crate::viewport_list::enabled(plan);
    let mut row_hooks = controls.rows(&remove_tree, stable);
    let range_retire = if crate::viewport_list::enabled(plan) && !row_hooks.retire.is_empty() {
        std::mem::replace(&mut row_hooks.retire, "viewportRetire(node);".into())
    } else {
        String::new()
    };
    if offsets {
        row_hooks
            .attrs
            .insert_str(0, "if(name==='scrollLeft'||name==='scrollTop')continue;");
        row_hooks.record.push_str("scrollOffsets(node,row.attrs);");
    }
    row_hooks.window_rows = census.list_windows.enabled();
    row_hooks.window_items = census.list_windows.patch_items;
    row_hooks.window_reach = census.list_windows.reach;
    row_hooks.window_measured_reach = (
        census.list_windows.measured_reach,
        census.list_windows.measured_end,
    );
    row_hooks.window_scroll = census.list_windows.scroll;
    row_hooks.window_margin = (census.list_windows.edge_margin, census.list_windows.margin);
    row_hooks.contained_reach =
        !row_hooks.window_reach || crate::list_window::unwindowed_reach(plan);
    if row_hooks.window_rows
        && row_hooks.control_dispatch.is_none()
        && !plan.nodes.iter().any(|n| {
            crate::projection::nodes::plan_element(plan, &n).is_ok_and(|(tag, _)| {
                matches!(tag.as_str(), "input" | "select" | "textarea" | "option")
            })
        })
    {
        row_hooks.row_input = false;
        row_hooks.attrs.clear();
    }
    if cold
        && !plan.view_nodes().any(|(_, node)| {
            controls.ordinary
                || crate::regions::included(plan, node.parent, node.arm)
                    && crate::projection::nodes::plan_element(plan, &node)
                        .is_ok_and(|(tag, _)| tag == "input")
        })
    {
        row_hooks.row_input = false;
        row_hooks.click = "";
    }
    row_hooks.retain_events = crate::viewport_list::retain_events(plan)
        && !(development && crate::window_mode::bare(plan).is_some());
    if development {
        row_hooks.attrs.insert_str(0, BIND_STYLE);
    }
    if drawing {
        row_hooks
            .record
            .push_str("if(row.draw){if(fresh)node.hidden=true;drawBatch.push([node,row.draw]);}");
    }
    crate::focus::wire_rows(plan, &mut row_hooks);
    crate::media::push_row_hooks(plan, &mut row_hooks);
    row_hooks.after_patch = crate::head::patch_end(authored.unwrap_or(plan), census);
    let retained_scroll = routed && crate::route_scroll::enabled(plan);
    if retained_scroll {
        crate::route_scroll::wire_mount(&mut row_hooks);
    }
    let split = routed && crate::routes::split::active(plan, census);
    if plan.facts.media.enabled() && !split {
        row_hooks.after_patch =
            crate::media::after_patch(!row_hooks.after_patch.is_empty(), false, true);
    }
    if routed {
        let win_runtime = crate::route_window::runtime(
            plan,
            census.app_id.as_deref(),
            census.webpage_origin.as_deref(),
        );
        if !win_runtime.is_empty() {
            if census.split_regions {
                head.push_str(&win_runtime);
            } else {
                js.push_str(&win_runtime);
            }
        }
    }
    let (guard, mut inert) = panes
        .then(|| crate::output::inert_patch(plan, controls.change, split))
        .unwrap_or_default();
    if split {
        row_hooks.record.push_str("routeSplitRemember(node,row);");
        row_hooks.after_patch = crate::media::after_patch(
            !row_hooks.after_patch.is_empty(),
            true,
            plan.facts.media.enabled(),
        );
        let runtime = crate::routes::split::runtime_for(
            plan,
            development,
            controls.change,
            census.embed.is_some(),
            census.app_id.as_deref(),
        );
        if census.split_regions {
            page.region_edits.push(Edit::template(
                head.len(),
                &runtime,
                "routeSplitMedia.addEventListener(",
                "regionListen(routeSplitMedia,",
            )?);
            head.push_str(&runtime);
        } else {
            js.push_str(&runtime);
        }
        inert = format!("if(!row.split){{{inert}}}");
    }
    row_hooks
        .attrs
        .insert_str(0, crate::bindings::data_attr_step(plan));
    row_hooks.attrs.insert_str(0, guard);
    row_hooks.settle_cancelled_input = !routed;
    row_hooks.layout_pan = events::layout_pan(plan);
    row_hooks.menu_pointer = plan.view_handlers().any(|h| events::menu_record(plan, &h));
    row_hooks.route_blur = crate::routes::commit_blurs(plan);
    row_hooks.unbound_multi_input = !routed
        && multi
        && plan.view_nodes().any(|(_, node)| {
            node.node_type == exact_kernel_style::NodeType::TextInput as u8
                && node
                    .handlers
                    .iter()
                    .any(|id| plan.handler(id).event == exact_plan::EventKind::Input)
                && !crate::projection::nodes::supplies_value(plan, &node)
        });
    let (mut event_helpers, dom) = events::row_wire(
        &kinds,
        cold,
        multi,
        row_hooks.row_input && (!cold || census.input),
        &row_hooks,
        &inert,
        routed,
    )?;
    let dom = if development && crate::window_mode::bare(plan).is_some() {
        events::replace_once(&dom, "node.onclick=row.press?node._door:null;", "if(row.press&&!node._modePress)node.addEventListener('click',node._modePress=node._door);")?
    } else {
        dom
    };
    if census.split_regions && kinds.contains(&exact_plan::EventKind::Submit) {
        // Keep the registration separate from the row writer's later transformations.
        const START: &str = "r.addEventListener('submit',";
        const END: &str = "function attachEvent(";
        let (prefix, rest) = event_helpers
            .split_once(START)
            .ok_or("Submit registration")?;
        if rest.contains(START) {
            return Err("Submit registration occurs more than once".into());
        }
        let (listener, functions) = rest.split_once(END).ok_or("Submit registration end")?;
        let registration = format!("{START}{listener}");
        page.region_edits.push(Edit::at(
            head.len(),
            &registration,
            Some(format!("regionListen(r,'submit',{listener}")),
        ));
        head.push_str(&registration);
        event_helpers = format!("{prefix}{END}{functions}");
    }
    let dom = event_helpers + &dom;
    let dom = if plan.facts.binding_graph.get() || mode_sheet {
        crate::bindings::dom(&dom, mode_sheet, pins, count_scans, row_hooks.placement())?
    } else {
        dom
    };
    let dom = if split && crate::routes::split::has_resizable(plan) {
        let dom = if dom.contains("old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);") {
            events::replace_once(
                &dom,
                "old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);",
                "if(n.dataset.routeSplitRail===undefined)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);",
            )?
        } else {
            events::replace_once(
                &dom,
                "const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));",
                "const old=new Map(Array.from(parent.children).filter(n=>n.dataset.routeSplitRail===undefined).map(n=>[n.dataset.k,n]));",
            )?
        };
        events::replace_once(
            &dom,
            "for(const row of rows){",
            "for(const row of rows){while(cursor&&cursor.dataset.routeSplitRail!==undefined)cursor=cursor.nextElementSibling;",
        )?
    } else {
        dom
    };
    let shared_door = row_hooks.text_input && row_hooks.control_dispatch == Some(true);
    let dom = if shared_door {
        events::replace_once(
            &dom,
            "r.contains(node)&&node._press?controlRun(node,e,node._press):'Dropped'",
            "controlRun(node,e,node._press)",
        )?
    } else if retire {
        events::replace_once(
            &dom,
            "r.contains(node)&&node._press?",
            "r.contains(node)&&!node._retired&&node._press?",
        )?
    } else {
        dom
    };
    let dom = if retire {
        let anchor = "if(row.text!==undefined){";
        let drop_child = row_hooks.drop_child();
        events::replace_once(
            &dom,
            anchor,
            &format!(
                "{anchor}if(node.firstElementChild){{for(const child of node.children){{{drop_child}retireEvents(child);}}node.textContent='';node._text=null;node._rows=null;}}"
            ),
        )?
    } else {
        dom
    };
    let dom = crate::viewport_list::dom(plan, dom, &range_retire)?;
    let ordered = root_only
        && plan.facts.fixed_buttons.get().is_none()
        && !mode_sheet
        && (!platform || plan.regions.len() == 1 && plan.facts.fixed_text_range.get());
    let mut dom = if ordered {
        dom
    } else {
        crate::viewport_list::preserve(plan, dom, &row_hooks.retire, census.list_windows.enabled())?
    };
    if count_platform {
        const ROWS: &str = "for(const row of rows){";
        dom = events::replace_once(&dom, ROWS, &format!("{ROWS}$work.patchRows++;"))?;
    }
    let cold_patch = !ordered
        && !plan.facts.range_selection.get()
        && crate::tx_opt::cold_patch_eligible(
            plan,
            development,
            restore_controls && !controls.ordinary,
            census,
            focus,
            retire,
            split,
            mode_sheet,
            viewport_lists,
        );
    if cold_patch {
        dom = crate::tx_patch::wire_cold_patch(
            dom,
            crate::head::enabled(authored.unwrap_or(plan)),
            routed && !omit_dead_each,
            plan.facts.fixed_buttons.get(),
            row_hooks.mount,
            row_hooks.placement(),
            &row_hooks.remove(),
            row_hooks.after_patch,
        )?;
    }
    dom = plan.facts.replies.patch(dom)?;
    if let Some(rebind) = row_hooks.rebind.take() {
        page.region_edits
            .push(Edit::at(head.len(), &row_hooks.binding, Some(rebind)));
        page.rebind_controls = true;
    }
    head.push_str(&row_hooks.binding);
    let plain = plan.facts.fixed_text_range.get()
        && pins.is_empty()
        && !retire
        && row_hooks.mount.is_empty()
        && row_hooks.record.is_empty()
        && kinds.iter().all(|k| *k == exact_plan::EventKind::Press);
    let mixed = routed && no_requests && !cold && !split && !mode_sheet && !row_hooks.window_rows;
    if ordered || mixed && plain && !cold_patch && plan.facts.view_each.get() {
        dom = crate::resource::range_rows::ordered_dom(plan, &mut js, dom, plain)?;
    }
    if plan.facts.range_selection.get() {
        js.extend(
            include_str!("range-selection.js")
                .lines()
                .map(str::trim_start)
                .filter(|line| !line.starts_with("//")),
        );
        dom = crate::resource::range_rows::dom(dom)?;
    }
    if !deferred_local && !mode_sheet && !retire && !census.list_windows.enabled() {
        dom = crate::resource::range_rows::unbound_dom(plan, dom)?;
    }
    if plan.facts.binding_graph.get() && crate::leaf_updates::text_preview(plan) {
        js.extend(include_str!("preview-text.js").lines().map(str::trim_start));
        dom = events::replace_once(
            &dom,
            "if(node._text.data!==value)node._text.data=value;",
            "previewText(node._text,value);",
        )?;
    }
    js.push_str(&dom);
    js.push_str(&row_hooks.listeners);
    if census.list_windows.enabled() {
        js.push_str(&crate::list_window::runtime(
            development,
            (routed, routed && kept_windows.is_some()),
            routed
                && authored.is_some_and(|plan| {
                    crate::routes::input(plan) && plan.facts.cold_region.is_none()
                }),
            census.list_windows,
            page.window_baked,
            viewport_lists,
            kinds.contains(&exact_plan::EventKind::Intersect),
            (
                crate::bindings::scoped(plan),
                crate::resource::repeat_keys_qualified(plan, instances, census.session_selection),
                crate::projection::nodes::scoped_ids(plan),
            ),
        )?);
    } else if kinds.contains(&exact_plan::EventKind::Intersect) {
        js.push_str(include_str!("list-window-intersection.js"));
    }
    js = crate::leaf_updates::wire(plan, js)?;
    if census.mode_children {
        js.push_str(&crate::mode::child_runtime(window_pins));
    }

    js.push_str(&window_mode::runtime(
        plan,
        &page.root_mode,
        census,
        window_pins,
    ));
    if development {
        if local {
            js.push_str("const work=[],cancelled=[],capabilities=[],deliveries=[],book=new Map(),wake=null,complete=()=>'UnknownCapability',land=()=>verdict='Accepted',schedule=()=>{};let sample=()=>performance.now();");
        }
        js.push_str(include_str!("mutation-dev.js"));
    }
    if routed && development {
        js.push_str(&crate::routes::development(plan));
    }
    if routed && crate::routes::joined(plan) && development {
        if let Some(detail) = plan
            .resources
            .iter()
            .position(|r| plan.type_(r.ty).kind == TypeKind::Record)
        {
            js.push_str(&format!("const routeFrame=r.routeCheck.frame;r.routeCheck.frame=()=>({{...routeFrame(),detail:resources[{detail}].value}});"));
        }
    }
    if census.refusals.is_empty() && instances {
        let authored = authored.unwrap_or(plan);
        view = crate::routes::instances(
            plan,
            authored,
            (&mut head, &mut js),
            view,
            census,
            startup,
            routed,
            &instance_slots,
        )?;
    }
    js = crate::tx_opt::prune_dead_mutation_runtime(plan, development, delivery, cold_patch, js);
    let mut tail_remove = None;
    if !remove_script
        && crate::routes::joined(plan)
        && plan
            .nodes
            .iter()
            .enumerate()
            .any(|(id, _)| crate::resource::navigation_shell(plan, exact_plan::NodesId(id as u32)))
    {
        tail_remove = Some(js.len());
        js.push_str(remove);
    }
    let mut edit_tables = None;
    if development {
        let targets = serde_json::json!([
            plan.resources
                .iter()
                .map(|r| plan.str(r.name))
                .collect::<Vec<_>>(),
            plan.mutations
                .iter()
                .map(|m| plan.str(m.name))
                .collect::<Vec<_>>()
        ]);
        let held = reached
            .iter()
            .map(|id| plan.str(plan.slots[*id as usize].name))
            .collect::<Vec<_>>();
        let state_schema = exact_plan_observe::state_schema(plan)?;
        let (sites, styles) = if census.edit_only {
            ("[]".into(), "{}".into())
        } else {
            (
                crate::sanitize::escape_inline_script(
                    &serde_json::to_string(&census.sites).unwrap(),
                ),
                crate::sanitize::escape_inline_script(
                    &serde_json::to_string(&census.styles).unwrap(),
                ),
            )
        };
        let sites = host::inspector_sites(sites);
        let targets = crate::sanitize::escape_inline_script(&targets.to_string());
        let state_schema =
            crate::sanitize::escape_inline_script(&serde_json::to_string(&state_schema).unwrap());
        js.push_str(&format!(
            "const hostSlots={},hostTargets={targets},hostStateSchema={state_schema};",
            crate::sanitize::escape_inline_script(&serde_json::to_string(&held).unwrap()),
        ));
        let start = js.len();
        js.push_str(&format!("let hostSites={sites};const hostStyles={styles};"));
        if census.edit_scripts.is_some() {
            edit_tables = Some(start..js.len());
        }
        let css_names: std::collections::BTreeMap<_, _> = crate::projection::STYLES
            .iter()
            .filter(|(id, ..)| match id {
                id if crate::provenance::site_css(*id) => false,
                exact_kernel_style::StyleId::Animation
                | exact_kernel_style::StyleId::ClipPath
                | exact_kernel_style::StyleId::Filter
                | exact_kernel_style::StyleId::Rotate
                | exact_kernel_style::StyleId::BackdropFilter
                | exact_kernel_style::StyleId::LocalInsetTop
                | exact_kernel_style::StyleId::LocalInsetRight
                | exact_kernel_style::StyleId::LocalInsetBottom
                | exact_kernel_style::StyleId::LocalInsetLeft
                | exact_kernel_style::StyleId::BackgroundImage => plan
                    .view_bindings()
                    .any(|b| b.kind == exact_plan::BindingKind::Style && b.id == *id as u16),
                exact_kernel_style::StyleId::Transition => plan.facts.transition_css.get(),
                _ => true,
            })
            .map(|(id, css, _)| (id.name(), *css))
            .collect();
        let defaults = exact_kernel_style::StyleProps::default();
        let schema = exact_kernel_style::StyleId::ALL
            .into_iter()
            .map(|id| {
                let mut value = String::new();
                exact_kernel_style::row_json::row_json(id, defaults.get(id), &mut value);
                let value: serde_json::Value =
                    serde_json::from_str(&value).expect("the schema default prints JSON");
                // A true entry tells the inspector to use the hyphenated schema name.
                let css = css_names.get(id.name()).map(|&css| {
                    if id.name().replace('_', "-") == css {
                        serde_json::Value::Bool(true)
                    } else {
                        css.into()
                    }
                });
                let schema = match (css, id.inherited()) {
                    (None, false) => serde_json::json!([value]),
                    (Some(css), false) => serde_json::json!([value, css]),
                    (css, true) => serde_json::json!([value, css, true]),
                };
                (id.name(), schema)
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        js.push_str(&format!(
            "const hostStyleSchema={};",
            crate::sanitize::escape_inline_script(&serde_json::json!(schema).to_string())
        ));
        js.push_str(if routed {
            "const hostURL=()=>routeTop()[2];function hostOpen(raw){let url;try{url=routeURL(raw,true).url;}catch(error){return {Err:error};}const result=turn(()=>{nav=routeMove(hostApplied?'go':'open',nav,url);});if(result==='CommitRefused')throw turn.error;return {Ok:url};}"
        } else {
            "const hostURL=()=>'/';function hostOpen(raw){if(raw!=='/')return {Err:{reason:'UnknownRoute',detail:raw,fix:'This app declares no routes; open /'}};if(!hostApplied&&turn(()=>{})==='CommitRefused')throw turn.error;return {Ok:'/'};}"
        });
        js.push_str(&crate::shapes::arguments(
            plan,
            host_runtime(plan, visit, census, reply_cause)?,
            crate::shapes::HOST,
        )?);
        if routed {
            js.push_str("r.routeCheck.open=raw=>{const result=hostOpen(raw);if(result.Err)throw result.Err;return verdict;};");
        }
    }
    if drawing && delivery {
        js.push_str(concat!(
            "const drawCommit=commitView;commitView=(...args)=>{",
            "const n=drawBatch.length;try{drawCommit(...args);}catch(e){drawBatch.length=n;throw e;}",
            "finishDraw();};",
        ));
    }
    if platform && (controls.ordinary || !remove_script) {
        js.push_str(remove);
    }
    if plan.facts.tx_split {
        js.push_str(crate::region_tx::TX_BOOT_MARK);
    }
    let adopt = js.len();
    if startup {
        crate::routes::requests::startup_activation(
            &mut js,
            crate::routes::requests::adopt(plan),
            launch,
            development,
            !crate::route_scroll::scroll_kinds(plan).is_empty(),
            restore_controls,
            page.cold.actions(),
            !plan.route_guards.is_empty(),
            cold_patch,
            has_kept,
            &controls,
        );
    } else {
        if !boot_validation.is_empty() {
            js.push_str(&format!(
                "try{{{boot_validation}}}catch(error){{verdict='CommitRefused';turn.error=error;return;}}"
            ));
        }
        // A quiet action-only opening already has its keyed markup.
        if !cold_patch
            && page.cold.actions()
            && !page.deferred_href
            && !crate::projection::nodes::controlled(plan)
            && !focus
            && !platform
            && !crate::world::active_surface_runtime(plan)
            && !routed
        {
            js.push_str(if development {
                "if(r._log?.length||globalThis.exactSessionCold)"
            } else {
                "if(r._log?.length)"
            });
        }
        if cold_patch {
            crate::tx_opt::emit_cold_boot(&mut js, &controls, page.cold.actions(), has_kept);
        } else {
            js.push_str(crate::routes::requests::adopt(plan));
            if plan.facts.worlds.enabled() {
                js.push_str("worldStart();");
            }
            controls.boot_turn(&mut js, development, platform, page.cold.actions());
        }
        js.push_str("})();</script>");
    }
    let tail_length = js.len();
    page.viewport_activation = platform;
    census.handler_count(plan, census.emitted_handlers - emitted_start)?;
    let maximum_code =
        crate::list_maximum::runtime(plan, development, crate::list_maximum::Carrier::Transaction);
    head.insert_str(maximum_start, &maximum_code);
    for edit in &mut page.region_edits {
        edit.shift(maximum_start, maximum_code.len());
    }
    let view_code = shapes.runtime(reached.len(), detached || module_url) + &view_functions;
    let view_start = shape_start + definitions.len();
    let shape_code = definitions + &view_code;
    head.insert_str(shape_start, &shape_code);
    for edit in &mut page.region_edits {
        edit.shift(shape_start, shape_code.len());
    }
    if census.literal_regions {
        if census.split_regions && !view_code.is_empty() {
            page.region_edits
                .push(Edit::at(view_start, &view_code, Some(String::new())));
        } else if detached && !cold {
            census.region_view_code = view_code;
        }
    }
    if let Some(cold) = &plan.facts.cold_region {
        if plan.facts.route_href.get() {
            if !cold.has_url {
                let split_active = crate::routes::split::active(plan, census);
                head.push_str(&crate::routes::prelude(plan, false, split_active));
            }
            head.push_str(&crate::routes::href_helper(plan)?);
        }
    }
    // A launch script shares its encoder (`attach_launch`); a URL prelude has one where it reads.
    let encodes = launch
        || (routed
            || standalone
            || (plan.facts.cold_region.as_ref())
                .is_some_and(|cold| cold.has_url || plan.facts.route_href.get()))
            && crate::routes::prelude_encodes(plan);
    let head_length = head.len();
    let mut activation = crate::expr::script(plan, head, !equality.is_empty(), encodes, census)?;
    for edit in &mut page.region_edits {
        edit.shift(0, activation.len() - head_length);
    }
    if plan.facts.tx_split {
        activation.push_str("const coldView=()=>");
        activation.push_str(&view);
        activation.push_str(";const view=()=>{const n=routeTop()[1],f=regionViews.get(n);if(!f)throw Error('Region not loaded: '+n);return f();};");
    } else {
        activation.push_str("const view=");
        let start = activation.len();
        activation.push_str("()=>");
        activation.push_str(&view);
        page.activation_view = Some(start..activation.len());
        activation.push(';');
    }
    if census.split_regions {
        let end = activation.len() + js.len();
        if let Some(offset) = tail_remove {
            page.region_edits.push(Edit::at(
                end - (tail_length - offset),
                remove,
                Some(String::new()),
            ));
        }
        page.region_edits.push(Edit::at(
            end - (tail_length - adopt),
            &js[adopt..tail_length - "})();</script>".len()],
            None,
        ));
    }
    page.edit_activation = edit_tables.map(|tables| {
        let mut script = activation.clone();
        script.push_str(&js[..tables.start]);
        script.push_str(&js[tables.end..]);
        script
    });
    activation.push_str(&js);
    crate::admission::auth::runtime(plan, census.web_auth.as_ref(), &mut activation)?;
    #[cfg(test)]
    {
        let bytes = &census.publication_work.activation_bytes;
        bytes.set(bytes.get() + activation.len());
    }
    page.activation = activation;
    page.control_hooks = Some(controls);
    if !detached && !data_module {
        page.shape_data = shapes.data();
    }
    page.activation_module = data_module;
    Ok(())
}

#[path = "mutation_gates.rs"]
mod gates;
pub(crate) use gates::{
    can_cycle_gates, guard_gates, guarded, keyed_gate, resource_gate, unread_router,
};

#[path = "mutation_host.rs"]
mod host;
pub(crate) use host::request;
use host::{
    checkpoint, host_runtime, local_request_rows, reply_recovery, route_turn,
    transaction_with_requests,
};
#[cfg(test)]
pub(crate) use host::{full_transaction, plan_transaction, transaction_template};
#[cfg(test)]
use host::{host_reply, DELIVERY_MARKERS};

#[cfg(test)]
#[path = "mutation_template_tests.rs"]
mod template_tests;
