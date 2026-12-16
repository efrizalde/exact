//! Direct canonical `exact_plan::Value` bytes <-> `ibex3` VM heap crossing (`LLP 1208` D2).
//!
//! - Decodes canonical `exact_plan::Value` argument bytes (`tag 6` list) straight onto `ibex3`'s
//!   VM heap without building intermediate Rust `exact_plan::Value` trees.
//! - Reads JS replies directly into canonical `exact_plan::Value` bytes using ordinary
//!   ECMAScript `[[Get]]` (`ibex_vm::object::get_prop_result`), honoring getters, `Proxy` traps,
//!   prototype chains, and `LLP 1198.001` D2 declared-order reads without enumerating `ownKeys`
//!   in release builds.

mod strings;

use exact_js_api::RuntimeFault;
use exact_js_value::Shape;
use exact_plan::bytes::MAX_COUNT;
use exact_plan::{Plan, TypeKind, TypesId, Value as PlanValue};
use ibex_heap::{ArrayCell, CellHeader, CellKind, ElementsKind, ObjectCell};
use ibex_value::Value as JsValue;
use ibex_vm::object::{
    alloc_array, alloc_object_with_proto, array_get, array_has, array_len, array_push,
    get_prop_result, prototype_of, put_own_prop_unchecked,
};
use ibex_vm::Vm;

const MAX_DEPTH: usize = 64;
const RESERVE: usize = 1024;
const DEADLINE_POLL_MASK: usize = 1023;
const MAX_PROTO_CHAIN_HOPS: usize = 1024;

/// Failure returned while decoding a JS reply against its declared `Shape`.
#[derive(Debug)]
pub(crate) enum ReplyDecodeErr {
    /// Declared shape / non-finite number mismatch (can be routed to `refuse_shape`).
    Shape(String),
    /// Runtime fault (OOM, timeout, or JS exception thrown by a getter / Proxy trap).
    Fault(RuntimeFault),
}

// ============================================================================
// Inbound: exact_plan::Value (or canonical bytes) -> ibex3 VM heap
// ============================================================================

/// Convert `&[exact_plan::Value]` directly into rooted `ibex_value::Value`s on `vm`.
pub(crate) fn encode_plan_args_to_vm(
    vm: &mut Vm,
    args: &[PlanValue],
    shapes: Option<&[Shape]>,
) -> Result<Vec<JsValue>, RuntimeFault> {
    if let Some(s) = shapes {
        if s.len() != args.len() {
            return Err(RuntimeFault::BadArguments {
                detail: format!("expected {} arguments, got {}", s.len(), args.len()),
            });
        }
    }
    let saved = vm.roots.handles.len();
    for (i, arg) in args.iter().enumerate() {
        let shape = shapes.and_then(|s| s.get(i));
        match plan_value_to_js(vm, arg, shape, 1) {
            Ok(v) => {
                vm.push_root(v);
            }
            Err(fault) => {
                vm.pop_roots(saved);
                return Err(fault);
            }
        }
    }
    let out: Vec<JsValue> = (0..args.len()).map(|i| vm.root_at(saved + i)).collect();
    vm.pop_roots(saved);
    Ok(out)
}

fn plan_value_to_js(
    vm: &mut Vm,
    val: &PlanValue,
    shape: Option<&Shape>,
    depth: usize,
) -> Result<JsValue, RuntimeFault> {
    if depth > MAX_DEPTH {
        return Err(RuntimeFault::BadArguments {
            detail: "argument nests deeper than 64".into(),
        });
    }
    match (val, shape) {
        (PlanValue::Number(n), None | Some(Shape::Number)) => {
            if !n.is_finite() {
                return Err(RuntimeFault::BadArguments {
                    detail: "non-finite number argument".into(),
                });
            }
            Ok(JsValue::from_f64(*n))
        }
        (PlanValue::Bool(b), None | Some(Shape::Bool)) => Ok(JsValue::from_bool(*b)),
        (PlanValue::HeapStr(_) | PlanValue::InlineStr(_), None | Some(Shape::String)) => {
            let s = val.as_str().expect("string variant");
            ibex_seam::intern_host_string(vm, s).map_err(|_| RuntimeFault::MemoryLimitExceeded {
                limit_bytes: vm.heap.max_heap_bytes,
            })
        }
        (PlanValue::Unit, None | Some(Shape::Unit))
        | (PlanValue::Option(None), None | Some(Shape::Option(_))) => Ok(JsValue::NULL),
        (PlanValue::Option(Some(inner)), Some(Shape::Option(inner_shape))) => {
            plan_value_to_js(vm, inner, Some(inner_shape), depth + 1)
        }
        (PlanValue::Option(Some(inner)), None) => plan_value_to_js(vm, inner, None, depth + 1),
        (PlanValue::List(items), None | Some(Shape::List(_))) => {
            let elem_shape = match shape {
                Some(Shape::List(inner)) => Some(inner.as_ref()),
                _ => None,
            };
            let arr_ptr = alloc_array(vm, items.len().min(RESERVE), ElementsKind::PackedValues)
                .map_err(|_| RuntimeFault::MemoryLimitExceeded {
                    limit_bytes: vm.heap.max_heap_bytes,
                })?;
            let r_arr = vm.push_root(JsValue::from_object(arr_ptr));
            for item in items.iter() {
                let v = match plan_value_to_js(vm, item, elem_shape, depth + 1) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(r_arr);
                        return Err(e);
                    }
                };
                let ptr = vm.root_at(r_arr).as_ptr().unwrap();
                if array_push(vm, ptr, v).is_err() {
                    vm.pop_roots(r_arr);
                    return Err(RuntimeFault::MemoryLimitExceeded {
                        limit_bytes: vm.heap.max_heap_bytes,
                    });
                }
            }
            let out = vm.root_at(r_arr);
            vm.pop_roots(r_arr);
            Ok(out)
        }
        (PlanValue::Record(fields), Some(Shape::Record(named))) => {
            if fields.len() != named.len() {
                return Err(RuntimeFault::BadArguments {
                    detail: format!(
                        "expected {} record slots, got {}",
                        named.len(),
                        fields.len()
                    ),
                });
            }
            let obj_ptr = alloc_object_with_proto(
                vm,
                vm.roots.intrinsics.object_proto,
                named.len().min(u16::MAX as usize) as u16,
            )
            .map_err(|_| RuntimeFault::MemoryLimitExceeded {
                limit_bytes: vm.heap.max_heap_bytes,
            })?;
            let r_obj = vm.push_root(JsValue::from_object(obj_ptr));
            for (field_val, (name, field_shape)) in fields.iter().zip(named) {
                let v = match plan_value_to_js(vm, field_val, Some(field_shape), depth + 1) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(r_obj);
                        return Err(e);
                    }
                };
                let r_v = vm.push_root(v);
                let atom = vm.roots.atoms.intern(name);
                let ptr = vm.root_at(r_obj).as_ptr().unwrap();
                let v_live = vm.root_at(r_v);
                vm.pop_roots(r_v);
                if put_own_prop_unchecked(vm, ptr, atom, v_live).is_err() {
                    vm.pop_roots(r_obj);
                    return Err(RuntimeFault::MemoryLimitExceeded {
                        limit_bytes: vm.heap.max_heap_bytes,
                    });
                }
            }
            let out = vm.root_at(r_obj);
            vm.pop_roots(r_obj);
            Ok(out)
        }
        (PlanValue::Record(fields), None) => {
            let arr_ptr = alloc_array(vm, fields.len().min(RESERVE), ElementsKind::PackedValues)
                .map_err(|_| RuntimeFault::MemoryLimitExceeded {
                    limit_bytes: vm.heap.max_heap_bytes,
                })?;
            let r_arr = vm.push_root(JsValue::from_object(arr_ptr));
            for field in fields.iter() {
                let v = match plan_value_to_js(vm, field, None, depth + 1) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(r_arr);
                        return Err(e);
                    }
                };
                let ptr = vm.root_at(r_arr).as_ptr().unwrap();
                if array_push(vm, ptr, v).is_err() {
                    vm.pop_roots(r_arr);
                    return Err(RuntimeFault::MemoryLimitExceeded {
                        limit_bytes: vm.heap.max_heap_bytes,
                    });
                }
            }
            let out = vm.root_at(r_arr);
            vm.pop_roots(r_arr);
            Ok(out)
        }
        (_, Some(expected)) => Err(RuntimeFault::BadArguments {
            detail: format!("argument does not match expected shape {expected:?}"),
        }),
    }
}

