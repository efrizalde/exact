//! Opt-in `icu4x` `BufferProvider` `Intl` carrier bridge (`--features intl`, LLP 1208 D5 Bar 3).
//!
//! Never links `compiled_data` or `icu_*_data`; reads an immutable `.postcard` blob via
//! [`exact_js_intl_catalogue::IntlCatalogue`]. Zero bytes are linked unless the `intl` feature
//! is explicitly opted into (P9).

use exact_js_api::RuntimeFault;
use exact_js_intl_catalogue::catalogue::ResolvedNumberOptions;
use exact_js_intl_catalogue::{
    CurrencyDisplay, DateComponents, DateTimeOptions, DateTimePattern, FormatPart, IntlCatalogue,
    ListKind, ListWidth, NumberNotation, NumberOptions, NumberStyle, PluralKind, RelativeNumeric,
    RelativeUnit, RelativeWidth, RoundingMode, StyleLength, TrailingZeroDisplay,
};
use ibex_heap::{CellHeader, CellKind, ElementsKind};
use ibex_value::{HeapPtr32, Value as JsValue};
use ibex_vm::array::{array_get, array_len};
use ibex_vm::cap_table::{CapCallback, CapSlot};
use ibex_vm::coerce::{to_number, to_string_val};
use ibex_vm::collections::SYM_ITERATOR;
use ibex_vm::compact_slow::iter_close;
use ibex_vm::object::{
    alloc_array, alloc_object_with_proto, array_push, get_prop_result, put_own_prop_unchecked,
    put_own_prop_with_attrs, read_own_slot,
};
use ibex_vm::proxy::is_callable;
use ibex_vm::shape::{PROP_CONFIGURABLE, PROP_ENUMERABLE, PROP_WRITABLE};
use ibex_vm::string::{heap_string_to_rust, value_to_bool};
use ibex_vm::{alloc_external_native_method, register_external_native, Vm, VmError};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;

/// Five static prelude `HostCap` slots reserved for `globalThis.Intl` when an [`IntlProvider`]
/// is attached: `[NumberFormat, DateTimeFormat, PluralRules, ListFormat, RelativeTimeFormat]`.
pub(crate) const INTL_CAP_COUNT: usize = 5;

/// Immutable `.postcard`-backed `icu4x` `BufferProvider` handle attachable to an [`crate::IbexEngine`].
#[derive(Clone)]
pub struct IntlProvider {
    catalogue: Rc<RefCell<IntlCatalogue>>,
}

impl IntlProvider {
    /// Decode and verify an immutable `icu.postcard` blob (`BufferProvider`, zero compiled data).
    pub fn from_postcard(bytes: &[u8]) -> Result<Self, RuntimeFault> {
        let catalogue = IntlCatalogue::from_postcard(bytes).map_err(|detail| {
            RuntimeFault::runtime_error(format!("invalid icu.postcard blob: {detail}"))
        })?;
        Ok(Self {
            catalogue: Rc::new(RefCell::new(catalogue)),
        })
    }

    pub fn validate_number_options(
        &self,
        locale: &str,
        options: &NumberOptions,
    ) -> Result<(), String> {
        self.catalogue
            .borrow_mut()
            .validate_number_options(locale, options)
    }

    pub fn validate_datetime_options(
        &self,
        locale: &str,
        options: &DateTimeOptions,
    ) -> Result<(), String> {
        self.catalogue
            .borrow_mut()
            .validate_datetime_options(locale, options)
    }

    pub fn validate_plural_options(&self, locale: &str, kind: PluralKind) -> Result<(), String> {
        self.catalogue
            .borrow_mut()
            .validate_plural_options(locale, kind)
    }

    pub fn validate_list_options(
        &self,
        locale: &str,
        kind: ListKind,
        width: ListWidth,
    ) -> Result<(), String> {
        self.catalogue
            .borrow_mut()
            .validate_list_options(locale, kind, width)
    }

    pub fn validate_locale(&self, locale: &str) -> Result<(), String> {
        self.catalogue.borrow().validate_locale(locale)
    }

    pub fn cache_len(&self) -> (usize, usize, usize, usize, usize) {
        self.catalogue.borrow().cache_len()
    }

    pub fn format_number(
        &self,
        locale: &str,
        options: &NumberOptions,
        value: f64,
    ) -> Result<String, String> {
        self.catalogue
            .borrow_mut()
            .format_number(locale, options, value)
    }

    pub fn format_number_parts(
        &self,
        locale: &str,
        options: &NumberOptions,
        value: f64,
    ) -> Result<Vec<FormatPart>, String> {
        self.catalogue
            .borrow_mut()
            .format_number_parts(locale, options, value)
    }

    pub fn format_datetime(
        &self,
        locale: &str,
        options: &DateTimeOptions,
        epoch_ms: i64,
    ) -> Result<String, String> {
        self.catalogue
            .borrow_mut()
            .format_datetime(locale, options, epoch_ms)
    }

    pub fn format_datetime_parts(
        &self,
        locale: &str,
        options: &DateTimeOptions,
        epoch_ms: i64,
    ) -> Result<Vec<FormatPart>, String> {
        self.catalogue
            .borrow_mut()
            .format_datetime_parts(locale, options, epoch_ms)
    }

