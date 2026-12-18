//! Native adoption on pages with interfering control bindings.
use super::{compact_parts, owned, pick, Hooks, RowHooks};

impl Hooks {
    pub(crate) fn ordinary_inputs_only(&self) -> bool {
        self.ordinary && self.text_reader_only() && self.all_read()
    }

    pub(super) fn ordinary_activation(&self) -> Result<String, String> {
        if !self.selected {
            return Ok(String::new());
        }
        let values = self.text_rows || self.range || self.calendar;
        #[rustfmt::skip]
        let select = pick(self.select, if self.checked || values { "if(n.localName==='select'){controlSelect(n,write);return}" } else { "controlSelect(n,write);" });
        #[rustfmt::skip]
        let work = pick(self.development, "$work.controlVisits=($work.controlVisits||0)+1;");
        let text_only = self.text_reader_only();
        let restore = self.input || self.change;
        let text_offer = self.text && self.change;
        let hold = self.activates_early();
        #[rustfmt::skip]
        let postpone = if hold {
            "if(n.composing||n._hold){if(write)n._owed=true;return}"
        } else if text_offer || self.editable {
            "if(n.composing){if(write)n._owed=true;return}"
        } else {
            pick(self.text || self.editable, "if(n.composing)return;")
        };
        let click = pick(self.click, "if(n._click)return;");
        let range = self.range_paint();
        let record = pick(self.range, "n._painted=value;");
        let clear_owed = pick(hold || text_offer || self.editable, "n._owed=false;");
        let invalidate = pick(self.range, "n._painted=undefined;");
        #[rustfmt::skip]
        let checked = pick(self.checked, "if(n.type==='checkbox'){if(write||n.checked!==n.model){n.checked=n.model;n._shown=null;}return}");
        let shown = pick(!text_only, "n._shown=null;");
        let bound = pick(self.unbound_text, "n.model!==undefined&&");
        let write_value = self.write_value();
        let paint = if text_only && self.text_writer && !self.unbound_text {
            write_value.to_owned()
        } else if text_only && self.text_writer {
            format!("if({bound}(write||n.value!==n.model)){{{write_value}}}")
        } else if text_only {
            format!("if({bound}(write||n.value!==n.model))n.value=n.model;")
        } else if values {
            format!("if({bound}(write||n.value!==(n._painted??n.model))){{{write_value}{range}{shown}}}")
        } else {
            String::new()
        };
        #[rustfmt::skip]
        let supersede = pick(self.text && self.change, if hold { "if(n._control===2&&n._offer&&n._reading===undefined&&!n.composing&&!n._hold)controlRetire(n);" } else { "if(n._control===2&&n._offer&&n._reading===undefined&&!n.composing)controlRetire(n);" });
        let writer = format!(
            "function controlRepair(n,write=false){{{postpone}{click}{select}{checked}{paint}}}\
             function controlPublish(n,value,shape){{{work}n.model=value;{supersede}if(n._reading===value&&!shape){{{clear_owed}{record}return}}{invalidate}controlRepair(n,true);}}"
        );
        let offer = pick(self.change, "function controlOffer(n,p){n._offer=p;if(p)controlOffers.add(n);else controlOffers.delete(n);}function controlRetire(n){if(n._offer){n._ended=n._edit;controlOffer(n,null);}}");
        let retire = pick(self.change, "controlRetire(n);");
        let end = if !text_only {
            format!("function controlEnd(n){{{retire}controlRepair(n);}}")
        } else {
            String::new()
        };
        let lone = if text_offer {
            "if(input&&n._control===2&&!n._input&&n._change&&document.activeElement!==n){controlOffer(n,null);const edit=n._edit,out=controlRun(n,{type:'change',stopPropagation(){}},n._change,p);n._ended=edit;queueMicrotask(()=>{if(n._ended===edit)n._ended=undefined;});return out;}"
        } else {
            ""
        };
        let hold_in_run = if hold {
            format!("if(n._hold&&!e._early){{if(e.isComposing){{n.composing=true;n._hold=false;}}else{{n._hold=false;{}}}}}", pick(self.change, "if(e.type==='change')n._owed=false;"))
        } else {
            String::new()
        };
        let door = self.door(text_only);
        let finally_repair =
            self.present_repair(text_only, pick(self.change, "&&!(n._offer&&!run)"));
        #[rustfmt::skip]
        let events = self.readers.then(|| compact_parts(include_str!("events.js"), &[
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
                ("lone", lone),
                ("offer", if text_only { "" } else if self.change { include_str!("offer.js") } else { "n._shown=p;" }),
                ("click-start", pick(self.click, "const click=e.type==='click'&&n._reader,edit=n._edit;n._click=click;")),
                ("reading", if text_only { "p.value" } else { "p===n._shown?p?.checked??p?.value:undefined" }),
                ("deliver", &self.delivery(text_only)),
                ("click-end", pick(self.click, "n._click=false;if(click)setTimeout(()=>{if(r.contains(n)&&edit===n._edit)controlRepair(n)},0);else ")),
                ("finally-repair", &finally_repair),
        ])).transpose()?.unwrap_or_default();
        #[rustfmt::skip]
        let choices = self.select.then(|| compact_parts(include_str!("../select.js"), &[
                ("default", pick(self.select_default, "if(!o.disabled&&!c.has())c.set(undefined,i);")),
                ("disabled", pick(self.select_default, "n.disabled&&n.model===undefined?0:")),
                ("shown", shown),
        ])).transpose()?.unwrap_or_default();
        let editor_input = self.editor_input("n.onbeforeinput=()=>{n._ending=false;};", "");
        let prior = pick(text_offer, "n._before=n.value;n._prior=n._offer;");
        let clear_prior = pick(text_offer, "n._prior=null;");
        let change_payload = pick(
            text_offer,
            "||n._change&&!n._input&&value!==n._before&&n._offer?.value!==value",
        );
        let restore_prior = pick(
            text_offer,
            "if(n._change&&!n._input&&value===n._before&&!n._retired&&r.contains(n))controlOffer(n,n._prior);n._prior=null;",
        );
        let commit = if self.text {
            format!("const value=n.value;if(n._input&&n._heard!==value{change_payload})controlRun(n,e,n._input,{{value}});{restore_prior}")
        } else {
            String::new()
        };
        let retire = pick(text_offer, "if(value!==n.model)controlRetire(n);");
        let has_debt = hold || text_offer || self.editable;
        // With no offer to retire and no unread field to test, both arms of the debt repair.
        let plain_debt = has_debt && self.text && !text_offer && !self.editable;
        let debt = if plain_debt {
            "n._owed=false;".to_owned()
        } else if has_debt {
            if self.text {
                format!("if(n._owed){{n._owed=false;{retire}controlRepair(n);}}else{{")
            } else {
                format!("if(n._owed){{n._owed=false;{retire}controlRepair(n);}}")
            }
        } else {
            String::new()
        };
        let read = pick(self.editable, "if(n._input||n._change)");
        let awaited = pick(text_offer, "if(!n._offer||n._input)");
        let settle = if self.text {
            if has_debt && !plain_debt {
                format!("{read}{awaited}controlRepair(n);}}")
            } else {
                format!("{read}{awaited}controlRepair(n);")
            }
        } else {
            String::new()
        };
        let end_mark = pick(self.text, "n._ending=n.value;");
        let end_live = if self.removable {
            format!("if(n._retired||!r.contains(n)){{n.composing=false;{clear_prior}return;}}")
        } else {
            String::new()
        };
        let hold_clear = pick(hold, "n._hold=false;");
        let release_retire = pick(
            text_offer,
            "if(n._offer&&n._offer.value!==n.model)controlRetire(n);",
        );
        let hold_helper = if hold {
            format!(
                "function controlRelease(n){{if(!n._hold{})return;n._hold=false;{}}}",
                pick(self.removable, "||n._retired||!r.contains(n)"),
                if plain_debt {
                    "n._owed=false;controlRepair(n);".to_owned()
                } else {
                    format!("if(n._owed){{n._owed=false;{release_retire}controlRepair(n);}}else {awaited}controlRepair(n);")
                }
            )
        } else {
            String::new()
        };
        #[rustfmt::skip]
        let editor = (self.text || self.editable).then(|| compact_parts(include_str!("editor.js"), &[
            ("ime", ""),
            ("editor-input", &editor_input),
            ("start-live", pick(self.removable, "if(n._retired||!r.contains(n))return;")),
            ("end-live", &end_live),
            ("hold-start", hold_clear),
            ("hold-end", hold_clear),
            ("prior", &format!("{}{prior}", pick(self.text, "n._ending=false;n._heard=undefined;"))),
            ("commit", &commit),
            ("debt", &debt),
            ("settle", &settle),
            ("end-mark", end_mark),
            ("blur", pick(text_offer, "n.addEventListener('focus',controlNextEdit);n.addEventListener('blur',()=>{if(n._retired||!r.contains(n))return;if(n._offer){controlRetire(n);controlRepair(n);}});")),
        ])).transpose()?.unwrap_or_default();
        let early_activate = if hold {
            let (focused, queued, fields, guard) = if self.ordinary_inputs_only() {
                ("last=[n,p];", "[n,p]", "[n,p]", "")
            } else {
                (
                    "if(n._input)last=[n,true,false,p];",
                    "[n,!!n._input,!!n._change,p]",
                    "[n,in_,ch,p]",
                    pick(self.input, "if(in_)"),
                )
            };
            let run_input = pick(
                self.input,
                "controlRun(n,{type:'input',_early:true,stopPropagation(){}},n._input,p);",
            );
            let run_change = pick(
                self.change,
                "if(ch)controlRun(n,{type:'change',_early:true,stopPropagation(){}},n._change,p);",
            );
            let hold_offer = pick(
                text_offer,
                "else if(n._change){n._edit=(n._edit||0)+1;p.edit=n._edit;controlOffer(n,p);}",
            );
            let bound_val = pick(self.unbound_text, "value!==undefined&&");
            let discrete = pick(
                self.checked || self.range || self.calendar || self.select,
                "if(n._control!==2){controlPublish(n,value,shape);continue;}",
            );
            let unread = if self.unread_row {
                format!("if(!n._input&&!n._change){{if({bound_val}cur!==value)controlRepair(n,true);continue;}}")
            } else {
                String::new()
            };
            let editable_guard = pick(
                self.editable,
                "if(!n._input&&!n._change&&!n.readOnly)continue;",
            );
            // Activation holds at most the focused field it queued, and nothing holds a field
            // later, so only that field listens for the key or blur that releases it.
            format!(
                "let controlEarly=[];\
                 function controlActivate(){{\
                   const items=controlEarly;controlEarly=null;if(!items?.length)return;\
                   const active=document.activeElement,reads=items.map(([n,v,s])=>[n,v,s,controlRead(n)]),deliveries=[];let last;\
                   for(const [n,value,shape,p]of reads){{\
                     {discrete}\
                     n.model=value;const cur=p.value,cold=n.defaultValue;\
                     if(cur===cold){{if({bound_val}cur!==value)controlRepair(n,true);continue;}}\
                     {editable_guard}\
                     {unread}\
                     if(n===active){{n._hold=true;n.addEventListener('keyup',e=>{{if(!e.isComposing)controlRelease(n);}});n.addEventListener('blur',()=>controlRelease(n));if(cur!==value){{{focused}{hold_offer}}}continue;}}\
                     if(cur===value)continue;\
                     deliveries.push({queued});\
                   }}\
                   if(last)deliveries.push(last);\
                   for(const {fields}of deliveries){{{guard}{run_input}{run_change}}}\
                 }}"
            )
        } else {
            String::new()
        };
        #[rustfmt::skip]
        let script = [
            pick(self.range_reader, include_str!("../range-number.js")),
            pick(self.text_writer, include_str!("textarea.js")),
            &choices,
            &editor,
            &hold_helper,
            pick(self.range_cancel || self.text && self.change, "function controlNextEdit(){this._edit=(this._edit||0)+1;this._cancel=undefined;}"),
            pick(self.range_cancel || self.select_change, include_str!("gesture.js")),
            &writer, &events, &early_activate,
        ].concat();
        Ok(owned(&script).into_owned())
    }

