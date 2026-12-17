//! A direct, stateless style leaf keeps the fields whose only inputs
//! are its unchanged item and position in the collection (LLP 1190 C9.2).
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;

pub struct Styles<'a> {
    region: u32,
    fields: &'a [(Field, (BindingsId, Body))],
    dynamic: Vec<usize>,
    scratch: exact_core_eval::Scratch,
}

impl Forest {
    /// True if only the item and its ordinal can affect a field.
    pub fn invariant(body: &[u8]) -> bool {
        let mut r = exact_plan::bytes::Reader::new(body);
        while let Ok((op, arg)) = exact_core_eval::instruction(&mut r) {
            match op {
                Opcode::Number
                | Opcode::Str
                | Opcode::Bool
                | Opcode::None
                | Opcode::Unit
                | Opcode::Field
                | Opcode::Add
                | Opcode::Sub
                | Opcode::Mul
                | Opcode::Div
                | Opcode::Neg
                | Opcode::Rem => (),
                Opcode::LoadItem | Opcode::LoadIndex if arg[0] == 0 => (),
                Opcode::Return => return r.is_empty(),
                _ => return false,
            }
        }
        false
    }

    pub fn retained_styles(&self, region: u32, p: &Plan) -> Option<Styles<'_>> {
        let arm = p.regions.get(region as usize)?.arms.iter().next()?.0;
        let [(_, Site::Node(id))] = self.tree.children(Group::Arm(arm)) else {
            return None;
        };
        if self.scoped(arm as usize)
            || !self.tree.children(Group::Node(*id)).is_empty()
            || !p.node(NodesId(*id)).handlers.is_empty()
            || !p.theme.is_empty()
        {
            return None;
        }
        let fields = self.nodes.fields(*id)?;
        let mut dynamic = Vec::new();
        let mut layout = false;
        for (i, (field, (bid, _))) in fields.iter().enumerate() {
            if !matches!(field, Field::Style(..) | Field::HostStyle(_)) {
                return None;
            }
            if !Self::invariant(p.code(p.binding(*bid).expr)) {
                layout |= matches!(field, Field::Style(..));
                dynamic.push(i);
            }
        }
        layout.then_some(Styles {
            region,
            fields,
            dynamic,
            scratch: exact_core_eval::Scratch::default(),
        })
    }
}

impl Styles<'_> {
    /// Prepare once when a presenter requests projected positions.
    pub fn row_numbers(&self, p: &Plan) -> Vec<(BindingsId, exact_core_eval::RowNumber)> {
        self.dynamic
            .iter()
            .filter_map(|&i| {
                let (id, body) = &self.fields[i].1;
                let number = exact_core_eval::row_number(p.code(p.binding(*id).expr), body)?;
                Some((*id, number))
            })
            .collect()
    }

    /// Numeric changes preserve the receipt for the row's rendered bytes.
    /// A different representation needs the ordinary render and budget check.
    pub fn refresh(
        &mut self,
        p: &Plan,
        scope: &mut dyn Scope,
        item: &Value,
        index: usize,
        fields: &[(Field, Option<Value>)],
        values: &mut Vec<f64>,
        numbers: &[(BindingsId, exact_core_eval::RowNumber)],
    ) -> Result<bool, Trap> {
        if fields.len() != self.fields.len() {
            return Ok(false);
        }
        let mut frame = super::super::Item::row(scope, Some(self.region), item, index);
        for &i in &self.dynamic {
            let (field, (bid, body)) = &self.fields[i];
            if fields[i].0 != *field || !matches!(fields[i].1, Some(Value::Number(_))) {
                return Ok(false);
            }
            let value = match numbers.iter().find(|(id, _)| id == bid) {
                Some((_, number)) => number(p, &mut frame, item),
                None => self.scratch.run(body, p, &mut frame),
            }
            .map_err(|e| e.at(ReadSite::Binding(*bid)))?;
            let Value::Number(number) = exact_core_eval::one_nan(value) else {
                return Ok(false);
            };
            values.push(number);
        }
        Ok(true)
    }

    /// The order of the numbers appended by each successful refresh.
    pub fn bindings(&self) -> impl ExactSizeIterator<Item = (usize, Field)> + '_ {
        self.dynamic.iter().map(|&i| (i, self.fields[i].0))
    }
}
