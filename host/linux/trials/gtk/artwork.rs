//! An artwork mount paints around the ordinary GTK child snapshot.
use super::*;

pub trait Compositor: Send + 'static {
    fn surface(&self) -> (&str, usize);
    fn compose(&self, binding: &CanvasBinding) -> Result<Artwork, String>;
}

/// Colors are RRGGBBAA. Centers, radii and travel use fractions of
/// the allocation, independent of the monitor's backing scale.
#[derive(Clone, PartialEq)]
pub struct Light {
    pub color: u32,
    pub center: [f32; 2],
    pub radius: [f32; 2],
    pub travel: [f32; 2],
    pub period: Duration,
}

#[derive(Clone, PartialEq)]
pub struct Artwork {
    pub base: u32,
    pub lights: Vec<Light>,
    /// Remap foreground black and white to two opaque colors. Keep alpha.
    pub duotone: Option<[u32; 2]>,
    /// One horizontal rule every four logical pixels.
    pub lines: Option<u32>,
}

impl Artwork {
    fn check(&self) -> Result<(), String> {
        if self.base & 255 != 255
            || self
                .duotone
                .is_some_and(|colors| colors.iter().any(|c| c & 255 != 255))
            || self.lights.len() > 8
            || self.lights.iter().any(|l| {
                l.center.iter().any(|n| !(-1.0..=2.0).contains(n))
                    || l.radius.iter().any(|n| !(0.01..=2.0).contains(n))
                    || l.travel.iter().any(|n| !(-1.0..=1.0).contains(n))
                    || !(1.0..=3600.0).contains(&l.period.as_secs_f64())
            })
        {
            return Err("Invalid native artwork colors, dimensions or motion.".into());
        }
        Ok(())
    }

    fn moving(&self) -> bool {
        self.lights.iter().any(|l| l.travel != [0.; 2])
    }

    fn paint(&self, out: &gtk4::Snapshot, rect: &graphene::Rect, elapsed: Duration) {
        out.append_color(&rgba(self.base), rect);
        let (w, h) = (rect.width(), rect.height());
        for light in &self.lights {
            let [x, y] = light.position(elapsed);
            let (rx, ry) = (w * light.radius[0], h * light.radius[1]);
            let (x, y) = (x * w, y * h);
            out.append_radial_gradient(
                &graphene::Rect::new(x - rx, y - ry, rx * 2., ry * 2.),
                &graphene::Point::new(x, y),
                rx,
                ry,
                0.,
                1.,
                &[
                    gsk::ColorStop::new(0., rgba(light.color)),
                    gsk::ColorStop::new(1., rgba(light.color & !255)),
                ],
            );
        }
    }
}

impl Light {
    fn position(&self, elapsed: Duration) -> [f32; 2] {
        let cycle = (elapsed.as_secs_f64() / self.period.as_secs_f64()).fract();
        let (x, y) = (cycle * std::f64::consts::TAU).sin_cos();
        [
            self.center[0] + self.travel[0] * x as f32,
            self.center[1] + self.travel[1] * y as f32,
        ]
    }
}

fn rgba(color: u32) -> gdk::RGBA {
    let [r, g, b, a] = color.to_be_bytes().map(|v| f32::from(v) / 255.);
    gdk::RGBA::new(r, g, b, a)
}

fn duotone([black, white]: [u32; 2]) -> (graphene::Matrix, graphene::Vec4) {
    let [r, g, b, _] = black.to_be_bytes().map(|v| f32::from(v) / 255.);
    let [x, y, z, _] = white.to_be_bytes().map(|v| f32::from(v) / 255.);
    let delta = [x - r, y - g, z - b, 0.];
    let mut matrix = [0.; 16];
    for (column, weight) in matrix.chunks_exact_mut(4).zip([0.2126, 0.7152, 0.0722]) {
        column.copy_from_slice(&delta.map(|v| v * weight));
    }
    matrix[15] = 1.;
    (
        graphene::Matrix::from_float(matrix),
        graphene::Vec4::new(r, g, b, 0.),
    )
}

pub(super) fn compose(
    provider: &dyn Compositor,
    binding: &CanvasBinding,
    canvas: &exact_scene::Item,
    parent: Target,
    mounted: &HashMap<u32, &Control>,
    scene: &exact_scene::Snapshot,
) -> Result<Artwork, String> {
    let [id] = canvas.children.as_slice() else {
        return Err("Artwork expects one mounted scroll.".into());
    };
    let scroll = mounted.get(id).ok_or("Missing artwork scroll.")?;
    if scroll.parent != Some(parent)
        || scroll.kind != Kind::Scroll
        || scroll.target.visit != parent.visit
        || !scene
            .item(*id)
            .is_some_and(|child| child.node.generation == scroll.target.generation)
    {
        return Err("Stale or invalid artwork scroll.".into());
    }
    let art = provider.compose(binding)?;
    art.check()?;
    Ok(art)
}