    #[rustfmt::skip]
    pub(super) fn ordinary_bootstrap(&self, startup: bool) -> Result<String, String> {
        let unread = pick(self.unread, "const controlObserve=e=>{const n=e.target;if(n._control===1&&!n._reader)controlRepair(n)};r.addEventListener('input',controlObserve,true);");
        let restore = self.input || self.change;
        let select = pick(self.select, "n.localName==='select'?n.options[n._choices?.get(n.model)??0]?.value:");
        let range = pick(self.range, "n._painted??");
        let bound = pick(self.unbound_text, "if(n._control===2&&n.model===undefined)continue;");
        let early = startup && restore;
        let observation = if early {
            "const p=snapshots?snapshots.get(n):controlRead(n);if(!p)continue;"
        } else {
            "const p=controlRead(n);"
        };
        let all_read = self.all_read();
        let [order, queue, last] = self.return_order();
        let shown = if self.checked { "(p.checked??p.value)" } else { "p.value" };
        let read = if restore && all_read {
            format!("{bound}{observation}if({shown}!==({select}{range}n.model)){queue}")
        } else if restore {
            format!("if(n._input||n._change){{{bound}{observation}if({shown}!==({select}{range}n.model)){queue}continue;}}")
        } else {
            String::new()
        };
        let deliver = if restore {
            let guard = pick(self.input && !self.ordinary_inputs_only(), "if(n._input)");
            let input = pick(self.input, "controlRun(n,{type:'input',stopPropagation(){}},n._input,p);");
            let change = pick(
                self.change,
                "if(n._change)controlRun(n,{type:'change',stopPropagation(){}},n._change,p);",
            );
            format!("{last}for(const [n,p] of pending){{{guard}{input}{change}}}")
        } else {
            String::new()
        };
        let restored = self.selected.then(|| compact_parts(include_str!("../control-snapshot.js"), &[
            ("snapshot-open", if early {
                "let controlRestored;function controlSnapshot(e){"
            } else { "addEventListener('pageshow',e=>{" }),
            ("snapshot-guard", if early {
                "if(hidden||e?.persisted||performance.getEntriesByType('navigation')[0]?.type!=='back_forward')return;"
            } else {
                "if(hidden||e.persisted||performance.getEntriesByType('navigation')[0]?.type!=='back_forward')return;"
            }),
            ("snapshot-start", &format!("{}{}", pick(early,
                "if(adoption){controlRestored=new Map();return;}const snapshots=controlRestored;controlRestored=undefined;"),
                pick(restore, order))),
            ("snapshot-repair", pick(!(restore && all_read), "controlRepair(n);")),
            ("snapshot-close", if early { "}addEventListener('pageshow',controlSnapshot);" } else { "});" }),
            ("snapshot-read", &read),
            ("snapshot-targets", if self.textarea { "r.querySelectorAll('input,select,textarea')" } else { "r.querySelectorAll('input,select')" }),
            ("snapshot-deliver", &deliver),
        ])).transpose()?.unwrap_or_default();
        let freeze_work = pick(self.development, "$work.controlFreezeVisits=($work.controlFreezeVisits||0)+1;");
        let shared = pick(self.routed, "r._controlOffers??=");
        let kept = if self.change {
            format!("const controlOffers={shared}new Set();addEventListener('pagehide',e=>{{if(!hidden&&e.persisted)for(const n of controlOffers){{{freeze_work}controlEnd(n);}}}});")
        } else {
            String::new()
        };
        Ok(owned(&format!("{unread}{restored}{kept}")).into_owned())
    }