    pub fn select_plural(
        &self,
        locale: &str,
        kind: PluralKind,
        value: f64,
    ) -> Result<&'static str, String> {
        self.catalogue
            .borrow_mut()
            .select_plural(locale, kind, value)
    }

    pub fn format_list(
        &self,
        locale: &str,
        kind: ListKind,
        width: ListWidth,
        items: &[&str],
    ) -> Result<String, String> {
        self.catalogue
            .borrow_mut()
            .format_list(locale, kind, width, items)
    }

    pub fn format_relative_time(
        &self,
        locale: &str,
        unit: RelativeUnit,
        width: RelativeWidth,
        numeric: RelativeNumeric,
        value: f64,
    ) -> Result<String, String> {
        self.catalogue
            .borrow_mut()
            .format_relative_time(locale, unit, width, numeric, value)
    }

    pub fn marker_count(&self) -> usize {
        self.catalogue.borrow().provider().marker_count()
    }
}

fn read_str(vm: &Vm, val: JsValue) -> Option<String> {
    if val.is_string() {
        return val
            .as_ptr()
            .map(|p| unsafe { heap_string_to_rust(&vm.heap, p) });
    }
    None
}

fn read_locale_arg(vm: &Vm, args: &[JsValue]) -> String {
    match args.first().copied() {
        Some(v) if v.is_string() => read_str(vm, v).unwrap_or_else(|| "en-US".into()),
        Some(v) if v.is_object() => {
            if let Some(p) = v.as_ptr() {
                if array_len(vm, p) > 0 {
                    if let Some(s) = read_str(vm, array_get(vm, p, 0)) {
                        return s;
                    }
                }
            }
            "en-US".into()
        }
        _ => "en-US".into(),
    }
}

fn read_opt_str(vm: &mut Vm, opts: JsValue, key: &str) -> Result<Option<String>, JsValue> {
    if !opts.is_object() {
        return Ok(None);
    }
    let atom = vm.roots.atoms.intern(key);
    let val = get_prop_result(vm, opts, atom, None)?;
    if val.is_undefined() {
        return Ok(None);
    }
    Ok(Some(match read_str(vm, val) {
        Some(s) => s,
        None => to_string_val(vm, val)?,
    }))
}

fn read_opt_bool(vm: &mut Vm, opts: JsValue, key: &str) -> Result<Option<bool>, JsValue> {
    if !opts.is_object() {
        return Ok(None);
    }
    let atom = vm.roots.atoms.intern(key);
    let val = get_prop_result(vm, opts, atom, None)?;
    if val.is_undefined() {
        return Ok(None);
    }
    let truthy = if let Some(b) = val.as_bool() {
        b
    } else if val.is_null() {
        false
    } else if let Some(n) = val.as_f64() {
        n != 0.0 && !n.is_nan()
    } else if let Some(s) = read_str(vm, val) {
        !s.is_empty()
    } else {
        true
    };
    Ok(Some(truthy))
}

fn read_opt_u8(vm: &mut Vm, opts: JsValue, key: &str) -> Result<Option<u8>, JsValue> {
    if !opts.is_object() {
        return Ok(None);
    }
    let atom = vm.roots.atoms.intern(key);
    let val = get_prop_result(vm, opts, atom, None)?;
    if val.is_undefined() {
        return Ok(None);
    }
    let n = val
        .as_f64()
        .ok_or_else(|| vm.make_range_error(&format!("invalid numeric option {key}")))?;
    if !n.is_finite() || !(0.0..=21.0).contains(&n) {
        return Err(vm.make_range_error(&format!("out-of-range option {key}")));
    }
    Ok(Some(n as u8))
}

fn read_style(vm: &mut Vm, opts: JsValue, key: &str) -> Result<Option<StyleLength>, JsValue> {
    use StyleLength::*;
    let Some(name) = read_opt_str(vm, opts, key)? else {
        return Ok(None);
    };
    let style = [Full, Long, Medium, Short]
        .into_iter()
        .find(|style| style.as_str() == name)
        .ok_or_else(|| vm.make_range_error(&format!("unsupported Intl style: {name}")))?;
    Ok(Some(style))
}

fn make_formatter_obj(vm: &mut Vm, method_name: &str, cb: CapCallback) -> Result<JsValue, JsValue> {
    let obj = alloc_object_with_proto(vm, vm.roots.intrinsics.object_proto, 1)
        .map_err(|_| vm.make_range_error("out of memory"))?;
    bind_formatter_method(
        vm,
        obj,
        method_name,
        cb,
        PROP_WRITABLE | PROP_CONFIGURABLE | PROP_ENUMERABLE,
    )
}

fn bind_formatter_method(
    vm: &mut Vm,
    obj_ptr: HeapPtr32,
    method_name: &str,
    cb: CapCallback,
    attrs: u8,
) -> Result<JsValue, JsValue> {
    let mut scope = vm.root_scope();
    let h_obj = scope.root(JsValue::from_object(obj_ptr));
    let (fn_val, _) = scope
        .vm()
        .mint_host_cap(method_name, cb)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    let h_fn = scope.root(fn_val);
    let atom = scope.vm().roots.atoms.intern(method_name);
    let obj_live = scope.get_ptr(h_obj);
    let fn_live = scope.get(h_fn);
    put_own_prop_with_attrs(scope.vm(), obj_live, atom, fn_live, attrs)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    Ok(scope.get(h_obj))
}

