//! Single-line controls share the offered-change path when a change is awaited.
//! An input reader can settle directly against its last published string.
use super::{compact_parts, facts::tested, owned, pick, Hooks, RowHooks};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Reader {
    Single,
    Multi(usize),
    Either(usize),
    Absent,
    Mixed,
}

impl Reader {
    pub(super) fn join(self, other: Self) -> Self {
        use Reader::{Either, Mixed, Multi, Single};
        match (self, other) {
            (a, b) if a == b => a,
            (Single, Multi(i) | Either(i)) | (Multi(i) | Either(i), Single) => Either(i),
            (Multi(i), Either(j)) | (Either(i), Multi(j)) if i == j => Either(i),
            _ => Mixed,
        }
    }

    pub(super) fn input(self) -> Option<String> {
        match self {
            Self::Single => Some("row.press".into()),
            Self::Multi(i) => Some(format!("row.events[{i}].press")),
            Self::Either(i) => Some(format!("row.events?row.events[{i}].press:row.press")),
            _ => None,
        }
    }
}

impl Hooks {
    pub(super) fn text_writer_script(&self) -> String {
        pick(self.text_writer, include_str!("textarea.js"))
            .lines()
            .map(str::trim_start)
            .collect()
    }

    pub(super) fn single_line(&self) -> bool {
        !self.ordinary && self.text_rows && !self.other_rows && !self.managed_textarea
    }

    pub(crate) fn input_text(&self) -> bool {
        self.single_line() && self.text && !self.change && !self.editable
    }

    /// Takes from a cold document whose controls are `known` whether it mounts anything activation
    /// adopts: a text field that is read on an admitted page, any managed control on a page
    /// outside admission. Where it mounts none, every control the writer meets is mounted fresh
    /// and takes no early input.
    pub(crate) fn fresh_only(&mut self, known: bool, cold: super::ColdControls) {
        let adopted = cold.mounted_reader || self.ordinary && cold.mounted;
        self.fresh_only = known && !adopted;
    }

    /// Whether a removed row retires its controls here: where the event retirement does not
    /// already mark them.
    pub(crate) fn drops_controls(&self) -> bool {
        self.retires() && !(self.input_text() && self.retired_events)
    }

