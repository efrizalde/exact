//! Single-pass settled cold activation (`coldPatch`) and in-place single-loop fresh
//! specialization for `patch()`.
//!
//! Keeps one `document.createElement(row.tag)` site and every existing `control.rs` / `nodes.rs`
//! hook intact while skipping empty-parent `Map` allocations, `Object.entries()` array allocations,
//! and fresh `getAttribute` / `firstChild` / `textContent` reads, and preserving `node.dataset.k`.
use crate::active::events;
use crate::resource::range_rows::{PRESS, WRITE_KEY};

/// Wire single-pass settled cold activation (`coldPatch`), lazy `_door` allocation,
/// dead-before-place keyed reconciliation, and in-place single-loop fresh specialization
/// into `patch()`.
pub(crate) fn wire_cold_patch(
    dom: String,
    has_head: bool,
    routed_rows: bool,
    fixed_buttons: Option<bool>,
    mount: &str,
    placement: &str,
    remove: &str,
    after_patch: &str,
) -> Result<String, String> {
    let head_filter = if has_head {
        "const live=[];for(const row of rows)if(row.attrs?.['data-head']!==undefined)(coldHeads??=[]).push([live.length,row]);else live.push(row);"
    } else {
        "const live=rows;"
    };
    // Use `createElement('template')` for head markers so `nodes.rs`'s single-site
    // `document.createElement(row.tag)` SVG rewrite targets exclusively the main row creator.
    let head_append = if has_head {
        "if(coldHeads){const anchors=coldHeads.map(([i])=>coldKids[i]||null);for(let i=0;i<coldHeads.length;i++){const row=coldHeads[i][1],node=document.createElement('template');node._k=row.key;node.dataset.k=row.key;for(const name in row.attrs)node.setAttribute(name,row.attrs[name]);node._row=row;parent.insertBefore(node,anchors[i]);}}"
    } else {
        ""
    };
    let remove_body = remove
        .strip_prefix("for(const node of old.values())")
        .map(|s| s.trim_start_matches('{').trim_end_matches('}'))
        .unwrap_or("node.remove();");
    let dead_before_place = format!(
        "if(old.size){{if(rows.length===1){{const rk=rows[0].key;for(const [k,node]of old)if(k!==rk){{old.delete(k);{remove_body}}}}}else{{const keep=new Set();for(const row of rows)keep.add(row.key);for(const [k,node]of old)if(!keep.has(k)){{old.delete(k);{remove_body}}}}}}}cursor=parent.firstElementChild;"
    );
    // The cold preamble replaces the cursor declaration. Keep the focused
    // element local to this patch so placement can still skip its subtree.
    let mut out = if dom.contains(crate::viewport_list::STABLE_CURSOR) {
        events::replace_once(
            &dom,
            crate::viewport_list::STABLE_CURSOR,
            "let cursor=parent.firstElementChild;let focus;",
        )?
    } else {
        dom
    };

    // 1. Add `coldPatch` flag, fast positional cold-adoption preamble, and empty-parent check
    // (skipping `new Map()` and `new Set()` whenever `!coldKids && !parent.firstElementChild`).
    // A single label needs no live children collection. Restrict this to
    // buttons because named form controls can mask firstElementChild.
    let routed_buttons = fixed_buttons.is_some() && routed_rows && !has_head;
    let (children, key) = if routed_buttons {
        // Keep a distinct callable per element without a closure environment.
        // Controls and retirement have their own checks at this site.
        if out.contains(PRESS) {
            out = events::replace_once(&out, PRESS, "node._door=pressDoor.bind(node);")?;
            out.insert_str(0, "function pressDoor(e){return r.contains(this)&&this._press?this._press(e):'Dropped'}");
        }
        (
            "parent.localName==='button'&&parent.childElementCount===1?[parent.firstElementChild]:parent.children",
            WRITE_KEY.1,
        )
    } else {
        ("parent.children", WRITE_KEY.0)
    };
    let graph_preamble = "function patch(parent,rows){if(parent._rows===rows)return;parent._rows=rows;const old=new Map();for(const n of parent.children)old.set(old.has(n.dataset.k)?Symbol():n.dataset.k,n);let cursor=parent.firstElementChild;";
    let plain_preamble = "function patch(parent,rows){const old=new Map(Array.from(parent.children,n=>[n.dataset.k,n]));let cursor=parent.firstElementChild;";
    let is_graph = out.contains(graph_preamble);
    let keyed = "node=old.get(row.key);fresh=!node;old.delete(row.key);";
    let (direct, lookup, remaining, ordered) = if is_graph
        && routed_buttons
        && fixed_buttons == Some(true)
    {
        // Snapshot all matches before changing a button. A handler can
        // move the next sibling, and a mismatch needs ordinary retirement.
        out.insert_str(
            0,
            "function buttonOrder(node,rows){const press=rows[0].press;if(!press)return;\
             const nodes=[];for(const row of rows){\
             if(!node||node._k!==row.key||row.press!==press)return;\
             nodes.push(node);node=node.nextElementSibling;}if(!node)return nodes;}",
        );
        (
            "&&!(rows.length===1&&!(cursor=parent.firstElementChild).nextElementSibling&&cursor._k===rows[0].key\
             ||rows.length>1&&(ordered=buttonOrder(cursor=parent.firstElementChild,rows)))",
            "node=old?old.get(row.key):ordered?ordered[coldIdx++]:cursor;fresh=!node;old?.delete(row.key);if(!old)node._k=row.key;",
            "old",
            ",ordered",
        )
    } else {
        ("", keyed, "!empty", "")
    };
    if is_graph {
        let preamble_to = format!(
            "let coldPatch=false;function patch(parent,rows){{if(parent._rows===rows)return;parent._rows=rows;let coldKids=null,coldHeads=null,coldIdx=0;if(coldPatch){{const k=parent===r?Array.from(parent.children).filter(n=>n.localName!=='script'):{children};{head_filter}if(k.length===live.length){{coldKids=k;rows=live;}}}}let old,cursor{ordered},empty=false;if(!coldKids){{empty=!parent.firstElementChild;if(!empty{direct}){{old=new Map();for(const n of parent.children){{const k=n._k??n.dataset.k;old.set(old.has(k)?Symbol():k,n);}}{dead_before_place}}}}}"
        );
        out = events::replace_once(&out, graph_preamble, &preamble_to)?;
    } else {
        let preamble_to = format!(
            "let coldPatch=false;function patch(parent,rows){{let coldKids=null,coldHeads=null,coldIdx=0;if(coldPatch){{const k=parent===r?Array.from(parent.children).filter(n=>n.localName!=='script'):{children};{head_filter}if(k.length===live.length){{coldKids=k;rows=live;}}}}let old,cursor,empty=false;if(!coldKids){{empty=!parent.firstElementChild;if(!empty){{old=new Map(Array.from(parent.children,n=>[n._k??n.dataset.k,n]));{dead_before_place}}}}}"
        );
        out = events::replace_once(&out, plain_preamble, &preamble_to)?;
    }

    // 2. Single row loop: positional cold path vs empty-parent / keyed live path, keeping ONE
    // `document.createElement(row.tag)` site and writing both `node._k` and `node.dataset.k`.
    let identity_check = is_graph
        .then(|| format!("if(node&&node._row===row){{{placement}continue;}}"))
        .unwrap_or_default();
    let loop_head_from = format!(
        "for(const row of rows){{let node=old.get(row.key);const fresh=!node;old.delete(row.key);{identity_check}if(!node){{node=document.createElement(row.tag);node.dataset.k=row.key;}}if(!node._door){{"
    );
    // A retained scroller can have no input handlers. Mount it on adoption or
    // creation and record its enclosing frame before skipping passive rows.
    let frame = if mount.is_empty() {
        ""
    } else {
        "&&row.scrollFrame===undefined"
    };
    // Cold markup carries the static key. Focus and scroll paths also need
    // the repetition keys and the frame that owns the visit.
    let route_keys = if routed_rows {
        format!(
            "if(row.key.includes('[')){key}\
         if(row.attrs?.['data-route-frame']!==undefined)node.setAttribute('data-route-frame',row.attrs['data-route-frame']);"
        )
    } else {
        String::new()
    };
    let loop_head_to = format!(
        "for(const row of rows){{let node,fresh;if(coldKids){{node=coldKids[coldIdx++];fresh=false;node._k=row.key;{route_keys}{mount}if(row.keep){{node._row=row;continue;}}if(row.text===undefined)patch(node,row.children);if(!row.press&&!row.events&&!row.event&&!row.control{frame}){{node._row=row;continue;}}}}else{{if(empty){{node=null;fresh=true;}}else{{{lookup}if(row.keep&&node){{{placement}continue;}}{identity_check}}}if(!node){{node=document.createElement(row.tag);node._k=row.key;{key}{mount}}}}}if((row.press||row.events||row.event||row.control)&&!node._door){{"
    );
    out = events::replace_once(&out, &format!("{loop_head_from}{mount}"), &loop_head_to)?;

    // 3. Guard attr/text/children diffing with `if(!coldKids){...}`, replace `Object.entries`
    // with zero-alloc `for..in`, skip `getAttribute` on fresh nodes, and skip `firstChild` /
    // `textContent` reads on fresh text nodes.
    let attrs_anchor = "for(const [name,value]of Object.entries(row.attrs)){";
    let children_end = "else patch(node,row.children);";
    let attrs_pos = out
        .find(attrs_anchor)
        .ok_or("coldPatch: missing attrs loop")?;
    let children_pos = out[attrs_pos..]
        .find(children_end)
        .map(|off| attrs_pos + off + children_end.len())
        .ok_or("coldPatch: missing children patch")?;
    out.insert(children_pos, '}');
    out.insert_str(attrs_pos, "if(!coldKids){");
    out = events::replace_once(
        &out,
        attrs_anchor,
        "for(const name in row.attrs){const value=row.attrs[name];",
    )?;
    out = events::replace_once(
        &out,
        "if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
        "if(fresh||node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
    )?;
    // Specialize fresh text node write when `bindings::dom` installed `node._text` fast path.
    let text_graph = "if(row.text!==undefined){const value=String(row.text);node._text??=node.firstChild;if(node._text){if(node._text.data!==value)node._text.data=value;}else if(node.textContent!==value){node.textContent=value;node._text=node.firstChild;}}";
    if out.contains(text_graph) {
        out = events::replace_once(
            &out,
            text_graph,
            "if(row.text!==undefined){const value=String(row.text);if(fresh)node.textContent=value;else{node._text??=node.firstChild;if(node._text){if(node._text.data!==value)node._text.data=value;}else if(node.textContent!==value){node.textContent=value;node._text=node.firstChild;}}}",
        )?;
    }

    // 4. Pass `coldPatch` as the `adopting` flag to admitted `controlRow(node,row,fresh)`.
    out = out.replace(
        "if(row.control)controlRow(node,row,fresh);",
        "if(row.control)controlRow(node,row,fresh,coldPatch);",
    );

    // 5. On `empty`, append directly (`parent.appendChild(node)`) instead of `insertBefore` /
    // cursor tracking; skip `old.values()` removal when `empty` is true.
    let tail_end = format!("}}{remove}{after_patch}}}");
    let end_pos = out
        .rfind(&tail_end)
        .ok_or("coldPatch: missing patch tail end")?;
    let place_pos = out[..end_pos]
        .rfind(placement)
        .ok_or("coldPatch: missing patch placement")?;
    let after_place = &out[place_pos + placement.len()..end_pos];
    let guard_remove = if remove.is_empty() {
        String::new()
    } else {
        format!("if({remaining}){{{remove}}}")
    };
    let replacement = format!(
        "if(!coldKids){{if(empty)parent.appendChild(node);else{{{placement}}}{after_place}}}}}if(coldKids){{{head_append}}}else{{{guard_remove}{after_patch}}}}}"
    );
    out.replace_range(place_pos..end_pos + tail_end.len(), &replacement);

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeded_tx_in_place_fresh_patch_preserves_hooks_and_dataset_k() {
        let pad: String = (0..45).map(|i| format!("      text \"P{i}\"\n")).collect();
        let src = format!(
            concat!(
                "type Row = {{\n",
                "  id: string,\n",
                "  label: string,\n",
                "  locked: bool,\n}}\n\n",
                "component App\n",
                "  state q: string = \"\"\n",
                "  state rows: Row[] = [Row(id=\"r1\", label=\"One\", locked=false)]\n",
                "  action setQ(v: string)\n",
                "    q = v\n",
                "  action addRow\n",
                "    rows = rows.concat([Row(id=\"r2\", label=\"Two\", locked=true)])\n",
                "  view\n",
                "    column\n",
                "{pad}",
                "      input type=\"text\" value=q input=setQ aria-label=\"Query\"\n",
                "      button press=addRow\n",
                "        text \"Add\"\n",
                "      for r in rows key=r.id\n",
                "        row\n",
                "          svg viewBox=\"0 0 10 10\" width=10 height=10\n",
                "            circle cx=5 cy=5 r=4\n",
                "          button press=addRow disabled=r.locked\n",
                "            text r.label\n",
            ),
            pad = pad,
        );
        let html = crate::expr_tests::build(&src).unwrap();
        for step in [
            "empty=!parent.firstElementChild;",
            "for(const name in row.attrs){const value=row.attrs[name];",
            "node.dataset.k=row.key",
            "document.createElementNS(row.ns,row.tag)",
            "if(value===null)node.removeAttribute(name);else if(fresh||node.getAttribute(name)!==String(value))node.setAttribute(name,value);",
        ] {
            assert!(html.contains(step), "missing fresh patch step: {step}");
        }
        assert!(!html.contains("Object.entries(row.attrs)"));
        // Seeded refusal: corrupting the patch() anchor causes wire_cold_patch to return Err.
        let invalid = "function patch(parent,rows){}".to_owned();
        assert!(
            wire_cold_patch(invalid, false, false, None, "", "", "", "").is_err(),
            "wire_cold_patch must fail closed on missing patch() anchor"
        );
    }
}
