use super::{entry, function, function_helper, known, opcode, Checked, Disposition, Entry, Helper};
use crate::plan::Plan;
use crate::resource::{guarded, quote};
use exact_plan::bytecode::{
    js_binary_operator, js_number_literal, stdlib_list_stepped, stdlib_returns_option, Instruction,
    MAX_VALUE_BYTES, MAX_VALUE_DEPTH, MAX_VALUE_NODES,
};
use exact_plan::{Opcode, Stdlib, Value};

/// `form` with `{0}`, `{1}` and `{2}` replaced by the arguments, in one pass.
pub(crate) fn print(form: &str, args: &[impl AsRef<str>]) -> String {
    let mut out = String::new();
    let mut rest = form;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        match rest[at + 1..]
            .split_once('}')
            .and_then(|(n, after)| Some((args.get(n.parse::<usize>().ok()?)?, after)))
        {
            Some((arg, after)) => {
                out.push_str(arg.as_ref());
                rest = after;
            }
            None => {
                out.push('{');
                rest = &rest[at + 1..];
            }
        }
    }
    out + rest
}

pub(crate) fn conditional(condition: &str, yes: &str, no: &str) -> String {
    // A short-circuit branch keeps its left operand on the stack. Printing
    // that operand twice doubles the script at each link in a chain.
    // Keep the established spelling for a single test. Fold a conjunction
    // when its operand already contains a branch.
    if condition == no && (no.contains('?') || no.contains("||") || no.contains("&&")) {
        return format!("({no}&&{yes})");
    }
    let test = condition.strip_suffix(')').unwrap_or_default();
    if test.strip_prefix("(!") == Some(no) {
        return format!("({no}||{yes})");
    }
    // $num returns a number or null. Its fallback must stay lazy even for zero.
    if yes.starts_with("$num(") && condition == format!("({yes}!==null)") {
        return format!("({yes}??{no})");
    }
    format!("({condition}?{yes}:{no})")
}

#[test]
fn short_circuit_chains_print_each_operand_once() {
    let mut js = "(start)".to_owned();
    for _ in 0..6 {
        js = conditional(&format!("(!{js})"), "allow", &js);
        js = conditional(&js, "ready", &js);
    }
    assert_eq!(js.matches("start").count(), 1);
    assert_eq!(js.matches("||").count(), 6);
    assert_eq!(js.matches("&&").count(), 6);
}

pub(crate) fn primitive_arity(op: Opcode) -> Option<usize> {
    match op {
        Opcode::Neg | Opcode::Not => Some(1),
        Opcode::Add
        | Opcode::Concat
        | Opcode::Sub
        | Opcode::Mul
        | Opcode::Div
        | Opcode::Rem
        | Opcode::Eq
        | Opcode::Ne
        | Opcode::Lt
        | Opcode::Le
        | Opcode::Gt
        | Opcode::Ge => Some(2),
        _ => None,
    }
}

pub(crate) fn primitive(op: Opcode, args: &[impl AsRef<str>], scalar: bool) -> String {
    if matches!(op, Opcode::Eq | Opcode::Ne) {
        let (a, b) = (args[0].as_ref(), args[1].as_ref());
        match (op, scalar) {
            (Opcode::Eq, true) => format!("({a}==={b})"),
            (Opcode::Ne, true) => format!("({a}!=={b})"),
            (Opcode::Eq, false) => format!("(equal({a},{b}))"),
            _ => format!("(!equal({a},{b}))"),
        }
    } else if let Some(bin) = js_binary_operator(op) {
        format!("({}{bin}{})", args[0].as_ref(), args[1].as_ref())
    } else {
        let Disposition::Lowered(form) = opcode(op) else {
            unreachable!("primitive opcode {op:?}");
        };
        print(form, args)
    }
}