pub(in crate::desktop) fn container() -> Fixed {
    glib::Object::new::<Stage>().upcast()
}

glib::wrapper! {
    pub struct Stage(ObjectSubclass<StageData>)
        @extends Fixed, Widget,
        @implements gtk4::Accessible, gtk4::Buildable, gtk4::ConstraintTarget;
}

#[derive(Default)]
pub struct StageData {
    art: RefCell<Option<Artwork>>,
    elapsed: Cell<Duration>,
    tick: RefCell<Option<gtk4::TickCallbackId>>,
    signals: RefCell<Option<(glib::SignalHandlerId, glib::SignalHandlerId)>>,
}

#[glib::object_subclass]
impl ObjectSubclass for StageData {
    const NAME: &'static str = "ExactArtworkStage";
    type Type = Stage;
    type ParentType = Fixed;
}
impl ObjectImpl for StageData {}
impl FixedImpl for StageData {}
impl WidgetImpl for StageData {
    fn snapshot(&self, out: &gtk4::Snapshot) {
        let art = self.art.borrow();
        let Some(art) = art.as_ref() else {
            return self.parent_snapshot(out);
        };
        let stage = self.obj();
        let (w, h) = (stage.width() as f32, stage.height() as f32);
        if w <= 0. || h <= 0. {
            return;
        }
        let rect = graphene::Rect::new(0., 0., w, h);
        out.push_clip(&rect);
        art.paint(out, &rect, self.elapsed.get());
        if let Some(colors) = art.duotone {
            let (matrix, offset) = duotone(colors);
            out.push_color_matrix(&matrix, &offset);
        }
        self.parent_snapshot(out);
        if art.duotone.is_some() {
            out.pop();
        }
        if let Some(color) = art.lines {
            out.push_repeat(&rect, Some(&graphene::Rect::new(0., 0., w, 4.)));
            out.append_color(&rgba(color), &graphene::Rect::new(0., 0., w, 1.));
            out.pop();
        }
        out.pop();
    }

    fn map(&self) {
        self.parent_map();
        self.obj().sync();
    }

    fn unmap(&self) {
        self.obj().stop();
        self.parent_unmap();
    }
}

impl Stage {
    pub(super) fn commit(&self, art: Option<Artwork>) {
        if *self.imp().art.borrow() == art {
            return;
        }
        self.imp().art.replace(art);
        self.sync();
        self.queue_draw();
    }

    fn stop(&self) {
        if let Some(tick) = self.imp().tick.take() {
            tick.remove();
        }
        if let Some((settings, window)) = self.imp().signals.take() {
            self.settings().disconnect(settings);
            if let Some(root) = self.root().and_downcast::<Window>() {
                root.disconnect(window);
            }
        }
    }

    fn sync(&self) {
        let state = self.imp();
        if !self.is_mapped() || !state.art.borrow().as_ref().is_some_and(Artwork::moving) {
            self.stop();
            state.elapsed.set(Duration::ZERO);
            return;
        }
        let Some(window) = self.root().and_downcast::<Window>() else {
            return;
        };
        if state.signals.borrow().is_none() {
            let weak = self.downgrade();
            let settings = self
                .settings()
                .connect_gtk_enable_animations_notify(move |_| {
                    if let Some(stage) = weak.upgrade() {
                        stage.sync();
                    }
                });
            let weak = self.downgrade();
            let suspended = window.connect_suspended_notify(move |_| {
                if let Some(stage) = weak.upgrade() {
                    stage.sync();
                }
            });
            state.signals.replace(Some((settings, suspended)));
        }
        let enabled = self.settings().is_gtk_enable_animations();
        if !enabled || window.is_suspended() {
            if let Some(tick) = state.tick.take() {
                tick.remove();
            }
            if !enabled {
                state.elapsed.set(Duration::ZERO);
                self.queue_draw();
            }
        } else if state.tick.borrow().is_none() {
            let last = Cell::new(None);
            state
                .tick
                .replace(Some(self.add_tick_callback(move |stage, clock| {
                    let now = clock.frame_time();
                    let prev = last.get().unwrap_or_else(|| {
                        last.set(Some(now));
                        now
                    });
                    let dt = now.saturating_sub(prev);
                    if dt >= 33_333 {
                        last.set(Some(now));
                        let elapsed = &stage.imp().elapsed;
                        elapsed.set(elapsed.get() + Duration::from_micros(dt as u64));
                        stage.queue_draw();
                    }
                    glib::ControlFlow::Continue
                })));
        }
    }
}

#[cfg(test)]
#[path = "../../tests/desktop/artwork.rs"]
mod tests;