fn parse_number_options(vm: &mut Vm, r_opts: usize) -> Result<NumberOptions, JsValue> {
    let notation = match read_opt_str(vm, vm.root_at(r_opts), "notation")?.as_deref() {
        None | Some("standard") => NumberNotation::Standard,
        Some("compact") => {
            match read_opt_str(vm, vm.root_at(r_opts), "compactDisplay")?.as_deref() {
                None | Some("short") => NumberNotation::CompactShort,
                Some("long") => NumberNotation::CompactLong,
                Some(other) => {
                    return Err(vm.make_range_error(&format!(
                        "unsupported NumberFormat compactDisplay: {other}"
                    )));
                }
            }
        }
        Some(other) => {
            return Err(vm.make_range_error(&format!("unsupported NumberFormat notation: {other}")));
        }
    };
    let style_str = read_opt_str(vm, vm.root_at(r_opts), "style")?;
    let style = match style_str.as_deref() {
        None | Some("decimal") => NumberStyle::Decimal,
        Some("percent") => NumberStyle::Percent,
        Some("currency") => {
            let code = read_opt_str(vm, vm.root_at(r_opts), "currency")?
                .ok_or_else(|| vm.make_type_error("currency code is required"))?;
            if !(code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic())) {
                return Err(vm.make_range_error(&format!("invalid ISO currency code: {code}")));
            }
            let display = match read_opt_str(vm, vm.root_at(r_opts), "currencyDisplay")?.as_deref()
            {
                None | Some("symbol") => CurrencyDisplay::Symbol,
                Some("narrowSymbol") => CurrencyDisplay::NarrowSymbol,
                Some("code") => CurrencyDisplay::Code,
                Some(other) => {
                    return Err(vm.make_range_error(&format!(
                        "unsupported NumberFormat currencyDisplay: {other}"
                    )));
                }
            };
            NumberStyle::Currency { code, display }
        }
        Some(other) => {
            return Err(vm.make_range_error(&format!("unsupported NumberFormat style: {other}")));
        }
    };
    let min_fraction_digits = read_opt_u8(vm, vm.root_at(r_opts), "minimumFractionDigits")?;
    let max_fraction_digits = read_opt_u8(vm, vm.root_at(r_opts), "maximumFractionDigits")?;
    if let (Some(min), Some(max)) = (min_fraction_digits, max_fraction_digits) {
        if min > max {
            return Err(
                vm.make_range_error("minimumFractionDigits cannot exceed maximumFractionDigits")
            );
        }
    }
    let rounding_mode = match read_opt_str(vm, vm.root_at(r_opts), "roundingMode")?.as_deref() {
        None => RoundingMode::default(),
        Some(name) => RoundingMode::from_name(name).ok_or_else(|| {
            vm.make_range_error(&format!("unsupported NumberFormat roundingMode: {name}"))
        })?,
    };
    let trailing_zero_display =
        match read_opt_str(vm, vm.root_at(r_opts), "trailingZeroDisplay")?.as_deref() {
            None | Some("auto") => TrailingZeroDisplay::Auto,
            Some("stripIfInteger") => TrailingZeroDisplay::StripIfInteger,
            Some(other) => {
                return Err(vm.make_range_error(&format!(
                    "unsupported NumberFormat trailingZeroDisplay: {other}"
                )));
            }
        };
    Ok(NumberOptions {
        style,
        notation,
        use_grouping: read_opt_bool(vm, vm.root_at(r_opts), "useGrouping")?.unwrap_or(true),
        min_fraction_digits,
        max_fraction_digits,
        rounding_mode,
        trailing_zero_display,
    })
}

struct Formatter {
    name: &'static str,
    prototype: &'static str,
    methods: &'static str,
}

const NUMBER: Formatter = Formatter {
    name: "NumberFormat",
    prototype: "\0@intl_number_proto",
    methods: "\0@intl_number_methods",
};
const DATETIME: Formatter = Formatter {
    name: "DateTimeFormat",
    prototype: "\0@intl_datetime_proto",
    methods: "\0@intl_datetime_methods",
};
const RESOLVED_OPTIONS: u16 = 0;
const FORMAT_TO_PARTS: u16 = 1;

// Read only a receiver's own internal slot. A proxy or an object inheriting the
// formatter must fail the brand check without running guest code.
fn internal_slot(vm: &Vm, object: JsValue, key: &str) -> Option<JsValue> {
    let ptr = object.as_ptr().filter(|_| object.is_object())?;
    // The receiver is a live VM object and this lookup cannot allocate or run JS.
    let header = unsafe { *(vm.heap.ptr_to_raw(ptr) as *const CellHeader) };
    if header.kind() != Some(CellKind::Object) {
        return None;
    }
    let desc = vm
        .shapes
        .lookup(header.extra, vm.roots.atoms.lookup_internal(key)?)?;
    Some(read_own_slot(vm, ptr, desc.slot))
}

fn call_formatter_method(
    vm: &mut Vm,
    this: JsValue,
    args: &[JsValue],
    op: u16,
    kind: &Formatter,
) -> Result<JsValue, JsValue> {
    let methods = internal_slot(vm, this, kind.methods)
        .ok_or_else(|| vm.make_type_error(&format!("expected an Intl.{} receiver", kind.name)))?;
    // The private callback takes no arguments for options and exactly one for
    // parts, including undefined when formatToParts() omitted its argument.
    let value = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    let inputs = if op == FORMAT_TO_PARTS {
        std::slice::from_ref(&value)
    } else {
        &[]
    };
    vm.call_value(methods, JsValue::UNDEFINED, inputs)
}

