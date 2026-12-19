//! Web projection for plan operations and standard functions (LLP 1177.010 W1).
//! Exhaustive matches require a disposition for each new Opcode and Stdlib row.
//! expr_tests.rs checks these against the runner and web/tests/expr-chrome.json.

use crate::plan::Plan;
use crate::projection::props::idref::IdText;
use crate::resource::{guarded, quote, slots, transactional};
use exact_plan::bytecode::instructions;
use exact_plan::{Code, Opcode, Stdlib, TypeKind, TypesId, Value};

#[path = "expr_alternatives.rs"]
mod alternatives;
#[path = "expr_analysis.rs"]
mod analysis;
#[path = "expr_calls.rs"]
mod calls;
#[path = "expr_finite.rs"]
mod finite_eval;
pub(crate) use finite_eval::DeriveFacts;
#[path = "expr_print.rs"]
mod printer;
#[path = "expr_script.rs"]
mod scripts;
pub(crate) use analysis::{
    capture_thunk, constant, constant_guards, id_text, indexed, navigation_hints,
};
use analysis::{hint_values, reused, Navigation};
pub(crate) use calls::{can_refuse as call_can_refuse, check as call_check, CallCheck};
use printer::{call, literal, merge_entries, optional_result};
pub(crate) use printer::{
    check_format, conditional, event_arguments, fold_function, page_read, primitive,
    primitive_arity, print, request_expr,
};
pub(crate) use scripts::{finite_helper, script, SCRIPT_START};

#[path = "dataset.rs"]
pub(crate) mod dataset;

