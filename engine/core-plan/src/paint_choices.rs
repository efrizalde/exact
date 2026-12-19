//! Each closed binding has a sorted slice of the shared key buffers.
//! Text is stored verbatim, including aliases that are substrings of theme values.
use super::*;

pub(super) struct Choices {
    none: u32,
    pub(super) ops: core::ops::Range<u32>,
    num_len: u32,
    num_start: u32,
    str_start: u32,
    str_len: u32,
}

#[derive(Default)]
pub(super) struct Keys {
    numbers: Vec<(u64, u32)>,
    strings: Vec<(u32, u32)>,
    text: String,
}

impl Keys {
    pub(super) fn number(&self, range: &Choices, n: f64) -> Option<u32> {
        let start = range.num_start as usize;
        let numbers = &self.numbers[start..start + range.num_len as usize];
        let at = numbers.binary_search_by_key(&n.to_bits(), |e| e.0).ok()?;
        Some(numbers[at].1)
    }
    pub(super) fn string(&self, range: &Choices, s: &str) -> Option<u32> {
        let mut lo = range.str_start as usize;
        let mut hi = lo + range.str_len as usize;
        while lo < hi {
            let i = lo + (hi - lo) / 2;
            let start = if i == 0 { 0 } else { self.strings[i - 1].0 };
            let (end, index) = self.strings[i];
            match self.text[start as usize..end as usize].cmp(s) {
                core::cmp::Ordering::Less => lo = i + 1,
                core::cmp::Ordering::Greater => hi = i,
                core::cmp::Ordering::Equal => return Some(index),
            }
        }
        None
    }
    pub(super) fn index(&self, range: &Choices, value: &exact_plan::Value) -> Option<u32> {
        match value {
            exact_plan::Value::Option(None) => (range.none != u32::MAX).then_some(range.none),
            exact_plan::Value::Number(n) => self.number(range, *n),
            s => self.string(range, s.as_str()?),
        }
    }
    pub(super) fn add<const ROWS: u32>(
        &mut self,
        p: &Plan,
        b: &exact_plan::BindingsRow,
        parse: StyleLink,
        index_literals: bool,
        ops_start: u32,
    ) -> Option<(Choices, Vec<Op>)> {
        let mut none = u32::MAX;
        let num_start = self.numbers.len();
        let str_start = self.strings.len();
        let mut words = BTreeMap::new();
        let mut declarations = Vec::new();
        let forms = crate::guarded_forms::<ROWS>(p, b, parse)?;
        let (values, forms): (Vec<_>, Vec<_>) = forms.into_iter().unzip();
        for (v, d) in values.iter().zip(forms) {
            // Equivalent input spellings select the same published row.
            let i = declarations
                .iter()
                .position(|op| op == &d)
                .unwrap_or_else(|| {
                    declarations.push(d);
                    declarations.len() - 1
                });
            if !index_literals {
                continue;
            }
            let i = u32::try_from(i).ok()?;
            match v {
                exact_plan::Value::Option(None) => none = i,
                exact_plan::Value::Number(n) => self.numbers.push((n.to_bits(), i)),
                s => {
                    let raw = s.as_str()?;
                    words.insert(raw, i);
                    if let Some(resolved) = crate::theme::fixed_literal(p, raw) {
                        words.entry(resolved).or_insert(i);
                    }
                }
            }
        }
        for (word, i) in words {
            self.text.push_str(word);
            self.strings.push((self.text.len().try_into().ok()?, i));
        }
        let ops: Vec<Op> = declarations
            .into_iter()
            .map(Op::from)
            .collect::<Option<_>>()?;
        Some((
            Choices {
                none,
                ops: ops_start..ops_start.checked_add(u32::try_from(ops.len()).ok()?)?,
                num_len: u32::try_from(self.numbers.len() - num_start).ok()?,
                num_start: u32::try_from(num_start).ok()?,
                str_start: u32::try_from(str_start).ok()?,
                str_len: u32::try_from(self.strings.len() - str_start).ok()?,
            },
            ops,
        ))
    }
}
