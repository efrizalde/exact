//! The roster's list builders (LLP 1088 §9.1): `concat`, and `slice`,
//! `includes` and `indexOf` over a list, as JavaScript's `Array.prototype`
//! has them; `sum`, and `sortBy`'s order once its keys are known. What
//! each costs — its list steps and the extent of a list it builds — is the
//! VM's to charge (`vm.rs`, the `Call` arm), as it charges `join`'s, whose
//! text is built here too.

#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use exact_plan::Value;

/// Why `join` refused.
#[derive(Debug, PartialEq)]
pub enum JoinError {
    /// Not a list and a string, or an item that is not a string, number or bool.
    Type,
    /// The result would pass the limit.
    TooLong,
}

/// `join(items, separator)` (LLP 1017.003 D4), appended to `out`: the web's
/// `Array.prototype.join` over strings, numbers and bools, each printed as `toString`
/// prints it, in at most `limit` bytes.
pub fn join_into(
    items: &[Value],
    separator: &str,
    limit: usize,
    out: &mut String,
) -> Result<(), JoinError> {
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(separator);
        }
        match item {
            v if v.is_str() => out.push_str(v.as_str().unwrap_or_default()),
            Value::Number(n) => exact_num::push_js(*n, out),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            _ => return Err(JoinError::Type),
        }
        if out.len() > limit {
            return Err(JoinError::TooLong);
        }
    }
    Ok(())
}

/// `xs.concat(ys)`: the items of both, in order.
pub fn concat(xs: &[Value], ys: &[Value]) -> Vec<Value> {
    xs.iter().chain(ys).cloned().collect()
}

/// `xs.slice(start, end)`: the items from `start` up to `end`, each index
/// clamped as `String.prototype.slice` clamps (`strings::clamp`); an omitted
/// `end` is `Number.MAX_VALUE`, the list's end.
pub fn slice(xs: &[Value], start: f64, end: f64) -> &[Value] {
    let (from, to) = (
        crate::strings::clamp(start, xs.len()),
        crate::strings::clamp(end, xs.len()),
    );
    &xs[from..to.max(from)]
}

/// Where `xs.includes(x)` finds `x`: the first item SameValueZero equal to
/// it — strings and bools by value, numbers by `==` with NaN equal to NaN
/// (`-0` is `0`). The checker gives `includes` only strings, numbers and
/// bools.
pub fn position(xs: &[Value], x: &Value) -> Option<usize> {
    xs.iter().position(|item| match (item, x) {
        (Value::Number(a), Value::Number(b)) => a == b || (a.is_nan() && b.is_nan()),
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (exact_plan::str_value!(), exact_plan::str_value!()) => {
            item.text_len() == x.text_len() && item == x
        }
        _ => false,
    })
}

/// Where `xs.indexOf(x)` finds `x`: the first item IsStrictlyEqual to it —
/// as [`position`], but NaN is never found (`-0` is still `0`).
pub fn index_of(xs: &[Value], x: &Value) -> Option<usize> {
    xs.iter().position(|item| match (item, x) {
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (exact_plan::str_value!(), exact_plan::str_value!()) => {
            item.text_len() == x.text_len() && item == x
        }
        _ => false,
    })
}

/// How many items `xs.flat()` keeps; `None` when an item is not a list.
pub fn flat_len(xs: &[Value]) -> Option<usize> {
    xs.iter().try_fold(0usize, |n, x| match x {
        Value::List(ys) => Some(n.saturating_add(ys.len())),
        _ => None,
    })
}

/// `xs.flat()`: JavaScript's `Array.prototype.flat()` at depth 1, the lists'
/// items in order ([`flat_len`] has checked each is a list).
pub fn flat(xs: &[Value]) -> Vec<Value> {
    flat_with_cap(xs, flat_len(xs).unwrap_or(0))
}

pub(crate) fn flat_with_cap(xs: &[Value], cap: usize) -> Vec<Value> {
    let mut out = Vec::with_capacity(cap);
    for x in xs {
        if let Value::List(ys) = x {
            out.extend(ys.iter().cloned());
        }
    }
    out
}

/// `sum(xs)`: `xs.reduce((a, x) => a + x, 0)`, IEEE addition left to right
/// from +0; `None` when an item is not a number.
pub fn sum(xs: &[Value]) -> Option<f64> {
    xs.iter()
        .try_fold(0.0, |total, x| Some(total + x.as_number()?))
}

/// Merge adjacent runs of doubling width. Taking the left index on a tie
/// preserves input order in either direction, including ties at NaN and zero.
#[inline]
fn merge_sort_indices(n: usize, before: impl Fn(usize, usize) -> bool) -> Vec<usize> {
    let mut src: Vec<usize> = (0..n).collect();
    let mut dst: Vec<usize> = vec![0; n];
    let mut width = 1;
    while width < n {
        let mut lo = 0;
        while lo < n {
            let (mid, hi) = ((lo + width).min(n), (lo + 2 * width).min(n));
            let (mut i, mut j, mut k) = (lo, mid, lo);
            while i < mid && j < hi {
                if before(src[j], src[i]) {
                    dst[k] = src[j];
                    j += 1;
                } else {
                    dst[k] = src[i];
                    i += 1;
                }
                k += 1;
            }
            dst[k..k + (mid - i)].copy_from_slice(&src[i..mid]);
            k += mid - i;
            dst[k..k + (hi - j)].copy_from_slice(&src[j..hi]);
            lo = hi;
        }
        core::mem::swap(&mut src, &mut dst);
        width *= 2;
    }
    src
}

/// @ref LLP 1116.016 §5 — `sortBy(xs, x => key, direction)` once its keys
/// are computed (`keys[i]` is item `i`'s): the items ordered by key,
/// descending when `descending`, equal keys in input order either way.
/// `None` when the lengths differ, a key is neither a number nor text, or
/// the keys mix the two.
pub fn sort_by(xs: &[Value], keys: &[Value], descending: bool) -> Option<Vec<Value>> {
    if xs.len() != keys.len() {
        return None;
    }
    let Some(first) = keys.first() else {
        return Some(Vec::new());
    };
    let order = if first.as_number().is_some() {
        let nums: Vec<f64> = keys
            .iter()
            .map(|k| k.as_number().map(|n| if n.is_nan() { 0.0 } else { n }))
            .collect::<Option<_>>()?;
        if nums.len() <= 1 {
            return Some(xs.to_vec());
        }
        merge_sort_indices(nums.len(), |b, a| {
            if descending {
                nums[a] < nums[b]
            } else {
                nums[b] < nums[a]
            }
        })
    } else if first.is_str() {
        let texts: Vec<&str> = keys.iter().map(Value::as_str).collect::<Option<_>>()?;
        if texts.len() <= 1 {
            return Some(xs.to_vec());
        }
        merge_sort_indices(texts.len(), |b, a| {
            let (l, r) = if descending {
                (texts[a], texts[b])
            } else {
                (texts[b], texts[a])
            };
            crate::strings::order(l, r).is_lt()
        })
    } else {
        return None;
    };
    Some(order.into_iter().map(|i| xs[i].clone()).collect())
}

#[cfg(test)]
#[path = "lists_tests.rs"]
mod tests;