/// Check the argument frame before evaluating or restoring the module.
pub(crate) fn validate_plan_list_bytes(bytes: &[u8]) -> Result<(), RuntimeFault> {
    let mut reader = PlanBytesReader(bytes);
    let count = reader.read_list_len()?;
    for _ in 0..count {
        reader.skip_value(1)?;
    }
    reader.finish()
}

/// Validate canonical `exact_plan::Value::List` argument bytes directly against `plan` and
/// `params` in one zero-allocation streaming pass (`LLP 1208` D2, `LLP 1208.001` D2):
/// matches `exact_plan::Value::from_bytes` framing and `Value::conforms` typing (including
/// Contract string-literal enum membership and `plan.list_length_violation`).
pub(crate) fn validate_plan_args_bytes(
    bytes: &[u8],
    plan: &Plan,
    params: &[TypesId],
) -> Result<(), RuntimeFault> {
    let bad_list = || RuntimeFault::BadArguments {
        detail: format!("pass one plan list with {} arguments", params.len()),
    };
    let mut reader = PlanBytesReader(bytes);
    let count = reader.read_list_len().map_err(|_| bad_list())?;
    if count != params.len() {
        return Err(bad_list());
    }
    for (index, &ty) in params.iter().enumerate() {
        reader
            .validate_conforms(plan, ty, 1)
            .map_err(|err| match err {
                ArgBytesErr::Framing => bad_list(),
                ArgBytesErr::TypeMismatch => RuntimeFault::BadArguments {
                    detail: format!("argument {} must match its declared plan type", index + 1),
                },
            })?;
    }
    reader.finish().map_err(|_| bad_list())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArgBytesErr {
    Framing,
    TypeMismatch,
}

/// Decode canonical `exact_plan::Value` bytes (expecting a top-level `Value::List`, tag `6`)
/// directly onto `ibex3`'s VM heap — zero intermediate `exact_plan::Value` allocations!
pub(crate) fn decode_plan_bytes_args_to_vm(
    vm: &mut Vm,
    bytes: &[u8],
    shapes: Option<&[Shape]>,
) -> Result<Vec<JsValue>, RuntimeFault> {
    let mut r = PlanBytesReader(bytes);
    let count = r.read_list_len()?;
    if let Some(s) = shapes {
        if s.len() != count {
            return Err(RuntimeFault::BadArguments {
                detail: format!("expected {} arguments, got {count}", s.len()),
            });
        }
    }
    let saved = vm.roots.handles.len();
    for i in 0..count {
        let shape = shapes.and_then(|s| s.get(i));
        match r.decode_to_js(vm, shape, 1) {
            Ok(v) => {
                vm.push_root(v);
            }
            Err(e) => {
                vm.pop_roots(saved);
                return Err(e);
            }
        }
    }
    if let Err(fault) = r.finish() {
        vm.pop_roots(saved);
        return Err(fault);
    }
    let out: Vec<JsValue> = (0..count).map(|i| vm.root_at(saved + i)).collect();
    vm.pop_roots(saved);
    Ok(out)
}

struct PlanBytesReader<'a>(&'a [u8]);

