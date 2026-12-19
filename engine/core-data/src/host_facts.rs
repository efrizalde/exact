//! Synchronous host-owned fact resources (`exactTime`, `exactDelivery`, `exactActivities`,
//! and `exactSurface(name)`). Linked via `SourceLinks::with_host_facts()` so products that
//! declare none pay zero bytes.
use super::{zero, Plan, TypeKind, TypesId, Value};
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::no_std_prelude::*;
use alloc::collections::BTreeMap;
use exact_plan::{page::Page, Opcode, ResourcesRow, StrId};

const MAX_JSON_DEPTH: usize = 32;

/// Maximum surface record payload accepted on the host boundary (16 MiB, matching `MAX_HOST_WORK_BYTES`).
pub const MAX_SURFACE_BYTES: usize = 16 * 1024 * 1024;

/// Whether `plan` declares at least one `exactSurface(name)` resource reading `name`.
pub fn plan_reads_surface(plan: &Plan, name: &str) -> bool {
    plan.resources.iter().any(|row| {
        row.each.len == 0
            && plan.str(row.source) == "exactSurface"
            && surface_name(plan, row) == Some(name)
    })
}

/// Validate a surface JSON payload against every `exactSurface(name)` resource in `plan`.
/// Refuses oversize payloads, malformed JSON, duplicate JSON object keys, and schema mismatches.
pub fn validate_surface_record(plan: &Plan, name: &str, text: &str) -> bool {
    if text.len() > MAX_SURFACE_BYTES {
        return false;
    }
    let Some(Json::Object(map)) = parse_json(text) else {
        return false;
    };
    let json = Json::Object(map);
    for row in &plan.resources {
        if row.each.len == 0
            && plan.str(row.source) == "exactSurface"
            && surface_name(plan, row) == Some(name)
        {
            if plan.type_(row.ty).kind != TypeKind::Record
                || decode_surface(plan, row.ty, Some(&json), 0).is_none()
            {
                return false;
            }
        }
    }
    true
}

/// Wire order for the generated Swift check status and the Contract projection.
pub const DELIVERY_CHECK_STATES: [&str; 5] = ["idle", "checking", "current", "selected", "failed"];

/// Host-supplied delivery metadata observed by `exactDelivery()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryFacts {
    pub stream: String,
    pub seq: u64,
    pub embedded_seq: u64,
    pub staged: bool,
    pub check_status: u8,
    pub sunset: String,
    pub interpreted: Vec<String>,
    pub compatibility_id: String,
    pub version: String,
    pub build_number: String,
}

impl Default for DeliveryFacts {
    fn default() -> Self {
        Self {
            stream: "embedded".into(),
            seq: 0,
            embedded_seq: 0,
            staged: false,
            check_status: 0,
            sunset: String::new(),
            interpreted: Vec::new(),
            compatibility_id: String::new(),
            version: String::new(),
            build_number: String::new(),
        }
    }
}

/// Host-supplied wall time, locale/place, delivery, activities, and surface records.
#[derive(Clone, Debug, PartialEq)]
pub struct HostFacts {
    pub epoch_at_zero: f64,
    pub utc_offset: f64,
    pub locale: String,
    pub format_locale: String,
    pub resolved_locale: String,
    pub time_zone: String,
    pub seed: f64,
    pub delivery: DeliveryFacts,
    pub activities_linked: bool,
    /// Only a subscribed host supplies this field. A baked page has focus.
    pub window_page: Option<Page>,
    /// Fixed before opening the route, including the root's initial tasks.
    #[cfg(any(exact_host_appkit, not(exact_core_product)))]
    pub window_name: Option<String>,
    pub activities_json: Option<String>,
    pub surfaces: BTreeMap<String, String>,
}

impl Default for HostFacts {
    fn default() -> Self {
        Self {
            epoch_at_zero: 0.0,
            utc_offset: 0.0,
            locale: "en-US".into(),
            format_locale: String::new(),
            resolved_locale: "en-US".into(),
            time_zone: "UTC".into(),
            seed: 0.0,
            delivery: DeliveryFacts::default(),
            activities_linked: false,
            window_page: None,
            #[cfg(any(exact_host_appkit, not(exact_core_product)))]
            window_name: None,
            activities_json: None,
            surfaces: BTreeMap::new(),
        }
    }
}

