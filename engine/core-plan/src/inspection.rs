//! Admission of the tables, bindings and nodes selected by a product.
use super::*;

pub(super) fn inspect_rows<const DATA: bool, const SELECT: u32>(
    p: &Plan,
    lookup: impl Fn(&str) -> Option<Lower>,
    host: AdmissionHost,
    scan: &mut code::Scan,
    links: Links,
    mut site: impl FnMut(AdmissionSite, &str),
) -> Result<Admission, String> {
    #[cfg(exact_native)]
    let native_tables = links.native.map_or(0, |unit| unit.mask());
    let controls = || SELECT & links.property_mask & CONTROLS != 0;
    let (styles, clips) = (links.styles, links.clips);
    let uikit = native_tables::uikit_scene(host, links.style_column);
    let mut a = Admission::default();
    if links.property_mask & TEXT_ROOT != 0 && !plain_text_root(p) {
        a.count_str("layout.text-root", 1, false);
    }
    let sources = DATA.then(|| Sources::new(p));
    let viewport = links.data.and_then(|data| data.viewport);
    let terminal_surface = links.data.and_then(|data| data.terminal_surface);
    let host_facts = links.data.and_then(|data| data.host_facts);
    // Support depends on the key and links, so check it once after the census.
    let mut record = |key: &str, n| a.count_str(key, n, true);
    if (!DATA || links.data.is_none()) && needs_data(p) {
        record("resources.unlinked", 1);
    }
    if DATA {
        if links.fetches.is_none() && !p.fetches.is_empty() {
            record("fetches.unlinked", 1);
        }
        let bad_fetch = |r: &exact_plan::FetchesRow| {
            p.sources.get(r.source.0 as usize).map(|s| s.params.len) != Some(r.params.len)
        };
        record(
            "fetches.signature",
            p.fetches.iter().filter(|r| bad_fetch(r)).count(),
        );
        // A reply settles its destination's type: a resource declared unlike its
        // source, or a type too deep or too large for its stand-in, is refused here.
        for (index, r) in p.resources.iter().enumerate() {
            let res_id = exact_plan::ResourcesId(index as u32);
            let mut missing_resource = |key: &str| {
                site(AdmissionSite::Resource(res_id), key);
                record(key, 1);
            };
            let signature = p.sources.iter().find(|s| s.name == r.source);
            if r.each.len != 0 && !links.data.is_some_and(|link| link.members) {
                missing_resource("resources.members-unlinked");
            }
            let page = SELECT & PAGINATED != 0 && p.pagination(res_id).is_some();
            if page
                && p.fetch_named(p.str(r.source)).is_some()
                && links.fetches.is_some_and(|f| f.page.is_none())
            {
                missing_resource("fetches.page-unlinked");
            }
            // A page or a family member settles one element of the aggregate.
            let answer = (r.each.len == 0 && !page)
                .then_some(r.ty)
                .or(p.type_(r.ty).elem);
            let src = p.str(r.source);
            let sampled_viewport = viewport.is_some() && src == "exactViewport";
            let sampled_surface = terminal_surface.is_some() && src == "exactSurface";
            let sampled_host = !sampled_surface
                && host_facts.is_some()
                && exact_core_data::host_facts::is_host_resource(src);
            let geometry = matches!(src, "exactGeometry" | "exactNativeChain");
            if geometry
                && state::geometry::checked(p, r, links.data.and_then(|d| d.geometry)).is_none()
            {
                missing_resource("resources.geometry-fields");
            }
            let sampled = geometry || sampled_viewport || sampled_surface || sampled_host;
            if sampled_viewport
                && (r.args.len != 0
                    || r.each.len != 0
                    || viewport.is_none_or(|f| f(p, r.ty, &Default::default()).is_none()))
            {
                missing_resource("resources.viewport-fields");
            }
            if sampled_surface && !terminal::surface_fields_ok(p, r, terminal_surface) {
                missing_resource("resources.terminal-surface-fields");
            }
            if sampled_host && host_facts.is_none_or(|f| f(p, r, &Default::default()).is_none()) {
                missing_resource("resources.host-fact-fields");
            }
            if signature.is_some_and(|s| {
                (!sampled && !answer.is_some_and(|a| exact_core_data::same_type(p, s.ty, a)))
                    || s.params.len != r.args.len
            }) {
                missing_resource("resources.signature");
            }
            record(
                "resources.stand-in",
                usize::from(!exact_core_data::stand_in_fits(p, r.ty)),
            );
        }
        let bad_mut = p
            .mutations
            .iter()
            .filter(|m| !exact_core_data::stand_in_fits(p, m.ty));
        record("resources.stand-in", bad_mut.count());
    }
    for (key, n) in catalog::section_counts(p) {
        if !theme::skips_table(links, key) {
            record(key, n);
        }
    }
    // A theme entry can change every node. Check even the rows no literal names.
    if let (false, Some(theme)) = (p.theme.is_empty(), links.theme) {
        if !theme.contextual {
            let scale = host.uikit_viewport(links.style_column);
            let contextual = |r: &exact_plan::ThemeRow| {
                let name = p.str(r.name);
                r.slices.len != 0
                    || (theme.colour)(p, name).is_none()
                        && (!p.str(r.role).is_empty()
                            || theme::family(p, name).is_none()
                                && theme::fixed_style(p, r, scale).is_none())
            };
            if !p.axes.is_empty() || p.theme.iter().any(contextual) {
                record("theme.contextual", 1);
            }
        }
    } else if !p.theme.is_empty() {
        record("theme.unlinked", 1);
    }
    let skip_seq = |k: &str| theme::contextual(links) && k.starts_with("sequences.");
    catalog::header(p, &mut |k| record(k, usize::from(!skip_seq(k))));
    catalog::features(p, &mut |pr, v| {
        if !skip_seq(pr) {
            record(&catalog::qualified(pr, v), 1);
        }
    });
    let writer = links.property_mask & CLIPBOARD_WRITER != 0;
    let mut required = None;
    let mut admits_clipboard = |site| {
        host.supports_clipboard()
            && links
                .clipboard
                .is_some_and(|check| check(p, site, writer, &mut required))
    };
    for row in &p.modules {
        if !row.live && p.str(row.package).starts_with("local/") {
            continue;
        }
        catalog::module_features(p, row, &mut |prefix, value| {
            if prefix == "modules.send" && admits_clipboard(ClipboardSite::Module(row)) {
                return;
            }
            let key = catalog::qualified(prefix, value);
            site(
                AdmissionSite::ModuleSource(p.sources[row.source.0 as usize].name),
                &key,
            );
            record(&key, 1);
        });
    }
    let mutation_slots: alloc::collections::BTreeSet<_> = p
        .mutations
        .iter()
        .filter(|_| DATA)
        .map(|m| m.slot)
        .collect();
    // Wire ordinals index the generated tables. Format one key per distinct
    // instruction and call while charging every reference to shared bodies.
    let mut opcodes = [0; Opcode::ALL.len()];
    let mut calls = [0; Stdlib::ALL.len()];
    let mut code_counts = exact_core::vm::KeyTable::<usize>::new();
    p.each_code(&mut |body| code_counts.bump_pair(body.offset, body.len));
    for (offset, len, count) in code_counts.iter_pairs() {
        scan.walk(&p.code_at(exact_plan::Code { offset, len }), |i| {
            opcodes[i.op as usize] += count;
            if let Some(f) = i.function {
                calls[f as usize] += count;
            }
            if i.op == Opcode::Command {
                let name = p.str(i.string.unwrap());
                // Named actions without a native host entry point contribute no host commands.
                let copy = i.second == 1 && admits_clipboard(ClipboardSite::Command(name));
                let dormant_copy = copy && !writer;
                let name = if copy && writer { "copyText" } else { name };
                if !dormant_copy && (!controls() || name == support::ROOT_FONT_COMMAND) {
                    // The native openers cannot yet send `opened`
                    // or `failed` back to a named element.
                    if SELECT & HOST_COMMANDS != 0
                        && name == "openURL"
                        && i.second == 2
                        && (host == AdmissionHost::AppKit || uikit || android_opener(host))
                    {
                        record("command.openURL.reply", count);
                    } else {
                        record(&format!("command.{name}"), count);
                    }
                }
            }
            if DATA
                && i.op == Opcode::StoreSlot
                && mutation_slots.contains(&SlotsId(i.operand as u32))
            {
                record("mutations.assigned", count);
            }
            if i.op == Opcode::Send {
                let (true, Some(sources)) = (DATA, sources.as_ref()) else {
                    record("resources.unlinked", count);
                    return;
                };
                let name = i.string.unwrap();
                if i.operand >= 1 << 24 || name.0 >= 1 << 24 {
                    record("send.operand-range", count);
                }
                let kind = sources.kind(p.str(name));
                let mutation = p.mutations.get(i.operand as usize);
                if matches!(kind, "sources" | "fetches") {
                    let signature = p.sources.iter().find(|s| Some(s.name) == i.string);
                    if signature.is_none_or(|s| {
                        u64::from(s.params.len) != i.third || mutation.is_none_or(|m| m.ty != s.ty)
                    }) {
                        record("send.signature", count);
                    }
                }
                let scheduled = mutation
                    .is_some_and(|m| m.then.is_some() || m.mode == exact_plan::MutationMode::Queue);
                record("send.scheduled", if scheduled { count } else { 0 });
                if links.data.is_none_or(|d| !d.sends) {
                    record("send.unlinked", count);
                } else if kind == "sources" && links.data.is_some_and(|d| !d.calls) {
                    record("send.call-unlinked", count);
                } else if scheduled
                    && (SELECT & SCHEDULED == 0 || links.data.is_some_and(|d| !d.schedule))
                {
                    record("send.schedule-unlinked", count);
                }
                for prefix in ["send", "completion"] {
                    let key = format!("{prefix}.{kind}");
                    if matches!(kind, "modules" | "modules.live") {
                        for _ in 0..count {
                            site(AdmissionSite::Send(name), &key);
                        }
                    }
                    record(&key, count);
                }
            }
        });
    }
    for (op, n) in Opcode::ALL
        .into_iter()
        .zip(opcodes)
        .filter(|&(_, n)| n != 0)
    {
        record(&format!("opcode.{op:?}"), n);
    }
    for (f, n) in Stdlib::ALL.into_iter().zip(calls).filter(|&(_, n)| n != 0) {
        record(&format!("stdlib.{}", f.name()), n);
    }
    if (p.surface == "terminal" && links.style_column != Some(StyleColumn::Terminal))
        || !matches!(p.surface.as_str(), "" | "gui" | "terminal")
    {
        record("surface.non-gui", 1);
    }
    // Custom font stacks and members (`plan.stacks`, `plan.stack_members`, `plan.families`,
    // `plan.faces`) are carried directly to hosts by stack ordinal (`LLP 1019`).
    if let (true, Some(sources)) = (DATA, sources.as_ref()) {
        for (index, r) in p.resources.iter().enumerate() {
            let res_id = exact_plan::ResourcesId(index as u32);
            let kind = sources.kind(p.str(r.source));
            for prefix in ["resource", "completion"] {
                let key = format!("{prefix}.{kind}");
                if matches!(kind, "modules" | "modules.live") {
                    site(AdmissionSite::Resource(res_id), &key);
                }
                record(&key, 1);
            }
            if p.str(p.type_(r.ty).name) == "Entry" && !controls() {
                record("resources.entry", 1);
            }
        }
    }
    if SELECT & TIMERS == 0 || links.property_mask & TIMERS == 0 {
        record("timers.unlinked", p.timers.len());
    }
    for timer in &p.timers {
        let key = match (timer.frame, timer.change) {
            (true, _) => "completion.timers.frame",
            (_, true) => "completion.timers.change",
            _ => "completion.timers.interval_ms",
        };
        record(key, 1);
    }
    record("completion.module_events", p.module_events.len());
    if !theme::contextual(links) {
        let ended = p.sequences.iter().filter(|r| r.ended.is_some()).count();
        record("completion.sequences.ended", ended);
    }
    if let Some(router) = p.router {
        record("routes.unlinked", usize::from(links.routes.is_none()));
        let writes = p.writes.iter().filter(|r| r.slot == router).count();
        record("routes.navigation-effect", writes);
    }
    for r in &p.routes {
        let pattern = p.str(r.pattern);
        record("routes.pattern.root", usize::from(pattern == "/"));
        for seg in pattern.split('/').filter(|s| !s.is_empty()) {
            let key = match seg.starts_with(':') {
                true => "routes.pattern.parameter",
                false => "routes.pattern.literal",
            };
            record(key, 1);
        }
    }
    let nodes = p.nodes.len();
    let limit = exact_core::vm::VmBudget::default().mount_limit();
    record("nodes.empty-revision", usize::from(nodes == 0));
    record("nodes.boot-budget", nodes.saturating_sub(limit));
    for row in &p.derives {
        let alias = state::direct(&p.code_at(row.body), Opcode::LoadSlot).map(SlotsId);
        if row.unsettled && row.owner.is_none() {
            scan.walk(&p.code_at(row.body), |i| {
                if matches!(
                    i.op,
                    Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound
                ) {
                    record("derives.computed-or-scoped", 1);
                }
            });
        } else if !row.unsettled && alias.is_some_and(|slot| p.slot(slot).ty != row.ty) {
            record("derives.alias-type", 1);
        }
    }
    let (order, _) = code::derive_order::<DATA, SELECT>(p, false).unwrap_or_else(|reason| {
        record(reason, 1);
        Default::default()
    });
    if SELECT & COMPONENTS == 0 || links.property_mask & COMPONENTS == 0 {
        record("components.unlinked", p.component_defs.len());
    }
    let parent = p.layout_parents();
    if !p.regions.is_empty() || !p.component_uses.is_empty() {
        if links.regions.is_some_and(|r| r.kept.is_none())
            && p.regions
                .iter()
                .zip(p.component_regions())
                .any(|(r, skip)| !skip && r.kind == exact_plan::RegionKind::Each)
        {
            record("regions.kept-unlinked", 1);
        }
        let columns = links.selected_columns::<SELECT>();
        let unmounted = styles.map(|s| StyleUnit { baked: None, ..*s });
        let region_styles = if SELECT & STYLED == 0 {
            None
        } else if SELECT & MOUNTED_STYLE != 0 || styles.is_none_or(|s| s.baked.is_none()) {
            styles
        } else {
            unmounted.as_ref()
        };
        if let Err(r) = links
            .region_shape::<SELECT>(p)
            .ok_or("regions.unlinked")
            .and_then(|f| f(p, region_styles, columns))
        {
            record(r, 1);
        }
    }
    let rule_key = |kind: BindingKind, id: u16| (u128::from(kind as u8) << 16) | u128::from(id);
    let mut rules = exact_core::vm::KeyTable::<(String, Option<Lower>, usize, [u16; 4])>::new();
    #[derive(Default, PartialEq)]
    struct CheckedBinding {
        rule_idx: u32,
        literal: Option<translate::Binding>,
        computed: bool,
        themed_display: bool,
        block_choice: Option<bool>,
        check_press_target: bool,
        percent_block_offset: bool,
        border: u8,
        node_check: bool,
        refused_layout: bool,
        refused_axis: Option<&'static str>,
    }
    // Candidate indices can outlive a page. Only a full match in the current
    // page permits reuse, including the property and any deferred refusal.
    const PAGE: usize = 4096;
    struct BindingPage {
        indices: Vec<u16>,
        rows: Vec<CheckedBinding>,
    }
    impl BindingPage {
        fn get(&self, slot: usize) -> &CheckedBinding {
            &self.rows[self.indices[slot % PAGE] as usize]
        }
    }
    let (count, slot) = p.bindings.fact_slots();
    let shared_slots = count < p.bindings.len();
    let mut pages = Vec::<BindingPage>::with_capacity(count.div_ceil(PAGE));
    let mut next = 0;
    let mut implied_count = 0;
    let mut refused_layout = 0;
    let mut duplicate_layout = false;
    let mut slot_events = alloc::collections::BTreeMap::<usize, Vec<String>>::new();
    let mut refused_axes = alloc::collections::BTreeMap::new();
    let placed_grid = core::cell::LazyCell::new(|| {
        p.bindings.iter().any(|b| {
            b.kind == BindingKind::Style
                && (b.id == vocab::StyleId::GridColumn as u16
                    || b.id == vocab::StyleId::GridRow as u16)
        })
    });
    let bound_styles = styles.filter(|_| SELECT & BOUND_STYLE != 0);
    let block_guard = bound_styles.and_then(|u| u.block);
    let (mut has_block, mut has_computed) = (false, false);
    let (mut missing_typography, mut missing_stacking) = (false, false);
    let display_scope = styles.and_then(|unit| unit.display_scope);
    let mut scope = DisplayScope {
        plan: p,
        order: &order,
        inputs: None,
    };
    let grid_guard = styles.and_then(|unit| unit.grid?.guard_in_scope);
    let apple = uikit || host == AdmissionHost::AppKit;
    #[cfg(not(exact_core_no_std))]
    let rotations = styles.and_then(|unit| unit.paint?.rotation);
    let binding_gap = |paint: bool, closed: bool| {
        if SELECT & BOUND_STYLE == 0 || links.product.is_none() {
            "style-binding.computed"
        } else if paint && styles.and_then(|s| s.paint?.bind).is_none() {
            "paint.binding-unlinked"
        } else if !paint && styles.and_then(|s| s.bind).is_none() {
            "style.binding-unlinked"
        } else if closed {
            "style.value-unlinked"
        } else {
            "style-binding.computed"
        }
    };
    #[cfg(exact_native)]
    let mut native_required = 0;
    for (index, b) in p.bindings.iter().enumerate() {
        let id = exact_plan::BindingsId(index as u32);
        let switch_size = SELECT & LISTS != 0 && implicit_control_size(&b);
        if b.kind == BindingKind::Style && !b.written {
            site(AdmissionSite::Binding(id), "style-binding.implied");
            implied_count += usize::from(!switch_size);
        }
        let s = slot(id);
        if s < next {
            let c = pages[s / PAGE].get(s);
            rules.by_index_mut(c.rule_idx).2 += 1;
            for key in slot_events.get(&s).into_iter().flatten() {
                site(AdmissionSite::Binding(id), key);
                a.count_str(key, 1, true);
            }
            if c.refused_layout {
                site(AdmissionSite::Binding(id), "style-binding.computed");
                refused_layout += 1;
            }
            if let Some(gap) = c.refused_axis {
                refused_axes.insert(id, gap);
            }
            continue;
        }
        let mut emit = |key: &str| {
            site(AdmissionSite::Binding(id), key);
            a.count_str(key, 1, true);
            if shared_slots {
                slot_events.entry(s).or_default().push(key.into());
            }
        };
        missing_typography |= !missing_typography
            && styles.and_then(|u| u.typography).is_none()
            && style_selection::typography_style(&b);
        missing_stacking |= !missing_stacking
            && SELECT & links.property_mask & PAINT_ORDER == 0
            && style_selection::stacking_style(&b);
        #[cfg(exact_native)]
        {
            native_required |= native_tables::binding(&b);
        }
        // Grouped switches share the button size ordinal. Count their rule
        // only as implied metadata, separate from any button on the same page.
        let key = rule_key(b.kind, b.id) | (u128::from(switch_size) << 24);
        let (rule_idx, _) = rules.get_or_insert_with(key, || {
            let key = if switch_size {
                "style-binding.implied".into()
            } else {
                binding_name(&b)
            };
            let rule =
                lookup(&key).or_else(|| columns::column(&b, links.selected_columns::<SELECT>()));
            (key, rule, 0, [0u16; 4])
        });
        rules.by_index_mut(rule_idx).2 += 1;
        let (key, rule, _, _) = rules.by_index(rule_idx);
        let rule = *rule;
        if b.kind == BindingKind::Style
            && b.id == exact_schema::StyleId::SafeArea as u16
            && code::binding_values::<SELECT>(p, &b, true, false, |value| {
                exact_schema::safe_area::Ignore::from_plan(value.as_str()?).map(|_| ())
            })
            .is_none()
        {
            emit("value.style.safe_area");
        }
        #[cfg(not(exact_core_no_std))]
        // Android checks the angle on the node because only a painted leaf can move.
        if (apple || host == AdmissionHost::AndroidCanvas)
            && presentation::rotates(&b)
            && rotations.is_none_or(|check| apple && !(check.binding)(p, &b, host))
        {
            emit(&format!("value.{key}"));
        }
        #[cfg(not(exact_core_no_std))]
        if apple
            && matches!(key.as_str(), "style.transition" | "style.layout_transition")
            && styles.is_none_or(|s| !presentation::transition_supported(p, &b, host, s.parse))
        {
            emit(&format!("value.{key}"));
        }
        let style = rule.and_then(Lower::style);
        // A style row nothing lowers asks no style link of its product.
        let lowered = b.kind == BindingKind::Style && !matches!(rule, Some(Lower::Metadata));
        use exact_core::style_ir::StylePropId as P;
        let controls_need_style = controls() && matches!(style, Some(P::GRID_COLUMNS | P::DISPLAY));
        let unlinked = if SELECT & STYLED == 0 && (lowered || style.is_some()) {
            Some("style.unlinked")
        } else if SELECT & BORDERS == 0 && style.is_some_and(|p| p.border_style_side().is_some()) {
            Some("style.border-unlinked")
        } else if SELECT & PROPERTY_WORDS == 0 && word_property(&b) {
            Some("property-words.unlinked")
        } else {
            None
        };
        let mut c = CheckedBinding {
            rule_idx,
            ..Default::default()
        };
        if let Some(reason) = unlinked {
            if bound_overflow(p, &b) {
                c.refused_axis = Some("style.unlinked");
                refused_axes.insert(id, "style.unlinked");
            } else {
                emit(reason);
            }
            if controls_need_style && scan.literal(&p.code_at(b.expr)).is_err() {
                site(AdmissionSite::Binding(id), "style-binding.computed");
                refused_layout += 1;
                c.refused_layout = true;
            }
        } else if host != AdmissionHost::UIKit && key == "style.press_haptic" {
            c.check_press_target = code::selected_press_cue::<SELECT>(p, &b, links.property_mask);
        } else if let Some(rule) = rule {
            match scan.literal(&p.code_at(b.expr)) {
                Ok(value) => {
                    c.literal = translate::binding::<SELECT>(p, &b, rule, value, links);
                    let word = match value {
                        code::Value::Str(id) => Some(p.str(id)),
                        _ => None,
                    };
                    use translate::Binding::Linked;
                    if matches!(rule, Lower::Style(P::COLOR | P::FONT_FAMILY))
                        && links.theme.is_none()
                        && word.is_some_and(|s| p.theme.iter().any(|t| p.str(t.name) == s))
                    {
                        // The token takes its colour or family from the missing theme.
                    } else if matches!(c.literal, Some(Linked(_, StyleValue::LengthRamp(id)))
                        if !styles.and_then(|s| s.named).is_some_and(|n| n.has_length(id)))
                    {
                        emit("style.named-unlinked");
                    } else if styles.and_then(|s| s.named).is_none()
                        && (matches!(c.literal, Some(Linked(_, v)) if v.named_font().is_some())
                            || c.literal.is_none()
                                && matches!(rule, Lower::Style(P::FONT_SIZE))
                                && word.is_some_and(|s| s.trim_start().starts_with('-')))
                    {
                        // A literal that names a text style has no value without the
                        // names' link: every name and alias begins `-`, as no other
                        // font size a literal gives does.
                        emit("style.named-unlinked");
                    } else if SELECT & STYLED != 0
                        && links.product.is_some()
                        && !b.written
                        && c.literal.is_none()
                        && matches!(rule, Lower::Style(_))
                        && word.is_some_and(|name| name.starts_with("-exact-"))
                    {
                        emit("style.metric-unlinked");
                    } else if matches!(rule, Lower::Style(_))
                        && !matches!(c.literal, Some(translate::Binding::Style(..)))
                        && !matches!(c.literal, Some(translate::Binding::Clear(_))
                            if SELECT & STYLED != 0 && baked::scalar_clear(p, word))
                        && (SELECT & MOUNTED_STYLE == 0
                            || (c.literal.is_some() || links.product.is_some())
                                && styles.and_then(|s| s.baked).is_none())
                    {
                        emit("style-literal.unlinked");
                    } else if (matches!(rule, Lower::Paint(_))
                        && !matches!(c.literal, Some(translate::Binding::NoLayout))
                        || matches!(rule, Lower::PlaceholderColour))
                        && (SELECT & MOUNTED_STYLE == 0 || styles.and_then(|s| s.paint).is_none())
                    {
                        emit("paint.unlinked");
                    } else if c.literal.is_none() {
                        if theme::contextual(links)
                            && matches!(rule, Lower::Paint(_))
                            && word.is_some_and(|s| s.trim_start().starts_with("color("))
                        {
                            // Deferred to scene projection when mounted.
                        } else if SELECT & STYLED != 0
                            && links.product.is_some()
                            && b.kind == BindingKind::Style
                        {
                            emit("style.value-unlinked");
                        } else {
                            emit(&format!("value.{key}"));
                        }
                    }
                }
                Err(code::ExpressionError::Shape) => emit("expression.literal-shape"),
                Err(code::ExpressionError::Opcode(op)) => {
                    if SELECT & PROPERTY_WORDS != 0
                        && matches!(
                            rule,
                            Lower::Property(
                                support::Field::Role
                                    | support::Field::String(
                                        exact_core::scene_delta::StringProperty::NavigationBar
                                    )
                            )
                        )
                    {
                        let initial = state::direct(&p.code_at(b.expr), Opcode::LoadSlot)
                            .and_then(|id| scan.literal(&p.code_at(p.slot(SlotsId(id)).init)).ok());
                        if let Some(code::Value::Str(word)) = initial {
                            if !translate::first_word(rule, p.str(word)) {
                                emit(&format!("value.{key}"));
                            }
                        }
                    }
                    let paint = matches!(rule, Lower::Paint(_) | Lower::PlaceholderColour);
                    let edge_missing = SELECT & BOUND_STYLE != 0
                        && links.product.is_some_and(|product| {
                            style.is_some_and(|p| {
                                p.border_width_side().is_some() || p.border_style_side().is_some()
                            }) && !product.bound_edges.contains(&b.id)
                        });
                    // The entry's own selection reads the guard, whatever binder its links name.
                    let unchecked_environment = style.zip(styles).filter(|(prop, unit)| {
                        unit.insets.is_none()
                            || (prop.font_math() && unit.font_math.is_none())
                            || (*prop == P::LINE_HEIGHT && unit.named.is_none())
                    });
                    let mut environment_gap = None;
                    // Explicit lines and spans can leave holes in an automatic row.
                    let grid_missing = SELECT & BOUND_STYLE != 0
                        && style == Some(P::GRID_COLUMNS)
                        && (grid_guard.is_none()
                            || *placed_grid
                            || styles
                                .and_then(|unit| (unit.grid?.columns)(p, &b))
                                .is_none());
                    let (mut block, mut none, mut other_display) = (false, false, false);
                    let closed = SELECT & BOUND_STYLE != 0
                        && code::guarded_values::<SELECT>(p, &b, |v| {
                            if style == Some(P::DISPLAY) {
                                let word = v.as_str()?;
                                match word {
                                    "block" => block = true,
                                    "none" => none = true,
                                    _ => other_display = true,
                                }
                                for token in p.theme.iter().filter(|t| p.str(t.name) == word) {
                                    // The style parser expands lengths before decoding the keyword.
                                    if token.kind == 1 {
                                        return None;
                                    }
                                    c.themed_display = true;
                                }
                            }
                            if let Some((prop, unit)) = unchecked_environment {
                                if let Some(Declaration::Set(value)) = (unit.parse)(p, &b, &v) {
                                    environment_gap =
                                        environment_gap.or(unit.missing_environment(prop, value));
                                }
                            }
                            Some(())
                        })
                        .is_some();
                    if let Some(gap) = environment_gap.filter(|_| closed) {
                        emit(gap);
                    }
                    // A controls host cannot supply guard calls that it masks.
                    let masked = SELECT & GUARD_CALLS != 0
                        && links.property_mask & GUARD_CALLS == 0
                        && style == Some(P::DISPLAY)
                        && computed::needs_guard_calls(p, &b);
                    c.computed = !masked
                        && !edge_missing
                        && (!block || (!other_display && block_guard.is_some()))
                        && !grid_missing
                        && SELECT & BOUND_STYLE != 0
                        && (style.is_some_and(|prop| {
                            closed || crate::computed::open_style_supported(prop)
                        }) || paint)
                        && styles.and_then(|unit| unit.prepare(p, &b, paint)).is_some();
                    has_computed |= c.computed;
                    if c.computed && block {
                        has_block = true;
                        c.block_choice = Some(none);
                    }
                    let dynamic_field_type = matches!(rule, Lower::ControlType)
                        && SELECT & PROPERTY_WORDS != 0
                        && links.selected_columns::<SELECT>().is_some()
                        && theme::dynamic_text_input_type(p, &b);
                    if !c.computed && style == Some(P::OVERFLOW_X) {
                        let gap = binding_gap(false, closed);
                        c.refused_axis = Some(gap);
                        refused_axes.insert(id, gap);
                    } else if !c.computed && (masked || controls_need_style) {
                        site(AdmissionSite::Binding(id), "style-binding.computed");
                        refused_layout += 1;
                        c.refused_layout = true;
                    } else if !c.computed
                        && !dynamic_field_type
                        && !matches!(rule, Lower::Property(_) | Lower::Column(..))
                        && !(matches!(rule, Lower::Metadata)
                            && b.kind == BindingKind::Style
                            && (b.id == exact_schema::StyleId::RotateAxis as u16
                                || theme::contextual(links)
                                || (SELECT & COMPONENTS != 0 && !p.component_defs.is_empty())))
                        && !(matches!(rule, Lower::ControlType) && theme::contextual(links))
                        && exact_core_eval::supported_opcode(op)
                    {
                        if matches!(rule, Lower::ControlType) {
                            emit(&format!("value.{key}"));
                        } else {
                            emit(if edge_missing {
                                "style.border-binding-unlinked"
                            } else if paint || style.is_some() {
                                binding_gap(paint, closed)
                            } else {
                                "style-binding.computed"
                            });
                        }
                    }
                }
            }
        }
        if let Some(translate::Binding::Paint(paint::PaintField::Border(side), is_current)) =
            c.literal
        {
            c.border = 1 << (side + if is_current { 4 } else { 0 });
        } else if SELECT & BOUND_STYLE != 0 && c.computed && b.kind == BindingKind::Style {
            if let Some((unit, paint::PaintField::Border(side))) = styles.zip(
                vocab::StyleId::from_bit(u32::from(b.id)).and_then(|sid| paint::field(sid.name())),
            ) {
                let explicit = code::guarded_values::<SELECT>(p, &b, |v| {
                    matches!(
                        (unit.parse)(p, &b, &v),
                        Some(Declaration::Paint(op))
                            if !matches!(op.value, paint::PaintValue::Current)
                    )
                    .then_some(())
                })
                .is_some()
                    || (code::guarded_values::<SELECT>(p, &b, |_| Some(())).is_none()
                        && unit.prepare(p, &b, true).is_some());
                c.border = u8::from(explicit) << side;
            }
        }
        c.percent_block_offset = SELECT & BOUND_STYLE != 0
            && c.computed
            && style_selection::percent_block_offset::<SELECT>(p, &b, styles);
        c.node_check = c.check_press_target
            || c.refused_axis.is_some()
            || needs_node_check::<SELECT>(p, &b, rule, c.computed);
        next += 1;
        if s % PAGE == 0 {
            pages.push(BindingPage {
                indices: Vec::with_capacity(PAGE.min(count - s)),
                rows: Vec::new(),
            });
        }
        let BindingPage { indices, rows } = pages.last_mut().unwrap();
        let recent = &mut rules.by_index_mut(rule_idx).3;
        if let Some(&slot_idx) = recent.iter().find(|&&i| rows.get(i as usize) == Some(&c)) {
            indices.push(slot_idx);
        } else {
            recent.rotate_right(1);
            recent[0] = rows.len() as u16;
            indices.push(recent[0]);
            rows.push(c);
        }
    }
    drop(slot_events);
    let binding = |id| {
        let i = slot(id);
        pages[i / PAGE].get(i)
    };
    a.count_str("style-binding.implied", implied_count, true);
    for (key, _, n, _) in rules.values() {
        a.count_str(key, *n, true);
    }
    a.count_str(
        "layout.typography-unlinked",
        usize::from(missing_typography),
        true,
    );
    #[cfg(exact_native)]
    {
        let selection = vocab::StyleId::UserSelect as u16;
        let linked = support::unread_style::<SELECT>(selection)
            && rules
                .get(rule_key(BindingKind::Style, selection))
                .is_some_and(|r| r.1.is_some());
        native_required |= native_tables::handlers(p, linked);
        a.count_str(
            "prop.native-tables-unlinked",
            (native_required & !native_tables).count_ones() as usize,
            true,
        );
    }
    use exact_core::layout_seam::eligibility::{
        caption_gaps, tree_gaps, BindingUse, BoxKind, BoxStyle,
    };
    use exact_core::layout_seam::LayoutRefusalKey::*;
    if links.layout.is_none() && needs_layout(p) {
        a.count_str("layout.container-unlinked", 1, true);
    }
    if SELECT & STYLED != 0 {
        if let Some(product) = links.product.filter(|g| !g.flex || !g.grid) {
            let (flex, grid) = if SELECT & links.property_mask & LISTS != 0 {
                computed::solvers::<SELECT>(p)
            } else {
                computed::declared_solvers::<SELECT>(p)
            };
            let flex = flex || (!product.flex && links.sheet_headers(p).is_some());
            a.count_str(UnlinkedFlex.key(), usize::from(flex && !product.flex), true);
            a.count_str(UnlinkedGrid.key(), usize::from(grid && !product.grid), true);
        }
    }
    let mut boxes = Vec::with_capacity(p.nodes.len());
    let mut children = vec![0usize; p.nodes.len()];
    let has_prop = |id: vocab::PropId| rules.contains_key(rule_key(BindingKind::Prop, id as u16));
    let has_style =
        |id: vocab::StyleId| rules.contains_key(rule_key(BindingKind::Style, id as u16));
    let has_list_props = has_prop(vocab::PropId::Virtualized)
        || has_prop(vocab::PropId::InitialItemCount)
        || has_prop(vocab::PropId::ReachMargin);
    for n in p.nodes.iter() {
        if let Some(parent) = n.parent {
            children[parent.0 as usize] += 1;
        }
    }
    // Region arms, component bodies and slot fills mount children outside the direct node table.
    let mount_parents = core::cell::LazyCell::new(|| {
        p.regions
            .iter()
            .filter_map(|r| r.parent)
            .chain(p.component_uses.iter().filter_map(|u| u.parent))
            .chain(p.component_slots.iter().filter_map(|s| s.parent))
            .collect::<alloc::collections::BTreeSet<_>>()
    });
    let fixed_children = |i: usize, count| {
        children[i] == count && !mount_parents.contains(&exact_plan::NodesId(i as u32))
    };
    let is_leaf = |i| fixed_children(i, 0);
    let control_ancestors = (SELECT & BOUND_STYLE != 0 && has_computed)
        .then(|| computed::control_ancestors(p))
        .unwrap_or_default();
    let mut region_span = None;
    let mut in_region = |n| {
        let span = region_span.get_or_insert_with(|| links.regions.and_then(|r| (r.interval)(p)));
        regions::in_forest(p, *span, n)
    };
    let mut horizontal_ports = None;
    let mut glyph_sites = None;
    let mut offsets = bound_styles.and_then(|s| Some((s.offsets?, s.parse, Default::default())));
    let opt_outs = StyleOptOuts::<SELECT>::new(p, if uikit { AdmissionHost::UIKit } else { host });
    let filters = host == AdmissionHost::UIKit && has_style(vocab::StyleId::Filter);
    let has_semantic_tag = has_prop(vocab::PropId::SemanticTag);
    let has_refreshing = has_prop(vocab::PropId::Refreshing);
    let has_submit = lookup("handlers.event.submit").is_some();
    let has_error = lookup("handlers.event.error").is_some();
    let has_drag_start = lookup("handlers.event.scrolldragstart").is_some();
    let has_refresh = lookup("handlers.event.refresh").is_some();
    #[cfg(not(exact_core_no_std))]
    let android_motion = host == AdmissionHost::AndroidCanvas
        && (has_style(vocab::StyleId::Rotate)
            || has_style(vocab::StyleId::RotateAxis)
            || has_style(vocab::StyleId::LayoutTransition));
    let mut node_counts = [0usize; 256];
    let mut node_info: [Option<(Option<&'static str>, bool)>; 256] = [None; 256];
    let (mut arm_nodes, mut surface_nodes) = (0usize, 0usize);
    for (i, n) in p.nodes.iter().enumerate() {
        let node_id = exact_plan::NodesId(i as u32);
        if SELECT & LISTS != 0
            && links.property_mask & LISTS != 0
            && (n.node_type == vocab::NodeType::List as u8
                || !n.handlers.is_empty()
                || has_list_props)
        {
            lists::inspect::<SELECT>(p, node_id, links, host, &fixed_children, &mut |key, row| {
                site(row, &key);
                a.count_str(&key, 1, true);
            });
        }
        let opt_out = opt_outs.for_node(n);
        if filters {
            let linked = |id, b: &_| {
                rules
                    .by_index(binding(id).rule_idx)
                    .1
                    .and_then(|_| opt_out(b))
            };
            for id in n.bindings.iter().filter(|id| {
                let b = p.binding(*id);
                b.kind == BindingKind::Style && b.id == vocab::StyleId::Filter as u16
            }) {
                if !is_leaf(i)
                    || (n.node_type != vocab::NodeType::Image as u8
                        && !sites::foreground_text(p, node_id, &linked))
                {
                    site(AdmissionSite::Binding(id), "value.style.filter");
                    a.count_str("value.style.filter", 1, true);
                }
            }
        }
        if SELECT & BOUND_STYLE != 0
            && control_ancestors.get(i) == Some(&true)
            && n.bindings.iter().any(|id| {
                use exact_core::style_ir::StylePropId as P;
                use vocab::NodeType as N;
                let b = binding(id);
                b.computed
                    && match rules.by_index(b.rule_idx).1.and_then(Lower::style) {
                        Some(P::DIRECTION) => true,
                        Some(P::APPEARANCE) => matches!(
                            N::from_wire(n.node_type),
                            Some(N::Control | N::Pressable | N::TextInput)
                        ),
                        _ => false,
                    }
            })
        {
            a.count_str("style-binding.control-inheritance", 1, true);
        }
        #[cfg(exact_native)]
        if has_semantic_tag
            && p.router.is_some()
            && n.parent.is_some_and(|id| {
                p.node(id).bindings.iter().any(|id| {
                    let b = p.binding(id);
                    b.kind == BindingKind::Prop && b.id == vocab::PropId::NavigationKey as u16
                })
            })
            && n.bindings.iter().any(|id| {
                let b = p.binding(id);
                b.kind == BindingKind::Prop
                    && b.id == vocab::PropId::SemanticTag as u16
                    && direct(&p.code_at(b.expr), Opcode::Str).is_none()
                    && code::closed_values(p, &b, |v| (v.as_str()? != "header").then_some(()))
                        .is_none()
            })
        {
            a.count_str("layout.covered-header", 1, true);
        }
        let regional_description = has_semantic_tag
            && SELECT & PROPERTY_WORDS != 0
            && tags::inspect(
                p,
                &n,
                links.regions.and_then(|r| r.descriptions),
                &mut in_region,
                &mut |key, count| a.count(key, count, true),
            );
        let (name, text) = *node_info[n.node_type as usize].get_or_insert_with(|| {
            let key = ordinal("node", catalog::NODES, n.node_type.into());
            let is_text = matches!(lookup(&key), Some(Lower::Node(k)) if k.is_text());
            (catalog::name(catalog::NODES, n.node_type.into()), is_text)
        });
        node_counts[n.node_type as usize] += 1;
        arm_nodes += usize::from(n.arm.is_some());
        surface_nodes += usize::from(n.surface.is_some());
        if name == Some("Video") {
            for b in n.bindings.iter().map(|id| p.binding(id)) {
                if b.kind != BindingKind::Prop {
                    continue;
                }
                if b.id == vocab::PropId::SemanticTag as u16
                    && direct(&p.code_at(b.expr), Opcode::Str)
                        .is_some_and(|s| p.str(exact_plan::StrId(s)) == "audio")
                    && (host != AdmissionHost::UIKit || !native_tables::foreground_audio(p, &n))
                {
                    a.count_str("node.Audio", 1, true);
                }
                if host != AdmissionHost::UIKit
                    && b.id == vocab::PropId::Controls as u16
                    && literal_value(p, &b) != Some(exact_plan::Value::Bool(false))
                {
                    a.count_str("value.prop.controls", 1, true);
                }
            }
        }
        #[cfg(exact_native)]
        if SELECT & PROPERTY_WORDS != 0 && name == Some("TextInput") {
            for id in n.bindings.iter() {
                if binding(id).literal.is_some()
                    && native_tables::unsupported_field_type(p, &p.binding(id)).is_some()
                {
                    a.count_str("value.prop.type", 1, true);
                }
            }
        }
        if clips.is_none() && sites::needs_clips(p, &n) {
            a.count_str("layout.clips-unlinked", 1, true);
        }
        // The scene clips a node on both axes or neither.
        if name == Some("ScrollView") || SELECT & LISTS != 0 && name == Some("List") {
            let [x, y] = sites::axes(clips, p, &n);
            if x != y {
                a.count_str("layout.overflow-axis", 1, true);
            }
        }
        // The core sizes native buttons, progress indicators, and form control marks from
        // schema metrics (`LLP 1069.001`).
        let (button, button_box) = match name {
            Some("Control") => {
                let button = sites::button(p, &n);
                if !button
                    && sites::progress(p, &n).is_none()
                    && sites::form_control(p, &n).is_none()
                    && !controls()
                {
                    a.count_str("layout.control-metrics", 1, true);
                }
                (button, false)
            }
            Some("Pressable") => (false, sites::button_box(p, &n)),
            _ => (false, false),
        };
        for h in n.handlers.iter().map(|id| p.handler(id)) {
            use exact_plan::EventKind as E;
            match h.event {
                E::Drop
                    if !n.bindings.iter().map(|id| p.binding(id)).any(|b| {
                        b.kind == BindingKind::Prop && b.id == vocab::PropId::DropAccept as u16
                    }) =>
                {
                    a.count_str("handlers.drop-target", 1, true);
                }
                E::Submit
                    if has_submit
                        && name != Some("NativeView")
                        && (name != Some("TextInput")
                            || n.bindings.iter().map(|id| p.binding(id)).any(|b| {
                                b.kind == BindingKind::Prop
                                    && b.id == vocab::PropId::SemanticTag as u16
                                    && direct(&p.code_at(b.expr), Opcode::Str)
                                        .is_none_or(|id| p.str(exact_plan::StrId(id)) == "textarea")
                            })) =>
                {
                    a.count_str("handlers.submit-target", 1, true);
                }
                E::Error if has_error && name != Some("Image") => {
                    a.count_str("handlers.error-target", 1, true);
                }
                E::Scrolldragstart if has_drag_start && !is_refresh_owner(n.node_type) => {
                    a.count_str("handlers.scrolldragstart-target", 1, true);
                }
                E::Refresh if has_refresh && !is_refresh_owner(n.node_type) => {
                    a.count_str("handlers.refresh-target", 1, true);
                }
                _ => {}
            }
        }
        if has_refreshing && !is_refresh_owner(n.node_type) && node_binds_refreshing(p, &n) {
            a.count_str("prop.refreshing-target", 1, true);
        }
        let kind = BoxKind {
            text,
            button,
            button_box,
            control: name == Some("Control"),
            field: name == Some("TextInput"),
            image: name == Some("Image"),
            metadata: name == Some("Head"),
        };
        if kind.button_box && links.product.is_some_and(|g| !g.buttons) {
            a.count_str("layout.button-frame-unlinked", 1, true);
        }
        let mut offset_basis = None;
        let declarations = n.bindings.iter().map(|id| {
            let checked = binding(id);
            let (name, rule, _, _) = rules.by_index(checked.rule_idx);
            let value = match checked.literal {
                Some(translate::Binding::Style(_, v) | translate::Binding::Linked(_, v)) => Some(v),
                _ => None,
            };
            BindingUse {
                name,
                computed: matches!(
                    rule,
                    Some(Lower::Style(_) | Lower::Paint(_) | Lower::PlaceholderColour)
                )
                .then_some(checked.literal.is_none()),
                computed_block_offset: checked.percent_block_offset
                    && !offsets.as_mut().is_some_and(|(proof, parse, bases)| {
                        *offset_basis.get_or_insert_with(|| {
                            let terminal = links.style_column == Some(StyleColumn::Terminal);
                            (proof.covers)(bases, p, &n, *parse, terminal)
                        })
                    }),
                style: rule.and_then(Lower::style).map(|p| (p, value)),
                text: matches!(rule, Some(Lower::Property(support::Field::Text))),
                written: p.binding(id).written,
            }
        });
        let layout_parent = parent(&n);
        let direct_child = layout_parent.is_none_or(|id| parent(&p.node(id)).is_none());
        let mut box_style = BoxStyle::inspect(kind, direct_child, declarations, |key| {
            if regional_description && key == "style-binding.duplicate-computed" {
                duplicate_layout = true;
            }
            a.count(key, 1, true);
        });
        #[cfg(not(exact_core_no_std))]
        let mut rotation = None;
        #[cfg(not(exact_core_no_std))]
        let painted_leaf = android_motion
            && is_leaf(i)
            && matches!(name, Some("Text" | "Image" | "View" | "Pressable"));
        for id in n.bindings.iter() {
            let checked = binding(id);
            box_style.fixed_border_colours =
                (box_style.fixed_border_colours & !(checked.border >> 4)) | (checked.border & 0x0f);
            if !checked.node_check {
                continue;
            }
            use vocab::StyleId;
            let b = p.binding(id);
            let (bname, rule, _, _) = rules.by_index(checked.rule_idx);
            let is_style = |prop: StyleId| b.kind == BindingKind::Style && b.id == prop as u16;
            let location = AdmissionSite::NodeBinding(node_id, id);
            let mut mark = |at, key: &str, count: bool| {
                site(at, key);
                a.count_str(key, usize::from(count), true);
            };
            if (SELECT & LISTS != 0 || sites::BUTTON_METRICS)
                && is_style(StyleId::ControlSize)
                && rule.is_some()
                && !sites::control_sizing::<SELECT>(p, &n, &b)
            {
                mark(location, "value.style.control_size", true);
            }
            if is_style(StyleId::ClipRule) {
                let svg = n.node_type == vocab::NodeType::Svg as u8 || sites::svg_part(&n);
                let valid = literal_value(p, &b)
                    .is_some_and(|v| matches!(v.as_str(), Some("nonzero" | "evenodd")));
                if !svg || !valid {
                    mark(location, "value.style.clip_rule", true);
                }
            }
            #[cfg(any(not(exact_core_product), exact_vectors))]
            if is_style(StyleId::Transform) && (checked.literal.is_none() || !sites::svg_part(&n)) {
                mark(location, "value.style.transform", true);
            }
            if (is_style(StyleId::FieldSizing) || is_style(StyleId::Resize))
                && rule.is_some()
                && !sites::editor_sizing(p, &n, &b)
            {
                mark(location, &format!("value.{bname}"), true);
            }
            if checked.check_press_target
                && (name != Some("Text") || crate::has_press_action(p, &n))
            {
                mark(location, "value.style.press_haptic", true);
            }
            if is_style(StyleId::FlexDirection)
                && matches!(name, Some("ScrollView" | "List"))
                && sites::reverses_scroll(p, &b)
            {
                mark(location, ReverseScroll.key(), true);
            }
            if name != Some("View") && is_style(StyleId::BackgroundImage) {
                mark(location, "value.style.background_image", true);
            }
            #[cfg(not(exact_core_no_std))]
            if android_motion {
                if let Some(key) = presentation::android_motion_refusal(p, &b, painted_leaf) {
                    mark(AdmissionSite::Binding(id), key, true);
                }
            }
            #[cfg(not(exact_core_no_std))]
            if let Some(check) = rotations.filter(|_| {
                uikit
                    && b.kind == BindingKind::Prop
                    && b.id == vocab::PropId::TransformDragFor as u16
            }) {
                let failure = match check.photo {
                    Some(photo) => photo(p, node_id)
                        .map(|(n, b)| (AdmissionSite::NodeBinding(n, b), "value.style.rotate")),
                    None => Some((location, "style.value-unlinked")),
                };
                if let Some((at, key)) = failure {
                    mark(at, key, true);
                }
            }
            #[cfg(not(exact_core_no_std))]
            if (apple || android_motion)
                && presentation::rotates(&b)
                && rotations.zip(styles).is_some_and(|(check, unit)| {
                    !*rotation.get_or_insert_with(|| (check.node)(p, &n, host, unit.parse))
                })
            {
                mark(location, &format!("value.{bname}"), true);
            }
            #[cfg(not(exact_core_no_std))]
            if is_style(StyleId::TransformOrigin)
                && (!apple
                    || !styles
                        .and_then(|unit| unit.paint?.scale_origin)
                        .is_some_and(|check| check(p, &n, &b)))
            {
                mark(location, "value.style.transform_origin", true);
            }
            // A container declaration needs inherited invalidation on all its symbol descendants.
            if name != Some("Image")
                && (is_style(StyleId::SymbolRendering) || is_style(StyleId::SymbolPalette))
            {
                mark(location, &format!("value.{bname}"), true);
            }
            // Several nodes can share a binding. Report its missing link once.
            if let Some(key) = refused_axes.remove(&id) {
                if controls() {
                    mark(AdmissionSite::Binding(id), "style-binding.computed", false);
                    refused_layout += 1;
                } else {
                    mark(AdmissionSite::Binding(id), key, true);
                }
            }
            if SELECT & BOUND_STYLE != 0 && checked.computed && is_style(StyleId::OverflowX) {
                // A scroll view can be a cell even when no list binds its own axis.
                // Native frames omit the end padding the list adds at mount.
                let list_parent = || {
                    layout_parent.filter(|&id| p.node(id).node_type == vocab::NodeType::List as u8)
                };
                let invalid_list = if SELECT & links.property_mask & LISTS != 0 {
                    list_parent().is_some_and(|id| lists::cells::pads_rows(p, id))
                } else {
                    name == Some("List") || controls() && list_parent().is_some()
                };
                if invalid_list
                    || clips
                        .and_then(|unit| unit.horizontal_ports)
                        .is_none_or(|check| {
                            !horizontal_ports.get_or_insert_with(|| check(p, &children))[i]
                        })
                {
                    mark(location, "style-binding.computed", false);
                    refused_layout += 1;
                }
            }
            if const { SELECT & support::PLAIN_TEXT_NONE != 0 }
                && rule.is_some()
                && opt_out(&b) == Some(false)
                && !(uikit
                    && links.native.is_some_and(|n| n.selection_groups)
                    && selectable_group(p, node_id, &b))
                && !(apple
                    && links.native.is_some_and(|n| n.selectable_paragraphs)
                    && selection_binding(p, &b)
                    && selectable_text::<SELECT>(p, node_id)
                    && is_leaf(i)
                    && sites::native_paragraph(p, node_id, &mut glyph_sites))
            {
                mark(location, &format!("value.{bname}"), true);
            }
            if SELECT & BOUND_STYLE != 0 && checked.computed && b.kind == BindingKind::Style {
                let grid = b.id == StyleId::GridTemplateColumns as u16;
                let display = b.id == StyleId::Display as u16;
                // The block reader checks its own narrower set of root guards and theme names.
                if display
                    && checked.block_choice.is_none()
                    && ((checked.themed_display && in_region(n))
                        || !display_scope.is_some_and(|check| check(&mut scope, &n, &b)))
                {
                    mark(location, "style-binding.computed", false);
                    refused_layout += 1;
                }
                if (grid || display)
                    && n.bindings.iter().any(|other| {
                        let row = p.binding(other);
                        other != id && row.kind == b.kind && row.id == b.id
                    })
                {
                    mark(location, "style-binding.duplicate-computed", false);
                    duplicate_layout = true;
                }
                if grid {
                    // A wire binding may be shared by nodes in different arms.
                    scan.walk(&p.code_at(b.expr), |step| {
                        if step.op == Opcode::LoadSlot {
                            let owner = p.slot(SlotsId(step.operand as u32)).owner;
                            if owner.is_some_and(|id| {
                                !grid_guard.is_some_and(|check| check(p, n.arm, id))
                            }) {
                                mark(location, "style-binding.computed", false);
                                refused_layout += 1;
                            }
                        }
                    });
                }
            }
            if SELECT & links.property_mask & HIDDEN_TEXT != 0
                && visibility::declaration(&b)
                && (!visibility::hidden_label(p, &n) || !is_leaf(i))
            {
                mark(
                    location,
                    &format!("value.{}", support::VISIBILITY_KEY),
                    true,
                );
            }
        }
        boxes.push(box_style.summary(SELECT & VIEWPORT_MINIMA != 0));
    }
    for (ty, count) in node_counts.into_iter().enumerate() {
        if count != 0 {
            a.count(ordinal("node", catalog::NODES, ty as u16), count, true);
        }
    }
    a.count_str("nodes.arm", arm_nodes, true);
    if !theme::contextual(links) {
        a.count_str("nodes.surface", surface_nodes, true);
    }
    let node = |i: usize| p.node(exact_plan::NodesId(i as u32));
    let layout_parent = |i| parent(&node(i)).map(|n| n.0 as usize);
    let zero_minima = style_selection::positioned_gaps::<SELECT>(
        p,
        links,
        &boxes,
        &children,
        layout_parent,
        |key| a.count_str(key, 1, true),
    );
    if missing_stacking {
        a.count_str(style_selection::paint_order_key::<SELECT>(links), 1, true);
    }
    // Keep the ordinary refusal separate so products without the caption check
    // share the existing row lookup and link none of the alignment proof.
    if SELECT & CENTERED_CAPTION == 0 {
        caption_gaps(&boxes, layout_parent, |_, _| {
            a.count_str("layout.button-text-direction", 1, true)
        });
    }
    style_selection::solver_gaps(p, styles, &boxes, layout_parent, |key| {
        a.count_str(key, 1, true)
    });
    tree_gaps(
        &boxes,
        |i| node(i).parent.map(|n| n.0 as usize),
        p.regions
            .iter()
            .filter_map(|r| r.parent.map(|n| n.0 as usize)),
        supports_colour_roles(links.style_column) && links.property_mask & LITERAL_COLOURS == 0,
        |key| a.count_str(key, 1, true),
    );
    let control_host = controls().then_some(host);
    for (key, &n) in &a.used {
        if (duplicate_layout && key == "style-binding.duplicate-computed")
            || (apple && key == "command.stopPropagation" && code::non_key_stop(p))
            || !links.supports::<DATA, SELECT>(key, &lookup, p.router.is_some(), control_host)
        {
            a.missing.insert(key.clone(), n);
        }
    }
    if let Some(check) = block_guard.filter(|_| has_block) {
        let choice = |id| binding(id).block_choice;
        check(p, &choice, links.style_column, &mut |id| {
            site(AdmissionSite::Binding(id), "style-binding.computed");
            refused_layout += 1;
        });
    }
    // Count unproved bindings and panels even when host controls supply the style rows.
    a.count_str("style-binding.computed", refused_layout, false);
    // Mount selects windows from SELECT even when a controls host masks them.
    if const { SELECT & WINDOWS != 0 && SELECT & COMPONENTS != 0 } && !p.component_slots.is_empty()
    {
        let mut filled = alloc::collections::BTreeSet::new();
        let windows = lists::window_arms(p, &links, &mut filled);
        for slot in &p.component_slots {
            if let Some(list) = slot
                .arm
                .and_then(|a| windows.get(a.0 as usize).copied().flatten())
                .filter(|_| filled.contains(&slot.def))
            {
                site(AdmissionSite::Node(list), "list.window-slot");
                a.count_str("list.window-slot", 1, false);
            }
        }
    }
    // Only unproved children count as missing. The generator also needs the proved uses.
    a.count_str(POSITIONED_VIEWPORT_GEOMETRY, zero_minima, true);
    if SELECT & CENTERED_CAPTION != 0 {
        caption_gaps(&boxes, layout_parent, |button, text| {
            let centered = links.property_mask & CENTERED_CAPTION != 0
                && boxes[button].button()
                && fixed_children(button, 1)
                && is_leaf(text)
                && style_selection::centered_caption(p, button, text, |id| {
                    binding(id).literal.as_ref()
                });
            a.count_str("layout.button-text-direction", 1, centered);
        });
    }
    if let Some((proof, _, bases)) = offsets {
        (proof.record)(bases, &mut a);
    }
    if let Some(columns) = links.selected_columns::<SELECT>() {
        (columns.admit)(p, &mut a);
    }
    #[cfg(exact_native)]
    if let Some(native) = links.native.filter(|_| native_required != 0) {
        native.admit(p, apple, &mut a);
    }
    #[cfg(not(any(exact_native, exact_core_no_std)))]
    if a.used.contains_key("prop.navigationDetent") || a.used.contains_key("prop.navigationGrabber")
    {
        for node in p.nodes.iter() {
            for b in node.bindings.iter().map(|id| p.binding(id)) {
                if b.kind == BindingKind::Prop {
                    native_tables::check_sheet(p, &node, &b, apple, &mut a);
                }
            }
        }
    }
    if DATA
        && !p.fetches.is_empty()
        && needs_failure_records(&a.used)
        && links.fetches.is_some_and(|fetch| fetch.failure.is_none())
    {
        a.count_str("fetches.failure-unlinked", 1, false);
    }
    if (SELECT & STATEFUL == 0 || links.product.is_some())
        && needs_session(p, &a.used, links.opcodes)
    {
        if SELECT & STATEFUL == 0 {
            a.count_str("evaluator.unlinked", 1, false);
        } else if let Some(admits) = links.body.admits.filter(|_| a.missing.is_empty()) {
            for (offset, len, count) in code_counts.iter_pairs() {
                if len != 0 && !admits(&p.code_at(exact_plan::Code { offset, len })) {
                    a.count_str("evaluator.body-unlinked", count, false);
                }
            }
        }
    }
    Ok(state::delivered::admitted::<SELECT>(p, &links, a))
}

fn needs_node_check<const SELECT: u32>(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    rule: Option<Lower>,
    computed: bool,
) -> bool {
    use vocab::StyleId as S;
    if b.kind == BindingKind::Prop {
        return b.id == vocab::PropId::TransformDragFor as u16;
    }
    match S::from_bit(u32::from(b.id)) {
        #[cfg(any(not(exact_core_product), exact_vectors))]
        Some(S::Transform) => rule.is_some(),
        Some(
            S::ControlSize
            | S::ClipRule
            | S::FieldSizing
            | S::Resize
            | S::BackgroundImage
            | S::TransformOrigin
            | S::SymbolRendering
            | S::SymbolPalette
            | S::Rotate
            | S::RotateAxis
            | S::LayoutTransition,
        ) => true,
        Some(S::FlexDirection) => sites::reverses_scroll(p, b),
        Some(S::OverflowX | S::GridTemplateColumns | S::Display) => {
            SELECT & BOUND_STYLE != 0 && computed
        }
        _ => {
            (const { SELECT & support::PLAIN_TEXT_NONE != 0 }
                && rule.is_some()
                && style_selection::opt_out_row(b.id))
                || (SELECT & HIDDEN_TEXT != 0 && visibility::declaration(b))
        }
    }
}
