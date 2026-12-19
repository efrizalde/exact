//! Project committed border boxes into explicitly requested resource fields.
use super::*;
use exact_core::scene_delta::{ReaderProjection, StringProperty};
use exact_plan::{ResourcesRow, TypeKind, TypesId};

mod chain;
pub use chain::NativeBand;

pub(super) type PendingViews = BTreeMap<SlotId, (u32, Option<[[i32; 4]; 4]>)>;

pub(crate) type Project = fn(&Plan, &ResourcesRow, Option<&Reading>) -> Option<Value>;

#[derive(Default, Clone, PartialEq)]
pub(crate) struct Reading {
    chain: Option<alloc::rc::Rc<[NativeBand]>>,
    frame: Option<[f64; 4]>,
    safe: Option<[i32; 4]>,
    regions: Option<[[i32; 4]; 5]>,
    minimum: Option<[i32; 4]>,
    keyboard: Option<Keyboard>,
    scroll: Option<ScrollValues>,
    guide: Option<[i32; 4]>,
    vertical_bar_edge: u8,
    sidebar_available: u8,
    bar: Option<[i32; 4]>,
    generation: u64,
}

#[derive(Clone, Copy, PartialEq)]
struct Keyboard {
    occupancy: [i32; 4],
    docked: bool,
    bottom: i32,
    guide: Option<[f64; 4]>,
    followed: Option<[i32; 4]>,
    tracking: Option<[u8; 2]>,
}

impl Keyboard {
    fn follow(&mut self, owner: &NativeBand, [x, y, w, h]: [f64; 4]) {
        let rect = owner.keyboard_frame.map(f64::from);
        self.guide = Some(match owner.keyboard_kind {
            1 => [x, y + h, w, 0.],
            2 | 3 => rect,
            _ => return,
        });
        self.docked = owner.keyboard_kind == 2;
        self.tracking =
            (owner.keyboard_tracking != 0).then_some([owner.keyboard_near, owner.keyboard_away]);
        self.followed = Some(match owner.keyboard_kind {
            2 => [0, 0, self.bottom, 0],
            3 => floating_overlap([x, y, w, h], rect),
            _ => [0; 4],
        });
    }
}

// A floating keyboard can enter through two adjacent edges. Covering a
// whole axis enters from neither side of that axis.
fn floating_overlap([x, y, w, h]: [f64; 4], [kx, ky, kw, kh]: [f64; 4]) -> [i32; 4] {
    if w <= 0. || h <= 0. || x >= kx + kw || y >= ky + kh || kx >= x + w || ky >= y + h {
        return [0; 4];
    }
    let axis = |start: f64, end: f64, low: f64, high: f64| {
        let units = |n: f64| (n * 64. + 0.5) as i32;
        match (low <= start, high >= end) {
            (true, false) => [units(high - start), 0],
            (false, true) => [0, units(end - low)],
            _ => [0, 0],
        }
    };
    let [left, right] = axis(x, x + w, kx, kx + kw);
    let [top, bottom] = axis(y, y + h, ky, ky + kh);
    [top, right, bottom, left]
}

// Only a mounted view knows its own margins and readable layout guide.
// Keep these observations separate from controller-based layout inputs.
fn measurement_fields(plan: &Plan, row: &ResourcesRow, family: &str) -> u8 {
    if plan.str(row.source) != "exactGeometry" {
        return 0;
    }
    let Some(field) = plan
        .type_(row.ty)
        .fields
        .iter()
        .map(|i| plan.field(i))
        .find(|f| plan.str(f.name) == family)
    else {
        return 0;
    };
    let Some(ty) = plan.type_(field.ty).elem else {
        return 0;
    };
    plan.type_(ty).fields.iter().fold(0, |mask, i| {
        let field = plan.field(i);
        mask | match plan.str(field.name) {
            "layoutMargins"
            | "layoutMarginsCorners"
            | "readableContent"
            | "readableContentCorners" => 1,
            "readableContentGuide" => 2,
            "adjustedContentInset" => 1,
            "frameLayoutGuide" => plan.type_(field.ty).fields.iter().fold(2, |axes, id| {
                axes | match plan.str(plan.field(id).name) {
                    "x" => 8,
                    "y" => 16,
                    _ => 0,
                }
            }),
            "contentLayoutGuide" => 4,
            _ => 0,
        }
    })
}