pub type Project = fn(&Plan, &ResourcesRow, &HostFacts) -> Option<Value>;

pub(super) struct Samples {
    pub rows: Vec<usize>,
    pub facts: HostFacts,
    pub project: Project,
}

/// Whether `source` is a host-owned resource projected by [`project`].
pub fn is_host_resource(source: &str) -> bool {
    matches!(
        source,
        "exactTime" | "exactDelivery" | "exactActivities" | "exactSurface" | "exactPage"
    )
}

/// The sole string-literal argument of `exactSurface("name")`.
pub use literal_target as surface_name;

/// The sole string-literal argument of a host reader.
pub fn literal_target<'a>(plan: &'a Plan, row: &ResourcesRow) -> Option<&'a str> {
    if row.args.len != 1 {
        return None;
    }
    let code = plan.code_at(plan.arg(row.args.iter().next()?).expr);
    if code.len() != 6 || code[0] != Opcode::Str as u8 || code[5] != Opcode::Return as u8 {
        return None;
    }
    Some(plan.str(StrId(u32::from_le_bytes(code[1..5].try_into().ok()?))))
}

/// Project one host-owned resource row against `facts`.
pub fn project(plan: &Plan, row: &ResourcesRow, facts: &HostFacts) -> Option<Value> {
    if row.each.len != 0 {
        return None;
    }
    match plan.str(row.source) {
        "exactTime" => {
            if row.args.len != 0 {
                return None;
            }
            project_time(plan, row.ty, facts)
        }
        "exactDelivery" => {
            if row.args.len != 0 {
                return None;
            }
            project_delivery(plan, row.ty, &facts.delivery)
        }
        "exactActivities" => {
            if row.args.len != 0 {
                return None;
            }
            project_activities(plan, row.ty, facts)
        }
        "exactSurface" => {
            let name = surface_name(plan, row)?;
            project_surface(plan, row.ty, facts.surfaces.get(name).map(String::as_str))
        }
        _ => None,
    }
}

