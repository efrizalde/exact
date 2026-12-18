//! Sensitive controls and build-time value dependencies (LLP 1172.007.000 D5).
use crate::{
    address_check::{self, Sink},
    plan::Plan,
    projection::props,
};
use exact_kernel_style::{NodeType, PropId};
use exact_plan::bytecode::instructions;
use exact_plan::{Code, NodesRow, Opcode, RegionKind, Stdlib, StrId};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
};

pub(crate) fn indices(
    plan: &Plan,
    reached: &[u32],
    cached: &Excluded,
) -> Result<Vec<usize>, String> {
    let slots = cached.get_or_init(|| excluded(plan));
    let slots = slots.as_ref().map_err(Clone::clone)?;
    Ok(reached
        .iter()
        .enumerate()
        .filter_map(|(index, &slot)| {
            slots
                .get(slot as usize)
                .copied()
                .unwrap_or(false)
                .then_some(index)
        })
        .collect())
}

pub(crate) type Excluded = OnceCell<Result<Vec<bool>, String>>;

pub(crate) fn first_sensitive_field(plan: &Plan) -> Option<usize> {
    // Classification may lower expressions, but it must not select page helpers.
    let probe = Plan::new(plan);
    let mut failures = vec![None; plan.regions.len()];
    probe
        .nodes
        .iter()
        .enumerate()
        .find_map(|(site, node)| sensitive(&probe, &mut failures, site, &node).then_some(site))
}

fn sensitive(plan: &Plan, failures: &mut [Option<bool>], site: usize, node: &NodesRow) -> bool {
    let could_be_input = if node.node_type == NodeType::TextInput as u8 {
        true
    } else {
        match crate::projection::nodes::plan_element(plan, node) {
            Ok((tag, _)) if tag == "select" => false,
            Ok((tag, _)) if tag != "input" => return false,
            _ => true,
        }
    };
    let mut property = |id, test: &dyn Fn(&str) -> bool| {
        props::binding(plan, site, id).is_some_and(|binding| {
            if let Some(value) = crate::routes::split::literal_value(plan, binding.expr) {
                return test(value);
            }
            let mut scope = props::site_scope_cached(plan, node.parent, node.arm, failures);
            scope.finite_items = true;
            scope.budget = Some(Default::default());
            crate::expr::finite(
                plan,
                binding.expr,
                &scope,
                &mut |value| match value.as_str() {
                    Some(value) if !test(value) => Ok(String::new()),
                    _ => Err("field can be sensitive".into()),
                },
            )
            .is_err()
        })
    };
    if could_be_input
        && property(PropId::Type, &|value| {
            value.eq_ignore_ascii_case("password")
        })
    {
        return true;
    }
    // HTML autofill processing step 8 falls back to the default for a token
    // list ending in off. Excluding it here also covers ambiguous lists.
    // Step 15 records webauthn as a credential type and keeps the preceding
    // autofill field, so username webauthn leaves the username text ordinary.
    property(PropId::Autocomplete, &|value| autofill(value, true))
}

fn autofill(value: &str, sensitive: bool) -> bool {
    value.split_ascii_whitespace().any(|token| {
        let token = token.to_ascii_lowercase();
        token.starts_with("cc-")
            || matches!(
                token.as_str(),
                "one-time-code" | "current-password" | "new-password"
            )
            || sensitive
                && matches!(
                    token.as_str(),
                    "off" | "transaction-currency" | "transaction-amount"
                )
    })
}

fn credential<'p>(
    raw: &'p exact_plan::Plan,
    probe: &OnceCell<Plan<'p>>,
    failures: &mut [Option<bool>],
    site: usize,
    node: &exact_plan::NodesRow,
) -> bool {
    let mut property = |id, test: fn(&str) -> bool| {
        props::binding(raw, site, id).is_some_and(|binding| {
            if let Some(value) = crate::routes::split::literal_value(raw, binding.expr) {
                return test(value);
            }
            let plan = probe.get_or_init(|| Plan::new(raw));
            let mut scope = props::site_scope_cached(plan, node.parent, node.arm, failures);
            scope.finite_items = true;
            crate::expr::any_finite_alternative(plan, binding.expr, &scope, test)
        })
    };
    property(PropId::Type, |value| value.eq_ignore_ascii_case("password"))
        || property(PropId::Autocomplete, |value| autofill(value, false))
}