pub(super) fn merge_entries(
    no: &mut [Entry],
    yes: Vec<Entry>,
    test: &Entry,
    mut arms: Option<(&mut String, &mut String, String)>,
    scope: &super::Scope,
) -> Checked<()> {
    if no.len() != yes.len() {
        return Err("resource conditional arms need equal stack and local shapes".into());
    }
    fn source(value: &Entry) -> &str {
        value.binding.as_ref().map_or(&value.js, |(js, _)| js)
    }
    for (index, (no, yes)) in no.iter_mut().zip(yes).enumerate() {
        no.needs_resource_projection |= yes.needs_resource_projection;
        let (yes_js, no_js) = (source(&yes), source(no));
        if yes_js != no_js {
            scope.spend(test.js.len() + yes_js.len() + no_js.len())?;
            let js = if let Some((yes, no, prefix)) = arms.as_mut() {
                let name = format!("{prefix}{index}");
                yes.push_str(&format!("var {name}={yes_js};"));
                no.push_str(&format!("var {name}={no_js};"));
                name
            } else {
                conditional(&test.js, yes_js, no_js)
            };
            *no = Entry {
                option: yes.option || no.option,
                needs_resource_projection: no.needs_resource_projection,
                ..entry(js, yes.scalar && no.scalar)
            };
        }
    }
    Ok(())
}

pub(super) fn unprojected_payload(js: String) -> Entry {
    Entry {
        needs_resource_projection: true,
        ..entry(js, false)
    }
}

pub(super) fn resource_failure(js: String) -> Entry {
    Entry {
        failure: true,
        option: true,
        ..unprojected_payload(js)
    }
}

pub(super) fn resource_value(plan: &Plan, id: u32) -> Entry {
    use crate::resource::sources::{form, Form};
    let js = format!("resources[{id}].value");
    match form(plan.type_(plan.resources[id as usize].ty).kind) {
        Form::Scalar(_) => entry(js, true),
        _ => unprojected_payload(js),
    }
}

/// A constant as script, where it has one.
pub(super) fn literal(v: &Value) -> Option<String> {
    match v {
        Value::Number(n) => js_number_literal(*n),
        Value::Bool(b) => Some(b.to_string()),
        Value::Option(None) => Some("null".into()),
        Value::Option(Some(v)) if !matches!(**v, Value::Option(_)) => literal(v),
        v => v.as_str().map(quote),
    }
}

/// Whether `f` answers an option.
pub(super) fn optional_result(f: Stdlib) -> bool {
    stdlib_returns_option(f)
}

/// Apply the evaluator's standard function to arguments the build knows.
pub(crate) fn fold_function(plan: &Plan, f: Stdlib, args: &[Value]) -> Option<Value> {
    if f.arity() == 0 || f == Stdlib::PerformanceNow {
        return None;
    }
    let handler = exact_core_eval::calls::handler(f)?;
    struct FoldScope<'a> {
        args: &'a [Value],
    }
    impl exact_core_eval::Scope for FoldScope<'_> {
        fn slot(
            &mut self,
            _: exact_plan::SlotsId,
            pc: usize,
        ) -> Result<Value, exact_core_eval::Trap> {
            Err(exact_core_eval::Trap::Malformed { pc })
        }
        fn executable(&self, _: u32) -> Option<std::rc::Rc<[exact_core_eval::Step]>> {
            None
        }
        fn cut(&self, _: Option<u32>) -> Option<u16> {
            Some(0)
        }
        fn param(&self, index: u16, pc: usize) -> Result<Value, exact_core_eval::Trap> {
            self.args
                .get(index as usize)
                .cloned()
                .ok_or(exact_core_eval::Trap::BadParam { pc, index })
        }
    }
    let mut asm = exact_plan::asm::Asm::new();
    for i in 0..f.arity() {
        asm.load_param(i as u16);
    }
    asm.call(f);
    let _ = handler;
    let bytes = asm.finish();
    let steps = exact_core_eval::lower(&bytes).ok()?;
    let mut scope = FoldScope { args };
    exact_core_eval::run(&steps, plan, &mut scope).ok()
}