fn install_intl_constructor(
    vm: &mut Vm,
    name: &str,
    cb: CapCallback,
) -> Result<(JsValue, CapSlot), VmError> {
    let (kind, module) = match name {
        "NumberFormat" => (
            &NUMBER,
            register_external_native(vm, |vm, this, args, op| {
                call_formatter_method(vm, this, args, op, &NUMBER)
            }),
        ),
        "DateTimeFormat" => (
            &DATETIME,
            register_external_native(vm, |vm, this, args, op| {
                call_formatter_method(vm, this, args, op, &DATETIME)
            }),
        ),
        _ => return vm.mint_host_cap(name, cb),
    };
    let mut scope = vm.root_scope();
    let parent = scope.vm_ref().roots.intrinsics.object_proto;
    let proto = alloc_object_with_proto(scope.vm(), parent, 3).map_err(|_| VmError::OutOfMemory)?;
    let h_proto = scope.root(JsValue::from_object(proto));
    let attrs = PROP_WRITABLE | PROP_CONFIGURABLE;
    for (name, op) in [
        ("resolvedOptions", RESOLVED_OPTIONS),
        ("formatToParts", FORMAT_TO_PARTS),
    ] {
        let method = alloc_external_native_method(scope.vm(), name, module, op)
            .map_err(|_| VmError::OutOfMemory)?;
        let atom = scope.vm().roots.atoms.intern(name);
        let proto = scope.get_ptr(h_proto);
        put_own_prop_with_attrs(scope.vm(), proto, atom, JsValue::from_object(method), attrs)
            .map_err(|_| VmError::OutOfMemory)?;
    }
    let global = scope.vm_ref().roots.intrinsics.global_obj;
    let slot = scope.vm().roots.atoms.intern_internal(kind.prototype);
    let proto = scope.get(h_proto);
    put_own_prop_with_attrs(scope.vm(), global, slot, proto, 0)
        .map_err(|_| VmError::OutOfMemory)?;
    let proto = scope.get(h_proto);
    let (ctor, slot) = scope.vm().mint_host_ctor_cap(kind.name, proto, cb)?;
    let h_ctor = scope.root(ctor);
    let atom = scope.vm().roots.atoms.intern("constructor");
    let proto = scope.get_ptr(h_proto);
    put_own_prop_with_attrs(scope.vm(), proto, atom, ctor, attrs)
        .map_err(|_| VmError::OutOfMemory)?;
    Ok((scope.get(h_ctor), slot))
}

fn make_formatter(
    vm: &mut Vm,
    kind: &Formatter,
    format: CapCallback,
    methods: Rc<dyn Fn(&mut Vm, CapSlot, &[JsValue]) -> Result<JsValue, JsValue>>,
) -> Result<JsValue, JsValue> {
    let global = JsValue::from_object(vm.roots.intrinsics.global_obj);
    let proto = internal_slot(vm, global, kind.prototype)
        .and_then(|v| v.as_ptr())
        .ok_or_else(|| vm.make_type_error(&format!("Intl.{} is not installed", kind.name)))?;
    let obj =
        alloc_object_with_proto(vm, proto, 2).map_err(|_| vm.make_range_error("out of memory"))?;
    let obj = bind_formatter_method(vm, obj, "format", format, PROP_WRITABLE | PROP_CONFIGURABLE)?;
    let mut scope = vm.root_scope();
    let handle = scope.root(obj);
    let (methods, _) = scope
        .vm()
        .mint_reentrant_host_cap(kind.name, methods)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    let atom = scope.vm().roots.atoms.intern_internal(kind.methods);
    let obj = scope.get_ptr(handle);
    put_own_prop_with_attrs(scope.vm(), obj, atom, methods, 0)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    Ok(scope.get(handle))
}

fn number_options_object(
    vm: &mut Vm,
    resolved: &ResolvedNumberOptions,
) -> Result<JsValue, JsValue> {
    enum Field<'a> {
        Text(&'a str),
        Digits(u8),
        Disabled,
    }
    use Field::*;
    let mut scope = vm.root_scope();
    let parent = scope.vm_ref().roots.intrinsics.object_proto;
    let obj = alloc_object_with_proto(scope.vm(), parent, 19)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    let handle = scope.root(JsValue::from_object(obj));
    let mut set = |key: &str, value: Field| {
        let val = match value {
            Text(s) => ibex_seam::intern_host_string(scope.vm(), s)
                .map_err(|_| scope.vm().make_range_error("out of memory"))?,
            Digits(n) => JsValue::from_i32(n.into()),
            Disabled => JsValue::from_bool(false),
        };
        let atom = scope.vm().roots.atoms.intern(key);
        let obj = scope.get_ptr(handle);
        put_own_prop_unchecked(scope.vm(), obj, atom, val)
            .map_err(|_| scope.vm().make_range_error("out of memory"))
    };
    let opts = &resolved.options;
    set("locale", Text(&resolved.locale))?;
    set("numberingSystem", Text(resolved.numbering_system.as_str()))?;
    match &opts.style {
        NumberStyle::Decimal => set("style", Text("decimal"))?,
        NumberStyle::Percent => set("style", Text("percent"))?,
        NumberStyle::Currency { code, display } => {
            set("style", Text("currency"))?;
            set("currency", Text(code))?;
            let display = match display {
                CurrencyDisplay::Symbol => "symbol",
                CurrencyDisplay::NarrowSymbol => "narrowSymbol",
                CurrencyDisplay::Code => "code",
            };
            set("currencyDisplay", Text(display))?;
            set("currencySign", Text("standard"))?;
        }
    }
    let min = opts.min_fraction_digits.unwrap_or(0);
    let max = opts.max_fraction_digits.unwrap_or(0);
    set("minimumIntegerDigits", Digits(1))?;
    set("minimumFractionDigits", Digits(min))?;
    set("maximumFractionDigits", Digits(max))?;
    let combined = opts.max_fraction_digits.is_none();
    if combined {
        set("minimumSignificantDigits", Digits(1))?;
        set("maximumSignificantDigits", Digits(2))?;
    }
    let compact = match opts.notation {
        NumberNotation::Standard => None,
        NumberNotation::CompactShort => Some("short"),
        NumberNotation::CompactLong => Some("long"),
    };
    let grouping = match (opts.use_grouping, compact) {
        (false, _) => Disabled,
        (true, None) => Text("auto"),
        (true, Some(_)) => Text("min2"),
    };
    set("useGrouping", grouping)?;
    if let Some(display) = compact {
        set("notation", Text("compact"))?;
        set("compactDisplay", Text(display))?;
    } else {
        set("notation", Text("standard"))?;
    }
    set("signDisplay", Text("auto"))?;
    set("roundingIncrement", Digits(1))?;
    set("roundingMode", Text(opts.rounding_mode.name()))?;
    let priority = if combined { "morePrecision" } else { "auto" };
    set("roundingPriority", Text(priority))?;
    let trailing = match opts.trailing_zero_display {
        TrailingZeroDisplay::Auto => "auto",
        TrailingZeroDisplay::StripIfInteger => "stripIfInteger",
    };
    set("trailingZeroDisplay", Text(trailing))?;
    Ok(scope.get(handle))
}

