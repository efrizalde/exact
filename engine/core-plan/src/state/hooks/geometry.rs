use super::*;
use exact_plan::Stdlib;

type Rect = [f64; 4];

#[derive(Default)]
pub(in crate::state) struct Geometry {
    pub(super) frames: BTreeMap<String, Rect>,
    /// Only boxes whose visible bounds differ from layout need an entry.
    pub(super) transformed: BTreeMap<String, Rect>,
    #[cfg(any(exact_mac_selection, not(exact_core_product)))]
    editor_revision: u64,
    #[cfg(any(exact_mac_selection, not(exact_core_product)))]
    selection: Option<Box<(u32, String, [u32; 2], Rect)>>,
}

impl Geometry {
    #[cfg(any(exact_mac_selection, not(exact_core_product)))]
    fn observe(
        &mut self,
        revision: u64,
        node: u32,
        range: Option<(String, [u32; 2], Rect)>,
    ) -> bool {
        if revision <= self.editor_revision {
            return false;
        }
        self.editor_revision = revision;
        if let Some((id, offsets, rect)) = range {
            self.selection = Some(Box::new((node, id, offsets, rect)));
        } else if self.selection.as_ref().is_some_and(|frame| frame.0 == node) {
            self.selection = None;
        }
        true
    }

    pub(in crate::state) fn read(
        &self,
        op: Stdlib,
        args: &[Value],
        pc: usize,
    ) -> Result<Value, Trap> {
        let mismatch = Trap::TypeMismatch {
            pc,
            op: Opcode::Call,
        };
        let rect = match (op, args) {
            (Stdlib::Frame | Stdlib::Measure, [id]) => {
                let id = id.as_str().ok_or(mismatch)?;
                let visible = matches!(op, Stdlib::Frame).then(|| self.transformed.get(id));
                visible.flatten().or_else(|| self.frames.get(id)).copied()
            }
            #[cfg(any(exact_mac_selection, not(exact_core_product)))]
            (Stdlib::RangeFrame, [id, Value::Number(a), Value::Number(b)]) => self
                .selection
                .as_deref()
                .and_then(|(_, owner, [start, end], rect)| {
                    (id.as_str()? == owner
                        && *a >= 0.
                        && *b >= 0.
                        && a.trunc() == f64::from(*start)
                        && b.trunc() == f64::from(*end))
                    .then_some(*rect)
                }),
            _ => return Err(mismatch),
        };
        Ok(geometry_record(rect))
    }
}

pub fn geometry_record(rect: Option<Rect>) -> Value {
    let [x, y, w, h] = rect.unwrap_or_default().map(Value::Number);
    let unavailable = Value::Bool(rect.is_none());
    Value::record(vec![x, y, w, h, Value::Bool(false), unavailable])
}

#[cfg(any(exact_mac_selection, not(exact_core_product)))]
impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub fn observe_selection(
        &mut self,
        revision: u64,
        node: u32,
        range: Option<(String, [u32; 2], Rect)>,
    ) -> bool {
        self.state
            .as_mut()
            .is_some_and(|state| state.geometry_frames.observe(revision, node, range))
    }

    pub fn forget_selection_frame(&mut self) {
        if let Some(state) = self.state.as_mut() {
            state.geometry_frames.selection = None;
        }
    }
}

#[cfg(all(test, any(exact_mac_selection, not(exact_core_product))))]
mod tests;
