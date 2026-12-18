//! Publication of control reads and writes (LLP 1172.011.000, LLP 1191 S2).
#[path = "control/admission.rs"]
pub(crate) mod admission;
#[path = "control/facts.rs"]
mod facts;
pub(crate) use facts::unconditional;
#[path = "control/gesture-values.rs"]
pub(crate) mod gesture_values;
#[path = "control/needs.rs"]
mod needs;
use needs::editable;
pub(crate) use needs::{needs, readonly_diagnostic, Needs};
#[path = "control/ordinary.rs"]
mod ordinary;
#[path = "control/text.rs"]
mod text;

use crate::control_emission::{owned, parts, RowHooks};
use crate::plan::Plan;
use crate::projection::{
    nodes::{bound_value, managed_text, needs_control, reads_control, textarea},
    props,
};
use exact_kernel_style::{NodeType, PropId};
use exact_plan::EventKind::{Change, Input, Press, Submit};

/// A request kernel adopts the published models without replaying the source document's input.
pub(crate) const COLD_MODELS: &str = "for(const [n,v]of controlEarly)n.model=v;controlEarly=null;";

const OBSERVED_INPUT: &str = "if(e._controlRead)return;e._controlRead=true;if(n._observed!==undefined){const value=n._observed;delete n._observed;if(value===e||n.value===value&&n.model===value)return;}";
const RETIRE_IME: &str = "r._ime?.abort();r._ime=r.oninput=null;";
const CONSUMED_RESTORATION: &str = "if(n._restored!==undefined){const seen=n._restored;delete n._restored;if(p.value===seen)continue;}";

pub(crate) fn textarea_markup(html: &mut String, value: Option<&str>) {
    if let Some(value) = value {
        // The parser consumes one initial line feed after the opening tag.
        if value.starts_with(['\n', '\r']) {
            html.push('\n');
        }
        html.push_str(&crate::projection::escape(value));
    }
}

pub(crate) fn retain_focus(plan: &Plan) -> bool {
    plan.nodes.iter().enumerate().any(|(site, node)| {
        let Some(binding) = props::binding(plan, site, PropId::RetainFocus) else {
            return false;
        };
        let mut selection = Plan::new(plan);
        selection
            .facts
            .route_arms
            .clone_from(&plan.facts.route_arms);
        let scope = props::site_scope(&selection, node.parent, node.arm);
        crate::focus::reachable(&selection, site)
            && crate::expr::constant(&selection, binding.expr, &scope)
                != Some(exact_plan::Value::Bool(false))
    })
}

/// What a document's recorder and drain carry. The default cuts nothing: the three facts
/// `cut` takes are each false where the part is shipped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct ColdControls {
    pub routed: bool,
    pub press: bool,
    pub control_press: bool,
    pub reader: bool,
    pub submit: bool,
    pub mounted_reader: bool,
    /// The cold document mounts a managed control, which the reference writer's activation adopts.
    pub mounted: bool,
    pub discrete: bool,
    pub choice_reader: bool,
    pub range_reader: bool,
    pub calendar_reader: bool,
    pub calendar: bool,
    pub select_reader: bool,
    pub checked_reader: bool,
    pub unread: bool,
    pub gesture_values: bool,
    /// One managed control, mounted once: no order among fields to keep.
    pub single: bool,
    /// Every `input` element is a text field, so a sample need not exclude a checkbox or range.
    pub text_inputs: bool,
    /// The plan has no multi-line field, so a sample need not select one.
    pub no_textarea: bool,
}

impl ColdControls {
    pub fn actions(self) -> bool {
        self.press || self.submit
    }

    pub fn ordered(self) -> bool {
        self.actions() && self.reader
    }

    fn choice_values(self) -> String {
        if !self.select_reader && !self.range_reader && !self.calendar_reader {
            return "const choice=n=>({checked:n.checked}),initial=n=>n.defaultChecked;".into();
        }
        let checked = self.checked_reader || !self.routed;
        let select = self.select_reader || !self.routed;
        let input_value = self.range_reader || self.calendar_reader || !self.routed;
        let bounds = pick(self.range_reader, ",step:n.step,min:n.min,max:n.max");
        let value = format!("{{value:n.value{bounds}}}");
        let choice = if checked {
            format!("n.type==='checkbox'?{{checked:n.checked}}:{value}")
        } else {
            format!("({value})")
        };
        let mut initial = String::new();
        if checked {
            initial.push_str("if(n.type==='checkbox')return n.defaultChecked;");
        }
        if select {
            initial.push_str(pick(input_value, "if(n.localName==='select')"));
            initial.push_str("return (n.querySelector('option[selected]')??n.querySelector('option:not(:disabled)'))?.value??'';");
        }
        if input_value {
            initial.push_str(
                "const copy=n.cloneNode();copy.value=copy.defaultValue;return copy.value;",
            );
        }
        format!("const choice=n=>{choice};const initial=n=>{{{initial}}};")
    }

    pub fn bind_action(self, plan: &Plan, shaped: bool) -> String {
        if !self.actions() {
            return String::new();
        }
        admission::writer();
        let event = if self.submit && self.control_press {
            "e.type"
        } else if self.submit {
            "(node.localName==='button'?'click':'submit')"
        } else {
            "'click'"
        };
        let mut callback = if crate::active::events::multiple(plan) {
            format!("row.events?row.events.find(h=>h.event[0]==={event})?.press:!row.event||row.event[0]==={event}?row.press:null")
        } else if plan
            .handlers
            .iter()
            .any(|h| crate::active::events::extended(h.event))
        {
            format!("!row.event||row.event[0]==={event}?row.press:null")
        } else {
            "row.press".into()
        };
        if shaped {
            callback = format!("row.action?e=>row.action(e,row.site,row.instance):{callback}");
        }
        if self.control_press && self.submit {
            callback = format!("e=>({callback})?.call(node,e)");
        }
        format!("if(r._log?.length)acts.set(node,{callback});")
    }

    pub fn activation(self) -> String {
        if !self.actions() {
            return String::new();
        }
        admission::writer();
        let clear = format!(
            "{}r._log={}{}{}null;",
            pick(self.reader, RETIRE_IME),
            pick(self.press, "r.onclick="),
            pick(self.submit, "r.onsubmit="),
            pick(self.choice_reader, "r.oninput=r._before="),
        );
        let choices = pick(self.choice_reader, "function replayChoice(n,p){for(const type of ['input','change'])if(n['_'+type])controlRun(n,{type,stopPropagation(){}},n['_'+type],p);}");
        let clear = pick(
            self.routed && (self.reader || self.choice_reader || self.unread),
            "r._watch?.abort();r._watch=r._sample=null;",
        )
        .to_owned()
            + &clear;
        let drain = if self.ordered() {
            include_str!("control/drain.js").replace("/*control.clear*/", &clear)
                .replace("/*control.staged*/", if self.single { "staged" } else { "[...staged].sort(([a],[b])=>(a===focus)-(b===focus))" })
                .replace("/*control.declined*/", pick(self.routed, "if(refused)for(const n of readers.keys())n._declined=[n.value,n.model];"))
                .replace("/*control.choice*/", pick(self.choice_reader, "if(e===0){jobs.set(entry,()=>{if(!refused)replayChoice(n,entry[2]);});continue;}"))
        } else {
            let item = if self.choice_reader {
                "[n,e,p]"
            } else {
                "[n,e]"
            };
            let choice = pick(self.choice_reader, "if(e===0){replayChoice(n,p);continue;}");
            format!("function drain(refused){{const log=r._log||[];{clear}if(!refused)for(const {item} of log){{{choice}if(e instanceof Event&&e.isTrusted){{const action=acts.get(n);action?.call(n,e);}}}}acts=null;}}")
        };
        // Only a routed document's recorder installs the sample.
        let handoff = pick(
            self.routed && (self.reader || self.choice_reader),
            "if(r._log?.length||performance.getEntriesByType('navigation')[0]?.type==='back_forward')r._sample?.();",
        );
        format!("{handoff}let acts=new Map();{choices}")
            + &drain.lines().map(str::trim).collect::<String>()
    }
}

