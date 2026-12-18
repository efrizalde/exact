use crate::dynamic;
use exact_core_plan::{tabs, Links, SourceLinks, StyleColumn, FULL_THEME, IMAGES, SOURCES, TABS};
use exact_plan::Plan;

pub(super) const DATA: SourceLinks = SOURCES
    .with_members()
    .with_pages()
    .with_viewport()
    .with_geometry()
    .with_host_facts()
    .with_page();

pub(super) fn layout_readers(selectors: &mut String, admission: &exact_core_plan::Admission) {
    if admission.used.contains_key("resource.exactViewport") {
        selectors.push_str(".with_viewport()");
    }
    if admission.used.contains_key("resource.exactGeometry")
        || admission.used.contains_key("resource.exactNativeChain")
    {
        selectors.push_str(".with_geometry()");
    }
}

pub(super) const fn dynamic_theme(
    mut theme: exact_core_plan::ThemeLink,
) -> exact_core_plan::ThemeLink {
    theme.batch = Some(crate::style::theme_batch::run);
    theme
}

/// Use the same links for preview admission and session startup (LLP 1258.003).
pub fn development(plan: &Plan, column: StyleColumn, accounts: bool) -> Links {
    static ACCOUNT_SOURCES: SourceLinks = DATA.with_accounts();
    let base = dynamic(column);
    Links {
        data: if accounts {
            Some(&ACCOUNT_SOURCES)
        } else {
            base.data
        },
        theme: Some(dynamic_theme(FULL_THEME)),
        property_mask: (base.property_mask & !TABS) | tabs(plan) | IMAGES,
        ..base
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::{theme_batch, THEME_BUILDS};
    use exact_core::layout_seam::Constraints;
    use exact_kernel_style::style::theme;

    fn plan(ink: &str) -> Plan {
        let source = r##"theme
  brand="#124578"
component App:
  state selected = false
  view:
    column background-color="brand" align-items="center":
      text "A" color=(selected ? "brand" : "#333333")
      text "B" color=(selected ? "#555555" : "brand")
"##;
        contract::compile(&source.replace("#124578", ink)).unwrap()
    }

    #[test]
    fn admission_builds_the_theme_once_and_releases_it_between_plans() {
        for (ink, packed) in [("#124578", 0x124578ff), ("#924701", 0x924701ff)] {
            let p = plan(ink);
            for links in [
                dynamic(StyleColumn::Ios),
                development(&p, StyleColumn::Ios, false),
            ] {
                THEME_BUILDS.set(0);
                let admitted =
                    exact_core_plan::Admitted::<true, { u32::MAX }>::new(&p, links).unwrap();
                assert_eq!(THEME_BUILDS.get(), 1);
                assert!(!theme::bound());
                THEME_BUILDS.set(0);
                let session = admitted
                    .boot(1, Constraints::new(320 * 64, 640 * 64), "/", 0.)
                    .unwrap();
                let scene = session.reader();
                assert_eq!(scene.node_at(2).unwrap().layout.unwrap().color, packed);
                assert_eq!(THEME_BUILDS.get(), 1);
                assert!(!theme::bound());
            }
        }
        let plain =
            contract::compile("component App\n  view\n    text \"A\" color=\"#111111\"\n").unwrap();
        THEME_BUILDS.set(0);
        dynamic(StyleColumn::Ios).admit(&plain).unwrap();
        assert_eq!(THEME_BUILDS.get(), 0);
    }

    #[test]
    fn nested_parses_see_their_own_colours_and_restore_the_enclosing_table() {
        let (a, b) = (plan("#112233"), plan("#334455"));
        let read = |p: &Plan| {
            let _scope = theme_batch::bind(p);
            theme::declared("brand").unwrap()
        };
        let _outer = theme::declarations([("brand", "#778899", false)]);
        THEME_BUILDS.set(0);
        theme_batch::run(&a, &mut || {
            assert_eq!(&*read(&a), "#112233ff");
            assert_eq!(&*read(&b), "#334455ff");
            theme_batch::run(&b, &mut || assert_eq!(&*read(&b), "#334455ff"));
            assert_eq!(&*read(&a), "#112233ff");
            assert_eq!(&*theme::declared("brand").unwrap(), "#778899");
        });
        assert_eq!(THEME_BUILDS.get(), 3);
        assert_eq!(&*read(&a), "#112233ff");
        assert_eq!(THEME_BUILDS.get(), 4);
    }
}
