//! GTK owns native editing and the display clock. The worker owns the session.
#[cfg(feature = "account")]
pub mod account;
#[cfg(feature = "documents")]
mod documents;
#[cfg(feature = "script")]
mod script;
#[cfg(feature = "documents")]
pub use documents::run as run_documents;
#[cfg(feature = "script")]
pub use script::run as run_script;
#[cfg(feature = "activities")]
pub mod activity;
mod appearance;
mod backend;
#[cfg(feature = "camera")]
pub mod camera;
#[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
#[path = "../trials/gtk/canvas.rs"]
pub mod canvas;
#[cfg(feature = "commands")]
mod commands;
#[cfg(all(feature = "commands", any(feature = "local", feature = "reads")))]
pub mod data;
#[cfg(feature = "transfers")]
mod drag;
#[cfg(feature = "providers")]
pub mod editor;
#[cfg(feature = "facts")]
mod facts;
#[cfg(feature = "commands")]
mod forms;
#[cfg(feature = "facts")]
pub use facts::run_facts;
mod gesture;
mod height;
mod layers;
#[cfg(feature = "commands")]
mod markdown;
mod native;
mod photo;
mod raster;
#[cfg(feature = "reader-trial")]
pub mod reader;
#[cfg(feature = "showcase")]
pub mod regions;
mod reorder;
mod scroll;
mod text;
#[cfg(feature = "signed-updates")]
pub mod updates;
mod vector;
#[cfg(feature = "providers")]
pub mod views;
#[cfg(feature = "showcase")]
pub use vector::draw_static;
mod entry;
#[cfg(feature = "wall-clock")]
pub(crate) mod wall;
#[cfg(feature = "commands")]
mod windows;
mod worker;
pub use entry::LaunchUrl;
use entry::{new_window, package_for};
#[cfg(feature = "commands")]
mod workspace;
#[cfg(feature = "world-trial")]
#[path = "../trials/gtk/world_backend.rs"]
pub mod world;
use crate::Http;
use exact_linux_api as api;
use exact_scene::Kind;
use futures_channel::mpsc::{unbounded, UnboundedSender};
use futures_util::{
    future::{select, Either},
    StreamExt,
};
use gtk4::{
    accessible::Property, cairo, gdk, glib, graphene, gsk, pango, prelude::*, subclass::prelude::*,
    Button, DrawingArea, Entry, Fixed, Label, Widget, Window,
};
use native::Native;

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
    sync::mpsc::{self, Sender},
    thread,
};
use worker::{Action, Background, Control, Frame, Receipt, Target};

fn drawing_area(widget: &Widget) -> DrawingArea {
    #[cfg(feature = "canvas-trial")]
    if let Some(overlay) = widget.downcast_ref::<gtk4::Overlay>() {
        return overlay.child().and_downcast().unwrap();
    }
    if let Some(button) = widget.downcast_ref::<Button>() {
        button
            .child()
            .and_downcast::<DrawingArea>()
            .unwrap_or_else(|| {
                let child = DrawingArea::new();
                child.set_accessible_role(gtk4::AccessibleRole::Presentation);
                button.set_child(Some(&child));
                child
            })
    } else {
        widget.clone().downcast::<DrawingArea>().unwrap()
    }
}

