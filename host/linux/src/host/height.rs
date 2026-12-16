//! A height gesture belongs to the mounted handle and its ancestor (LLP 1231.000 D27).
use super::*;

pub use exact_core_engine::terminal_height::Binding;
use exact_motion::{Property, TimingFunction, Transition, Transitions};

pub(super) struct Sheet {
    binding: Binding,
    sequence: u64,
    visit: u64,
    size: (u32, u32),
    animation: Option<Animation>,
}

struct Animation {
    timing: Transition,
    start: Option<f64>,
    from: f64,
    to: f64,
    velocity: f64,
}

impl Animation {
    fn sample(&mut self, ms: f64) -> Option<f32> {
        let t = (ms - *self.start.get_or_insert(ms)) / 1000. - self.timing.delay;
        if t < 0. {
            return Some(self.from as f32);
        }
        let height = match &self.timing.timing {
            TimingFunction::Spring(s) => {
                let sample = s.sample(self.from - self.to, self.velocity, t);
                if sample.at_rest() {
                    return None;
                }
                self.to + sample.displacement
            }
            TimingFunction::Easing(e) => {
                if t >= self.timing.duration {
                    return None;
                }
                self.from + (self.to - self.from) * e.progress(t / self.timing.duration)
            }
        };
        height.is_finite().then_some(height.max(0.) as f32)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Input {
    Begin,
    Drag(f64),
    Release {
        height: f64,
        velocity: f64,
        reduced: bool,
    },
    Cancel,
}

impl<
        C: Calls,
        H: Http,
        const DATA: bool,
        const EDITS: bool,
        const ROUTES: bool,
        const SELECT: u32,
    > Host<C, H, DATA, EDITS, ROUTES, SELECT>
where
    CoreEngine<DATA, EDITS, ROUTES, SELECT>: DataPath,
{
    pub fn height_binding(&self, handle: u32) -> Option<Binding> {
        self.engine
            .terminal_height_binding(&self.snapshot, &self.companion, handle, |node| {
                self.inert(node)
            })
    }

    fn valid_height(&self, active: &Sheet) -> bool {
        active.visit == self.navigation.visit
            && active.size == self.size
            && self.height_binding(active.binding.handle.node).as_ref() == Some(&active.binding)
    }

    pub(super) fn cancel_height(&mut self) -> Result<(), String> {
        if let Some(sheet) = self.sheet.take() {
            self.engine.terminal_sheet_layout(&sheet.binding, None)?;
            self.stale = true;
        }
        Ok(())
    }

    pub fn height_input(
        &mut self,
        binding: &Binding,
        sequence: u64,
        input: Input,
    ) -> Result<(), String> {
        let finite = |v: f64| (v as f32).is_finite();
        if matches!(input, Input::Begin) {
            if self.height_binding(binding.handle.node).as_ref() != Some(binding) {
                return Ok(());
            }
            if let Some(current) = self.sheet.as_ref() {
                if current.animation.is_none() {
                    return Ok(());
                }
                if current.binding != *binding {
                    self.cancel_height()?;
                }
            }
            self.sheet = Some(Box::new(Sheet {
                binding: binding.clone(),
                sequence,
                visit: self.navigation.visit,
                size: self.size,
                animation: None,
            }));
            return Ok(());
        }
        let Some(current) = self
            .sheet
            .as_ref()
            .filter(|s| s.sequence == sequence && s.binding == *binding && s.animation.is_none())
        else {
            return Ok(());
        };
        if !self.valid_height(current) {
            self.cancel_height()?;
            return self.settle();
        }
        match input {
            Input::Drag(height) if finite(height) && height >= 0. => {
                self.engine
                    .terminal_sheet_layout(binding, Some(height as f32))?;
            }
            Input::Release {
                height,
                velocity,
                reduced,
            } if finite(height) && height >= 0. && finite(velocity) => {
                self.engine.terminal_gesture(
                    binding.handle.node,
                    exact_plan::EventKind::Heightrelease,
                    &[Value::Number(height), Value::Number(velocity)],
                )?;
                let timing = binding
                    .transition
                    .as_ref()
                    .filter(|_| !reduced)
                    .and_then(|text| Transitions::parse(text).ok())
                    .and_then(|rows| rows.matching(Property::Height).cloned());
                let goal = self.engine.terminal_sheet_goal(binding);
                if let (Some(timing), Some(goal)) = (timing, goal) {
                    self.sheet.as_mut().unwrap().animation = Some(Animation {
                        timing,
                        start: None,
                        from: height,
                        to: goal.into(),
                        velocity,
                    });
                    self.engine
                        .terminal_sheet_layout(binding, Some(height as f32))?;
                    self.stale = true;
                } else {
                    self.cancel_height()?;
                }
            }
            _ => self.cancel_height()?,
        }
        self.settle()
    }

    /// Advance only after acknowledgement of the last displayed layout.
    pub fn advance_height(&mut self, ms: f64) -> Result<(), String> {
        let Some(sheet) = self.sheet.as_ref() else {
            return Ok(());
        };
        if !self.valid_height(sheet) || !ms.is_finite() {
            self.cancel_height()?;
            return self.settle();
        }
        if self.awaiting_display || self.unshown.is_some() {
            return Ok(());
        }
        let sheet = self.sheet.as_mut().unwrap();
        let Some(animation) = sheet.animation.as_mut() else {
            return Ok(());
        };
        if let Some(h) = animation.sample(ms) {
            self.engine.terminal_sheet_layout(&sheet.binding, Some(h))?;
            self.stale = true;
        } else {
            self.cancel_height()?;
        }
        self.settle()
    }
}