pub(crate) fn drain_button(button: &str, action: &str) -> String {
    admission::writer();
    format!("const log=r._log||[];r._log=r.onclick=null;for(const [target,e] of log)if(e instanceof Event&&e.isTrusted&&target==={button}){action}(e);")
}

pub(crate) fn cold_doors(
    html: &mut String,
    cold: ColdControls,
    unread: &[u32],
    active: bool,
    retain_focus: bool,
) {
    let focus = include_str!("control/retain-focus.js");
    if active && (cold.actions() || cold.reader) {
        admission::writer();
        let mut script = String::from("<script>{const s=document.currentScript,r=s.parentNode;");
        if cold.actions() {
            script.push_str("const q=r._log=[];");
        }
        let sample = pick(cold.ordered(), "sample();");
        if cold.ordered() {
            let fields = format!(
                "{}{}",
                if cold.text_inputs {
                    "input"
                } else if cold.calendar {
                    "input:not([type=checkbox],[type=range],[type=date],[type=time],[type=datetime-local])"
                } else {
                    "input:not([type=checkbox],[type=range])"
                },
                pick(!cold.no_textarea, ",textarea")
            );
            // Fields sampled together are read in document order with the focused one last.
            let (order, visit, last) = if cold.single {
                ("", "edit(n);", "")
            } else {
                (
                    "const active=document.activeElement;let last;",
                    "if(n===active)last=n;else edit(n);",
                    "if(last)edit(last);",
                )
            };
            script.extend(
                include_str!("control/early-values.js")
                    .replace("/*control.fields*/", &fields)
                    .replace("/*control.order*/", order)
                    .replace("/*control.visit*/", visit)
                    .replace("/*control.last*/", last)
                    .lines()
                    .map(str::trim),
            );
        }
        let choices = cold.actions() && cold.choice_reader;
        if choices {
            let mut targets = Vec::new();
            if cold.checked_reader || !cold.routed {
                targets.push("input[type=checkbox]");
            }
            if cold.select_reader || !cold.routed && cold.range_reader {
                targets.push("select");
            }
            if cold.range_reader {
                targets.push("input[type=range]");
            }
            if cold.calendar_reader {
                targets.extend([
                    "input[type=date]",
                    "input[type=time]",
                    "input[type=datetime-local]",
                ]);
            }
            let values = cold.choice_values();
            script.extend(
                include_str!("control/early-choices.js")
                    .replace("/*control.choice-values*/", &values)
                    .replace("/*control.targets*/", &targets.join(","))
                    .lines()
                    .map(str::trim),
            );
            if !cold.reader {
                script.push_str("r.oninput=choiceInput;");
            }
        }
        if cold.reader {
            let edit = pick(cold.ordered(), "if(e.type==='input'){sample(n);edit(n);}");
            let edit = if choices && cold.calendar {
                "if(e.type==='input'){sample(n);choiceInput(e);if(!n.matches('select,[type=checkbox],[type=range],[type=date],[type=time],[type=datetime-local]'))edit(n);}"
            } else if choices {
                "if(e.type==='input'){sample(n);choiceInput(e);if(n.type!=='checkbox'&&n.type!=='range'&&n.localName!=='select')edit(n);}"
            } else {
                edit
            };
            script.extend(
                include_str!("control/early-composition.js")
                    .replace("/*control.edit*/", edit)
                    .lines()
                    .map(str::trim),
            );
        }
        if cold.routed && (cold.ordered() || choices) {
            let text = pick(cold.ordered(), "sample();");
            let discrete = pick(choices, "sampleChoices();");
            script.push_str(&format!("r._sample=()=>{{{text}{discrete}}};const watch=r._watch=new AbortController();for(const type of ['beforeinput','pointerdown','keydown','compositionstart'])r.addEventListener(type,r._sample,{{capture:true,signal:watch.signal}});"));
            script.push_str("const input=r.oninput;r.oninput=null;addEventListener('input',e=>{if(e.target instanceof Node&&r.contains(e.target))input(e);},{capture:true,signal:watch.signal});");
        }
        if cold.actions() && !unread.is_empty() {
            let sites = unread
                .iter()
                .map(|id| format!("'n{id}'"))
                .collect::<Vec<_>>()
                .join(",");
            script.push_str(&format!("const unread=new Set([{sites}]);"));
            script.extend(
                include_str!("control/early-unread.js")
                    .lines()
                    .map(str::trim),
            );
        }
        let event = if cold.gesture_values {
            script.extend(
                include_str!("control/early-gesture.js")
                    .lines()
                    .map(str::trim),
            );
            "freeze(e)"
        } else {
            "e"
        };
        if cold.press {
            let target = if cold.control_press {
                "e.target.closest('button:enabled,[data-control-press]:enabled')"
            } else {
                "e.target.closest('button:enabled')"
            };
            let button = if choices {
                format!("mark({target})")
            } else {
                target.into()
            };
            script.extend(
                include_str!("control/early-press.js")
                    .replace("/*control.button*/", &button)
                    .replace("/*control.event*/", event)
                    .replace("/*control.sample*/", pick(cold.ordered(), "sample(),"))
                    .lines()
                    .map(str::trim),
            );
        }
        if cold.submit {
            script.extend(
                include_str!("control/early-submit.js")
                    .replace("/*control.event*/", event)
                    .replace("/*control.target*/", if choices { "mark(n)" } else { "n" })
                    .replace("/*control.sample*/", sample)
                    .lines()
                    .map(str::trim),
            );
        }
        if retain_focus {
            script.extend(focus.lines().map(str::trim));
        }
        // Native history restoration counts this position, even if scripts were blocked.
        script.push_str("s.replaceWith('');}</script>");
        html.insert_str(0, &script);
    } else if retain_focus {
        html.push_str("<script>(()=>{const script=document.currentScript,r=script.parentElement;\nscript.remove();\n");
        html.push_str(focus);
        html.push_str("})();</script>");
    }
}

pub(crate) fn row_kind(plan: &Plan, site: usize, node: &exact_plan::NodesRow) -> u8 {
    if needs_control(plan, site, node) {
        return 1;
    }
    2 * u8::from(managed_text(plan, node))
}

pub(crate) fn readonly(plan: &Plan, site: usize, node: &exact_plan::NodesRow) -> bool {
    node.node_type == NodeType::TextInput as u8
        && bound_value(plan, node)
        && !reads_control(plan, node)
        && !props::has_prop(plan, site, PropId::Editable)
        && (crate::projection::nodes::controlled(plan)
            || crate::list_window::contains_node(plan, node))
}

#[derive(Clone, Default)]
pub(crate) struct Hooks {
    input_detail: bool,
    selected: bool,
    retired_events: bool,
    unread: bool,
    range: bool,
    range_reader: bool,
    calendar: bool,
    slider_fill: bool,
    range_cancel: bool,
    select: bool,
    text: bool,
    text_rows: bool,
    other_rows: bool,
    reader: Option<text::Reader>,
    fresh_only: bool,
    pub(crate) adopt_discrete: bool,
    pub(crate) startup_restore: bool,
    pub(crate) cold_ime: bool,
    pub(crate) continuation: bool,
    pub(crate) presses: bool,
    pub(crate) text_node: Option<u32>,
    textarea: bool,
    managed_textarea: bool,
    text_writer: bool,
    unbound_text: bool,
    routed: bool,
    editable: bool,
    checked: bool,
    pub(crate) change: bool,
    readers: bool,
    click: bool,
    general_events: bool,
    pub(crate) ordinary: bool,
    gesture_targets: String,
    gesture_keys: String,
    freeze_gestures: bool,
    submit: bool,
    change_only_text: bool,
    bound_change: bool,
    text_multi: bool,
    select_change: bool,
    select_default: bool,
    input: bool,
    development: bool,
    /// A managed control is not mounted unconditionally: a region (`if`, `match`, `for`), a list
    /// window or a route pane holds it, so it can leave the page; or the page is a fragment, whose
    /// ancestors its host owns and can detach.
    removable: bool,
    /// A `disabled` property, or a host's ancestor around a fragment, can disable a control.
    disabled: bool,
    /// A route pane, a dialog command, an `inert` property, or a host's ancestor around a
    /// fragment, can make a control's ancestor inert.
    inert: bool,
    /// A managed control's row, as lowered, installs neither an `input` nor a `change` reader.
    /// Every editable field is one; so is a control whose `input` release lowered to a press.
    unread_row: bool,
    /// More than one managed control site, or the one can mount again or more than once.
    many: bool,
}