impl<'a> PlanBytesReader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], RuntimeFault> {
        let (head, rest) =
            self.0
                .split_at_checked(n)
                .ok_or_else(|| RuntimeFault::BadArguments {
                    detail: "truncated plan argument bytes".into(),
                })?;
        self.0 = rest;
        Ok(head)
    }

    fn read_u8(&mut self) -> Result<u8, RuntimeFault> {
        Ok(self.take(1)?[0])
    }

    fn read_u32(&mut self) -> Result<u32, RuntimeFault> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes(b.try_into().unwrap()))
    }

    /// Match `exact_plan::bytes::Reader::count`: bound any announced collection length against
    /// `MAX_COUNT` (64 Mi) and the remaining byte length BEFORE allocating on the VM heap.
    fn read_count(&mut self) -> Result<usize, RuntimeFault> {
        let n = self.read_u32()? as usize;
        if n > MAX_COUNT || n > self.0.len() {
            return Err(RuntimeFault::BadArguments {
                detail: format!("argument collection count {n} exceeds remaining bytes"),
            });
        }
        Ok(n)
    }

    fn read_number(&mut self) -> Result<f64, RuntimeFault> {
        let b = self.take(8)?;
        let number = f64::from_le_bytes(b.try_into().unwrap());
        if !number.is_finite() {
            return Err(RuntimeFault::BadArguments {
                detail: "non-finite number argument".into(),
            });
        }
        Ok(number)
    }

    fn read_str(&mut self) -> Result<&'a str, RuntimeFault> {
        let len = self.read_count()?;
        std::str::from_utf8(self.take(len)?).map_err(|_| RuntimeFault::BadArguments {
            detail: "invalid UTF-8 string argument".into(),
        })
    }

    fn read_list_len(&mut self) -> Result<usize, RuntimeFault> {
        if self.read_u8()? != 6 {
            return Err(RuntimeFault::BadArguments {
                detail: "arguments are not one plan list value".into(),
            });
        }
        self.read_count()
    }

    fn read_value_tag(&mut self, depth: usize) -> Result<u8, RuntimeFault> {
        if depth > MAX_DEPTH {
            return Err(RuntimeFault::BadArguments {
                detail: "argument nests deeper than 64".into(),
            });
        }
        self.read_u8()
    }

    fn skip_value(&mut self, depth: usize) -> Result<(), RuntimeFault> {
        match self.read_value_tag(depth)? {
            0 => self.read_number().map(|_| ()),
            1 => self.read_u8().map(|_| ()),
            2 => self.read_str().map(|_| ()),
            3 | 4 => Ok(()),
            5 => self.skip_value(depth + 1),
            6 | 7 => {
                let len = self.read_count()?;
                for _ in 0..len {
                    self.skip_value(depth + 1)?;
                }
                Ok(())
            }
            tag => Err(RuntimeFault::BadArguments {
                detail: format!("unknown argument value tag {tag}"),
            }),
        }
    }

    fn validate_conforms(
        &mut self,
        plan: &Plan,
        ty: TypesId,
        depth: usize,
    ) -> Result<(), ArgBytesErr> {
        if depth > MAX_DEPTH {
            return Err(ArgBytesErr::Framing);
        }
        let tag = self.read_u8().map_err(|_| ArgBytesErr::Framing)?;
        let row = plan.type_(ty);
        match (row.kind, tag) {
            (TypeKind::Number, 0) => self
                .read_number()
                .map(|_| ())
                .map_err(|_| ArgBytesErr::Framing),
            (TypeKind::Bool, 1) => self.read_u8().map(|_| ()).map_err(|_| ArgBytesErr::Framing),
            (TypeKind::String, 2) => {
                let text = self.read_str().map_err(|_| ArgBytesErr::Framing)?;
                if row.fields.is_empty()
                    || row
                        .fields
                        .iter()
                        .any(|field| plan.str(plan.field(field).name) == text)
                {
                    Ok(())
                } else {
                    Err(ArgBytesErr::TypeMismatch)
                }
            }
            (TypeKind::Unit, 3) | (TypeKind::Option, 4) => Ok(()),
            (TypeKind::Option, 5) => {
                let elem = row.elem.ok_or(ArgBytesErr::TypeMismatch)?;
                self.validate_conforms(plan, elem, depth + 1)
            }
            (TypeKind::List, 6) => {
                let count = self.read_count().map_err(|_| ArgBytesErr::Framing)?;
                let elem = row.elem.ok_or(ArgBytesErr::TypeMismatch)?;
                if plan.list_length_violation(ty, count).is_some() {
                    return Err(ArgBytesErr::TypeMismatch);
                }
                for _ in 0..count {
                    self.validate_conforms(plan, elem, depth + 1)?;
                }
                Ok(())
            }
            (TypeKind::Record, 7) => {
                let count = self.read_count().map_err(|_| ArgBytesErr::Framing)?;
                if count != row.fields.len as usize {
                    return Err(ArgBytesErr::TypeMismatch);
                }
                for field in row.fields.iter() {
                    self.validate_conforms(plan, plan.field(field).ty, depth + 1)?;
                }
                Ok(())
            }
            (_, 0..=7) => Err(ArgBytesErr::TypeMismatch),
            (_, _) => Err(ArgBytesErr::Framing),
        }
    }

    fn finish(&self) -> Result<(), RuntimeFault> {
        if !self.0.is_empty() {
            return Err(RuntimeFault::BadArguments {
                detail: format!("trailing {} bytes in argument list", self.0.len()),
            });
        }
        Ok(())
    }

    fn decode_to_js(
        &mut self,
        vm: &mut Vm,
        shape: Option<&Shape>,
        depth: usize,
    ) -> Result<JsValue, RuntimeFault> {
        let tag = self.read_value_tag(depth)?;
        match (tag, shape) {
            (0, None | Some(Shape::Number)) => Ok(JsValue::from_f64(self.read_number()?)),
            (1, None | Some(Shape::Bool)) => Ok(JsValue::from_bool(self.read_u8()? != 0)),
            (2, None | Some(Shape::String)) => ibex_seam::intern_host_string(vm, self.read_str()?)
                .map_err(|_| RuntimeFault::MemoryLimitExceeded {
                    limit_bytes: vm.heap.max_heap_bytes,
                }),
            (3, None | Some(Shape::Unit)) | (4, None | Some(Shape::Option(_))) => Ok(JsValue::NULL),
            (5, Some(Shape::Option(inner))) => self.decode_to_js(vm, Some(inner), depth + 1),
            (5, None) => self.decode_to_js(vm, None, depth + 1),
            (6, None | Some(Shape::List(_))) => {
                let elem_shape = match shape {
                    Some(Shape::List(inner)) => Some(inner.as_ref()),
                    _ => None,
                };
                let count = self.read_count()?;
                let arr_ptr = alloc_array(vm, count.min(RESERVE), ElementsKind::PackedValues)
                    .map_err(|_| RuntimeFault::MemoryLimitExceeded {
                        limit_bytes: vm.heap.max_heap_bytes,
                    })?;
                let r_arr = vm.push_root(JsValue::from_object(arr_ptr));
                for _ in 0..count {
                    let v = match self.decode_to_js(vm, elem_shape, depth + 1) {
                        Ok(v) => v,
                        Err(e) => {
                            vm.pop_roots(r_arr);
                            return Err(e);
                        }
                    };
                    let ptr = vm.root_at(r_arr).as_ptr().unwrap();
                    if array_push(vm, ptr, v).is_err() {
                        vm.pop_roots(r_arr);
                        return Err(RuntimeFault::MemoryLimitExceeded {
                            limit_bytes: vm.heap.max_heap_bytes,
                        });
                    }
                }
                let out = vm.root_at(r_arr);
                vm.pop_roots(r_arr);
                Ok(out)
            }
            (7, Some(Shape::Record(named))) => {
                let count = self.read_count()?;
                if count != named.len() {
                    return Err(RuntimeFault::BadArguments {
                        detail: format!("expected {} record slots, got {count}", named.len()),
                    });
                }
                let obj_ptr = alloc_object_with_proto(
                    vm,
                    vm.roots.intrinsics.object_proto,
                    named.len().min(u16::MAX as usize) as u16,
                )
                .map_err(|_| RuntimeFault::MemoryLimitExceeded {
                    limit_bytes: vm.heap.max_heap_bytes,
                })?;
                let r_obj = vm.push_root(JsValue::from_object(obj_ptr));
                for (name, field_shape) in named {
                    let v = match self.decode_to_js(vm, Some(field_shape), depth + 1) {
                        Ok(v) => v,
                        Err(e) => {
                            vm.pop_roots(r_obj);
                            return Err(e);
                        }
                    };
                    let r_v = vm.push_root(v);
                    let atom = vm.roots.atoms.intern(name);
                    let ptr = vm.root_at(r_obj).as_ptr().unwrap();
                    let v_live = vm.root_at(r_v);
                    vm.pop_roots(r_v);
                    if put_own_prop_unchecked(vm, ptr, atom, v_live).is_err() {
                        vm.pop_roots(r_obj);
                        return Err(RuntimeFault::MemoryLimitExceeded {
                            limit_bytes: vm.heap.max_heap_bytes,
                        });
                    }
                }
                let out = vm.root_at(r_obj);
                vm.pop_roots(r_obj);
                Ok(out)
            }
            (7, None) => {
                let count = self.read_count()?;
                let arr_ptr = alloc_array(vm, count.min(RESERVE), ElementsKind::PackedValues)
                    .map_err(|_| RuntimeFault::MemoryLimitExceeded {
                        limit_bytes: vm.heap.max_heap_bytes,
                    })?;
                let r_arr = vm.push_root(JsValue::from_object(arr_ptr));
                for _ in 0..count {
                    let v = match self.decode_to_js(vm, None, depth + 1) {
                        Ok(v) => v,
                        Err(e) => {
                            vm.pop_roots(r_arr);
                            return Err(e);
                        }
                    };
                    let ptr = vm.root_at(r_arr).as_ptr().unwrap();
                    if array_push(vm, ptr, v).is_err() {
                        vm.pop_roots(r_arr);
                        return Err(RuntimeFault::MemoryLimitExceeded {
                            limit_bytes: vm.heap.max_heap_bytes,
                        });
                    }
                }
                let out = vm.root_at(r_arr);
                vm.pop_roots(r_arr);
                Ok(out)
            }
            _ => Err(RuntimeFault::BadArguments {
                detail: format!("argument tag {tag} does not match expected shape {shape:?}"),
            }),
        }
    }
}