/// What the web does with one operation or function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Disposition {
    /// Emit reached helpers only. Fold constant calls with the runner at build time.
    Lowered(&'static str),
    /// Lowered, and compared by another fixture, which the reason names.
    Elsewhere(&'static str),
    /// Not lowered; the reason says what lowering it waits on.
    Refused(&'static str),
}

const ACTION: &str = "an action's parameter or effect, lowered into the page's turn; compared by the press, feed and saves fixtures";
const GEOMETRY: &str = "an action's layout read; the page carries no layout reader";
const INTL: &str =
    "the runner's format tables; the page's Intl output is not yet compared with them";
const ROUTER: &str = "a router move the route shell does not lower yet";
const NATIVE: &str = "a native host's command or attributes, with no web carrier";

/// The disposition of operation `op`.
#[rustfmt::skip]
pub(crate) const fn opcode(op: Opcode) -> Disposition {
    use Disposition::*;
    use Opcode as O;
    match op {
        O::Number | O::Bool | O::Str => Lowered("a literal"),
        O::None => Lowered("null"),
        O::Some => Lowered("its value; an option inside an option is refused"),
        O::Unit => Lowered("undefined"),
        O::LoadSlot => Lowered("the page's state variable"),
        O::LoadDerive => Lowered("a kept derive slot, pulled from its declared inputs"),
        O::LoadResource => Lowered("resources[i].value"),
        O::LoadItem | O::LoadIndex | O::LoadBound => Lowered("the name its enclosing row or arm binds, by depth"),
        O::Field => Lowered("{0}[i]"),
        O::Record | O::List => Lowered("[{0},{1}]"),
        O::Add | O::Concat => Lowered("({0}+{1})"),
        O::Sub => Lowered("({0}-{1})"),
        O::Mul => Lowered("({0}*{1})"),
        O::Div => Lowered("({0}/{1})"),
        O::Rem => Lowered("({0}%{1})"),
        O::Neg => Lowered("(-{0})"),
        O::Eq | O::Ne => Lowered("({0}==={1}) beside a scalar, else equal({0},{1})"),
        O::Lt => Lowered("({0}<{1})"),
        O::Le => Lowered("({0}<={1})"),
        O::Gt => Lowered("({0}>{1})"),
        O::Ge => Lowered("({0}>={1})"),
        O::Not => Lowered("(!{0})"),
        O::Jump | O::JumpIfFalse | O::JumpIfNone => Lowered("a conditional expression or statements, with equal arm stack shapes"),
        O::Unwrap | O::Pop | O::BindLocal | O::DropLocal | O::Return => Lowered("the stack discipline it states"),
        O::LoadLocal => Lowered("the local, by its index from the first"),
        O::Call => Lowered("by the function's own disposition"),
        O::Map => Lowered("{0}.map((x,i)=>body)"),
        O::Filter => Lowered("{0}.filter((x,i)=>body)"),
        O::PendingResource => Lowered("resources[i].pending"),
        O::FailedResource => Lowered("resources[i].failed"),
        O::FailureResource => Lowered("resources[i].failure"),
        O::LoadParam | O::StoreSlot | O::Send | O::Refresh | O::PendingMutation | O::FailedMutation
        | O::FailureMutation => Elsewhere(ACTION),
        O::HasMoreResource | O::CappedResource | O::FailedMoreResource | O::PendingMoreResource
        | O::FailureMoreResource | O::MoreResource | O::RetryResource
        | O::CurrentResource => Elsewhere("the paginated source schedule and its host differential"),
        O::Command => Elsewhere("the declared browser command table, released after commit"),
        O::NativeProps => Refused(NATIVE),
    }
}

/// The disposition of standard function `f`.
#[rustfmt::skip]
pub(crate) const fn function(f: Stdlib) -> Disposition {
    use Disposition::*;
    use Stdlib as F;
    match f {
        F::Length => Lowered("{0}.length"),
        F::IsEmpty => Lowered("({0}.length===0)"),
        F::ToString => Lowered("String({0})"),
        F::Floor => Lowered("Math.floor({0})"),
        F::Ceil => Lowered("Math.ceil({0})"),
        F::Round => Lowered("Math.round({0})"),
        F::Max => Lowered("Math.max({0},{1})"),
        F::Min => Lowered("Math.min({0},{1})"),
        F::Includes => Lowered("{0}.includes({1})"),
        F::IndexOf => Lowered("{0}.indexOf({1})"),
        F::StartsWith => Lowered("{0}.startsWith({1})"),
        F::EndsWith => Lowered("{0}.endsWith({1})"),
        F::Trim => Lowered("{0}.trim()"),
        F::ToLowerCase => Lowered("{0}.toLowerCase()"),
        F::ToUpperCase => Lowered("{0}.toUpperCase()"),
        F::EncodeURIComponent => Lowered("encodeURIComponent({0})"),
        F::Join => Lowered("{0}.join({1})"),
        F::Concat => Lowered("{0}.concat({1})"),
        F::Flat => Lowered("{0}.flat()"),
        F::Sum => Lowered("{0}.reduce((s,x)=>s+x,0)"),
        F::First => Lowered("({0}[0]??null)"),
        F::At => Lowered("({0}.at({1})??null)"),
        F::EscapeHtml => Lowered("$escapeHtml({0})"),
        F::ReplaceAll => Lowered("{0}.replaceAll({1},{2}).toWellFormed()"),
        F::Split => Lowered("{0}.split({1}).map(p=>p.toWellFormed())"),
        F::Slice => Lowered("$slice({0},{1},{2})"),
        F::ParseNumber => Lowered("$num({0})"),
        F::ToFixed => Lowered("$fixed({0},{1})"),
        F::Range => Lowered("$range({0})"),
        F::SortBy => Lowered("$sort({0},{1},{2})"),
        F::Sin | F::Cos => Refused("Math.sin and Math.cos may differ in the last bits, and Chrome's do from the runner's (sin(2.5)); the page would need the runner's routine"),
        F::Map | F::Filter => Refused("never a call: the compiler writes the Map and Filter operations"),
        F::Push | F::Replace | F::Go | F::Open | F::Reset | F::Stack | F::Top | F::SearchParam | F::EncodeRouteSegment
        | F::Fragment | F::Back | F::Select => Elsewhere("a route function, lowered by routes::call where the page carries a router; compared by the routes check"),
        F::Depth | F::Params => Refused(ROUTER),
        F::FormatTime => Lowered("$time({0},{1},{2})"),
        F::FormatDate => Lowered("$date({0},{1},{2})"),
        F::FormatDay => Lowered("$day({0},{1},{2},{3})"),
        F::FormatNumber => Lowered("$decimal({0})"),
        F::FormatDecimal | F::CalendarDiff => Refused(INTL),
        F::T => Refused("the plan's localized strings are not carried to the page"),
        F::PerformanceNow => Elsewhere("the elapsed time sampled once for an admitted timer action"),
        F::Frame | F::Measure | F::RangeFrame | F::ElementFromPoint | F::ElementsFromPoint => Refused(GEOMETRY),
        F::QuerySelectorAll => Elsewhere("a mounted data selector scoped to the action root"),
        F::SharedFiles => Refused("a received share's files, which the web host does not receive"),
    }
}

#[path = "expr_helpers.rs"]
mod helpers;
pub(crate) use helpers::{checked_concat, concat_fits, function_helper, Helper, Helpers};

/// The names the rows and arms around an expression bind, outermost first,
/// one frame a row or arm, as the runner pushes them (LoadItem, LoadIndex and
/// LoadBound count frames from the innermost).
type Frame = (Option<String>, Option<String>, bool, Option<u32>);

// Cloned lexical scopes in a fixed row contribute to one set of lazy reads.
pub(crate) type RangeReads = std::rc::Rc<std::cell::RefCell<std::collections::BTreeSet<u32>>>;

#[derive(Clone, Default)]
pub(crate) struct Scope {
    pub turns: bool,
    pub(crate) derive_body: bool,
    pub(crate) gesture: bool,
    pub(crate) ordered: bool,
    pub(crate) page: bool,
    pub(crate) timer_clock: bool,
    pub(crate) root_background: bool,
    pub(crate) swatch: Option<exact_kernel_style::StyleId>,
    pub(crate) svg_length: Option<exact_kernel_style::StyleId>,
    pub(crate) numeric_style: Option<exact_kernel_style::StyleId>,
    pub(crate) flat: bool,
    pub(crate) direct_rows: bool,
    pub(crate) shared_press: bool,
    pub(crate) root_text: bool,
    pub(crate) fixed_fields: bool,
    pub(crate) range_reads: Option<RangeReads>,
    pub(crate) instances: bool,
    pub(crate) qualified_keys: bool,
    pub alternatives: bool,
    pub(crate) lazy_conditions: bool,
    pub(crate) string_choices: bool,
    pub(crate) optional_style: bool,
    pub(crate) finite_items: bool,
    credential_alternatives: Option<fn(&str) -> bool>,
    // Recursive probes share a counter. Ordinary script emission has none.
    pub(crate) budget: Option<std::rc::Rc<std::cell::Cell<usize>>>,
    pub(crate) command_site: Option<crate::commands::HandlerSite>,
    prove_id_text: bool,
    command_args: Option<exact_plan::ArgsRange>,
    authored_data: dataset::Scope,
    pub(crate) guarded_resource: bool,
    /// Active compiled-once component def `(def_id, props_start, props_len, carrier_region)`
    /// while lowering inside `_c<def_id>(k, $p, $a, $s)` (`LLP 1243.002` D3).
    pub(crate) component_def: Option<(u32, u32, u32, u32)>,
    /// Whether the active compiled-once component def receives `$a` (action props) or `$s` (slot).
    pub(crate) component_def_has_actions: bool,
    pub(crate) component_def_has_slot: bool,
    pub(crate) enclosing_kept: Option<String>,
    frames: Vec<Frame>,
    // The innermost frames still exist where an owner's expression runs.
    shift: u32,
}

impl Scope {
    pub(crate) fn with_command_args(&self, args: exact_plan::ArgsRange) -> Self {
        Self {
            command_args: Some(args),
            ..self.clone()
        }
    }
    /// The name the next frame binds its item or match value to.
    pub fn next(&self, joined: bool) -> String {
        match self.visible_frames().len() {
            n if n == 0 || joined => "v".into(),
            n => format!("v{n}"),
        }
    }
    /// The scope inside a row or arm binding `value` and `index`, by name;
    /// `failure` when the value is a resource's failure record.
    pub fn with(&self, value: Option<String>, index: Option<String>, failure: bool) -> Scope {
        debug_assert_eq!(self.shift, 0);
        let mut inner = self.clone();
        inner.root_text = false;
        inner.frames.push((value, index, failure, None));
        inner
    }
    pub fn in_region(mut self, region: u32) -> Self {
        self.frames.last_mut().expect("a region adds a frame").3 = Some(region);
        self
    }
    pub(crate) fn owner(&self, plan: &Plan, owner: Option<exact_plan::ArmsId>) -> Checked<Self> {
        let frames = plan
            .owner_frames(self.visible_frames(), owner, |f| f.3)
            .ok_or("derive owner is outside its lexical scope")?;
        Ok(Self {
            shift: (self.frames.len() - frames.len()) as u32,
            timer_clock: false,
            ..self.clone()
        })
    }
    pub(crate) fn slot(&self, plan: &Plan, id: u32, index: usize) -> String {
        if (self.instances || self.component_def.is_some())
            && plan.slots[id as usize].owner.is_some()
        {
            format!("(routeLocal({index},k).value)")
        } else {
            format!("s{index}")
        }
    }
    pub(crate) fn shift(&self) -> u32 {
        self.shift
    }
    pub(crate) fn values(&self, plan: &Plan) -> Vec<String> {
        self.visible_frames()
            .iter()
            .enumerate()
            .flat_map(|(i, (value, index, ..))| {
                if self.uses_route_frames(plan) {
                    let at = self.frames.len() - 1 - i;
                    let mut values = vec![format!("items[{at}]")];
                    if crate::expr::indexed(plan) {
                        values.push(format!("indices[{at}]"));
                    }
                    values
                } else {
                    value.iter().chain(index.iter()).cloned().collect()
                }
            })
            .collect()
    }
    /// Component factories bind row arguments by name, including on a routed page.
    pub(crate) fn uses_route_frames(&self, plan: &Plan) -> bool {
        self.component_def.is_none() && crate::routes::joined(plan)
    }
    fn visible_frames(&self) -> &[Frame] {
        &self.frames[..self.frames.len() - self.shift as usize]
    }
    fn frame(&self, depth: u64) -> Option<&Frame> {
        self.visible_frames().iter().rev().nth(depth as usize)
    }
}

/// A printed value: its script, whether it is a number, string or bool,
/// whether it is an option, a failure record, and its value when the build
/// knows it.
#[derive(Clone, Default)]
struct Entry {
    js: String,
    template: Option<Box<finite_eval::Template>>,
    condition_key: Option<String>,
    condition_taken: Option<bool>,
    scalar: bool,
    option: bool,
    option_tag: Option<bool>,
    failure: bool,
    needs_resource_projection: bool,
    value: Option<Value>,
    fragments: Option<std::rc::Rc<Vec<String>>>,
    credential: alternatives::Evidence,
    id_text: Option<Box<IdText>>,
    choice: Option<std::rc::Rc<(Condition, Entry, Entry)>>,
    negates: Option<Condition>,
    binding: Option<(String, usize)>,
    projection: Option<(String, u32)>,
    slot: Option<u32>,
    carried: bool,
    forwards: bool,
    data_key: Option<(usize, usize)>,
    data_words: Vec<dataset::Word>,
    lazy_derive: Option<(u32, Option<exact_plan::ArmsId>)>,
}

#[derive(Clone)]
struct Condition {
    js: String,
    key: Option<String>,
    taken: Option<bool>,
}

impl Condition {
    fn key(&self) -> &str {
        self.key.as_deref().unwrap_or(&self.js)
    }

    fn select(js: &str, taken: Option<bool>, yes: &str, no: &str) -> String {
        match taken {
            Some(taken) => format!("({js},{})", if taken { yes } else { no }),
            None => conditional(js, yes, no),
        }
    }
}

impl Entry {
    fn condition_identity(&self) -> &str {
        self.condition_key.as_deref().unwrap_or(&self.js)
    }

    fn condition(&self) -> Condition {
        Condition {
            js: self.js.clone(),
            key: self.condition_key.clone(),
            taken: self.condition_taken,
        }
    }

    fn id_text(&mut self) -> Option<IdText> {
        self.id_text
            .take()
            .map(|proof| *proof)
            .or_else(|| Some(IdText::Constant(self.value.as_ref()?.as_str()?.into())))
    }
}

fn entry(js: String, scalar: bool) -> Entry {
    Entry {
        js,
        scalar,
        ..Entry::default()
    }
}

/// A value the build knows, printed as its literal.
fn known(v: Value) -> Option<Entry> {
    let option = matches!(v, Value::Option(_));
    Some(Entry {
        js: literal(&v)?,
        scalar: !option,
        option,
        option_tag: match &v {
            Value::Option(payload) => Some(payload.is_some()),
            _ => None,
        },
        value: Some(v),
        ..Entry::default()
    })
}

impl AsRef<str> for Entry {
    fn as_ref(&self) -> &str {
        &self.js
    }
}

type Checked<T> = Result<T, String>;

/// Code `code` as a script expression, or the statements of an action.
pub(crate) fn expr(plan: &Plan, code: Code) -> Checked<String> {
    lower(plan, code, &Scope::default())
}

/// Code `code` as script inside `scope`.
pub(crate) fn lower(plan: &Plan, code: Code, scope: &Scope) -> Checked<String> {
    lower_checked(plan, code, scope, None, &mut false, None).map(|v| v.js)
}

pub(crate) fn lower_with_literal_length_arms(
    plan: &Plan,
    code: Code,
    scope: &Scope,
) -> Checked<(String, bool)> {
    fn has_non_number(value: &Entry) -> Option<bool> {
        if let Some((_, yes, no)) = value.choice.as_deref() {
            return Some(has_non_number(yes)? | has_non_number(no)?);
        }
        let text = value.value.as_ref()?.as_str()?;
        let mut input = cssparser::ParserInput::new(text);
        let mut parser = cssparser::Parser::new(&mut input);
        Some(parser.expect_number().is_err() || !parser.is_exhausted())
    }

    let value = lower_checked(plan, code, scope, None, &mut false, None)?;
    // Bare numeric text already takes pixels through the numeric style writer.
    let literal_length_arms = value.choice.is_some() && has_non_number(&value) == Some(true);
    Ok((value.js, literal_length_arms))
}

/// Continue past refused values while retaining the compiled result shape.
#[derive(Debug)]
pub(crate) struct CollectedError {
    pub message: String,
    pub command_pc: Option<usize>,
}

pub(crate) fn collect(plan: &Plan, code: Code, scope: &Scope) -> (String, Vec<String>) {
    let (value, errors) = collect_with_sites(plan, code, scope);
    (
        value,
        errors.into_iter().map(|error| error.message).collect(),
    )
}

pub(crate) fn collect_with_sites(
    plan: &Plan,
    code: Code,
    scope: &Scope,
) -> (String, Vec<CollectedError>) {
    let mut errors = vec![];
    let value = match lower_checked(plan, code, scope, Some(&mut errors), &mut false, None) {
        Ok(value) => value.js,
        Err(why) => {
            errors.push(CollectedError {
                message: why,
                command_pc: None,
            });
            "undefined".into()
        }
    };
    (value, errors)
}

/// Map only the result's finite leaves, leaving its conditions in their original scopes.
/// The flag records whether lowering emitted a potentially throwing helper.
pub(crate) fn finite(
    plan: &Plan,
    code: Code,
    scope: &Scope,
    map: &mut impl FnMut(&Value) -> Checked<String>,
) -> Checked<(String, bool)> {
    finite_eval::finite_lower(plan, code, scope, map)
}

pub(crate) use alternatives::matches as any_finite_alternative;

fn lower_checked(
    plan: &Plan,
    code: Code,
    scope: &Scope,
    mut errors: Option<&mut Vec<CollectedError>>,
    traps: &mut bool,
    mut navigation: Option<&mut Navigation<'_>>,
) -> Checked<Entry> {
    let (mut stack, mut locals, mut choices) = (Vec::<Entry>::new(), Vec::<Entry>::new(), vec![]);
    let mut statements = String::new();
    let mut callback_reads = std::collections::BTreeSet::new();
    let mut projected_record = false;
    struct Join {
        end: usize,
        callbacks: usize,
        test: Entry,
        value: Option<Entry>,
        statements: String,
        prefix: usize,
        stack: Vec<Entry>,
        locals: Vec<Entry>,
    }
    let mut joins: Vec<Join> = vec![];
    // Open callbacks remember the caller's stack and the start of their statements.
    let mut callbacks: Vec<(usize, Vec<Entry>, String, usize)> = vec![];
    let transactional = scope.turns || transactional(plan);
    let pop = |s: &mut Vec<Entry>| s.pop().ok_or("resource expression stack".to_string());
    let ops = instructions(plan.code(code))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{e:?}"))?;
    let action = plan.actions.iter().any(|a| a.body == code);
    let format_numbers = !scope.gesture
        && ops
            .iter()
            .any(|i| i.op == Opcode::Call && i.args[0] == Stdlib::FormatNumber as u64);
    let ordered = scope.page
        || transactional
            && !scope.alternatives
            && (scope.ordered || action)
            && ops.iter().any(|i| printer::ordered_instruction(plan, i));
    let join_lists = ordered && ops.iter().any(printer::joins_strings);
    if scope.page {
        printer::page_budget(&ops, &mut statements);
    }
    let defer_writes = action && analysis::defer_writes(plan, &ops, ordered, transactional);
    let materialize = |name: String, value: &mut Entry, out: &mut String| {
        out.push_str(&format!("var {name}={};", value.js));
        value.js = name;
    };
    let prove_id_text =
        scope.prove_id_text || ops.iter().any(|i| crate::commands::dialog_command(plan, i));
    for (at, i) in ops.iter().enumerate() {
        scope.spend(stack.last().map_or(0, |e| e.js.len()))?;
        loop {
            if joins
                .last()
                .is_some_and(|j| j.end == i.pc && j.callbacks == callbacks.len())
            {
                let join = joins.pop().unwrap();
                let base = join.stack.len();
                let test = join.test;
                let condition = &test.js;
                let mut no_statements = statements.split_off(join.prefix);
                let mut yes_statements = join.statements;
                let staged = ordered && (!yes_statements.is_empty() || !no_statements.is_empty());
                let local_arms = staged.then(|| {
                    (
                        &mut yes_statements,
                        &mut no_statements,
                        format!("l{}_", i.pc),
                    )
                });
                merge_entries(&mut locals, join.locals, &test, local_arms, scope)?;
                let stack_arms = staged.then(|| {
                    (
                        &mut yes_statements,
                        &mut no_statements,
                        format!("b{}_", i.pc),
                    )
                });
                merge_entries(&mut stack[..base], join.stack, &test, stack_arms, scope)?;
                let statement_branch = join.value.is_none();
                match join.value {
                    Some(mut yes) => {
                        if stack.len() != base + 1 {
                            return Err("resource branch result shape".into());
                        }
                        let mut no = pop(&mut stack)?;
                        let pure = yes_statements.is_empty() && no_statements.is_empty();
                        let arms = yes_statements.len() + no_statements.len() + condition.len();
                        scope.spend(arms + yes.js.len() + no.js.len())?;
                        let js = if staged {
                            let name = format!("b{}", i.pc);
                            materialize(name.clone(), &mut yes, &mut yes_statements);
                            materialize(name.clone(), &mut no, &mut no_statements);
                            name
                        } else if pure {
                            Condition::select(condition, test.condition_taken, &yes.js, &no.js)
                        } else {
                            format!("(()=>{{if({condition}){{{yes_statements}return {};}}else{{{no_statements}return {};}}}})()",yes.js,no.js)
                        };
                        let mut result = entry(js, yes.scalar && no.scalar);
                        result.needs_resource_projection =
                            yes.needs_resource_projection || no.needs_resource_projection;
                        if staged {
                            result.option = yes.option || no.option;
                        }
                        result.carried = yes.carried && no.carried;
                        result.forwards = yes.forwards && no.forwards;
                        if pure {
                            result = match (
                                scope.finite_items || scope.string_choices,
                                test.value.as_ref(),
                            ) {
                                (true, Some(Value::Bool(true))) => yes,
                                (true, Some(Value::Bool(false))) => no,
                                _ => {
                                    let choice = match test.negates.clone() {
                                        Some(positive) => (positive, no, yes),
                                        None => (test.condition(), yes, no),
                                    };
                                    alternatives::choice(
                                        result,
                                        choice,
                                        scope.credential_alternatives.is_some(),
                                    )
                                }
                            };
                        }
                        stack.push(result);
                    }
                    None if stack.len() == base => (),
                    None => return Err("resource statement branch leaves a value".into()),
                }
                if staged || statement_branch {
                    statements.push_str(&format!(
                        "if({condition}){{{yes_statements}}}else{{{no_statements}}}"
                    ));
                }
            } else if callbacks.last().is_some_and(|c| c.0 == i.pc) {
                let (_, caller, call, start) = callbacks.pop().unwrap();
                let body = pop(&mut stack)?;
                let at = locals.len() - 2;
                if !stack.is_empty() {
                    return Err("callback result".into());
                }
                locals.truncate(at);
                stack = caller;
                let result = if !scope.page
                    && statements.len() == start
                    && !(ordered && call.starts_with("$range("))
                {
                    format!("{call}(a{at},a{})=>{})", at + 1, body.js)
                } else {
                    let effects = statements.split_off(start);
                    let callback = format!("(a{at},a{})=>{{{effects}return {};}}", at + 1, body.js);
                    let call = format!("{call}{callback})");
                    // An effectful callback runs once even if its result is discarded.
                    let result = format!("callback{}", i.pc);
                    statements.push_str(&format!("var {result}={call};"));
                    result
                };
                stack.push(entry(result, false));
            } else {
                break;
            }
        }
        let id = i.args[0] as u32;
        let state = || {
            slots(plan)
                .binary_search(&id)
                .map_err(|_| "unreached state")
        };
        let unlowered = || format!("resource {:?} lowering", i.op);
        let frame = scope.frame(i.args[0]);
        let is_option = |ty| plan.type_(ty).kind == TypeKind::Option;
        let next = (|| -> Checked<Option<Entry>> {
            let length =
                crate::derive::length_input(plan, &ops[at..], callbacks.last().map(|c| c.0));
            Ok(match i.op {
                Opcode::Str => scope
                    .authored_data
                    .string(plan, id, &ops, at)
                    .map(|mut value| {
                        if let Some(test) = scope.credential_alternatives {
                            value.credential.literal = test(plan.str(exact_plan::StrId(id)));
                        }
                        value
                    }),
                Opcode::Number => known(Value::Number(i.number)),
                Opcode::Bool => known(Value::Bool(id != 0)),
                Opcode::Unit => Some(entry("undefined".into(), true)),
                Opcode::BindLocal => {
                    let mut value = pop(&mut stack)?;
                    if !scope.alternatives
                        && value.value.is_none()
                        && !value
                            .js
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || "_.[]".contains(c))
                        && reused(&ops[at + 1..], locals.len())
                    {
                        if ordered {
                            materialize(format!("l{}", i.pc), &mut value, &mut statements);
                        } else {
                            let name = format!("l{}", locals.len());
                            value.binding = Some((value.js, statements.len()));
                            value.js = name;
                        }
                    }
                    locals.push(value);
                    None
                }
                Opcode::DropLocal => {
                    let local = locals.pop().ok_or("resource local")?;
                    if let Some((argument, start)) = local.binding {
                        if let Some(body) = stack.last_mut() {
                            body.js = format!("(({})=>{})({argument})", local.js, body.js);
                        } else {
                            let body = statements.split_off(start);
                            statements
                                .push_str(&format!("{{const {}={argument};{body}}}", local.js));
                        }
                    }
                    None
                }
                Opcode::LoadLocal => {
                    let mut value = locals.get(id as usize).ok_or("resource local")?.clone();
                    value.binding = None; // Only the declaring scope owns the initializer.
                    if scope.root_background && !value.option {
                        if let Some(slot) = value.slot {
                            value.value = crate::option_color::payload(plan, slot)?.map(Value::str);
                        }
                    }
                    Some(value)
                }
                Opcode::JumpIfFalse => {
                    let condition = pop(&mut stack)?;
                    choices.push((
                        condition,
                        locals.clone(),
                        stack.clone(),
                        statements.len(),
                        stack.len(),
                    ));
                    None
                }
                Opcode::JumpIfNone => {
                    let top = stack.last().ok_or("option match")?;
                    let mut test = entry(format!("({}!==null)", top.js), true);
                    if scope.string_choices {
                        if *traps {
                            // Preserve the payload evaluation even when its value is unused.
                            test.condition_taken = top.option_tag;
                        } else {
                            test.value = top.option_tag.map(Value::Bool);
                        }
                    }
                    choices.push((
                        test,
                        locals.clone(),
                        stack.clone(),
                        statements.len(),
                        stack.len() - 1,
                    ));
                    None
                }
                Opcode::Unwrap => {
                    let mut value = pop(&mut stack)?;
                    if scope.string_choices && value.lazy_derive.is_some() {
                        if let Some(unfolded) =
                            finite_eval::unfold_lazy_entry(plan, &value, scope, traps)?
                        {
                            value = unfolded;
                        }
                    }
                    value.option = false;
                    value.option_tag = None;
                    value.value = match (scope.string_choices, value.value) {
                        (true, Some(Value::Option(Some(payload)))) => {
                            Some(payload.as_ref().clone())
                        }
                        _ => None,
                    };
                    if ordered
                        && !at
                            .checked_sub(1)
                            .is_some_and(|prior| ops[prior].op == Opcode::JumpIfNone)
                    {
                        materialize(format!("$v{}", i.pc), &mut value, &mut statements);
                        statements.push_str(&format!(
                            "if({}===null)throw Error('UnwrapNone');",
                            value.js
                        ));
                    }
                    Some(value)
                }
                Opcode::Pop => pop(&mut stack).map(|_| None)?,
                Opcode::Jump => {
                    let (condition, saved, saved_stack, prefix, base) =
                        choices.pop().ok_or("resource branch")?;
                    let yes = match stack.len().checked_sub(base) {
                        Some(0) => None,
                        Some(1) => Some(pop(&mut stack)?),
                        _ => return Err("resource branch stack shape".into()),
                    };
                    let yes_statements = statements.split_off(prefix);
                    joins.push(Join {
                        end: id as usize,
                        callbacks: callbacks.len(),
                        test: condition,
                        value: yes,
                        statements: yes_statements,
                        prefix,
                        stack: std::mem::replace(&mut stack, saved_stack),
                        locals: std::mem::replace(&mut locals, saved),
                    });
                    None
                }
                Opcode::Map | Opcode::Filter => {
                    let list = pop(&mut stack)?.js;
                    // A materialized range must keep its original evaluation point.
                    let call = if scope.page {
                        format!("$each({list},{},", i.op == Opcode::Filter)
                    } else if i.op == Opcode::Filter {
                        format!("{list}.filter(")
                    } else if let Some(count) = ops[..at]
                        .last()
                        .filter(|op| op.op == Opcode::Call && op.args[0] == Stdlib::Range as u64)
                        .and_then(|_| list.strip_prefix("$range(")?.strip_suffix(')'))
                    {
                        let helpers = &plan.facts.expr_helpers;
                        helpers.set(helpers.get().with_mapped_range());
                        format!("$range({count},")
                    } else {
                        format!("{list}.map(")
                    };
                    let at = locals.len();
                    locals.push(entry(format!("a{at}"), false));
                    locals.push(entry(format!("a{}", at + 1), true));
                    callbacks.push((
                        id as usize,
                        std::mem::take(&mut stack),
                        call,
                        statements.len(),
                    ));
                    None
                }
                Opcode::LoadSlot if plan.router.is_some_and(|r| r.0 == id) => {
                    Some(entry("nav".into(), false))
                }
                Opcode::LoadSlot => {
                    let slot = plan.slots.get(id as usize).ok_or("unreached state")?;
                    let fold = scope.string_choices
                        || format_numbers && plan.type_(slot.ty).kind == TypeKind::Number;
                    if fold && crate::bindings::fixed_slot(plan, id) {
                        if let Some(value) =
                            constant(plan, slot.init, &Scope::default()).and_then(known)
                        {
                            return Ok(Some(value));
                        }
                    }
                    let option = is_option(slot.ty);
                    let mut value = scope.slot(plan, id, state()?);
                    if scope.gesture
                        && crate::control::gesture_values::slots(plan)
                            .values()
                            .any(|slot| *slot == id)
                    {
                        value = format!("(e._fields?.get({id})??{value})");
                    }
                    Some(Entry {
                        option,
                        slot: (option || scope.swatch.is_some()).then_some(id),
                        ..entry(value, false)
                    })
                }
                Opcode::LoadDerive
                    if scope
                        .component_def
                        .is_some_and(|(_, start, len, _)| id >= start && id < start + len) =>
                {
                    let (_, start, _, _) = scope.component_def.unwrap();
                    let prop_idx = id - start;
                    Some(Entry {
                        option: is_option(plan.derives[id as usize].ty),
                        ..entry(format!("$p[{prop_idx}]"), false)
                    })
                }
                _ if length.is_some() => length.map(|js| entry(js, false)),
                Opcode::LoadDerive
                    if plan.facts.derive_cache.get()
                        && !scope.alternatives
                        && scope.component_def.is_none()
                        && !capture_thunk(plan, &plan.derives[id as usize]) =>
                {
                    let d = &plan.derives[id as usize];
                    let option = is_option(d.ty);
                    let mut read = crate::derive::call(plan, id, scope)?;
                    // The root cannot change during a derive. Wait for the
                    // first taken read so empty lists and short circuits
                    // retain their refusal boundary.
                    if scope.derive_body && !callbacks.is_empty() && d.owner.is_none() && !option {
                        let name = format!("$d{id}");
                        read = format!("({name}??={read})");
                        callback_reads.insert(name);
                    } else if let Some(reads) = &scope.range_reads {
                        if d.owner.is_none() && !option {
                            reads.borrow_mut().insert(id);
                            read = format!("($d{id}??={read})");
                        }
                    }
                    Some(Entry {
                        option,
                        ..entry(read, false)
                    })
                }
                Opcode::LoadDerive => {
                    let option = is_option(plan.derives[id as usize].ty);
                    if let Some(lazy) =
                        finite_eval::lazy_derive_entry(plan, id, scope, traps, option)?
                    {
                        return Ok(Some(lazy));
                    }
                    let d = &plan.derives[id as usize];
                    let mut value = lower_checked(
                        plan,
                        d.body,
                        &scope.owner(plan, d.owner)?,
                        errors.as_deref_mut(),
                        traps,
                        None,
                    )?;
                    if scope.string_choices && value.condition_key.is_none() {
                        value.condition_key = Some(value.js.clone());
                    }
                    if !capture_thunk(plan, d)
                        && crate::active::numeric(plan, d.ty)
                        && guarded(plan, None)
                    {
                        *traps = true;
                        plan.facts.expr_finite.set(true);
                        value.js = format!("finite({},{})", value.js, quote(plan.str(d.name)));
                    }
                    if plan.facts.development {
                        value.js = format!(
                            "($work.derives[{id}]=($work.derives[{id}]||0)+1,{})",
                            value.js
                        );
                    }
                    value.option = is_option(d.ty);
                    Some(value)
                }
                Opcode::None => Some(Entry {
                    option: true,
                    option_tag: Some(false),
                    value: (scope.finite_items
                        || scope.optional_style
                        || scope.authored_data.enabled())
                    .then_some(Value::NONE),
                    ..entry("null".into(), false)
                }),
                Opcode::Some => {
                    let mut value = pop(&mut stack)?;
                    if value.option {
                        return Err("nested option needs a record around its inner option".into());
                    }
                    if scope.page && !value.scalar {
                        value.js = format!("pageValue({},1)", value.js);
                        materialize(format!("$v{}", i.pc), &mut value, &mut statements);
                    }
                    Some(Entry {
                        option: true,
                        option_tag: Some(true),
                        value: (scope.finite_items
                            || scope.string_choices
                            || scope.authored_data.enabled())
                        .then(|| value.value.map(Value::some))
                        .flatten(),
                        ..value
                    })
                }
                Opcode::List | Opcode::Record => {
                    let n = match i.op {
                        Opcode::List => id as usize,
                        _ => plan.type_(TypesId(id)).fields.len as usize,
                    };
                    let values = stack.split_off(stack.len().checked_sub(n).ok_or("list items")?);
                    if i.op == Opcode::Record
                        && n > 1
                        && scope.authored_data.live()
                        && ops.get(at + 1).is_some_and(|i| i.op == Opcode::Field)
                    {
                        let field = dataset::project_record(values, ops.get(at + 1))?;
                        projected_record = true;
                        return Ok(Some(field));
                    }
                    let items: Vec<_> = values.iter().map(|v| v.js.as_str()).collect();
                    let mut list = entry(format!("[{}]", items.join(",")), false);
                    if scope.page && n > 0 {
                        list.js = format!("pageValue({})", list.js);
                        materialize(format!("$v{}", i.pc), &mut list, &mut statements);
                    } else if ordered
                        && i.op == Opcode::List
                        && values.len() > 1
                        && (join_lists || values.iter().any(|item| item.value.is_none()))
                    {
                        printer::check_list(plan, &mut list);
                        materialize(format!("$v{}", i.pc), &mut list, &mut statements);
                    }
                    if scope.credential_alternatives.is_some()
                        || scope.finite_items && i.op == Opcode::List
                    {
                        list.value = values
                            .into_iter()
                            .map(|v| v.value)
                            .collect::<Option<Vec<_>>>()
                            .map(if i.op == Opcode::List {
                                Value::list
                            } else {
                                Value::record
                            });
                    }
                    Some(list)
                }
                Opcode::PendingMutation => Some(entry(format!("mutations[{id}].pending"), true)),
                Opcode::FailedMutation => {
                    Some(entry(format!("(mutations[{id}].failure!==null)"), true))
                }
                Opcode::FailureMutation => Some(printer::unprojected_payload(format!(
                    "mutations[{id}].failure"
                ))),
                Opcode::Send => {
                    let n = stack
                        .len()
                        .checked_sub(i.args[2] as usize)
                        .ok_or("send arguments")?;
                    let args: Vec<_> = stack.split_off(n).into_iter().map(|a| a.js).collect();
                    let name = plan.str(exact_plan::StrId(i.args[1] as u32));
                    if plan.facts.modules.is_local(plan, name) {
                        let call = plan
                            .facts
                            .modules
                            .call(plan, name, &args)?
                            .ok_or("missing local module")?;
                        statements.push_str(&format!("moduleSend({id},{call});"));
                    } else if plan.facts.app_module.has_source(name) {
                        let args = crate::app_data::esm::source_arguments(plan, name, &args)?;
                        statements.push_str(&format!("send({id},{},[{args}]);", quote(name)));
                    } else {
                        let source = plan
                            .fetches
                            .iter()
                            .position(|f| plan.str(plan.sources[f.source.0 as usize].name) == name)
                            .ok_or("mutation needs a declared source")?;
                        statements.push_str(&format!("send({id},{source},[{}]);", args.join(",")));
                    }
                    None
                }
                Opcode::LoadResource => Some(printer::resource_value(plan, id)),
                Opcode::PendingResource => Some(entry(format!("resources[{id}].pending"), true)),
                Opcode::FailedResource => Some(entry(format!("resources[{id}].failed"), true)),
                Opcode::FailureResource => Some(printer::resource_failure(format!(
                    "resources[{id}].failure"
                ))),
                Opcode::LoadItem => {
                    let js = scope.row_item(plan, i.args[0]).ok_or_else(unlowered)?;
                    let scalar = crate::derive::scalar_page_item(plan, scope, i.args[0]);
                    let item = entry(js, scalar || scope.fixed_fields && id == 0);
                    Some(if scope.finite_items {
                        alternatives::item_alternatives(plan, scope, i.args[0], item)?
                    } else {
                        item
                    })
                }
                Opcode::LoadIndex if scope.uses_route_frames(plan) => {
                    Some(entry(format!("indices[{}]", id + scope.shift), true))
                }
                Opcode::LoadIndex => Some(entry(
                    frame.and_then(|f| f.1.clone()).ok_or_else(unlowered)?,
                    true,
                )),
                Opcode::LoadParam => Some(Entry {
                    carried: navigation.as_ref().is_some_and(|nav| nav.carried == id),
                    id_text: prove_id_text
                        .then(|| {
                            let arg = scope.command_args?.iter().nth(id as usize)?;
                            let proof = Plan::new(plan);
                            id_text(&proof, plan.arg(arg).expr, scope).map(Box::new)
                        })
                        .flatten(),
                    ..entry(format!("p{id}"), false)
                }),
                Opcode::LoadBound if id == 0 && frame.is_none() && !plan.mutations.is_empty() => {
                    Some(printer::unprojected_payload("v".into()))
                }
                Opcode::LoadBound => {
                    scope.record_outer_item_read(plan, i.args[0]);
                    let (name, _, failure, _) =
                        frame.filter(|f| f.0.is_some()).ok_or_else(unlowered)?;
                    let js = if (scope.flat || scope.shift > 0 || id > 0)
                        && scope.uses_route_frames(plan)
                    {
                        format!("items[{}]", id + scope.shift)
                    } else {
                        name.clone().unwrap()
                    };
                    Some(Entry {
                        failure: *failure,
                        needs_resource_projection: *failure,
                        ..entry(js, false)
                    })
                }
                Opcode::Eq | Opcode::Ne => {
                    let (b, a) = (pop(&mut stack)?, pop(&mut stack)?);
                    let scalar = plan.mutations.is_empty() && (a.scalar || b.scalar);
                    if !scalar {
                        Helper::Equal.require(plan);
                    }
                    let args = [a, b];
                    Some(Entry {
                        condition_key: scope.string_choices.then(|| {
                            let condition_args = args.each_ref().map(Entry::condition_identity);
                            primitive(i.op, &condition_args, scalar)
                        }),
                        ..entry(primitive(i.op, &args, scalar), true)
                    })
                }
                Opcode::Add
                | Opcode::Concat
                | Opcode::Sub
                | Opcode::Mul
                | Opcode::Div
                | Opcode::Rem
                | Opcode::Lt
                | Opcode::Le
                | Opcode::Gt
                | Opcode::Ge
                | Opcode::Neg
                | Opcode::Not => {
                    let n = primitive_arity(i.op).expect("a primitive expression");
                    let mut args = stack.split_off(stack.len().checked_sub(n).ok_or("operands")?);
                    let join_choices = scope.string_choices && i.op == Opcode::Concat;
                    if join_choices {
                        for arg in &mut args {
                            if arg.lazy_derive.is_some() {
                                if let Some(unfolded) =
                                    finite_eval::unfold_lazy_entry(plan, arg, scope, traps)?
                                {
                                    *arg = unfolded;
                                }
                            }
                        }
                    }
                    let mut value = if join_choices {
                        finite_eval::concat_choices(&args[0], &args[1])
                            .unwrap_or_else(|| entry(primitive(i.op, &args, true), true))
                    } else if scope.string_choices && i.op == Opcode::Not {
                        match &args[0].negates {
                            Some(positive) => Entry {
                                condition_key: positive.key.clone(),
                                ..entry(positive.js.clone(), true)
                            },
                            None => Entry {
                                negates: Some(args[0].condition()),
                                ..entry(primitive(i.op, &args, true), true)
                            },
                        }
                    } else {
                        let mut value = entry(primitive(i.op, &args, true), true);
                        if prove_id_text && i.op == Opcode::Concat {
                            let right = args[1].id_text();
                            value.id_text =
                                Some(Box::new(IdText::concat(args[0].id_text(), right)));
                        }
                        value
                    };
                    if scope.numeric_style.is_some() && i.op == Opcode::Concat {
                        value.template = finite_eval::Template::join(&args[0], &args[1]);
                    }
                    if scope.credential_alternatives.is_some() && i.op == Opcode::Concat {
                        value =
                            alternatives::attach(value, alternatives::concat(&args[0], &args[1]));
                    }
                    if ordered && i.op == Opcode::Concat {
                        Helper::CheckedConcat.require(plan);
                        *traps = true;
                        value.js = checked_concat(&args[0].js, &args[1].js);
                        // An immediate store evaluates its input once, at this point in the turn.
                        if !ops
                            .get(at + 1)
                            .is_some_and(|next| next.op == Opcode::StoreSlot)
                        {
                            materialize(format!("c{}", i.pc), &mut value, &mut statements);
                        }
                    } else if ordered && matches!(i.op, Opcode::Div | Opcode::Rem) {
                        materialize(format!("$v{}", i.pc), &mut value, &mut statements);
                    }
                    Some(value)
                }
                Opcode::Field if std::mem::take(&mut projected_record) => None,
                Opcode::Field => {
                    let record = pop(&mut stack)?;
                    if record.failure
                        && id == 1
                        && plan.mutations.is_empty()
                        && plan.resource_pages.is_empty()
                    {
                        return Err("resource failure message is host-specific".into());
                    }
                    let printed = Entry {
                        projection: Some((record.js.clone(), id)),
                        ..entry(format!("{}[{id}]", record.js), false)
                    };
                    Some(if scope.credential_alternatives.is_some() {
                        alternatives::attach(printed, alternatives::field(&record, id as usize))
                    } else {
                        printed
                    })
                }
                Opcode::Call if id == Stdlib::RangeFrame as u32 => {
                    let end = pop(&mut stack)?.js;
                    let start = pop(&mut stack)?.js;
                    let target = pop(&mut stack)?.js;
                    Some(entry(
                        format!("rangeFrame({target},{start},{end},typeof k==='undefined'?null:k)"),
                        false,
                    ))
                }
                Opcode::Call if id == Stdlib::Frame as u32 || id == Stdlib::Measure as u32 => {
                    let target = pop(&mut stack)?;
                    let measure = id == Stdlib::Measure as u32;
                    Some(entry(
                        format!(
                            "elementGeometry({},typeof k==='undefined'?null:k,{measure})",
                            target.js
                        ),
                        false,
                    ))
                }
                Opcode::Call if scope.numeric_style.is_some() && id == Stdlib::ToString as u32 => {
                    let arg = pop(&mut stack)?;
                    Some(finite_eval::Template::slot(arg.js))
                }
                Opcode::Call if scope.timer_clock && id == Stdlib::PerformanceNow as u32 => {
                    Some(entry("$clockAt".into(), true))
                }
                Opcode::Call
                    if id == Stdlib::PerformanceNow as u32
                        && crate::admission::clock::action_clock(plan) =>
                {
                    Some(entry("actionElapsed()".into(), true))
                }
                Opcode::Call => {
                    let mut forwards = false;
                    if let Some(nav) = navigation.as_mut() {
                        if let Some(
                            f @ (Stdlib::Go
                            | Stdlib::Push
                            | Stdlib::Replace
                            | Stdlib::Open
                            | Stdlib::Reset),
                        ) = Stdlib::from_wire(id as u8)
                        {
                            if let Some(address) = stack.last() {
                                hint_values(address, nav.hints);
                                forwards =
                                    address.carried && matches!(f, Stdlib::Go | Stdlib::Push);
                            }
                        }
                    }
                    let known = scope
                        .credential_alternatives
                        .is_some()
                        .then(|| alternatives::call(plan, id, &stack))
                        .flatten();
                    let mut printed = Entry {
                        forwards,
                        ..call(
                            plan,
                            &mut stack,
                            id,
                            traps,
                            ordered,
                            scope.page,
                            known.as_ref(),
                        )?
                    };
                    // An immediate mapping checks the range and produces the
                    // final list at this same point, even for a discarded result.
                    let mapped = !scope.page
                        && id == Stdlib::Range as u32
                        && ops.get(at + 1).is_some_and(|next| next.op == Opcode::Map);
                    if ordered && !mapped && printer::can_refuse(plan, i) && printed.value.is_none()
                    {
                        materialize(format!("$v{}", i.pc), &mut printed, &mut statements);
                    }
                    Some(if let Some(known) = known {
                        alternatives::attach(printed, known)
                    } else {
                        printed
                    })
                }
                Opcode::MoreResource | Opcode::RetryResource => {
                    let demand = if i.op == Opcode::MoreResource {
                        "more"
                    } else {
                        "retry"
                    };
                    statements.push_str(&format!("pageDemand({id},'{demand}');"));
                    None
                }
                Opcode::Refresh => {
                    let effect = match (
                        transactional,
                        scope.guarded_resource
                            || guarded(plan, None)
                            || crate::mutation::can_cycle_gates(plan),
                    ) {
                        (true, _) => format!("forced.add({id});"),
                        _ if !statements.is_empty() => {
                            return Err("resource action has several effects".into())
                        }
                        (false, true) => format!("refresh({id},true);"),
                        (false, false) => format!("ask({id},true);"),
                    };
                    statements.push_str(&effect);
                    None
                }
                Opcode::StoreSlot if plan.router.is_some_and(|r| r.0 == id) => {
                    let mut value = pop(&mut stack)?;
                    if let Some(nav) = navigation.as_mut() {
                        nav.forwards = Some(
                            nav.forwards.is_none()
                                && value.forwards
                                && callbacks.is_empty()
                                && choices.is_empty()
                                && joins.is_empty(),
                        );
                    }
                    if defer_writes {
                        materialize(format!("$s{}", i.pc), &mut value, &mut statements);
                        statements.push_str(&format!("$stores.push(()=>nav={});", value.js));
                    } else {
                        statements.push_str(&format!("nav={};", value.js));
                    }
                    None
                }
                Opcode::StoreSlot => {
                    let slot = &plan.slots[id as usize];
                    let mut value = pop(&mut stack)?;
                    if defer_writes {
                        materialize(format!("$s{}", i.pc), &mut value, &mut statements);
                    }
                    let value =
                        crate::list_maximum::write(plan, slot.ty, value.js, plan.str(slot.name));
                    let value = if crate::active::numeric(plan, slot.ty) && guarded(plan, None) {
                        plan.facts.expr_finite.set(true);
                        format!("finite({value},{})", quote(plan.str(slot.name)))
                    } else {
                        value
                    };
                    if !transactional && !statements.is_empty() {
                        return Err("resource action has several writes".into());
                    }
                    let store = match transactional {
                        _ if (scope.instances || scope.component_def.is_some())
                            && slot.owner.is_some() =>
                        {
                            format!("routeWrite({},k,{value});", state()?)
                        }
                        false => format!("s{}={value};", state()?),
                        true => format!("write({},{value});", state()?),
                    };
                    if defer_writes {
                        statements.push_str(&format!("$stores.push(()=>{{{store}}});"));
                    } else {
                        statements.push_str(&store);
                    }
                    None
                }
                Opcode::Return => None,
                Opcode::Command => {
                    let count = i.args[1] as usize;
                    let command = plan.str(exact_plan::StrId(id));
                    let args = stack
                        .split_off(stack.len().checked_sub(count).ok_or("command arguments")?)
                        .into_iter()
                        .map(|mut value| {
                            if command == "showModal" {
                                if let Some(IdText::Constant(text)) =
                                    value.id_text.take().map(|proof| *proof)
                                {
                                    return quote(&text);
                                }
                            }
                            value.js
                        })
                        .collect::<Vec<_>>();
                    statements.push_str(&crate::commands::lower(
                        plan,
                        command,
                        &args,
                        scope.command_site.as_ref(),
                    )?);
                    None
                }
                Opcode::NativeProps if scope.authored_data.group(&ops, at) => Some(
                    scope
                        .authored_data
                        .lower_group(plan, &mut stack, id, i.pc)?,
                ),
                Opcode::NativeProps if errors.is_some() => {
                    stack.truncate(
                        stack
                            .len()
                            .checked_sub(id as usize * 2)
                            .ok_or("refused operation arguments")?,
                    );
                    errors.as_mut().unwrap().push(CollectedError {
                        message: unlowered(),
                        command_pc: None,
                    });
                    Some(entry("undefined".into(), true))
                }
                op => {
                    let js = page_read(plan, op, id).ok_or_else(unlowered)?;
                    let row = exact_plan::ResourcesId(id);
                    if plan.pagination(row).is_none()
                        && !(op == Opcode::CurrentResource && printer::has_current(plan, row))
                    {
                        return Err("current requires a paginated resource on the web".into());
                    }
                    Some(if op == Opcode::FailureMoreResource {
                        printer::resource_failure(js)
                    } else {
                        entry(js, true)
                    })
                }
            })
        })();
        let next = match next {
            Ok(next) => next,
            Err(e) => match errors.as_mut() {
                None => return Err(e),
                Some(errors) => {
                    errors.push(CollectedError {
                        message: e,
                        command_pc: (i.op == Opcode::Command).then_some(i.pc),
                    });
                    match i.op {
                        Opcode::StoreSlot
                        | Opcode::Refresh
                        | Opcode::MoreResource
                        | Opcode::RetryResource
                        | Opcode::Send
                        | Opcode::Command => {
                            statements.push(';');
                            None
                        }
                        _ => Some(Entry {
                            option: i.op == Opcode::Some
                                || i.op == Opcode::Call
                                    && Stdlib::from_wire(id as u8).is_some_and(optional_result),
                            ..entry("undefined".into(), false)
                        }),
                    }
                }
            },
        };
        if let Some(mut next) = next {
            if ordered && i.op == Opcode::LoadDerive && crate::derive::read_may_refuse(plan, id) {
                materialize(format!("$v{}", i.pc), &mut next, &mut statements);
            }
            stack.push(next);
        } else if matches!(i.op, Opcode::Str | Opcode::Number | Opcode::Bool) {
            return Err(unlowered());
        }
    }
    if !choices.is_empty() || !joins.is_empty() {
        return Err("unclosed resource branch".into());
    }
    if !callback_reads.is_empty() {
        let declarations = callback_reads
            .iter()
            .map(|name| format!("let {name};"))
            .collect::<String>();
        statements.insert_str(0, &declarations);
    }
    match (statements.is_empty(), stack.len()) {
        (true, 0)
            if plan.actions.iter().any(|a| a.body == code)
                && instructions(plan.code(code)).all(|i| {
                    i.is_ok_and(|i| {
                        matches!(
                            i.op,
                            Opcode::Bool
                                | Opcode::Number
                                | Opcode::Str
                                | Opcode::Unit
                                | Opcode::BindLocal
                                | Opcode::LoadLocal
                                | Opcode::DropLocal
                                | Opcode::Pop
                                | Opcode::Return
                        )
                    })
                }) =>
        {
            Ok(entry(String::new(), false))
        }
        (true, 1) => Ok(stack.pop().unwrap()),
        (false, 0) if defer_writes => Ok(entry(
            format!("const $stores=[];{statements}for(const $store of $stores)$store();"),
            false,
        )),
        (false, 0) => Ok(entry(statements, false)),
        (false, 1) if ordered || !callback_reads.is_empty() => {
            let mut result = stack.pop().unwrap();
            result.js = format!("(()=>{{{statements}return {};}})()", result.js);
            Ok(result)
        }
        _ => Err("resource expression result".into()),
    }
}