pub(crate) fn event_arguments(
    plan: &Plan,
    census: &mut crate::census::Census,
    scope: &super::Scope,
    handler: &exact_plan::HandlersRow,
    site: &str,
    body: String,
) -> String {
    let action = plan.action(handler.action);
    let (args, body) = if let Some((_, bound)) = plan.view_event(handler) {
        let payload = (bound.len..action.params.len)
            .enumerate()
            .map(|(i, param)| format!("const p{param}=e.args[{i}];"))
            .collect::<String>();
        (bound, payload + &body)
    } else {
        (handler.args, body)
    };
    let authored = args.len as usize;
    if authored == 0 {
        return body;
    }
    let mut scope = scope.clone();
    scope.ordered = true;
    let mut parameters = Vec::with_capacity(authored);
    let mut values = Vec::with_capacity(authored);
    let mut checks = String::new();
    for (index, (arg, param)) in args.iter().zip(action.params.iter()).enumerate() {
        let code = plan.arg(arg).expr;
        let param = plan.param(param);
        let name = plan.str(param.name);
        let mut value = census.expression(plan, code, &scope, site);
        let local = format!("p{index}");
        if !name.starts_with('@')
            && crate::active::numeric(plan, param.ty)
            && guarded(plan, Some(code))
        {
            plan.facts.expr_finite.set(true);
            let name = quote(name);
            if authored == 1 {
                value = format!("finite({value},{name})");
            } else {
                checks.push_str(&format!("finite({local},{name});"));
            }
        }
        parameters.push(local);
        values.push(value);
    }
    if checks.is_empty() {
        return parameters
            .into_iter()
            .zip(values)
            .rev()
            .fold(body, |body, (local, value)| {
                format!("(({local})=>{{{body}}})({value});")
            });
    }
    format!(
        "(({})=>{{{checks}{body}}})({});",
        parameters.join(","),
        values.join(",")
    )
}

pub(super) fn joins_strings(instruction: &Instruction) -> bool {
    instruction.op == Opcode::Call && instruction.args[0] == Stdlib::Join as u64
}

pub(super) fn check_list(plan: &Plan, value: &mut Entry) {
    Helper::CheckedList.require(plan);
    value.js = format!(
        "$checkedList({},{MAX_VALUE_BYTES},{MAX_VALUE_NODES},{MAX_VALUE_DEPTH})",
        value.js
    );
}

pub(super) fn ordered_instruction(plan: &Plan, instruction: &Instruction) -> bool {
    matches!(instruction.op, Opcode::Div | Opcode::Rem) || can_refuse(plan, instruction)
}

pub(super) fn can_refuse(plan: &Plan, instruction: &Instruction) -> bool {
    let id = instruction.args[0] as usize;
    match instruction.op {
        Opcode::Concat | Opcode::Unwrap => true,
        Opcode::List => id > 1,
        Opcode::Call => Stdlib::from_wire(id as u8).is_some_and(super::call_can_refuse),
        Opcode::LoadDerive => crate::derive::read_may_refuse(plan, id as u32),
        _ => false,
    }
}

pub(super) fn has_current(plan: &Plan, id: exact_plan::ResourcesId) -> bool {
    let row = plan.resource(id);
    crate::resource::sources::platform(plan, row)
        || plan.facts.app_module.has_owned_sources()
            && row.each.is_empty()
            && crate::app_data::esm::resource(plan, row)
}

pub(crate) fn page_read(plan: &Plan, op: Opcode, id: u32) -> Option<String> {
    if op == Opcode::CurrentResource
        && crate::resource::sources::platform(plan, plan.resource(exact_plan::ResourcesId(id)))
    {
        return Some(format!(
            "(resources[{id}].enabled&&resources[{id}].platform.sequence>0)"
        ));
    }
    let field = match op {
        Opcode::CurrentResource => "current",
        Opcode::HasMoreResource => "hasMore",
        Opcode::CappedResource => "capped",
        Opcode::PendingMoreResource => "pendingMore",
        Opcode::FailedMoreResource => "failedMore",
        Opcode::FailureMoreResource => "failureMore",
        _ => return None,
    };
    Some(format!("resources[{id}].{field}"))
}

