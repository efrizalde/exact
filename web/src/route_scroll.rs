use crate::{expr::Scope, mode::dom_parent, plan::Plan};
use exact_plan::bytecode::{instructions, Instruction};
use exact_plan::{Code, NodesId, Opcode, RegionKind, RegionsId, Stdlib};

fn projection(plan: &Plan, code: Code, op: Opcode, arg: u64) -> Option<Instruction> {
    let mut ops = instructions(plan.code(code));
    let base = ops.next()?.ok()?;
    let project = ops.next()?.ok()?;
    let returned = ops.next()?.ok()?.op == Opcode::Return && ops.next().is_none();
    (project.op == op && project.args[0] == arg && returned).then_some(base)
}

fn item_key(plan: &Plan, code: Code) -> bool {
    projection(plan, code, Opcode::Field, 0)
        .is_some_and(|load| load.op == Opcode::LoadItem && load.args[0] == 0)
}

fn router_projection(plan: &Plan, code: Code, op: Opcode, arg: u64) -> bool {
    let router = plan.router.map(|id| u64::from(id.0));
    projection(plan, code, op, arg)
        .is_some_and(|load| load.op == Opcode::LoadSlot && Some(load.args[0]) == router)
}

pub(crate) fn router_tabs(plan: &Plan, id: RegionsId) -> bool {
    let row = plan.region(id);
    row.kind == RegionKind::Each
        && item_key(plan, row.key)
        && router_projection(plan, row.subject, Opcode::Field, 1)
}

// An entry row comes from the router's stack or the stack of one of its tabs.
pub(crate) fn entries(plan: &Plan, id: RegionsId, tabs_only: bool) -> Option<()> {
    let tabs = entry_tabs(plan, id)?;
    (!tabs_only || tabs.is_some()).then_some(())
}

pub(super) fn entry_tabs(plan: &Plan, id: RegionsId) -> Option<Option<RegionsId>> {
    Some(entry_frame(plan, id)?.map(|(tabs, _)| tabs))
}

// A direct stack has no tab. For a tab stack, keep the same lexical depth
// its subject uses, including any intervening loops or conditionals.
pub(super) fn entry_frame(plan: &Plan, id: RegionsId) -> Option<Option<(RegionsId, u64)>> {
    let stack = plan.region(id);
    if stack.kind != RegionKind::Each || !item_key(plan, stack.key) {
        return None;
    }
    if router_projection(plan, stack.subject, Opcode::Call, Stdlib::Stack as u64) {
        return Some(None);
    }
    let tab =
        projection(plan, stack.subject, Opcode::Field, 1).filter(|i| i.op == Opcode::LoadItem)?;
    let scope = Scope::at_arm(plan, stack.arm?);
    let tabs_id = scope.frame_region(tab.args[0])?;
    router_tabs(plan, tabs_id).then_some(Some((tabs_id, tab.args[0])))
}

pub(crate) fn private_paths(plan: &Plan) -> bool {
    crate::visit_writes::first_sensitive_field(plan).is_some()
}

/// The router's repetition region ids when another row key can enter a path (LLP 1172.007.000 D5).
pub(crate) fn path_rules(plan: &Plan) -> Option<String> {
    let mut router = Vec::new();
    let mut rows = crate::list_window::enabled(plan);
    for (index, row) in plan.regions.iter().enumerate() {
        if row.kind != RegionKind::Each {
            continue;
        }
        let id = RegionsId(index as u32);
        if router_tabs(plan, id) || entry_tabs(plan, id).is_some() {
            router.push(index.to_string());
        } else {
            rows = true;
        }
    }
    rows.then(|| router.join("|"))
}

// Every enclosing region contributes a pair. Row text shaped like a pair can
// stop a path but cannot hide a real pair.
pub(crate) fn private_pattern(plan: &Plan) -> Option<String> {
    path_rules(plan).map(|router| format!(r"/^w:|(?:\[|^[\w-]*r)(?!(?:{router})[,:])\d+[,:]/"))
}