glib::wrapper! {
    struct Ground(ObjectSubclass<GroundData>)
        @extends DrawingArea, Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

type Shape = (i32, i32, u16, u32);

#[derive(Default)]
struct GroundData {
    #[cfg(feature = "origin")]
    opening: std::cell::OnceCell<opening::Opening>,
    shapes: RefCell<HashMap<Shape, gdk::MemoryTexture>>,
    node: RefCell<Option<gsk::RenderNode>>,
    drawn: Cell<bool>,
    pending: Cell<Option<u64>>,
    first: Cell<bool>,
    aim: RefCell<Vec<native::aim::Request>>,
}

#[glib::object_subclass]
impl ObjectSubclass for GroundData {
    const NAME: &'static str = "ExactDesktopGround";
    type Type = Ground;
    type ParentType = DrawingArea;
}
impl ObjectImpl for GroundData {}
impl DrawingAreaImpl for GroundData {}
impl WidgetImpl for GroundData {
    fn snapshot(&self, snapshot: &gtk4::Snapshot) {
        // Reuse the same node so GTK can exclude unchanged pixels from damage.
        if let Some(node) = self.node.borrow().as_ref() {
            snapshot.append_node(node);
        }
        self.drawn.set(true);
    }
}

type Gesture = fn(
    &Control,
    &Widget,
    Sender<Action>,
    Rc<Cell<Receipt>>,
) -> Result<Rc<Cell<photo::Pose>>, String>;

type Widgets = HashMap<Target, Native>;

fn refill(map: &mut Widgets, spare: Option<Widgets>, count: usize) -> Widgets {
    let n = map.len().min(count);
    let next = spare.filter(|s| (n..=n * 2).contains(&s.capacity()));
    std::mem::replace(map, next.unwrap_or_else(|| Widgets::with_capacity(n)))
}

fn recycle(mut old: Widgets, live: usize) -> Option<Widgets> {
    let retired = !old.is_empty();
    old.clear();
    (retired && old.capacity() <= live * 2).then_some(old)
}

struct WindowState {
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    projected: canvas::Display,
    #[cfg(feature = "transfers")]
    transfers: drag::Controller,
    #[cfg(feature = "commands")]
    commands: Option<commands::Menus>,
    #[cfg(feature = "commands")]
    workspace: Option<workspace::Workspace>,
    gesture: Option<Gesture>,
    reorder: Option<reorder::Update>,
    receipt: Rc<Cell<Receipt>>,
    name: String,
    url: String,
    window: Window,
    ground: Ground,
    #[cfg(feature = "world-trial")]
    game_output: Option<world::Output>,
    fixed: Fixed,
    layers: layers::Display,
    editors: Rc<native::Editors>,
    body: gtk4::ScrolledWindow,
    card: Rc<native::DialogSlot>,
    card_background: native::Background,
    mounts: native::Mounts,
    return_to: Option<glib::WeakRef<Widget>>,
    back: Option<Button>,
    visit: Rc<Cell<Option<u64>>>,
    serial: Rc<Cell<u64>>,
    widgets: Widgets,
    spare: Option<Widgets>,
    sources: raster::Sources,
    #[cfg(feature = "providers")]
    views: views::Registry,
    input: Sender<Action>,
}

impl Ground {
    fn fills(&self, fills: &[crate::paint::Quad], size: (u32, u32)) -> gsk::RenderNode {
        let bounds =
            |r: crate::Rect| graphene::Rect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        let mut previous = self.imp().shapes.borrow_mut();
        let mut shapes = HashMap::new();
        let mut nodes = Vec::with_capacity(fills.len() + 1);
        nodes.push(Self::background(vec![255; 4], size));
        for &q in fills {
            let rect = q.rect;
            if q.radius == 0 {
                let [r, g, b, _] = q.rgba.to_be_bytes();
                let color = gdk::RGBA::new(r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.);
                nodes.push(gsk::ColorNode::new(&color, &bounds(q.clip)).upcast());
                continue;
            }
            // Position and clip change independently of the rounded image.
            let key = (rect.w, rect.h, q.radius, q.rgba);
            let image = shapes
                .entry(key)
                .or_insert_with(|| previous.remove(&key).unwrap_or_else(|| Self::shape(q)));
            let node = gsk::TextureNode::new(&*image, &bounds(rect));
            nodes.push(if rect == q.clip {
                node.upcast()
            } else {
                gsk::ClipNode::new(&node, &bounds(q.clip)).upcast()
            });
        }
        *previous = shapes;
        gsk::ContainerNode::new(&nodes).upcast()
    }

    fn shape(fill: crate::paint::Quad) -> gdk::MemoryTexture {
        let (width, height) = (fill.rect.w as u32, fill.rect.h as u32);
        let mut image = crate::Frame {
            width,
            height,
            pixels: vec![0; (width * height) as usize],
        };
        let rect = image.bounds();
        crate::paint::Quad {
            rect,
            clip: rect,
            ..fill
        }
        .rasterize(&mut image);
        Self::texture(
            image
                .pixels
                .into_iter()
                .flat_map(u32::to_ne_bytes)
                .collect(),
            (width, height),
        )
    }

    fn texture(pixels: Vec<u8>, size: (u32, u32)) -> gdk::MemoryTexture {
        // The native-endian ARGB words are opaque or transparent black.
        let format = if cfg!(target_endian = "little") {
            gdk::MemoryFormat::B8g8r8a8Premultiplied
        } else {
            gdk::MemoryFormat::A8r8g8b8Premultiplied
        };
        let (w, h) = size;
        gdk::MemoryTexture::new(
            w as i32,
            h as i32,
            format,
            &glib::Bytes::from_owned(pixels),
            w as usize * 4,
        )
    }

    fn background(pixels: Vec<u8>, size: (u32, u32)) -> gsk::RenderNode {
        let (w, h) = (size.0 as i32, size.1 as i32);
        // Scrolling can allocate more than the painted viewport.
        let bounds = graphene::Rect::new(0., 0., w as f32, h as f32);
        if let Ok(pixel) = pixels.as_slice().try_into() {
            let [_, r, g, b] = u32::from_ne_bytes(pixel).to_be_bytes();
            let rgb = gdk::RGBA::new(r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.);
            return gsk::ColorNode::new(&rgb, &bounds).upcast();
        }
        let texture = Self::texture(pixels, size);
        gsk::TextureNode::new(&texture, &bounds).upcast()
    }
}

fn place(container: &Fixed, widget: &Widget, rect: crate::Rect) {
    // A gesture or sticky header can have moved the child since its last layout.
    let at = (rect.x as f32, rect.y as f32);
    use gsk::TransformCategory::{_2dTranslate, Identity};
    let transform = container.child_transform(widget);
    let placed = transform.map_or(at == (0., 0.), |t| {
        matches!(t.category(), _2dTranslate | Identity) && t.to_translate() == at
    });
    if !placed {
        container.move_(widget, f64::from(rect.x), f64::from(rect.y));
    }
}

impl WindowState {
    fn container(&self, parent: Option<Target>, modal: bool) -> &Fixed {
        match parent {
            #[cfg(feature = "commands")]
            Some(t) if let Some(pane) = self.workspace.as_ref().and_then(|w| w.pane(t)) => pane,
            Some(t) => self.widgets[&t].container(),
            None if modal => self.card.popup(),
            None => &self.fixed,
        }
    }
    fn set_background(&self, pixels: Vec<u8>, size: (u32, u32)) -> Result<(), String> {
        #[cfg(feature = "world-trial")]
        if let Some(output) = &self.game_output {
            return output.paint(&self.ground, pixels, size);
        }
        let node = Ground::background(pixels, size);
        self.ground.imp().node.replace(Some(node));
        Ok(())
    }

    fn present(&mut self, frame: Frame) -> Result<(), String> {
        #[cfg(feature = "origin")]
        if !self.mount_collection(&frame) {
            return Ok(());
        }
        let ground = self.ground.imp();
        self.receipt.set(frame.receipt);
        let title = frame.title.as_deref().unwrap_or(&self.name);
        if self.window.title().as_deref() != Some(title) {
            self.window.set_title(Some(title));
        }
        if self.url != frame.url {
            self.body.vadjustment().set_value(0.);
            self.body.hadjustment().set_value(0.);
            self.url = frame.url;
        }
        match frame.background {
            Some(Background::Fills(fills)) => {
                let node = self.ground.fills(&fills, frame.size);
                ground.node.replace(Some(node));
            }
            Some(Background::Pixels(pixels)) => {
                ground.shapes.borrow_mut().clear();
                self.set_background(pixels, frame.size)?;
            }
            None => (),
        }
        self.visit.set(frame.back);
        if let Some(back) = &self.back {
            back.set_visible(frame.back.is_some());
        }
        let modal_changed = frame.dialog.is_some() != self.card.is_open();
        if modal_changed && frame.dialog.is_some() {
            // Entries and scrollable editors give focus to an inner widget.
            self.return_to = gtk4::prelude::GtkWindowExt::focus(&self.window)
                .filter(|widget| widget.is_ancestor(&self.body))
                .map(|widget| widget.downgrade());
            gtk4::prelude::GtkWindowExt::set_focus(&self.window, None::<&Widget>);
        }
        if let Some((dialog, modal)) = self
            .card
            .display(&self.body, frame.dialog.is_some())
            .zip(frame.dialog.as_ref())
        {
            let card = &dialog.card;
            if modal.alert {
                card.add_css_class("alert")
            } else {
                card.remove_css_class("alert")
            }
            let css = modal.material.map_or_else(String::new, |colour| format!(
                "background: linear-gradient(#{colour:08x}, #ffffff44), #fafafaf9; border-radius: {}px; box-shadow: 0 12px 36px #13192738;",
                modal.radius
            ));
            self.card_background.apply(card, css);
            card.set_label(
                (!modal.title.is_empty() && modal.material.is_none())
                    .then_some(modal.title.as_str()),
            );
            card.update_property(&[Property::Modal(true), Property::Label(&modal.title)]);
            dialog.content.set_size_request(modal.rect.w, modal.rect.h);
        }
        let mut extent = (320, 360);
        let mut mounts = Vec::new();
        let mut order = Vec::new();
        #[cfg(feature = "transfers")]
        self.transfers.reset(frame.receipt.id);
        let ordering = !frame.parts.is_empty();
        let mut parts = frame.parts;
        let mut old = refill(&mut self.widgets, self.spare.take(), frame.controls.len());
        let focused = old
            .iter()
            .find_map(|(t, n)| n.widget.has_focus().then_some(*t));
        let mut focus = None;
        let mut autofocus = None;
        let mut siblings = native::Siblings::new();
        let mut headers = Vec::new();
        #[cfg(feature = "showcase")]
        let mut covered = std::collections::HashSet::new();
        #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
        if frame
            .projections
            .iter()
            .any(|l| matches!(l, canvas::Layer::Buttons(_)))
            && self
                .window
                .renderer()
                .is_none_or(|r| r.is::<gsk::CairoRenderer>())
        {
            return Err(
                "projected canvas buttons need a GTK renderer with perspective support".into(),
            );
        }
        let controls = frame.controls;
        #[cfg(feature = "commands")]
        let controls = if let Some(workspace) = &mut self.workspace {
            workspace.arrange(controls, frame.size, frame.dialog.is_some())?
        } else {
            controls
        };
        let aim = native::aim::bind(frame.aim, &controls, frame.dialog.is_some());
        let mut pending: Option<scroll::NewRow> = None;
        let mut controls = controls.into_iter();
        while let Some(mut c) = controls.next() {
            if let Some(handle) = &mut c.handle {
                handle.deliveries = frame.receipt.deliveries;
            }
            #[cfg(feature = "showcase")]
            if c.parent.is_some_and(|p| covered.contains(&p)) {
                covered.insert(c.target);
                continue;
            }
            let ready = pending.take();
            let target = c.target;
            let popup = c.meta.popover.as_ref().is_some_and(|p| p.target.is_none());
            let reuse = old.get(&target).is_some_and(|w| w.reusable(&c));
            let mut native = if reuse {
                old.remove(&target).unwrap()
            } else {
                let mut new = Native::create(
                    &c,
                    self.input.clone(),
                    self.serial.clone(),
                    &self.mounts,
                    #[cfg(feature = "providers")]
                    &self.views,
                )?;
                if c.kind == Kind::Field {
                    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
                    self.projected.watch(&new.widget, &c, &self.input);
                    self.editors.register(&new);
                }
                if c.meta.has_gesture {
                    let attach = self.gesture.ok_or("Linux gesture runner required")?;
                    new.pose = Some(attach(
                        &c,
                        &new.widget,
                        self.input.clone(),
                        self.receipt.clone(),
                    )?);
                }
                if popup {
                    self.layers.root.add_overlay(&new.widget);
                } else if ready.is_none() {
                    let parent = self.container(c.parent, c.modal);
                    let next = controls.as_slice().first();
                    pending = scroll::NewRow::put(parent, &new.widget, &c, next, &old);
                }
                new
            };
            native.apply(&c, frame.edit, &mut self.sources);
            #[cfg(feature = "providers")]
            if let Some(child) = &mut native.child {
                child.apply(c.child_data()?.1)?;
            }
            if popup {
                self.widgets.insert(target, native);
                continue;
            }
            #[cfg(feature = "commands")]
            if let Some(workspace) = &self.workspace {
                workspace.observe(&c, &native.widget);
            }
            #[cfg(feature = "commands")]
            if let (Some(select), Some(choices)) = (&native.select, &c.choices) {
                select.update(choices.clone(), frame.receipt.id, &c.name);
            }
            #[cfg(feature = "transfers")]
            self.transfers.mount(&native.widget, &c);
            #[cfg(feature = "showcase")]
            if native.mount(&c) {
                covered.insert(target);
            }
            if ordering
                && c.enabled
                && !c.hidden
                && !c.meta.negative_tab_index
                && (matches!(
                    parts.get(&target.node),
                    Some(exact_core_engine::ReorderPart::Handle {
                        disabled: false,
                        ..
                    })
                ) || matches!(c.kind, Kind::Pressable | Kind::Button | Kind::Field))
            {
                order.push((u64::from(target.node), native.widget.clone()));
            }
            if let Some(part) = parts.remove(&target.node) {
                mounts.push(reorder::Mount {
                    target,
                    widget: native.widget.clone(),
                    rect: c.rect,
                    name: c.name.clone(),
                    opacity: f64::from(c.meta.opacity.clamp(0., 1.)),
                    part,
                });
            }
            let container = self.container(c.parent, c.modal);
            if let Some(row) = ready {
                row.show(container, &native.widget, c.rect);
            } else if let Some(rest) = &native.pose {
                let pose = photo::Pose::from_control(&c)?;
                rest.set(pose);
                pose.apply(container, &native.widget);
            } else if pending.is_none() {
                place(container, &native.widget, c.rect);
            }
            native::record(&mut siblings, container, &native.widget);
            if let Some(sticky) = c.sticky {
                if let Some(port) = self
                    .widgets
                    .get(&sticky.owner)
                    .and_then(|w| w.scroll.as_ref())
                {
                    port.pin(&native.widget, c.rect, sticky);
                    headers.push(native.widget.clone());
                }
            }
            if !c.modal && c.parent.is_none() {
                extent.0 = extent.0.max(c.rect.x.saturating_add(c.rect.w));
                extent.1 = extent.1.max(c.rect.y.saturating_add(c.rect.h));
            }
            if !reuse
                && autofocus.is_none()
                && c.enabled
                && !c.hidden
                && c.modal == frame.dialog.is_some()
                && c.kind == Kind::Field
                && c.meta.preferences.as_ref().is_some_and(|p| p.autofocus)
            {
                autofocus = Some(
                    native::editor(&native.widget)
                        .map_or_else(|| native.widget.clone(), |view| view.upcast()),
                );
            }
            // A tab change gives the surviving buttons new input identities.
            // Restore the keyboard target when the authored node survives.
            if !modal_changed
                && c.enabled
                && focused.is_some_and(|old| {
                    old.visit != target.visit
                        && old.node == target.node
                        && old.generation == target.generation
                })
            {
                focus = Some(native.widget.clone());
            }
            if modal_changed
                && c.enabled
                && focus.is_none()
                && c.modal
                && native.widget.is_focusable()
            {
                focus = Some(native.widget.clone());
            }
            self.widgets.insert(target, native);
        }
        #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
        self.projected
            .present(&self.window, frame.projections, &self.widgets)?;
        #[cfg(feature = "commands")]
        if let Some(menus) = self.commands.as_mut() {
            menus.update(frame.commands, &self.widgets, frame.dialog.is_some());
        }
        #[cfg(feature = "providers")]
        if self.window.is_active() && frame.dialog.is_none() {
            for command in frame.view_commands {
                for child in self.widgets.values_mut().filter_map(|n| n.child.as_mut()) {
                    if child.dispatch(&command) {
                        break;
                    }
                }
            }
        }
        let retiring = old.values().map(|n| &n.widget);
        native::restack(siblings, retiring, &self.layers.root, &self.editors);
        self.mounts.retire(&old, &self.widgets);
        self.spare = recycle(old, self.widgets.len());
        self.sources.retire();
        for header in headers {
            if let Some(parent) = header.parent() {
                header.insert_before(&parent, None::<&Widget>);
            }
        }
        if frame.blur.is_some_and(|field| self.editors.owns(field)) {
            gtk4::prelude::GtkWindowExt::set_focus(&self.window, None::<&Widget>);
        }
        let menu_focus = self.layers.update(frame.layers, &self.widgets);
        if let Some(widget) = menu_focus.or(autofocus).or(focus) {
            widget.grab_focus();
        } else if modal_changed && frame.dialog.is_none() {
            if let Some(widget) = self
                .return_to
                .take()
                .and_then(|weak| weak.upgrade())
                .filter(|w| w.is_ancestor(&self.body) && w.is_visible() && w.is_sensitive())
            {
                if let Some(field) = widget.downcast_ref::<gtk4::Text>() {
                    field.grab_focus_without_selecting();
                } else {
                    widget.grab_focus();
                }
            }
        } else if frame.dialog.is_none()
            && focused.is_some_and(|old| !self.widgets.contains_key(&old))
        {
            if let Some(back) = self.back.as_ref().filter(|b| b.is_visible()) {
                back.grab_focus();
            }
        }
        for (target, urgent, message) in frame.live {
            use gtk4::AccessibleAnnouncementPriority::{High, Medium};
            if let Some(native) = self.widgets.get(&target) {
                native
                    .widget
                    .announce(&message, if urgent { High } else { Medium });
            }
        }
        ground.aim.replace(native::aim::mount(
            &self.widgets,
            &self.editors,
            aim,
            frame.edit,
        ));
        if let Some(update) = &self.reorder {
            update(mounts, order, frame.receipt);
        }
        self.ground.set_size_request(extent.0, extent.1);
        ground.drawn.set(false);
        let receipt = Some(frame.receipt.id);
        #[cfg(feature = "origin")]
        let receipt = receipt.filter(|_| ground.can_present());
        ground.pending.set(receipt);
        self.ground.queue_draw();
        if frame.activation {
            native::draw_input(self.window.upcast_ref());
        }
        Ok(())
    }
}

#[cfg(any(feature = "origin", feature = "wall-clock"))]
fn wall_time(
    start: std::time::Instant,
) -> Result<(exact_origin_state::time::WallTime, glib::DateTime, f64), String> {
    let elapsed = || start.elapsed().as_secs_f64() * 1000.;
    let before = elapsed();
    let now = glib::DateTime::now_local().map_err(|e| e.to_string())?;
    let after = elapsed();
    Ok((wall_at(&now, before, after)?, now, after))
}

#[cfg(any(feature = "origin", feature = "wall-clock"))]
fn wall_at(
    now: &glib::DateTime,
    before: f64,
    after: f64,
) -> Result<exact_origin_state::time::WallTime, String> {
    let unix = now.to_unix() as f64 * 1000. + f64::from(now.microsecond()) / 1000.;
    let time = exact_origin_state::time::WallTime {
        epoch_at_zero: unix - (before + after) / 2.,
        utc_offset: now.utc_offset().as_microseconds() as f64 / 60_000_000.,
    };
    time.validate().map_err(|_| "invalid desktop clock")?;
    Ok(time)
}

#[cfg(feature = "origin")]
mod opening;
#[cfg(feature = "origin")]
mod origin;

#[cfg(feature = "origin")]
pub use origin::run_product as run_origin;
#[cfg(all(feature = "origin", feature = "script"))]
pub use origin::run_script_product as run_origin_script;

#[cfg(feature = "sends")]
pub fn run_sends() -> Result<(), String> {
    let provider = api::Provider::Sends;
    let Some((bundle, dev, entry)) = package_for::<false>(provider)? else {
        return Ok(());
    };
    let (app, plan) = bundle.decode(api::decode_for::<false>)?;
    entry.check(&plan)?;
    if provider != app.provider(&plan) || (dev && !app.dev) {
        return Err("wrong Linux host or launch mode".into());
    }
    let catalogue = vector::decode(&app)?;
    let options = Options::single(&app, &plan, entry, dev);
    with_sends(app, plan, (), catalogue, options)
}

#[cfg(feature = "sends")]
fn with_sends(
    app: api::App,
    plan: exact_plan::Plan,
    calls: impl crate::Calls + Send + 'static,
    catalogue: vector::Catalogue,
    mut options: Options,
) -> Result<(), String> {
    let (sender, notices) = unbounded();
    options.drain_on_close = true;
    options.notices = Some(notices);
    window(app.name.clone(), options, move |font, channels| {
        let path = data_dir(&app)?.join("submissions");
        let http = crate::sends::Sends::open(&path, &plan, sender)?;
        worker::work::<false, _>(
            plan,
            false,
            (calls, http),
            catalogue,
            app.images,
            font,
            channels,
        )
    })
}

#[cfg(feature = "queries")]
pub fn run_queries() -> Result<(), String> {
    queries(api::Provider::Queries)
}

#[cfg(feature = "query-clock")]
pub fn run_timed_queries() -> Result<(), String> {
    queries(api::Provider::TimedQueries)
}

#[cfg(feature = "queries")]
fn queries(provider: api::Provider) -> Result<(), String> {
    let Some((bundle, dev, entry)) = package_for::<false>(provider)? else {
        return Ok(());
    };
    let file = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name(api::live::FILE);
    let (app, plan) = bundle.decode(|data| api::live::decode(data, &file, provider))?;
    entry.check(&plan)?;
    if dev && !app.dev {
        return Err("wrong Linux query launch mode".into());
    }
    let catalogue = vector::decode(&app)?;
    let (calls, supervisor) = crate::live::Queries::start(file)?;
    let result = facts::resource_window(app, plan, entry, dev, catalogue, calls);
    supervisor
        .join()
        .map_err(|_| "Linux query supervisor failed")?;
    result
}

#[cfg(feature = "providers")]
pub fn run_providers(
    identity: [u8; 32],
    release: &[u8],
    packages: Vec<crate::providers::Package>,
    factories: &[views::Bindings],
) -> Result<(), String> {
    let provider = api::Provider::Providers;
    let Some((bundle, dev, entry)) = package_for::<false>(provider)? else {
        return Ok(());
    };
    let (app, plan) = bundle.decode(|data| api::providers::decode(data, identity))?;
    entry.check(&plan)?;
    if dev && !app.dev {
        return Err("wrong Linux module launch mode".into());
    }
    let catalogue = vector::decode(&app)?;
    let release: exact_module_schema::local::Release =
        serde_json::from_slice(release).map_err(|e| e.to_string())?;
    if release.surface.artifact_id != app.id {
        return Err("Linux module application identity changed".into());
    }
    let schemas = packages.iter().map(|p| &p.schema).collect::<Vec<_>>();
    let grants = exact_module_door::SessionGrants {
        capabilities: release.linux_capabilities(&schemas)?,
        ..Default::default()
    };
    let mut calls =
        crate::providers::Services::start(&plan, packages, grants, data_dir(&app).ok().as_deref())?;
    let views = views::Registry::bind(&plan, &calls, factories)?;
    if cfg!(feature = "clipboard") != exact_core_plan::clipboard_writer_required(&plan) {
        return Err("Linux clipboard writer and application disagree".into());
    }
    let editors = editor::Inbox::connect(&mut calls, factories, &views)?;
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--verify")) {
        return Ok(());
    }
    use api::providers::Transport;
    let options = Options {
        views,
        editors,
        entry,
        dev,
        ..Default::default()
    };
    match api::providers::transport(&app, &plan) {
        Transport::Offline => window(app.name, options, move |font, channels| {
            worker::work::<false, _>(
                plan,
                false,
                (calls, ()),
                catalogue,
                app.images,
                font,
                channels,
            )
        }),
        #[cfg(feature = "reads")]
        Transport::Reads => window(app.name, options, move |font, channels| {
            let reads = crate::reads::Reads::open()?;
            worker::work::<false, _>(
                plan,
                false,
                (calls, reads),
                catalogue,
                app.images,
                font,
                channels,
            )
        }),
        #[cfg(feature = "sends")]
        Transport::Sends => with_sends(app, plan, calls, catalogue, options),
        #[cfg(not(feature = "sends"))]
        _ => Err("Linux module presenter lacks the required HTTP transport".into()),
    }
}