pub(crate) fn request_expr(plan: &Plan, code: exact_plan::Code) -> Checked<String> {
    let page = !plan.resource_pages.is_empty();
    let scope = super::Scope {
        page,
        turns: page,
        ..Default::default()
    };
    super::lower(plan, code, &scope)
}

// Each evaluation gets one counter, shared by calls and their nested callbacks.
pub(super) fn page_budget(ops: &[Instruction], out: &mut String) {
    let callbacks = ops
        .iter()
        .any(|i| matches!(i.op, Opcode::Map | Opcode::Filter));
    if callbacks
        || ops.iter().any(|i| {
            i.op == Opcode::Call
                && Stdlib::from_wire(i.args[0] as u8).is_some_and(stdlib_list_stepped)
        })
    {
        out.push_str(
            "let $left=pageSteps;const $step=n=>{if(($left-=n)<0)throw Error('IterationLimit');};",
        );
    }
    if callbacks {
        out.push_str(concat!(
            "const $each=(items,filter,fn)=>{let size;const kept=[];",
            "for(let i=0;i<items.length;i++){$step(1);const v=fn(items[i],i);",
            "if(filter&&!v)continue;const item=filter?items[i]:v;",
            "size=pageSize(item,size);kept.push(item)}return kept};"
        ));
    }
}

fn page_list_call(plan: &Plan, f: Stdlib, args: &[Entry]) -> Checked<Entry> {
    use Stdlib::*;
    let body = match f {
        Range => {
            Helper::Range.require(plan);
            "if(Number.isInteger(a)&&a>=0)$step(a);return $range(a)"
        }
        Join => {
            Helper::CheckedJoin.require(plan);
            return Ok(entry(format!(
                "((a,b)=>{{$step(a.length);return $checkedJoin(a,b,{})}})({},{})",
                exact_plan::strings::MAX_STRING, args[0].js, args[1].js
            ), true));
        }
        Sum => "$step(a.length);return a.reduce((s,x)=>s+x,0)",
        Concat => "$step(a.length+b.length);return a.concat(b)",
        Flat => "$step(a.length);for(const list of a)$step(list.length);return a.flat()",
        Split => "const parts=a.split(b,$left+1);$step(parts.length);return parts.map(p=>p.toWellFormed())",
        Slice => concat!(
            "if(typeof a==='string')return a.slice(b,c).toWellFormed();",
            "const index=n=>{n=Math.trunc(n)||0;return n<0?Math.max(a.length+n,0):Math.min(n,a.length)};",
            "$step(Math.max(0,index(c)-index(b)));return a.slice(b,c)"
        ),
        Includes => concat!(
            "if(typeof a==='string')return a.includes(b);",
            "for(const x of a){$step(1);if(x===b||x!==x&&b!==b)return true}return false"
        ),
        IndexOf => concat!(
            "if(typeof a==='string')return a.indexOf(b);",
            "for(let i=0;i<a.length;i++){$step(1);if(a[i]===b)return i}return -1"
        ),
        _ => return Err(format!("unhandled stepped page function {f:?}")),
    };
    let args = args
        .iter()
        .map(|v| v.js.as_str())
        .collect::<Vec<_>>()
        .join(",");
    let mut value = entry(
        format!("((a,b,c)=>{{{body}}})({args})"),
        matches!(f, Sum | Includes | IndexOf),
    );
    if matches!(f, Concat | Flat | Split) {
        value.js = format!("pageValue({})", value.js);
    }
    Ok(value)
}

