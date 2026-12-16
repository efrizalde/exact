//! Admission of the tables, bindings and nodes selected by a product.
use super::*;

pub(super) fn inspect_selected<const DATA: bool, const SELECT: u32>(
    p: &Plan,
    lookup: impl Fn(&str) -> Option<Lower>,
    host: AdmissionHost,
    scan: &mut code::Scan,
    links: Links,
    site: impl FnMut(AdmissionSite, &str),
) -> Result<Admission, String> {
    const WITHOUT_PAGES: u128 =
        exact_plan::table_id::ALL_MASK & !exact_plan::table_id::PAGINATED_MASK;
    if links.admits_pages::<SELECT>() {
        p.validate()
    } else {
        p.validate_admitted::<WITHOUT_PAGES>()
    }
    .map_err(|e| format!("invalid format-7 plan: {e}"))?;
    if p.kernel_schema_digest != catalog::KERNEL_DIGEST {
        return Err("kernel schema digest differs; recompile the plan".into());
    }
    theme::in_batch(&links, p, || {
        inspect_rows::<DATA, SELECT>(p, lookup, host, scan, links, site)
    })
}

fn inspect_rows<const DATA: bool, const SELECT: u32>(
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
    let (shape, styles, clips) = (
        links.selected_regions::<SELECT>(p).map(|r| r.shape),
        links.styles,
        links.clips,
    );
    let mut a = Admission::default();
    let sources = DATA.then(|| Sources::new(p));
    let viewport = links.data.and_then(|data| data.viewport);
    let terminal_surface = links.data.and_then(|data| data.terminal_surface);
    let host_facts = links.data.and_then(|data| data.host_facts);
    // Support depends on the key and links, so check it once after the census.
    let mut mapped = |key, n| a.count(key, n, true);
    if (!DATA || links.data.is_none()) && needs_data(p) {
        mapped("resources.unlinked".into(), 1);
    }
    if DATA {
        if links.fetches.is_none() && !p.fetches.is_empty() {
            mapped("fetches.unlinked".into(), 1);
        }
        for row in &p.fetches {
            let params = p.sources.get(row.source.0 as usize).map(|s| s.params.len);
            if params != Some(row.params.len) {
                mapped("fetches.signature".into(), 1);
            }
        }
        // A reply settles its destination's type: a resource declared unlike its
        // source, or a type too deep or too large for its stand-in, is refused here.
        for (index, r) in p.resources.iter().enumerate() {
            let mut missing_resource = |key: &str| {
                site(
                    AdmissionSite::Resource(exact_plan::ResourcesId(index as u32)),
                    key,
                );
                mapped(key.into(), 1);
            };
            let signature = p.sources.iter().find(|s| s.name == r.source);
            if r.each.len != 0 && !links.data.is_some_and(|link| link.members) {
                missing_resource("resources.members-unlinked");
            }
            let page = SELECT & PAGINATED != 0
                && p.pagination(exact_plan::ResourcesId(index as u32))
                    .is_some();
            if page
                && p.fetch_named(p.str(r.source)).is_some()
                && links.fetches.is_some_and(|f| f.page.is_none())
            {
                missing_resource("fetches.page-unlinked");
            }
            // A page or a family member settles one element of the aggregate.
            let answer = if r.each.len == 0 && !page {
                Some(r.ty)
            } else {
                p.type_(r.ty).elem
            };
            let sampled_viewport = viewport.is_some() && p.str(r.source) == "exactViewport";
            let sampled_surface = terminal_surface.is_some() && p.str(r.source) == "exactSurface";
            let sampled_host = !sampled_surface
                && host_facts.is_some()
                && exact_core_data::host_facts::is_host_resource(p.str(r.source));
            let sampled = sampled_viewport || sampled_surface || sampled_host;
            if sampled_viewport
                && (r.args.len != 0
                    || r.each.len != 0
                    || viewport
                        .and_then(|project| {
                            project(p, r.ty, &exact_core_data::viewport::Sample::default())
                        })
                        .is_none())
            {
                missing_resource("resources.viewport-fields");
            }
            if sampled_surface && !terminal::surface_fields_ok(p, r, terminal_surface) {
                missing_resource("resources.terminal-surface-fields");
            }
            if sampled_host
                && host_facts
                    .and_then(|project| {
                        project(p, r, &exact_core_data::host_facts::HostFacts::default())
                    })
                    .is_none()
            {
                missing_resource("resources.host-fact-fields");
            }
            if signature.is_some_and(|s| {
                (!sampled && !answer.is_some_and(|a| exact_core_data::same_type(p, s.ty, a)))
                    || s.params.len != r.args.len
            }) {
                missing_resource("resources.signature");
            }
            if !exact_core_data::stand_in_fits(p, r.ty) {
                mapped("resources.stand-in".into(), 1);
            }
        }
        for m in &p.mutations {
            if !exact_core_data::stand_in_fits(p, m.ty) {
                mapped("resources.stand-in".into(), 1);
            }
        }
    }
    for (key, n) in catalog::section_counts(p) {
        if n != 0 && !theme::skips_table(links, key) {
            mapped(key.into(), n);
        }
    }
    // An entry that varies by app tuple or names a value the core reads as no literal
    // changes what every node shows; fixed colour (including fixed literal role overrides
    // such as `AccentColor` in `app.forma`, `LLP 1258.003` D3), family, length, number, and shadow
    // entries translate.
    if let (false, Some(theme)) = (p.theme.is_empty(), links.theme) {
        if !theme.contextual {
            let contextual = |r: &exact_plan::ThemeRow| {
                r.slices.len != 0
                    || if !p.str(r.role).is_empty() {
                        (theme.colour)(p, p.str(r.name)).is_none()
                    } else {
                        (theme.colour)(p, p.str(r.name)).is_none()
                            && theme::family(p, p.str(r.name)).is_none()
                            && theme::fixed_style(p, r).is_none()
                    }
            };
            if !p.axes.is_empty() || p.theme.iter().any(contextual) {
                mapped("theme.contextual".into(), 1);
            }
        }
    } else if !p.theme.is_empty() {
        mapped("theme.unlinked".into(), 1);
    }
    catalog::header(p, &mut |key| {
        if !(theme::contextual(links) && key.starts_with("sequences.")) {
            mapped(key.into(), 1);
        }
    });
    catalog::features(p, &mut |prefix, value| {
        if !(theme::contextual(links) && prefix.starts_with("sequences.")) {
            mapped(catalog::qualified(prefix, value), 1);
        }
    });
    let native_clipboard = matches!(
        host,
        AdmissionHost::UIKit | AdmissionHost::AppKit | AdmissionHost::AndroidCanvas
    );
    let writer = links.property_mask & CLIPBOARD_WRITER != 0;
    let mut required = None;
    let mut admits_clipboard = |site| {
        native_clipboard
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
            mapped(key, 1);
        });
    }
    let mutation_slots: alloc::collections::BTreeSet<_> = if DATA {
        p.mutations.iter().map(|m| m.slot).collect()
    } else {
        Default::default()
    };
    // Wire ordinals index the generated tables. Format one key per distinct
    // instruction and call while charging every reference to shared bodies.
    let mut opcodes = [0; Opcode::ALL.len()];
    let mut calls = [0; Stdlib::ALL.len()];
    p.each_code(&mut |body| {
        scan.walk(p.code(body), |i| {
            opcodes[i.op as usize] += 1;
            if let Some(f) = i.function {
                calls[f as usize] += 1;
            }
            if i.op == exact_plan::Opcode::Command {
                let name = p.str(i.string.unwrap());
                // Named actions without a native host entry point contribute no host commands.
                let copy = i.second == 1 && admits_clipboard(ClipboardSite::Command(name));
                let dormant_copy = copy && !writer;
                let name = if copy && writer { "copyText" } else { name };
                if !dormant_copy && (!controls() || name == support::ROOT_FONT_COMMAND) {
                    // Apple hosts can open a URL but cannot yet send `opened`
                    // or `failed` back to a named element.
                    if SELECT & HOST_COMMANDS != 0
                        && name == "openURL"
                        && i.second == 2
                        && (host == AdmissionHost::AppKit
                            || native_tables::uikit_scene(host, links.style_column))
                    {
                        mapped("command.openURL.reply".into(), 1);
                    } else {
                        mapped(format!("command.{name}"), 1);
                    }
                }
            }
            if DATA
                && i.op == Opcode::StoreSlot
                && mutation_slots.contains(&SlotsId(i.operand as u32))
            {
                mapped("mutations.assigned".into(), 1);
            }
            if i.op == exact_plan::Opcode::Send {
                let (true, Some(sources)) = (DATA, sources.as_ref()) else {
                    mapped("resources.unlinked".into(), 1);
                    return;
                };
                if i.operand >= 1 << 24 || i.string.unwrap().0 >= 1 << 24 {
                    mapped("send.operand-range".into(), 1);
                }
                let name = i.string.unwrap();
                let kind = sources.kind(p.str(name));
                let mutation = p.mutations.get(i.operand as usize);
                if matches!(kind, "sources" | "fetches") {
                    let signature = p.sources.iter().find(|s| Some(s.name) == i.string);
                    if signature.is_none_or(|s| {
                        u64::from(s.params.len) != i.third || mutation.is_none_or(|m| m.ty != s.ty)
                    }) {
                        mapped("send.signature".into(), 1);
                    }
                }
                let scheduled = mutation
                    .is_some_and(|m| m.then.is_some() || m.mode == exact_plan::MutationMode::Queue);
                if scheduled {
                    mapped("send.scheduled".into(), 1);
                }
                if links.data.is_none_or(|d| !d.sends) {
                    mapped("send.unlinked".into(), 1);
                } else if kind == "sources" && links.data.is_some_and(|d| !d.calls) {
                    mapped("send.call-unlinked".into(), 1);
                } else if scheduled
                    && (SELECT & SCHEDULED == 0 || links.data.is_some_and(|d| !d.schedule))
                {
                    mapped("send.schedule-unlinked".into(), 1);
                }
                for prefix in ["send", "completion"] {
                    let key = format!("{prefix}.{kind}");
                    if matches!(kind, "modules" | "modules.live") {
                        site(AdmissionSite::Send(name), &key);
                    }
                    mapped(key, 1);
                }
            }
        });
    });
    for (op, n) in Opcode::ALL.into_iter().zip(opcodes) {
        if n != 0 {
            mapped(format!("opcode.{op:?}"), n);
        }
    }
    for (f, n) in Stdlib::ALL.into_iter().zip(calls) {
        if n != 0 {
            mapped(format!("stdlib.{}", f.name()), n);
        }
    }
    if p.surface == "terminal" {
        if links.style_column != Some(StyleColumn::Terminal) {
            mapped("surface.non-gui".into(), 1);
        }
    } else if !matches!(p.surface.as_str(), "" | "gui") {
        mapped("surface.non-gui".into(), 1);
    }
    // Custom font stacks and members (`plan.stacks`, `plan.stack_members`, `plan.families`,
    // `plan.faces`) are carried directly to hosts by stack ordinal (`LLP 1019`).
    if let (true, Some(sources)) = (DATA, sources.as_ref()) {
        for (index, r) in p.resources.iter().enumerate() {
            let kind = sources.kind(p.str(r.source));
            for prefix in ["resource", "completion"] {
                let key = format!("{prefix}.{kind}");
                if matches!(kind, "modules" | "modules.live") {
                    site(
                        AdmissionSite::Resource(exact_plan::ResourcesId(index as u32)),
                        &key,
                    );
                }
                mapped(key, 1);
            }
            if p.str(p.type_(r.ty).name) == "Entry" && !controls() {
                mapped("resources.entry".into(), 1);
            }
        }
    }
    if !p.timers.is_empty() && (SELECT & TIMERS == 0 || links.property_mask & TIMERS == 0) {
        mapped("timers.unlinked".into(), p.timers.len());
    }
    for timer in &p.timers {
        let kind = if timer.frame {
            "timers.frame"
        } else if timer.change {
            "timers.change"
        } else {
            "timers.interval_ms"
        };
        mapped(format!("completion.{kind}"), 1);
    }
    mapped("completion.module_events".into(), p.module_events.len());
    if !theme::contextual(links) {
        let ended = p.sequences.iter().filter(|r| r.ended.is_some()).count();
        mapped("completion.sequences.ended".into(), ended);
    }
    if let Some(router) = p.router {
        if links.routes.is_none() {
            mapped("routes.unlinked".into(), 1);
        }
        let writes = p.writes.iter().filter(|r| r.slot == router).count();
        mapped("routes.navigation-effect".into(), writes);
    }
    for r in &p.routes {
        if p.str(r.pattern) == "/" {
            mapped("routes.pattern.root".into(), 1);
        }
        for segment in p.str(r.pattern).split('/').filter(|s| !s.is_empty()) {
            mapped(
                if segment.starts_with(':') {
                    "routes.pattern.parameter"
                } else {
                    "routes.pattern.literal"
                }
                .into(),
                1,
            );
        }
    }
    let nodes = p.nodes.len();
    let limit = exact_core::vm::VmBudget::default().mount_limit();
    mapped("nodes.empty-revision".into(), usize::from(nodes == 0));
    mapped("nodes.boot-budget".into(), nodes.saturating_sub(limit));
    for row in &p.derives {
        let alias = state::direct(p.code(row.body), Opcode::LoadSlot).map(SlotsId);
        if row.unsettled && row.owner.is_none() {
            scan.walk(p.code(row.body), |i| {
                if matches!(
                    i.op,
                    Opcode::LoadItem | Opcode::LoadIndex | Opcode::LoadBound
                ) {
                    mapped("derives.computed-or-scoped".into(), 1);
                }
            });
        } else if let Some(slot) = alias.filter(|_| !row.unsettled) {
            if p.slot(slot).ty != row.ty {
                mapped("derives.alias-type".into(), 1);
            }
        }
    }
    let (order, _) = code::derive_order::<DATA, SELECT>(p, false).unwrap_or_else(|reason| {
        mapped(reason.into(), 1);
        Default::default()
    });
    if !p.component_defs.is_empty()
        && (SELECT & COMPONENTS == 0 || links.property_mask & COMPONENTS == 0)
    {
        mapped("components.unlinked".into(), p.component_defs.len());
    }
    if !p.regions.is_empty() || !p.component_uses.is_empty() {
        if links.regions.is_some_and(|r| r.kept.is_none())
            && p.regions.iter().enumerate().any(|(i, r)| {
                !p.is_component_region(exact_plan::RegionsId(i as u32))
                    && r.kind == exact_plan::RegionKind::Each
            })
        {
            mapped("regions.kept-unlinked".into(), 1);
        }
        let columns = links.selected_columns::<SELECT>();
        if let Err(reason) = shape.ok_or("regions.unlinked").and_then(|check| {
            // Region admission can use only the declarations this entry will mount.
            if SELECT & STYLED == 0 {
                return check(p, None, columns);
            }
            if SELECT & MOUNTED_STYLE != 0 || styles.is_none_or(|s| s.baked.is_none()) {
                return check(p, styles, columns);
            }
            let unmounted = styles.map(|s| StyleUnit { baked: None, ..*s });
            check(p, unmounted.as_ref(), columns)
        }) {
            mapped(reason.into(), 1);
        }
    }
    // Only the kind and ordinal select a lowering. Values and ownership
    // still need checking at each use, including implied declarations.
    let mut rules = alloc::collections::BTreeMap::new();
    for b in p.bindings.iter() {
        let (_, _, count) = rules.entry((b.kind, b.id)).or_insert_with(|| {
            let key = binding_name(&b);
            let rule =
                lookup(&key).or_else(|| columns::column(&b, links.selected_columns::<SELECT>()));
            (key, rule, 0)
        });
        *count += 1;
    }
    for (key, _, n) in rules.values() {
        mapped(key.clone(), *n);
    }
    enum AxisGap {
        MissingStyles,
        Open,
        Closed,
    }
    struct CheckedBinding<'a> {
        name: &'a String,
        rule: Option<Lower>,
        literal: Option<translate::Binding>,
        computed: bool,
        refused_axis: Option<AxisGap>,
        themed_display: bool,
        block_choice: Option<bool>,
        check_press_target: bool,
    }
    let mut bindings = Vec::with_capacity(p.bindings.len());
    let block_guard = if SELECT & BOUND_STYLE != 0 {
        styles.and_then(|unit| unit.block)
    } else {
        None
    };
    let mut has_block = false;
    let display_scope = styles.and_then(|unit| unit.display_scope);
    let mut scope = DisplayScope {
        plan: p,
        order: &order,
        inputs: None,
    };
    let grid_guard = styles.and_then(|unit| unit.grid?.guard_in_scope);
    #[cfg(not(exact_core_no_std))]
    let uikit = native_tables::uikit_scene(host, links.style_column);
    #[cfg(not(exact_core_no_std))]
    let apple = uikit || host == AdmissionHost::AppKit;
    #[cfg(not(exact_core_no_std))]
    let rotations = styles.and_then(|unit| unit.paint?.rotation);
    let mut refused_layout = 0;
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
    let mut duplicate_layout = false;
    let mut need_typography = styles.and_then(|unit| unit.typography).is_none();
    let mut need_stacking = SELECT & links.property_mask & PAINT_ORDER == 0;
    let (mut missing_typography, mut missing_stacking) = (false, false);
    #[cfg(exact_native)]
    let mut native_required = native_tables::handlers(p);
    for (index, b) in p.bindings.iter().enumerate() {
        let id = exact_plan::BindingsId(index as u32);
        let mut mapped = |key: String, count| {
            site(AdmissionSite::Binding(id), &key);
            mapped(key, count);
        };
        if need_typography && style_selection::typography_style(&b) {
            missing_typography = true;
            need_typography = false;
        }
        if need_stacking && style_selection::stacking_style(&b) {
            missing_stacking = true;
            need_stacking = false;
        }
        #[cfg(exact_native)]
        {
            native_required |= native_tables::binding(&b);
        }
        let (key, rule, _) = &rules[&(b.kind, b.id)];
        if b.kind == BindingKind::Style && !b.written {
            mapped("style-binding.implied".into(), 1);
        }
        if b.kind == BindingKind::Style
            && b.id == exact_schema::StyleId::SafeArea as u16
            && !matches!(scan.literal(p.code(b.expr)), Ok(code::Value::Str(id)) if exact_schema::safe_area::Ignore::from_plan(p.str(id)).is_some())
        {
            mapped("value.style.safe_area".into(), 1);
        }
        let rule = *rule;
        #[cfg(not(exact_core_no_std))]
        // Android checks the angle on the node because only a painted leaf can move.
        if (apple || host == AdmissionHost::AndroidCanvas)
            && presentation::rotates(&b)
            && rotations.is_none_or(|check| apple && !(check.binding)(p, &b, host))
        {
            mapped(format!("value.{key}"), 1);
        }
        #[cfg(not(exact_core_no_std))]
        if apple
            && matches!(key.as_str(), "style.transition" | "style.layout_transition")
            && !presentation::transition_supported(p, &b, host)
        {
            mapped(format!("value.{key}"), 1);
        }
        let style = rule.and_then(Lower::style);
        // A style row nothing lowers asks no style link of its product.
        let unread = matches!(rule, Some(Lower::Metadata));
        let lowered = b.kind == BindingKind::Style && !unread;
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
        // A wire binding may be unused. Report a missing link for a computed
        // horizontal axis only when a node uses it.
        let mut refused_axis = None;
        if let Some(reason) = unlinked {
            if bound_overflow(p, &b) {
                refused_axis = Some(AxisGap::MissingStyles);
            } else {
                mapped(reason.into(), 1);
            }
            if controls_need_style && scan.literal(p.code(b.expr)).is_err() {
                site(AdmissionSite::Binding(id), "style-binding.computed");
                refused_layout += 1;
            }
            bindings.push(CheckedBinding {
                name: key,
                rule,
                literal: None,
                computed: false,
                refused_axis,
                themed_display: false,
                block_choice: None,
                check_press_target: false,
            });
            continue;
        }
        let mut constant = None;
        let mut computed_style = false;
        let mut themed_display = false;
        let mut block_choice = None;
        let mut check_press_target = false;
        if host != AdmissionHost::UIKit && key == "style.press_haptic" {
            check_press_target = crate::active_press_cue(p, &b);
        } else if let Some(rule) = rule {
            match scan.literal(p.code(b.expr)) {
                Ok(value) => {
                    constant = translate::binding::<SELECT>(p, &b, rule, value, links);
                    let word = match value {
                        code::Value::Str(id) => Some(p.str(id)),
                        _ => None,
                    };
                    use translate::Binding::Linked;
                    if matches!(
                        rule,
                        Lower::Style(
                            exact_core::style_ir::StylePropId::COLOR
                                | exact_core::style_ir::StylePropId::FONT_FAMILY
                        )
                    ) && links.theme.is_none()
                        && word.is_some_and(|s| p.theme.iter().any(|t| p.str(t.name) == s))
                    {
                        // The token takes its colour or family from the missing theme.
                    } else if matches!(constant, Some(Linked(_, StyleValue::LengthRamp(id)))
                        if !styles.and_then(|s| s.named).is_some_and(|n| n.has_length(id)))
                    {
                        mapped("style.named-unlinked".into(), 1);
                    } else if styles.and_then(|s| s.named).is_none()
                        && (matches!(constant, Some(Linked(_, v)) if v.named_font().is_some())
                            || constant.is_none()
                                && matches!(
                                    rule,
                                    Lower::Style(exact_core::style_ir::StylePropId::FONT_SIZE)
                                )
                                && word.is_some_and(|s| s.trim_start().starts_with('-')))
                    {
                        // A literal that names a text style has no value without the
                        // names' link: every name and alias begins `-`, as no other
                        // font size a literal gives does.
                        mapped("style.named-unlinked".into(), 1);
                    } else if SELECT & STYLED != 0
                        && links.product.is_some()
                        && !b.written
                        && constant.is_none()
                        && matches!(rule, Lower::Style(_))
                        && word.is_some_and(|name| name.starts_with("-exact-"))
                    {
                        mapped("style.metric-unlinked".into(), 1);
                    } else if matches!(rule, Lower::Style(_))
                        && !matches!(constant, Some(translate::Binding::Style(..)))
                        && !matches!(constant, Some(translate::Binding::Clear(_))
                            if SELECT & STYLED != 0 && baked::scalar_clear(p, word))
                        && (SELECT & MOUNTED_STYLE == 0
                            || (constant.is_some() || links.product.is_some())
                                && styles.and_then(|s| s.baked).is_none())
                    {
                        mapped("style-literal.unlinked".into(), 1);
                    } else if (matches!(rule, Lower::Paint(_))
                        && !matches!(constant, Some(translate::Binding::NoLayout))
                        || matches!(rule, Lower::PlaceholderColour))
                        && (SELECT & MOUNTED_STYLE == 0 || styles.and_then(|s| s.paint).is_none())
                    {
                        mapped("paint.unlinked".into(), 1);
                    } else if constant.is_none() {
                        if theme::contextual(links)
                            && matches!(rule, Lower::Paint(_))
                            && word.is_some_and(|s| s.trim_start().starts_with("color("))
                        {
                            // Deferred to scene projection when mounted.
                        } else if SELECT & STYLED != 0
                            && links.product.is_some()
                            && b.kind == BindingKind::Style
                        {
                            mapped("style.value-unlinked".into(), 1);
                        } else {
                            mapped(format!("value.{key}"), 1);
                        }
                    }
                }
                Err(code::ExpressionError::Shape) => mapped("expression.literal-shape".into(), 1),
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
                        let initial = state::direct(p.code(b.expr), Opcode::LoadSlot)
                            .and_then(|id| scan.literal(p.code(p.slot(SlotsId(id)).init)).ok());
                        if let Some(code::Value::Str(word)) = initial {
                            if !translate::first_word(rule, p.str(word)) {
                                mapped(format!("value.{key}"), 1);
                            }
                        }
                    }
                    let paint = matches!(rule, Lower::Paint(_) | Lower::PlaceholderColour);
                    let edge_missing = SELECT & BOUND_STYLE != 0
                        && links.product.is_some_and(|product| {
                            rule.style().is_some_and(|p| {
                                p.border_width_side().is_some() || p.border_style_side().is_some()
                            }) && !product.bound_edges.contains(&b.id)
                        });
                    // The entry's own selection reads the guard, whatever binder its links name.
                    let unchecked_environment = rule.style().zip(styles).filter(|(prop, unit)| {
                        unit.insets.is_none() || (prop.font_math() && unit.font_math.is_none())
                    });
                    let mut environment_gap = None;
                    // Explicit lines and spans can leave holes in an automatic row.
                    let placed = |id| rules.contains_key(&(BindingKind::Style, id as u16));
                    let grid_missing = SELECT & BOUND_STYLE != 0
                        && style == Some(exact_core::style_ir::StylePropId::GRID_COLUMNS)
                        && (grid_guard.is_none()
                            || placed(crate::vocab::StyleId::GridColumn)
                            || placed(crate::vocab::StyleId::GridRow)
                            || styles
                                .and_then(|unit| (unit.grid?.columns)(p, &b))
                                .is_none());
                    let mut block = false;
                    let mut none = false;
                    let mut other_display = false;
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
                                    themed_display = true;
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
                        mapped(gap.into(), 1);
                    }
                    // A controls host cannot supply guard calls that it masks.
                    let masked = SELECT & GUARD_CALLS != 0
                        && links.property_mask & GUARD_CALLS == 0
                        && style == Some(P::DISPLAY)
                        && computed::needs_guard_calls(p, &b);
                    computed_style = !masked
                        && !edge_missing
                        && (!block || (!other_display && block_guard.is_some()))
                        && !grid_missing
                        && SELECT & BOUND_STYLE != 0
                        && (rule.style().is_some_and(|prop| {
                            closed || crate::computed::open_style_supported(prop)
                        }) || paint)
                        && styles.and_then(|unit| unit.prepare(p, &b, paint)).is_some();
                    if computed_style && block {
                        has_block = true;
                        block_choice = Some(none);
                    }
                    let dynamic_field_type = matches!(rule, Lower::ControlType)
                        && SELECT & PROPERTY_WORDS != 0
                        && links.selected_columns::<SELECT>().is_some()
                        && theme::dynamic_text_input_type(p, &b);
                    if !computed_style
                        && style == Some(exact_core::style_ir::StylePropId::OVERFLOW_X)
                    {
                        refused_axis = Some(if closed {
                            AxisGap::Closed
                        } else {
                            AxisGap::Open
                        });
                    } else if !computed_style && (masked || controls_need_style) {
                        site(AdmissionSite::Binding(id), "style-binding.computed");
                        refused_layout += 1;
                    } else if !computed_style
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
                        mapped(
                            if matches!(rule, Lower::ControlType) {
                                format!("value.{key}")
                            } else if edge_missing {
                                "style.border-binding-unlinked".into()
                            } else if paint || rule.style().is_some() {
                                binding_gap(paint, closed).into()
                            } else {
                                "style-binding.computed".into()
                            },
                            1,
                        );
                    }
                }
            }
        }
        bindings.push(CheckedBinding {
            name: key,
            rule,
            literal: constant,
            computed: computed_style,
            refused_axis,
            themed_display,
            block_choice,
            check_press_target,
        });
    }
    if missing_typography {
        mapped("layout.typography-unlinked".into(), 1);
    }
    #[cfg(exact_native)]
    if native_required & !native_tables != 0 {
        mapped(
            "prop.native-tables-unlinked".into(),
            (native_required & !native_tables).count_ones() as usize,
        );
    }
    use exact_core::layout_seam::eligibility::{
        caption_gaps, tree_gaps, BindingUse, BoxKind, BoxStyle,
    };
    if links.layout.is_none() && needs_layout(p) {
        mapped("layout.container-unlinked".into(), 1);
    }

    if SELECT & STYLED != 0 {
        if let Some(product) = links.product.filter(|g| !g.flex || !g.grid) {
            let (flex, grid) = if SELECT & links.property_mask & LISTS != 0 {
                computed::solvers::<SELECT>(p)
            } else {
                computed::declared_solvers::<SELECT>(p)
            };
            use exact_core::layout_seam::LayoutRefusalKey::*;
            if flex && !product.flex {
                mapped(UnlinkedFlex.key().into(), 1);
            }
            if grid && !product.grid {
                mapped(UnlinkedGrid.key().into(), 1);
            }
        }
    }
    let mut boxes = Vec::with_capacity(p.nodes.len());
    let mut children = vec![0usize; p.nodes.len()];
    for (index, n) in p.nodes.iter().enumerate() {
        if SELECT & LISTS != 0 && links.property_mask & LISTS != 0 {
            let id = exact_plan::NodesId(index as u32);
            lists::inspect::<SELECT>(p, id, links, host, &mut |key, row| {
                site(row, &key);
                mapped(key, 1);
            });
        }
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
    let control_ancestors = if SELECT & BOUND_STYLE != 0 && bindings.iter().any(|b| b.computed) {
        computed::control_ancestors(p)
    } else {
        Default::default()
    };
    let mut region_span = None;
    let mut in_region = |n| {
        let span = region_span.get_or_insert_with(|| links.regions.and_then(|r| (r.interval)(p)));
        regions::in_forest(p, *span, n)
    };
    let mut horizontal_ports = None;
    let mut glyph_sites = None;
    let mut offsets = styles
        .filter(|_| SELECT & BOUND_STYLE != 0)
        .and_then(|s| Some((s.offsets?, s.parse, Default::default())));
    let filters = host == AdmissionHost::UIKit
        && rules.contains_key(&(BindingKind::Style, exact_schema::StyleId::Filter as u16));
    #[cfg(not(exact_core_no_std))]
    let android_motion = host == AdmissionHost::AndroidCanvas
        && [
            exact_schema::StyleId::Rotate,
            exact_schema::StyleId::RotateAxis,
            exact_schema::StyleId::LayoutTransition,
        ]
        .iter()
        .any(|style| rules.contains_key(&(BindingKind::Style, *style as u16)));
    for (i, n) in p.nodes.iter().enumerate() {
        if filters {
            for id in n.bindings.iter().filter(|id| {
                let b = p.binding(*id);
                b.kind == BindingKind::Style && b.id == exact_schema::StyleId::Filter as u16
            }) {
                if !is_leaf(i) || !sites::foreground_text(p, exact_plan::NodesId(i as u32)) {
                    let key = "value.style.filter";
                    site(AdmissionSite::Binding(id), key);
                    mapped(key.into(), 1);
                }
            }
        }
        if SELECT & BOUND_STYLE != 0
            && control_ancestors.contains(&(i as u32))
            && n.bindings.iter().any(|id| {
                use exact_core::style_ir::StylePropId as P;
                let b = &bindings[id.0 as usize];
                b.computed
                    && match b.rule.and_then(Lower::style) {
                        Some(P::DIRECTION) => true,
                        Some(P::APPEARANCE) => matches!(
                            catalog::name(catalog::NODES, n.node_type.into()),
                            Some("Control" | "Pressable" | "TextInput")
                        ),
                        _ => false,
                    }
            })
        {
            mapped("style-binding.control-inheritance".into(), 1);
        }
        #[cfg(exact_native)]
        if p.router.is_some()
            && n.parent.is_some_and(|id| {
                p.node(id).bindings.iter().any(|id| {
                    let b = p.binding(id);
                    b.kind == BindingKind::Prop
                        && b.id == crate::vocab::PropId::NavigationKey as u16
                })
            })
            && n.bindings.iter().any(|id| {
                let b = p.binding(id);
                b.kind == BindingKind::Prop
                    && b.id == crate::vocab::PropId::SemanticTag as u16
                    && direct(p.code(b.expr), Opcode::Str).is_none()
                    && code::closed_values(p, &b, |v| (v.as_str()? != "header").then_some(()))
                        .is_none()
            })
        {
            mapped("layout.covered-header".into(), 1);
        }
        let regional_description = SELECT & PROPERTY_WORDS != 0
            && tags::inspect(
                p,
                &n,
                links.regions.and_then(|r| r.descriptions),
                &mut in_region,
                &mut mapped,
            );
        let key = ordinal("node", catalog::NODES, n.node_type.into());
        let text = matches!(lookup(&key), Some(Lower::Node(k)) if k.is_text());
        let name = catalog::name(catalog::NODES, n.node_type.into());
        if name == Some("Video") {
            for id in n.bindings.iter() {
                let b = p.binding(id);
                if b.kind != BindingKind::Prop {
                    continue;
                }
                if b.id == crate::vocab::PropId::SemanticTag as u16
                    && direct(p.code(b.expr), Opcode::Str)
                        .is_some_and(|s| p.str(exact_plan::StrId(s)) == "audio")
                {
                    mapped("node.Audio".into(), 1);
                }
                if host != AdmissionHost::UIKit
                    && b.id == crate::vocab::PropId::Controls as u16
                    && literal_value(p, &b) != Some(exact_plan::Value::Bool(false))
                {
                    mapped("value.prop.controls".into(), 1);
                }
            }
        }
        #[cfg(exact_native)]
        if SELECT & PROPERTY_WORDS != 0 && name == Some("TextInput") {
            for id in n.bindings.iter() {
                let b = p.binding(id);
                if b.kind == BindingKind::Prop
                    && b.id == crate::vocab::PropId::Type as u16
                    && direct(p.code(b.expr), Opcode::Str).is_some_and(|s| {
                        let word = p.str(exact_plan::StrId(s));
                        !word.eq_ignore_ascii_case("password")
                            && !catalog::KEYBOARDS
                                .iter()
                                .any(|k| k.eq_ignore_ascii_case(word))
                    })
                {
                    if bindings[id.0 as usize].literal.is_some() {
                        mapped("value.prop.type".into(), 1);
                    }
                }
            }
        }
        mapped(key, 1);
        mapped("nodes.arm".into(), usize::from(n.arm.is_some()));
        if !theme::contextual(links) {
            mapped("nodes.surface".into(), usize::from(n.surface.is_some()));
        }
        if clips.is_none() && sites::needs_clips(p, &n) {
            mapped("layout.clips-unlinked".into(), 1);
        }
        // The scene clips a node on both axes or neither.
        if name == Some("ScrollView") || SELECT & LISTS != 0 && name == Some("List") {
            let [x, y] = sites::axes(clips, p, &n);
            if x != y {
                mapped("layout.overflow-axis".into(), 1);
            }
        }
        // The core sizes native buttons, progress indicators, and form control marks from
        // schema metrics (`LLP 1069.001`).
        let button = sites::button(p, &n);
        let progress = sites::progress(p, &n).is_some();
        let form_control = sites::form_control(p, &n).is_some();
        sites::timed_progress(p, &n, &mut mapped);
        let button_box = sites::button_box(p, &n);
        if name == Some("Control") && !button && !progress && !form_control && !controls() {
            mapped("layout.control-metrics".into(), 1);
        }
        let refresh_owner = is_refresh_owner(n.node_type);
        for h in n.handlers.iter().map(|id| p.handler(id)) {
            use exact_plan::EventKind;
            let handles = |event, key| h.event == event && lookup(key).is_some();
            if h.event == EventKind::Drop
                && !n.bindings.iter().map(|id| p.binding(id)).any(|b| {
                    b.kind == BindingKind::Prop
                        && catalog::name(catalog::PROPS, b.id) == Some("dropAccept")
                })
            {
                mapped("handlers.drop-target".into(), 1);
            }
            if handles(EventKind::Selectionchange, "handlers.event.selectionchange")
                && !native_tables::is_textarea(p, &n)
            {
                mapped("handlers.selectionchange-target".into(), 1);
            }
            if handles(EventKind::Submit, "handlers.event.submit")
                && name != Some("NativeView")
                && (name != Some("TextInput")
                    || n.bindings.iter().map(|id| p.binding(id)).any(|b| {
                        b.kind == BindingKind::Prop
                            && catalog::name(catalog::PROPS, b.id) == Some("semanticTag")
                            && direct(p.code(b.expr), Opcode::Str)
                                .is_none_or(|id| p.str(exact_plan::StrId(id)) == "textarea")
                    }))
            {
                mapped("handlers.submit-target".into(), 1);
            }
            if handles(EventKind::Error, "handlers.event.error") && name != Some("Image") {
                mapped("handlers.error-target".into(), 1);
            }
            if handles(EventKind::Refresh, "handlers.event.refresh") && !refresh_owner {
                mapped("handlers.refresh-target".into(), 1);
            }
        }
        if !refresh_owner && node_binds_refreshing(p, &n) {
            mapped("prop.refreshing-target".into(), 1);
        }
        let kind = BoxKind {
            plain_text: name == Some("Text")
                && n.bindings.iter().any(|id| {
                    matches!(
                        bindings[id.0 as usize].literal,
                        Some(translate::Binding::Text(_))
                    )
                }),
            text,
            button,
            button_box,
            control: name == Some("Control"),
            field: name == Some("TextInput"),
            image: name == Some("Image"),
            metadata: name == Some("Head"),
        };
        if kind.button_box && links.product.is_some_and(|g| !g.buttons) {
            mapped("layout.button-frame-unlinked".into(), 1);
        }
        let mut offset_basis = None;
        let declarations = n.bindings.iter().map(|id| {
            let checked = &bindings[id.0 as usize];
            let binding = p.binding(id);
            let value = match &checked.literal {
                Some(translate::Binding::Style(_, v) | translate::Binding::Linked(_, v)) => {
                    Some(*v)
                }
                _ => None,
            };
            BindingUse {
                name: checked.name,
                computed: matches!(
                    checked.rule,
                    Some(Lower::Style(_) | Lower::Paint(_) | Lower::PlaceholderColour)
                )
                .then_some(checked.literal.is_none()),
                computed_block_offset: SELECT & BOUND_STYLE != 0
                    && checked.computed
                    && style_selection::percent_block_offset::<SELECT>(p, &binding, styles)
                    && !offsets.as_mut().is_some_and(|(proof, parse, bases)| {
                        *offset_basis.get_or_insert_with(|| {
                            let terminal = links.style_column == Some(StyleColumn::Terminal);
                            (proof.covers)(bases, p, &n, *parse, terminal)
                        })
                    }),
                style: checked.rule.and_then(|r| r.style()).map(|p| (p, value)),
                text: matches!(checked.rule, Some(Lower::Property(support::Field::Text))),
                written: binding.written,
            }
        });
        let parent = exact_core_regions::template::layout_parent;
        let layout_parent = parent(p, &n);
        let direct_child = layout_parent.is_none_or(|id| parent(p, &p.node(id)).is_none());
        let mut box_style = BoxStyle::inspect(kind, direct_child, declarations, |key| {
            if regional_description && key == "style-binding.duplicate-computed" {
                duplicate_layout = true;
            }
            mapped(key, 1)
        });
        #[cfg(not(exact_core_no_std))]
        let mut rotation = None;
        #[cfg(not(exact_core_no_std))]
        let painted_leaf = android_motion
            && is_leaf(i)
            && matches!(name, Some("Text" | "Image" | "View" | "Pressable"));
        for id in n.bindings.iter() {
            use vocab::StyleId;
            let b = p.binding(id);
            let is_style =
                |property: StyleId| b.kind == BindingKind::Style && b.id == property as u16;
            let location = AdmissionSite::NodeBinding(exact_plan::NodesId(i as u32), id);
            let mut refuse = |at, key: String| {
                site(at, &key);
                mapped(key, 1);
            };
            #[cfg(any(not(exact_core_product), exact_button_metrics))]
            if is_style(StyleId::ControlSize)
                && native_tables::uikit_scene(host, links.style_column)
                && !sites::button_sizing(p, &n, &b)
            {
                refuse(location, "value.style.control_size".into());
            }
            if is_style(StyleId::ClipRule) && !sites::literal_clip_rule(p, &n, &b) {
                refuse(location, "value.style.clip_rule".into());
            }
            if (is_style(StyleId::FieldSizing) || is_style(StyleId::Resize))
                && bindings[id.0 as usize].rule.is_some()
                && !sites::editor_sizing(p, &n, &b)
            {
                refuse(location, format!("value.{}", bindings[id.0 as usize].name));
            }
            if bindings[id.0 as usize].check_press_target
                && (name != Some("Text") || crate::has_press_action(p, &n))
            {
                refuse(location, "value.style.press_haptic".into());
            }
            if is_style(StyleId::FlexDirection)
                && matches!(name, Some("ScrollView" | "List"))
                && sites::reverses_scroll(p, &b)
            {
                let key = exact_core::layout_seam::LayoutRefusalKey::ReverseScroll;
                refuse(location, key.key().into());
            }
            if name != Some("View") && is_style(StyleId::BackgroundImage) {
                refuse(location, "value.style.background_image".into());
            }
            #[cfg(not(exact_core_no_std))]
            if android_motion {
                if let Some(key) = presentation::android_motion_refusal(p, &b, painted_leaf) {
                    refuse(AdmissionSite::Binding(id), key.into());
                }
            }
            #[cfg(not(exact_core_no_std))]
            if let Some(check) = rotations.filter(|_| {
                uikit
                    && b.kind == BindingKind::Prop
                    && b.id == exact_schema::PropId::TransformDragFor as u16
            }) {
                let failure = match check.photo {
                    Some(photo) => photo(p, exact_plan::NodesId(i as u32)).map(|(node, angle)| {
                        (
                            AdmissionSite::NodeBinding(node, angle),
                            "value.style.rotate",
                        )
                    }),
                    None => Some((location, "style.value-unlinked")),
                };
                if let Some((at, key)) = failure {
                    refuse(at, key.into());
                }
            }
            #[cfg(not(exact_core_no_std))]
            if (apple || android_motion)
                && presentation::rotates(&b)
                && rotations.is_some_and(|check| {
                    !*rotation.get_or_insert_with(|| (check.node)(p, &n, host))
                })
            {
                refuse(location, format!("value.{}", bindings[id.0 as usize].name));
            }
            #[cfg(not(exact_core_no_std))]
            if is_style(StyleId::TransformOrigin)
                && (!apple
                    || !styles
                        .and_then(|unit| unit.paint?.scale_origin)
                        .is_some_and(|check| check(p, &n, &b)))
            {
                refuse(location, "value.style.transform_origin".into());
            }
            // A container declaration needs inherited invalidation on all its symbol descendants.
            if name != Some("Image")
                && (is_style(StyleId::SymbolRendering) || is_style(StyleId::SymbolPalette))
            {
                refuse(location, format!("value.{}", bindings[id.0 as usize].name));
            }
            // Several nodes can share a binding. Report its missing link once.
            if let Some(gap) = bindings[id.0 as usize].refused_axis.take() {
                if controls() {
                    site(AdmissionSite::Binding(id), "style-binding.computed");
                    refused_layout += 1;
                } else {
                    let key = match gap {
                        AxisGap::MissingStyles => "style.unlinked",
                        AxisGap::Open => binding_gap(false, false),
                        AxisGap::Closed => binding_gap(false, true),
                    };
                    site(AdmissionSite::Binding(id), key);
                    mapped(key.into(), 1);
                }
            }
            if SELECT & BOUND_STYLE != 0
                && bindings[id.0 as usize].computed
                && is_style(StyleId::OverflowX)
            {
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
                    site(location, "style-binding.computed");
                    refused_layout += 1;
                }
            }
            if const { SELECT & support::PLAIN_TEXT_NONE != 0 }
                && bindings[id.0 as usize].rule.is_some()
                && plain_text_style(p, &n, &b) == Some(false)
                && !(native_tables::uikit_scene(host, links.style_column)
                    && selectable_group(p, exact_plan::NodesId(i as u32), &b))
                && !(host == AdmissionHost::AppKit && style_selection::outline_none(p, &b))
                && !((host == AdmissionHost::AppKit
                    || native_tables::uikit_scene(host, links.style_column))
                    && selection_binding(p, &b)
                    && selectable_text::<SELECT>(p, exact_plan::NodesId(i as u32))
                    && is_leaf(i)
                    && sites::native_paragraph(p, exact_plan::NodesId(i as u32), &mut glyph_sites))
            {
                let key = format!("value.{}", bindings[id.0 as usize].name);
                site(location, &key);
                mapped(key, 1);
            }
            let CheckedBinding {
                computed,
                themed_display,
                block_choice,
                ..
            } = bindings[id.0 as usize];
            if SELECT & BOUND_STYLE != 0 && computed && b.kind == BindingKind::Style {
                let grid = b.id == StyleId::GridTemplateColumns as u16;
                let display = b.id == StyleId::Display as u16;
                // The block reader checks its own narrower set of root guards and theme names.
                if display
                    && block_choice.is_none()
                    && ((themed_display && in_region(n))
                        || !display_scope.is_some_and(|check| check(&mut scope, &n, &b)))
                {
                    site(location, "style-binding.computed");
                    refused_layout += 1;
                }
                if (grid || display)
                    && n.bindings.iter().any(|other| {
                        let row = p.binding(other);
                        other != id && row.kind == b.kind && row.id == b.id
                    })
                {
                    site(location, "style-binding.duplicate-computed");
                    duplicate_layout = true;
                }
                if grid {
                    // A wire binding may be shared by nodes in different arms.
                    scan.walk(p.code(b.expr), |step| {
                        if step.op == Opcode::LoadSlot {
                            let owner = p.slot(SlotsId(step.operand as u32)).owner;
                            if owner.is_some_and(|id| {
                                !grid_guard.is_some_and(|check| check(p, n.arm, id))
                            }) {
                                site(location, "style-binding.computed");
                                refused_layout += 1;
                            }
                        }
                    });
                }
            }
            if let Some(translate::Binding::Paint(paint::PaintField::Border(side), is_current)) =
                bindings[id.0 as usize].literal
            {
                if is_current {
                    box_style.fixed_border_colours &= !(1 << side);
                } else {
                    box_style.fixed_border_colours |= 1 << side;
                }
            } else if SELECT & BOUND_STYLE != 0
                && computed
                && b.kind == BindingKind::Style
                && styles.is_some_and(|unit| {
                    StyleId::from_bit(u32::from(b.id))
                        .and_then(|sid| paint::field(sid.name()))
                        .is_some_and(|f| {
                            if let paint::PaintField::Border(side) = f {
                                let all_explicit = code::guarded_values::<SELECT>(p, &b, |v| {
                                    matches!(
                                        (unit.parse)(p, &b, &v),
                                        Some(Declaration::Paint(op))
                                            if !matches!(op.value, paint::PaintValue::Current)
                                    )
                                    .then_some(())
                                })
                                .is_some();
                                if all_explicit {
                                    box_style.fixed_border_colours |= 1 << side;
                                }
                                all_explicit
                            } else {
                                false
                            }
                        })
                })
            {
            }
            if SELECT & links.property_mask & HIDDEN_TEXT != 0 && visibility::declaration(&b) {
                if !visibility::hidden_label(p, &n) || !is_leaf(i) {
                    let key = format!("value.{}", support::VISIBILITY_KEY);
                    site(location, &key);
                    mapped(key, 1);
                }
            }
        }
        boxes.push(box_style);
    }
    let layout_parent = |i: usize| {
        let n = p.node(exact_plan::NodesId(i as u32));
        exact_core_regions::template::layout_parent(p, &n).map(|id| id.0 as usize)
    };
    let zero_minima = style_selection::positioned_gaps::<SELECT>(
        p,
        links,
        &boxes,
        &children,
        layout_parent,
        |key| mapped(key.into(), 1),
    );
    if missing_stacking {
        mapped(style_selection::paint_order_key::<SELECT>(links).into(), 1);
    }
    // Keep the ordinary refusal separate so products without the caption check
    // share the existing row lookup and link none of the alignment proof.
    if SELECT & CENTERED_CAPTION == 0 {
        caption_gaps(&boxes, layout_parent, |_, _| {
            mapped("layout.button-text-direction".into(), 1)
        });
    }
    style_selection::solver_gaps(p, styles, &boxes, layout_parent, |key| {
        mapped(key.into(), 1)
    });
    tree_gaps(
        &boxes,
        |i| {
            p.node(exact_plan::NodesId(i as u32))
                .parent
                .map(|n| n.0 as usize)
        },
        p.regions
            .iter()
            .filter_map(|r| r.parent.map(|n| n.0 as usize)),
        cfg!(not(any(target_os = "ios", exact_no_scene_colours)))
            && links.style_column != Some(StyleColumn::Ios)
            && links.property_mask & LITERAL_COLOURS == 0,
        |key| mapped(key.into(), 1),
    );
    for (key, &n) in &a.used {
        if (duplicate_layout && key == "style-binding.duplicate-computed")
            || (host == AdmissionHost::AppKit
                && key == "command.stopPropagation"
                && code::non_key_stop(p))
            || !links.supports::<DATA, SELECT>(key, &lookup, p.router.is_some(), controls())
        {
            a.missing.insert(key.clone(), n);
        }
    }
    if let Some(check) = block_guard.filter(|_| has_block) {
        let choice = |id: exact_plan::BindingsId| bindings[id.0 as usize].block_choice;
        check(p, &choice, links.style_column, &mut |id| {
            site(AdmissionSite::Binding(id), "style-binding.computed");
            refused_layout += 1;
        });
    }
    // Count unproved bindings and panels even when host controls supply the style rows.
    if refused_layout != 0 {
        a.count("style-binding.computed".into(), refused_layout, false);
    }
    // Mount selects windows from SELECT even when a controls host masks them.
    if const { SELECT & WINDOWS != 0 && SELECT & COMPONENTS != 0 } && !p.component_slots.is_empty()
    {
        let mut filled = alloc::collections::BTreeSet::new();
        let windows = lists::window_arms(p, theme::contextual(links), &mut filled);
        for slot in p.component_slots.iter() {
            let Some(list) = slot
                .arm
                .and_then(|a| windows.get(a.0 as usize).copied().flatten())
            else {
                continue;
            };
            if filled.contains(&slot.def) {
                site(AdmissionSite::Node(list), "list.window-slot");
                a.count("list.window-slot".into(), 1, false);
            }
        }
    }
    // Only unproved children count as missing. The generator also needs the proved uses.
    if zero_minima != 0 {
        a.count(POSITIONED_VIEWPORT_GEOMETRY.into(), zero_minima, true);
    }
    if SELECT & CENTERED_CAPTION != 0 {
        caption_gaps(&boxes, layout_parent, |button, text| {
            let centered = links.property_mask & CENTERED_CAPTION != 0
                && boxes[button].button
                && fixed_children(button, 1)
                && is_leaf(text)
                && style_selection::centered_caption(p, button, text, |id| {
                    bindings[id.0 as usize].literal.as_ref()
                });
            a.count("layout.button-text-direction".into(), 1, centered);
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
        native.admit(
            p,
            native_tables::uikit_scene(host, links.style_column),
            &mut a,
        );
    }
    #[cfg(not(any(exact_native, exact_core_no_std)))]
    if a.used.contains_key("prop.navigationDetent") || a.used.contains_key("prop.navigationGrabber")
    {
        for node in p.nodes.iter() {
            for b in node
                .bindings
                .iter()
                .map(|id| p.binding(id))
                .filter(|b| b.kind == BindingKind::Prop)
            {
                native_tables::check_sheet(p, &node, &b, host == AdmissionHost::UIKit, &mut a);
            }
        }
    }
    if DATA
        && !p.fetches.is_empty()
        && needs_failure_records(&a.used)
        && links.fetches.is_some_and(|fetch| fetch.failure.is_none())
    {
        a.count("fetches.failure-unlinked".into(), 1, false);
    }
    if (SELECT & STATEFUL == 0 || links.product.is_some())
        && needs_session(p, &a.used, links.opcodes)
    {
        if SELECT & STATEFUL == 0 {
            a.count("evaluator.unlinked".into(), 1, false);
        } else if links.product.is_some() && a.missing.is_empty() {
            p.each_code(&mut |row| {
                if row.len != 0 && (links.body)(p.code(row)).is_err() {
                    a.count("evaluator.body-unlinked".into(), 1, false);
                }
            });
        }
    }
    Ok(state::delivered::admitted::<SELECT>(p, &links, a))
}
