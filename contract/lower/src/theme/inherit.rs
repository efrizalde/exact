//! Omit compatible direct reads before control admission and plan bindings.
use super::*;

// Candidate binding visits each resolved declaration once. A literal read
// makes at most D dial-name comparisons for D inherited dials.
// without_inherited makes at most 2 × A × D dial-name comparisons across A
// input attributes. With zero dials it skips its own attribute walk. Class
// filtering, binding and omission capture still visit their attributes.
pub(super) fn dials(entries: &[ThemeEntry]) -> Vec<(String, forma::Kind)> {
    entries
        .iter()
        .filter(|entry| {
            #[cfg(test)]
            tests::record(|work| work.binding_visits += 1);
            entry.inherited
        })
        .map(|entry| (entry.name.clone(), entry.kind))
        .collect()
}

fn dial_kind(name: &str, dials: &[(String, forma::Kind)]) -> Option<forma::Kind> {
    for (candidate, kind) in dials {
        #[cfg(test)]
        tests::record(|work| work.comparisons += 1);
        if candidate == name {
            return Some(*kind);
        }
    }
    None
}

pub(super) fn unsaid(
    dials: &[(String, forma::Kind)],
    attr: &Attr,
    #[cfg(test)] entries: &[ThemeEntry],
) -> bool {
    #[cfg(test)]
    if tests::seeded(tests::Seed::Unsaid) {
        return tests::legacy(entries, attr);
    }
    let Expr::Str(name, _) = &attr.value else {
        return false;
    };
    let kind = dial_kind(name, dials);
    #[cfg(test)]
    tests::record(|work| {
        if kind.is_some() {
            work.hits += 1;
        } else {
            work.misses += 1;
        }
    });
    kind.is_some_and(|kind| unsaid_kind(kind, attr))
}

pub(crate) fn unsaid_kind(kind: forma::Kind, attr: &Attr) -> bool {
    let Some(kind) = kernel_kind(kind) else {
        return false;
    };
    let rows = crate::tags::rows(attr);
    !rows.is_empty()
        && rows
            .iter()
            .all(|row| exact_kernel_style::style::theme::admits(kind, *row))
}