fn excluded(plan: &Plan) -> Result<Vec<bool>, String> {
    let probe = Plan::new(plan);
    let mut failures = vec![None; plan.regions.len()];
    let mut private = vec![false; plan.actions.len()];
    for (site, node) in plan.nodes.iter().enumerate() {
        if !node.handlers.is_empty() && sensitive(&probe, &mut failures, site, &node) {
            for handler in node.handlers.iter() {
                private[plan.handler(handler).action.0 as usize] = true;
            }
        }
    }
    if !private.iter().any(|&value| value) {
        return Ok(Vec::new());
    }

    let mut graph = Graph::new(plan, false)?;
    let secret = graph.value([]);
    for (id, action) in plan
        .actions
        .iter()
        .enumerate()
        .filter(|(id, _)| private[*id])
    {
        for write in action.writes.iter() {
            graph.edge(secret, plan.write(write).slot.0 as usize);
        }
        let Action { params, frame, .. } = graph.actions[id];
        for param in params..frame {
            graph.edge(secret, param);
        }
    }
    graph.walk(plan)?;
    let mut marked = graph.close(&[secret]);
    marked.truncate(plan.slots.len());
    Ok(marked)
}

#[path = "address_payloads.rs"]
mod address_payloads;

pub(crate) fn addresses(raw: &exact_plan::Plan) -> Result<Vec<(usize, Sink)>, String> {
    if !address_payloads::has_credential_events(raw) {
        return Ok(Vec::new());
    }
    let probe = OnceCell::new();
    let mut failures = vec![None; raw.regions.len()];
    let sites: Vec<_> = raw
        .nodes
        .iter()
        .enumerate()
        .filter_map(|(site, node)| {
            (address_payloads::control(&node)
                && credential(raw, &probe, &mut failures, site, &node))
            .then_some(site)
        })
        .collect();
    if sites.is_empty() {
        return Ok(Vec::new());
    }
    let plan = probe.get_or_init(|| Plan::new(raw));
    let fields = address_payloads::seeds(plan, sites);
    if fields.is_empty() {
        return Ok(Vec::new());
    }
    let mut graph = Graph::new(plan, true)?;
    graph.walk(plan)?;
    address_payloads::attach(&mut graph, plan)?;
    let mut leaks = BTreeSet::new();
    for (site, origins) in fields {
        let seeds: Vec<_> = origins
            .into_iter()
            .map(|(action, param)| graph.actions[action].params + param)
            .collect();
        let marked = graph.close(&seeds);
        leaks.extend(
            graph
                .sinks
                .iter()
                .filter_map(|&(sink, vertex)| marked[vertex].then_some((site, sink))),
        );
    }
    Ok(leaks.into_iter().collect())
}

// A vertex names a value. Sharing intermediate vertices keeps each operand,
// including each reference to a derive or a local, to one edge per use.
struct Graph {
    edges: Vec<Vec<usize>>,
    clean: usize,
    carried: bool,
    sinks: Vec<(Sink, usize)>,
    url_args: BTreeMap<StrId, Vec<usize>>,
    derives: usize,
    resources: usize,
    arms: usize,
    outer_arms: Vec<usize>,
    actions: Vec<Action>,
}

struct Action {
    params: usize,
    frame: usize,
    captures: BTreeMap<usize, usize>,
}

struct Branch {
    end: usize,
    base: usize,
    callbacks: usize,
    locals: usize,
    last_local: Option<usize>,
    tested: usize,
    otherwise: Option<usize>,
    yes: Option<usize>,
    outer: usize,
    short_circuit: bool,
}

impl Graph {
    fn new(plan: &Plan, carried: bool) -> Result<Self, String> {
        let derives = plan.slots.len();
        let resources = derives + plan.derives.len();
        let arms = resources + plan.resources.len();
        let clean = arms + plan.arms.len();
        let mut next = clean + 1;
        let actions = plan
            .actions
            .iter()
            .map(|action| {
                let params = next;
                let frame = params + action.params.len as usize;
                next = frame + 1;
                Action {
                    params,
                    frame,
                    captures: BTreeMap::new(),
                }
            })
            .collect();
        let mut graph = Self {
            edges: vec![Vec::new(); next],
            clean,
            carried,
            sinks: Vec::new(),
            url_args: if carried {
                address_check::url_arguments(plan)?
            } else {
                BTreeMap::new()
            },
            derives,
            resources,
            arms,
            outer_arms: Vec::new(),
            actions,
        };
        if carried {
            graph.outer_arms = plan
                .arms
                .iter()
                .map(|arm| {
                    let owner = plan.region(arm.region);
                    graph.site_scope(plan, owner.parent, owner.arm)
                })
                .collect();
        }
        Ok(graph)
    }