pub(crate) fn activate(plan: &Plan, page: &mut crate::projection::Page) -> Result<(), String> {
    if let Some(hooks) = &page.control_hooks {
        let activation = hooks.activation()?;
        let continuing = if page.rebind_controls {
            Some(hooks.activation_body(false)?)
        } else {
            None
        };
        page.shift_activation_view(activation.len());
        if let Some(continuing) = continuing {
            page.region_edits.push(crate::regions::Edit::at(
                crate::expr::SCRIPT_START.len(),
                &activation,
                Some(continuing),
            ));
        }
        page.activation
            .insert_str(crate::expr::SCRIPT_START.len(), &activation);
    } else if crate::projection::nodes::controlled(plan) {
        return Err("Controlled inputs need a row writer; restore the control hooks".into());
    }
    Ok(())
}

impl Hooks {
    fn delivery(&self, text_only: bool) -> String {
        let detail = pick(self.input_detail, "raw:e,field:n,");
        let payload = format!("{{target:p,{detail}stopPropagation:()=>e.stopPropagation()}}");
        match (text_only, self.ordinary) {
            (false, _) => format!("return run?.call(n,p?{payload}:e)"),
            (true, true) => format!("return n._input?.({payload})"),
            (true, false) => format!("return run?.call(n,{payload})"),
        }
    }

