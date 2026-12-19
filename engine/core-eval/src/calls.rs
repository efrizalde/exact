//! The compiler chooses the function when it lowers Call. The linked step
//! contains that function pointer and its declared arity.
//!
//! A step checks its arguments, charges the evaluation's budget and maps a refusal to
//! its trap. The function itself is the body the current engine runs: a leaf crate's
//! (`exact-stdlib`, `exact-num`, `exact-route`, `exact-motion`) or one of the sources
//! both engines compile (`lists`, `strings`, `format`).
use super::{bounds, format, lists, strings, Frame, Handler, Step, Trap};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
#[cfg(not(exact_core_no_std))]
use exact_motion::math;
use exact_plan::{strings::MAX_STRING, Opcode, Stdlib, Value};
#[cfg(exact_core_no_std)]
use libm as math;

struct Args<'a> {
    values: &'a [Value],
    scope: &'a mut dyn super::Scope,
    pc: usize,
    steps: &'a mut usize,
}
impl Args<'_> {
    fn mismatch(&self) -> Trap {
        Trap::TypeMismatch {
            pc: self.pc,
            op: Opcode::Call,
        }
    }
    fn text(&self, i: usize) -> Result<&str, Trap> {
        self.values[i].as_str().ok_or_else(|| self.mismatch())
    }
    fn number(&self, i: usize) -> Result<f64, Trap> {
        self.values[i].as_number().ok_or_else(|| self.mismatch())
    }
    fn items(&self, i: usize) -> Result<&[Value], Trap> {
        if let Value::List(items) = &self.values[i] {
            Ok(items)
        } else {
            Err(self.mismatch())
        }
    }
    fn step(&mut self, n: usize) -> Result<(), Trap> {
        *self.steps = self.steps.saturating_add(n);
        if *self.steps > 65536 {
            Err(Trap::IterationLimit { pc: self.pc })
        } else {
            Ok(())
        }
    }
    fn bounded(&self, s: String) -> Result<Value, Trap> {
        if s.len() > MAX_STRING {
            Err(Trap::StringTooLong { pc: self.pc })
        } else {
            Ok(Value::str(&s))
        }
    }
}
macro_rules! roster {
    ($($id:ident => $name:ident),+ $(,)?) => {
        pub(crate) fn resolve_call(f: Stdlib) -> Option<(Handler, &'static str)> {
            match f {
                $(Stdlib::$id => Some(($name, concat!("calls::", stringify!($name)))),)+
                _ => None,
            }
        }
        pub fn supports(f:Stdlib)->bool {matches!(f,$(Stdlib::$id)|+)}
        pub fn handler(f: Stdlib) -> Option<Handler> {
            resolve_call(f).map(|(handler, _)| handler)
        }
        roster!(@steps $($id => $name),+);
    };
    (@steps $($id:ident => $name:ident),+) => {
        $(pub fn $name(f: &mut Frame<'_>, step: &Step) -> Result<(), Trap> {
            let n = Stdlib::$id.arity();
            let at = f.arguments(n).ok_or(Trap::Arity { pc: step.pc, expected: n })?;
            let value = Args { scope: f.scope, values: &f.stack[at..], pc: step.pc, steps: &mut f.fuel.lists }.$name()?;
            if n > 0 {
                f.stack[at] = value;
                f.stack.truncate(at + 1);
            } else {
                f.stack.push(value);
            }
            Ok(())
        })+
    };
}
fn text_of(v: &Value) -> Option<Value> {
    Some(match v {
        Value::Number(n) => {
            if n.is_finite() && *n >= -9_999_999.0 && *n <= 9_999_999.0 {
                let i = *n as i32;
                if f64::from(i) == *n {
                    let (mut buf, mut idx, mut u) = ([0u8; 12], 12, i.unsigned_abs());
                    loop {
                        idx -= 1;
                        buf[idx] = b'0' + (u % 10) as u8;
                        u /= 10;
                        if u == 0 {
                            break;
                        }
                    }
                    if i < 0 {
                        idx -= 1;
                        buf[idx] = b'-';
                    }
                    return Some(Value::str(core::str::from_utf8(&buf[idx..]).unwrap()));
                }
            }
            Value::str(&exact_num::js(*n))
        }
        Value::Bool(b) => Value::str(if *b { "true" } else { "false" }),
        v if v.is_str() => v.clone(),
        _ => return None,
    })
}
fn keep_list(items: Vec<Value>, pc: usize) -> Result<Value, Trap> {
    let v = Value::list(items);
    bounds::check(&v, pc)?;
    Ok(v)
}
roster! {
    Top => top, Push => push, Go => go, Select => select, Stack => stack, Open => open,
    Back => back, SearchParam => search_param, Replace => replace, Reset => reset,
    ToFixed => to_fixed, FormatTime => format_time, PerformanceNow => performance_now,
    ToString => to_string,
    Length => length,
    Range => range,
    EncodeRouteSegment => encode_route_segment,
    Join => join,
    Slice => slice,
    Includes => includes,
    ParseNumber => parse_number,
    Concat => concat,
    At => at,
    First => first,
    Max => max,
    Trim => trim,
    Min => min,
    Floor => floor,
    IsEmpty => is_empty,
    IndexOf => index_of,
    Round => round,
    Ceil => ceil,
    StartsWith => starts_with,
    ReplaceAll => replace_all,
    EscapeHtml => escape_html,
    SortBy => sort_by,
    Split => split,
    EncodeURIComponent => encode_uri_component,
    EndsWith => ends_with,
    Flat => flat,
    Sum => sum,
    Depth => depth,
    Params => params,
    Fragment => fragment,
    ToLowerCase => to_lower_case,
    ToUpperCase => to_upper_case,
    Sin => sin,
    Cos => cos,
    CalendarDiff => calendar_diff,
    FormatDecimal => format_decimal,
    FormatDate => format_date,
    FormatNumber => format_number,
    FormatDay => format_day,
    Frame => frame,
    RangeFrame => range_frame,
    Measure => measure,
}

