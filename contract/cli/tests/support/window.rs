//! Window launch, reload and retargeting (LLP 1030.004, LLP 1212.003 D1).
use super::{time, CoreEngine, DataSource, Engine, Router, Runner, Verdict};

pub(super) fn open(
    engine: &mut CoreEngine,
    url: &str,
    carried_router: Option<Router>,
) -> Result<(), String> {
    if engine
        .plan()
        .resources
        .iter()
        .any(|r| engine.plan().str(r.source) == exact_plan::page::SOURCE)
    {
        engine.set_window_name(time::launch_window_name());
    }
    let rooted = time::launch_rooted();
    engine.set_rooted(rooted);
    let Some(mut router) = carried_router else {
        return engine.open(url).map(drop).map_err(|e| format!("{e:?}"));
    };
    let plan = engine.plan();
    let top = exact_route::top(&router).map(exact_route::Entry::location);
    let location = top.as_deref().unwrap_or(url);
    let opened = if plan.router.is_none() {
        engine.open("/")
    } else if let Ok(url) = exact_core_route::canonical_url(plan, Some(location)) {
        if fits(&exact_core_route::route_table(plan), &mut router, rooted) {
            engine.open_carrying_router(&url, router)
        } else {
            engine.open(&url)
        }
    } else {
        engine.open("/")
    };
    opened.map(drop).map_err(|e| format!("{e:?}"))
}

// Rooted windows keep an ordered subset of tabs. Ordinary windows need
// every tab, with its declared root at the bottom of the stack.
fn fits(table: &exact_route::Table, router: &mut Router, rooted: bool) -> bool {
    let declared = table.tab_names();
    if !rooted && router.tabs.len() != declared.len() {
        return false;
    }
    let mut remaining = declared.into_iter();
    for tab in &mut router.tabs {
        if !remaining.any(|name| name == tab.name)
            || (!rooted && tab.stack.first().is_none_or(|entry| entry.name != tab.name))
        {
            return false;
        }
        // A table edit can change the parameter names and their order.
        for entry in &mut tab.stack {
            let Some(found) = table.matches(&entry.url) else {
                return false;
            };
            entry.params = found.params;
        }
    }
    exact_route::validate_restored(table, router).is_ok()
}

impl<D: DataSource> Runner<D> {
    pub fn host_root(&mut self, location: &str) -> Result<Option<()>, String> {
        let Some(current) = self.engine.committed_router() else {
            return Ok(None);
        };
        let Ok(url) = exact_core_route::canonical_url(self.plan(), Some(location)) else {
            return Ok(None);
        };
        let table = exact_core_route::route_table(self.plan());
        let (next, refusal) = exact_route::root(&table, current, &url);
        if let Some(refusal) = refusal {
            return Err(refusal.message);
        }
        let verdict = self.engine.set_committed_router(next);
        if verdict != Verdict::Accepted {
            return Err(format!("host root refused: {verdict:?}"));
        }
        self.engine.push_log(format!("host root {url}"));
        self.ahead = None;
        self.refresh();
        Ok(Some(()))
    }
}