/// The compiler supplies an empty string for the default locale and omitted digits.
pub(crate) fn check_format<'a>(f: Stdlib, text: impl Fn(usize) -> Option<&'a str>) -> Checked<()> {
    if !f.localized() {
        return Ok(());
    }
    let default_locale = text(f.arity() - 1) == Some("");
    if f == Stdlib::FormatNumber {
        if !default_locale || text(1) != Some("decimal") || text(2) != Some("") {
            return Err(r#"For changing numbers on the web, use formatNumber(n, "decimal") with the default en-US locale"#.into());
        }
    } else if !default_locale {
        return Err(format!("{f:?} in a format locale's table"));
    }
    Ok(())
}

/// A standard call, folded where its arguments are constant, else printed by its disposition.
pub(super) fn call(
    plan: &Plan,
    stack: &mut Vec<Entry>,
    id: u32,
    traps: &mut bool,
    ordered: bool,
    page: bool,
    analysed: Option<&Entry>,
) -> Checked<Entry> {
    let f = Stdlib::from_wire(id as u8).ok_or("resource standard function")?;
    let args = stack.split_off(stack.len().checked_sub(f.arity()).ok_or("call arguments")?);
    if page && stdlib_list_stepped(f) {
        *traps = true;
        return page_list_call(plan, f, &args);
    }
    let folded = match analysed {
        Some(value) => value.value.clone(),
        None => {
            let constant: Option<Vec<Value>> = args.iter().map(|arg| arg.value.clone()).collect();
            constant.and_then(|args| fold_function(plan, f, &args))
        }
    };
    if let Some(folded) = folded.and_then(known) {
        return Ok(folded);
    }
    if ordered && f == Stdlib::Join {
        Helper::CheckedJoin.require(plan);
        *traps = true;
        return Ok(entry(
            format!(
                "$checkedJoin({},{},{})",
                args[0].js,
                args[1].js,
                exact_plan::strings::MAX_STRING
            ),
            true,
        ));
    }
    if ordered && f == Stdlib::Range {
        Helper::RangeLimit.require(plan);
    }
    if f == Stdlib::ParseNumber {
        if let Some((row, index)) = &args[0].projection {
            Helper::Parsed.require(plan);
            return Ok(Entry {
                option: true,
                ..entry(format!("$parsed({row},{index})"), false)
            });
        }
    }
    check_format(f, |i| args[i].value.as_ref()?.as_str())?;
    let lists = [
        Stdlib::Concat,
        Stdlib::Flat,
        Stdlib::Slice,
        Stdlib::Split,
        Stdlib::Range,
        Stdlib::SortBy,
    ];
    let mut value = match function(f) {
        Disposition::Lowered(_) if f == Stdlib::ToString && args[0].needs_resource_projection => {
            Err("resource text needs a scalar projection".into())
        }
        Disposition::Lowered(form) => {
            if let Some(helper) = function_helper(f) {
                *traps |= matches!(helper, Helper::Range);
                helper.require(plan);
            }
            let option = optional_result(f);
            Ok(Entry {
                option,
                ..entry(print(form, &args), !option && !lists.contains(&f))
            })
        }
        Disposition::Elsewhere(_) if f == Stdlib::QuerySelectorAll => {
            Helper::SelectIds.require(plan);
            Ok(entry(print("$selectIds(r,{0})", &args), false))
        }
        Disposition::Elsewhere(_) if plan.router.is_some() && f != Stdlib::PerformanceNow => {
            let mut args = args.into_iter().map(|a| a.js).collect();
            Ok(entry(crate::routes::call(plan, f, &mut args)?, false))
        }
        _ => Err(format!("resource standard function:{f:?}")),
    }?;
    // The escape helper checks expansion before allocating its output on every path.
    if ordered && f == Stdlib::EscapeHtml {
        *traps = true;
    } else if ordered && super::calls::check(f) == super::calls::CallCheck::StringExtent {
        Helper::CheckedText.require(plan);
        *traps = true;
        value.js = format!(
            "$checkedText({},{})",
            value.js,
            exact_plan::strings::MAX_STRING
        );
    }
    Ok(value)
}