// Only hosts with a point reader link this step through lower_linked.
roster!(@steps ElementFromPoint => element_from_point);

impl Args<'_> {
    fn routing(&self) -> Result<&super::routes::Routes, Trap> {
        self.scope.routes().ok_or_else(|| self.mismatch())
    }
    fn router(&self) -> Result<exact_route::Router, Trap> {
        self.routing()?
            .router(&self.values[0])
            .ok_or_else(|| self.mismatch())
    }
    fn top(&self) -> Result<Value, Trap> {
        let r = self.router()?;
        let entry = exact_route::top(&r).ok_or_else(|| self.mismatch())?;
        Ok(self.routing()?.entry_value(entry))
    }
    fn stack(&self) -> Result<Value, Trap> {
        let r = self.router()?;
        let routes = self.routing()?;
        keep_list(
            exact_route::stack(&r)
                .iter()
                .map(|e| routes.entry_value(e))
                .collect(),
            self.pc,
        )
    }
    fn entry(&self) -> Result<exact_route::Entry, Trap> {
        self.routing()?
            .entry(&self.values[0])
            .ok_or_else(|| self.mismatch())
    }
    fn search_param(&self) -> Result<Value, Trap> {
        let entry = self.entry()?;
        Ok(Value::str(&exact_route::search_param(
            &entry,
            self.text(1)?,
        )))
    }
    fn verb(
        &mut self,
        intent: &str,
        change: impl FnOnce(
            &exact_route::Table,
            exact_route::Router,
        ) -> (exact_route::Router, Option<exact_route::Refusal>),
    ) -> Result<Value, Trap> {
        let routes = self.routing()?;
        let (new, refusal) = change(&routes.table, self.router()?);
        if let Some(refusal) = refusal {
            self.scope.refuse(intent, &refusal.message);
            return Ok(self.values[0].clone());
        }
        let value = self.routing()?.value(&new);
        bounds::check(&value, self.pc)?;
        Ok(value)
    }
    fn back(&mut self) -> Result<Value, Trap> {
        self.verb("back", exact_route::back)
    }
    fn push(&mut self) -> Result<Value, Trap> {
        let arg = self.routing()?.resolve_redirect(self.text(1)?);
        self.verb("push", |table, router| {
            exact_route::push(table, router, &arg)
        })
    }
    fn go(&mut self) -> Result<Value, Trap> {
        let arg = self.routing()?.resolve_redirect(self.text(1)?);
        self.verb("go", |table, router| exact_route::go(table, router, &arg))
    }
    fn select(&mut self) -> Result<Value, Trap> {
        let arg = self.text(1)?.to_owned();
        self.verb("select", |table, router| {
            exact_route::select(table, router, &arg)
        })
    }
    fn open(&mut self) -> Result<Value, Trap> {
        let arg = self.routing()?.resolve_redirect(self.text(1)?);
        self.verb("open", |table, router| {
            exact_route::open(table, router, &arg)
        })
    }
    fn replace(&mut self) -> Result<Value, Trap> {
        let routes = self.routing()?;
        let arg = routes.resolve_redirect(self.text(1)?);
        let id_queries: Vec<String> = routes.identity_queries().to_vec();
        self.verb("replace", |table, router| {
            let refs: Vec<&str> = id_queries.iter().map(String::as_str).collect();
            exact_route::replace_entity(table, router, &arg, &refs)
        })
    }
    fn reset(&mut self) -> Result<Value, Trap> {
        let arg = self.routing()?.resolve_redirect(self.text(1)?);
        let mut ok = false;
        let value = self.verb("reset", |table, router| {
            let (out, refusal) = exact_route::reset(table, router, &arg);
            ok = refusal.is_none();
            (out, refusal)
        })?;
        if ok {
            self.scope.note_route_reset();
        }
        Ok(value)
    }
    fn performance_now(&mut self) -> Result<Value, Trap> {
        self.scope
            .clock()
            .map(Value::Number)
            .ok_or_else(|| self.mismatch())
    }
    fn range_frame(&mut self) -> Result<Value, Trap> {
        self.scope
            .geometry(Stdlib::RangeFrame, self.values, self.pc)
    }
    fn frame(&mut self) -> Result<Value, Trap> {
        self.scope.geometry(Stdlib::Frame, self.values, self.pc)
    }
    fn measure(&mut self) -> Result<Value, Trap> {
        self.scope.geometry(Stdlib::Measure, self.values, self.pc)
    }
    fn element_from_point(&mut self) -> Result<Value, Trap> {
        self.scope
            .geometry(Stdlib::ElementFromPoint, self.values, self.pc)
    }
    fn formatted(&self, value: Option<Value>) -> Result<Value, Trap> {
        value.ok_or_else(|| self.mismatch())
    }
    /// A localized entry's last argument is its format locale, and the core evaluates
    /// `en-US`, which the compiler writes as `""`.
    fn en_us(&self) -> Result<&[Value], Trap> {
        match self.values.split_last() {
            Some((locale, _)) if locale.as_str() == Some("") => Ok(self.values),
            _ => Err(self.mismatch()),
        }
    }
    fn to_fixed(&self) -> Result<Value, Trap> {
        self.formatted(format::fixed(self.values))
    }
    fn format_decimal(&self) -> Result<Value, Trap> {
        self.formatted(format::decimal(self.values))
    }
    fn format_date(&self) -> Result<Value, Trap> {
        self.formatted(format::format_date(self.en_us()?))
    }
    fn format_number(&self) -> Result<Value, Trap> {
        self.formatted(format::format_number(self.en_us()?))
    }
    fn format_day(&self) -> Result<Value, Trap> {
        self.formatted(format::format_day(self.en_us()?))
    }
    fn format_time(&self) -> Result<Value, Trap> {
        let two_digit = match (self.text(2)?, self.text(3)?) {
            ("2-digit", "") => true,
            ("short", "") => false,
            _ => return Err(self.mismatch()),
        };
        let text = exact_stdlib::time::format_time(self.number(0)?, self.number(1)?, two_digit);
        Ok(Value::str(&text))
    }
    fn calendar_diff(&self) -> Result<Value, Trap> {
        let months = match self.text(2)? {
            "years" => false,
            "months" => true,
            _ => return Err(self.mismatch()),
        };
        let n = exact_stdlib::time::calendar_diff(self.text(0)?, self.text(1)?, months);
        Ok(n.map_or(Value::NONE, |n| Value::some(Value::Number(n as f64))))
    }
    /// A mapping that changes nothing answers with its argument, as the current engine does.
    fn mapped_ascii(
        &self,
        needs: fn(&u8) -> bool,
        conv: fn(&u8) -> u8,
        fallback: fn(&str, usize) -> Option<String>,
    ) -> Result<Value, Trap> {
        let text = self.text(0)?;
        if text.is_ascii() {
            if text.len() > MAX_STRING {
                return Err(Trap::StringTooLong { pc: self.pc });
            }
            let bytes = text.as_bytes();
            if !bytes.iter().any(needs) {
                return Ok(self.values[0].clone());
            }
            if bytes.len() <= 256 {
                let mut buf = [0u8; 256];
                for (d, b) in buf[..bytes.len()].iter_mut().zip(bytes) {
                    *d = conv(b);
                }
                return Ok(Value::str(
                    core::str::from_utf8(&buf[..bytes.len()]).unwrap(),
                ));
            }
            let out: Vec<u8> = bytes.iter().map(conv).collect();
            return Ok(Value::str(core::str::from_utf8(&out).unwrap()));
        }
        let out = fallback(text, MAX_STRING).ok_or(Trap::StringTooLong { pc: self.pc })?;
        Ok(if out == text {
            self.values[0].clone()
        } else {
            Value::str(&out)
        })
    }
    fn to_lower_case(&self) -> Result<Value, Trap> {
        self.mapped_ascii(
            u8::is_ascii_uppercase,
            u8::to_ascii_lowercase,
            exact_stdlib::text::lowercase_bounded,
        )
    }
    fn to_upper_case(&self) -> Result<Value, Trap> {
        self.mapped_ascii(
            u8::is_ascii_lowercase,
            u8::to_ascii_uppercase,
            exact_stdlib::text::uppercase_bounded,
        )
    }
    fn sin(&self) -> Result<Value, Trap> {
        Ok(Value::Number(math::sin(self.number(0)?)))
    }
    fn cos(&self) -> Result<Value, Trap> {
        Ok(Value::Number(math::cos(self.number(0)?)))
    }
    fn depth(&self) -> Result<Value, Trap> {
        Ok(Value::Number(exact_route::depth(&self.router()?) as f64))
    }
    fn params(&self) -> Result<Value, Trap> {
        let r = self.router()?;
        let values = exact_route::params(&r, self.text(1)?);
        keep_list(values.into_iter().map(Value::str).collect(), self.pc)
    }
    fn fragment(&self) -> Result<Value, Trap> {
        Ok(Value::str(&self.entry()?.fragment))
    }
    fn to_string(&mut self) -> Result<Value, Trap> {
        text_of(&self.values[0]).ok_or_else(|| self.mismatch())
    }
    fn length(&mut self) -> Result<Value, Trap> {
        let n = match &self.values[0] {
            Value::List(xs) => xs.len(),
            _ => match self.text(0)? {
                t if t.is_ascii() => t.len(),
                t => exact_stdlib::text::length(t),
            },
        };
        Ok(Value::Number(n as f64))
    }
    fn range(&mut self) -> Result<Value, Trap> {
        let n = exact_stdlib::number::range_count(self.number(0)?).map_err(|non_finite| {
            Trap::RangeCount {
                pc: self.pc,
                non_finite,
            }
        })?;
        self.step(n)?;
        Ok(Value::list(
            (0..n).map(|i| Value::Number(i as f64)).collect(),
        ))
    }
    fn encode_route_segment(&mut self) -> Result<Value, Trap> {
        let out = exact_route::encode_route_segment(self.text(0)?)
            .map_err(|_| Trap::PathParameter { pc: self.pc })?;
        self.bounded(out)
    }
    fn join(&mut self) -> Result<Value, Trap> {
        self.step(self.items(0)?.len())?;
        let (items, separator) = (self.items(0)?, self.text(1)?);
        if let [only] = items {
            if only.is_str() {
                if only.text_len() > MAX_STRING {
                    return Err(Trap::StringTooLong { pc: self.pc });
                }
                return Ok(only.clone());
            }
        }
        let est = items.iter().fold(
            separator
                .len()
                .saturating_mul(items.len().saturating_sub(1)),
            |n, v| n.saturating_add(v.text_len().max(4)),
        );
        let mut out = String::with_capacity(est.min(MAX_STRING).min(4096));
        lists::join_into(items, separator, MAX_STRING, &mut out).map_err(|e| match e {
            lists::JoinError::Type => self.mismatch(),
            lists::JoinError::TooLong => Trap::StringTooLong { pc: self.pc },
        })?;
        Ok(Value::str(&out))
    }
    fn slice(&mut self) -> Result<Value, Trap> {
        let (start, end) = (self.number(1)?, self.number(2)?);
        if let Value::List(xs) = &self.values[0] {
            let kept = lists::slice(xs, start, end);
            self.step(kept.len())?;
            keep_list(kept.to_vec(), self.pc)
        } else {
            let text = self.text(0)?;
            if !text.is_ascii() {
                return Ok(Value::str(&strings::slice(text, start, end)));
            }
            let (from, to) = (
                strings::clamp(start, text.len()),
                strings::clamp(end, text.len()),
            );
            Ok(if from >= to {
                Value::str("")
            } else if from == 0 && to == text.len() {
                self.values[0].clone()
            } else {
                Value::str(&text[from..to])
            })
        }
    }
    fn includes(&mut self) -> Result<Value, Trap> {
        if let Value::List(xs) = &self.values[0] {
            let at = lists::position(xs, &self.values[1]);
            self.step(at.map_or(xs.len(), |i| i + 1))?;
            Ok(Value::Bool(at.is_some()))
        } else {
            Ok(Value::Bool(self.text(0)?.contains(self.text(1)?)))
        }
    }
    fn parse_number(&mut self) -> Result<Value, Trap> {
        let parsed = exact_stdlib::number::parse_number(self.text(0)?);
        Ok(parsed.map_or(Value::NONE, |n| Value::some(Value::Number(n))))
    }
    fn concat(&mut self) -> Result<Value, Trap> {
        self.step(self.items(0)?.len() + self.items(1)?.len())?;
        keep_list(lists::concat(self.items(0)?, self.items(1)?), self.pc)
    }
    fn at(&mut self) -> Result<Value, Trap> {
        let xs = self.items(0)?;
        let at = exact_stdlib::number::at_index(xs.len(), self.number(1)?);
        Ok(at.map_or(Value::NONE, |i| Value::some(xs[i].clone())))
    }
    fn first(&mut self) -> Result<Value, Trap> {
        let first = self.items(0)?.first().cloned();
        Ok(first.map_or(Value::NONE, Value::some))
    }
    fn max(&mut self) -> Result<Value, Trap> {
        let n = exact_stdlib::number::js_max(self.number(0)?, self.number(1)?);
        Ok(Value::Number(n))
    }
    fn trim(&mut self) -> Result<Value, Trap> {
        let text = self.text(0)?;
        let trimmed = exact_stdlib::text::trim(text);
        Ok(if trimmed.len() == text.len() {
            self.values[0].clone()
        } else {
            Value::str(trimmed)
        })
    }
    fn min(&mut self) -> Result<Value, Trap> {
        let n = exact_stdlib::number::js_min(self.number(0)?, self.number(1)?);
        Ok(Value::Number(n))
    }
    fn floor(&mut self) -> Result<Value, Trap> {
        #[cfg(not(exact_core_no_std))]
        let v = self.number(0)?.floor();
        #[cfg(exact_core_no_std)]
        let v = libm::floor(self.number(0)?);
        Ok(Value::Number(v))
    }
    fn is_empty(&mut self) -> Result<Value, Trap> {
        Ok(Value::Bool(match &self.values[0] {
            Value::List(xs) => xs.is_empty(),
            _ => self.text(0)?.is_empty(),
        }))
    }
    fn index_of(&mut self) -> Result<Value, Trap> {
        let n = if let Value::List(xs) = &self.values[0] {
            let index = lists::index_of(xs, &self.values[1]);
            self.step(index.map_or(xs.len(), |i| i + 1))?;
            index.map_or(-1.0, |i| i as f64)
        } else {
            strings::index_of(self.text(0)?, self.text(1)?)
        };
        Ok(Value::Number(n))
    }
    fn round(&mut self) -> Result<Value, Trap> {
        let n = exact_stdlib::number::js_round(self.number(0)?);
        Ok(Value::Number(n))
    }
    fn ceil(&mut self) -> Result<Value, Trap> {
        #[cfg(not(exact_core_no_std))]
        let v = self.number(0)?.ceil();
        #[cfg(exact_core_no_std)]
        let v = libm::ceil(self.number(0)?);
        Ok(Value::Number(v))
    }
    fn starts_with(&mut self) -> Result<Value, Trap> {
        Ok(Value::Bool(self.text(0)?.starts_with(self.text(1)?)))
    }
    fn escape_html(&mut self) -> Result<Value, Trap> {
        let escaped = strings::escape_html(self.text(0)?, MAX_STRING)
            .map_err(|_| Trap::StringTooLong { pc: self.pc })?;
        Ok(match escaped {
            Some(text) => Value::from(text),
            None => self.values[0].clone(),
        })
    }
    fn replace_all(&mut self) -> Result<Value, Trap> {
        let result =
            strings::replace_all_opt(self.text(0)?, self.text(1)?, self.text(2)?, MAX_STRING)
                .map_err(|_| Trap::StringTooLong { pc: self.pc })?;
        Ok(match result {
            Some(text) => Value::str(&text),
            None => self.values[0].clone(),
        })
    }
    fn sort_by(&mut self) -> Result<Value, Trap> {
        let descending = self.values[2].as_bool().ok_or_else(|| self.mismatch())?;
        let xs = lists::sort_by(self.items(0)?, self.items(1)?, descending)
            .ok_or_else(|| self.mismatch())?;
        keep_list(xs, self.pc)
    }
    fn split(&mut self) -> Result<Value, Trap> {
        self.step(strings::pieces(self.text(0)?, self.text(1)?))?;
        keep_list(
            strings::split(self.text(0)?, self.text(1)?)
                .into_iter()
                .map(Value::from)
                .collect(),
            self.pc,
        )
    }
    fn encode_uri_component(&mut self) -> Result<Value, Trap> {
        self.bounded(exact_route::encode_uri_component(self.text(0)?))
    }
    fn ends_with(&mut self) -> Result<Value, Trap> {
        Ok(Value::Bool(self.text(0)?.ends_with(self.text(1)?)))
    }
    fn flat(&mut self) -> Result<Value, Trap> {
        let xs = self.items(0)?;
        let n = lists::flat_len(xs).ok_or_else(|| self.mismatch())?;
        self.step(xs.len().saturating_add(n))?;
        keep_list(lists::flat_with_cap(self.items(0)?, n), self.pc)
    }
    fn sum(&mut self) -> Result<Value, Trap> {
        self.step(self.items(0)?.len())?;
        Ok(Value::Number(
            lists::sum(self.items(0)?).ok_or_else(|| self.mismatch())?,
        ))
    }
}