// ============================================================================
// Outbound: ibex3 VM heap -> canonical exact_plan::Value bytes
// ============================================================================

/// Encode a JS return value directly into canonical `exact_plan::Value` bytes using
/// ordinary ECMAScript `[[Get]]` semantics (`LLP 1198.001` D2), bounded by `max_reply_bytes`,
/// `exact_plan::bytes::MAX_COUNT`, and the VM's deadline and fuel budget.
pub(crate) fn encode_js_reply_to_plan_bytes(
    vm: &mut Vm,
    val: JsValue,
    shape: Option<&Shape>,
    max_reply_bytes: usize,
    #[cfg(debug_assertions)] diagnostic: Option<&mut String>,
) -> Result<Vec<u8>, ReplyDecodeErr> {
    let mut out = ReplyWriter::new(max_reply_bytes);
    encode_reply(
        vm,
        val,
        shape,
        &mut out,
        #[cfg(debug_assertions)]
        diagnostic,
    )?;
    Ok(out.out)
}

fn encode_reply(
    vm: &mut Vm,
    val: JsValue,
    shape: Option<&Shape>,
    out: &mut ReplyWriter,
    #[cfg(debug_assertions)] mut diagnostic: Option<&mut String>,
) -> Result<(), ReplyDecodeErr> {
    out.charge(vm, 1)?;
    write_js_value(
        vm,
        val,
        shape,
        0,
        out,
        #[cfg(debug_assertions)]
        &mut diagnostic,
    )?;
    out.finish(vm, 1)
}

fn min_elem_bytes(shape: Option<&Shape>) -> usize {
    match shape {
        Some(Shape::Number) => 9,
        Some(Shape::Bool) => 2,
        Some(Shape::String | Shape::List(_) | Shape::Record(_)) => 5,
        Some(Shape::Unit | Shape::Option(_)) | None => 1,
    }
}

struct ReplyWriter {
    out: Vec<u8>,
    limit_bytes: usize,
    /// Fuel charges metered so far.
    steps: usize,
    /// Units metered under a wall deadline and not yet charged to the VM.
    pending_fuel: u64,
    /// Charges that reached the VM; each reads the clock when a deadline is set.
    #[cfg(test)]
    vm_charges: usize,
}

impl ReplyWriter {
    fn new(limit_bytes: usize) -> Self {
        Self {
            out: Vec::with_capacity(64.min(limit_bytes)),
            limit_bytes,
            steps: 0,
            pending_fuel: 0,
            #[cfg(test)]
            vm_charges: 0,
        }
    }

    /// Meter `units` of reply fuel. Without a wall deadline each charge reaches the VM at
    /// once, so fuel-only containment stops at the exact value. With a deadline the VM's fuel
    /// is unlimited and a charge only reads the clock, so units accumulate and reach the VM
    /// every `DEADLINE_POLL_MASK + 1` steps.
    fn charge(&mut self, vm: &mut Vm, units: u64) -> Result<(), ReplyDecodeErr> {
        self.steps += 1;
        if vm.deadline().is_none() {
            return self.charge_vm(vm, units);
        }
        self.pending_fuel = self.pending_fuel.saturating_add(units);
        if (self.steps & DEADLINE_POLL_MASK) == 0 {
            let pending = std::mem::take(&mut self.pending_fuel);
            return self.charge_vm(vm, pending);
        }
        Ok(())
    }

    /// Charge whatever is still pending, plus `units`, in either mode.
    fn finish(&mut self, vm: &mut Vm, units: u64) -> Result<(), ReplyDecodeErr> {
        let pending = std::mem::take(&mut self.pending_fuel);
        self.charge_vm(vm, pending.saturating_add(units))
    }

    fn charge_vm(&mut self, vm: &mut Vm, units: u64) -> Result<(), ReplyDecodeErr> {
        #[cfg(test)]
        {
            self.vm_charges += 1;
        }
        vm.charge_runtime_fuel(units)
            .map_err(|_| ReplyDecodeErr::Fault(RuntimeFault::TurnTimeout { timeout_ms: 0 }))
    }

    #[inline]
    fn check_additional(&self, additional: usize) -> Result<(), ReplyDecodeErr> {
        if self
            .out
            .len()
            .checked_add(additional)
            .is_none_or(|total| total > self.limit_bytes)
        {
            return Err(ReplyDecodeErr::Fault(RuntimeFault::MemoryLimitExceeded {
                limit_bytes: self.limit_bytes,
            }));
        }
        Ok(())
    }

    fn make_room(&mut self, additional: usize) -> Result<(), ReplyDecodeErr> {
        self.check_additional(additional)?;
        let len = self.out.len();
        let cap = self.out.capacity();
        if len + additional > cap {
            let next_cap = (len + additional)
                .max(cap.saturating_mul(2))
                .min(self.limit_bytes);
            self.out.try_reserve_exact(next_cap - len).map_err(|_| {
                ReplyDecodeErr::Fault(RuntimeFault::MemoryLimitExceeded {
                    limit_bytes: self.limit_bytes,
                })
            })?;
        }
        Ok(())
    }