pub fn run<const MOTION: bool, H: Http + 'static>(
    provider: api::Provider,
    open: impl FnOnce(&api::App) -> Result<H, String> + Send + 'static,
) -> Result<(), String> {
    let Some((bundle, dev, entry)) = package_for::<MOTION>(provider)? else {
        return Ok(());
    };
    let (app, plan) = bundle.open::<MOTION>(provider, dev, &entry)?;
    #[cfg(feature = "commands")]
    if provider.base() == api::Provider::Commands {
        return windows::run::<MOTION, _>(app, plan, entry, dev, |_| Ok(()));
    }
    show::<MOTION, H>(app, plan, entry, dev, open)
}

/// Embed the presenter around an in-process application and its own
/// provider. Installed executables enter through `run` and validate the package.
pub fn present<H: Http + 'static>(
    app: api::App,
    plan: exact_plan::Plan,
    dev: bool,
    open: impl FnOnce(&api::App) -> Result<H, String> + Send + 'static,
) -> Result<(), String> {
    show::<false, H>(app, plan, LaunchUrl::default(), dev, open)
}

fn show<const MOTION: bool, H: Http + 'static>(
    app: api::App,
    plan: exact_plan::Plan,
    entry: LaunchUrl,
    dev: bool,
    open: impl FnOnce(&api::App) -> Result<H, String> + Send + 'static,
) -> Result<(), String> {
    let catalogue = vector::decode(&app)?;
    let mut options = Options::single(&app, &plan, entry, dev);
    options.motion::<MOTION>(&plan);
    let reorder = options.reorder;
    window(app.name.clone(), options, move |font, channels| {
        let http = open(&app)?;
        worker::work::<MOTION, H>(
            plan,
            reorder,
            ((), http),
            catalogue,
            app.images,
            font,
            channels,
        )
    })
}