fn make_number_format_ctor(provider: IntlProvider) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let locale = read_locale_arg(vm, args);
        let opts_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        let opts = {
            let mut scope = vm.root_scope();
            let h_opts = scope.root(opts_val);
            parse_number_options(scope.vm(), h_opts.index())?
        };
        let resolved = Rc::new(
            provider
                .catalogue
                .borrow_mut()
                .resolve_number_options(&locale, opts)
                .map_err(|e| vm.make_range_error(&e))?,
        );
        let format_prov = provider.clone();
        let fmt = resolved.clone();
        let format = Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
            let raw = args.first().copied().unwrap_or(JsValue::UNDEFINED);
            let num = to_number(vm, raw)?;
            let formatted = format_prov
                .format_number(&fmt.locale, &fmt.options, num)
                .map_err(|e| vm.make_range_error(&e))?;
            ibex_seam::intern_host_string(vm, &formatted)
                .map_err(|_| vm.make_range_error("out of memory"))
        });
        let parts_prov = provider.clone();
        let methods = Rc::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
            let Some(&raw) = args.first() else {
                return number_options_object(vm, &resolved);
            };
            let num = to_number(vm, raw)?;
            let parts = parts_prov
                .format_number_parts(&resolved.locale, &resolved.options, num)
                .map_err(|e| vm.make_range_error(&e))?;
            parts_array(vm, &parts)
        });
        make_formatter(vm, &NUMBER, format, methods)
    })
}

/// The array of `{type, value}` objects an ECMA-402 `formatToParts` call returns.
fn parts_array(vm: &mut Vm, parts: &[FormatPart]) -> Result<JsValue, JsValue> {
    let mut scope = vm.root_scope();
    let type_atom = scope.vm().roots.atoms.intern("type");
    let value_atom = scope.vm().roots.atoms.intern("value");
    let arr_ptr = alloc_array(scope.vm(), parts.len(), ElementsKind::PackedValues)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    let h_arr = scope.root(JsValue::from_object(arr_ptr));
    for part in parts {
        let mut row = scope.sub_scope();
        let proto = row.vm_ref().roots.intrinsics.object_proto;
        let entry = alloc_object_with_proto(row.vm(), proto, 2)
            .map_err(|_| row.vm().make_range_error("out of memory"))?;
        let h_entry = row.root(JsValue::from_object(entry));
        for (atom, text) in [
            (type_atom, part.part_type),
            (value_atom, part.value.as_str()),
        ] {
            let value = ibex_seam::intern_host_string(row.vm(), text)
                .map_err(|_| row.vm().make_range_error("out of memory"))?;
            let entry = row.get_ptr(h_entry);
            put_own_prop_unchecked(row.vm(), entry, atom, value)
                .map_err(|_| row.vm().make_range_error("out of memory"))?;
        }
        let arr = row.get_ptr(h_arr);
        let entry = row.get(h_entry);
        array_push(row.vm(), arr, entry).map_err(|_| row.vm().make_range_error("out of memory"))?;
    }
    Ok(scope.get(h_arr))
}

fn parse_datetime_options(vm: &mut Vm, root: usize) -> Result<DateTimeOptions, JsValue> {
    let time_zone = read_opt_str(vm, vm.root_at(root), "timeZone")?;
    let mut components = DateComponents::default();
    for key in ["weekday", "year", "month", "day"] {
        if let Some(value) = read_opt_str(vm, vm.root_at(root), key)? {
            components
                .set(key, &value)
                .map_err(|e| vm.make_range_error(&e))?;
        }
    }
    let options = DateTimeOptions {
        date_style: read_style(vm, vm.root_at(root), "dateStyle")?,
        time_style: read_style(vm, vm.root_at(root), "timeStyle")?,
        time_zone,
        components,
    };
    options
        .validate_styles()
        .map_err(|e| vm.make_type_error(e))?;
    Ok(options)
}

fn datetime_argument(vm: &mut Vm, args: &[JsValue]) -> Result<i64, JsValue> {
    let value = args.first().copied().unwrap_or(JsValue::UNDEFINED);
    if value.is_undefined() {
        return Ok(vm.host_env.now_epoch_ms());
    }
    let ms = to_number(vm, value)?;
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return Err(vm.make_range_error("Invalid time value"));
    }
    Ok(ms.trunc() as i64)
}