    #[inline]
    fn push(&mut self, b: u8) -> Result<(), ReplyDecodeErr> {
        self.make_room(1)?;
        self.out.push(b);
        Ok(())
    }

    #[inline]
    fn extend(&mut self, slice: &[u8]) -> Result<(), ReplyDecodeErr> {
        self.make_room(slice.len())?;
        self.out.extend_from_slice(slice);
        Ok(())
    }

    #[inline]
    fn check_collection_budget(
        &self,
        len: usize,
        elem_min_bytes: usize,
    ) -> Result<(), ReplyDecodeErr> {
        if len > MAX_COUNT {
            return Err(ReplyDecodeErr::Fault(RuntimeFault::MemoryLimitExceeded {
                limit_bytes: self.limit_bytes,
            }));
        }
        let min_bytes = len
            .checked_mul(elem_min_bytes)
            .and_then(|payload| payload.checked_add(5));
        match min_bytes {
            Some(bytes) => self.check_additional(bytes),
            None => Err(ReplyDecodeErr::Fault(RuntimeFault::MemoryLimitExceeded {
                limit_bytes: self.limit_bytes,
            })),
        }
    }
}

fn is_js_array(vm: &Vm, val: JsValue) -> bool {
    let Some(ptr) = val.as_ptr() else {
        return false;
    };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    hdr.kind() == Some(CellKind::Array)
}

#[cfg(debug_assertions)]
fn is_plain_object_for_diag(vm: &Vm, val: JsValue) -> bool {
    let Some(ptr) = val.as_ptr() else {
        return false;
    };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    hdr.kind() == Some(CellKind::Object)
}

fn is_js_object_like(vm: &Vm, val: JsValue) -> bool {
    let Some(ptr) = val.as_ptr() else {
        return false;
    };
    let hdr = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    matches!(
        hdr.kind(),
        Some(CellKind::Object | CellKind::Proxy | CellKind::Closure | CellKind::NativeFn)
    )
}

fn write_reply_string(
    vm: &mut Vm,
    val: JsValue,
    out: &mut ReplyWriter,
) -> Result<(), ReplyDecodeErr> {
    let ptr = val.as_ptr().unwrap();
    let (_, _, units, _) = unsafe { ibex_vm::string::string_parts(&vm.heap, ptr) };
    out.charge(vm, u64::from(units))?;
    out.check_additional(5usize.saturating_add(units as usize))?;
    // Borrow only after charging the VM. Growing the reply cannot move the VM heap.
    let (raw, wide, _, _) = unsafe { ibex_vm::string::string_parts(&vm.heap, ptr) };
    if wide {
        out.write_utf16(raw)
    } else {
        out.write_latin1(raw)
    }
}

fn write_js_value(
    vm: &mut Vm,
    val: JsValue,
    shape: Option<&Shape>,
    depth: usize,
    out: &mut ReplyWriter,
    #[cfg(debug_assertions)] diagnostic: &mut Option<&mut String>,
) -> Result<(), ReplyDecodeErr> {
    if depth > MAX_DEPTH {
        return Err(ReplyDecodeErr::Shape("reply nests deeper than 64".into()));
    }
    out.charge(vm, 1)?;

    match shape {
        Some(Shape::Unit) => {
            if val.is_undefined() || val.is_null() {
                out.push(3)
            } else {
                Err(ReplyDecodeErr::Shape(
                    "expected unit (null/undefined)".into(),
                ))
            }
        }
        Some(Shape::Bool) => {
            if val.is_bool() {
                out.check_additional(2)?;
                out.push(1)?;
                out.push(u8::from(val.as_bool().unwrap()))
            } else {
                Err(ReplyDecodeErr::Shape("expected boolean".into()))
            }
        }
        Some(Shape::Number) => {
            if let Some(n) = val.as_f64() {
                if !n.is_finite() {
                    return Err(ReplyDecodeErr::Shape(
                        "non-finite number returned from JS".into(),
                    ));
                }
                out.check_additional(9)?;
                out.push(0)?;
                out.extend(&n.to_le_bytes())
            } else {
                Err(ReplyDecodeErr::Shape("expected number".into()))
            }
        }
        Some(Shape::String) => {
            if val.is_string() {
                write_reply_string(vm, val, out)
            } else {
                Err(ReplyDecodeErr::Shape("expected string".into()))
            }
        }
        Some(Shape::Option(inner)) => {
            if val.is_null() || val.is_undefined() {
                out.push(4)
            } else {
                out.push(5)?;
                write_js_value(
                    vm,
                    val,
                    Some(inner),
                    depth + 1,
                    out,
                    #[cfg(debug_assertions)]
                    diagnostic,
                )
            }
        }
        Some(Shape::List(inner)) => {
            if !is_js_array(vm, val) {
                return Err(ReplyDecodeErr::Shape("expected array".into()));
            }
            let len = array_len(vm, val.as_ptr().unwrap());
            out.check_collection_budget(len, min_elem_bytes(Some(inner)))?;
            let r_arr = vm.push_root(val);
            if let Err(e) = out
                .push(6)
                .and_then(|()| out.extend(&(len as u32).to_le_bytes()))
            {
                vm.pop_roots(r_arr);
                return Err(e);
            }
            for i in 0..len {
                if (i & DEADLINE_POLL_MASK) == 0 {
                    if let Err(e) = out.charge(vm, 1) {
                        vm.pop_roots(r_arr);
                        return Err(e);
                    }
                }
                let elem = match read_array_elem(vm, r_arr, i, out) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(r_arr);
                        return Err(e);
                    }
                };
                if let Err(e) = write_js_value(
                    vm,
                    elem,
                    Some(inner),
                    depth + 1,
                    out,
                    #[cfg(debug_assertions)]
                    diagnostic,
                ) {
                    vm.pop_roots(r_arr);
                    return Err(e);
                }
            }
            vm.pop_roots(r_arr);
            Ok(())
        }
        Some(Shape::Record(fields)) => {
            if !val.is_object() || is_js_array(vm, val) || !is_js_object_like(vm, val) {
                return Err(ReplyDecodeErr::Shape("expected record object".into()));
            }
            out.check_collection_budget(fields.len(), 1)?;
            let r_obj = vm.push_root(val);
            if let Err(e) = out
                .push(7)
                .and_then(|()| out.extend(&(fields.len() as u32).to_le_bytes()))
            {
                vm.pop_roots(r_obj);
                return Err(e);
            }
            for (idx, (name, field_shape)) in fields.iter().enumerate() {
                if (idx & DEADLINE_POLL_MASK) == 0 {
                    if let Err(e) = out.charge(vm, 1) {
                        vm.pop_roots(r_obj);
                        return Err(e);
                    }
                }
                let atom = vm.roots.atoms.intern(name);
                let live_obj = vm.root_at(r_obj);
                let prop = match get_prop_checked(vm, live_obj, atom) {
                    Ok(v) => v,
                    Err(e) => {
                        vm.pop_roots(r_obj);
                        return Err(e);
                    }
                };
                if let Err(e) = write_js_value(
                    vm,
                    prop,
                    Some(field_shape),
                    depth + 1,
                    out,
                    #[cfg(debug_assertions)]
                    diagnostic,
                ) {
                    vm.pop_roots(r_obj);
                    return Err(e);
                }
            }

            #[cfg(debug_assertions)]
            if let Some(diag) = diagnostic.as_deref_mut() {
                let live_obj = vm.root_at(r_obj);
                if is_plain_object_for_diag(vm, live_obj) {
                    let ptr = live_obj.as_ptr().unwrap();
                    let shape_id = unsafe {
                        (*(vm.heap.ptr_to_raw(ptr) as *const ibex_heap::ObjectCell))
                            .header
                            .extra
                    };
                    let own_keys: Vec<String> = vm
                        .shapes
                        .own_keys_in_order(shape_id)
                        .into_iter()
                        .filter(|(_, d)| (d.attrs & ibex_vm::shape::PROP_ENUMERABLE) != 0)
                        .map(|(a, _)| vm.roots.atoms.get_str(a).to_owned())
                        .collect();
                    for k in own_keys {
                        if !fields.iter().any(|(decl, _)| decl == &k) {
                            if !diag.is_empty() {
                                diag.push('\n');
                            }
                            diag.push_str(&format!("[warn] undeclared record field `{k}`"));
                        }
                    }
                }
            }

            vm.pop_roots(r_obj);
            Ok(())
        }
        None => {
            // Untyped fallback (no declared signature).
            if val.is_undefined() || val.is_null() {
                out.push(3)
            } else if val.is_bool() {
                out.check_additional(2)?;
                out.push(1)?;
                out.push(u8::from(val.as_bool().unwrap()))
            } else if let Some(n) = val.as_f64() {
                if !n.is_finite() {
                    return Err(ReplyDecodeErr::Shape(
                        "non-finite number returned from JS".into(),
                    ));
                }
                out.check_additional(9)?;
                out.push(0)?;
                out.extend(&n.to_le_bytes())
            } else if val.is_string() {
                write_reply_string(vm, val, out)
            } else if is_js_array(vm, val) {
                let len = array_len(vm, val.as_ptr().unwrap());
                out.check_collection_budget(len, min_elem_bytes(None))?;
                let r_arr = vm.push_root(val);
                if let Err(e) = out
                    .push(6)
                    .and_then(|()| out.extend(&(len as u32).to_le_bytes()))
                {
                    vm.pop_roots(r_arr);
                    return Err(e);
                }
                for i in 0..len {
                    if (i & DEADLINE_POLL_MASK) == 0 {
                        if let Err(e) = out.charge(vm, 1) {
                            vm.pop_roots(r_arr);
                            return Err(e);
                        }
                    }
                    let elem = match read_array_elem(vm, r_arr, i, out) {
                        Ok(v) => v,
                        Err(e) => {
                            vm.pop_roots(r_arr);
                            return Err(e);
                        }
                    };
                    if let Err(e) = write_js_value(
                        vm,
                        elem,
                        None,
                        depth + 1,
                        out,
                        #[cfg(debug_assertions)]
                        diagnostic,
                    ) {
                        vm.pop_roots(r_arr);
                        return Err(e);
                    }
                }
                vm.pop_roots(r_arr);
                Ok(())
            } else {
                Err(ReplyDecodeErr::Shape(
                    "untyped JS object requires a declared CallSignature".into(),
                ))
            }
        }
    }
}