pub fn geometry_view(plan: &Plan) -> bool {
    plan.resources
        .iter()
        .any(|row| measurement_fields(plan, row, "observations") != 0)
}

fn wants(plan: &Plan, row: &ResourcesRow, group: &str, name: &str) -> bool {
    plan.str(row.source) == "exactGeometry"
        && plan.type_(row.ty).fields.iter().any(|id| {
            let field = plan.field(id);
            plan.str(field.name) == group
                && plan.type_(field.ty).elem.is_some_and(|ty| {
                    plan.type_(ty)
                        .fields
                        .iter()
                        .any(|i| plan.str(plan.field(i).name) == name)
                })
        })
}

/// Select edge observation and sidebar availability independently.
pub fn geometry_chrome(plan: &Plan) -> (bool, bool) {
    let reads = |name| {
        plan.resources
            .iter()
            .any(|row| wants(plan, row, "chrome", name))
    };
    (reads("verticalBarEdge"), reads("sidebarAvailable"))
}

pub fn geometry_bar(plan: &Plan) -> bool {
    plan.resources
        .iter()
        .any(|row| wants(plan, row, "observations", "bar"))
}

fn wants_tracking(plan: &Plan, row: &ResourcesRow) -> bool {
    wants(plan, row, "keyboard", "near") || wants(plan, row, "keyboard", "away")
}

pub fn geometry_keyboard_tracking(plan: &Plan) -> bool {
    plan.resources.iter().any(|row| wants_tracking(plan, row))
}

fn wants_guide(plan: &Plan, row: &ResourcesRow) -> bool {
    wants(plan, row, "keyboard", "guide")
        || wants(plan, row, "keyboard", "docked")
        || wants(plan, row, "observations", "keyboardUndocked")
        || wants_tracking(plan, row)
}

pub fn geometry_keyboard_guide(plan: &Plan) -> bool {
    plan.resources.iter().any(|row| wants_guide(plan, row))
}

/// A keyboard read can be the only reason to sample a mounted controller.
pub fn geometry_keyboard(plan: &Plan) -> bool {
    plan.resources.iter().any(|row| {
        plan.str(row.source) == "exactGeometry"
            && plan.type_(row.ty).fields.iter().any(|id| {
                let f = plan.field(id);
                match plan.str(f.name) {
                    "keyboard" => true,
                    "observations" => plan.type_(f.ty).elem.is_some_and(|ty| {
                        plan.type_(ty).fields.iter().any(|i| {
                            matches!(
                                plan.str(plan.field(i).name),
                                "keyboard" | "keyboardUndocked"
                            )
                        })
                    }),
                    _ => false,
                }
            })
    })
}

fn record(
    plan: &Plan,
    ty: TypesId,
    mut field: impl FnMut(&str, TypesId) -> Option<Value>,
) -> Option<Value> {
    let row = plan.type_(ty);
    if row.kind != TypeKind::Record {
        return None;
    }
    let mut fields = Vec::new();
    for id in row.fields.iter() {
        let f = plan.field(id);
        let value = field(plan.str(f.name), f.ty)?;
        if !value.conforms(plan, f.ty) {
            return None;
        }
        fields.push(value);
    }
    Some(Value::record(fields))
}

// Admission checks all nested types once. During publication an unavailable
// family needs no temporary record, even for a large requested shape.
#[derive(Clone, Copy)]
struct Projection<'a> {
    plan: &'a Plan,
    checking: bool,
}

impl Projection<'_> {
    fn optional(
        self,
        ty: TypesId,
        available: bool,
        read: impl FnOnce(TypesId) -> Option<Value>,
    ) -> Option<Value> {
        if !available && !self.checking {
            return Some(Value::NONE);
        }
        let plan = self.plan;
        let row = plan.type_(ty);
        if row.kind != TypeKind::Option {
            return None;
        }
        let inner = row.elem?;
        let value = read(inner)?;
        if !available && !value.conforms(plan, inner) {
            return None;
        }
        Some(if available {
            Value::some(value)
        } else {
            Value::NONE
        })
    }
}

fn lengths(plan: &Plan, ty: TypesId, names: [&str; 4], units: [i32; 4]) -> Option<Value> {
    record(plan, ty, |name, _| {
        let i = names.iter().position(|key| *key == name)?;
        Some(Value::Number(f64::from(units[i]) / 64.))
    })
}

