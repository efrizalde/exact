//! Projected buttons and publication of native canvas layers.
use super::*;

/// Map a child's local points into its canvas. The row-major matrix acts on
/// (x, y, 1). Divide the first two coordinates by the third.
#[derive(Clone, Copy, PartialEq)]
pub struct Placement {
    pub homography: [f32; 9],
    pub depth: f32,
    pub opacity: f32,
}

type Size = [f32; 2];

pub(super) fn ordered(
    children: &[(Target, Size)],
    placements: Vec<Option<Placement>>,
) -> Result<Vec<(Target, Option<Placement>)>, String> {
    if children.len() != placements.len() {
        return Err("expected one placement per canvas child".into());
    }
    let mut result = Vec::with_capacity(children.len());
    for (&(target, [w, h]), placement) in children.iter().zip(placements) {
        if let Some(p) = placement {
            let [a, b, c, d, e, f, g, j, k] = p.homography;
            let determinant = a * (e * k - f * j) - b * (d * k - f * g) + c * (d * j - e * g);
            // The perspective divisor is linear, so check its extrema at the four corners.
            let corners = [k, g * w + k, j * h + k, g * w + j * h + k];
            if !p.depth.is_finite()
                || !(p.opacity > 0. && p.opacity <= 1.)
                || !determinant.is_finite()
                || determinant == 0.
                || corners.iter().any(|&z| !z.is_finite() || z <= 0.)
            {
                return Err("invalid canvas child projection".into());
            }
        }
        result.push((target, placement));
    }
    result.sort_by(|(_, a), (_, b)| {
        let depth = |p: &Option<Placement>| p.map_or(f32::NEG_INFINITY, |p| p.depth);
        depth(a).partial_cmp(&depth(b)).expect("validated depth")
    });
    Ok(result)
}

/// A host surface that arranges native buttons. Return one placement per child
/// in scene order. Use None for a hidden child and opacity in (0, 1] for a
/// visible one. Larger depths paint nearer the viewer. Equal depths preserve
/// scene order. The worker calls project with no access to GTK widgets.
/// Implement `Projector<Motion>` for animated placements.
pub trait Projector<P = Option<Placement>>: Send + 'static {
    fn surface(&self) -> (&str, usize);
    fn project(
        &self,
        binding: &CanvasBinding,
        canvas: &exact_scene::Item,
        children: &[&exact_scene::Item],
    ) -> Result<Vec<P>, String>;
}

type State = Box<dyn std::any::Any + Send>;
type Sample = (Option<Placement>, bool);

/// An app sampler for one native button. GTK retains its state for the
/// lifetime of the mount and replaces the sampler on each publication.
pub struct Motion {
    state: State,
    sample: Box<dyn FnMut(&mut State, Option<Duration>) -> Sample + Send>,
}

impl Motion {
    /// The frame interval is zero on publication. On a request to reduce
    /// motion it is None. In that case return the final placement at once.
    /// Return true to request another display frame.
    pub fn new<S: Default + Send + 'static>(
        mut sample: impl FnMut(&mut S, Option<Duration>) -> Sample + Send + 'static,
    ) -> Self {
        Self {
            state: Box::new(()),
            sample: Box::new(move |state, dt| {
                if !state.is::<S>() {
                    *state = Box::<S>::default();
                }
                sample(state.downcast_mut::<S>().unwrap(), dt)
            }),
        }
    }
}

impl From<Option<Placement>> for Motion {
    fn from(p: Option<Placement>) -> Self {
        Self::new(move |_: &mut (), _| (p, false))
    }
}

pub(in crate::desktop) enum Layer {
    Artwork(Target, Artwork),
    Buttons(Buttons),
}

pub(in crate::desktop) struct Buttons {
    pub(super) parent: Target,
    pub(super) children: Vec<(Target, Size)>,
    pub(super) motions: Vec<Motion>,
}

type Positions = Vec<(Target, Option<Placement>)>;

impl Buttons {
    pub(super) fn inherit(&mut self, old: Buttons) {
        // A keyed child can move to a different slot without remounting.
        let mut states: HashMap<_, _> = old
            .children
            .into_iter()
            .zip(old.motions)
            .map(|((target, _), m)| (target, m.state))
            .collect();
        for ((target, _), motion) in self.children.iter().zip(&mut self.motions) {
            if let Some(state) = states.remove(target) {
                motion.state = state;
            }
        }
    }

    pub(super) fn sample(
        &mut self,
        elapsed: Option<Duration>,
    ) -> Result<(Positions, bool), String> {
        let mut moving = false;
        let placements = self
            .motions
            .iter_mut()
            .map(|m| {
                let (p, more) = (m.sample)(&mut m.state, elapsed);
                moving |= more;
                p
            })
            .collect();
        Ok((
            ordered(&self.children, placements)?,
            moving && elapsed.is_some(),
        ))
    }
}