fn map_vm_exc(vm: &mut Vm, exc: JsValue) -> ReplyDecodeErr {
    let facts = crate::exc_facts(vm, exc);
    if facts.timed_out {
        return ReplyDecodeErr::Fault(RuntimeFault::TurnTimeout { timeout_ms: 0 });
    }
    if facts.oom {
        return ReplyDecodeErr::Fault(RuntimeFault::MemoryLimitExceeded {
            limit_bytes: vm.heap.max_heap_bytes,
        });
    }
    ReplyDecodeErr::Fault(RuntimeFault::RuntimeError {
        detail: facts.msg,
        source_code: facts.source_code,
    })
}

fn get_prop_checked(vm: &mut Vm, obj: JsValue, atom: u32) -> Result<JsValue, ReplyDecodeErr> {
    get_prop_result(vm, obj, atom, None).map_err(|exc| map_vm_exc(vm, exc))
}

/// Format a non-negative array index into a stack buffer without heap allocation.
fn format_index(mut idx: usize, buf: &mut [u8; 20]) -> &str {
    if idx == 0 {
        buf[19] = b'0';
        return std::str::from_utf8(&buf[19..]).unwrap();
    }
    let mut pos = 20;
    while idx > 0 {
        pos -= 1;
        buf[pos] = b'0' + (idx % 10) as u8;
        idx /= 10;
    }
    std::str::from_utf8(&buf[pos..]).unwrap()
}

