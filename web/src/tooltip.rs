use crate::{plan::Plan, projection::Page, routes::select_template};
use serde::Deserialize;

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Placement {
    #[default]
    Above,
    Below,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Policy {
    dismiss_on_keydown: bool,
    placement: Placement,
    viewport_inset: u16,
    show_shortcuts: bool,
    focus_delay_ms: Option<u16>,
    hover_delay_ms: Option<u16>,
    pointer_center_max_width: u16,
    follow_on_resize: bool,
    ignore_drags: bool,
    dismiss_on_background_move: bool,
}

impl Policy {
    pub(super) fn from_manifest(
        manifest: &serde_json::Value,
    ) -> Result<Self, exact_diag::Diagnostic> {
        let Some(value) = manifest.get("web_tooltips") else {
            return Ok(Self::default());
        };
        Self::deserialize(value).map_err(|why| {
            crate::diagnostic::refusal(
                crate::diagnostic::INPUT,
                why.to_string(),
                "Check the web_tooltips settings in app.json",
            )
        })
    }

    pub(crate) fn publish(self, plan: &Plan, page: &mut Page) {
        let rules = &mut *plan.facts.part_rules.borrow_mut();
        rules.insert("[role=tooltip][popover=manual]:popover-open{position:fixed;inset:auto;margin:0;pointer-events:none;max-height:100vh;box-sizing:border-box}:where([role=tooltip][popover=manual]:popover-open){width:max-content;max-width:100vw;white-space:normal;overflow-wrap:anywhere}".into());
        if self.show_shortcuts {
            rules.insert("[role=tooltip][data-tooltip-shortcut]::after{content:attr(data-tooltip-shortcut);margin-inline-start:.5em;white-space:nowrap}".into());
        }
        let source = select_template(include_str!("tooltip.js"), "chord", self.show_shortcuts);
        let source = select_template(&source, "drag", self.ignore_drags);
        let source = select_template(&source, "background", self.dismiss_on_background_move);
        let source = select_template(&source, "keydown", self.dismiss_on_keydown);
        let source = select_template(&source, "below", matches!(self.placement, Placement::Below));
        let source = select_template(&source, "follow", self.follow_on_resize);
        let source = select_template(&source, "center", self.pointer_center_max_width > 0);
        let source = source
            .replace(
                "/*focus*/180",
                &self.focus_delay_ms.unwrap_or(180).to_string(),
            )
            .replace(
                "/*hover*/380",
                &self.hover_delay_ms.unwrap_or(380).to_string(),
            )
            .replace(
                "/*centerWidth*/0",
                &self.pointer_center_max_width.to_string(),
            );
        page.html.push_str("<script>");
        page.html
            .push_str(&source.replace("/*inset*/0", &self.viewport_inset.to_string()));
        page.html.push_str("</script>");
        page.has_inline_script = true;
    }
}