fn make_datetime_format_ctor(provider: IntlProvider) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let locale = read_locale_arg(vm, args);
        let opts = {
            let mut scope = vm.root_scope();
            let h_opts = scope.root(args.get(1).copied().unwrap_or(JsValue::UNDEFINED));
            parse_datetime_options(scope.vm(), h_opts.index())?
        };
        let (pattern, zone) = provider
            .catalogue
            .borrow_mut()
            .resolve_datetime_options(&locale, &opts)
            .map_err(|e| vm.make_range_error(&e))?;
        let format_prov = provider.clone();
        let format_locale = locale.clone();
        let format_opts = opts.clone();
        let format = Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
            let ms = datetime_argument(vm, args)?;
            let text = format_prov
                .format_datetime(&format_locale, &format_opts, ms)
                .map_err(|e| vm.make_range_error(&e))?;
            ibex_seam::intern_host_string(vm, &text)
                .map_err(|_| vm.make_range_error("out of memory"))
        });
        let parts_prov = provider.clone();
        let methods = Rc::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
            if args.is_empty() {
                return datetime_options_object(vm, &pattern, zone);
            }
            let ms = datetime_argument(vm, args)?;
            let parts = parts_prov
                .format_datetime_parts(&locale, &opts, ms)
                .map_err(|e| vm.make_range_error(&e))?;
            parts_array(vm, &parts)
        });
        make_formatter(vm, &DATETIME, format, methods)
    })
}

fn datetime_options_object(
    vm: &mut Vm,
    options: &DateTimePattern,
    zone: &str,
) -> Result<JsValue, JsValue> {
    let fields = [
        ("locale", Some(options.locale.as_str())),
        ("calendar", Some(options.calendar)),
        ("numberingSystem", Some(options.numbering_system.as_str())),
        ("timeZone", Some(zone)),
        ("hourCycle", options.hour_cycle),
        ("hour12", options.hour_cycle),
        ("weekday", options.weekday),
        ("era", options.era),
        ("year", options.year),
        ("month", options.month),
        ("day", options.day),
        ("dateStyle", options.date_style.map(StyleLength::as_str)),
        ("timeStyle", options.time_style.map(StyleLength::as_str)),
    ];
    let mut scope = vm.root_scope();
    let proto = scope.vm_ref().roots.intrinsics.object_proto;
    let ptr = alloc_object_with_proto(scope.vm(), proto, fields.len() as u16)
        .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    let obj = scope.root(JsValue::from_object(ptr));
    for (key, text) in fields {
        let Some(text) = text else { continue };
        let atom = scope.vm().roots.atoms.intern(key);
        let value = if key == "hour12" {
            JsValue::from_bool(matches!(text, "h11" | "h12"))
        } else {
            ibex_seam::intern_host_string(scope.vm(), text)
                .map_err(|_| scope.vm().make_range_error("out of memory"))?
        };
        let ptr = scope.get_ptr(obj);
        put_own_prop_unchecked(scope.vm(), ptr, atom, value)
            .map_err(|_| scope.vm().make_range_error("out of memory"))?;
    }
    Ok(scope.get(obj))
}

fn make_plural_rules_ctor(provider: IntlProvider) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let locale = read_locale_arg(vm, args);
        let opts_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        let kind = {
            let mut scope = vm.root_scope();
            let h_opts = scope.root(opts_val);
            let o = scope.get(h_opts);
            match read_opt_str(scope.vm(), o, "type")?.as_deref() {
                Some("ordinal") => PluralKind::Ordinal,
                None | Some("cardinal") => PluralKind::Cardinal,
                Some(other) => {
                    return Err(scope
                        .vm()
                        .make_range_error(&format!("unsupported PluralRules type: {other}")));
                }
            }
        };
        provider
            .validate_plural_options(&locale, kind)
            .map_err(|e| vm.make_range_error(&e))?;
        let prov = provider.clone();
        make_formatter_obj(
            vm,
            "select",
            Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
                let raw = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                let num = to_number(vm, raw)?;
                let cat = prov
                    .select_plural(&locale, kind, num)
                    .map_err(|e| vm.make_range_error(&e))?;
                ibex_seam::intern_host_string(vm, cat)
                    .map_err(|_| vm.make_range_error("out of memory"))
            }),
        )
    })
}