    #[rustfmt::skip]
    pub(super) fn ordinary_rows(&self, retire: &str, conditional: bool) -> RowHooks {
        let control_drop = self.retires();
        let retire = format!("{}{retire}", pick(control_drop, "controlDrop(node);"));
        let mut hooks = RowHooks { retire, control_drop, retired_events: self.retired_events, control_dispatch: self.event_dispatch(), ..RowHooks::default() };
        let textarea = pick(self.textarea, "if(name==='value'&&row.tag==='textarea'){if(fresh)node.defaultValue=value;continue;}");
        if !self.selected {
            hooks.attrs.insert_str(0, textarea);
            return hooks;
        }
        hooks.press = if hooks.control_dispatch == Some(true) { "controlRun(node,e,e=>node._press(e))" } else { "node._press(e)" };
        hooks.click = "if(!row.control||row.event?.[0]==='click')";
        // Leave the focused subtree in place. Later rows can move around it.
        hooks.stable_focus = self.text_rows && conditional;

        let choices = pick(self.select, "if(node.localName==='select'&&node._options!==row.children){node._options=row.children;node._choices=null;node._bounds=true;}");
        let shape = if self.select || self.range { "node._bounds" } else { "false" };
        let select = pick(self.select, "node.localName==='select'?row.attrs.value:");
        let checked = pick(self.checked, "node.type==='checkbox'?row.attrs.checked!=null:");
        let value = format!("{select}{checked}String(row.attrs.value??'')");
        let value = if self.textarea {
            format!("node.localName==='textarea'?String(row.attrs.value??'').replace(/\\r\\n?/g,'\\n'):{value}")
        } else {
            value
        };
        let listen = pick(self.readers || self.editable, "controlListen(node,row);");
        let clear_bounds = pick(self.range || self.select, "node._bounds=false;");
        let bound = pick(self.unbound_text, "(row.control===1||row.attrs.value!==undefined)&&");
        let early_branch = if self.activates_early() {
            let early_val = if self.unbound_text {
                "row.control===2&&row.attrs.value===undefined?undefined:value"
            } else {
                "value"
            };
            format!("if(controlEarly&&!fresh){{node._control=row.control;{listen}controlEarly.push([node,{early_val},{shape}]);}}else{{")
        } else {
            String::new()
        };
        let early_close = pick(self.activates_early(), "}");
        let record = if self.select && !self.checked && !self.range && !self.calendar && !self.text_rows {
            format!("if(row.control){{const shape=node._options!==row.children;if(shape){{node._options=row.children;node._choices=null;}}const value=row.attrs.value;if(node.model!==value||shape)controlPublish(node,value,shape);node._control=row.control;{listen}}}")
        } else {
            format!("if(row.control){{{choices}const value={value};{early_branch}if({bound}(node.model!==value||{shape}))controlPublish(node,value,{shape});node._control=row.control;{listen}{early_close}{clear_bounds}}}")
        };
        let disabled = pick(self.change, "if(name==='disabled'&&value!==null&&!node.disabled&&node._offer)controlEnd(node);");
        let bounds = pick(self.range, "if(node.type==='range'&&(name==='min'||name==='max'||name==='step')&&node.getAttribute(name)!==String(value))node._bounds=true;");
        let enable = pick(self.select_default, "if(name==='disabled'&&node.localName==='select'&&node.disabled===(value===null))node._options=null;");
        let checked = pick(self.checked, "||name==='checked'");
        let value_attr = if self.text_reader_only() { "!fresh&&name==='value'".into() } else { format!("(name==='value'{checked})&&!fresh") };
        let attrs = format!("{textarea}if(row.control){{if({value_attr})continue;{disabled}{bounds}{enable}}}");
        hooks.attrs = attrs;
        hooks.record = record;

        let editable = pick(self.editable, "if(n._control===2&&!n.readOnly)controlEditor(n);");
        if self.text_reader_only() {
            hooks.listeners.push_str(&format!("function controlListen(n,row){{n._input=row.events?.[0]?.press||row.press;if(n._input)controlEditor(n);{editable}}}"));
        } else if self.readers {
            let editor = pick(self.text, "if(n._control===2)controlEditor(n);else ");
            let gesture = pick(self.range_cancel, "if(n.type==='range'&&n._change){n.onpointerdown=controlNextEdit;n.onpointercancel=()=>controlCancel(n)}");
            let escape = pick(self.select_change, "if(n.localName==='select'&&n._change)n.onkeydown=e=>{if(e.key==='Escape'&&n._offer)controlCancel(n)};");
            let change = pick(self.change, "n._change=events?.find(e=>e.event[0]==='change')?.press||(row.event?.[0]==='change'?row.press:null);if(n._change){n.onchange=e=>controlRun(n,e,n._change);if(n._control===1)n.onblur=()=>{if(n._offer)controlOffer(n,null)};}");
            let input = pick(self.input, "n._input=events?.find(e=>e.event[0]==='input')?.press||(!row.event&&!events||row.event?.[0]==='input'?row.press:null);");
            hooks.listeners.push_str(&format!("function controlListen(n,row){{const events=row.events;{input}{change}n._reader=n._input||n._change;if(n._reader&&!n.oninput){{{editor}n.oninput=e=>controlRun(n,e,n._input);{gesture}{escape}}}{editable}}}"));
        } else if self.editable {
            hooks.listeners.push_str(&format!("function controlListen(n,row){{{editable}}}"));
        }
        let targets = if self.textarea {
            "'input,select,textarea'"
        } else {
            "'input,select'"
        };
        let drop_composing = pick(self.text || self.editable, "c.composing=false;");
        let drop_offer = pick(self.change, "controlOffer(c,null);");
        let drop_prior = pick(self.text && self.change, "c._prior=null;");
        let drop_hold = pick(self.activates_early(), "c._hold=false;");
        let drop_owed = pick(
            self.activates_early() || self.text && self.change || self.editable,
            "c._owed=false;",
        );
        let clear_node = format!(
            "c._retired=true;{drop_composing}{drop_hold}{drop_owed}{drop_prior}{drop_offer}"
        );
        if control_drop {
            hooks.listeners.push_str(&format!(
                "function controlDrop(n){{for(const c of n._control?[n]:n.firstElementChild?n.querySelectorAll({targets}):[])if(c._control){{{clear_node}}}}}"
            ));
        }
        if self.change && self.routed {
            hooks.listeners.push_str(&format!("function controlInside(n,run){{if(n._offer)run(n);for(const c of n.querySelectorAll({targets}))if(c._offer)run(c);}}"));
        }
        hooks
    }
}
