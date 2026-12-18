use crate::dynamic;
use exact_core_plan::{
    tabs, Links, SourceLinks, StyleColumn, FULL_THEME, IMAGES, IMAGE_ERRORS, SOURCES, TABS,
};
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
        property_mask: (base.property_mask & !TABS) | tabs(plan) | IMAGES | IMAGE_ERRORS,
        ..base
    }
}

#[cfg(test)]
#[path = "development_tests.rs"]
mod tests;