pub(crate) fn enabled(plan: &Plan) -> bool {
    *plan.facts.scroll_retention.get_or_init(|| {
        plan.facts.cold_region.is_none()
            && crate::routes::joined(plan)
            && (crate::routes::split::selected(plan) || !crate::regions::eligible(plan))
            && crate::routes::multiple_roots(plan)
            && !scroll_kinds(plan).is_empty()
            && (0..plan.regions.len()).any(|i| entries(plan, RegionsId(i as u32), true).is_some())
    })
}

pub(crate) fn frame(plan: &Plan, code: Code, scope: &Scope) -> Option<u64> {
    if !enabled(plan) {
        return None;
    }
    let depth = entry_depth(plan, code)?;
    entries(plan, scope.frame_region(depth)?, true)?;
    Some(depth + u64::from(scope.shift()))
}

pub(crate) fn entry_depth(plan: &Plan, code: Code) -> Option<u64> {
    let mut ops = instructions(plan.code(code));
    let entry = ops.next()?.ok()?;
    let id = ops.next()?.ok()?;
    let stringify = ops.next()?.ok()?;
    let end = ops.next()?.ok()?;
    (entry.op == Opcode::LoadItem
        && id.op == Opcode::Field
        && id.args[0] == 0
        && stringify.op == Opcode::Call
        && stringify.args[0] == Stdlib::ToString as u64
        && end.op == Opcode::Return
        && ops.next().is_none())
    .then_some(entry.args[0])
}

pub(crate) fn wire_mount(hooks: &mut crate::control_emission::RowHooks) {
    hooks.mount = "routeScrollAdd(node);";
    hooks
        .record
        .push_str("if(row.scrollFrame!==undefined)routeScrollFrames.set(node,row.scrollFrame);");
}

// Select shown scrollers before returning candidates to script.
// Task placement leaves the frame epoch and retry state alone. Each pass captures
// the covered pane before it places or queues the reset. The accepted turn
// passes its kept pane to the next placement, including a link's finally block.
// If a task fails midway, undo its writes immediately, even on smooth scrollers.
// CSS can see a resize before the published media-query object does.
pub(crate) const RETRY_IDENTITY: &str = "routeScrollWaiting===historyEntry().key";