/// Read array index `idx` via dense fast path when no aux properties shadow it, falling back
/// to ordinary `[[Get]]` (`get_prop_result`) for interned sparse indices (`>= 1_000_000`),
/// own/inherited accessors, and prototype-chain dense arrays/exotics without interning absent
/// hole indices.
fn read_array_elem(
    vm: &mut Vm,
    r_arr: usize,
    idx: usize,
    out: &mut ReplyWriter,
) -> Result<JsValue, ReplyDecodeErr> {
    let arr_val = vm.root_at(r_arr);
    let ptr = arr_val.as_ptr().unwrap();
    let has_aux = unsafe {
        !(*(vm.heap.ptr_to_raw(ptr) as *const ArrayCell))
            .props
            .is_null()
    };
    if !has_aux && array_has(vm, ptr, idx) {
        return Ok(array_get(vm, ptr, idx));
    }
    let mut buf = [0u8; 20];
    let key = format_index(idx, &mut buf);
    if let Some(atom) = vm.roots.atoms.lookup(key) {
        return get_prop_checked(vm, arr_val, atom);
    }
    if array_has(vm, ptr, idx) {
        return Ok(array_get(vm, ptr, idx));
    }
    // `key` has never been interned, so no shape property or own/inherited accessor exists
    // under `key`. Walk the prototype chain for dense Array elements, TypedArrays, boxed
    // Strings, or Proxies without interning absent holes.
    let mut cur = unsafe { (*(vm.heap.ptr_to_raw(ptr) as *const ArrayCell)).proto };
    for _ in 0..MAX_PROTO_CHAIN_HOPS {
        if cur.is_null() {
            return Ok(JsValue::UNDEFINED);
        }
        out.charge(vm, 1)?;
        let raw = vm.heap.ptr_to_raw(cur);
        let hdr = unsafe { *(raw as *const CellHeader) };
        match hdr.kind() {
            Some(CellKind::Array) => {
                if array_has(vm, cur, idx) {
                    return Ok(array_get(vm, cur, idx));
                }
                cur = unsafe { (*(raw as *const ArrayCell)).proto };
            }
            Some(CellKind::Object) => {
                let next_proto = unsafe { (*(raw as *const ObjectCell)).proto };
                if let Some(prim) =
                    ibex_vm::es2024_ops::unbox_primitive(vm, JsValue::from_object(cur))
                {
                    if prim.is_string() {
                        match ibex_vm::string_ops::string_get_index(vm, prim.as_ptr().unwrap(), idx)
                        {
                            Ok(Some(ch)) => return Ok(ch),
                            Ok(None) => {}
                            Err(_) => {
                                return Err(ReplyDecodeErr::Fault(
                                    RuntimeFault::MemoryLimitExceeded {
                                        limit_bytes: vm.heap.max_heap_bytes,
                                    },
                                ));
                            }
                        }
                    }
                }
                cur = next_proto;
            }
            Some(CellKind::TypedArray) => {
                // Out-of-range canonical numeric index on a TypedArray stops prototype walk per ES spec.
                if let Some(ta_idx) =
                    ibex_vm::typed_array_es2024::valid_ta_index(vm, cur, idx as f64)
                {
                    return ibex_vm::typed_array::typed_array_get_val(vm, cur, ta_idx)
                        .map_err(|exc| map_vm_exc(vm, exc));
                }
                return Ok(JsValue::UNDEFINED);
            }
            Some(CellKind::Proxy) => {
                let atom = vm.roots.atoms.intern(key);
                return get_prop_checked(vm, arr_val, atom);
            }
            _ => {
                cur = prototype_of(vm, JsValue::from_object(cur));
            }
        }
    }
    if cur.is_null() {
        return Ok(JsValue::UNDEFINED);
    }
    let atom = vm.roots.atoms.intern(key);
    get_prop_checked(vm, arr_val, atom)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ibex_vm::VmConfig;

    /// Directly exercise `decode_plan_bytes_args_to_vm`'s `RESERVE` cap on an 8 MiB VM:
    /// a nested list claiming 4,000,000 elements followed by an invalid tag (`0xff`) and 4 MiB
    /// of padding passes `read_count()` and must fail with `BadArguments`, NOT `MemoryLimitExceeded`.
    /// Reverting `count.min(RESERVE)` to `count` tries to allocate 16 MiB on an 8 MiB VM and fails.
    #[test]
    fn decode_plan_bytes_nested_huge_list_respects_reserve_cap() {
        let mut vm = Vm::new(VmConfig {
            max_heap_bytes: 8 * 1024 * 1024,
            ..VmConfig::default()
        })
        .expect("8 MiB vm");
        let announced: u32 = 4_000_000;
        let mut payload = Vec::with_capacity(10 + announced as usize);
        // Outer argument list: tag 6, count 1
        payload.push(6);
        payload.extend_from_slice(&1u32.to_le_bytes());
        // Arg 0: nested list tag 6, count 4_000_000
        payload.push(6);
        payload.extend_from_slice(&announced.to_le_bytes());
        // First element has invalid tag 0xff, padded to 4_000_000 bytes so `read_count()` accepts.
        payload.push(0xff);
        payload.resize(10 + announced as usize, 0u8);

        let err = decode_plan_bytes_args_to_vm(&mut vm, &payload, None)
            .expect_err("malformed huge nested list must be refused");
        assert!(
            matches!(err, RuntimeFault::BadArguments { .. }),
            "expected BadArguments (not MemoryLimitExceeded), got {err:?}"
        );
        assert!(
            !vm.heap.is_poisoned(),
            "reserve cap must prevent OOM poisoning on malformed huge list"
        );
    }

    #[test]
    fn wire_depth_64_matches_plan_value_from_bytes_across_all_codecs() {
        // Build outer list (depth 0) -> `n` Option::Some wrappers -> Number (depth n + 1).
        let make_nested_bytes = |n: usize| {
            let mut raw = Vec::new();
            raw.push(6);
            raw.extend_from_slice(&1u32.to_le_bytes());
            for _ in 0..n {
                raw.push(5);
            }
            raw.push(0);
            raw.extend_from_slice(&1.0f64.to_le_bytes());
            raw
        };
        let make_nested_value = |n: usize| {
            let mut v = PlanValue::Number(1.0);
            for _ in 0..n {
                v = PlanValue::Option(Some(std::rc::Rc::new(v)));
            }
            v
        };

        let mut vm = Vm::new(VmConfig::default()).unwrap();
        // 63 Option wrappers: Number sits at depth 64 (valid everywhere).
        let ok_bytes = make_nested_bytes(63);
        assert!(PlanValue::from_bytes(&ok_bytes).is_ok());
        assert!(validate_plan_list_bytes(&ok_bytes).is_ok());
        assert!(decode_plan_bytes_args_to_vm(&mut vm, &ok_bytes, None).is_ok());
        assert!(encode_plan_args_to_vm(&mut vm, &[make_nested_value(63)], None).is_ok());

        // 64 Option wrappers: Number sits at depth 65 (> 64, rejected everywhere).
        let deep_bytes = make_nested_bytes(64);
        assert!(PlanValue::from_bytes(&deep_bytes).is_err());
        assert!(matches!(
            validate_plan_list_bytes(&deep_bytes),
            Err(RuntimeFault::BadArguments { .. })
        ));
        assert!(matches!(
            decode_plan_bytes_args_to_vm(&mut vm, &deep_bytes, None),
            Err(RuntimeFault::BadArguments { .. })
        ));
        assert!(matches!(
            encode_plan_args_to_vm(&mut vm, &[make_nested_value(64)], None),
            Err(RuntimeFault::BadArguments { .. })
        ));
    }

    #[test]
    fn plan_value_to_js_caps_initial_array_reserve_before_element_validation() {
        let mut vm = Vm::new(VmConfig {
            max_heap_bytes: 8 * 1024 * 1024,
            ..VmConfig::default()
        })
        .expect("8 MiB vm");
        // First element is invalid (NaN), followed by 4_000_000 valid elements: with the
        // RESERVE = 1024 cap, `plan_value_to_js` rejects with BadArguments without trying
        // to pre-allocate a 32 MiB array on an 8 MiB VM.
        let mut items = Vec::with_capacity(4_000_000);
        items.push(PlanValue::Number(f64::NAN));
        items.resize(4_000_000, PlanValue::Unit);
        let list = PlanValue::list(items);
        let err = encode_plan_args_to_vm(&mut vm, &[list], None)
            .expect_err("NaN element must be rejected as BadArguments");
        assert!(
            matches!(err, RuntimeFault::BadArguments { .. }),
            "expected BadArguments (not MemoryLimitExceeded), got {err:?}"
        );
        assert!(!vm.heap.is_poisoned());
    }
}