/// ECMA-402 §13.1.5 `StringListFromIterable(iterable)` bounded by VM fuel, deadline, and
/// `max_heap_bytes` (`charge_aux` / `release_aux`) so sparse arrays or hostile iterables
/// cannot cause host OOM outside VM containment.
fn collect_string_list_from_iterable(
    vm: &mut Vm,
    list_val: JsValue,
) -> Result<Vec<String>, JsValue> {
    if list_val.is_undefined() {
        return Ok(Vec::new());
    }
    if list_val.is_null() {
        return Err(vm.make_type_error("ListFormat.format requires an iterable of strings"));
    }
    let mut scope = vm.root_scope();
    let h_list = scope.root(list_val);
    let a_iter = scope.vm().roots.atoms.intern_symbol(SYM_ITERATOR);
    let list_live = scope.get(h_list);
    let iter_method = get_prop_result(scope.vm(), list_live, a_iter, None)?;
    if !is_callable(scope.vm_ref(), iter_method) {
        return Err(scope
            .vm()
            .make_type_error("ListFormat.format requires an iterable of strings"));
    }
    let h_iter_fn = scope.root(iter_method);
    let target = scope.get(h_list);
    let callee = scope.get(h_iter_fn);
    let iter_obj = scope.vm().call_value(callee, target, &[])?;
    if !iter_obj.is_object() {
        return Err(scope
            .vm()
            .make_type_error("Iterator result is not an object"));
    }
    let h_iter = scope.root(iter_obj);
    let a_next = scope.vm().roots.atoms.intern("next");
    let iter_live = scope.get(h_iter);
    let next_fn = get_prop_result(scope.vm(), iter_live, a_next, None)?;
    if !is_callable(scope.vm_ref(), next_fn) {
        return Err(scope.vm().make_type_error("Iterator next is not callable"));
    }
    let h_next = scope.root(next_fn);
    let a_done = scope.vm().roots.atoms.intern("done");
    let a_val = scope.vm().roots.atoms.intern("value");

    let mut owned: Vec<String> = Vec::new();
    let mut aux_charged: usize = 0;
    let mut steps: usize = 0;

    let res: Result<(), JsValue> = (|| loop {
        if (steps & 63) == 0 {
            scope
                .vm()
                .charge_runtime_fuel(64)
                .map_err(|_| JsValue::UNDEFINED)?;
        }
        steps += 1;

        let mut iter_scope = scope.sub_scope();
        let next_live = iter_scope.get(h_next);
        let iter_live = iter_scope.get(h_iter);
        let step = iter_scope.vm().call_value(next_live, iter_live, &[])?;
        if !step.is_object() {
            return Err(iter_scope
                .vm()
                .make_type_error("Iterator result is not an object"));
        }
        let h_step = iter_scope.root(step);
        let step_live = iter_scope.get(h_step);
        let done_v = get_prop_result(iter_scope.vm(), step_live, a_done, None)?;
        if unsafe { value_to_bool(iter_scope.vm_ref().heap.cage_base(), done_v) } {
            return Ok(());
        }
        let step_live = iter_scope.get(h_step);
        let item = get_prop_result(iter_scope.vm(), step_live, a_val, None)?;
        if !item.is_string() {
            let err = iter_scope
                .vm()
                .make_type_error("ListFormat.format iterable yielded non-string element");
            let iter_live = iter_scope.get(h_iter);
            let _ = iter_close(iter_scope.vm(), iter_live, true);
            return Err(err);
        }
        let s = unsafe { heap_string_to_rust(&iter_scope.vm_ref().heap, item.as_ptr().unwrap()) };
        let delta = s.capacity().saturating_add(std::mem::size_of::<String>());
        if iter_scope.vm().heap.charge_aux(delta).is_err() {
            iter_scope.vm().heap.latch_oom();
            let err = iter_scope.vm().make_range_error("out of memory");
            let iter_live = iter_scope.get(h_iter);
            let _ = iter_close(iter_scope.vm(), iter_live, true);
            return Err(err);
        }
        aux_charged = aux_charged.saturating_add(delta);
        if owned.try_reserve(1).is_err() {
            iter_scope.vm().heap.latch_oom();
            return Err(iter_scope.vm().make_range_error("out of memory"));
        }
        owned.push(s);
    })();

    scope.vm().heap.release_aux(aux_charged);
    res?;
    Ok(owned)
}

fn make_list_format_ctor(provider: IntlProvider) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let locale = read_locale_arg(vm, args);
        let opts_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        let (kind, width) = {
            let mut scope = vm.root_scope();
            let h_opts = scope.root(opts_val);
            let o = scope.get(h_opts);
            let kind = match read_opt_str(scope.vm(), o, "type")?.as_deref() {
                None | Some("conjunction") => ListKind::Conjunction,
                Some("disjunction") => ListKind::Disjunction,
                Some("unit") => ListKind::Unit,
                Some(other) => {
                    return Err(scope
                        .vm()
                        .make_range_error(&format!("unsupported ListFormat type: {other}")));
                }
            };
            let o = scope.get(h_opts);
            let width = match read_opt_str(scope.vm(), o, "style")?.as_deref() {
                None | Some("long") => ListWidth::Long,
                Some("short") => ListWidth::Short,
                Some("narrow") => ListWidth::Narrow,
                Some(other) => {
                    return Err(scope
                        .vm()
                        .make_range_error(&format!("unsupported ListFormat style: {other}")));
                }
            };
            (kind, width)
        };
        provider
            .validate_list_options(&locale, kind, width)
            .map_err(|e| vm.make_range_error(&e))?;
        let prov = provider.clone();
        make_formatter_obj(
            vm,
            "format",
            Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
                let list_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                let owned = collect_string_list_from_iterable(vm, list_val)?;
                let refs: Vec<&str> = owned.iter().map(String::as_str).collect();
                let formatted = prov
                    .format_list(&locale, kind, width, &refs)
                    .map_err(|e| vm.make_range_error(&e))?;
                ibex_seam::intern_host_string(vm, &formatted)
                    .map_err(|_| vm.make_range_error("out of memory"))
            }),
        )
    })
}