#[derive(Default)]
struct Options {
    #[cfg(feature = "transfers")]
    photos: api::photos::Photos,
    entry: LaunchUrl,
    system_titlebar: bool,
    boxes_only: bool,
    #[cfg(feature = "signed-updates")]
    witness: Option<updates::Witness>,
    #[cfg(feature = "signed-live")]
    live: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    #[cfg(all(
        feature = "signed-network",
        feature = "signed-live",
        feature = "vulkan-canvas"
    ))]
    live_queries: Option<crate::live::Probe>,
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    canvas_exit: Option<Rc<Cell<canvas::Exit>>>,
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    follow_canvas_scale: bool,
    #[cfg(feature = "activities")]
    activities: Option<activity::Display>,
    #[cfg(feature = "providers")]
    views: views::Registry,
    #[cfg(feature = "providers")]
    editors: Option<editor::Inbox>,
    #[cfg(feature = "commands")]
    member: Option<windows::Member>,
    #[cfg(feature = "origin")]
    collection: Option<opening::Collection>,
    dev: bool,
    gesture: Option<Gesture>,
    reorder: bool,
    drain_on_close: bool,
    #[cfg(feature = "showcase")]
    sample_failure: Option<futures_channel::oneshot::Receiver<()>>,
    #[cfg(feature = "sends")]
    notices: Option<futures_channel::mpsc::UnboundedReceiver<crate::sends::Notice>>,
    #[cfg(feature = "world-trial")]
    game: Option<(world::Transport, Sender<world::Prompt>)>,
    #[cfg(feature = "commands")]
    commands: Option<commands::Policy>,
}

