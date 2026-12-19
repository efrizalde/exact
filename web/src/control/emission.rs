use std::borrow::Cow;

const AUDIT: bool = option_env!("EXACT_CONTROL_AUDIT").is_some();
pub(crate) const ROW_PLACEMENT: &str =
    "if(node!==cursor)parent.insertBefore(node,cursor);else cursor=cursor.nextElementSibling;";
pub(crate) const PAYLOAD: &str = if AUDIT {
    "e.target./*control*/value"
} else {
    "e.target.value"
};
pub(crate) const CHECKED: &str = if AUDIT {
    "e.target./*control*/checked"
} else {
    "e.target.checked"
};
pub(crate) const NUMBER: &str = if AUDIT {
    "controlNumber(e.target./*control*/value,e.target.step,e.target.min,e.target.max)"
} else {
    "controlNumber(e.target.value,e.target.step,e.target.min,e.target.max)"
};
pub(crate) const CONTROL: &str = if AUDIT {
    "e.target.type==='checkbox'?e.target./*control*/checked:e.target.type==='range'?Number(e.target./*control*/value):e.target./*control*/value"
} else {
    "e.target.type==='checkbox'?e.target.checked:e.target.type==='range'?Number(e.target.value):e.target.value"
};

pub(crate) fn owned(template: &str) -> Cow<'_, str> {
    if !AUDIT {
        return template.into();
    }
    let mut chunks = template.split('.');
    let mut out = chunks.next().unwrap_or_default().to_owned();
    for chunk in chunks {
        let property = chunk
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .next();
        out.push('.');
        if matches!(property, Some("value" | "checked" | "selectedIndex")) {
            out.push_str("/*control*/");
        }
        out.push_str(chunk);
    }
    out.into()
}

pub(crate) fn routed_payload(index: u32, body: &str) -> String {
    format!("{{const p{index}={PAYLOAD};{body}}}")
}

pub(crate) struct RowHooks {
    pub attrs: String,
    pub record: String,
    pub binding: String,
    pub rebind: Option<String>,
    pub listeners: String,
    pub retire: String,
    pub retired_events: bool,
    pub menu_pointer: bool,
    pub layout_pan: bool,
    pub retain_events: bool,
    pub control_dispatch: Option<bool>,
    pub window_rows: bool,
    pub window_items: bool,
    pub window_reach: bool,
    pub window_measured_reach: (bool, bool),
    pub window_scroll: bool,
    pub window_margin: (bool, Option<crate::events::reach::EdgeMargin>),
    pub contained_reach: bool,
    pub(crate) row_input: bool,
    pub(crate) unbound_multi_input: bool,
    pub(crate) settle_cancelled_input: bool,
    pub(crate) text_input: bool,
    /// An admitted document's rows (LLP 1172.011.000 §9); otherwise the reference bodies.
    pub(crate) ordered: bool,
    /// The route commit blurs a focused node that listens for `blur` (`events::focused_blur`).
    pub(crate) route_blur: bool,
    /// A removed row retires the managed controls inside it.
    pub(crate) control_drop: bool,
    /// Page contains admitted native views that forward events by name into handlers.
    pub(crate) native_views: bool,
    pub after_patch: &'static str,
    pub mount: &'static str,
    pub(crate) stable_focus: bool,
    pub press: &'static str,
    pub click: &'static str,
}

impl Default for RowHooks {
    fn default() -> Self {
        Self {
            attrs: String::new(),
            record: String::new(),
            binding: String::new(),
            rebind: None,
            listeners: String::new(),
            retire: String::new(),
            retired_events: false,
            menu_pointer: false,
            layout_pan: false,
            retain_events: false,
            control_dispatch: None,
            window_rows: false,
            window_items: false,
            window_reach: false,
            window_measured_reach: (false, false),
            window_scroll: false,
            window_margin: (false, None),
            contained_reach: true,
            row_input: true,
            unbound_multi_input: false,
            settle_cancelled_input: false,
            text_input: false,
            ordered: false,
            route_blur: false,
            control_drop: false,
            native_views: false,
            after_patch: "",
            mount: "",
            stable_focus: false,
            press: "node._press(e)",
            click: "if(row.tag!=='input')",
        }
    }
}

impl RowHooks {
    pub(crate) fn placement(&self) -> &'static str {
        if self.stable_focus {
            "if(node===cursor||!fresh&&node.contains(focus===undefined?focus=document.activeElement:focus))cursor=node.nextElementSibling;else parent.insertBefore(node,cursor);"
        } else {
            ROW_PLACEMENT
        }
    }

    /// What hover retirement runs on each element child it replaces with row text.
    pub(crate) fn drop_child(&self) -> &'static str {
        if self.control_drop {
            "controlDrop(child);"
        } else {
            ""
        }
    }

    pub(crate) fn remove(&self) -> String {
        if self.retire.is_empty() {
            "for(const node of old.values())node.remove();".into()
        } else {
            format!(
                "for(const node of old.values()){{{}node.remove();}}",
                self.retire
            )
        }
    }

    pub(crate) fn runtime(&self, input: &str, click: &str, inert: &str) -> Result<String, String> {
        parts(
            include_str!("../mutation-dom.js"),
            &[
                ("press", self.press),
                ("input", input),
                ("mount", self.mount),
                ("attrs", &self.attrs),
                ("record", &self.record),
                (
                    "native-view",
                    if self.native_views {
                        "else if(row.nativeView)$modMountView(node,row.nativeView);"
                    } else {
                        ""
                    },
                ),
                (
                    "window-children",
                    if self.window_items {
                        // A band can place existing slots without replaying their accepted contents.
                        "else if(row.windowPitch!==undefined)windowRows(node,row);else if(row.windowItem)windowPatchItem(node,row.windowItem);"
                    } else if self.window_rows {
                        "else if(row.windowPitch!==undefined)windowRows(node,row);"
                    } else {
                        ""
                    },
                ),
                ("inert", inert),
                ("click", click),
                ("focus", if self.stable_focus { ",focus" } else { "" }),
                ("placement", self.placement()),
                (
                    "selection",
                    if self.row_input {
                        "if(fresh&&row.tag==='input'&&node.selectionEnd)node.selectionEnd=0;"
                    } else {
                        ""
                    },
                ),
                ("remove", &self.remove()),
                ("after-patch", self.after_patch),
            ],
        )
    }
}

#[cfg(test)]
pub(crate) fn row_runtime() -> String {
    RowHooks::default()
        .runtime(
            "",
            "if(row.tag!=='input')node.onclick=row.press?node._door:null;",
            "",
        )
        .unwrap()
}

pub(crate) fn parts(template: &str, values: &[(&str, &str)]) -> Result<String, String> {
    let mut text = template.to_owned();
    for (name, body) in values {
        text = crate::events::replace_once(&text, &format!("/*control.{name}*/"), body)?;
    }
    Ok(text)
}