pub(crate) const SCROLL_RUNTIME: &str = r#"
/*scroll-peers{*/let movedPanes;/*}else{*//*}scroll-peers*/let routeScrollEpoch=0,routeScrollWaiting=null;/*split-top{*/let routeScrollPreserved,scrollOutside/*split-placement{*/,routeScrollKeep/*}else{*//*}split-placement*/;/*}else{*//*}split-top*/const routeScrollObserver=new MutationObserver(()=>{if(/*control.retry-identity*/)routeScrollRestore(true);});
/*split-top{*/function routeScrollFinishList(pane){
  if(routeScrollWaiting!==historyEntry().key)return;
  if(scrollOutside)routeScrollPreserved=pane;
  else /*scroll-task{*/scrollCancel/*}else{*/routeScrollCancel/*}scroll-task*/();
}
function routeScrollResize(publish){
  const earlier=routeScrollObserver.takeRecords();
  try{publish();}finally{
    routeScrollObserver.takeRecords();
    if(earlier.length&&routeScrollWaiting===historyEntry().key)routeScrollRestore(true);
  }
}/*}else{*//*}split-top*/
function routeScrollers(/*split-top{*/skip/*}else{*//*}split-top*/){
  /*split-top{*/if(r.inert||r.hidden)return[];
  const pane=n=>CSS.escape(n.dataset.k),blocked='[hidden],[inert]:not([data-route-top=false]),[data-route-top=false]'+
    /*split-decl{*/(routeSplitPanes.length?routeSplitPanes:routeSplitShown&&routeSplitPane?[routeSplitPane]:[]).map(n=>':not([data-k='+pane(n)+'])').join('')/*}else{*/(routeSplitShown?':not([data-k='+pane(routeSplitPane)+'])':'')/*}split-decl*/+
    (skip?.isConnected?', [data-k='+pane(skip)+']':'');
  /*}else{*/if(r.inert||r.hidden)return[];/*}split-top*/
  /*single-scroller{*/const n=r.querySelector(routeScrollQuery);return n?[n]:[];/*}else{*/
  /*svg-scroll{*/const nodes=/*}else{*/return /*}svg-scroll*/r.querySelectorAll(/*split-top{*/':is('+scrollers+'):not('+blocked+',:scope :is('+blocked+') *)'/*}else{*//*retained-scroll{*/':is('+scrollers+'):not([hidden],[inert],:scope :is([hidden],[inert]) *)'/*}else{*/routeScrollQuery/*}retained-scroll*//*}split-top*/);
  /*svg-scroll{*/return Array.from(nodes).filter(node=>{for(;node!==r;node=node.parentElement)if(node instanceof SVGElement&&node.inert/*split-top{*/&&node.dataset.routeTop!=='false'/*}else{*//*}split-top*/)return false;return true;});/*}else{*//*}svg-scroll*/
  /*}single-scroller*/
}
function routeScrollRestore(restore/*scroll-task{*/,task/*}else{*//*}scroll-task*//*split-placement{*/,skip=routeScrollKeep/*}else{*//*}split-placement*/){/*startup{*/if(startupScroll!==undefined&&(!current().scroll||startupScroll))return;/*}else{*//*}startup*//*split-placement{*/routeScrollKeep=0;/*}else{*//*}split-placement*//*retained-scroll{*/const selection=routeScrollSelection;/*scroll-task{*//*}else{*/routeScrollSelection=undefined;/*}scroll-task*//*}else{*//*}retained-scroll*//*scroll-task{*/if(!task){/*}else{*//*}scroll-task*//*retained-scroll{*/routeScrollSelection=undefined;/*}else{*//*}retained-scroll*/routeScrollObserver.disconnect();if(!restore)routeScrollWaiting=null;/*native-pop{*/entry=historyEntry();/*}else{*//*}native-pop*//*scroll-task{*/}/*}else{*//*}scroll-task*/const epoch=/*scroll-task{*/task||/*}else{*//*}scroll-task*/++routeScrollEpoch,/*native-pop{*//*}else{*/key=/*scroll-task{*/task||/*}else{*//*}scroll-task*/historyEntry().key,/*}native-pop*/saved=restore&&/*private-rows{*/entryPaths/*}else{*/current/*}private-rows*/().scroll,live=published;/*continuation{*/if(restore==='same'&&!saved){routeScrollWaiting=null;return;}/*}else{*//*}continuation*//*split-top{*//*split-placement{*/skip||=/*}else{*/const skip=/*}split-placement*/restore?(routeScrollWaiting===historyEntry().key?routeScrollPreserved:routeSplitRetained):routeSplitPane?.dataset.routeTop==='false'?routeSplitPane:undefined;/*}else{*//*}split-top*/
/*scroll-peers{*/if(!restore||routeScrollWaiting!==historyEntry().key)movedPanes=undefined;
/*}else{*//*}scroll-peers*//*scroll-task{*/let undo;
function placeNow(apply){
 try{apply();}catch(error){
  if(undo)for(const [p,left,top]of undo.reverse())Element.prototype.scrollTo.call(p,{left,top,behavior:'instant'});
  throw error;
 }
}
/*}else{*//*}scroll-task*/function place(node,left,top){/*scroll-peers{*/if(movedPanes?.has(node))return;/*}else{*//*}scroll-peers*/
 const p=node!==window?node:document.scrollingElement,move=(a,b,n)=>a!==b&&(Math.abs(b)<=n||live&&Math.sign(b)*n!==a);
 /*scroll-task{*/if(task){const x=p.scrollLeft,y=p.scrollTop;if(x!==left||y!==top)(undo??=[]).push([p,x,y]);}/*}else{*//*}scroll-task*/
 if(/*scroll-task{*/task||/*}else{*/!restore&&node!==window||/*}scroll-task*/move(p.scrollLeft,left,p.scrollWidth-p.clientWidth)||move(p.scrollTop,top,p.scrollHeight-p.clientHeight))node.scrollTo({left,top,behavior:'instant'});
}
/*scroll-task{*/(task?placeNow:requestAnimationFrame)/*}else{*/requestAnimationFrame/*}scroll-task*/(()=>{if(/*scroll-task{*/!task&&(/*}else{*//*}scroll-task*/epoch!==routeScrollEpoch||/*native-pop{*/entry.key/*}else{*/key/*}native-pop*/!==historyEntry().key||!r.isConnected/*scroll-task{*/)/*}else{*//*}scroll-task*/)return;let waiting/*scroll-task{*//*}else{*/=false/*}scroll-task*//*split-top{*/,outside=false;
const listPath=saved?.nodes?.length&&routeSplitShown?routePath(routeSplitPane):null;
const waitAt=path=>{waiting=true;outside||=!listPath?.length||!listPath.every((key,i)=>key===path[i]);};
/*}else{*/;/*}split-top*//*direct-scroll{*/let [owner]=routeScrollers();/*}else{*/const reset=new Set(/*retained-scroll{*/selection&&!restore?routeScrollReset(selection/*split-top{*/,skip/*}else{*//*}split-top*/):/*}else{*//*}retained-scroll*/routeScrollers(/*split-top{*/skip/*}else{*//*}split-top*/));/*}direct-scroll*//*scroll-index{*/const index=saved&&new Map();/*}else{*//*}scroll-index*//*control.window-before*/for(/*control.scroll-binding*/ [path,x,y/*frame-record{*/,frame/*}else{*//*}frame-record*/]of saved?.nodes||[]){const node=routeNode(path/*frame-record{*/,saved.visit,frame/*}else{*//*}frame-record*//*split-top{*/,skip||true/*}else{*//*}split-top*//*scroll-index{*/,index/*}else{*//*}scroll-index*/);/*split-top{*/if(node===false)continue;/*}else{*//*}split-top*/if(routeShown(node)){/*direct-scroll{*/if(owner===node)owner=null;/*}else{*/reset.delete(node);/*}direct-scroll*//*scroll-peers{*/if(movedPanes?.has(node))continue;/*}else{*//*}scroll-peers*//*control.restore-row*/place(node,x,y);if(node.scrollLeft!==x||/*control.element-reached*/)/*split-top{*/waitAt(path)/*}else{*/waiting=true/*}split-top*/;}else /*scroll-peers{*/if(!movedPanes||x||y)/*}else{*//*}scroll-peers*//*overlay-scroll{*/if(x||y||!node?.closest('dialog:not([open]),[popover]:not(:popover-open)'))/*}else{*//*}overlay-scroll*//*split-top{*/waitAt(path)/*}else{*/waiting=true/*}split-top*/;}/*direct-scroll{*/if(owner)place(owner,0,0);/*}else{*/for(const node of reset)place(node,0,0);/*}direct-scroll*//*control.window-after*/if(saved||!restore)place(window,left,top);/*scroll-task{*/if(task)return;/*}else{*//*}scroll-task*/if(saved&&/*scroll-peers{*/!movedPanes&&/*}else{*//*}scroll-peers*/(scrollX!==/*control.window-reached*/))/*split-top{*/waiting=outside=true/*}else{*/waiting=true/*}split-top*/;/*split-top{*/scrollOutside=outside;routeScrollPreserved=waiting?skip:undefined;/*}else{*//*}split-top*/routeScrollWaiting=waiting?/*native-pop{*/entry.key/*}else{*/key/*}native-pop*/:null;if(waiting){routeScrollObserver.observe(r,{subtree:true,childList:true,attributes:true,characterData:true});routeScrollObserver.observe(document.head,{childList:true});}});}
function /*scroll-task{*/scrollCancel/*}else{*/routeScrollCancel/*}scroll-task*/(/*scroll-peers{*/event/*}else{*//*}scroll-peers*/){/*scroll-peers{*/
 if(event&&routeScrollWaiting){
   const pane=event.target.closest?.(/*split-top{*/scrollers/*}else{*//*retained-scroll{*/scrollers/*}else{*/routeScrollQuery/*}retained-scroll*//*}split-top*/);
   if(pane){
     movedPanes??=new WeakSet();
     if(movedPanes.has(pane))return;
     for(const target of event.composedPath())movedPanes.add(target);
     return routeScrollRestore(true);
   }
 }
/*}else{*//*}scroll-peers*/routeScrollWaiting=null;/*split-top{*/routeScrollPreserved=undefined;scrollOutside=false;/*}else{*//*}split-top*/routeScrollEpoch++;routeScrollObserver.disconnect();}
addEventListener('keydown',e=>{if(e.key==='Tab'&&!e.defaultPrevented)/*scroll-task{*/scrollCancel/*}else{*/routeScrollCancel/*}scroll-task*/(e);});
addEventListener('wheel',/*scroll-task{*/scrollCancel/*}else{*/routeScrollCancel/*}scroll-task*/,{passive:true});addEventListener('touchmove',/*scroll-task{*/scrollCancel/*}else{*/routeScrollCancel/*}scroll-task*/,{passive:true});
r.addEventListener('load',()=>{if(routeScrollWaiting)routeScrollRestore(true);},true);
"#;

