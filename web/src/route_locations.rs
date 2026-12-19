//! Location-table builders and cached checked-route lookups for static web publication.
use crate::plan::Plan;

pub(crate) struct LocationParams<'a> {
    rows: Vec<Vec<exact_location::Param<'a>>>,
    tabs: Vec<&'a str>,
}

pub(crate) fn location_params(plan: &exact_plan::Plan) -> LocationParams<'_> {
    use exact_location::{Kind, Param};
    let mut tabs = Vec::new();
    let rows = plan
        .routes
        .iter()
        .map(|r| {
            let pattern = plan.str(r.pattern);
            if r.tab && !r.notfound && !pattern.contains(':') {
                tabs.push(plan.str(r.name));
            }
            pattern
                .split('/')
                .filter_map(|s| s.strip_prefix(':').map(|n| (n, true)))
                .chain(plan.query_params.iter().map(|q| (plan.str(q.name), false)))
                .map(|(name, required)| Param {
                    name,
                    kind: Kind::Text,
                    required,
                })
                .collect()
        })
        .collect();
    LocationParams { rows, tabs }
}

pub(super) fn ancestor_tab<'a>(
    tabs: &[&'a str],
    mut parent: Option<u32>,
    count: usize,
    row: impl Fn(u32) -> Option<(&'a str, Option<u32>)>,
) -> Option<&'a str> {
    for _ in 0..count {
        let (name, next) = row(parent?)?;
        if tabs.contains(&name) {
            return Some(name);
        }
        parent = next;
    }
    None
}

const MAIN_ONLY: &[exact_location::Place<'static>] = &[exact_location::Place::Main];
const MAIN_AND_CONTEXT: &[exact_location::Place<'static>] =
    &[exact_location::Place::Main, exact_location::Place::Context];

pub(crate) fn location_rows<'a>(
    plan: &'a exact_plan::Plan,
    params: &'a LocationParams<'a>,
) -> Vec<exact_location::Route<'a>> {
    use exact_location::{Presentation, Route};
    let tabs = &params.tabs;

    plan.routes
        .iter()
        .zip(&params.rows)
        .filter(|(r, _)| !r.notfound)
        .map(|(r, params)| {
            let name = plan.str(r.name);
            let contexts = if !r.tab && tabs.len() >= 2 {
                tabs.as_slice()
            } else {
                &[]
            };
            Route {
                name,
                pattern: plan.str(r.pattern),
                params,
                places: if r.tab { MAIN_AND_CONTEXT } else { MAIN_ONLY },
                contexts,
                default_context: if contexts.is_empty() {
                    None
                } else {
                    ancestor_tab(tabs, r.parent.map(|p| p.0), plan.routes.len(), |idx| {
                        let row = plan.routes.get(idx as usize)?;
                        Some((plan.str(row.name), row.parent.map(|p| p.0)))
                    })
                },
                outlets: &[],
                parent: r.parent.map(|p| plan.str(plan.routes[p.0 as usize].name)),
                presentation: Presentation::Column,
            }
        })
        .collect()
}

fn check_locations<'a>(
    rows: &'a [exact_location::Route<'a>],
    _plan: &Plan,
) -> Result<exact_location::Routes<'a>, String> {
    #[cfg(test)]
    {
        let count = &_plan.facts.publication_work.location_checks;
        count.set(count.get() + 1);
    }
    if _plan.facts.route_options.reserve_literals {
        return exact_location::Routes::with_reserved_literals(rows).map_err(|e| e.to_string());
    }
    let domains = _plan
        .routes
        .iter()
        .filter(|r| !r.notfound)
        .zip(rows)
        .filter_map(|(r, row)| {
            Some((
                row.name,
                exact_location::StaticPages::new(_plan.route_static_pages(r)?),
            ))
        });
    #[cfg(all(test, debug_assertions))]
    let table = if _plan.facts.publication_work.routing.is_some() {
        exact_location::Routes::observed_with_static_pages(rows, domains)
    } else {
        exact_location::Routes::with_static_pages(rows, domains)
    };
    #[cfg(not(all(test, debug_assertions)))]
    let table = exact_location::Routes::with_static_pages(rows, domains);
    let table = table.map_err(|e| e.to_string())?;
    #[cfg(all(test, debug_assertions))]
    {
        let count = &_plan.facts.publication_work.location_validation_visits;
        count.set(count.get() + table.path_visits().0);
    }
    Ok(table)
}

pub(crate) struct CheckedLocations<'a> {
    rows: &'a [exact_location::Route<'a>],
    checked: std::cell::OnceCell<Result<exact_location::Routes<'a>, String>>,
}

impl<'a> CheckedLocations<'a> {
    pub(crate) fn new(rows: &'a [exact_location::Route<'a>]) -> Self {
        Self {
            rows,
            checked: Default::default(),
        }
    }
}

pub(crate) trait LocationLookup {
    fn checked(&self, plan: &Plan) -> Result<exact_location::Routes<'_>, String>;
}

impl LocationLookup for CheckedLocations<'_> {
    fn checked(&self, plan: &Plan) -> Result<exact_location::Routes<'_>, String> {
        #[cfg(test)]
        if plan.facts.publication_work.rebuild_location_table {
            return check_locations(self.rows, plan);
        }
        self.checked
            .get_or_init(|| check_locations(self.rows, plan))
            .clone()
    }
}

pub(super) fn location_table<T>(
    plan: &Plan,
    use_table: impl FnOnce(&exact_location::Routes<'_>) -> Result<T, String>,
) -> Result<T, String> {
    let params;
    let rows;
    let table = if let Some(locations) = plan.locations {
        locations.checked(plan)?
    } else {
        params = location_params(plan);
        rows = location_rows(plan, &params);
        check_locations(&rows, plan)?
    };
    #[cfg(all(test, debug_assertions))]
    let before = table.path_visits().1;
    let result = use_table(&table);
    #[cfg(all(test, debug_assertions))]
    {
        let count = &plan.facts.publication_work.location_lookup_visits;
        count.set(count.get() + table.path_visits().1 - before);
    }
    result
}