impl Options {
    fn motion<const MOTION: bool>(&mut self, plan: &exact_plan::Plan) {
        if MOTION {
            self.gesture = Some(gesture::attach);
            self.reorder = plan.bindings.iter().any(|b| {
                b.kind == exact_plan::BindingKind::Prop
                    && b.id == exact_core_plan::vocab::PropId::ReorderFor as u16
            });
        }
    }

    fn single(app: &api::App, plan: &exact_plan::Plan, entry: LaunchUrl, dev: bool) -> Self {
        #[cfg(feature = "commands")]
        let provider = app.provider(plan);
        Self {
            entry,
            dev,
            #[cfg(feature = "transfers")]
            photos: app.images.photos.clone(),
            system_titlebar: entry::system_titlebar(plan),
            boxes_only: plan.nodes.iter().all(|node| {
                use exact_schema::NodeType;
                matches!(
                    NodeType::from_wire(node.node_type),
                    Some(NodeType::View | NodeType::ScrollView)
                )
            }),
            drain_on_close: cfg!(feature = "local") && app.binding.is_some(),
            #[cfg(feature = "commands")]
            commands: (provider.base() == api::Provider::Commands || provider.data_commands())
                .then(|| commands::Policy::read(plan)),
            ..Default::default()
        }
    }
}