pub(crate) fn scroll_kinds(plan: &Plan) -> Vec<usize> {
    use exact_kernel_style::{NodeType, StyleId};
    plan.nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            [NodeType::ScrollView as u8, NodeType::List as u8].contains(&n.node_type)
                || n.bindings.iter().any(|b| {
                    let b = plan.binding(b);
                    b.kind == exact_plan::BindingKind::Style
                        && [StyleId::OverflowX as u16, StyleId::OverflowY as u16].contains(&b.id)
                })
        })
        .map(|(i, _)| i)
        .collect()
}

pub(crate) fn capture_nodes(
    plan: &Plan,
    kinds: &[usize],
    query: &str,
    node: &str,
    direct: bool,
) -> String {
    let overlay = kinds.iter().any(|&site| {
        crate::mode::ancestry(plan, Some(NodesId(site as u32)))
            .any(|id| crate::routes::dialog_or_popover(plan, id.0 as usize))
    });
    if overlay {
        format!("Array.from({query}).filter(n=>n.scrollLeft||n.scrollTop||!n.closest('dialog,[popover]')).map(n=>{node})")
    } else if direct {
        format!("{query}.map(n=>{node})")
    } else {
        format!("Array.from({query},n=>{node})")
    }
}

fn shared_paths(plan: &Plan, kinds: &[usize]) -> bool {
    let repeated = |id| {
        plan.region(id).kind == RegionKind::Each
            && !router_tabs(plan, id)
            && entry_tabs(plan, id).is_none()
    };
    let mut parents = std::collections::HashSet::new();
    for &site in kinds {
        let mut at = Some(NodesId(site as u32));
        while let Some(id) = at {
            let node = plan.node(id);
            let (mut parent, mut arm) = (node.parent, node.arm);
            while let (None, Some(id)) = (parent, arm) {
                let region = plan.arm(id).region;
                if repeated(region) {
                    return true;
                }
                let row = plan.region(region);
                (parent, arm) = (row.parent, row.arm);
            }
            if kinds.len() > 1 && !parents.insert(parent) {
                break;
            }
            at = parent;
        }
    }
    // Several saved paths can scan the same siblings even outside a repeated arm.
    kinds.len() > 1
        && plan.regions.iter().enumerate().any(|(i, row)| {
            repeated(RegionsId(i as u32))
                && parents.contains(&dom_parent(plan, row.parent, row.arm))
        })
}