    fn walk(&mut self, plan: &Plan) -> Result<(), String> {
        for (id, slot) in plan.slots.iter().enumerate() {
            let value = self.code(plan, slot.init, 0, self.scope(slot.owner), None)?;
            self.edge(value, id);
        }
        for (id, action) in plan.actions.iter().enumerate() {
            let Action { params, frame, .. } = self.actions[id];
            self.code(plan, action.body, params, frame, Some(id))?;
        }
        for (id, derive) in plan.derives.iter().enumerate() {
            let value = self.code(plan, derive.body, 0, self.scope(derive.owner), None)?;
            self.edge(value, self.derives + id);
        }
        for (id, resource) in plan.resources.iter().enumerate() {
            if self.carried {
                self.resource_address(plan, id, resource)?;
            } else {
                for code in crate::active::resource_inputs(plan, resource) {
                    let value = self.code(plan, code, 0, self.clean, None)?;
                    self.edge(value, self.resources + id);
                }
            }
        }
        for region in &plan.regions {
            let outer = self.site_scope(plan, region.parent, region.arm);
            let bound = if region.kind != RegionKind::When {
                self.code(plan, region.subject, 0, outer, None)?
            } else {
                self.clean
            };
            for (i, arm) in region.arms.iter().enumerate() {
                let scope = self.scope(Some(arm));
                if !self.carried {
                    self.edge(outer, scope);
                }
                if i == 0 {
                    self.edge(bound, scope);
                }
            }
        }
        for (site, node) in plan.nodes.iter().enumerate() {
            let scope = self.site_scope(plan, node.parent, node.arm);
            for handler in node.handlers.iter().map(|id| plan.handler(id)) {
                let action = handler.action.0 as usize;
                let Action { params, frame, .. } = self.actions[action];
                for (i, arg) in handler.args.iter().enumerate() {
                    let value = self.code(plan, plan.arg(arg).expr, 0, scope, None)?;
                    self.edge(value, params + i);
                }
                if self.carried {
                    for (depth, target) in self.actions[action].captures.clone() {
                        self.edge(self.frame_at(scope, depth), target);
                    }
                } else {
                    self.edge(scope, frame);
                }
            }
            if self.carried {
                for property in address_check::PROPERTIES {
                    if let Some(binding) = props::binding(plan, site, property) {
                        let value = self.code(plan, binding.expr, 0, scope, None)?;
                        self.sink(Sink::Property { site, property }, [value]);
                    }
                }
            }
        }
        if !self.carried {
            for mutation in &plan.mutations {
                if let Some(action) = mutation.then {
                    let Action { params, frame, .. } = self.actions[action.0 as usize];
                    let slot = mutation.slot.0 as usize;
                    self.edge(slot, frame);
                    if plan.action(action).params.len != 0 {
                        self.edge(slot, params);
                    }
                }
            }
        }
        Ok(())
    }

    fn resource_address(
        &mut self,
        plan: &Plan,
        id: usize,
        resource: &exact_plan::ResourcesRow,
    ) -> Result<(), String> {
        let Some(arguments) = self.url_args.get(&resource.source).cloned() else {
            return Ok(());
        };
        let param = if let Some((list, _)) = plan.resource_each(resource) {
            self.code(plan, list, 0, self.clean, None)?
        } else {
            self.clean
        };
        let mut url = Vec::new();
        for (i, arg) in resource.args.iter().enumerate() {
            if arguments.contains(&i) {
                url.push(self.code(plan, plan.arg(arg).expr, param, self.clean, None)?);
            }
        }
        self.sink(Sink::Resource(id), url);
        Ok(())
    }

    fn site_scope(
        &self,
        plan: &Plan,
        mut parent: Option<exact_plan::NodesId>,
        mut arm: Option<exact_plan::ArmsId>,
    ) -> usize {
        if self.carried {
            while arm.is_none() {
                let Some(site) = parent else { break };
                let node = plan.node(site);
                parent = node.parent;
                arm = node.arm;
            }
        }
        self.scope(arm)
    }

    fn frame_at(&self, mut frame: usize, depth: usize) -> usize {
        for _ in 0..depth {
            if frame == self.clean {
                break;
            }
            frame = self.outer_arms[frame - self.arms];
        }
        frame
    }

    fn capture(&mut self, action: usize, depth: usize) -> usize {
        if let Some(&vertex) = self.actions[action].captures.get(&depth) {
            return vertex;
        }
        let vertex = self.value([]);
        self.actions[action].captures.insert(depth, vertex);
        vertex
    }

    fn sink(&mut self, sink: Sink, values: impl IntoIterator<Item = usize>) {
        let vertex = self.value(values);
        self.sinks.push((sink, vertex));
    }