fn window(
    name: String,
    options: Options,
    launch: impl FnOnce(text::Font, worker::Channels) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    gtk4::init().map_err(|e| e.to_string())?;
    glib::MainContext::default().block_on(session(name, options, launch))
}

async fn session(
    name: String,
    Options {
        #[cfg(feature = "transfers")]
        photos,
        entry,
        system_titlebar,
        boxes_only,
        #[cfg(feature = "signed-updates")]
        witness,
        #[cfg(feature = "signed-live")]
        live,
        #[cfg(all(
            feature = "signed-network",
            feature = "signed-live",
            feature = "vulkan-canvas"
        ))]
        live_queries,
        #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
        canvas_exit,
        #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
        follow_canvas_scale,
        #[cfg(feature = "activities")]
        activities,
        #[cfg(feature = "providers")]
        views,
        #[cfg(feature = "providers")]
            editors: presentations,
        #[cfg(feature = "commands")]
        member,
        #[cfg(feature = "origin")]
        collection,
        dev,
        gesture,
        reorder,
        drain_on_close,
        #[cfg(feature = "showcase")]
        sample_failure,
        #[cfg(feature = "sends")]
        notices,
        #[cfg(feature = "world-trial")]
        game,
        #[cfg(feature = "commands")]
        commands,
    }: Options,
    launch: impl FnOnce(text::Font, worker::Channels) -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    #[cfg(feature = "commands")]
    let (window, input, events, port) = match member {
        Some(windows::Member {
            window,
            input,
            events,
            port,
        }) => (window, input, events, Some(port)),
        None => {
            let (input, events) = mpsc::channel();
            (new_window(&name), input, events, None)
        }
    };
    #[cfg(not(feature = "commands"))]
    let window = new_window(&name);
    #[cfg(feature = "reader-trial")]
    reader::traversal(&window);
    let ground: Ground = glib::Object::new();
    ground.set_size_request(320, 360);
    let fixed = Fixed::new();
    let overlay = gtk4::Overlay::new();
    overlay.set_child(Some(&ground));
    #[cfg(feature = "world-trial")]
    if let Some((_, tx)) = &game {
        tx.send(world::Prompt::new(&window))
            .map_err(|_| "game prompt unavailable")?;
    }
    #[cfg(feature = "world-trial")]
    let game_output = game
        .as_ref()
        .map(|(mode, _)| world::Output::new(mode, &overlay));
    overlay.add_overlay(&fixed);
    let scroll = gtk4::ScrolledWindow::builder().child(&overlay).build();
    let root = gtk4::Overlay::new();
    root.set_child(Some(&scroll));
    #[cfg(feature = "origin")]
    ground.imp().start_collection(collection, &window, &root);
    let card = Rc::new(native::DialogSlot::new(&root));
    #[cfg(feature = "showcase")]
    if let Some(signal) = sample_failure {
        regions::warn(&root, signal);
    }
    #[cfg(not(feature = "commands"))]
    let (input, events) = mpsc::channel();
    let editors = native::Editors::watch(&window, input.clone());
    #[cfg(feature = "commands")]
    let workspace = port
        .as_ref()
        .and_then(|p| p.workspace.as_ref())
        .map(|spec| workspace::Workspace::new(&window, &fixed, input.clone(), spec));
    #[cfg(feature = "commands")]
    let commands = commands.map(|policy| {
        commands::Menus::attach(
            &window,
            &root,
            policy,
            editors.clone(),
            input.clone(),
            workspace.as_ref().map(|w| w.actions.clone()),
        )
    });
    if window.child().is_none() {
        window.set_child(Some(&root));
    }
    let visit = Rc::new(Cell::new(None));
    let back = entry::back_button(&window, system_titlebar, input.clone(), visit.clone());
    let keys = gtk4::EventControllerKey::new();
    let tx = input.clone();
    let visible = visit.clone();
    let modal = card.clone();
    let focused = editors.clone();
    let weak = window.downgrade();
    keys.connect_key_pressed(move |_, key, _, mods| {
        if (key == gdk::Key::Escape && modal.is_open())
            || key == gdk::Key::Left
                && (mods & gtk4::accelerator_get_default_mod_mask()) == gdk::ModifierType::ALT_MASK
        {
            if weak.upgrade().is_some_and(|w| focused.composing(&w)) {
                return glib::Propagation::Proceed;
            }
            if let Some(v) = visible.get() {
                let _ = tx.send(Action::Back(v));
                return glib::Propagation::Stop;
            }
        }
        glib::Propagation::Proceed
    });
    window.add_controller(keys);
    #[cfg(not(all(feature = "canvas-trial", exact_canvas_draw)))]
    let follow_canvas_scale = false;
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    if follow_canvas_scale {
        canvas::watch_window(&window, &scroll, input.clone());
    }
    if !follow_canvas_scale {
        let tx = input.clone();
        scroll::watch_size(&scroll, move |w, h| {
            let _ = tx.send(Action::Size(w, h));
        });
    }
    let (close, mut closed) = unbounded();
    #[cfg(feature = "signed-live")]
    let display = live.map(|cancelled| updates::live::Display::new(cancelled, close.clone()));
    #[cfg(all(
        feature = "signed-network",
        feature = "signed-live",
        feature = "vulkan-canvas"
    ))]
    if let Some(probe) = live_queries {
        probe.arm(close.clone());
    }
    #[cfg(feature = "signed-updates")]
    let first = Cell::new(witness.map(|w| (w, close.clone())));
    #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
    let projected = canvas::Display::new(close.clone(), canvas_exit.is_some());
    #[cfg(feature = "commands")]
    let grouped = port.is_some();
    #[cfg(not(feature = "commands"))]
    let grouped = false;
    let parent = (dev && !grouped).then(|| {
        let source = worker::watch_parent(0, close.clone());
        source.attach(None);
        source
    });
    #[cfg(feature = "commands")]
    if port.as_ref().is_some_and(|p| p.page) {
        let tx = input.clone();
        window.connect_is_active_notify(move |w| {
            let _ = tx.send(Action::Active(w.is_active()));
        });
    }
    // A pending kinetic scroll can still ask for its frame clock in the
    // same main-loop iteration. Keep the window mapped until the loop exits.
    window.connect_close_request(move |_| {
        let _ = close.unbounded_send(Ok(()));
        glib::Propagation::Stop
    });
    let font = text::Font {
        row: text::theme_row(boxes_only),
        round: window.pango_context().is_round_glyph_positions(),
        description: window
            .pango_context()
            .font_description()
            .unwrap_or_default()
            .to_string(),
    };
    #[cfg(feature = "activities")]
    let companion =
        activities.map(|display| glib::spawn_future_local(display.serve(input.clone())));
    let (send, mut frames) = unbounded();
    let system = appearance::current(&window);
    let observer = std::cell::OnceCell::new();
    #[cfg(feature = "commands")]
    let ticket = windows::Ticket::for_port(port.as_ref());
    let channels = worker::Channels {
        scale: window.scale_factor(),
        drain_on_close,
        system,
        entry,
        #[cfg(feature = "commands")]
        commands: commands.is_some(),
        #[cfg(feature = "commands")]
        port,
        input: input.clone(),
        events,
        frames: send.clone(),
    };
    let worker = thread::spawn(move || {
        if let Err(e) = launch(font, channels) {
            let _ = send.unbounded_send(Err(e));
        }
    });
    let mounted = ground.downgrade();
    let mut state = WindowState {
        #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
        projected,
        #[cfg(feature = "commands")]
        workspace,
        #[cfg(feature = "transfers")]
        transfers: drag::Controller::new(&root, input.clone(), photos),
        #[cfg(feature = "commands")]
        commands,
        gesture,
        reorder: reorder.then(|| reorder::install(&root, input.clone())),
        receipt: Rc::default(),
        url: String::new(),
        name,
        window: window.clone(),
        ground,
        #[cfg(feature = "world-trial")]
        game_output,
        fixed,
        layers: layers::Display::new(&root, &window, input.clone()),
        editors,
        body: scroll,
        card,
        card_background: native::Background::default(),
        mounts: Default::default(),
        return_to: None,
        back,
        visit,
        serial: Rc::default(),
        widgets: HashMap::new(),
        spare: None,
        sources: raster::Sources::default(),
        #[cfg(feature = "providers")]
        views,
        input,
    };
    #[cfg(feature = "world-trial")]
    if game.is_some() {
        if cfg!(feature = "plant-trial") {
            window.set_default_size(1000, 840);
        } else {
            window.set_default_size(540, 780);
        }
        world::install(
            &window,
            &overlay,
            &state.fixed,
            state.ground.upcast_ref(),
            state.receipt.clone(),
            state.input.clone(),
        );
    }
    #[cfg(feature = "sends")]
    let submitting = notices.is_some();
    #[cfg(feature = "sends")]
    let warning = notices.map(|mut notices| {
        let parent = window.clone();
        let input = state.input.clone();
        glib::MainContext::default().spawn_local(async move {
            while let Some(notice) = notices.next().await {
                let alert = gtk4::AlertDialog::builder()
                    .message("Submission outcome unknown")
                    .detail(notice.detail)
                    .buttons(["I understand"])
                    .build();
                if alert.choose_future(Some(&parent)).await == Ok(0) {
                    let _ = notice.acknowledge.send(());
                }
                drop(notice.acknowledge);
                let _ = input.send(Action::Wake);
            }
        })
    });
    #[cfg(feature = "providers")]
    let mut presentation = Box::pin(editor::serve(presentations, &window, state.card.clone()));
    window.present();
    let receipt_tx = state.input.clone();
    #[cfg(feature = "signed-live")]
    let clock_display = display.clone();
    window.frame_clock().unwrap().connect_after_paint(move |_| {
        let Some(ground) = mounted.upgrade() else {
            return;
        };
        let clock = ground.imp();
        if clock.drawn.replace(false) {
            #[cfg(feature = "origin")]
            if !clock.can_present() {
                clock.pending.take();
                return;
            }
            // Scroll only once GTK has allocated the target in this revision.
            native::aim::run(clock.aim.take());
            #[cfg(feature = "signed-live")]
            if clock_display.is_some() && !ground.is_mapped() {
                return;
            }
            if let Some(receipt) = clock.pending.take() {
                #[cfg(feature = "signed-live")]
                if let Some(display) = &clock_display {
                    display.painted(&ground, &receipt_tx, receipt);
                }
                #[cfg(feature = "signed-updates")]
                if ground.is_mapped() {
                    if let Some((witness, close)) = first.take() {
                        witness.painted(&ground, close);
                    }
                }
                let _ = receipt_tx.send(Action::Presented(receipt));
                if dev && !clock.first.replace(true) {
                    println!("ready")
                }
            }
        }
    });
    #[cfg(feature = "origin")]
    let mut dismissed = None;
    let mut result = loop {
        let next = select(closed.next(), frames.next());
        #[cfg(feature = "providers")]
        let event = match select(next, presentation.as_mut()).await {
            Either::Left((event, _)) => event,
            Either::Right(_) => break Ok(()),
        };
        #[cfg(not(feature = "providers"))]
        let event = next.await;
        #[cfg(feature = "origin")]
        if let Either::Right((
            Some(Ok(Frame {
                refusal: Some(prompt),
                ..
            })),
            closing,
        )) = event
        {
            let choice = prompt.retry(&window, closing);
            if !state.ground.imp().retry_opening(choice).await {
                dismissed = Some(prompt.message);
                break Ok(());
            }
            let _ = state.input.send(Action::Retry(prompt.id));
            continue;
        }
        // The worker needs its viewport before it can accept preference changes.
        if matches!(&event, Either::Right((Some(Ok(_)), _))) {
            observer.get_or_init(|| appearance::Watch::start(&window, &state.input, system));
        }
        match event {
            Either::Left((reason, _)) => break reason.unwrap_or(Ok(())),
            #[cfg(all(feature = "canvas-trial", exact_canvas_draw))]
            Either::Right((Some(Ok(frame)), _)) if frame.reload => {
                if let Some(exit) = &canvas_exit {
                    exit.set(canvas::Exit::Reload);
                }
                break Ok(());
            }
            #[cfg(feature = "signed-live")]
            Either::Right((Some(Ok(frame)), _)) if display.is_some() => {
                if let Some(display) = &display {
                    display.present(frame, &mut state);
                }
            }
            #[cfg(feature = "commands")]
            Either::Right((None, _)) if ticket.retired() => break Ok(()),
            #[cfg(feature = "commands")]
            Either::Right((Some(Ok(frame)), _)) if !ticket.accepts(frame.epoch) => continue,
            #[cfg(feature = "commands")]
            Either::Right((Some(Ok(frame)), _)) if ticket.mounted(frame.epoch) => {
                if let Err(e) = state.present(frame) {
                    break Err(e);
                }
                window.present();
            }
            Either::Right((Some(page), _)) => {
                if let Err(error) = page.and_then(|frame| state.present(frame)) {
                    break Err(error);
                }
            }
            Either::Right((None, _)) => break Err("desktop worker closed".to_string()),
        }
    };
    if let Some(parent) = parent {
        parent.destroy();
    }
    #[cfg(feature = "providers")]
    drop(presentation);
    #[cfg(feature = "sends")]
    if let Some(task) = warning {
        task.abort();
    }
    state.receipt.set(Receipt::default());
    #[cfg(feature = "origin")]
    state.ground.imp().stop_opening();
    let _ = state.input.send(Action::End);
    state.ground.imp().pending.take();
    gtk4::prelude::GtkWindowExt::set_focus(&window, None::<&Widget>);
    if drain_on_close {
        window.set_sensitive(false);
        // The sender lives until the writer has drained, regardless of display receipts.
        while let Some(page) = frames.next().await {
            if let Err(error) = page {
                result = Err(error);
            }
        }
        #[cfg(feature = "commands")]
        let retired = ticket.retired();
        #[cfg(not(feature = "commands"))]
        let retired = false;
        if let Err(error) = &result {
            if !retired && (!dev || state.ground.imp().first.get()) {
                window.set_sensitive(true);
                let message = "Collection unavailable";
                #[cfg(feature = "sends")]
                let message = if submitting {
                    "Unable to display this application"
                } else {
                    message
                };
                #[cfg(feature = "world-trial")]
                let message = if game.is_some() {
                    "Game unavailable"
                } else {
                    message
                };
                let alert = gtk4::AlertDialog::builder()
                    .message(message)
                    .detail(error)
                    .buttons(["Close"])
                    .build();
                let _ = alert.choose_future(Some(&window)).await;
            }
        }
    }
    #[cfg(feature = "activities")]
    if let Some(task) = companion {
        task.abort();
    }
    native::destroy(&window).await;
    drop(frames);
    #[cfg(feature = "signed-live")]
    if display.as_ref().is_some_and(|d| d.expired()) {
        return result;
    }
    worker.join().map_err(|_| "desktop worker failed")?;
    #[cfg(feature = "origin")]
    if let Some(message) = dismissed {
        return Err(message);
    }
    result
}

#[cfg(any(
    feature = "local",
    feature = "sends",
    feature = "origin",
    feature = "providers"
))]
pub(crate) fn data_dir(app: &api::App) -> Result<std::path::PathBuf, String> {
    let space = if app.dev { "dev" } else { "apps" };
    Ok(data_root()?.join(space).join(&app.id))
}

#[cfg(any(
    feature = "local",
    feature = "sends",
    feature = "origin",
    feature = "world-trial",
    feature = "providers",
    feature = "documents"
))]
fn data_root() -> Result<std::path::PathBuf, String> {
    use std::path::PathBuf;
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .map(|p| p.join(".local/share"))
        })
        .ok_or("set HOME or XDG_DATA_HOME to an absolute path")?;
    Ok(base.join("exact"))
}