#[cfg(test)]
mod string_tests;

#[cfg(test)]
mod reply_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn reply_writer_enforces_count_and_cumulative_bytes() {
        let count_only = ReplyWriter::new(usize::MAX);
        assert!(count_only.check_collection_budget(MAX_COUNT, 1).is_ok());
        assert!(count_only
            .check_collection_budget(MAX_COUNT + 1, 1)
            .is_err());

        let mut writer = ReplyWriter::new(65);
        assert!(writer.extend(&[0; 64]).is_ok());
        assert!(writer.push(0).is_ok());
        assert!(matches!(
            writer.push(0),
            Err(ReplyDecodeErr::Fault(RuntimeFault::MemoryLimitExceeded {
                limit_bytes: 65
            }))
        ));
        assert_eq!(writer.out.len(), 65);
        assert_eq!(writer.out.capacity(), 65);
    }

    #[test]
    fn aliased_strings_count_each_serialized_copy_against_the_budget() {
        let mut vm = Vm::new(ibex_vm::VmConfig::default()).unwrap();
        let array = alloc_array(&mut vm, 8, ElementsKind::PackedValues).unwrap();
        let root = vm.push_root(JsValue::from_object(array));
        let string = JsValue::from_string(vm.alloc_str("item").unwrap());
        let array = vm.root_at(root).as_ptr().unwrap();
        for _ in 0..8 {
            array_push(&mut vm, array, string).unwrap();
        }
        let reply = vm.root_at(root);
        let result = encode_js_reply_to_plan_bytes(
            &mut vm,
            reply,
            None,
            32,
            #[cfg(debug_assertions)]
            None,
        );
        assert!(matches!(
            result,
            Err(ReplyDecodeErr::Fault(RuntimeFault::MemoryLimitExceeded {
                limit_bytes: 32
            }))
        ));
    }

    #[test]
    fn serialization_consumes_fuel_without_a_deadline() {
        for len in [8usize, 64] {
            let start = std::time::Instant::now();
            let mut vm = Vm::new(ibex_vm::VmConfig::default()).unwrap();
            let array = alloc_array(&mut vm, len, ElementsKind::PackedValues).unwrap();
            for i in 0..len {
                array_push(&mut vm, array, JsValue::from_i32(i as i32)).unwrap();
            }
            let reply = JsValue::from_object(array);
            vm.set_fuel_budget(4);
            let result = encode_js_reply_to_plan_bytes(
                &mut vm,
                reply,
                None,
                4096,
                #[cfg(debug_assertions)]
                None,
            );
            assert!(matches!(
                result,
                Err(ReplyDecodeErr::Fault(RuntimeFault::TurnTimeout {
                    timeout_ms: 0
                }))
            ));
            assert_eq!(vm.fuel_remaining(), 0);

            let expected = 4 + len as u64;
            vm.set_fuel_budget(expected + 1);
            let spent = vm.fuel_spent();
            let result = encode_js_reply_to_plan_bytes(
                &mut vm,
                reply,
                None,
                4096,
                #[cfg(debug_assertions)]
                None,
            )
            .unwrap();
            assert_eq!(vm.fuel_spent() - spent, expected);
            assert_eq!(result.len(), 5 + len * 9);
            eprintln!(
                "{len} values: {expected} reply fuel in {:?}",
                start.elapsed()
            );
        }
    }

    /// Cost law: a reply meters `steps = 2 + values + ceil(elements / 1024)` charges for an
    /// untyped list. Without a deadline each step reaches the VM (`steps + 1` charges, so
    /// fuel stops at the exact value); with one, the clock is read `floor(steps / 1024) + 1`
    /// times. Both modes charge the same fuel.
    #[test]
    fn deadline_replies_poll_the_clock_once_per_1024_steps() {
        for len in [4_096usize, 32_768] {
            let mut fuel = Vec::new();
            for deadline in [None, Some(Instant::now() + Duration::from_secs(600))] {
                let start = Instant::now();
                let mut vm = Vm::new(ibex_vm::VmConfig::default()).unwrap();
                vm.set_fuel_budget(1 << 40);
                vm.set_deadline(deadline);
                let array = alloc_array(&mut vm, len, ElementsKind::PackedValues).unwrap();
                for i in 0..len {
                    array_push(&mut vm, array, JsValue::from_i32(i as i32)).unwrap();
                }
                let before = vm.fuel_spent();
                let mut out = ReplyWriter::new(16 << 20);
                encode_reply(
                    &mut vm,
                    JsValue::from_object(array),
                    None,
                    &mut out,
                    #[cfg(debug_assertions)]
                    None,
                )
                .unwrap();
                let steps = 2 + len + len.div_ceil(1024);
                assert_eq!(out.steps, steps);
                let expected = match deadline {
                    None => steps + 1,
                    Some(_) => steps / 1024 + 1,
                };
                assert_eq!(
                    out.vm_charges, expected,
                    "{len} values, deadline {deadline:?}"
                );
                fuel.push(vm.fuel_spent() - before);
                eprintln!(
                    "{len} values, deadline {}: {} VM charges in {:?}",
                    deadline.is_some(),
                    out.vm_charges,
                    start.elapsed()
                );
            }
            assert_eq!(fuel[0], fuel[1], "both modes charge the same fuel");
            assert_eq!(fuel[0], (2 + len + len.div_ceil(1024) + 1) as u64);
        }
    }

    /// The VM keeps an element at index 1,000,000 or above in the array's properties and
    /// extends its length. The reply reader finds that element, reads the dense element below
    /// it, and reads an index between them as a hole.
    #[test]
    fn an_element_above_one_million_is_read_from_the_array_properties() {
        let source = "const a = []; a[0] = 7; a[1000000] = 42; export { a };";
        let opts = ibex_compile::CompileOptions {
            return_module_namespace: true,
            ..Default::default()
        };
        let ibc = ibex_compile::compile_module_with_exports(source, &opts).unwrap();
        let mut vm = Vm::new(ibex_vm::VmConfig::default()).unwrap();
        let exports = vm.run_module(ibc).unwrap();
        let atom = vm.roots.atoms.intern("a");
        let array = get_prop_result(&mut vm, exports, atom, None).unwrap();
        let r_arr = vm.push_root(array);
        assert_eq!(array_len(&vm, array.as_ptr().unwrap()), 1_000_001);
        let mut out = ReplyWriter::new(usize::MAX);
        let mut read = |idx| read_array_elem(&mut vm, r_arr, idx, &mut out).unwrap();
        assert_eq!(read(0).as_f64(), Some(7.0));
        assert!(read(500_000).is_undefined());
        assert_eq!(read(1_000_000).as_f64(), Some(42.0));
    }
}
