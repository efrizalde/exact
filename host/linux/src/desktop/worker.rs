//! The worker is the sole owner of the app. An input names the visit the user saw.
use super::*;
use crate::{paint, Host, Rect};
use backend::{Backend, Surface};
use exact_engine_api::Engine;
use exact_scene::{flag, state, Authored, Role, Text};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

mod input;
use input::Visits;
pub(super) use input::{watch_parent, Action, Receipt, Target};

pub(super) struct Port {
    pub extent: (i32, i32),
    pub hide_bars: bool,
    pub quiet: Option<(f64, f64)>,
    pub rows: Option<(i32, i32)>,
    pub snap: [scroll::Stops; 2],
}

#[cfg(feature = "providers")]
impl Control {
    pub fn child_data(&self) -> Result<(&str, &str), String> {
        self.child
            .as_deref()
            .and_then(|data| data.split_once('\0'))
            .ok_or_else(|| "invalid Linux view payload".into())
    }
}

pub(super) struct Control {
    pub palette: paint::Palette,
    #[cfg(feature = "providers")]
    child: Option<String>,
    #[cfg(feature = "commands")]
    pub picker: Option<std::sync::Arc<exact_core_engine::forms::Picker>>,
    #[cfg(feature = "commands")]
    pub form: Option<Box<exact_core_engine::forms::FormState>>,
    #[cfg(feature = "commands")]
    pub choices: Option<std::sync::Arc<exact_core_engine::forms::Choices>>,
    #[cfg(feature = "transfers")]
    pub transfer: Option<Box<drag::Site>>,
    #[cfg(feature = "reader-trial")]
    pub document: Option<Box<reader::Packet>>,
    #[cfg(feature = "showcase")]
    pub region: Option<Box<regions::Packet>>,
    pub port: Option<Port>,
    pub sticky: Option<scroll::Sticky>,
    pub material: Option<u32>,
    pub background: Option<exact_scene::Paint>,
    pub target: Target,
    pub kind: Kind,
    pub rect: Rect,
    pub enabled: bool,
    pub title: String,
    pub runs: Vec<text::Run>,
    pub name: String,
    pub meta: exact_core_engine::TerminalNodeMeta,
    pub menu: Option<Box<layers::Command>>,
    #[cfg(all(feature = "commands", feature = "origin"))]
    pub link: Option<std::sync::Arc<origin::links::Link>>,
    pub handle: Option<Box<height::Handle>>,
    pub role: Role,
    pub state: u32,
    pub value: u32,
    pub symbol: Option<&'static str>,
    pub graphic: Option<vector::Graphic>,
    pub photo: Option<raster::Photo>,
    pub multiline: bool,
    pub hidden: bool,
    pub parent: Option<Target>,
    pub group: bool,
    pub passive: bool,
    pub modal: bool,
    pub font: Option<f32>,
    pub ink: Option<u32>,
    pub style: Option<exact_scene::TextStyle>,
}

fn material(palette: paint::Palette, meta: &exact_core_engine::TerminalNodeMeta) -> Option<u32> {
    let base = match meta.background_material.as_deref()? {
        "glass" if palette.dark => 0x202024aa,
        "glass" => 0xe9e9eeaa,
        "glass-clear" => 0xffffff60,
        _ => return None,
    };
    Some(meta.glass_tint.map_or(base, |pair| palette.pick(pair)))
}

pub(super) struct Modal {
    pub material: Option<u32>,
    pub radius: f32,
    pub title: String,
    pub rect: Rect,
    pub alert: bool,
}

fn background_bytes(frame: &crate::Frame, shown: Option<&crate::Frame>) -> Option<Vec<u8>> {
    if shown == Some(frame) {
        return None;
    }
    let pixels = &frame.pixels;
    if pixels.len() > 1 && pixels[1..] == pixels[..pixels.len() - 1] {
        return Some(pixels[0].to_ne_bytes().to_vec());
    }
    Some(pixels.iter().flat_map(|p| p.to_ne_bytes()).collect())
}

pub(super) enum Background {
    Pixels(Vec<u8>),
    Fills(Vec<paint::Quad>),
}

#[derive(Default)]
pub(super) struct Frame {
    #[cfg(feature = "origin")]
    pub refusal: Option<Box<origin::startup::Prompt>>,
    #[cfg(feature = "signed-live")]
    pub step: Step,
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    pub reload: bool,
    pub activation: bool,
    #[cfg(feature = "providers")]
    pub view_commands: Vec<crate::providers::ViewCommand>,
    #[cfg(feature = "account")]
    pub screen: account::Screen,
    #[cfg(feature = "commands")]
    pub commands: commands::Bindings,
    #[cfg(feature = "commands")]
    pub epoch: u64,
    pub title: Option<String>,
    pub url: String,
    pub live: Vec<(Target, bool, String)>,
    // None retains the presented ground. One native-endian RGB24 word fills the viewport.
    pub background: Option<Background>,
    pub size: (u32, u32),
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    pub projections: Vec<canvas::Layer>,
    pub controls: Vec<Control>,
    pub layers: layers::Stack,
    pub dialog: Option<Modal>,
    pub back: Option<u64>,
    pub edit: u64,
    pub receipt: Receipt,
    pub parts: HashMap<u32, exact_core_engine::ReorderPart>,
    pub blur: Option<crate::host::Editor>,
    pub aim: Vec<(u32, crate::host::Aimed)>,
}

mod live;
use live::LiveRegions;

pub(super) const PIXEL_LIMIT: i32 = 16_777_216;

pub(super) fn dimensions(w: i32, h: i32) -> Result<(u32, u32), String> {
    match w.checked_mul(h) {
        Some(1..=PIXEL_LIMIT) if w > 0 => Ok((w as u32, h as u32)),
        _ => Err("Linux window exceeds the 16 megapixel limit".into()),
    }
}

#[cfg_attr(test, derive(Default))]
struct Pictures<'a> {
    palette: paint::Palette,
    #[cfg(feature = "commands")]
    panes: &'a [String],
    #[cfg(feature = "reader-trial")]
    documents: Option<&'a reader::Documents>,
    #[cfg(feature = "showcase")]
    registry: Option<&'a dyn regions::Registry>,
    drawings: HashMap<u32, vector::Graphic>,
    photos: HashMap<u32, raster::Photo>,
    images: &'a [exact_core_engine::ImageNodeRow],
}