const EDGES: [&str; 4] = ["top", "right", "bottom", "left"];

fn keyboard(fields: Projection<'_>, ty: TypesId, keys: Option<Keyboard>) -> Option<Value> {
    let plan = fields.plan;
    fields.optional(ty, keys.is_some(), |inner| {
        let rect = keys.map_or([0; 4], |k| k.occupancy);
        let guide = keys.and_then(|k| k.guide);
        let tracking = keys.and_then(|k| k.tracking);
        record(plan, inner, |name, field| match name {
            "docked" => fields.optional(field, true, |_| {
                Some(Value::Bool(keys.is_some_and(|k| k.docked)))
            }),
            "guide" => fields.optional(field, guide.is_some(), |ty| {
                record(plan, ty, |axis, _| {
                    let i = ["x", "y", "width", "height"]
                        .iter()
                        .position(|s| *s == axis)?;
                    Some(Value::Number(guide.unwrap_or_default()[i]))
                })
            }),
            "occupancy" => fields.optional(field, true, |ty| {
                lengths(plan, ty, ["x", "y", "width", "height"], rect)
            }),
            "near" | "away" => fields.optional(field, tracking.is_some(), |ty| {
                let mask = tracking.unwrap_or_default()[usize::from(name == "away")];
                record(plan, ty, |edge, _| {
                    let i = EDGES.iter().position(|&key| key == edge)?;
                    Some(Value::Bool(mask & (1 << i) != 0))
                })
            }),
            _ => None,
        })
    })
}

pub(crate) fn project(plan: &Plan, row: &ResourcesRow, reading: Option<&Reading>) -> Option<Value> {
    let fields = Projection {
        plan,
        checking: reading.is_none(),
    };
    let empty = Reading::default();
    let reading = reading.unwrap_or(&empty);
    let ty = row.ty;
    if plan.str(row.source) == "exactNativeChain" {
        return chain::project(fields, ty, reading);
    }
    let available = reading.frame.is_some();
    let [x, y, width, height] = reading.frame.unwrap_or_default();
    record(plan, ty, |name, ty| match name {
        "available" => Some(Value::Bool(available)),
        "generation" => Some(Value::Number(reading.generation as f64)),
        "frame" | "size" => fields.optional(ty, available, |inner| {
            record(plan, inner, |axis, _| {
                Some(Value::Number(match axis {
                    "x" if name == "frame" => x,
                    "y" if name == "frame" => y,
                    "width" => width,
                    "height" => height,
                    _ => return None,
                }))
            })
        }),
        "observations" => fields.optional(ty, available, |inner| {
            record(plan, inner, |family, edges| {
                let band = match family {
                    "safeArea" => reading.safe,
                    "safeAreaCorners" => reading.regions.map(|r| r[0]),
                    "layoutMargins" => reading.regions.map(|r| r[1]),
                    "layoutMarginsCorners" => reading.regions.map(|r| r[2]),
                    "readableContent" => reading.regions.map(|r| r[3]),
                    "readableContentCorners" => reading.regions.map(|r| r[4]),
                    "systemMinimumLayoutMargins" => reading.minimum,
                    "keyboard" => reading.keyboard.map(|k| [0, 0, k.bottom, 0]),
                    "readableContentGuide" => reading.guide,
                    "keyboardUndocked" => reading.keyboard.and_then(|k| k.followed),
                    "bar" => reading.bar,
                    _ => return None,
                };
                fields.optional(edges, band.is_some(), |ty| {
                    lengths(plan, ty, EDGES, band.unwrap_or_default())
                })
            })
        }),
        "keyboard" => keyboard(fields, ty, reading.keyboard),
        "scroll" => fields.optional(ty, reading.scroll.is_some(), |ty| {
            let [insets, frame, content] = reading.scroll.unwrap_or_default();
            record(plan, ty, |field, ty| {
                let axes = ["x", "y", "width", "height"];
                let (keys, values) = match field {
                    "adjustedContentInset" => (EDGES, insets),
                    "frameLayoutGuide" => (axes, frame),
                    "contentLayoutGuide" => (axes, content),
                    _ => return None,
                };
                record(plan, ty, |key, _| {
                    let index = keys.iter().position(|name| *name == key)?;
                    Some(Value::Number(f64::from(values[index])))
                })
            })
        }),
        "chrome" => fields.optional(
            ty,
            reading.vertical_bar_edge != 0 || reading.sidebar_available != 0,
            |ty| {
                record(plan, ty, |field, ty| match field {
                    "verticalBarEdge" => {
                        fields.optional(ty, reading.vertical_bar_edge != 0, |_| {
                            Some(Value::str(
                                ["", "unspecified", "leading", "trailing"]
                                    .get(reading.vertical_bar_edge as usize)?,
                            ))
                        })
                    }
                    "overscan" => fields.optional(ty, false, |_| Some(Value::str(""))),
                    "sidebarAvailable" => {
                        fields.optional(ty, reading.sidebar_available != 0, |_| {
                            Some(Value::Bool(reading.sidebar_available == 2))
                        })
                    }
                    _ => None,
                })
            },
        ),
        _ => None,
    })
}

