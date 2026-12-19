//! Admission row accounting and source-kind classification.

use crate::support::{self, Lower};
use alloc::collections::BTreeMap;
use exact_plan::Plan;

impl crate::Links {
    fn controls_support<const SELECT: u32>(key: &str) -> bool {
        // An open tag can select a description whose margins the host cannot supply.
        if SELECT & crate::PROPERTY_WORDS != 0
            && matches!(
                key,
                "value.prop.semanticTag"
                    | "value.prop.semanticTag.dl"
                    | "value.prop.semanticTag.dd"
            )
        {
            return false;
        }
        // A host control cannot supply a missing style alternative or a native presenter.
        if matches!(
            key,
            "prop.native-tables-unlinked"
                | "style.value-unlinked"
                | support::VISIBILITY_KEY
                | "value.style.visibility"
                | "style.rotate"
                | "style.rotate_axis"
                | "style.user_select"
                | "value.style.layout_transition"
                | "value.style.press_haptic"
                | "value.style.rotate"
                | "value.style.rotate_axis"
                | "value.style.transform_origin"
                | "value.style.user_select"
        ) {
            return false;
        }
        // The region builder already accounted for host controls. A region
        // it refused here would fail again when the session opens.
        key.starts_with("style.")
            || key.starts_with("value.style.")
            || key.starts_with("style-binding.")
            || key.starts_with("handlers.event.")
            || key.starts_with("node.")
            || key.starts_with("nodes.")
            || key.starts_with("prop.")
            || key.starts_with("value.prop.")
            || key.starts_with("timers.")
            || key.starts_with("completion.timers.")
            || key.starts_with("list.")
            || key.starts_with("resources.")
            || key.starts_with("table.")
            || key.starts_with("theme.")
    }

    pub(super) fn supports<const DATA: bool, const SELECT: u32>(
        &self,
        key: &str,
        lookup: &impl Fn(&str) -> Option<Lower>,
        routed: bool,
        controls: bool,
    ) -> bool {
        let data = self.data.filter(|_| DATA);
        let host_facts = data.is_some_and(|d| d.host_facts.is_some());
        match key.strip_prefix("opcode.") {
            Some(name) => (self.opcodes)(name),
            None => {
                lookup(key).is_some()
                    || (DATA && support::MUTATION_WORK.contains(&key))
                    || (data.is_some_and(|d| d.viewport.is_some())
                        && matches!(key, "resource.exactViewport" | "completion.exactViewport"))
                    || (data.is_some_and(|d| d.geometry.is_some())
                        && matches!(
                            key,
                            "resource.exactGeometry"
                                | "completion.exactGeometry"
                                | "resource.exactNativeChain"
                                | "completion.exactNativeChain"
                        ))
                    || (routed && key == "command.openWindow")
                    || (controls && Self::controls_support::<SELECT>(key))
                    || (data.is_some_and(|d| d.terminal_surface.is_some())
                        && matches!(key, "resource.exactSurface" | "completion.exactSurface"))
                    || (host_facts
                        && matches!(
                            key,
                            "resource.exactSurface"
                                | "completion.exactSurface"
                                | "resource.exactTime"
                                | "completion.exactTime"
                                | "resource.exactDelivery"
                                | "completion.exactDelivery"
                                | "resource.exactActivities"
                                | "completion.exactActivities"
                                | "resource.exactPage"
                                | "completion.exactPage"
                        ))
                    || (host_facts
                        && matches!(
                            key,
                            "send.startActivity"
                                | "completion.startActivity"
                                | "send.updateActivity"
                                | "completion.updateActivity"
                                | "send.endActivity"
                                | "completion.endActivity"
                        ))
                    || (data.is_some_and(|d| d.accounts)
                        && matches!(
                            key,
                            "resource.exactAccount"
                                | "completion.exactAccount"
                                | "send.exactSignIn"
                                | "completion.exactSignIn"
                                | "send.exactSignOut"
                                | "completion.exactSignOut"
                        ))
            }
        }
    }
}

pub(crate) struct Sources<'a>(BTreeMap<&'a str, &'static str>);

impl<'a> Sources<'a> {
    pub(crate) fn new(p: &'a Plan) -> Self {
        let mut kinds = BTreeMap::new();
        for f in &p.fetches {
            kinds.insert(p.str(p.sources[f.source.0 as usize].name), "fetches");
        }
        for m in &p.modules {
            // App providers use the ordinary request/reply carrier. Their
            // package row still excludes them from the JavaScript directory.
            if !m.live && p.str(m.package).starts_with("local/") {
                continue;
            }
            let kind = if m.live { "modules.live" } else { "modules" };
            kinds.insert(p.str(p.sources[m.source.0 as usize].name), kind);
        }
        Self(kinds)
    }

    pub(crate) fn kind<'b>(&self, source: &'b str) -> &'b str {
        if exact_plan::host_owned_source(source) {
            source
        } else {
            self.0.get(source).copied().unwrap_or("sources")
        }
    }
}