pub(crate) fn scroll_selector(plan: &Plan, kinds: &[usize], literal: bool) -> String {
    let mut selectors = Vec::new();
    for &id in kinds {
        if id == 0 || id * 10 >= plan.nodes.len() {
            selectors.push(format!("[data-k^=n{id}]"));
        } else {
            selectors.push(format!(r#"[data-k=n{id}],[data-k^="n{id}["]"#));
        }
        if crate::projection::props::has_prop(plan, id, exact_kernel_style::PropId::Markup) {
            selectors.push(format!("[data-k^=m{id}-]"));
        }
    }
    let selector = selectors.join(",");
    if literal {
        format!(":is({selector}):not([hidden],[inert],:scope :is([hidden],[inert]) *)")
    } else {
        selector
    }
}

pub(crate) fn scroll_session(
    plan: &Plan,
    kinds: &[usize],
    retained: bool,
    task: bool,
    carry: bool,
    private: bool,
    (keep_rows, document_window): (bool, bool),
) -> Result<String, String> {
    use crate::projection::nodes::{disposition, Disposition::Element, SVG};
    use crate::routes::select_template;
    const FOCUS: &str = "{focus,focusVisit:routeTop()[0],focusFrame:/*frame-record{*/routeOwner(node)/*}else{*/null/*}frame-record*/}";
    let split = crate::routes::split::selected(plan);
    let columns = !plan.route_splits.is_empty();
    const SAVE: &str = "/*private-rows{*/savePaths/*}else{*/writeRecord/*}private-rows*/";
    let svg = plan.nodes.iter().enumerate().any(|(site, node)| {
        crate::routes::split::pane(plan, site)
            && exact_kernel_style::NodeType::from_wire(node.node_type)
                .is_some_and(|kind| matches!(disposition(kind), Element(_, SVG)))
    });
    let single = matches!(kinds, [id] if !split && !retained && !svg
        && crate::control::unconditional(plan, &plan.node(NodesId(*id as u32)))
        && !crate::projection::props::has_prop(plan, *id, exact_kernel_style::PropId::Markup));
    // A second pass corrects the placement made in the traversal task.
    // Resetting the saved owner first would publish a second scroll event.
    let direct = single && task && !keep_rows && !document_window;
    const NODE: &str = "[routePath(n),n.scrollLeft,n.scrollTop,/*frame-record{*/routeOwner(n)/*}else{*/null/*}frame-record*/]";
    let node = if keep_rows {
        format!(
            "{{const s=windowLists.get(n),a=s?.leading;if(a!==void 0)s.heights.leading=a&&[key,...a];return {NODE};}}"
        )
    } else {
        NODE.into()
    };
    let nodes = capture_nodes(plan, kinds, "routeScrollers()", &node, direct);
    let scroll = format!(
        "(fields??={{}}).scroll={{visit:routeTop()[0],window:[scrollX,scrollY],nodes:{nodes}}};"
    );
    let (runtime, capture, restore, commit) = if kinds.is_empty() {
        (
            String::new(),
            format!("if(focus.length){SAVE}({FOCUS});"),
            "",
            "if(published&&changed&&!traversing/*native-pop{*/&&!target/*}else{*//*}native-pop*/)scrollTo({left:0,top:0,behavior:'instant'});",
        )
    } else {
        (
            {
                let literal = !split && !retained;
                let name = if literal {
                    "routeScrollQuery"
                } else {
                    "scrollers"
                };
                let selector = scroll_selector(plan, kinds, literal);
                let runtime = crate::control_emission::parts(
                    &format!("const {name}='{selector}';{SCROLL_RUNTIME}"),
                    &[("retry-identity", RETRY_IDENTITY)],
                )?;
                crate::list_window::route_restore(&runtime, keep_rows, document_window, split, task)?
            },
            if keep_rows {
                format!(
                    "let fields=focus.length?{FOCUS}:null;const key=historyEntry().key;if(/*scroll-peers{{*/movedPanes||/*}}else{{*//*}}scroll-peers*/routeScrollWaiting!==key){{{scroll}}}if(fields){SAVE}(fields);"
                )
            } else {
                format!("let fields=focus.length?{FOCUS}:null;if(/*scroll-peers{{*/movedPanes||/*}}else{{*//*}}scroll-peers*/routeScrollWaiting!==historyEntry().key){scroll}if(fields){SAVE}(fields);")
            },
            "routeScrollRestore(/*continuation{*/sameVisit?'same':/*}else{*//*}continuation*/true);",
            if task {
                // A first link installs the continuation before later panes can mount.
                "if(changed/*native-pop{*/&&!target/*}else{*//*}native-pop*/){/*split-placement{*/routeScrollKeep=traversing!==true&&now.length<old.length/*tabs{*/&&!tabChanged/*}else{*//*}tabs*/&&old[0][0]===now[0][0]&&old[0][2]===now[0][2]&&/*split-decl{*/routeSplitShown/*}else{*/matchMedia(routeSplitMedia.media).matches/*}split-decl*/&&routeSplitRetained;/*}else{*//*}split-placement*/if(published&&traversing!==true&&r.isConnected/*split-placement{*/&&!routeScrollKeep/*}else{*//*split-top{*/&&!(routeSplitRetained&&now.length<old.length/*tabs{*/&&!tabChanged/*}else{*//*}tabs*/)/*}else{*//*}split-top*//*}split-placement*/){routeScrollRestore(false,true);}if(!traversing/*continuation{*/||traversing==='install'/*}else{*/&&place/*}continuation*/)routeScrollRestore(!published&&!foreign);}"
            } else {
                "if(changed&&!traversing/*native-pop{*/&&!target/*}else{*//*}native-pop*//*continuation{*//*}else{*/&&place/*}continuation*/)routeScrollRestore(!published&&!foreign);"
            },
        )
    };
    let carry = split && task && carry;
    let runtime = select_template(&runtime, "split-placement", carry);
    let runtime = select_template(&runtime, "scroll-task", task);
    let runtime = select_template(&runtime, "split-decl", columns);
    let runtime = select_template(&runtime, "split-top", split);
    let runtime = select_template(&runtime, "svg-scroll", svg);
    let runtime = select_template(&runtime, "single-scroller", single);
    let runtime = select_template(&runtime, "retained-scroll", retained);
    let mut runtime = select_template(&runtime, "direct-scroll", direct);
    if retained {
        runtime.push_str(include_str!("route-retained-scroll.js"));
    }
    let paths = private
        .then(|| private_pattern(plan))
        .flatten()
        .map(|pattern| {
            let source = include_str!("route-recorded-paths.js");
            format!("const pathFields=['focus','focusVisit','focusFrame','scroll'],privateKey={pattern};{source}")
        });
    let shell_travel = plan.facts.route_options.client_shell
        && plan.route_guards.is_empty()
        && crate::routes::has_navigate_handler(plan);
    let source = [
        paths.as_deref().unwrap_or_default(),
        &crate::routes::session_template()?,
        r#"function routeCapture(/*startup{*/event/*}else{*//*shell-travel{*/event/*}else{*//*}shell-travel*//*}startup*/){/*startup{*/if(adoption&&event){if(!event.destination.sameDocument&&event.downloadRequest===null)adoption=event.signal;return;}/*}else{*//*}startup*/if(!published||traversing||publishing/*native-pop{*/||pending/*}else{*//*}native-pop*/||routeAddress()!==routeTop()[2])return;
const node=/*shell-travel{*/routeOpener(document.activeElement,event)/*}else{*/document.activeElement/*}shell-travel*/,focus=routePath(node);"#,
        &capture,
        r#"}
function routeHeading(node=r,within=false){if(/*split-top{*/node.matches('[data-route-top=false]')||/*}else{*//*}split-top*/node.inert||node.hidden)return;within||=!!node.getAttribute('data-route-frame');if(within&&(/^h[1-6]$/i.test(node.tagName)||node.getAttribute('role')==='heading'))return routeVisible(node)?node:null;for(const child of node.children){const heading=routeHeading(child,within);if(heading)return heading;}}
function routeRestore(record=/*private-rows{*/entryPaths/*}else{*/current/*}private-rows*/()/*continuation{*//*route-scroll{*/,sameVisit/*}else{*//*}route-scroll*//*}else{*//*}continuation*/){let node=routeNode(record.focus/*frame-record{*/,record.focusVisit,record.focusFrame/*}else{*//*}frame-record*/);if(!routeVisible(node)){node=routeHeading()||routeHeading(r,true);if(node)node.setAttribute('tabindex','-1');}node?.focus({preventScroll:true});"#,
        if direct {
            "if(r.isConnected&&record.scroll?.visit===routeTop()[0])routeScrollRestore(true,true);"
        } else {
            ""
        },
        restore,
        if retained { "routeScrollConfirm(false,routeTop());" } else { "" },
        "}\n",
        &runtime,
        &select_template(include_str!("route-focus.js"), "scroll-task", task),
        include_str!("route-commit.js"),
        "  ",
        if retained { "/*native-pop{*/if(!target)/*}else{*//*}native-pop*/routeScrollConfirm(tabChanged,top);" } else { "" },
        // A query edit within the same visit keeps the current reading position.
        if shell_travel { "if(prev?.[0]!==top[0]||prev?.[5]!==top[5])" } else { "" },
        &select_template(commit, "tabs", crate::routes::expanded(plan)),
        include_str!("route-receipt.js"),
    ]
    .concat();
    let simple = !private && !shell_travel && plan.route_guards.is_empty() && back_or_select(plan);
    let plain = simple && kinds.is_empty();
    let source = select_template(&source, "focus-only", plain);
    let source = select_template(&source, "recent-push", plain || simple && single);
    let source = select_template(&source, "private-rows", paths.is_some());
    let source = select_template(&source, "shell-travel", shell_travel);
    let source = select_template(&source, "route-scroll", !kinds.is_empty());
    let repeats = plan.regions.iter().any(|row| row.kind == RegionKind::Each);
    let source = select_template(&source, "wide-lookup", single && repeats);
    let source = select_template(&source, "stack-hash", plan.facts.route_options.stack_hash);
    let source = select_template(&source, "split-decl", columns);
    let source = select_template(&source, "split-scroll-reader", split && !kinds.is_empty());
    let source = select_template(&source, "split-placement", carry);
    let source = select_template(&source, "split-top", split);
    let source = select_template(&source, "tx-split", plan.facts.tx_split);
    let shared = shared_paths(plan, kinds);
    let indexed = retained && (split || kinds.len() > 1) || shared;
    let source = select_template(&source, "scroll-peers", kinds.len() > 1 || shared);
    Ok(select_template(&source, "scroll-index", indexed))
}

pub(crate) fn back_or_select(plan: &Plan) -> bool {
    let calls = [Stdlib::Back, Stdlib::Select, Stdlib::Reset].map(|op| op as u64);
    plan.actions.iter().any(|action| {
        instructions(plan.code(action.body))
            .flatten()
            .any(|i| i.op == Opcode::Call && calls.contains(&i.args[0]))
    })
}

pub(crate) fn client(plan: &Plan) -> bool {
    plan.routes.iter().any(|r| r.tab)
        || (plan.resources.is_empty() && back_or_select(plan))
        || !plan.route_guards.is_empty()
        || !plan.redirects.is_empty()
        || plan
            .resources
            .iter()
            .any(|r| plan.type_(r.ty).kind == exact_plan::TypeKind::Record || !r.each.is_empty())
}

pub(crate) fn scalar_session(plan: &Plan) -> bool {
    plan.router.is_some()
        && !crate::routes::expanded(plan)
        && plan.mutations.is_empty()
        && !crate::admission::clock::enabled(plan)
        && ((!plan.handlers.is_empty() && !crate::resource::slots(plan).is_empty())
            || (!plan.resources.is_empty() && !plan.facts.replies.sites.is_empty()))
}