impl Lowerer<'_> {
    pub(crate) fn inherited_attr(&self, attr: &Attr) -> bool {
        #[cfg(test)]
        {
            if tests::seeded(tests::Seed::InheritedAttr) {
                return tests::legacy(&self.theme, attr);
            }
            if tests::seeded(tests::Seed::Rebuild) {
                return unsaid(&dials(&self.theme), attr, &self.theme);
            }
        }
        unsaid(
            &self.inherited_dials,
            attr,
            #[cfg(test)]
            &self.theme,
        )
    }
    pub(crate) fn without_inherited(&self, attrs: &[Attr]) -> Option<Vec<Attr>> {
        #[cfg(test)]
        if tests::seeded(tests::Seed::WithoutInherited) {
            let inherited = |a: &Attr| tests::legacy(&self.theme, a);
            return attrs
                .iter()
                .any(inherited)
                .then(|| attrs.iter().filter(|a| !inherited(a)).cloned().collect());
        }
        (!self.inherited_dials.is_empty() && attrs.iter().any(|a| self.inherited_attr(a))).then(
            || {
                attrs
                    .iter()
                    .filter(|a| !self.inherited_attr(a))
                    .cloned()
                    .collect()
            },
        )
    }
    pub(crate) fn partition_inherited(
        &self,
        attrs: &[Attr],
        keep_omitted: bool,
    ) -> (Vec<Attr>, Vec<Attr>) {
        if self.inherited_dials.is_empty() {
            return (attrs.to_vec(), Vec::new());
        }
        let mut kept = Vec::with_capacity(attrs.len());
        let mut omitted = Vec::new();
        for a in attrs {
            if self.inherited_attr(a) {
                if keep_omitted {
                    omitted.push(a.clone());
                }
            } else {
                kept.push(a.clone());
            }
        }
        (kept, omitted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, time::Instant};

    #[derive(Clone, Copy, Debug, PartialEq)]
    pub(super) enum Seed {
        InheritedAttr,
        Unsaid,
        WithoutInherited,
        Rebuild,
    }

    #[derive(Clone, Copy, Debug, Default)]
    pub(super) struct Work {
        pub(super) binding_visits: usize,
        pub(super) comparisons: usize,
        pub(super) hits: usize,
        pub(super) misses: usize,
        legacy_visits: usize,
    }

    thread_local! {
        // Scoped to one compile on the test thread.
        static TRIAL: Cell<Option<(Option<Seed>, Work)>> = const { Cell::new(None) };
    }

    pub(super) fn record(update: impl FnOnce(&mut Work)) {
        if let Some((seed, mut work)) = TRIAL.get() {
            update(&mut work);
            TRIAL.set(Some((seed, work)));
        }
    }

    pub(super) fn seeded(seed: Seed) -> bool {
        TRIAL.get().is_some_and(|(active, _)| active == Some(seed))
    }

    pub(super) fn legacy(entries: &[ThemeEntry], attr: &Attr) -> bool {
        let Expr::Str(name, _) = &attr.value else {
            return false;
        };
        entries
            .iter()
            .find(|entry| {
                record(|work| {
                    work.legacy_visits += 1;
                    work.comparisons += usize::from(entry.inherited);
                });
                entry.inherited && entry.name == *name
            })
            .is_some_and(|entry| unsaid_kind(entry.kind, attr))
    }

    fn accept(work: Work, size: usize, inherited: bool, mapped: bool) -> Result<(), String> {
        let binding_limit = size + usize::from(inherited);
        // Each pair has two style attributes. Filtering reads each at most
        // twice, with later binding only for the retained miss. Mapped
        // lowering reads both once more for the omission map.
        let comparisons_limit = (4 + 2 * usize::from(mapped)) * size * usize::from(inherited);
        let min_hits = size * usize::from(inherited);
        let misses_limit = (2 + usize::from(mapped) * (2 - usize::from(inherited))) * size;
        if work.legacy_visits != 0
            || work.binding_visits != binding_limit
            || work.comparisons > comparisons_limit
            || work.hits < min_hits
            || !(size..=misses_limit).contains(&work.misses)
        {
            return Err(format!(
                "{work:?}; legacy limit 0, binding limit {binding_limit}, comparison limit {comparisons_limit}, at least {min_hits} hits and {size}–{misses_limit} misses"
            ));
        }
        Ok(())
    }

    #[test]
    fn inherited_name_lookup_ignores_authored_declarations() {
        for size in [8, 64] {
            for inherited in [false, true] {
                let mut design = String::from("forma cost\n");
                if inherited {
                    design += "\ndials\n  dial: color = inherit\n";
                }
                design += "\ntheme\n";
                if inherited {
                    design += "  tint = dial\n";
                }
                for n in 0..size {
                    design += &format!("  authored{n} = #123456\n");
                }
                let word = if inherited { "tint" } else { "#123456" };
                let mut source = String::from("component App\n  view\n    column\n");
                for _ in 0..size {
                    source += &format!(
                        "      text \"a\" color=\"{word}\"\n      text \"b\" color=\"#123456\"\n"
                    );
                }
                let mut file = contract_syntax::parse(&source).unwrap();
                file.design = Some(contract_syntax::DesignSource {
                    path: "app.forma".into(),
                    home: "app.forma".into(),
                    text: design,
                    source_id: 1,
                    bindable: false,
                    package: None,
                    root: None,
                });
                let plan = check(&file, size, inherited, false);
                assert_eq!(check(&file, size, inherited, true), plan);
            }
        }
    }

    fn check(file: &File, size: usize, inherited: bool, mapped: bool) -> Vec<u8> {
        let checked = contract_types::check_all(file, mapped, crate::tags::style, None).unwrap();
        let analysis = contract_analyze::check(&checked).unwrap();
        let mut plan_bytes = Vec::new();
        for seed in [
            None,
            Some(Seed::InheritedAttr),
            Some(Seed::Unsaid),
            Some(Seed::WithoutInherited),
            Some(Seed::Rebuild),
        ] {
            TRIAL.set(Some((seed, Work::default())));
            let start = Instant::now();
            let (plan, _) =
                crate::lower_all(&checked, &analysis, None, mapped, crate::Profile::Web, None)
                    .unwrap();
            let elapsed = start.elapsed();
            let (_, work) = TRIAL.take().unwrap();
            assert_eq!(plan.nodes.len(), 1 + 2 * size);
            let result = accept(work, size, inherited, mapped);
            println!(
                "size={size} inherited={inherited} mapped={mapped} seed={seed:?} {work:?} ns={}",
                elapsed.as_nanos()
            );
            match seed {
                None => {
                    result.unwrap();
                    plan_bytes = plan.encode();
                }
                Some(seed) => {
                    assert_eq!(plan.encode(), plan_bytes, "seed changes the lowered plan");
                    if seed == Seed::Rebuild {
                        assert!(work.binding_visits > size + usize::from(inherited));
                    } else {
                        assert!(work.legacy_visits > 0);
                    }
                    println!("seed {seed:?} refused: {}", result.unwrap_err());
                }
            }
        }
        plan_bytes
    }

    const STARTER_DESIGN: &str = "\
forma starter

dials
  accent: color = inherit
  roundness: length = inherit

theme
  control.accent = accent
  control.radius = roundness
";

    fn lower_with_starter(source: &str, mapped: bool) -> (exact_plan::Plan, Option<crate::Sites>) {
        let mut file = contract_syntax::parse(source).unwrap();
        file.design = Some(contract_syntax::DesignSource {
            path: "app.forma".into(),
            home: "app.forma".into(),
            text: STARTER_DESIGN.into(),
            source_id: 1,
            bindable: false,
            package: None,
            root: None,
        });
        let checked = contract_types::check_all(&file, mapped, crate::tags::style, None).unwrap();
        let analysis = contract_analyze::check(&checked).unwrap();
        crate::lower_all(&checked, &analysis, None, mapped, crate::Profile::Web, None).unwrap()
    }

    fn const_str(plan: &exact_plan::Plan, code: exact_plan::Code) -> Option<&str> {
        let (bytes, _) = plan.read_code(plan.code(code));
        if bytes.len() == 6
            && bytes[0] == exact_plan::Opcode::Str as u8
            && bytes[5] == exact_plan::Opcode::Return as u8
        {
            Some(plan.str(exact_plan::StrId(u32::from_le_bytes(
                bytes[1..5].try_into().ok()?,
            ))))
        } else {
            None
        }
    }

    fn node_by_test_id(plan: &exact_plan::Plan, id: &str) -> usize {
        plan.nodes
            .iter()
            .position(|node| {
                node.bindings.iter().any(|bid| {
                    let row = plan.bindings.get(bid.0 as usize).unwrap();
                    row.kind == exact_plan::BindingKind::Prop
                        && row.id == exact_kernel_style::PropId::TestId as u16
                        && const_str(plan, row.expr) == Some(id)
                })
            })
            .unwrap_or_else(|| panic!("missing node with testId={id:?}"))
    }

    fn has_style(plan: &exact_plan::Plan, node: usize, style: exact_kernel_style::StyleId) -> bool {
        plan.nodes.get(node).unwrap().bindings.iter().any(|bid| {
            let row = plan.bindings.get(bid.0 as usize).unwrap();
            row.kind == exact_plan::BindingKind::Style && row.id == style as u16
        })
    }

    fn has_prop(plan: &exact_plan::Plan, node: usize, prop: exact_kernel_style::PropId) -> bool {
        plan.nodes.get(node).unwrap().bindings.iter().any(|bid| {
            let row = plan.bindings.get(bid.0 as usize).unwrap();
            row.kind == exact_plan::BindingKind::Prop && row.id == prop as u16
        })
    }

    #[test]
    fn conditional_class_omits_inherited_forma_dials() {
        let source = "\
style Primary
  color=\"control.accent\"
  border-radius=\"control.radius\"
style Plain
  padding=8
style Tinted
  color=\"#123456\"
style Spaced
  margin-top=8
component App
  state active = false
  action go
    active = !active
  view
    column
      column testId=\"omit\" class=(active ? Primary : Plain)
        text \"Hello\"
      column testId=\"mixed\" class=(active ? Primary : Tinted)
        text \"Hello\"
      button testId=\"btn\" press=go buttonStyle=\"filled\" class=(active ? Primary : Spaced)
        text \"Save\"
      text testId=\"static\" class=Primary \"Static\"
";
        let (plan, sites) = lower_with_starter(source, true);
        let sites = sites.unwrap();
        let omit = node_by_test_id(&plan, "omit");
        assert!(!has_style(
            &plan,
            omit,
            exact_kernel_style::StyleId::TextColor
        ));
        assert!(!has_style(
            &plan,
            omit,
            exact_kernel_style::StyleId::BorderRadiusTopLeft
        ));

        let mixed = node_by_test_id(&plan, "mixed");
        assert!(has_style(
            &plan,
            mixed,
            exact_kernel_style::StyleId::TextColor
        ));
        let key = ((mixed as u64) << 32) | exact_kernel_style::StyleId::TextColor as u64;
        let selection = sites.selections.iter().find(|s| s.key == key).unwrap();
        assert_eq!(selection.candidates.len(), 1);

        let btn = node_by_test_id(&plan, "btn");
        assert_eq!(
            plan.nodes.get(btn).unwrap().node_type,
            exact_kernel_style::NodeType::Control as u8
        );
        assert!(sites.nodes[btn].button.as_ref().unwrap().native);

        // Static class omission provenance remains recorded.
        let static_node = node_by_test_id(&plan, "static");
        assert!(sites.nodes[static_node]
            .omitted
            .iter()
            .any(
                |(row, _, name)| *row == exact_kernel_style::StyleId::TextColor
                    && name == "control.accent"
            ));
    }

    #[test]
    fn admission_popover_and_grouped_cells_omit_inherited_forma_dials() {
        let source = "\
style InheritedCard
  background-color=\"control.accent\"
  border-radius=\"control.radius\"
style SolidCard
  background-color=\"#ffffff\"
style PlainStyle
  margin-top=4
component App
  state active = false
  action go
    active = !active
  view
    column
      column testId=\"rg-inline\" role=\"radiogroup\"
        button role=\"radio\" press=go border-radius=\"control.radius\"
          text \"A\"
      column testId=\"rg-class\" role=\"radiogroup\"
        button role=\"radio\" press=go class=(active ? InheritedCard : PlainStyle)
          text \"A\"
      column testId=\"rg-authored\" role=\"radiogroup\"
        button role=\"radio\" press=go border-radius=8
          text \"A\"
      button testId=\"btn-img\" press=go buttonStyle=\"filled\" aria-label=\"Add\"
        image \"symbol:add\" color=\"control.accent\"
      button testId=\"btn-txt\" press=go buttonStyle=\"filled\"
        text \"Start\" background-color=\"control.accent\"
      button testId=\"btn-migrate\" press=go
        text \"Start\" color=\"control.accent\"
      button testId=\"btn-class\" press=go buttonStyle=\"filled\"
        text \"Start\" class=InheritedCard
      column testId=\"pop-class\" id=\"p1\" popover=\"auto\" class=InheritedCard
        text \"Hi\"
      column testId=\"pop-inline\" id=\"p2\" popover=\"auto\" background-color=\"control.accent\"
        text \"Hi\"
      column testId=\"pop-cond\" id=\"p3\" popover=\"auto\" class=(active ? InheritedCard : SolidCard)
        text \"Hi\"
      column testId=\"pop-solid\" id=\"p4\" popover=\"auto\" class=SolidCard
        text \"Hi\"
      list listStyle=\"inset-grouped\"
        section
          row testId=\"row-inline\" border-radius=\"control.radius\"
            column testId=\"cell-inline\" background-color=\"control.accent\"
              text \"Title\"
              text \"Sub\"
          row testId=\"row-class\" class=InheritedCard
            column testId=\"cell-class\" class=InheritedCard
              text \"Title\"
              text \"Sub\"
          row testId=\"row-solid\"
            column testId=\"cell-solid\" background-color=\"#ffffff\"
              text \"Title\"
              text \"Sub\"
";
        let (plan, sites) = lower_with_starter(source, true);
        let sites = sites.unwrap();

        // 1. Radio groups stay native when radios only set inherited dials.
        assert!(!has_style(
            &plan,
            node_by_test_id(&plan, "rg-inline"),
            exact_kernel_style::StyleId::Appearance
        ));
        assert!(!has_style(
            &plan,
            node_by_test_id(&plan, "rg-class"),
            exact_kernel_style::StyleId::Appearance
        ));
        assert!(has_style(
            &plan,
            node_by_test_id(&plan, "rg-authored"),
            exact_kernel_style::StyleId::Appearance
        ));

        // 2. Native buttons admit faces with inherited dials without marking migrate.
        for id in ["btn-img", "btn-txt", "btn-migrate", "btn-class"] {
            let idx = node_by_test_id(&plan, id);
            assert_eq!(
                plan.nodes.get(idx).unwrap().node_type,
                exact_kernel_style::NodeType::Control as u8,
                "{id}"
            );
            let btn = sites.nodes[idx].button.as_ref().unwrap();
            assert!(btn.native, "{id}");
            assert!(!btn.migrate, "{id}");
        }

        // 3. Popovers keep defaultSurface when their class only writes an inherited dial.
        for id in ["pop-class", "pop-inline", "pop-cond"] {
            assert!(
                has_prop(
                    &plan,
                    node_by_test_id(&plan, id),
                    exact_kernel_style::PropId::DefaultSurface
                ),
                "{id}"
            );
        }
        assert!(!has_prop(
            &plan,
            node_by_test_id(&plan, "pop-solid"),
            exact_kernel_style::PropId::DefaultSurface
        ));

        // 4. Grouped rows and subtitle cells keep block padding when box rows are inherited dials.
        for id in ["row-inline", "row-class", "cell-inline", "cell-class"] {
            let idx = node_by_test_id(&plan, id);
            assert!(
                has_style(&plan, idx, exact_kernel_style::StyleId::PaddingTop),
                "{id}"
            );
            assert!(
                has_style(&plan, idx, exact_kernel_style::StyleId::PaddingBottom),
                "{id}"
            );
        }
        for id in ["row-solid", "cell-solid"] {
            let solid = node_by_test_id(&plan, id);
            assert!(
                !has_style(&plan, solid, exact_kernel_style::StyleId::PaddingTop),
                "{id}"
            );
            assert!(
                !has_style(&plan, solid, exact_kernel_style::StyleId::PaddingBottom),
                "{id}"
            );
        }
    }
}