    fn range_paint(&self) -> &'static str {
        if self.slider_fill {
            "if(n.type==='range'){n._painted=n.value;r._rangePaint?.(n);}"
        } else {
            pick(self.range, "if(n.type==='range')n._painted=n.value;")
        }
    }
    fn write_value(&self) -> &'static str {
        match (self.text_writer, self.range) {
            (false, _) => "n.value=n.model;",
            (true, false) => "writeTextarea(n,n.model);",
            (true, true) => "if(n.type==='range')n.value=n.model;else writeTextarea(n,n.model);",
        }
    }

    /// The hooks a page's fields select. `plan` is the authored plan, `lowered` the one the
    /// emitter writes rows from (the same plan when nothing was lowered), and `fragment` whether
    /// the publication is a fragment a host embeds.
    pub(crate) fn for_plan(
        plan: &Plan,
        lowered: &Plan,
        retired_events: bool,
        fragment: bool,
    ) -> Self {
        let any_prop = |prop| (0..plan.nodes.len()).any(|site| props::has_prop(plan, site, prop));
        let mut hooks = Self {
            selected: crate::projection::nodes::controlled(plan),
            input_detail: plan.handlers.iter().any(|h| {
                matches!(
                    h.event,
                    exact_plan::EventKind::Input | exact_plan::EventKind::Change
                ) && plan.action(h.action).params.len == h.args.len + 2
            }),
            retired_events,
            development: plan.facts.development,
            routed: plan.router.is_some(),
            disabled: fragment || any_prop(PropId::Disabled),
            inert: fragment
                || plan.router.is_some()
                || crate::commands::enabled(plan)
                || any_prop(PropId::Inert),
            removable: fragment || plan.router.is_some(),
            ..Self::default()
        };
        hooks.ordinary = admission::outside(plan);
        if hooks.routed {
            let shape = admission::for_plan(plan);
            hooks.gesture_targets = shape
                .fields
                .keys()
                .map(|site| format!("[data-k=n{site}]"))
                .collect::<Vec<_>>()
                .join(",");
            hooks.gesture_keys = shape
                .fields
                .keys()
                .map(|site| format!("'n{site}'"))
                .collect::<Vec<_>>()
                .join(",");
            hooks.freeze_gestures = !shape.frozen.is_empty();
        }
        let mut managed = 0;
        for (site, node) in plan.view_nodes() {
            if !plan.facts.tx_split && !crate::regions::included(plan, node.parent, node.arm) {
                continue;
            }
            let textarea = textarea(plan, &node);
            hooks.textarea |= textarea;
            let kind = row_kind(plan, site, &node);
            hooks.managed_textarea |= textarea && kind == 2;
            if kind == 2 && bound_value(plan, &node) {
                // A dynamic input type can become selectable after activation.
                hooks.text_writer |= textarea
                    || !matches!(
                        props::literal(plan, site, PropId::Type).as_deref(),
                        Some("email" | "number")
                    );
            }
            if kind == 0 {
                continue;
            }
            managed += 1;
            hooks.removable |= !facts::unconditional(plan, &node);
            hooks.many |= managed > 1;
            hooks.unread_row |= !facts::listened(lowered, &node);
            let events = || node.handlers.iter().map(|id| plan.handler(id).event);
            hooks.submit |= events().any(|event| event == Submit);
            let change = events().any(|event| event == Change);
            let input = events().any(|event| event == Input);
            let reads = input || change;
            hooks.change |= change;
            hooks.input |= input;
            hooks.readers |= !node.handlers.is_empty();
            hooks.general_events |= events().any(|event| kind == 1 || event != Input);
            if kind == 2 {
                hooks.text_rows = true;
                hooks.text_multi |= node.handlers.len > 1;
                hooks.change_only_text |= change && !input;
                hooks.bound_change |= change && props::has_prop(plan, site, PropId::Value);
                let reader = match events().position(|kind| kind == Input) {
                    Some(index) if node.handlers.len > 1 => text::Reader::Multi(index),
                    Some(_) => text::Reader::Single,
                    None => text::Reader::Absent,
                };
                hooks.reader = Some(
                    hooks
                        .reader
                        .map_or(reader, |previous| previous.join(reader)),
                );
                hooks.unbound_text |= !props::has_prop(plan, site, PropId::Value);
                hooks.text |= reads;
                hooks.editable |= !reads && bound_value(plan, &node) && editable(plan, site);
                continue;
            }
            hooks.other_rows = true;
            hooks.unread |= !reads;
            hooks.click |= reads && events().any(|event| event == Press);
            match props::literal(plan, site, PropId::Type).as_deref() {
                Some("checkbox" | "switch") => hooks.checked = true,
                Some("date" | "time" | "datetime-local") => hooks.calendar = true,
                Some("range") => {
                    hooks.range = true;
                    hooks.slider_fill |= node
                        .bindings
                        .iter()
                        .map(|id| plan.binding(id))
                        .filter(props::dataset)
                        .any(|b| {
                            exact_plan::bytecode::instructions(plan.code(b.expr))
                                .flatten()
                                .any(|op| {
                                    op.op == exact_plan::Opcode::Str
                                        && plan.str(exact_plan::StrId(op.args[0] as u32))
                                            == "exact-slider-fill"
                                })
                        });
                    hooks.range_reader |= reads;
                    hooks.range_cancel |= change;
                }
                Some("select") => {
                    hooks.select = true;
                    hooks.select_change |= change;
                    hooks.select_default |= !props::has_prop(plan, site, PropId::Value);
                }
                _ => {}
            }
        }
        hooks.many |= hooks.removable;
        hooks
    }

    pub(crate) fn boot_turn(
        &self,
        js: &mut String,
        development: bool,
        platform: bool,
        presses: bool,
    ) {
        if development {
            js.push_str(if self.activates_early() || presses {
                "if(!globalThis.exactSessionCold){"
            } else {
                "if(!globalThis.exactSessionCold)"
            });
        }
        js.push_str(if platform {
            "platformFirst();r._viewportReveal?.();"
        } else {
            "turn(()=>{});"
        });
        self.finish_adoption(js, presses, "verdict!=='Accepted'");
        if (self.activates_early() || presses) && development {
            js.push_str("}else{");
            self.finish_adoption(js, presses, "true");
            js.push('}');
        }
    }

    pub(crate) fn finish_adoption(&self, js: &mut String, presses: bool, refused: &str) {
        if self.ordinary {
            if self.activates_early() {
                js.push_str(if refused == "true" {
                    COLD_MODELS
                } else {
                    "controlActivate();"
                });
            }
            return;
        }
        if self.activates_early() && !self.presses {
            admission::writer();
            js.push_str(&format!("controlActivate({refused});"));
        }
        if presses {
            admission::writer();
            js.push_str(&format!("drain({refused});"));
        }
    }

    pub(crate) fn event_dispatch(&self) -> Option<bool> {
        self.selected
            .then(|| self.readers && !self.text_reader_only())
    }

    /// Whether startup emits the read-first pre-activation scan & delivery (`D1`, `D11`, `D12`, `C14`).
    pub(crate) fn activates_early(&self) -> bool {
        self.selected && self.text && !self.fresh_only
    }

    fn text_reader_only(&self) -> bool {
        self.text
            && !self.general_events
            && !self.checked
            && !self.range
            && !self.calendar
            && !self.select
            && !self.editable
    }

    pub(crate) fn activation(&self) -> Result<String, String> {
        self.activation_body(true)
    }

    fn activation_body(&self, adopting: bool) -> Result<String, String> {
        if !self.selected {
            return Ok(String::new());
        }
        if self.ordinary {
            return self.ordinary_activation();
        }
        admission::writer();
        if self.single_line() {
            return self.text_activation(adopting);
        }
        self.shared_activation(adopting)
    }

    fn editor_input(&self, before: &str, observed: &str) -> String {
        if !self.text {
            return String::new();
        }
        let reader = pick(self.editable, "if(!n._input&&!n._change)return;");
        format!(
            "{before}n.oninput=e=>{{{reader}{observed}\
             if(n.composing&&!e.isComposing)return finish(e);\
             if(typeof n._ending==='string'){{const end=n._ending;n._ending=false;if(n.value===end)return}}\
             return controlRun(n,e,n._input);}};"
        )
    }

    fn shared_activation(&self, adopting: bool) -> Result<String, String> {
        let values = self.text_rows || self.range || self.calendar;
        #[rustfmt::skip]
        let select = pick(self.select, if self.checked || values { "if(n.localName==='select'){controlSelect(n,write);return}" } else { "controlSelect(n,write);" });
        #[rustfmt::skip]
        let work = pick(self.development, "$work.controlVisits=($work.controlVisits||0)+1;");
        let text_only = self.text_reader_only();
        let restore = self.input || self.change;
        let text_offer = self.text && self.change;
        // Only a bound change reader can owe a write while it holds an offer.
        let input_writes = text_offer && !self.other_rows && !self.bound_change && !self.editable;
        let hold = self.activates_early();
        #[rustfmt::skip]
        let postpone = if input_writes && hold {
            "if(n.composing||n._hold)return;"
        } else if hold {
            "if(n.composing||n._hold){if(write)n._owed=true;return}"
        } else if text_offer || self.editable {
            "if(n.composing){if(write)n._owed=true;return}"
        } else {
            pick(self.text || self.editable, "if(n.composing)return;")
        };
        let click = pick(self.click, "if(n._click)return;");
        let range = self.range_paint();
        let record = pick(self.range, "n._painted=value;");
        let clear_owed = pick(
            !input_writes && (hold || text_offer || self.editable),
            "n._owed=false;",
        );
        let invalidate = pick(self.range, "n._painted=undefined;");
        #[rustfmt::skip]
        let checked = pick(self.checked, "if(n.type==='checkbox'){if(write||n.checked!==n.model){n.checked=n.model;n._shown=null;}return}");
        let shown = pick(!text_only, "n._shown=null;");
        let bound = pick(self.unbound_text, "n.model!==undefined&&");
        let write_value = self.write_value();
        let readonly_adopt = self.routed && self.text_rows && !self.text && !self.editable;
        let force = match (self.text_rows, self.range) {
            (true, _) if readonly_adopt => "write||",
            (true, true) => "write&&n.type==='range'||",
            (true, false) => "",
            _ => "write||",
        };
        let clear_end = if self.routed && self.activates_early() {
            "n._ending=false;delete n._restored;"
        } else {
            pick(self.text, "n._ending=false;")
        };
        let paint = if !self.other_rows {
            if self.text_writer {
                let unbound = pick(self.unbound_text, "if(n.model===undefined)return;");
                format!("{unbound}if(n.value!==n.model){{{clear_end}{write_value}}}")
            } else if readonly_adopt {
                format!("if({bound}(write&&n.readOnly||n.value!==n.model)){{n.value=n.model;}}")
            } else {
                format!("if({bound}n.value!==n.model){{{clear_end}n.value=n.model;}}")
            }
        } else if values {
            format!("if({bound}({force}n.value!==(n._painted??n.model))){{{clear_end}{write_value}{range}{shown}}}")
        } else {
            String::new()
        };
        #[rustfmt::skip]
        let supersede = if text_offer && !input_writes {
            let text_field = pick(self.other_rows, "n._control===2&&");
            format!("if({text_field}n._offer&&n._reading===undefined&&!n.composing&&!n._hold)controlRetire(n);")
        } else { String::new() };
        let shape_arg = pick(self.other_rows, ",shape");
        let same_shape = pick(self.other_rows, "&&!shape");
        let replay = pick(self.presses, "if(n._replay)return;");
        let publish_repair = if adopting && self.startup_restore && (self.checked || self.select) {
            include_str!("control/quiet-publish.js")
                .lines()
                .map(str::trim)
                .collect::<String>()
        } else {
            "controlRepair(n,true);".to_owned()
        };
        let writer = format!(
            "function controlRepair(n,write=false){{{replay}{postpone}{click}{select}{checked}{paint}}}\
             function controlPublish(n,value{shape_arg}){{{work}n.model=value;{supersede}if(n._reading===value{same_shape}){{{clear_owed}{record}return}}{invalidate}{publish_repair}}}"
        );
        let offer = pick(self.change, "function controlOffer(n,p){n._offer=p;if(p)controlOffers.add(n);else controlOffers.delete(n);}function controlRetire(n){if(n._offer){n._ended=n._edit;controlOffer(n,null);}}");
        let retire = pick(self.change, "controlRetire(n);");
        let end = if !text_only {
            format!("function controlEnd(n){{{retire}controlRepair(n);}}")
        } else {
            String::new()
        };
        let lone = if self.change_only_text {
            let text_field = pick(self.other_rows, "n._control===2&&");
            format!("if(input&&{text_field}!n._input&&n._change&&document.activeElement!==n){{controlOffer(n,null);const edit=n._edit,out=controlRun(n,{{type:'change',stopPropagation(){{}}}},n._change,p);n._ended=edit;queueMicrotask(()=>{{if(n._ended===edit)n._ended=undefined;}});return out;}}")
        } else {
            String::new()
        };
        let lone = if hold {
            lone.replace(
                "controlRun(n,{type:'change',stopPropagation(){}},n._change,p)",
                "controlSend(n,'change',p)",
            )
        } else {
            lone
        };
        let hold_in_run = if hold {
            let owed = pick(!input_writes, "else if(e.type==='change')n._owed=false;");
            format!("if(n._hold&&n._hold!==snapshot&&!(n.composing&&n._heard===n.value)){{if(document.hidden)return 'Dropped';n._hold=false;if(e.isComposing)n.composing=true;{owed}}}")
        } else {
            String::new()
        };
        let door = self.door(text_only);
        let door = if hold && !door.is_empty() {
            format!("if(!e.early){{{door}}}")
        } else {
            door
        };
        #[rustfmt::skip]
        let events = self.readers.then(|| compact_parts(include_str!("control/events.js"), &[
                ("retire", &format!("{offer}{end}")),
                ("argument", if restore { ",run,snapshot" } else { pick(!text_only, ",run") }),
                ("door", &door),
                ("checked", pick(self.checked, "n.type==='checkbox'?{checked:n.checked}:")),
                ("bounds", pick(self.range, ",step:n.step,min:n.min,max:n.max")),
                ("input", &format!("{hold_in_run}{}", if text_only { "" } else if self.text { "const input=e.type==='input'||e.type==='compositionend';" } else { "const input=e.type==='input';" })),
                ("payload", if text_only { "const p=snapshot??controlRead(n);" } else if self.change {
                    "const change=e.type==='change';if(change&&n._ended!==undefined&&n._ended===n._edit){if(n._cancel!==n._edit)controlRepair(n);return 'Dropped'}const p=input||change?snapshot??(n._offer&&change?n._offer:controlRead(n)):null;"
                } else if restore { "const p=input?(snapshot??controlRead(n)):null;" } else { "const p=input?controlRead(n):null;" }),
                ("compose", if text_only { "if(n.composing){if(n._heard===p.value)return;n._heard=p.value;}" } else { pick(self.text, "if(input&&n.composing){if(n._heard===p.value)return;n._heard=p.value;}") }),
                ("edit", pick(self.change || self.click, "if(input)n._edit=(n._edit||0)+1;")),
                ("lone", &lone),
                ("offer", if text_only { "" } else if self.change { include_str!("control/offer.js") } else { "n._shown=p;" }),
                ("click-start", pick(self.click, "const click=e.type==='click'&&n._reader,edit=n._edit;n._click=click;")),
                ("reading", if text_only { "p.value" } else if self.checked { "p===n._shown?p?.checked??p?.value:undefined" } else { "p===n._shown?p?.value:undefined" }),
                ("deliver", &self.delivery(text_only)),
                ("click-end", pick(self.click, "n._click=false;if(click)setTimeout(()=>{if(r.contains(n)&&edit===n._edit)controlRepair(n)},0);else ")),
                ("finally-repair", &self.present_repair(text_only, pick(self.change, "&&!(n._offer&&!run)"))),
        ])).transpose()?.unwrap_or_default();
        #[rustfmt::skip]
        let choices = self.select.then(|| compact_parts(include_str!("select.js"), &[
                ("default", pick(self.select_default, "if(!o.disabled&&!c.has())c.set(undefined,i);")),
                ("disabled", pick(self.select_default, "n.disabled&&n.model===undefined?0:")),
                ("shown", shown),
        ])).transpose()?.unwrap_or_default();
        let observed = pick(self.routed && self.presses, OBSERVED_INPUT);
        let editor_input = self.editor_input("", observed);
        let prior = pick(
            self.change_only_text,
            "n._before=n.value;n._prior=n._offer;",
        );
        let clear_prior = pick(self.change_only_text, "n._prior=null;");
        let change_payload = pick(
            self.change_only_text,
            "||n._change&&!n._input&&value!==n._before&&n._offer?.value!==value",
        );
        let restore_prior = pick(
            self.change_only_text,
            "if(n._change&&!n._input&&value===n._before&&!n._retired&&r.contains(n))controlOffer(n,n._prior);n._prior=null;",
        );
        let commit = if self.text {
            format!("const value=n.value;if(n._input&&n._heard!==value{change_payload})controlRun(n,e,n._input,{{value}});{restore_prior}")
        } else {
            String::new()
        };
        let retire = pick(text_offer, "if(value!==n.model)controlRetire(n);");
        let has_debt = !input_writes && (hold || text_offer || self.editable);
        let debt = if has_debt {
            if self.text {
                format!("if(n._owed){{n._owed=false;{retire}controlRepair(n);}}else{{")
            } else {
                format!("if(n._owed){{n._owed=false;{retire}controlRepair(n);}}")
            }
        } else {
            String::new()
        };
        let read = pick(self.editable, "if(n._input||n._change)");
        let awaited = pick(self.change_only_text, "if(!n._offer||n._input)");
        let settle = if self.text {
            if has_debt {
                format!("{read}{awaited}controlRepair(n);}}")
            } else {
                format!("{read}{awaited}controlRepair(n);")
            }
        } else {
            String::new()
        };
        let end_mark = pick(self.text, "n._ending=n.value;");
        let hold_clear = pick(hold, "n._hold=false;");
        let hold_events = if hold {
            "n.addEventListener('keyup',e=>{if(!e.isComposing)controlRelease(n);});n.addEventListener('blur',()=>{if(!document.hidden)controlRelease(n);});"
        } else {
            ""
        };
        let release_retire = pick(
            text_offer,
            "if(n._offer&&n._offer.value!==n.model)controlRetire(n);",
        );
        let share_settle =
            hold && text_offer && !input_writes && !self.other_rows && !self.editable;
        // Only a field that can leave the page is asked whether it has.
        let live_helper = share_settle && self.removable;
        let gone = if live_helper {
            "!controlLive(n)"
        } else {
            "n._retired||!r.contains(n)"
        };
        let (start_live, end_live) = if self.removable {
            (
                format!("if({gone})return;"),
                format!("if({gone}){{n.composing=false;{clear_prior}return;}}"),
            )
        } else {
            (String::new(), String::new())
        };
        let settle = if share_settle {
            "controlSettle(n,value);".into()
        } else {
            settle
        };
        let debt = if share_settle { String::new() } else { debt };
        let hold_helper = if input_writes && hold {
            format!(
                "function controlRelease(n){{if(n._hold{}){{n._hold=false;controlRepair(n);}}}}",
                pick(self.removable, "&&!n._retired&&r.contains(n)")
            )
        } else if share_settle {
            let needed = if self.change_only_text {
                "owed||!n._offer||n._input"
            } else {
                "true"
            };
            let settle = if needed == "true" {
                "controlRepair(n);".into()
            } else {
                format!("if({needed})controlRepair(n);")
            };
            format!("function controlSettle(n,value){{const owed=n._owed;n._owed=false;if(owed&&value!==n.model)controlRetire(n);{settle}}}\
                     function controlRelease(n){{if(n._hold{}){{n._hold=false;controlSettle(n,n._offer?.value);}}}}", pick(live_helper, "&&controlLive(n)"))
        } else if hold {
            format!(
                "function controlRelease(n){{if(!n._hold{})return;n._hold=false;if(n._owed){{n._owed=false;{release_retire}controlRepair(n);}}else {awaited}controlRepair(n);}}",
                pick(self.removable, "||n._retired||!r.contains(n)")
            )
        } else {
            String::new()
        };
        #[rustfmt::skip]
        let editor = (self.text || self.editable).then(|| compact_parts(include_str!("control/editor.js"), &[
            ("editor-input", &editor_input),
            ("ime", self.retire_ime(adopting)),
            ("start-live", &start_live),
            ("end-live", &end_live),
            ("hold-start", hold_clear),
            ("hold-end", pick(hold, "if(n._hold?.value!==n.value)n._hold=false;")),
            ("prior", &format!("{}{prior}", pick(self.text, if self.routed { "n._ending=false;n._heard=n.value;" } else { "n._ending=false;n._heard=undefined;" }))),
            ("commit", &commit),
            ("debt", &debt),
            ("settle", &settle),
            ("end-mark", end_mark),
            ("blur", &if text_offer {
                format!("n.addEventListener('focus',controlNextEdit);n.addEventListener('blur',()=>{{if(n._offer{})controlEnd(n);}});", pick(self.removable, "&&!n._retired&&r.contains(n)"))
            } else {
                String::new()
            }),
        ])).transpose()?.unwrap_or_default();
        let early_activate = if hold && adopting {
            let discrete = pick(
                self.other_rows,
                "if(n._control!==2){queue(()=>controlPublish(n,n.model,shape));return}",
            );
            let bound = pick(self.unbound_text, "if(value!==undefined)");
            let writable = pick(self.editable, "if(!cold&&!n.readOnly)return;");
            let all_read = self.all_read();
            let closed = self.closed();
            let sampled = [(closed.is_some(), "!disabled"), (!all_read, "reader")];
            let sampled = facts::tested(&sampled, "&&", "");
            let input = if self.input {
                format!("if(input){{const out=controlSend(n,'input',p,input);if(out!=='CommitRefused'&&n._hold===p&&{}){{n._hold=false;controlRepair(n);}}}}",self.accepted_input())
            } else {
                String::new()
            };
            let change = pick(
                self.change,
                "if(change&&!held)controlSend(n,'change',p,change);",
            );
            let capture = format!(
                "{}{}",
                pick(self.input, "const input=n._input;"),
                pick(self.change, "const change=n._change;")
            );
            let offer = pick(
                self.change_only_text,
                "if(held&&!n._input&&n._change){p.edit=n._edit=(n._edit||0)+1;controlOffer(n,p);}",
            );
            compact_parts(
                include_str!("control/adopt.js"),
                &[
                    ("list", self.local_queue().0),
                    ("queue", self.stage()),
                    ("drain", self.local_queue().1),
                    ("discrete", discrete),
                    ("capture", &capture),
                    (
                        "disabled",
                        &closed.map_or_else(String::new, |closed| {
                            format!("disabled=n.matches('{closed}'),")
                        }),
                    ),
                    ("or-disabled", pick(closed.is_some(), "||disabled")),
                    (
                        "samples",
                        &if self.presses {
                            format!("{sampled}readers.set(n,{{p,run:deliver}});")
                        } else {
                            String::new()
                        },
                    ),
                    ("remember", self.remember_restoration()),
                    ("reader", pick(!all_read, ",reader=n._input||n._change")),
                    ("held-reader", pick(!all_read, "reader&&")),
                    ("unread", pick(!all_read, "||!reader")),
                    ("bound", bound),
                    ("writable", writable),
                    ("release", hold_events),
                    ("input", &input),
                    ("change", change),
                    ("offer", offer),
                ],
            )?
        } else {
            String::new()
        };
        #[rustfmt::skip]
        let script = [
            pick(self.range_reader, include_str!("range-number.js")),
            pick(self.text_writer, include_str!("control/textarea.js")),
            &choices,
            pick(live_helper, "function controlLive(n){return !n._retired&&n.isConnected&&r.contains(n);}"),
            &editor,
            &hold_helper,
            pick(self.range_cancel || self.text && self.change, "function controlNextEdit(){this._edit=(this._edit||0)+1;this._cancel=undefined;}"),
            pick(self.range_cancel || self.select_change, include_str!("control/gesture.js")),
            pick(hold, "function controlSend(n,type,p,early){return controlRun(n,{type,early,stopPropagation(){}},early||n['_'+type],p);}"),
            &writer, &events, &early_activate,
        ].concat();
        Ok(owned(&script).into_owned())
    }

    pub(crate) fn retire(&self) -> &'static str {
        pick(
            self.unread,
            "r.removeEventListener('input',controlObserve,true);",
        )
    }

    fn retire_ime(&self, adopting: bool) -> &'static str {
        pick(self.cold_ime && adopting && !self.presses, RETIRE_IME)
    }

    fn stage(&self) -> &'static str {
        if self.presses {
            "staged.set(n,run)"
        } else {
            "(controlEarly??=[]).push([n,run])"
        }
    }

    fn local_queue(&self) -> (&'static str, &'static str) {
        if self.presses {
            ("", "")
        } else {
            // With more than one control the held field's delivery is last.
            (
                "let controlEarly;",
                if self.many {
                    "function controlActivate(refused){const items=controlEarly;controlEarly=null;if(items)for(const [,run] of items.sort(([a],[b])=>!!a._hold-!!b._hold))run(refused);}"
                } else {
                    "function controlActivate(refused){const items=controlEarly;controlEarly=null;if(items)for(const [,run] of items)run(refused);}"
                },
            )
        }
    }

    fn remember_restoration(&self) -> &'static str {
        pick(self.routed, "if(document.readyState!=='complete'&&performance.getEntriesByType('navigation')[0]?.type==='back_forward')n._restored=p.value;")
    }

    fn accepted_input(&self) -> &'static str {
        if self.freeze_gestures {
            "(n.model===p.value||n.hasAttribute('data-gesture-slot'))"
        } else {
            "n.model===p.value"
        }
    }

    pub(crate) fn restores_at_startup(&self) -> bool {
        self.input || self.change
    }

    #[rustfmt::skip]
    pub(crate) fn bootstrap(&self, startup: bool, choices: bool) -> Result<String, String> {
        if self.ordinary { return self.ordinary_bootstrap(startup); }
        admission::writer();
        let gestures = self.routed && (self.presses || choices);
        if self.input_text() && !startup && !gestures {
            return Ok(self.text_history());
        }
        let unread = pick(self.unread, "const controlObserve=e=>{const n=e.target;if(n._control===1&&!n._reader)controlRepair(n)};r.addEventListener('input',controlObserve,true);");
        let restore = self.input || self.change;
        let select = pick(self.select, "n.localName==='select'?(n._choices?n.options[n._choices.get(n.model)??0]?.value:n.model):");
        let range = pick(self.range, "n._painted??");
        let bound = pick(self.unbound_text, "if(n._control===2&&n.model===undefined)continue;");
        let early = startup && restore;
        let observation = if early {
            "const p=snapshots?snapshots.get(n):controlRead(n);if(!p||snapshots&&n._control===2)continue;"
        } else {
            "const p=controlRead(n);"
        };
        let held = pick(self.activates_early(), "&&(!n._hold||p.value!==n._hold.value)");
        let consumed = pick(self.activates_early() && self.routed, CONSUMED_RESTORATION);
        let declined = pick(gestures && self.presses, "if(n._declined){if(n._declined[0]===p.value&&n._declined[1]===n.model)continue;delete n._declined;}");
        let offered = pick(gestures && self.change, "if(n._offer&&(p.checked??p.value)===(n._offer.checked??n._offer.value))continue;");
        let all_read = self.all_read();
        let [order, queue, last] = self.return_order();
        let shown = if self.checked { "(p.checked??p.value)" } else { "p.value" };
        let read = format!("{bound}{observation}{declined}{consumed}{offered}if({shown}!==({select}{range}n.model){held}){queue}");
        let read = if !restore {
            String::new()
        } else if all_read {
            read
        } else {
            format!("if(n._input||n._change){{{read}continue;}}")
        };
        let deliver = if restore {
            let send = self.activates_early() && !self.input_text();
            let input = if send { pick(self.input, "if(n._input)controlSend(n,'input',p);") } else { pick(
                self.input,
                "if(n._input)controlRun(n,{type:'input',stopPropagation(){}},n._input,p);",
            ) };
            let change = if send {pick(self.change, "if(n._change)controlSend(n,'change',p);")} else {pick(
                self.change,
                "if(n._change)controlRun(n,{type:'change',stopPropagation(){}},n._change,p);",
            ) };
            let observed = pick(gestures && self.text && self.input, "if(n._control===2)n._observed=e?.type==='input'&&e.target===n?e:p.value;");
            format!("{last}for(const [n,p] of pending){{{observed}{input}{change}}}")
        } else {
            String::new()
        };
        let targets = if self.textarea { "input,select,textarea" } else { "input,select" };
        let open = if early {
            let before = pick(choices, "r._before?.has(n)?null:");
            format!("let controlRestored;function captureControls(){{{}controlRestored=new Map();for(const n of r.querySelectorAll('{targets}'))controlRestored.set(n,{before}controlRead(n));}}function controlSnapshot(e,nodes){{",pick(choices || self.presses,"r._sample?.();"))
        } else if gestures {
            "function controlSnapshot(e,nodes){".into()
        } else {
            "addEventListener('pageshow',e=>{".into()
        };
        let quiet = pick(early && (self.checked || self.select), include_str!("control/quiet-start.js"));
        let open = quiet.lines().map(str::trim).collect::<String>() + &open;
        let click_read = pick(self.click && gestures,
            "if(e?.type==='click'&&n._control===1&&n===e.target.closest?.('[data-control-press]'))continue;");
        // The gesture argument and its reader use the same property sample.
        // Gather all arguments before delivering any field's observation.
        let (argument, read) = if self.freeze_gestures {
            let argument = "const slot=n.dataset.gestureSlot;let shown;if(e?._fields&&slot!==undefined){shown=controlRead(n);e._fields.set(+slot,n.type==='range'?Number(shown.value):shown.checked??shown.value);}";
            let argument = if restore { argument } else {
                "const slot=n.dataset.gestureSlot;if(e?._fields&&slot!==undefined)e._fields.set(+slot,n.type==='checkbox'?n.checked:n.type==='range'?n.valueAsNumber:n.value);"
            };
            (argument,read.replace("controlRead(n);", "(shown??controlRead(n));"))
        } else { ("",read) };
        let read = argument.to_owned() + click_read + &read;
        let restored = self.selected.then(|| compact_parts(include_str!("control-snapshot.js"), &[
            ("snapshot-open", &open),
            ("snapshot-guard", if gestures {
                "if(hidden||e?.persisted||e?.type==='pageshow'&&performance.getEntriesByType('navigation')[0]?.type!=='back_forward')return;"
            } else if early {
                "if(hidden||e?.persisted||performance.getEntriesByType('navigation')[0]?.type!=='back_forward')return;"
            } else {
                "if(hidden||e.persisted||performance.getEntriesByType('navigation')[0]?.type!=='back_forward')return;"
            }),
            ("snapshot-start", &format!("{}{}", pick(early,
                "if(adoption){captureControls();return;}const snapshots=controlRestored;"),
                pick(restore, order))),
            ("snapshot-close", if early || gestures { "}addEventListener('pageshow',controlSnapshot);" } else { "});" }),
            ("snapshot-read", &read),
            ("snapshot-repair", if restore && all_read { "" } else if gestures { "if(!e||e.type==='pageshow')controlRepair(n);" } else { "controlRepair(n);" }),
            ("snapshot-targets", &format!("{}r.querySelectorAll('{targets}')",pick(gestures,"nodes??"))),
            ("snapshot-deliver", &deliver),
        ])).transpose()?.unwrap_or_default();
        let freeze_work = pick(self.development, "$work.controlFreezeVisits=($work.controlFreezeVisits||0)+1;");
        let shared = pick(self.routed, "r._controlOffers??=");
        let kept = if self.change {
            format!("const controlOffers={shared}new Set();addEventListener('pagehide',e=>{{if(!hidden&&e.persisted)for(const n of controlOffers){{{freeze_work}controlEnd(n);}}}});")
        } else {
            String::new()
        };
        let observations = pick(gestures, include_str!("control/observe.js"));
        let gesture_events = if self.text || self.editable {
            "['pointerdown','keydown','beforeinput','compositionstart','compositionend','click','submit']"
        } else {
            "['pointerdown','keydown','click','submit']"
        };
        let peers = if self.other_rows && !self.gesture_targets.is_empty() {
            "if(n._control===1){controlSnapshot(e,[...controlFields()].filter(other=>other!==n));return;}".to_owned()
        } else { String::new() };
        let observations = observations.replace("/*control.gesture-events*/", gesture_events)
            .replace("/*control.choice-peers*/", &peers)
            .replace("/*control.fields*/", if self.gesture_targets.is_empty() { "[]" } else { "controlFields()" })
            .replace("/*control.arguments*/",if self.freeze_gestures {
                "if(e.type==='submit'&&enterFields){e._fields=enterFields;enterFields=null;return;}if(e.type==='click'||e.type==='submit')e._fields=new Map();else if(e.type==='keydown'&&e.key==='Enter')enterFields=e._fields=new Map();"
            } else {pick(self.submit,"if(e.type==='submit'&&enterFields)return;if(e.type==='keydown')enterFields=e.key==='Enter';")})
            .replace("/*control.enter*/",pick(self.freeze_gestures || self.submit,"let enterFields;"))
            .replace("/*control.forget-enter*/",pick(self.freeze_gestures || self.submit,"enterFields=null;"));
        let observations = observations.lines().map(str::trim).collect::<String>();
        // The fields a gesture can read are found once and kept as their rows are recorded:
        // an event reads that list and queries nothing.
        let fields = if gestures && !self.gesture_targets.is_empty() {
            format!("r._fields=new Set([{}]);r._fieldNodes=new Set(r.querySelectorAll('{}'));function controlFields(){{for(const n of r._fieldNodes)if(!r.contains(n))r._fieldNodes.delete(n);return r._fieldNodes;}}", self.gesture_keys, self.gesture_targets)
        } else { String::new() };
        let observations = fields + &observations;
        let observations = if gestures && !self.text && !self.editable && !self.freeze_gestures {
            format!("if(performance.getEntriesByType('navigation')[0]?.type==='back_forward'){{{observations}}}")
        } else {
            observations
        };
        let parsed = pick(gestures && !early, "if(performance.getEntriesByType('navigation')[0]?.type==='back_forward'){const parsed=()=>setTimeout(()=>setTimeout(()=>controlSnapshot()));if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',parsed,{once:true});else parsed();}");

        Ok(owned(&format!("{unread}{restored}{observations}{parsed}{kept}")).into_owned())
    }

    #[rustfmt::skip]
    pub(crate) fn rows(&self, retire: &str, conditional: bool) -> RowHooks {
        if self.ordinary { return self.ordinary_rows(retire, conditional); }
        admission::writer();
        let retire = format!("{}{retire}", pick(self.drops_controls(), "controlDrop(node);"));
        let mut hooks = RowHooks { retire, control_drop: self.drops_controls(), retired_events: self.retired_events, control_dispatch: self.event_dispatch(), ordered: true, ..RowHooks::default() };
        let textarea = pick(self.textarea, "if(name==='value'&&row.tag==='textarea'){if(fresh)node.defaultValue=value;continue;}");
        if !self.selected {
            hooks.attrs.insert_str(0, textarea);
            return hooks;
        }
        hooks.press = if hooks.control_dispatch == Some(true) { "controlRun(node,e,e=>node._press(e))" } else { "node._press(e)" };
        hooks.click = "if(!row.control||row.event?.[0]==='click')";
        // Leave the focused subtree in place. Later rows can move around it.
        hooks.stable_focus = self.text_rows && conditional;

        if self.input_text() {
            hooks.attrs.push_str(textarea);
            self.text_rows(&mut hooks);
            return hooks;
        }
        let choices = pick(self.select, "if(node.localName==='select'&&node._options!==row.children){node._options=row.children;node._choices=null;node._bounds=true;}");
        let shape = if self.select || self.range { "node._bounds" } else { "false" };
        let select = pick(self.select, "node.localName==='select'?row.attrs.value:");
        let checked = pick(self.checked, "node.type==='checkbox'?row.attrs.checked!=null:");
        let value = format!("{select}{checked}String(row.attrs.value??'')");
        let unbound_line = self.single_line() && self.unbound_text;
        let value = if unbound_line {
            "row.attrs.value===undefined?undefined:String(row.attrs.value)".into()
        } else if self.textarea {
            format!("node.localName==='textarea'?String(row.attrs.value??'').replace(/\\r\\n?/g,'\\n'):{value}")
        } else {
            value
        };
        let listen = pick(self.readers || self.editable, "controlListen(node,row);");
        let clear_bounds = pick(self.range || self.select, "node._bounds=false;");
        let bound = if unbound_line { "value!==undefined&&" } else { pick(self.unbound_text, "(row.control===1||row.attrs.value!==undefined)&&") };
        let early_read = if self.activates_early() {
            let early_val = if self.unbound_text && !unbound_line {
                "row.control===2&&row.attrs.value===undefined?undefined:value"
            } else {
                "value"
            };
            format!("if(adopting)controlAdopt(node,{early_val},{shape});else ")
        } else {
            String::new()
        };
        let bind = format!("node._control=row.control;{listen}");
        let (before, after) = if self.activates_early() { (bind.as_str(), "") } else { ("", bind.as_str()) };
        let (changed, argument) = if self.select || self.range { ("(node.model!==value||node._bounds)", ",node._bounds") } else { ("node.model!==value", "") };
        let draft = pick(self.single_line() && self.editable && !self.text,
            "if(!fresh&&!node._control&&!node.readOnly&&node.value!==node.defaultValue)node.model=value;else ");
        let record = |early_read: &str| if self.select && !self.checked && !self.range && !self.calendar && !self.text_rows {
            format!("const shape=node._options!==row.children;if(shape){{node._options=row.children;node._choices=null;}}const value=row.attrs.value;if(node.model!==value||shape)controlPublish(node,value,shape);node._control=row.control;{listen}")
        } else if !self.text_rows {
            format!("{choices}const value={value};if({bound}(node.model!==value||{shape}))controlPublish(node,value,{shape});{bind}{clear_bounds}")
        } else {
            format!("{choices}const value={value};{before}{early_read}{draft}if({bound}{changed})controlPublish(node,value{argument});{after}{clear_bounds}")
        };
        let disabled = pick(self.change, "if(name==='disabled'&&value!==null&&!node.disabled&&node._offer)controlEnd(node);");
        let bounds = pick(self.range, "if(node.type==='range'&&(name==='min'||name==='max'||name==='step')&&node.getAttribute(name)!==String(value))node._bounds=true;");
        let enable = pick(self.select_default, "if(name==='disabled'&&node.localName==='select'&&node.disabled===(value===null))node._options=null;");
        let checked = pick(self.checked, "||name==='checked'");
        let value_attr = if self.text_reader_only() { "!fresh&&name==='value'".into() } else { format!("(name==='value'{checked})&&!fresh") };
        let attrs = format!("{textarea}if(row.control){{if({value_attr})continue;{disabled}{bounds}{enable}}}");
        hooks.attrs = attrs;
        self.row_record(&mut hooks, &early_read, &value, record);

        let editable = pick(self.editable, "if(n._control===2&&!n.readOnly)controlEditor(n);");
        if self.text_reader_only() {
            hooks.listeners.push_str(&format!("function controlListen(n,row){{n._input=row.events?.[0]?.press||row.press;if(n._input)controlEditor(n);{editable}}}"));
        } else if self.readers {
            let editor = pick(self.text, "if(n._control===2)controlEditor(n);else ");
            let gesture = pick(self.range_cancel, "if(n.type==='range'&&n._change){n.onpointerdown=controlNextEdit;n.onpointercancel=()=>controlCancel(n)}");
            let escape = pick(self.select_change, "if(n.localName==='select'&&n._change)n.onkeydown=e=>{if(e.key==='Escape'&&n._offer)controlCancel(n)};");
            let mut change = if self.change {
                let blur = pick(self.other_rows, "if(n._control===1)n.onblur=()=>{if(n._offer)controlOffer(n,null)};");
                format!("n._change=events?.find(e=>e.event[0]==='change')?.press||(row.event?.[0]==='change'?row.press:null);if(n._change){{n.onchange=e=>controlRun(n,e,n._change);{blur}}}")
            } else { String::new() };
            let mut input = pick(self.input, "n._input=events?.find(e=>e.event[0]==='input')?.press||(!row.event&&!events||row.event?.[0]==='input'?row.press:null);");
            let mut lookup = "const events=row.events;";
            let known_input = self.reader.and_then(text::Reader::input);
            let direct;
            if self.input && self.change && !self.other_rows {
                let change_door = "if(n._change)n.onchange=e=>controlRun(n,e,n._change);";
                if !self.text_multi {
                    lookup = "const kind=row.event?.[0]??'input';";
                    input = "n._input=kind==='input'?row.press:null;";
                    change = format!("n._change=kind==='change'?row.press:null;{change_door}");
                } else if let Some(door) = known_input {
                    direct = format!("n._input={door};");
                    input = &direct;
                    lookup = "";
                    change = format!("n._change=row.events?.find(e=>e.event[0]==='change')?.press;{change_door}");
                } else {
                    lookup = "const reader=kind=>row.events?row.events.find(e=>e.event[0]===kind)?.press:(row.event?.[0]??'input')===kind?row.press:null;";
                    input = "n._input=reader('input');";
                    change = format!("n._change=reader('change');{change_door}");
                }
            }
            let attach = if !self.other_rows {
                let draft = pick(self.editable, "||!n.readOnly");
                if self.reader.and_then(text::Reader::input).is_some() { "controlEditor(n);".into() }
                else { format!("if(n._input||n._change{draft})controlEditor(n);") }
            } else {
                format!("n._reader=n._input||n._change;if(n._reader&&!n.oninput){{{editor}n.oninput=e=>controlRun(n,e,n._input);{gesture}{escape}}}{editable}")
            };
            hooks.listeners.push_str(&format!("function controlListen(n,row){{{lookup}{input}{change}{attach}}}"));
        } else if self.editable {
            hooks.listeners.push_str(&format!("function controlListen(n,row){{{editable}}}"));
        }
        let targets = if self.single_line() {
            "'input'"
        } else if self.textarea {
            "'input,select,textarea'"
        } else {
            "'input,select'"
        };
        let drop_composing = pick(self.text || self.editable, "c.composing=false;");
        let drop_offer = pick(self.change, "controlOffer(c,null);");
        let drop_prior = pick(self.change_only_text, "c._prior=null;");
        let drop_hold = pick(self.activates_early(), "c._hold=false;");
        let drop_owed = pick(
            self.activates_early() || self.text && self.change || self.editable,
            "c._owed=false;",
        );
        let clear_node = if self.text_rows && !self.other_rows {
            // A retired editor cannot deliver or repair. Only its externally retained offer needs unlinking.
            format!("c._retired=true;{drop_offer}")
        } else {
            format!("c._retired=true;{drop_composing}{drop_hold}{drop_owed}{drop_prior}{drop_offer}")
        };
        if self.drops_controls() {
            hooks.listeners.push_str(&format!(
                "function controlDrop(n){{for(const c of n._control?[n]:n.firstElementChild?n.querySelectorAll({targets}):[])if(c._control){{{clear_node}}}}}"
            ));
        }
        if self.change && self.routed {
            hooks.listeners.push_str(&format!("function controlInside(n,run){{if(n._offer)run(n);for(const c of n.querySelectorAll({targets}))if(c._offer)run(c);}}"));
        }
        hooks
    }

    fn row_record(
        &self,
        hooks: &mut RowHooks,
        adoption: &str,
        value: &str,
        body: impl Fn(&str) -> String,
    ) {
        let record = body(adoption);
        if self.activates_early() || self.adopt_discrete || self.continuation && self.text_rows {
            hooks.binding = format!("function controlRow(node,row,fresh,adopting){{{record}}}");
            if self.continuation {
                let (setup, retained) = if self.activates_early() {
                    let staged = format!("if(source&&!node._control&&!fresh){{const pending={{}};controlEarly.push([pending,{value}]);coldModels.set(node,pending);return;}}const pending=coldModels.get(node);if(pending){{if('model'in pending)node.model=pending.model;coldModels.delete(node);}}");
                    (
                        "let controlEarly=[];const coldModels=new WeakMap();",
                        staged
                            + &body(
                                "if(controlEarly&&!fresh){controlEarly.push([node,value]);}else ",
                            ),
                    )
                } else {
                    (
                        "",
                        "if(source&&!node._control&&!fresh)return;".to_owned() + &body(""),
                    )
                };
                hooks.rebind = Some(format!(
                    "{setup}function controlRow(node,row,fresh){{{retained}}}"
                ));
            }
            hooks.record = "if(row.control)controlRow(node,row,fresh);".into();
        } else {
            hooks.record = format!("if(row.control){{{record}}}");
        }
        if self.routed && !self.gesture_keys.is_empty() {
            hooks.record.push_str(
                "if(row.control&&r._fields?.has(node.dataset.k))r._fieldNodes.add(node);",
            );
        }
    }
}

fn compact_parts(template: &str, parts_: &[(&str, &str)]) -> Result<String, String> {
    Ok(parts(template, parts_)?
        .lines()
        .map(str::trim_start)
        .collect())
}

fn pick(needed: bool, script: &'static str) -> &'static str {
    if needed {
        script
    } else {
        ""
    }
}

#[cfg(test)]
#[path = "control_hooks_tests.rs"]
mod tests;