pub(crate) fn checked(plan: &Plan, row: &ResourcesRow, project: Option<Project>) -> Option<Value> {
    if !row.each.is_empty()
        || row.keep
        || row.initial.len != 0
        || row.placeholder_value.len != 0
        || exact_core_data::host_facts::literal_target(plan, row)?.is_empty()
    {
        return None;
    }
    project?(plan, row, None)
}

#[derive(Clone, Copy, PartialEq)]
struct ViewMeasurement {
    slot: SlotId,
    generation: u32,
    regions: Option<[[i32; 4]; 5]>,
    guide: Option<[i32; 4]>,
}

// One native measurement per literal id across all readers of a family.
struct Request<T> {
    first: usize,
    fields: u8,
    measured: Option<T>,
}

fn request<'a, T>(
    plan: &'a Plan,
    row: &ResourcesRow,
    index: usize,
    fields: u8,
    targets: &mut BTreeMap<&'a str, usize>,
    requests: &mut Vec<Request<T>>,
) -> Result<Option<usize>, String> {
    if fields == 0 {
        return Ok(None);
    }
    let name =
        exact_core_data::host_facts::literal_target(plan, row).ok_or("missing geometry target")?;
    let id = *targets.entry(name).or_insert_with(|| {
        requests.push(Request {
            first: index,
            fields: 0,
            measured: None,
        });
        requests.len() - 1
    });
    requests[id].fields |= fields;
    Ok(Some(id))
}

// The clip adjustment and both guides describe one native layout.
type ScrollValues = [[f32; 4]; 3];

struct Entry {
    view: Option<usize>,
    target: Option<SlotId>,
    scroll: Option<usize>,
    wants_guide: bool,
    wants_edge: bool,
    wants_sidebar: bool,
    wants_bar: bool,
    reading: Reading,
    answer: Value,
}

pub(super) struct Samples {
    project: Project,
    safe: bool,
    keyboard: bool,
    chain: bool,
    entries: BTreeMap<usize, Entry>,
    views: Vec<Request<ViewMeasurement>>,
    scrolls: Vec<Request<(SlotId, u32, ScrollValues)>>,
    view_targets: BTreeMap<SlotId, usize>,
    generation: u64,
}

impl Samples {
    pub(super) fn new(plan: &Plan, project: Option<Project>) -> Result<Option<Box<Self>>, String> {
        let Some(project) = project else {
            return Ok(None);
        };
        let mut entries = BTreeMap::new();
        let mut requests = BTreeMap::new();
        let mut views = Vec::new();
        let mut ports = BTreeMap::new();
        let mut scrolls = Vec::new();
        let mut safe = false;
        let mut chain = false;
        for (index, row) in plan.resources.iter().enumerate() {
            if matches!(plan.str(row.source), "exactGeometry" | "exactNativeChain") {
                let wants_guide = wants_guide(plan, row);
                let wants_edge = wants(plan, row, "chrome", "verticalBarEdge");
                let wants_bar = wants(plan, row, "observations", "bar");
                let wants_sidebar = wants(plan, row, "chrome", "sidebarAvailable");
                chain |= plan.str(row.source) == "exactNativeChain"
                    || wants_edge
                    || wants_bar
                    || wants_sidebar
                    || wants_guide;
                safe |= plan
                    .type_(row.ty)
                    .fields
                    .iter()
                    .any(|i| plan.str(plan.field(i).name) == "observations");
                let answer = project(plan, row, Some(&Reading::default()))
                    .ok_or("invalid geometry shape")?;
                let fields = measurement_fields(plan, row, "observations");
                let view = request(plan, row, index, fields, &mut requests, &mut views)?;
                let fields = measurement_fields(plan, row, "scroll");
                let scroll = request(plan, row, index, fields, &mut ports, &mut scrolls)?;
                entries.insert(
                    index,
                    Entry {
                        target: None,
                        view,
                        wants_guide,
                        wants_edge,
                        wants_sidebar,
                        wants_bar,
                        scroll,
                        reading: Reading::default(),
                        answer,
                    },
                );
            }
        }
        Ok((!entries.is_empty()).then(|| {
            Box::new(Self {
                project,
                entries,
                views,
                scrolls,
                view_targets: BTreeMap::new(),
                safe,
                keyboard: geometry_keyboard(plan),
                chain,
                generation: 0,
            })
        }))
    }