#[cfg(test)]
#[path = "../../tests/desktop/projection.rs"]
mod tests;

// Large sets cost more to composite than one painted viewport.
const MAX_MOVING: usize = 512;

fn limit_fills(frame: &mut crate::Frame, fills: &mut Vec<paint::Quad>) {
    // Charge the full rounded image even when most of it is clipped.
    let pixels = fills
        .iter()
        .filter(|q| q.radius != 0)
        .map(|q| q.rect.w as u64 * q.rect.h as u64)
        .sum::<u64>();
    let viewport = u64::from(frame.width) * u64::from(frame.height);
    if fills.len() > 2 * MAX_MOVING || pixels > (2 * viewport).min(1 << 20) {
        *frame = crate::Frame::new(frame.width, frame.height, paint::GROUND);
        for fill in fills.drain(..) {
            fill.rasterize(frame);
        }
    }
}

fn reserve_list(controls: &mut Vec<Control>, mounted: usize) {
    let slots = (1 + 2 * mounted.min(63)).next_power_of_two();
    controls.reserve(slots.saturating_sub(controls.len()));
}

fn project<const MOTION: bool>(
    fills: &mut Vec<paint::Quad>,
    host: &Surface<'_>,
    ground: Option<crate::Frame>,
    visits: Visits,
    routed: bool,
    parts: &HashMap<u32, exact_core_engine::ReorderPart>,
    Pictures {
        palette,
        #[cfg(feature = "commands")]
        panes,
        #[cfg(feature = "reader-trial")]
        documents,
        #[cfg(feature = "showcase")]
        registry,
        mut drawings,
        mut photos,
        images,
    }: Pictures<'_>,
    #[cfg(feature = "world-trial")] receipt: &mut Receipt,
) -> Result<(crate::Painted, Vec<Control>, Option<Modal>), String> {
    let active = visits.active;
    let scene = host.view.snapshot;
    let companion = host.view.companion;
    #[cfg(all(feature = "commands", feature = "origin"))]
    let addresses = std::cell::OnceCell::new();
    for meta in companion.nodes.values() {
        if let Some(data) = &meta.dataset {
            api::check_dataset_for::<MOTION>(data, meta.has_gesture)?;
        }
    }
    let symbol_ink = images
        .iter()
        .filter(|row| row.kind == 2)
        .filter_map(|row| Some((row.node, row.tint?)))
        .collect::<HashMap<_, _>>();
    let top = companion.open_modals.last().and_then(|id| {
        companion.nodes.iter().find_map(|(&node, m)| {
            (m.id.as_ref() == Some(id) || m.test_id.as_ref() == Some(id)).then_some(node)
        })
    });
    let mut dialog = None;
    let mut in_dialog = false;
    let mut controls = Vec::new();
    let mut delegated = std::collections::HashSet::new();
    let mut groups = HashMap::new();
    let mut unsupported = None;
    #[cfg(feature = "world-trial")]
    {
        receipt.canvas = None;
    }
    let over_world = ground.is_some();
    let mut canvas = ground.as_ref().map(crate::Frame::bounds);
    let mut native = |node: u32, kind: Kind, mut rect: crate::Rect, palette: paint::Palette| {
        if kind == Kind::Canvas && canvas == Some(rect) {
            #[cfg(feature = "world-trial")]
            if top.is_none() && !host.inert(node) {
                let generation = scene.item(node).unwrap().node.generation;
                receipt.canvas = Some((
                    Target {
                        visit: active,
                        node,
                        generation,
                    },
                    host.view.size,
                ));
            }
            canvas = None;
            return true;
        }
        if delegated.contains(&node) || matches!(kind, Kind::SvgPart | Kind::Head) {
            return true;
        }
        let item = scene.item(node).unwrap();
        let flags = item.node.flags;
        // The sparse display omits ordinary boxes. Their children remain visible.
        let mut meta = companion.nodes.get(&node).cloned().unwrap_or_else(|| {
            exact_core_engine::TerminalNodeMeta {
                opacity: 1.,
                ..Default::default()
            }
        });
        if matches!(kind, Kind::Button | Kind::Pressable) {
            meta.retain_focus = companion.retains_focus(scene, node);
        }
        let mut name = scene.name(node).unwrap_or_default();
        let role = if meta.href.is_some() {
            Role::Link
        } else {
            scene.role(node).unwrap_or(Role::None)
        };
        let authored = scene
            .row::<Authored>(node)
            .map(|(r, _)| *r)
            .unwrap_or_default();
        if meta.semantic_tag.as_deref() == Some("dialog") {
            in_dialog = true;
            if top == Some(node) {
                dialog = Some(Modal {
                    material: material(palette, &meta),
                    radius: scene
                        .row::<exact_scene::Paint>(node)
                        .map_or(0., |(p, _)| p.top_left_x),
                    rect,
                    title: name,
                    alert: role == Role::Alertdialog,
                });
            }
            return false;
        }
        if in_dialog && dialog.is_none() {
            return true;
        }
        let target = Target {
            // Covering a page suspends its input. Replacing the widgets
            // would also discard drafts and the GTK scroll adjustments.
            visit: if in_dialog { active } else { visits.page },
            node,
            generation: item.node.generation,
        };
        let icon = |n| {
            companion
                .nodes
                .get(&n)?
                .image_source
                .as_deref()
                .and_then(api::symbol)
        };
        let mut symbol = icon(node);
        let mut photo = photos.remove(&node);
        let mut graphic = drawings.remove(&node);
        let mut group = false;
        let mut passive = false;
        let mut port = None;
        let mut ancestor = scene.parent(node);
        let root = companion.menu_root(node);
        let mut moving = meta.has_gesture || meta.height_owner || root;
        let mut in_port = false;
        let mut top = item.node.y;
        let mut sticky = None;
        while let Some(id) = ancestor {
            if companion.menu_root(id) {
                moving = true;
                break;
            }
            moving |= companion
                .nodes
                .get(&id)
                .is_some_and(|m| m.has_gesture || m.height_owner);
            if scene
                .item(id)
                .is_some_and(|a| a.node.flags & flag::SCROLLS != 0)
            {
                in_port = true;
                if meta.sticky {
                    if let Some(&(owner, _, _)) = groups.get(&id) {
                        let parent = scene.parent(node).and_then(|p| scene.item(p)).unwrap();
                        let travel = (parent.node.height - item.node.y - item.node.height).max(0.);
                        sticky = Some(scroll::Sticky { owner, top, travel });
                    }
                }
                break;
            }
            if let Some(a) = scene.item(id) {
                let parent_kind = Kind::of(a.node.kind);
                moving |= parent_kind == Some(Kind::Pressable)
                    || (cfg!(feature = "canvas-trial") && parent_kind == Some(Kind::Canvas));
                top += a.node.y;
            }
            ancestor = scene.parent(id);
        }
        let raised = scene
            .row::<exact_scene::PaintOrder>(node)
            .is_some_and(|(r, _)| r.rank > 1);
        let background = palette.box_paint(scene, node).filter(|p| {
            in_port
                || (cfg!(feature = "canvas-trial") && kind == Kind::Canvas)
                || material(palette, &meta).is_some()
                || moving
                || (over_world
                    && (p.background_light & 255 != 0 || p.top + p.bottom + p.left + p.right > 0.))
                || matches!(kind, Kind::Pressable | Kind::Button)
                || (raised && p.background_light & 255 == 255 && meta.opacity == 1.)
        });
        #[cfg(feature = "showcase")]
        let region = registry
            .filter(|_| {
                matches!(
                    meta.semantic_tag.as_deref(),
                    Some("remote-surface" | "widget-surface")
                )
            })
            .and_then(|registry| regions::resolve(registry, host.engine, node));
        #[cfg(feature = "showcase")]
        let bound = region.is_some();
        #[cfg(not(feature = "showcase"))]
        let bound = false;
        #[cfg(feature = "transfers")]
        let transfer = drag::Site::read(host.engine, node, kind);
        #[cfg(feature = "transfers")]
        let bound = bound || transfer.is_some();
        #[cfg(feature = "commands")]
        let bound = bound
            || meta
                .test_id
                .as_ref()
                .is_some_and(|name| panes.contains(name));
        let mut runs = Vec::new();
        let mut caption = || {
            if let Some(&child) = item.children.first() {
                let mut text = String::new();
                runs = text::runs(scene, companion, palette, child, &mut text);
                if item.children.len() == 1 && !runs.is_empty() {
                    return text;
                }
            }
            paint::label(scene, node)
        };
        #[cfg(feature = "commands")]
        let mut picker = None;
        let title = match kind {
            #[cfg(feature="commands")]
            Kind::Date | Kind::Time | Kind::File => {
                let Some(field) = host.engine.picker(node) else {
                    unsupported = Some(kind);
                    return false;
                };
                let title = field.value.clone();
                picker = Some(std::sync::Arc::new(field));
                title
            }
            #[cfg(feature = "providers")]
            Kind::NativeView => String::new(),
            Kind::Text => {
                let mut text = String::new();
                runs = text::runs(scene, companion, palette, node, &mut text);
                if scene.row::<exact_scene::Label>(node).is_none() {
                    name = scene
                        .row::<Text>(node)
                        .map(|(_, raw)| raw.clone())
                        .unwrap_or_else(|| text.clone());
                }
                text
            }
            Kind::Svg if graphic.is_some() => String::new(),
            Kind::Button => {
                if let Some(id) = paint::button_symbol(scene,companion,node) {
                    symbol=icon(id);
                    graphic=drawings.remove(&id);
                } else if let [child]=item.children.as_slice() {
                    symbol=icon(*child);
                    graphic=drawings.remove(child);
                    photo=photos.remove(child);
                }
                caption()
            }
            #[cfg(feature="commands")]
            Kind::Checkbox|Kind::Switch|Kind::Range=>String::new(),
            #[cfg(feature="commands")]
            Kind::Select => {
                delegated.extend(item.children.iter().copied());
                String::new()
            }
            Kind::Pressable
                // Empty strings can leave a text node without a Text row.
                if paint::single_caption(scene,node) =>
            {
                delegated.extend(item.children.iter().copied());
                let title = caption();
                if role==Role::Menuitem && scene.row::<exact_scene::Label>(node).is_none() {
                    name=item.children.iter().filter(|&&id|scene.row::<Authored>(id).is_none_or(|(a,_)|a.state & state::HIDDEN ==0))
                        .filter_map(|&id|scene.row::<Text>(id).map(|(_,text)|text.as_str())).collect::<Vec<_>>().join(" ");
                }
                if name.is_empty() {
                    name = title.clone();
                }
                title
            }
            Kind::Pressable if item.children.len() != 1 || item.children.first().is_some_and(|&id|scene.item(id).is_some_and(|item|Kind::of(item.node.kind)==Some(Kind::Box))) => {
                group = true;
                if name.is_empty() {
                    name = paint::label(scene, node);
                }
                String::new()
            }
            Kind::Pressable => {
                let child = &item.children[0];
                symbol = icon(*child);
                photo = photos.remove(child);
                graphic = drawings.remove(child);
                delegated.insert(*child);
                if let Some((_, title)) = scene.row::<Text>(*child) {
                    title.clone()
                } else if symbol.is_some() || graphic.is_some() || photo.is_some() {
                    String::new()
                } else {
                    unsupported = Some(kind);
                    return false;
                }
            }
            #[cfg(feature = "canvas-trial")]
            Kind::Canvas if photo.is_some() => {
                group = true;
                String::new()
            }
            Kind::Scroll => {
                let extent = scene
                    .row::<exact_scene::ScrollExtent>(node)
                    .map(|(e, _)| (e.width.round() as i32, e.height.round() as i32))
                    .unwrap_or_default();
                port = Some(Port {
                    extent,
                    hide_bars: flags & flag::SCROLLBARHIDDEN != 0,
                    quiet: host.engine.scroll_quiet_interval(node),
                    rows: host.engine.list_placement(node).and_then(|_| {
                        reserve_list(&mut controls, item.children.len());
                        scroll::mounted_rows(scene, &item.children)
                    }),
                    snap: scroll::stops(scene, companion, node),
                });
                group = true;
                String::new()
            }
            #[cfg(feature = "reader-trial")]
            Kind::WebView => String::new(),
            Kind::Progress => String::new(),
            Kind::Field => paint::field_value(scene, companion, host.view.typed, node).to_owned(),
            _ if symbol.is_some() || photo.is_some() || graphic.is_some() => String::new(),
            Kind::Box if flags & (flag::SCROLLS | flag::EDITABLE | flag::PRESSABLE) == 0 => {
                passive = background.is_none()
                    && material(palette, &meta).is_none()
                    && sticky.is_none()
                    && !parts.contains_key(&node)
                    && !meta.height_drag
                    && !meta.has_gesture
                    && !meta.has_hover
                    && !bound
                    && meta.id.is_none()
                    && meta.live.is_none();
                if passive && native::structure(role).is_none() {
                    return false;
                }
                group = true;
                String::new()
            }
            _ => {
                unsupported = Some(kind);
                return false;
            }
        };
        if rect.is_empty() {
            return true;
        }
        let mut ancestor = scene.parent(node).filter(|_| !root);
        let mut parent = None;
        let mut hidden = authored.state & state::HIDDEN != 0;
        if let Some(icon) = &graphic {
            if name.is_empty() {
                name = icon.label().to_owned();
            }
            hidden |= !matches!(kind, Kind::Pressable | Kind::Button) && name.is_empty();
        }
        if photo.is_some()
            && !(cfg!(feature = "canvas-trial") && group)
            && !matches!(kind, Kind::Pressable | Kind::Button)
        {
            hidden |= name.is_empty();
        }
        let mut offset = dialog.as_ref().filter(|_| !root).map(|d| d.rect);
        while let Some(id) = ancestor {
            if let Some(&(owner, origin, concealed)) = groups.get(&id) {
                hidden |= concealed;
                parent = Some(owner);
                offset = Some(origin);
                break;
            }
            hidden |= scene
                .row::<Authored>(id)
                .is_some_and(|(row, _)| row.state & state::HIDDEN != 0);
            ancestor = scene.parent(id);
        }
        if group {
            groups.insert(node, (target, rect, hidden));
            // Shift the port while keeping children relative to its original origin.
            if let Some((_, amount)) = host.nav.expand.iter().find(|(id, _)| *id == node) {
                rect.y -= amount;
                rect.h += amount;
            }
        }
        if let Some(origin) = offset {
            rect.x -= origin.x;
            rect.y -= origin.y;
        }
        let style_node = if matches!(kind, Kind::Button | Kind::Pressable) {
            item.children.first().copied().unwrap_or(node)
        } else {
            node
        };
        let font = scene
            .row::<exact_scene::Font>(style_node)
            .map(|(r, _)| r.size);
        let style_palette = palette.enter(companion, style_node);
        let ink = symbol_ink
            .get(&style_node)
            .map(|pair| style_palette.pick(*pair))
            .or_else(|| style_palette.text_ink(scene, style_node))
            .or_else(|| palette.text_ink(scene, node));
        let style = scene
            .row::<exact_scene::TextStyle>(style_node)
            .map(|(r, _)| *r);
        let multiline =
            flags & flag::FIELDMULTILINE != 0 || meta.semantic_tag.as_deref() == Some("textarea");
        let menu = layers::Command::read(host, node);
        let resolved = root || meta.popover.is_none() || menu.is_some();
        // A draggable link can lift even without a router.
        #[cfg(feature = "transfers")]
        let routed = routed || transfer.as_ref().is_some_and(|s| s.source.is_some());
        #[cfg(all(feature = "commands", feature = "origin"))]
        let link = host
            .collection_modal
            .and_then(|_| origin::links::Link::read(&meta, scene.header.revision));
        #[cfg(all(feature = "commands", feature = "origin"))]
        let resolved = resolved
            && link
                .as_ref()
                .is_none_or(|l| l.enabled(host.engine.plan(), &addresses));
        #[cfg(all(feature = "commands", feature = "origin"))]
        let routed = routed || link.is_some();
        controls.push(Control {
            palette,
            #[cfg(all(feature = "providers", not(exact_native)))]
            child: None,
            #[cfg(all(feature = "providers", exact_native))]
            child: scene
                .row::<exact_scene::NativeViewData>(node)
                .map(|(_, data)| data.clone()),
            handle: if meta.height_drag {
                height::resolve(host, node)
            } else {
                None
            },
            menu,
            #[cfg(all(feature = "commands", feature = "origin"))]
            link,
            #[cfg(feature = "commands")]
            picker,
            #[cfg(feature = "commands")]
            form: matches!(kind, Kind::Checkbox | Kind::Switch | Kind::Range)
                .then(|| host.engine.form_state(node))
                .flatten()
                .map(Box::new),
            #[cfg(feature = "commands")]
            choices: exact_core_engine::forms::Choices::read(scene, node).map(std::sync::Arc::new),
            #[cfg(feature = "transfers")]
            transfer,
            #[cfg(feature = "reader-trial")]
            document: documents
                .filter(|_| kind == Kind::WebView)
                .and_then(|d| d.packet(host, active, node, rect.w)),
            #[cfg(feature = "showcase")]
            region,
            port,
            sticky,
            material: material(palette, &meta),
            background,
            target,
            kind,
            rect,
            title,
            runs,
            name,
            parent,
            role,
            symbol,
            graphic,
            photo,
            hidden,
            multiline,
            state: authored.state,
            value: authored.value,
            enabled: resolved
                && !host.inert(node)
                && flags & flag::DISABLED == 0
                && (routed || meta.href.as_deref().is_none_or(api::web_link) || meta.has_press),
            group,
            passive,
            modal: in_dialog,
            font,
            ink,
            style,
            meta,
        });
        true
    };
    let mut scratch = HashMap::new();
    // While the engine projects positions, the entire plan is passive views
    // with style bindings only (LLP 1190 C9.2). No GTK controls can occur.
    let positions = host.engine.presentation_offsets();
    let rows = positions.map_or(&[][..], |(_, rows)| rows);
    let effects = paint::Effects::rows(rows, &mut scratch);
    let batch = !rows.is_empty() && rows.len() <= MAX_MOVING && ground.is_none();
    let mut staged = paint::paint_with::<true>(
        &host.view,
        host.nav,
        palette,
        Some(ground.unwrap_or_else(|| crate::Frame {
            width: host.view.size.0,
            height: host.view.size.1,
            pixels: vec![crate::frame::opaque(palette.canvas())],
        })),
        Vec::new(),
        &mut paint::Scoped(|id, kind, rect, palette| {
            positions.is_none() && native(id, kind, rect, palette)
        }),
        batch.then_some(&mut *fills),
        &|id| effects.get(id),
        None,
        Default::default(),
    );
    if !fills.is_empty() {
        limit_fills(&mut staged.frame, fills);
    }
    if canvas.is_some() {
        return Err("world requires one full-window canvas".into());
    }
    if let Some(kind) = unsupported {
        return Err(format!("Linux cannot present {kind:?}"));
    }
    if top.is_some() && dialog.is_none() {
        return Err("missing active dialog".into());
    }
    // Alert actions must stay legible even if the authored button row is narrower
    // than its labels at the user's text size. Give each action a full row.
    if let Some(modal) = dialog.as_mut().filter(|d| d.alert) {
        let width = (host.view.size.0 as i32 - 56).clamp(160, 360);
        let mut y = 0;
        for c in controls
            .iter_mut()
            .filter(|c| c.modal && c.parent.is_none())
        {
            c.rect = Rect {
                x: 0,
                y,
                w: width,
                h: c.rect.h.max(36),
            };
            y += c.rect.h + 6;
        }
        modal.rect.w = width;
        modal.rect.h = (y - 6).max(0);
    }
    Ok((staged, controls, dialog))
}