fn make_relative_time_format_ctor(provider: IntlProvider) -> CapCallback {
    Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
        let locale = read_locale_arg(vm, args);
        let opts_val = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
        let (width, numeric) = {
            let mut scope = vm.root_scope();
            let h_opts = scope.root(opts_val);
            let o = scope.get(h_opts);
            let width = match read_opt_str(scope.vm(), o, "style")?.as_deref() {
                None | Some("long") => RelativeWidth::Long,
                Some("short") => RelativeWidth::Short,
                Some("narrow") => RelativeWidth::Narrow,
                Some(other) => {
                    return Err(scope.vm().make_range_error(&format!(
                        "unsupported RelativeTimeFormat style: {other}"
                    )));
                }
            };
            let o = scope.get(h_opts);
            let numeric = match read_opt_str(scope.vm(), o, "numeric")?.as_deref() {
                None | Some("always") => RelativeNumeric::Always,
                Some("auto") => RelativeNumeric::Auto,
                Some(other) => {
                    return Err(scope.vm().make_range_error(&format!(
                        "unsupported RelativeTimeFormat numeric: {other}"
                    )));
                }
            };
            (width, numeric)
        };
        provider
            .validate_locale(&locale)
            .map_err(|e| vm.make_range_error(&e))?;
        let prov = provider.clone();
        make_formatter_obj(
            vm,
            "format",
            Box::new(move |vm: &mut Vm, _slot: CapSlot, args: &[JsValue]| {
                let raw_val = args.first().copied().unwrap_or(JsValue::UNDEFINED);
                let raw_unit = args.get(1).copied().unwrap_or(JsValue::UNDEFINED);
                let (value, unit_str) = {
                    let mut scope = vm.root_scope();
                    let h_unit = scope.root(raw_unit);
                    let value = to_number(scope.vm(), raw_val)?;
                    let unit_live = scope.get(h_unit);
                    let unit_str = to_string_val(scope.vm(), unit_live)?;
                    (value, unit_str)
                };
                let unit = match unit_str.as_str() {
                    "second" | "seconds" => RelativeUnit::Second,
                    "minute" | "minutes" => RelativeUnit::Minute,
                    "hour" | "hours" => RelativeUnit::Hour,
                    "day" | "days" => RelativeUnit::Day,
                    "week" | "weeks" => RelativeUnit::Week,
                    "month" | "months" => RelativeUnit::Month,
                    "quarter" | "quarters" => RelativeUnit::Quarter,
                    "year" | "years" => RelativeUnit::Year,
                    other => {
                        return Err(vm.make_range_error(&format!(
                            "unsupported RelativeTimeFormat unit: {other}"
                        )));
                    }
                };
                let formatted = prov
                    .format_relative_time(&locale, unit, width, numeric, value)
                    .map_err(|e| vm.make_range_error(&e))?;
                ibex_seam::intern_host_string(vm, &formatted)
                    .map_err(|_| vm.make_range_error("out of memory"))
            }),
        )
    })
}

/// Build the 5 per-turn `(CapSlot, CapCallback)` pairs backing `globalThis.Intl`.
pub(crate) fn build_intl_callbacks(
    provider: &IntlProvider,
    slots: &[CapSlot],
) -> Vec<(CapSlot, CapCallback)> {
    debug_assert_eq!(slots.len(), INTL_CAP_COUNT);
    vec![
        (slots[0], make_number_format_ctor(provider.clone())),
        (slots[1], make_datetime_format_ctor(provider.clone())),
        (slots[2], make_plural_rules_ctor(provider.clone())),
        (slots[3], make_list_format_ctor(provider.clone())),
        (slots[4], make_relative_time_format_ctor(provider.clone())),
    ]
}

/// How [`install_intl_globals`] backs its five `HostCap` slots.
pub(crate) enum IntlMode<'a> {
    /// Placeholders for `RealmTemplate` init probing, counted like the prelude's.
    Probe(Arc<AtomicU64>),
    /// Live `IntlProvider` callbacks for fresh `.ibc` evaluation.
    Live(&'a IntlProvider),
}

/// Install `globalThis.Intl` backed by the slots `mode` names.
pub(crate) fn install_intl_globals(
    vm: &mut Vm,
    mode: IntlMode<'_>,
) -> Result<Vec<CapSlot>, VmError> {
    let names = [
        NUMBER.name,
        DATETIME.name,
        "PluralRules",
        "ListFormat",
        "RelativeTimeFormat",
    ];
    let mut scope = vm.root_scope();
    let mut slots = Vec::with_capacity(INTL_CAP_COUNT);
    let mut fn_handles = Vec::with_capacity(INTL_CAP_COUNT);
    let cbs: [CapCallback; INTL_CAP_COUNT] = match mode {
        IntlMode::Live(p) => [
            make_number_format_ctor(p.clone()),
            make_datetime_format_ctor(p.clone()),
            make_plural_rules_ctor(p.clone()),
            make_list_format_ctor(p.clone()),
            make_relative_time_format_ctor(p.clone()),
        ],
        IntlMode::Probe(calls) => std::array::from_fn(|_| crate::host::probe_cap(calls.clone())),
    };
    for (name, cb) in names.iter().zip(cbs) {
        let (val, slot) = install_intl_constructor(scope.vm(), name, cb)?;
        fn_handles.push(scope.root(val));
        slots.push(slot);
    }
    let op = scope.vm_ref().roots.intrinsics.object_proto;
    let intl_ptr = alloc_object_with_proto(scope.vm(), op, 6).map_err(|_| VmError::OutOfMemory)?;
    let h_intl = scope.root(JsValue::from_object(intl_ptr));
    for (idx, name) in names.iter().enumerate() {
        let atom = scope.vm().roots.atoms.intern(name);
        let i_ptr = scope.get_ptr(h_intl);
        let fn_val = scope.get(fn_handles[idx]);
        put_own_prop_unchecked(scope.vm(), i_ptr, atom, fn_val)
            .map_err(|_| VmError::OutOfMemory)?;
    }
    let intl_val = scope.get(h_intl);
    scope.vm().set_global("Intl", intl_val)?;
    Ok(slots)
}