    pub(super) fn answer(&self, index: usize) -> Option<Value> {
        self.entries.get(&index).map(|entry| entry.answer.clone())
    }
}

// Reuse mounted slots only while their generation and element id still match.
// Resolve all missing targets in one pass, including two shapes reading the same box.
fn targets<'a>(
    plan: &'a Plan,
    reader: &ReaderProjection,
    samples: &Samples,
) -> BTreeMap<&'a str, Option<SlotId>> {
    let mut ids = BTreeMap::new();
    let mut missing = 0;
    for (&index, entry) in &samples.entries {
        let name =
            exact_core_data::host_facts::literal_target(plan, &plan.resources[index]).unwrap();
        ids.entry(name).or_insert_with(|| {
            let slot = entry.target.filter(|id| {
                reader
                    .get(*id)
                    .and_then(|row| row.properties.string(StringProperty::Id))
                    .is_some_and(|text| text.with_str(|value| value == name))
            });
            missing += usize::from(slot.is_none());
            slot
        });
    }
    for index in 0..reader.len() {
        if missing == 0 {
            break;
        }
        let Some(row) = reader.node_at(index) else {
            continue;
        };
        if let Some(id) = row.properties.string(StringProperty::Id) {
            id.with_str(|name| {
                if let Some(slot @ None) = ids.get_mut(name) {
                    *slot = Some(row.id);
                    missing -= 1;
                }
            });
        }
    }
    ids
}

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    pub fn reads_geometry(&self) -> bool {
        DATA && self.state.as_ref().is_some_and(|s| s.geometry.is_some())
    }

    pub fn reads_native_chain(&self) -> bool {
        DATA && self
            .state
            .as_ref()
            .and_then(|s| s.geometry.as_ref())
            .is_some_and(|g| g.chain)
    }

    pub fn reads_keyboard_geometry(&self) -> bool {
        DATA && self
            .state
            .as_ref()
            .and_then(|s| s.geometry.as_ref())
            .is_some_and(|g| g.keyboard)
    }

    pub fn reads_safe_geometry(&self) -> bool {
        DATA && self
            .state
            .as_ref()
            .and_then(|s| s.geometry.as_ref())
            .is_some_and(|g| g.safe)
    }

    fn commit_view_regions(&mut self) -> Result<(), String> {
        let mut pending = self.pending_views.take();
        let Some(views) = self.core.layout_driver().and_then(|d| d.view_regions()) else {
            return Ok(());
        };
        if views.is_empty() || (pending.is_none() && self.window_reader().is_none()) {
            return Ok(());
        }
        let reader = self.reader();
        let style = self.style_reader();
        let stamp = |slot| {
            style
                .list_generation(slot)
                .or_else(|| reader.get(slot).map(|node| node.mount_generation))
        };
        if let Some(reports) = pending.as_mut() {
            reports.retain(|&slot, (generation, _)| {
                views.contains_key(&slot) && stamp(slot) == Some(*generation)
            });
        }
        // A collection can reuse a slot for a different mounted view.
        if self.window_reader().is_some() {
            for (&slot, view) in views {
                if view.measured.is_some() && stamp(slot) != Some(view.generation) {
                    pending
                        .get_or_insert_with(Default::default)
                        .entry(slot)
                        .or_insert((0, None));
                }
            }
        }
        let Some(reports) = pending.filter(|p| !p.is_empty()) else {
            return Ok(());
        };
        self.core
            .turn(|turn| {
                for (&slot, &(generation, bands)) in reports.iter() {
                    turn.set_view_regions(slot, generation, bands)?;
                }
                Ok(())
            })
            .map_err(|e| format!("view region commit refused: {e:?}"))
    }

    /// Combine readers of the same element before sampling its native view.
    pub fn next_view_target(&self, cursor: &mut usize) -> Option<(SlotId, u8)> {
        let resources = self.state.as_ref().and_then(|s| s.geometry.as_deref());
        let views = self.core.layout_driver().and_then(|d| d.view_regions());
        let count = resources.map_or(0, |s| s.views.len());
        if let Some(samples) = resources {
            while let Some(request) = samples.views.get(*cursor) {
                *cursor += 1;
                if let Some(slot) = samples.entries.get(&request.first)?.target {
                    let layout = views
                        .and_then(|v| v.get(&slot))
                        .is_some_and(|r| r.edges != 0);
                    return Some((slot, request.fields | u8::from(layout)));
                }
            }
        }
        let start = SlotId::initial(u32::try_from(*cursor - count).ok()?);
        for (&slot, reader) in views?.range(start..) {
            *cursor = count + slot.slot as usize + 1;
            if reader.edges != 0 && !resources.is_some_and(|s| s.view_targets.contains_key(&slot)) {
                return Some((slot, 1));
            }
        }
        None
    }

    pub fn set_view_geometry(
        &mut self,
        slot: SlotId,
        generation: u32,
        regions: Option<[[i32; 4]; 5]>,
        guide: Option<[i32; 4]>,
    ) -> bool {
        let mut changed = false;
        if let Some(reader) = self
            .core
            .layout_driver()
            .and_then(|d| d.view_regions())
            .and_then(|views| views.get(&slot))
            .filter(|r| r.edges != 0)
        {
            let local = regions.map(|[_, a, b, c, d]| [a, b, c, d]);
            let pending = self.pending_views.as_ref().and_then(|p| p.get(&slot));
            let (stamp, old) = match pending {
                Some((stamp, old)) => (*stamp, old.as_ref()),
                None => (reader.generation, reader.measured.as_deref()),
            };
            if (stamp != generation && old.is_some()) || reader.changed(old, local.as_ref()) {
                self.pending_views
                    .get_or_insert_with(Default::default)
                    .insert(slot, (generation, local));
                changed = true;
            }
        }
        let Some(samples) = self.state.as_mut().and_then(|s| s.geometry.as_mut()) else {
            return changed;
        };
        let Some(&index) = samples.view_targets.get(&slot) else {
            return changed;
        };
        let view = &mut samples.views[index];
        let regions = regions.filter(|_| view.fields & 1 != 0);
        let guide = guide.filter(|_| view.fields & 2 != 0);
        let next = (regions.is_some() || guide.is_some()).then_some(ViewMeasurement {
            slot,
            generation,
            regions,
            guide,
        });
        if view.measured == next {
            return changed;
        }
        view.measured = next;
        true
    }

    /// One visit per literal scroll id, even when readers request different fields.
    pub fn next_scroll_target(
        &self,
        cursor: &mut usize,
    ) -> Option<(SlotId, u8, Option<(u32, ScrollValues)>)> {
        let samples = self.state.as_ref()?.geometry.as_ref()?;
        while let Some(request) = samples.scrolls.get(*cursor) {
            *cursor += 1;
            if let Some(slot) = samples.entries.get(&request.first)?.target {
                let prior = request.measured.and_then(|(target, generation, values)| {
                    (target == slot).then_some((generation, values))
                });
                return Some((slot, request.fields, prior));
            }
        }
        None
    }

    pub fn set_scroll_geometry(
        &mut self,
        slot: SlotId,
        generation: u32,
        values: Option<ScrollValues>,
    ) -> bool {
        let Some(samples) = self.state.as_mut().and_then(|s| s.geometry.as_mut()) else {
            return false;
        };
        let mut changed = false;
        for request in &mut samples.scrolls {
            if samples.entries[&request.first].target != Some(slot) {
                continue;
            }
            let next = values.map(|mut rows| {
                for (i, row) in rows.iter_mut().enumerate() {
                    if request.fields & (1 << i) == 0 {
                        *row = [0.; 4];
                    }
                }
                if request.fields & 8 == 0 {
                    rows[1][0] = 0.;
                }
                if request.fields & 16 == 0 {
                    rows[1][1] = 0.;
                }
                (slot, generation, rows)
            });
            if request.measured != next {
                request.measured = next;
                changed = true;
            }
        }
        changed
    }

    fn read_box(&self, slot: SlotId, document: Option<OwnerBlock>) -> Option<Reading> {
        let frame = self.owner_frame(slot, document)?;
        let [x, y, width, height] = frame.rect;
        let clip = |owner: OwnerBlock, band| {
            if frame.consumed {
                [0; 4]
            } else {
                owner.overlap_with(band, x, y, width, height)
            }
        };
        Some(Reading {
            chain: None,
            scroll: None,
            guide: None,
            vertical_bar_edge: 0,
            sidebar_available: 0,
            bar: None,
            frame: Some(frame.rect.map(|v| v as f64 / 64.)),
            safe: frame.owner.map(|owner| clip(owner, owner.band)),
            minimum: frame.owner.and_then(|owner| {
                let [left, right] = owner.minimum_margins?;
                Some(clip(owner, [0, right, 0, left]))
            }),
            keyboard: frame.owner.and_then(|owner| {
                let depth = owner.keyboard?;
                Some(Keyboard {
                    docked: depth > 0,
                    occupancy: [0, owner.size.height - depth, owner.size.width, depth],
                    guide: None,
                    followed: None,
                    tracking: None,
                    bottom: clip(owner, [0, 0, depth, 0])[2],
                })
            }),
            regions: frame
                .owner
                .and_then(|owner| owner.regions.map(|bands| bands.map(|b| clip(owner, b)))),
            generation: 0,
        })
    }

    /// Settle geometry after the producing commit, before freezing the next scene.
    /// Changes to the generation alone never demand a new answer.
    pub fn prepare_geometry(
        &mut self,
        host: &mut exact_core::HostPublication,
        environment: impl FnOnce() -> (
            exact_core::layout_seam::LayoutEnv,
            Option<alloc::rc::Rc<[NativeBand]>>,
            bool,
        ),
    ) -> Result<(), String> {
        if !host.dirty() || host.in_flight() {
            return Ok(());
        }
        // A single native layout can report several views. Commit them together
        // before projecting geometry, even for a plan without data resources.
        self.commit_view_regions()?;
        if !DATA || !self.reads_geometry() {
            return Ok(());
        }
        let (env, bands, measured_keyboard) = environment();
        let mut document =
            OwnerBlock::from_points(env.viewport[0], env.viewport[1], env.safe_area, true);
        if let Some(owner) = &mut document {
            owner.regions = env.regions.units();
            if measured_keyboard {
                let depth = f64::from(env.keyboard_height - env.keyboard_gap) * 64.;
                owner.keyboard = Some(((depth + 0.5) as i32).clamp(0, owner.size.height));
            }
        }
        for turn in 0..=8 {
            let state = self.state.as_ref().unwrap();
            let samples = state.geometry.as_ref().unwrap();
            let reader = self.reader();
            let ids = targets(&self.plan, &reader, samples);
            let generation = reader.epoch().max(samples.generation + 1);
            let mut updates = BTreeMap::new();
            for (&index, entry) in &samples.entries {
                let row = &self.plan.resources[index];
                let name = exact_core_data::host_facts::literal_target(&self.plan, row).unwrap();
                let target = ids[name];
                let mut reading = if self.plan.str(row.source) == "exactNativeChain" {
                    Reading {
                        chain: target.and_then(|id| self.native_chain(id, bands.as_ref())),
                        ..Reading::default()
                    }
                } else {
                    target
                        .and_then(|id| self.read_box(id, document))
                        .unwrap_or_default()
                };
                if let Some(frame) = reading.frame.filter(|_| {
                    entry.wants_bar || entry.wants_edge || entry.wants_sidebar || entry.wants_guide
                }) {
                    if let Some(owner) = target
                        .and_then(|id| self.native_chain(id, bands.as_ref()))
                        .and_then(|chain| chain.first().copied())
                    {
                        if entry.wants_guide {
                            if let Some(keys) = &mut reading.keyboard {
                                keys.follow(&owner, frame);
                            }
                        }
                        if entry.wants_bar && owner.bar_side != 0 {
                            let width = (f64::from(owner.bar_width) * 64. + 0.5) as i32;
                            reading.bar = Some(match owner.bar_side {
                                2 => [0, 0, 0, width],
                                3 => [0, width, 0, 0],
                                _ => [0; 4],
                            });
                        }
                        if entry.wants_edge {
                            reading.vertical_bar_edge = owner.vertical_bar_edge;
                        }
                        if entry.wants_sidebar {
                            reading.sidebar_available = owner.sidebar_available;
                        }
                    }
                }
                // A recycled row can retain its slot while changing mount generation.
                let current = |generation: u32| {
                    let Some(slot) = target else { return false };
                    if entry.target != target || reading.frame.is_none() {
                        return false;
                    }
                    let stamp = if const { SELECT & crate::WINDOWS != 0 } {
                        self.style_reader().list_generation(slot)
                    } else {
                        None
                    };
                    stamp.or_else(|| reader.get(slot).map(|node| node.mount_generation))
                        == Some(generation)
                };
                let view = entry
                    .view
                    .and_then(|i| samples.views[i].measured.as_ref())
                    .filter(|v| target == Some(v.slot) && current(v.generation));
                if let Some(v) = view {
                    reading.guide = v.guide;
                    if let Some(mut measured) = v.regions {
                        if let Some(projected) = reading.regions {
                            measured[0] = projected[0];
                        }
                        reading.regions = Some(measured);
                    }
                }
                reading.scroll = entry
                    .scroll
                    .and_then(|i| samples.scrolls[i].measured)
                    .filter(|(slot, generation, _)| Some(*slot) == target && current(*generation))
                    .map(|(_, _, values)| values);
                reading.generation = entry.reading.generation;
                let project = |reading: &Reading| {
                    (samples.project)(&self.plan, row, Some(reading)).expect("admitted geometry")
                };
                if entry.target == target
                    && (reading == entry.reading || project(&reading) == entry.answer)
                {
                    continue;
                }
                reading.generation = generation;
                updates.insert(
                    index,
                    Entry {
                        target,
                        view: entry.view,
                        scroll: entry.scroll,
                        wants_guide: entry.wants_guide,
                        wants_edge: entry.wants_edge,
                        wants_sidebar: entry.wants_sidebar,
                        wants_bar: entry.wants_bar,
                        answer: project(&reading),
                        reading,
                    },
                );
            }
            if updates.is_empty() {
                break;
            }
            if turn == 8 {
                #[cfg(debug_assertions)]
                self.journal.push("geometry-feedback".into());
                break;
            }
            let demands = updates.keys().map(|&i| (i, Demand::Refresh)).collect();
            let install = |state: &mut State, updates: &mut BTreeMap<usize, Entry>| {
                let entries = &mut state.geometry.as_mut().unwrap().entries;
                for (i, entry) in updates {
                    core::mem::swap(entries.get_mut(i).unwrap(), entry);
                }
            };
            install(self.state.as_mut().unwrap(), &mut updates);
            if let Err(error) = self.settle(
                &Default::default(),
                |_, _| {
                    Ok(ActionIntents {
                        demands,
                        ..Default::default()
                    })
                },
                |_, _| Ok(()),
            ) {
                install(self.state.as_mut().unwrap(), &mut updates);
                return Err(format!("geometry commit refused: {error:?}"));
            }
            let samples = self.state.as_mut().unwrap().geometry.as_mut().unwrap();
            for (index, prior) in updates {
                if prior.target == samples.entries[&index].target {
                    continue;
                }
                if let Some(scroll) = prior.scroll {
                    samples.scrolls[scroll].measured = None;
                }
                if let Some(view) = prior.view {
                    if samples.views[view].first == index {
                        samples.views[view].measured = None;
                        if let Some(slot) = prior.target {
                            if samples.view_targets.get(&slot) == Some(&view) {
                                samples.view_targets.remove(&slot);
                            }
                        }
                        if let Some(slot) = samples.entries[&index].target {
                            samples.view_targets.insert(slot, view);
                        }
                    }
                }
            }
            samples.generation = generation;
        }
        Ok(())
    }
}