struct Mounted {
    layer: Buttons,
    parent: Fixed,
    buttons: HashMap<Target, (Widget, f64)>,
}

impl Mounted {
    fn apply(&mut self, elapsed: Option<Duration>) -> Result<bool, String> {
        let (positions, moving) = self.layer.sample(elapsed)?;
        let parent = &self.parent;
        let mut previous: Option<&Widget> = None;
        for (target, placement) in positions {
            let (widget, opacity) = &self.buttons[&target];
            widget.set_visible(placement.is_some());
            let Some(p) = placement else {
                continue;
            };
            if widget.prev_sibling().as_ref() != previous {
                widget.insert_after(parent, previous);
            }
            previous = Some(widget);
            widget.set_opacity(*opacity * f64::from(p.opacity));
            let [a, b, c, d, e, f, g, h, i] = p.homography;
            let matrix = graphene::Matrix::from_float([
                a, d, 0., g, b, e, 0., h, 0., 0., 1., 0., c, f, 0., i,
            ]);
            parent.set_child_transform(widget, Some(&gsk::Transform::new().matrix(&matrix)));
        }
        Ok(moving)
    }
}

#[derive(Default)]
struct Playback {
    mounted: HashMap<Target, Mounted>,
    artwork: HashMap<Target, artwork::Stage>,
    last: i64,
    tick: Option<gtk4::TickCallbackId>,
}

impl Playback {
    fn advance(&mut self, window: &Window, dt: Duration) -> Result<bool, String> {
        let elapsed = window.settings().is_gtk_enable_animations().then_some(dt);
        let mut more = false;
        for layer in self.mounted.values_mut() {
            more |= layer.apply(elapsed)?;
        }
        Ok(more)
    }
}

pub(in crate::desktop) struct Display {
    pub(super) fields: bool,
    playback: Rc<RefCell<Playback>>,
    close: UnboundedSender<Result<(), String>>,
}

impl Display {
    pub(in crate::desktop) fn new(
        close: UnboundedSender<Result<(), String>>,
        fields: bool,
    ) -> Self {
        Self {
            fields,
            playback: Rc::default(),
            close,
        }
    }

    pub(in crate::desktop) fn present(
        &self,
        window: &Window,
        layers: Vec<Layer>,
        widgets: &HashMap<Target, Native>,
    ) -> Result<(), String> {
        let mut playback = self.playback.borrow_mut();
        if layers.is_empty() && playback.mounted.is_empty() && playback.artwork.is_empty() {
            return Ok(());
        }
        let mut previous = std::mem::take(&mut playback.mounted);
        let mut retiring = std::mem::take(&mut playback.artwork);
        for item in layers {
            let mut layer = match item {
                Layer::Buttons(layer) => layer,
                Layer::Artwork(target, descriptor) => {
                    let stage = widgets
                        .get(&target)
                        .ok_or("missing artwork canvas")?
                        .container()
                        .downcast_ref::<artwork::Stage>()
                        .ok_or("missing artwork container")?;
                    retiring.remove(&target);
                    stage.commit(Some(descriptor));
                    playback.artwork.insert(target, stage.clone());
                    continue;
                }
            };
            if let Some(old) = previous.remove(&layer.parent) {
                layer.inherit(old.layer);
            }
            let parent = widgets
                .get(&layer.parent)
                .ok_or("missing projected canvas")?
                .container()
                .clone();
            let mut buttons = HashMap::new();
            for (target, _) in &layer.children {
                let widget = &widgets
                    .get(target)
                    .ok_or("missing projected button")?
                    .widget;
                // Native has just restored the authored opacity for this publication.
                buttons.insert(*target, (widget.clone(), widget.opacity()));
            }
            playback.mounted.insert(
                layer.parent,
                Mounted {
                    layer,
                    parent,
                    buttons,
                },
            );
        }
        for stage in retiring.values() {
            stage.commit(None);
        }
        if !playback.advance(window, Duration::ZERO)? {
            if let Some(tick) = playback.tick.take() {
                tick.remove();
            }
        } else if playback.tick.is_none() {
            let weak = Rc::downgrade(&self.playback);
            let close = self.close.clone();
            playback.last = window
                .frame_clock()
                .ok_or("missing display clock")?
                .frame_time();
            playback.tick = Some(window.add_tick_callback(move |window, clock| {
                let Some(state) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                let mut play = state.borrow_mut();
                let now = clock.frame_time();
                let dt = Duration::from_micros(now.saturating_sub(play.last).max(0) as u64);
                play.last = now;
                match play.advance(window, dt) {
                    Ok(true) => return glib::ControlFlow::Continue,
                    Ok(false) => (),
                    Err(e) => {
                        let _ = close.unbounded_send(Err(e));
                    }
                }
                play.tick.take();
                glib::ControlFlow::Break
            }));
        }
        Ok(())
    }
}