    fn scope(&self, arm: Option<exact_plan::ArmsId>) -> usize {
        arm.map_or(self.clean, |id| self.arms + id.0 as usize)
    }

    fn edge(&mut self, read: usize, write: usize) {
        if read != self.clean {
            self.edges[read].push(write);
        }
    }

    fn value(&mut self, inputs: impl IntoIterator<Item = usize>) -> usize {
        let vertex = self.edges.len();
        self.edges.push(Vec::new());
        for input in inputs {
            self.edge(input, vertex);
        }
        vertex
    }

    fn close(&self, seeds: &[usize]) -> Vec<bool> {
        let mut marked = vec![false; self.edges.len()];
        let mut pending = Vec::new();
        for &seed in seeds {
            if !marked[seed] {
                marked[seed] = true;
                pending.push(seed);
            }
        }
        while let Some(read) = pending.pop() {
            for &write in &self.edges[read] {
                if !marked[write] {
                    marked[write] = true;
                    pending.push(write);
                }
            }
        }
        marked
    }

    fn code(
        &mut self,
        plan: &Plan,
        code: Code,
        params: usize,
        frame: usize,
        action: Option<usize>,
    ) -> Result<usize, String> {
        use Opcode::*;
        let mut stack = Vec::new();
        let mut locals = Vec::new();
        let mut branches: Vec<Branch> = Vec::new();
        let mut callbacks = Vec::new();
        let mut control = self.clean;
        let shape = || "visit writes need a structured expression stack".to_string();
        let pop = |stack: &mut Vec<usize>| stack.pop().ok_or_else(shape);
        for instruction in instructions(plan.code(code)) {
            let op = instruction
                .map_err(|error| format!("visit writes need valid plan code: {error:?}"))?;
            loop {
                if branches.last().is_some_and(|branch| {
                    branch.end == op.pc && branch.callbacks == callbacks.len()
                }) {
                    let branch = branches.pop().unwrap();
                    if let std::option::Option::Some(yes) = branch.yes {
                        let no = pop(&mut stack)?;
                        let result = if self.carried && branch.short_circuit {
                            self.clean
                        } else {
                            self.value([branch.tested, yes, no])
                        };
                        stack.push(result);
                    }
                    control = branch.outer;
                } else if callbacks.last().is_some_and(|&(end, _, _)| end == op.pc) {
                    let (_, list, kind) = callbacks.pop().unwrap();
                    let body = pop(&mut stack)?;
                    locals.truncate(locals.len().checked_sub(2).ok_or_else(shape)?);
                    stack.push(if !self.carried {
                        self.value([list, body])
                    } else if kind == Filter {
                        list
                    } else {
                        body
                    });
                } else {
                    break;
                }
            }
            let id = op.args[0] as usize;
            let mut carries = true;
            let arity = match op.op {
                Number | Bool | Str | None | Unit => {
                    stack.push(self.clean);
                    continue;
                }
                LoadSlot => {
                    stack.push(id);
                    continue;
                }
                LoadDerive => {
                    stack.push(self.derives + id);
                    continue;
                }
                LoadResource | PendingResource | FailedResource | FailureResource
                | CurrentResource | HasMoreResource | CappedResource | FailedMoreResource
                | FailureMoreResource | PendingMoreResource => {
                    stack.push(self.resources + id);
                    continue;
                }
                LoadParam => {
                    stack.push(params + id);
                    continue;
                }
                LoadItem | LoadIndex | LoadBound => {
                    stack.push(if !self.carried {
                        frame
                    } else if op.op == LoadIndex {
                        self.clean
                    } else if let std::option::Option::Some(action) = action {
                        self.capture(action, id)
                    } else {
                        self.frame_at(frame, id)
                    });
                    continue;
                }
                PendingMutation | FailedMutation | FailureMutation => {
                    stack.push(if self.carried {
                        self.clean
                    } else {
                        plan.mutations[id].slot.0 as usize
                    });
                    continue;
                }
                LoadLocal => {
                    stack.push(*locals.get(id).ok_or_else(shape)?);
                    continue;
                }
                BindLocal => {
                    locals.push(pop(&mut stack)?);
                    continue;
                }
                DropLocal => {
                    pop(&mut locals)?;
                    continue;
                }
                Pop => {
                    pop(&mut stack)?;
                    continue;
                }
                Return | Refresh | MoreResource | RetryResource => continue,
                Some | Unwrap | Field | Neg => 1,
                Not => {
                    carries = !self.carried;
                    1
                }
                Add | Sub | Mul | Div | Rem | Concat => 2,
                Eq | Ne | Lt | Le | Gt | Ge => {
                    carries = !self.carried;
                    2
                }
                Call => {
                    let function = Stdlib::from_wire(id as u8).ok_or_else(shape)?;
                    carries = !self.carried || address_check::carries(function);
                    function.arity()
                }
                Record => plan.types[id].fields.len as usize,
                List => id,
                NativeProps => id * 2,
                Command => {
                    let start = stack
                        .len()
                        .checked_sub(op.args[1] as usize)
                        .ok_or_else(shape)?;
                    let name = StrId(id as u32);
                    if let std::option::Option::Some(action) = action.filter(|_| self.carried) {
                        let sink = Sink::Command {
                            action,
                            pc: op.pc,
                            name,
                        };
                        match plan.str(name) {
                            "openURL" => self.sink(sink, [*stack.get(start).ok_or_else(shape)?]),
                            "share" => self.sink(sink, [*stack.get(start + 2).ok_or_else(shape)?]),
                            _ => {}
                        }
                    }
                    stack.truncate(start);
                    continue;
                }
                StoreSlot => {
                    let value = pop(&mut stack)?;
                    if let std::option::Option::Some(action) = action.filter(|_| {
                        self.carried
                            && plan.router
                                == std::option::Option::Some(exact_plan::SlotsId(id as u32))
                    }) {
                        self.sink(Sink::Route { action, pc: op.pc }, [value]);
                    } else {
                        self.edge(value, id);
                        if !self.carried {
                            self.edge(control, id);
                        }
                    }
                    continue;
                }
                Send => {
                    let count = op.args[2] as usize;
                    let start = stack.len().checked_sub(count).ok_or_else(shape)?;
                    if self.carried {
                        let source = StrId(op.args[1] as u32);
                        if let (
                            std::option::Option::Some(action),
                            std::option::Option::Some(args),
                        ) = (action, self.url_args.get(&source))
                        {
                            let values = args
                                .iter()
                                .map(|i| stack[start..].get(*i).copied().ok_or_else(shape))
                                .collect::<Result<Vec<_>, _>>()?;
                            self.sink(
                                Sink::Mutation {
                                    action,
                                    mutation: id,
                                    source,
                                },
                                values,
                            );
                        }
                        stack.truncate(start);
                    } else {
                        let slot = plan.mutations[id].slot.0 as usize;
                        for value in stack.drain(start..) {
                            self.edge(value, slot);
                        }
                        self.edge(control, slot);
                    }
                    continue;
                }
                JumpIfFalse | JumpIfNone => {
                    let tested = pop(&mut stack)?;
                    let otherwise = (op.op == JumpIfNone).then_some(tested);
                    branches.push(Branch {
                        end: usize::MAX,
                        base: stack.len(),
                        callbacks: callbacks.len(),
                        locals: locals.len(),
                        last_local: locals.last().copied(),
                        tested: if self.carried { self.clean } else { tested },
                        otherwise,
                        yes: std::option::Option::None,
                        outer: control,
                        short_circuit: false,
                    });
                    if !self.carried {
                        control = self.value([control, tested]);
                    }
                    stack.extend(otherwise);
                    continue;
                }
                Jump => {
                    let branch = branches.last_mut().ok_or_else(shape)?;
                    branch.end = id;
                    match stack.len().checked_sub(branch.base) {
                        std::option::Option::Some(0) => {}
                        std::option::Option::Some(1) => {
                            branch.yes = std::option::Option::Some(pop(&mut stack)?)
                        }
                        _ => return Err(shape()),
                    }
                    stack.extend(branch.otherwise);
                    // Short circuit drops its saved left operand in each arm.
                    match branch.locals.checked_sub(locals.len()) {
                        std::option::Option::Some(0) => {}
                        std::option::Option::Some(1) => {
                            locals.extend(branch.last_local);
                            branch.short_circuit = true;
                        }
                        _ => return Err(shape()),
                    }
                    continue;
                }
                Map | Filter => {
                    let list = pop(&mut stack)?;
                    callbacks.push((id, list, op.op));
                    locals.extend([list, if self.carried { self.clean } else { list }]);
                    continue;
                }
            };
            let start = stack.len().checked_sub(arity).ok_or_else(shape)?;
            let value = if carries {
                self.value(stack.drain(start..))
            } else {
                stack.truncate(start);
                self.clean
            };
            stack.push(value);
        }
        if !callbacks.is_empty() || !branches.is_empty() || stack.len() > 1 {
            return Err(shape());
        }
        Ok(stack.pop().unwrap_or(self.clean))
    }
}

#[cfg(test)]
#[path = "visit_writes_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "../tests/routes/sensitive_fields.rs"]
mod sensitive_fields;
