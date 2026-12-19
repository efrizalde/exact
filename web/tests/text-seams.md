# Emitted text seams

The inventory covers production Rust calls to `replace`, `replacen`,
`replace_range`, `find`, `split_once`, `split`, `strip_prefix` and `strip_suffix`
that locate or edit emitted JavaScript. It also includes document edits that
place JavaScript. Plan lookups, URL parsing, escaping strings and test mutations
are not hooks. The mechanism matrix's `selection` fields locate the selectors.

`checked` means the hook refuses absent or duplicate anchors and has a retained
seed. `ordered` means another transform can touch the same text: its application
order is part of the composition. `fragile` means unchecked cardinality or a
text boundary remains; a future transform can silently miss or remove code.
The matrix checks current combinations, not arbitrary future emitter changes.

| Site | Expected text | Other writers and risk |
| --- | --- | --- |
| commands.rs `module_turn` | `function turn(body` | Data modules with ordered commands rename the transaction after sources select the retry argument. A seed checks absent and duplicate declarations. |
| commands.rs `HOOKS` | `forced=new Set();edits=[];ended=new Set();` | Turn counters prepend at the function opening; sources and timers leave reset intact. Checked; no current writer inserts inside. |
| commands.rs `HOOKS` | `/*turn.commands*/`, `/*turn.effects*/` | Own named points; derive validation and clocks own separate points. Checked when commands selected. Removed when unused. |
| mutation.rs validation | `/*turn.validate*/` | Own named point in full and region turn templates. Checked, including empty validation. Runs before view, command preparation, commit and effects. |
| mutation.rs finite | `/*finite*/` | Full and region templates own one marker. Timers, commands and sources do not edit it. Unchecked removal/insertion; fragile to template changes. |
| mutation.rs release telemetry | `,capabilities=[],work=[],cancelled=[],deliveries=[]`; `capabilities.push(capability);`; `cancelled.push(entry.capability.ticket);`; `work.push({ticket,forced,method:request.method,url:request.url,body:request.body,headers:request.headers});`; `deliveries.push({ticket:capability.ticket,kind:reply.kind||'Response',verdict:result});` | Development stripping precedes source and timer rewrites; region templates intentionally omit these. No current competing writer. Unchecked; fragile to telemetry edits. |
| mutation.rs release delivery | `function complete(capability,reply){const result=deliver(capability,reply);return result;}` | Matches after telemetry stripping; sources later rewrite transport delivery. Ordered and unchecked. |
| mutation.rs deferred development | `defer=false,`; `defer?'Accepted':`; `hidden||defer||pumping` | Full template only; region intentionally lacks them. Sources later replace schedule sequence. Unchecked; no current selected writer interferes. |
| mutation.rs numeric request | `args.forEach(finite);` | Removed before source request helpers are attached. Sources supply their own finite argument checks. Unchecked, ordered. |
| mutation.rs routed snapshot | `return {slots:read(),`; `restore(saved.slots);`; `function commitView(){patch(r,prepared);}` | The routed turn checks all three points before bindings add versions. |
| mutation.rs route gate | `sync();gates();` | Visit-state rewrites `sync();routeGates();` later. Keyed sources replace the gates definition, not call. Checked; ordered. |
| mutation.rs equality | complete `derive::equality()` declaration | Derives and transaction runtime share equality; removal precedes helper insertion. Checked. No other writer touches declaration. |
| mutation.rs derive definitions | `const r=document.currentScript.parentElement;` | Definitions prepend before bindings; later region extraction removes this declaration. Checked; ordered. |
| mutation.rs each extraction | `function each(` to `function patch(` in resource.js | Reads immutable template, not composed output. No selected writer can alter it. Unchecked split/panic on template change. |
| mutation.rs host runtime | `hostTargets[0][e.resource]` | Keyed resources translate member index to family; no other writer. Checked. |
| turn_work.rs | `function turn(body){`; `$num=s=>{` | Scope wiring later prefixes turn body but preserves opening; helper number counter is selected before script injection. Checked; ordered. |
| clock.rs | `/*clock.sample*/()=>performance.now()`, `/*clock.prepare*/`, `/*clock.release*/`, `/*clock.retire*/` | Separate points from derive/command hooks. Checked when enabled; region template omits sample. Disabled stripping unchecked. Source spent rewrite consumes the resulting release sequence. Ordered. |
| clock.rs interval | `t.at=Infinity;turn(t.f);` | Reads immutable clock.js before attachment. Checked; no competing writer. |
| events.rs resource wiring | `node.onclick=row.press||null;` | Resource attachment preserves the fallback used by repeated owners. Checked and ordered. |
| control/emission.rs row template | Named `/*control.* */` fields in the row template | The event emitter supplies input and click attachments as values. The control writer supplies publication and retirement. Static template anchors are checked before authored content is assembled. |
| bindings.rs DOM | `_door` declaration; old-node `Map` declaration; `function patch(parent,rows){`; `old.delete(row.key);if(!node)`; `node._press=row.press;`; full row-text update block | Adds retained-row skips, keyed adoption, controlled input restore and text caching before inert projection, scoped ids, SVG, presence and metadata. Checked. `_press` suffix deliberately preserved. Ordered. |
| bindings.rs scoped cache | `return old.value;` (two); `const value=compute();` (two); `{inputs,value}` (two); `if(!visible)return old?.value||[];` (one) | Applied only to immutable bindings.js. Exact counts checked with seeds; no competing writer. |
| bindings.rs instance hooks | `routeSeen=new Set()`; `routeSeen.add(identity)`; `routeLocal(slot,key).value=value;` | Applied to route-instances.js before attaching it. Checked; no competing writer. |
| bindings.rs commit hooks | `function turn(body){`; `routeSeen=new Set();return`; route-local deletion loop; `instances:structuredClone(routeLocals)`; `routeLocals=saved.instances;` | Runs after instance snapshot additions and turn counter; retains turn opening. Checked, ordered. |
| sources.rs helper extraction | prefix before `function $pointer` | Reads immutable sources.js; no selected writer. Unchecked template split. |
| sources.rs spent release | `release();scan(true);verdict='Accepted';` or `tick(timing);release();scan(true);verdict='Accepted';` | Clock inserts timing first; dialogs release before this sequence. Both complete sequences checked. Fragile if a new effect inserts inside; order explicit today. |
| sources.rs spent refusal | `forced.clear();scan(false);verdict=`; `}schedule();return verdict;`; `turn(apply({failure:['error',turn.error.message,'']}))` | Release stripping happens first. Queue continuation policy chooses replacement; no other selected writer inserts inside. Checked; ordered. |
| sources.rs gate selection | `function gates(){` through `/*resource.gates.end*/` | Keyed requests replace the definition. A scalar routed read that retries through the route turn omits it. Both boundaries must occur once. |
| sources.rs decoder range | `function scalar(` through `function snapshot(` | Removes legacy decoders after finite marker insertion. Both boundaries checked; no other selected writer inserts in this range. Fragile to template expansion. |
| sources.rs transport | full fetch `.then(async response=>complete(...)).catch(error=>complete(...));` chain | Applied after release stripping. Timers and commands do not edit it. Checked. |
| sources.rs pointer reply | `row.decode(parsed)` | Pointer helper selects declared wire projection. No competing writer. Checked. |
| nodes.rs image helper | `<script>(()=>{` | Expr helpers and head helpers preserve this opening. Checked; ordered. |
| nodes.rs scoped IDs | entire `function each(` line from resource.js; `return emit(v,id+':'+ordinal);` within it | Source/route views do not edit shared each; scope wrapper adds `$ids` push/pop. Both checked. Fragile if another feature modifies each first. |
| nodes.rs symbols | `else patch(node,row.children);` | Head appends work at patch end, bindings change its opening/row text, SVG changes creation. Checked; no current writer changes this branch. |
| nodes.rs SVG | `document.createElement(row.tag)` | Applied after bindings/events. Presence changes only attributes. Checked. |
| nodes.rs presence | `if(node.getAttribute(name)!==String(value))node.setAttribute(name,value);` | Bindings preserve attribute update; head uses a different function. Checked. |
| props.rs image alt | `'aria-label':` or ` aria-label=` | Within one image's locally generated attributes, before joining the page; no other mechanism writes this string. Unchecked one replacement; fragile to attribute shape changes. |
| props.rs viewport | complete default viewport meta | Only standalone document; no other writer changes viewport. Checked. |
| head.rs document | `<title>` through `</title>`; `</head>` | Applied after page rendering; viewport edits a different tag. Closing/head insert checked, title uses first match. Fragile to title-like user text unless escaped. |
| head.rs live | `for(const node of old.values())node.remove();}`; `<script>(()=>{` | Runs after DOM, binding, route, symbol and SVG transforms. These preserve patch ending; helper opening remains. Checked; fragile if another feature appends patch-end work without retaining seam. |
| expr.rs helpers | presence of `name(` and helper declaration prefix before `=`; `<script>(()=>{` | Helpers are selected from emitted calls and injected after projection. Other helpers preserve opening. Text selection can see authored literals; insertion unchecked. Fragile to helper-looking author text or changed wrapper. |
| routes.rs focus landing | `/*arrival.cover*/`, `/*arrival.pane*/`, `/*arrival.overlay*/` and `/*route.blur*/` | The route session checks each hook once after template selection. The cover selector depends on how the author declared the split. |
| routes.rs navigation hooks | `/*action*/`, `/*owner*/`, `})();</script>` | Route listener attaches to final script after other lowering. Checked; unrelated helpers preserve wrapper. |
| routes.rs fragment href | `function routeHref(` | Renames the immutable route-href.js function before adding the fragment wrapper. Checked; no competing writer. |
| routes.rs and region_cold.rs | `/*route.path*/`, `/*route.valid*/` and `/*route.ancestor*/` | The session and cold loader share path capture, record validation and ancestor resolution. Each template slot must occur once before the publisher selects plan alternatives. |
| routes.rs runtime alternatives | complete route-session.js and route-dev.js; `/*tabs{*/`, `/*}else{*/`, `/*}tabs*/` | Reads immutable templates and selects tab alternatives. No competing writer before this substitution. Unchecked replacement; split panics on malformed alternatives. |
| routes.rs scalar router | `let nav;`; `d.row.notfound?1:depth`; root-name lookup expression | Operates on locally authored scalar route prelude before composing. No other writer; unchecked. |
| routes.rs scalar DOM extraction | segment after shared `function each(` helper through `r.exact=`; `node.onclick=row.press||null;` | Reads immutable resource.js, then removes its press attachment before listener setup. No other selected writer; unchecked split and replacement. |
| routes.rs instance view | `const view=()=>` to `;const sourceNames=` | Extracts emitted view before per-instance rewriting; head helpers may contain views only in their own functions. First boundaries unchecked cardinality. Fragile to authored strings containing boundaries. |
| routes.rs code_replace | tokenized exact generated body/handler expression | Lexical scanner skips quoted strings. Initializers replace matching owner bodies; captured inputs replace handler bodies. Zero matches are not refused. Fragile to body changes and repeated identical bodies. |
| routes.rs instance actions | `e=>{e.stopPropagation();`; `gates();render()}` | Wraps plain route actions in transactions only when no existing transactional mechanism is selected. Unchecked; conditional exclusions prevent current writers clashing. |
| routes.rs nested instance keys | `(items)=>{const k='r{id}:'+key;`; `})([v,...items]))` | Selected foreach scopes only; input/captured-body rewrites happen first. Unchecked. Binding subtree wrapping may alter expression surroundings: fragile. |
| mutation_host.rs and route_kept.rs | `/*control.late-save*/`, `/*control.late-restore*/`, `/*control.instance-save*/`, `/*control.instance-restore*/` and the patch commit | The template checks each point once. Instance rollback follows resources and mutations. Bindings add their versions at the instance hooks. |
| routes.rs and mutation.rs scalar visit | `VISIT_SESSION`, routed turn and development commit forwarding | Session and turn hooks operate on runtime templates before composition. Scalar restore is appended after the slot accessors, and the turn passes its prepared visit to commit. |
| regions.rs script extraction | script containing `const sourceNames=`; `<script>`/`</script>`; `const view=` to `;const sourceNames=` | Reads full and per-route script before region splitting. Derive/head helpers precede view. Unchecked first-match splits; fragile to authored seam-like text. |
| regions.rs continuation hooks | `routeInput(destination,owner);`; optional `document.currentScript.remove();`; `adopt(r,view());turn(()=>{});`; `const r=document.currentScript.parentElement;`; slot initializer `let sN=...;`; initial routeURL expression; `/*region.start*/` | Cold region splitter owns these after route lowering; then hands off root scalars. Checked; optional script removal guarded by presence. Plain and structural continuations share this path. |
| regions.rs wrappers | `(()=>{` and `})();`; continuation `})` | Removes full script wrapper and appends return function. Checked presence, not duplicate cardinality. No earlier selected writer changes wrapper. |
| regions.rs cold documents | first `<script>` through `</script>` | Removes selected inline runtime before adding region loader. User text escaped; no other writer after. Unchecked first match; later script tags remain. |
| regions.rs loader | `/*region.kernel*/`, `/*region.paths*/`, `/*region.routes*/` | Own named points in immutable region-loader.js. Checked, no competing writer. |
| lib.rs joined document | `<style>body{margin:0` | Adds joined root height to the document shell, after viewport/head edits. No JS writer touches it; unchecked one match. |

Remaining fragile seams are listed here rather than broadened by permissive
matching. Named publication points eliminate the observed interference without
changing a page that selects neither mechanism. Migrating whole view extraction
or arbitrary handler-body rewriting needs a structured emitted representation;
it is larger than this publication-order repair.