fn project_time(plan: &Plan, ty: TypesId, facts: &HostFacts) -> Option<Value> {
    let record = plan.type_(ty);
    if record.kind != TypeKind::Record {
        return None;
    }
    let format_locale = if facts.format_locale.is_empty() {
        facts.locale.as_str()
    } else {
        facts.format_locale.as_str()
    };
    let fields = record
        .fields
        .iter()
        .map(|index| {
            let field = plan.field(index);
            let value = match plan.str(field.name) {
                "epochAtZero" => Value::Number(facts.epoch_at_zero),
                "utcOffset" => Value::Number(facts.utc_offset),
                "locale" => Value::str(&facts.locale),
                "formatLocale" => Value::str(format_locale),
                "resolvedLocale" => Value::str(&facts.resolved_locale),
                "timeZone" => Value::str(&facts.time_zone),
                "seed" => Value::Number(facts.seed),
                _ => return None,
            };
            value.conforms(plan, field.ty).then_some(value)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Value::record(fields))
}

/// At link time select any window field. At delivery refresh only the rows
/// whose declared fields changed, without allocating the strings they project.
pub fn reads_window(plan: &Plan, row: &ResourcesRow, change: Option<(Page, Page)>) -> bool {
    plan.str(row.source) == exact_plan::page::SOURCE
        && plan
            .type_(row.ty)
            .fields
            .iter()
            .any(|i| match plan.str(plan.field(i).name) {
                "hasFocus" => change.is_none_or(|(a, b)| a.has_focus != b.has_focus),
                "visibilityState" => change.is_none_or(|(a, b)| a.hidden != b.hidden),
                "persisted" => change.is_none_or(|(a, b)| a.persisted != b.persisted),
                "restores" => change.is_none_or(|(a, b)| a.restores != b.restores),
                _ => false,
            })
}

pub fn project_with_page(plan: &Plan, row: &ResourcesRow, facts: &HostFacts) -> Option<Value> {
    if plan.str(row.source) != exact_plan::page::SOURCE {
        return project(plan, row, facts);
    }
    project_page(plan, row, facts)
}

/// Use the same host selection for the page fact and the share command.
pub const NATIVE_SHARE: bool = cfg!(all(
    not(exact_core_no_std),
    any(exact_host_appkit, target_os = "ios")
));

pub fn project_page(plan: &Plan, row: &ResourcesRow, facts: &HostFacts) -> Option<Value> {
    let record = plan.type_(row.ty);
    if plan.str(row.source) != exact_plan::page::SOURCE
        || row.args.len != 0
        || row.each.len != 0
        || record.kind != TypeKind::Record
    {
        return None;
    }
    let page = facts.window_page.unwrap_or_default();
    let window_name = if cfg!(exact_host_appkit) { "main" } else { "" };
    #[cfg(any(exact_host_appkit, not(exact_core_product)))]
    let window_name = facts.window_name.as_deref().unwrap_or(window_name);
    let fields = record
        .fields
        .iter()
        .map(|i| {
            let field = plan.field(i);
            let name = plan.str(field.name);
            let value = match name {
                "name" => Value::str(window_name),
                "canShare" if NATIVE_SHARE => Value::Bool(true),
                "platform" if cfg!(target_os = "ios") => Value::str("ios"),
                "platform" if cfg!(target_os = "macos") => Value::str("macos"),
                "platform" if cfg!(target_os = "android") => Value::str("android"),
                #[cfg(not(exact_core_no_std))]
                "platform" if !cfg!(target_arch = "wasm32") => Value::str(std::env::consts::OS),
                "platform" if !cfg!(target_arch = "wasm32") => return None,
                _ => page.field(name)?,
            };
            value.conforms(plan, field.ty).then_some(value)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Value::record(fields))
}

fn project_delivery(plan: &Plan, ty: TypesId, d: &DeliveryFacts) -> Option<Value> {
    let record = plan.type_(ty);
    if record.kind != TypeKind::Record {
        return None;
    }
    let fields = record
        .fields
        .iter()
        .map(|index| {
            let field = plan.field(index);
            let value = match plan.str(field.name) {
                "stream" => Value::str(&d.stream),
                "seq" => Value::Number(d.seq as f64),
                "embeddedSeq" => Value::Number(d.embedded_seq as f64),
                "staged" => Value::Bool(d.staged),
                #[cfg(any(not(exact_core_product), exact_delivery_check))]
                "checkStatus" => Value::str(DELIVERY_CHECK_STATES.get(d.check_status as usize)?),
                "sunset" => Value::str(&d.sunset),
                "interpreted" => Value::list(d.interpreted.iter().map(|s| Value::str(s)).collect()),
                "compatibilityId" => Value::str(&d.compatibility_id),
                "version" => Value::str(&d.version),
                "buildNumber" => Value::str(&d.build_number),
                _ => return None,
            };
            value.conforms(plan, field.ty).then_some(value)
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Value::record(fields))
}

fn project_activities(plan: &Plan, ty: TypesId, facts: &HostFacts) -> Option<Value> {
    let mut obj = match facts.activities_json.as_deref() {
        Some(text) => match parse_json(text)? {
            Json::Object(map) => map,
            _ => return None,
        },
        None => {
            let mut map = BTreeMap::new();
            map.insert("activities".into(), Json::Array(Vec::new()));
            map.insert("frequentPushesEnabled".into(), Json::Bool(false));
            map
        }
    };
    obj.insert("linked".into(), Json::Bool(facts.activities_linked));
    decode_strict(plan, ty, &Json::Object(obj), 0)
}

fn project_surface(plan: &Plan, ty: TypesId, text: Option<&str>) -> Option<Value> {
    if plan.type_(ty).kind != TypeKind::Record {
        return None;
    }
    let json = match text {
        None => None,
        Some(text) => match parse_json(text)? {
            Json::Object(map) => Some(Json::Object(map)),
            _ => return None,
        },
    };
    decode_surface(plan, ty, json.as_ref(), 0)
}

fn decode_strict(plan: &Plan, ty: TypesId, v: &Json, depth: usize) -> Option<Value> {
    if depth > MAX_JSON_DEPTH {
        return None;
    }
    let row = plan.type_(ty);
    Some(match row.kind {
        TypeKind::Number => match v {
            Json::Number(n) if n.is_finite() => Value::Number(*n),
            _ => return None,
        },
        TypeKind::Bool => match v {
            Json::Bool(b) => Value::Bool(*b),
            _ => return None,
        },
        TypeKind::String => match v {
            Json::Str(s) => {
                let value = Value::str(s);
                return value.conforms(plan, ty).then_some(value);
            }
            _ => return None,
        },
        TypeKind::Unit if matches!(v, Json::Null) => Value::Unit,
        TypeKind::Option if matches!(v, Json::Null) => Value::NONE,
        TypeKind::Option => Value::some(decode_strict(plan, row.elem?, v, depth + 1)?),
        TypeKind::List => {
            let Json::Array(items) = v else {
                return None;
            };
            if plan.list_length_violation(ty, items.len()).is_some() {
                return None;
            }
            let elem = row.elem?;
            Value::list(
                items
                    .iter()
                    .map(|item| decode_strict(plan, elem, item, depth + 1))
                    .collect::<Option<Vec<_>>>()?,
            )
        }
        TypeKind::Record => {
            let Json::Object(map) = v else {
                return None;
            };
            let fields = row
                .fields
                .iter()
                .map(|id| {
                    let field = plan.field(id);
                    let item = map.get(plan.str(field.name))?;
                    decode_strict(plan, field.ty, item, depth + 1)
                })
                .collect::<Option<Vec<_>>>()?;
            Value::record(fields)
        }
        _ => return None,
    })
}

fn decode_surface(plan: &Plan, ty: TypesId, v: Option<&Json>, depth: usize) -> Option<Value> {
    if depth > MAX_JSON_DEPTH {
        return None;
    }
    let Some(v) = v else {
        return zero(plan, ty);
    };
    let row = plan.type_(ty);
    match row.kind {
        TypeKind::Option => match v {
            Json::Null => Some(Value::NONE),
            other => Some(Value::some(decode_surface(
                plan,
                row.elem?,
                Some(other),
                depth + 1,
            )?)),
        },
        TypeKind::Number => match v {
            Json::Number(n) if n.is_finite() => Some(Value::Number(*n)),
            _ => None,
        },
        TypeKind::Bool => match v {
            Json::Bool(b) => Some(Value::Bool(*b)),
            _ => None,
        },
        TypeKind::String => match v {
            Json::Str(s) => {
                let value = Value::str(s);
                value.conforms(plan, ty).then_some(value)
            }
            _ => None,
        },
        TypeKind::Unit => matches!(v, Json::Null).then_some(Value::Unit),
        TypeKind::List => {
            let Json::Array(items) = v else {
                return None;
            };
            if plan.list_length_violation(ty, items.len()).is_some() {
                return None;
            }
            let elem = row.elem?;
            Some(Value::list(
                items
                    .iter()
                    .map(|item| decode_surface(plan, elem, Some(item), depth + 1))
                    .collect::<Option<Vec<_>>>()?,
            ))
        }
        TypeKind::Record => {
            let Json::Object(map) = v else {
                return None;
            };
            let fields = row
                .fields
                .iter()
                .map(|id| {
                    let field = plan.field(id);
                    let entry = map.get(plan.str(field.name));
                    decode_surface(plan, field.ty, entry, depth + 1)
                })
                .collect::<Option<Vec<_>>>()?;
            Some(Value::record(fields))
        }
    }
}

enum Json {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

fn parse_json(text: &str) -> Option<Json> {
    let mut r = JsonReader {
        bytes: text.as_bytes(),
        at: 0,
    };
    let val = r.value(0)?;
    r.ws();
    (r.at == r.bytes.len()).then_some(val)
}

struct JsonReader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> JsonReader<'a> {
    fn ws(&mut self) {
        while self.at < self.bytes.len()
            && matches!(self.bytes[self.at], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.at += 1;
        }
    }
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }
    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > MAX_JSON_DEPTH {
            return None;
        }
        self.ws();
        match self.peek()? {
            b'{' => self.object(depth + 1),
            b'[' => self.array(depth + 1),
            b'"' => self.string().map(Json::Str),
            b't' => self.literal(b"true").map(|()| Json::Bool(true)),
            b'f' => self.literal(b"false").map(|()| Json::Bool(false)),
            b'n' => self.literal(b"null").map(|()| Json::Null),
            b'-' | b'0'..=b'9' => self.number().map(Json::Number),
            _ => None,
        }
    }
    fn literal(&mut self, lit: &[u8]) -> Option<()> {
        if self.bytes.get(self.at..self.at + lit.len()) == Some(lit) {
            self.at += lit.len();
            Some(())
        } else {
            None
        }
    }
    fn object(&mut self, depth: usize) -> Option<Json> {
        self.at += 1;
        self.ws();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.at += 1;
            return Some(Json::Object(map));
        }
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return None;
            }
            let key = self.string()?;
            self.ws();
            if self.peek() != Some(b':') {
                return None;
            }
            self.at += 1;
            let val = self.value(depth)?;
            if map.insert(key, val).is_some() {
                return None;
            }
            self.ws();
            match self.peek()? {
                b',' => self.at += 1,
                b'}' => {
                    self.at += 1;
                    return Some(Json::Object(map));
                }
                _ => return None,
            }
        }
    }
    fn array(&mut self, depth: usize) -> Option<Json> {
        self.at += 1;
        self.ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.at += 1;
            return Some(Json::Array(items));
        }
        loop {
            items.push(self.value(depth)?);
            self.ws();
            match self.peek()? {
                b',' => self.at += 1,
                b']' => {
                    self.at += 1;
                    return Some(Json::Array(items));
                }
                _ => return None,
            }
        }
    }
    fn string(&mut self) -> Option<String> {
        self.at += 1;
        let mut out = String::new();
        while self.at < self.bytes.len() {
            let b = self.bytes[self.at];
            if b == b'"' {
                self.at += 1;
                return Some(out);
            }
            if b == b'\\' {
                self.at += 1;
                let esc = *self.bytes.get(self.at)?;
                self.at += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let cp = self.hex4()?;
                        let ch = if (0xD800..=0xDBFF).contains(&cp) {
                            if self.bytes.get(self.at..self.at + 2) != Some(b"\\u") {
                                return None;
                            }
                            self.at += 2;
                            let low = self.hex4()?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return None;
                            }
                            char::from_u32(
                                0x10000 + (((cp - 0xD800) as u32) << 10) + ((low - 0xDC00) as u32),
                            )?
                        } else {
                            char::from_u32(cp as u32)?
                        };
                        out.push(ch);
                    }
                    _ => return None,
                }
            } else if b < 0x20 {
                return None;
            } else {
                let start = self.at;
                while self.at < self.bytes.len() {
                    let c = self.bytes[self.at];
                    if c == b'"' || c == b'\\' || c < 0x20 {
                        break;
                    }
                    self.at += 1;
                }
                out.push_str(core::str::from_utf8(&self.bytes[start..self.at]).ok()?);
            }
        }
        None
    }
    fn hex4(&mut self) -> Option<u16> {
        let slice = self.bytes.get(self.at..self.at + 4)?;
        self.at += 4;
        let s = core::str::from_utf8(slice).ok()?;
        u16::from_str_radix(s, 16).ok()
    }
    fn number(&mut self) -> Option<f64> {
        let start = self.at;
        if self.peek() == Some(b'-') {
            self.at += 1;
        }
        match self.peek()? {
            b'0' => self.at += 1,
            b'1'..=b'9' => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.at += 1;
                }
            }
            _ => return None,
        }
        if self.peek() == Some(b'.') {
            self.at += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.at += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return None;
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.at += 1;
            }
        }
        let s = core::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        let n = s.parse::<f64>().ok()?;
        n.is_finite().then_some(n)
    }
}