    pub(super) fn text_activation(&self, adopting: bool) -> Result<String, String> {
        if !self.input_text() {
            return self.shared_activation(adopting);
        }
        let early = self.activates_early();
        let guard = pick(self.unbound_text, "n.model!==undefined&&");
        let visits = pick(
            self.development,
            "$work.controlVisits=($work.controlVisits||0)+1;",
        );
        let hold = pick(early, "&&!n._hold");
        let clear = pick(early, "n._hold=false;");
        let release = pick(early && adopting, "function textHold(n,p){n._hold=p;const release=()=>{if(n._hold&&!document.hidden){n._hold=false;controlRepair(n);}};n.addEventListener('keyup',e=>{if(!e.isComposing)release();});n.addEventListener('blur',release);}");
        let resume = pick(
            early,
            "if(n._hold&&e){if(document.hidden)return 'Dropped';n._hold=false;if(e.isComposing)n.composing=true;}",
        );
        let plain = pick(self.general_events, "if(!n._control)return run(e);");
        let all_read = self.all_read();
        // A press on any node shares this door where the field has an event besides `input`,
        // so the door then stays whole: a button can leave a page whose field cannot.
        let shared = self.general_events;
        let left = "n._retired||!r.isConnected||!r.contains(n)";
        let gone = [
            (!all_read || shared, "!run"),
            (self.removable || shared, left),
        ];
        let gone = tested(&gone, "||", "return 'Dropped';");
        let live = pick(self.removable, "if(!n._retired)");
        let closed = self.closed();
        let open = closed.map_or_else(String::new, |closed| format!("!n.matches('{closed}')"));
        let mut runtime = self.text_writer_script();
        runtime.push_str(&compact_parts(
            include_str!("text.js"),
            &[
                ("gone", &gone),
                ("blocked", &self.blocked()),
                ("live", live),
                ("retired", pick(self.removable, "||n._retired")),
                ("replay", pick(self.presses, "!n._replay&&")),
                (
                    "repaint",
                    pick(
                        early && self.routed && self.text_node.is_none(),
                        "delete n._restored;",
                    ),
                ),
                ("write", self.write_value()),
                ("guard", guard),
                ("hold", hold),
                ("work", visits),
                ("plain", plain),
                ("detail", pick(self.input_detail, "raw:e,field:n,")),
                ("resume", resume),
                (
                    "heard",
                    if self.general_events {
                        "if(p&&n.composing)n._heard=p.value;"
                    } else {
                        "if(n.composing)n._heard=p.value;"
                    },
                ),
                ("start", clear),
                (
                    "observed",
                    pick(self.routed && self.presses, super::OBSERVED_INPUT),
                ),
                ("initial", if self.routed { "n.value" } else { "undefined" }),
                (
                    "end",
                    pick(early, "if(n._hold?.value!==n.value)n._hold=false;"),
                ),
                ("ime", self.retire_ime(adopting)),
                ("release", release),
            ],
        )?);
        // A field enters the ordered replay when it has a reader and can act.
        let sampled = tested(&[(!all_read, "read"), (closed.is_some(), &open)], "&&", "");
        if early && adopting {
            runtime.extend(
                include_str!("text-adopt.js")
                    .replace("/*control.accepted*/", self.accepted_input())
                    .replace("/*control.live*/", live)
                    .lines()
                    .map(str::trim),
            );
        }
        if self.text_node.is_some() {
            let deliver = if early && self.presses {
                "{const read=n._input;if(early)staged.set(n,refused=>textEarly(n,p,read,refused));else controlRun(n,{},read,p);}"
            } else if early {
                "if(early)textEarly(n,p,n._input);else controlRun(n,{},n._input,p);"
            } else {
                "controlRun(n,{},n._input,p);"
            };
            let sync = compact_parts(
                include_str!("text-single.js"),
                &[
                    (
                        "guard",
                        pick(self.unbound_text, "if(early||n.model!==undefined)"),
                    ),
                    (
                        "samples",
                        &if early && self.presses {
                            format!("if(early){{const read=n._input;{sampled}readers.set(n,{{p,run:(refused,p)=>textEarly(n,p,read,refused)}});}}")
                        } else {
                            String::new()
                        },
                    ),
                    ("deliver", deliver),
                ],
            )?;
            return Ok(owned(&(runtime + &sync)).into_owned());
        }
        let deliver = format!(
            "{}controlRun(n,{{}},n._input,p);",
            pick(!all_read, "if(!n._input)controlRepair(n);else ")
        );
        // With more than one field the focused one is delivered last.
        let (order, queue, deliver) = if self.many {
            (
                "const active=document.activeElement,rows=[];",
                "rows.push([n,p]);".to_owned(),
                format!("for(const [n,p]of rows.sort(([a],[b])=>(a===active)-(b===active))){{{deliver}}}"),
            )
        } else if all_read {
            ("", deliver, String::new())
        } else {
            ("", format!("{{{deliver}}}"), String::new())
        };
        let history = compact_parts(
            include_str!("text-activate.js"),
            &[
                ("order", order),
                ("bound", pick(self.unbound_text, "&&n.model!==undefined")),
                ("held", pick(early, "&&p.value!==n._hold?.value")),
                (
                    "consumed",
                    pick(early && self.routed, super::CONSUMED_RESTORATION),
                ),
                ("queue", &queue),
                ("deliver", &deliver),
            ],
        )?;
        let mut script = runtime + &history;
        if early && adopting {
            let absent = pick(!all_read, "!read||");
            let remember = self.remember_restoration();
            // A field that cannot act is adopted as untouched, where the page can close one.
            let disabled = closed.map_or_else(String::new, |closed| {
                format!(",disabled=n.matches('{closed}')")
            });
            let or_disabled = pick(closed.is_some(), "||disabled");
            let sampled = [(!all_read, "read"), (closed.is_some(), "!disabled")];
            let sampled = tested(&sampled, "&&", "");
            let samples = if self.presses {
                format!(
                    "{sampled}readers.set(n,{{p,run:(refused,p)=>textEarly(n,p,read,refused)}});"
                )
            } else {
                String::new()
            };
            let queue = self.stage();
            let (list, drain) = self.local_queue();
            script.push_str(&format!(
                "{list}function controlAdopt(n,value){{n.model=value;const p=controlRead(n),read=n._input{disabled};{samples}if(p.value===value){{if(n.composing)n._heard=value;return;}}\
                 const cold={absent}p.value===n.defaultValue{or_disabled};\
                 if(!cold){{{remember}if(n===document.activeElement)textHold(n,p);}}\
                 const run=refused=>{{if(cold)controlRepair(n);else textEarly(n,p,read,refused);}};{queue};}}{drain}"
            ));
        }
        Ok(owned(&script).into_owned())
    }

    pub(super) fn text_history(&self) -> String {
        let nodes = self.text_node.map_or_else(
            || "r.querySelectorAll('input')".into(),
            |node| format!("n{node}"),
        );
        format!("addEventListener('pageshow',e=>{{if(hidden||e.persisted||performance.getEntriesByType('navigation')[0]?.type!=='back_forward')return;textSync({nodes});}});")
    }

    pub(super) fn text_rows(&self, hooks: &mut RowHooks) {
        hooks.text_input = true;
        hooks.click = "if(!row.control)";
        if hooks.control_dispatch == Some(true) {
            hooks.press = "controlRun(node,e,node._press)";
        }
        hooks
            .attrs
            .push_str("if(!fresh&&row.control&&name==='value')continue;");
        let value = if self.unbound_text {
            "row.attrs.value===undefined?undefined:String(row.attrs.value)"
        } else {
            "String(row.attrs.value)"
        };
        let early = pick(
            self.activates_early(),
            "if(adopting)controlAdopt(node,value);else ",
        );
        let reader = self.reader.and_then(Reader::input).unwrap_or_else(|| "row.events?row.events.find(e=>e.event[0]==='input')?.press:!row.event||row.event[0]==='input'?row.press:null".into());
        let has_reader = if matches!(
            self.reader,
            Some(Reader::Multi(_) | Reader::Either(_) | Reader::Single)
        ) {
            ""
        } else {
            "node._input&&"
        };
        self.row_record(hooks, early, value, |early| {
            format!(
            "node._control=2;node._input={reader};if({has_reader}!node.oninput)controlEditor(node);\
             const value={value};{early}if(node.model!==value)controlPublish(node,value);"
        )
        });
        if self.drops_controls() {
            hooks.listeners.push_str("function controlDrop(n){if(n._control)n._retired=true;else for(const c of n.querySelectorAll('input'))c._retired=true;}");
        }
    }
}