pub(super) struct Channels {
    pub scale: i32,
    pub drain_on_close: bool,
    pub system: appearance::System,
    pub entry: LaunchUrl,
    #[cfg(feature = "commands")]
    pub commands: bool,
    #[cfg(feature = "commands")]
    pub port: Option<windows::Port>,
    pub input: Sender<Action>,
    pub events: Receiver<Action>,
    pub frames: UnboundedSender<Result<Frame, String>>,
}

#[derive(Default)]
pub(super) struct Interactions {
    pub(super) routed: bool,
    pub(super) reorder: bool,
    pub(super) first: Option<Action>,
}

mod start;
pub(super) use start::work;
#[cfg(feature = "facts")]
pub(super) use start::work_session;

#[cfg(feature = "signed-live")]
use updates::live::{Control as DeliveryControl, Event as Update, Step};

pub(super) fn drive<const MOTION: bool, B: Backend>(
    mut host: B,
    mut interactions: Interactions,
    catalogue: vector::Catalogue,
    images: impl Into<raster::Opening>,
    symbol_size: f32,
    origin: Instant,
    Channels {
        scale: _,
        drain_on_close,
        entry: _,
        mut system,
        input,
        events,
        frames,
        #[cfg(feature = "commands")]
        commands,
        #[cfg(feature = "commands")]
        mut port,
    }: Channels,
    #[cfg(feature = "signed-live")] mut update: Option<&mut DeliveryControl<'_, B>>,
) -> Result<(), String> {
    #[cfg(feature = "commands")]
    let ticket = windows::Ticket::for_port(port.as_ref());
    let mut live = LiveRegions::default();
    let images = images.into();
    let symbols = vector::symbols(&images.inputs)?;
    let mut cache = raster::Cache::new(images, input);
    let clock = move || origin.elapsed().as_secs_f64() * 1000.;
    let mut serial = 0;
    let mut visits = Visits::default();
    let mut session = |host: &mut B,
                       serial: &mut u64,
                       #[cfg(feature = "signed-live")] update: &mut Option<
        &mut DeliveryControl<'_, B>,
    >|
     -> Result<(), String> {
        let mut receipt = Receipt {
            id: *serial,
            ..Default::default()
        };
        #[cfg(feature = "transfers")]
        let mut transfers = drag::Session::default();
        #[cfg(feature = "commands")]
        let mut pickers = input::Pickers::default();
        #[cfg(feature = "commands")]
        cache.revoke();
        let mut pending = None;
        let mut displayed = paint::Palette::default();
        let mut last_positions = None;
        let mut resume_input = false;
        let mut queued = std::collections::VecDeque::new();
        let mut hold = None;
        let mut edit = 0;
        let mut previous = None;
        let mut activated = false;
        let mut changed = false;
        #[cfg(feature = "commands")]
        let mut epoch = ticket.epoch();
        let mut draining = false;
        let mut flushing = false;
        #[cfg(feature = "account")]
        let mut screen = account::Screen::Fixed;
        loop {
            #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
            if host.take_reload() {
                let _ = frames.unbounded_send(Ok(Frame {
                    reload: true,
                    ..Default::default()
                }));
                break;
            }
            // A press with no revision must not advance a later background update.
            let activation = std::mem::take(&mut activated);
            #[cfg(feature = "commands")]
            let Some(turn) = ticket.enter()?
            else {
                return Ok(());
            };
            #[cfg(feature = "commands")]
            if let Some(port) = &mut port {
                if epoch != ticket.epoch() {
                    epoch = ticket.epoch();
                    queued.clear();
                    pending = None;
                    previous = None;
                    hold = None;
                    edit = 0;
                    changed = true;
                    resume_input = false;
                    live = LiveRegions::default();
                    cache.revoke();
                    pickers = input::Pickers::default();
                    host.revoke()?;
                }
                host.report(port);
            }
            #[cfg(feature = "account")]
            {
                let current = host.screen();
                if screen.expired() {
                    // A retired screen may never paint. Its receipts and input cannot
                    // advance another engine, even if the scene starts at the same ids.
                    pending = None;
                    displayed = paint::Palette::default();
                    #[cfg(feature = "commands")]
                    {
                        cache.revoke();
                        pickers = input::Pickers::default();
                    }
                    queued.clear();
                    resume_input = false;
                    previous = None;
                    hold = None;
                    live = LiveRegions::default();
                    let blank = Frame {
                        size: (1, 1),
                        screen: account::Screen::Waiting,
                        ..Default::default()
                    };
                    if frames.unbounded_send(Ok(blank)).is_err() {
                        return Ok(());
                    }
                }
                screen = current;
                if matches!(screen, account::Screen::Waiting) {
                    if draining {
                        break;
                    }
                    match account::wait(&events, &frames, host, clock()) {
                        Action::End => break,
                        Action::Appearance(current) => system = current,
                        Action::Image(url, serial, image) => cache.finish(url, serial, image),
                        action @ (Action::Size(..) | Action::Retry(_)) => host.input(action)?,
                        _ => host.settle()?,
                    }
                    continue;
                }
            }
            if MOTION && pending.is_none() && queued.is_empty() {
                host.advance_height(clock())?;
            }
            // A busy clock can dirty every frame before its receipt arrives.
            // Give a waiting input one turn before staging the next frame.
            let can_stage = pending.is_none() && !std::mem::take(&mut resume_input);
            #[cfg(feature = "signed-live")]
            let step = if can_stage && queued.is_empty() {
                match update.as_mut() {
                    Some(control) => control(host, Update::Idle)?,
                    None => Step::None,
                }
            } else {
                Step::None
            };
            #[cfg(feature = "signed-live")]
            if step != Step::None {
                changed = true;
                if step == Step::Replace {
                    previous = None;
                    live = LiveRegions::default();
                    hold = None;
                    last_positions = None;
                    edit = 0;
                }
            }
            let palette = appearance::resolve(host.surface().engine.app_scheme(), system);
            let ground = if can_stage {
                changed |= palette != displayed;
                host.appearance(palette.dark, palette.system_accent)?;
                host.picture(clock())?
            } else {
                None
            };
            #[cfg(feature = "commands")]
            {
                drop(turn);
                if ticket.retired() {
                    return Ok(());
                }
                if ticket.epoch() != epoch {
                    continue;
                }
            }
            let surface = host.surface();
            let scope = (
                surface.nav.visit,
                surface.nav.panels.clone(),
                surface.view.companion.open_modals.last().cloned(),
                #[cfg(all(feature = "commands", feature = "origin"))]
                surface.collection_modal,
            );
            if previous.as_ref() != Some(&scope) {
                let new_page = previous
                    .as_ref()
                    .is_none_or(|old| old.0 != scope.0 || old.1 != scope.1);
                #[cfg(feature = "transfers")]
                if transfers.leaves(scope.0, scope.2.is_some()) {
                    host.transfer(&mut transfers, drag::Event::Revoke)?;
                    changed = true;
                    continue;
                }
                visits.change(new_page, scope.2.is_some());
                previous = Some(scope);
            }
            let active = visits.active;
            // A turn can move passive leaves without publishing a new scene.
            let positions = surface.engine.presentation_offsets().map(|(id, _)| id);
            // A reply can change a handler while its old scene waits for paint.
            // Even a reply with identical pixels ends the contact.
            if MOTION && receipt.deliveries != host.deliveries() {
                changed = true;
                hold = None;
            }
            #[cfg(feature = "transfers")]
            if can_stage && !changed && ground.is_none() && !host.stale() {
                changed = transfers.lifts_changed(surface.engine);
            }
            if can_stage
                && (ground.is_some() || host.stale() || changed || positions != last_positions)
            {
                last_positions = positions;
                changed = false;
                let scene = surface.view.snapshot;
                let (rows, vectors) = surface
                    .media
                    .map(|(r, v)| (r.as_slice(), v.as_slice()))
                    .unwrap_or_default();
                let (photos, sizes) = {
                    #[cfg(feature = "commands")]
                    let _images = if rows.is_empty() {
                        None
                    } else {
                        let Some(turn) = ticket.enter()? else {
                            return Ok(());
                        };
                        Some(turn)
                    };
                    cache.resolve(host.provider(), scene, rows, symbol_size)
                };
                #[cfg(feature = "canvas-trial")]
                let photos = {
                    let mut photos = photos;
                    host.canvases(&mut photos);
                    photos
                };
                let mut drawings = vector::resolve(scene, &catalogue, vectors)?;
                for row in rows.iter().filter(|row| row.kind == 2) {
                    let Some(record) = surface
                        .view
                        .companion
                        .nodes
                        .get(&row.node)
                        .and_then(|m| m.image_source.as_ref())
                        .and_then(|source| symbols.get(source))
                    else {
                        continue;
                    };
                    if let Some(item) = scene.item(row.node) {
                        let size = (
                            item.node.width.round() as i32,
                            item.node.height.round() as i32,
                        );
                        drawings.insert(row.node, vector::Graphic::symbol(record, row.tint, size));
                    }
                }
                let outcomes = cache.outcomes(scene, rows, &drawings);
                let mut parts = HashMap::new();
                if MOTION && interactions.reorder {
                    use exact_core_engine::ReorderPart::*;
                    for part in surface.engine.terminal_reorders() {
                        let (List { node, .. } | Row { node, .. } | Handle { node, .. }) = part;
                        parts.insert(node, part);
                    }
                }
                let mut fills = Vec::new();
                let (staged, controls, dialog) = project::<MOTION>(
                    &mut fills,
                    &surface,
                    ground,
                    visits,
                    interactions.routed,
                    &parts,
                    Pictures {
                        palette,
                        #[cfg(feature = "commands")]
                        panes: port
                            .as_ref()
                            .and_then(|p| p.workspace.as_ref())
                            .map_or(&[], |w| w.layout.panes.as_slice()),
                        #[cfg(feature = "showcase")]
                        registry: host.provider().regions(),
                        #[cfg(feature = "reader-trial")]
                        documents: host.provider().documents(),
                        drawings,
                        photos,
                        images: rows,
                    },
                    #[cfg(feature = "world-trial")]
                    &mut receipt,
                )?;
                #[cfg(feature = "commands")]
                let controls = pickers.stage(controls, active);
                #[cfg(feature = "transfers")]
                transfers.remember_lifts(&controls);
                if MOTION {
                    receipt.deliveries = host.deliveries();
                }
                receipt.id += 1;
                *serial = receipt.id;
                receipt.hold = hold.take();
                let frame = Frame {
                    #[cfg(feature = "origin")]
                    refusal: None,
                    #[cfg(feature = "signed-live")]
                    step,
                    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                    reload: false,
                    activation,
                    #[cfg(feature = "commands")]
                    epoch,
                    #[cfg(feature = "account")]
                    screen: screen.clone(),
                    #[cfg(feature = "commands")]
                    commands: if commands {
                        commands::Bindings::read(&surface, active)
                    } else {
                        Default::default()
                    },
                    parts,
                    url: surface.engine.url(),
                    title: surface.title(),
                    live: live.changes(&controls),
                    layers: layers::Stack::read(&surface, active),
                    background: if fills.is_empty() {
                        background_bytes(&staged.frame, surface.presented.map(|p| &p.frame))
                            .map(Background::Pixels)
                    } else {
                        Some(Background::Fills(fills))
                    },
                    size: surface.view.size,
                    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                    projections: host.projections(&controls)?,
                    controls,
                    back: (dialog.is_some() || surface.nav.back).then_some(active),
                    dialog,
                    edit,
                    receipt,
                    blur: host.blur(),
                    aim: host.aim(),
                    #[cfg(feature = "providers")]
                    view_commands: host.view_commands(),
                };
                if frames.unbounded_send(Ok(frame)).is_err() {
                    return Ok(());
                }
                host.hold();
                pending = Some((staged, sizes, outcomes, palette));
            }
            let ready = if draining || flushing || pending.is_none() {
                queued.pop_front()
            } else {
                None
            };
            if ready.is_none() {
                flushing = false;
            }
            let action = if let Some(action) = ready.or_else(|| interactions.first.take()) {
                action
            } else if draining {
                break;
            } else if let Some(deadline) = host.deadline() {
                match events.recv_timeout(Duration::from_secs_f64(
                    ((deadline - clock()) / 1000.).max(0.),
                )) {
                    Ok(a) => a,
                    Err(RecvTimeoutError::Timeout) => {
                        #[cfg(feature = "commands")]
                        let Some(_turn) = ticket.enter()?
                        else {
                            return Ok(());
                        };
                        host.wake(clock())?;
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            } else {
                events.recv().unwrap_or(Action::End)
            };
            #[cfg(feature = "commands")]
            let Some(_turn) = ticket.enter()?
            else {
                return Ok(());
            };
            // The worker must not wait on the frame clock. Hold only inputs that
            // might refer to the incoming frame until the display confirms it.
            match action {
                #[cfg(feature = "signed-live")]
                Action::Live(event) => {
                    let Some(control) = update.as_mut() else {
                        continue;
                    };
                    match event {
                        Update::Failed(id) if id == receipt.id && pending.is_some() => {
                            control(host, event)?;
                            pending = None;
                            queued.clear();
                        }
                        Update::Painted(_, id, _) if id == receipt.id && pending.is_some() => {
                            control(host, event)?;
                        }
                        #[cfg(feature = "signed-network")]
                        Update::Download(_) => {
                            control(host, event)?;
                        }
                        Update::Stable(..) => {
                            control(host, event)?;
                        }
                        _ => {}
                    }
                    continue;
                }
                // No more frames are guaranteed. Finish earlier user actions in order,
                // still checking each against the displayed and mounted controls.
                Action::End if drain_on_close && !queued.is_empty() => {
                    draining = true;
                    continue;
                }
                #[cfg(feature = "activities")]
                Action::Activity(_) => {
                    host.input(action)?;
                    continue;
                }
                Action::End => {
                    #[cfg(feature = "transfers")]
                    if transfers.active() {
                        host.transfer(&mut transfers, drag::Event::Close)?;
                    }
                    break;
                }
                #[cfg(feature = "commands")]
                Action::Open(issuing, _) if issuing != epoch => continue,
                #[cfg(feature = "commands")]
                Action::Active(_) | Action::Open(..) => {
                    host.input(action)?;
                    continue;
                }
                Action::Wake => {
                    host.settle()?;
                    #[cfg(feature = "reader-trial")]
                    {
                        changed |= host.provider().documents().is_some();
                    }
                    #[cfg(feature = "transfers")]
                    {
                        changed |= transfers.active();
                    }
                    // A resource handle can change without a layout or text change.
                    #[cfg(feature = "showcase")]
                    {
                        changed |= host.provider().regions().is_some();
                    }
                    continue;
                }
                Action::Appearance(current) => {
                    system = current;
                    continue;
                }
                Action::Presented(id) => {
                    if id == receipt.id {
                        if let Some((staged, sizes, outcomes, palette)) = pending.take() {
                            host.present(staged, &sizes)?;
                            displayed = palette;
                            resume_input = !queued.is_empty();
                            if !outcomes.is_empty() {
                                host.image_results(outcomes)?;
                            }
                        }
                    }
                    continue;
                }
                Action::Image(url, serial, image) => {
                    cache.finish(url, serial, image);
                    changed = true;
                    continue;
                }
                _ if pending.is_some() && !draining && !flushing => {
                    // Focus loss and hide can suspend painting indefinitely.
                    // Process the earlier actions against the last displayed view.
                    #[cfg(feature = "world-trial")]
                    if matches!(&action, Action::Canvas(event) if event.boundary()) {
                        flushing = true;
                    }
                    // A burst of motion before the next paint has one final offset.
                    // Preserve ordering across distinct ports, edits and activations.
                    match (queued.back_mut(), &action) {
                        (Some(Action::Scroll(a, value)), Action::Scroll(b, next)) if a == b => {
                            *value = *next;
                        }
                        (Some(Action::Height(a, prev)), Action::Height(b, next))
                            if a == b && prev.follows(next) =>
                        {
                            prev.input = next.input;
                        }
                        #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                        (Some(Action::CanvasSize(old)), Action::CanvasSize(next)) => *old = *next,
                        (Some(Action::Size(w, h)), Action::Size(x, y)) => {
                            (*w, *h) = (*x, *y);
                        }
                        _ => queued.push_back(action),
                    }
                    continue;
                }
                _ => {}
            }
            let surface = host.surface();
            #[cfg(feature = "commands")]
            if let Action::Command(target, key) = &action {
                if commands
                    && commands::Bindings::read(&surface, active).owns(*target, key.as_ref())
                {
                    host.input(Action::Press(*target))?;
                    activated = true;
                }
                continue;
            }
            #[cfg(feature = "reader-trial")]
            if let Action::Approve(grant, answer) = action {
                let _ = answer.send(grant.current(&surface, active));
                continue;
            }
            let live = |t: Target| {
                surface.view.snapshot.item(t.node).is_some_and(|i| {
                    t.visit == active && i.node.generation == t.generation && !surface.inert(t.node)
                })
            };
            #[cfg(feature = "transfers")]
            if let Action::Transfer(event) = action {
                if event.current(receipt.id, live) {
                    changed |= !matches!(*event, drag::Event::Preview { .. });
                    host.transfer(&mut transfers, *event)?;
                }
                continue;
            }
            let shown = |t: Target| {
                let n = surface.view.snapshot.item(t.node)?.node;
                if !live(t)
                    || n.flags & flag::DISABLED != 0
                    || !surface.presented?.controls.iter().any(|c| c.node == t.node)
                {
                    return None;
                }
                Kind::of(n.kind)
            };
            #[cfg(feature = "commands")]
            if let Action::Files(job) = action {
                if shown(job.target) == Some(Kind::File)
                    && pickers.current(job.target, &job.field)
                    && surface.engine.picker(job.target.node).as_ref() == Some(&job.field)
                {
                    changed |= cache.import(*job, port.as_ref(), host)?;
                }
                continue;
            }
            match &action {
                #[cfg(feature = "world-trial")]
                Action::Canvas(event) if event.current(receipt.canvas) => {}
                #[cfg(feature = "reader-trial")]
                Action::Measured(value) if value.grant.current(&surface, active) => {}
                #[cfg(feature = "guest-trial")]
                Action::Message(value) if value.current(&surface, active) => {}
                #[cfg(feature = "providers")]
                Action::Child(t, message)
                    if message.active()
                        && live(*t)
                        && surface.view.snapshot.item(t.node).is_some_and(|i| {
                            i.node.flags & flag::DISABLED == 0
                                && Kind::of(i.node.kind) == Some(Kind::NativeView)
                        }) => {}
                #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                Action::CanvasSize(_) => {}
                Action::Size(w, h) if dimensions(*w, *h)? != surface.view.size => {}
                Action::Scroll(t, _) | Action::Hover(t, _) if live(*t) => {}
                Action::Height(t, _) if MOTION && live(*t) => {}
                Action::Gesture(t, frame, kind)
                    if MOTION
                        && live(*t)
                        && !changed
                        && !host.stale()
                        && receipt.accepts(*t, *frame) =>
                {
                    use exact_motion::gesture::GestureCommitKind::{LongPress, PanRelease};
                    if *frame != receipt.id && !matches!(kind, PanRelease { .. }) {
                        continue;
                    }
                    if *kind == LongPress {
                        hold = Some((*t, *frame));
                    }
                    changed = true;
                }
                Action::Dismiss(v, serial, depth)
                    if *v == active
                        && surface
                            .view
                            .menus
                            .is_some_and(|m| m.serial == *serial && *depth < m.stack.len()) => {}
                Action::Menu(t, binding)
                    if matches!(shown(*t), Some(Kind::Button | Kind::Pressable))
                        && layers::Command::read(&surface, t.node).as_ref() == Some(binding) => {}
                Action::Back(v) if active == *v => {}
                #[cfg(all(feature = "commands", feature = "origin"))]
                Action::Link(t, _)
                    if surface.collection_modal.is_some()
                        && matches!(shown(*t), Some(Kind::Button | Kind::Pressable)) =>
                {
                    host.input(action)?;
                    activated = true;
                    continue;
                }
                Action::Press(t) if matches!(shown(*t), Some(Kind::Button | Kind::Pressable)) => {
                    if input::intercept_press(&surface, *t, host) {
                        continue;
                    }
                }
                #[cfg(feature = "commands")]
                Action::Control(t, edit)
                    if matches!(shown(*t), Some(Kind::Checkbox | Kind::Switch | Kind::Range)) =>
                {
                    // An intermediate range sample with no input handler has
                    // no revision. Restaging the old value would move the thumb.
                    use exact_core_engine::forms::ControlEdit::Adjust;
                    changed |= !matches!(edit, Adjust { commit: false, .. });
                }
                #[cfg(feature = "commands")]
                Action::Pick(t, picker, text) => {
                    changed = true;
                    if shown(*t) != Some(picker.kind)
                        || !pickers.take(*t, picker, text, surface.engine)
                    {
                        continue;
                    }
                }
                #[cfg(feature = "commands")]
                Action::Choose(t, frame, _) => {
                    changed = true;
                    if *frame != receipt.id || shown(*t) != Some(Kind::Select) {
                        continue;
                    }
                }
                #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                Action::FieldKey(t, _) if shown(*t) == Some(Kind::Field) => {}
                Action::RefreshField(t) if live(*t) => {
                    changed = true;
                    continue;
                }
                Action::Editor(t, _, true) | Action::Submit(t, _)
                    if shown(*t) == Some(Kind::Field) => {}
                #[cfg(feature = "origin")]
                Action::Editor(t, n, false) if shown(*t) == Some(Kind::Field) => {
                    if let Some(value) = host.take_change(*t, *n) {
                        // A change can retire the field. Check the blur against its result.
                        host.input(Action::Change(*t, value))?;
                        queued.push_front(action);
                        continue;
                    }
                }
                Action::Editor(t, _, false) if live(*t) => {}
                Action::Edit(t, n, _) if t.visit == active || t.visit == visits.page => {
                    // A field may have become disabled or covered since GTK sent the edit.
                    edit = *n;
                    changed = true;
                    if shown(*t) != Some(Kind::Field) {
                        continue;
                    }
                }
                _ => continue,
            }
            #[cfg(feature = "reader-trial")]
            {
                changed |= host.provider().documents().is_some();
            }
            activated = matches!(
                action,
                Action::Press(_) | Action::Menu(..) | Action::Back(_)
            );
            host.input(action)?;
        }
        host.close()
    };
    let result = loop {
        let result = session(
            &mut host,
            &mut serial,
            #[cfg(feature = "signed-live")]
            &mut update,
        );
        #[cfg(feature = "signed-live")]
        if result.is_err()
            && update
                .as_mut()
                .is_some_and(|control| control(&mut host, Update::Failed(serial)).is_ok())
        {
            continue;
        }
        break result;
    };
    let finish = host.finish(
        &events,
        #[cfg(feature = "commands")]
        &ticket,
    );
    result.and(finish)
}
