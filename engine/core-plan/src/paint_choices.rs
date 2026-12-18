//! Each closed binding has a sorted slice of the shared key buffers.
//! Text is stored verbatim, including aliases that are substrings of theme values.
use super::*;
use core::ops::Range;

pub(super) struct Choices {
    none: Option<u32>,
    numbers: Range<usize>,
    strings: Range<usize>,
}

#[derive(Default)]
pub(super) struct Keys {
    numbers: Vec<(u64, u32)>,
    strings: Vec<(u32, u32)>,
    text: String,
}

impl Keys {
    pub(super) fn compact(&mut self) {
        self.numbers.shrink_to_fit();
        self.strings.shrink_to_fit();
        self.text.shrink_to_fit();
    }
    pub(super) fn number(&self, range: &Choices, n: f64) -> Option<u32> {
        let numbers = &self.numbers[range.numbers.clone()];
        let at = numbers.binary_search_by_key(&n.to_bits(), |e| e.0).ok()?;
        Some(numbers[at].1)
    }
    pub(super) fn string(&self, range: &Choices, s: &str) -> Option<u32> {
        let mut indices = range.strings.clone();
        while !indices.is_empty() {
            let i = indices.start + indices.len() / 2;
            let start = if i == 0 { 0 } else { self.strings[i - 1].0 };
            let (end, index) = self.strings[i];
            match self.text[start as usize..end as usize].cmp(s) {
                core::cmp::Ordering::Less => indices.start = i + 1,
                core::cmp::Ordering::Greater => indices.end = i,
                core::cmp::Ordering::Equal => return Some(index),
            }
        }
        None
    }
    pub(super) fn index(&self, range: &Choices, value: &exact_plan::Value) -> Option<u32> {
        match value {
            exact_plan::Value::Option(None) => range.none,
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
    ) -> Option<(Choices, Vec<Op>)> {
        let mut none = None;
        let numbers = self.numbers.len();
        let strings = self.strings.len();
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
                exact_plan::Value::Option(None) => none = Some(i),
                exact_plan::Value::Number(n) => {
                    self.numbers.push((n.to_bits(), i));
                }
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
        Some((
            Choices {
                none,
                numbers: numbers..self.numbers.len(),
                strings: strings..self.strings.len(),
            },
            declarations
                .into_iter()
                .map(Op::from)
                .collect::<Option<_>>()?,
        ))
    }
}
