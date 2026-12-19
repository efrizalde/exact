use super::*;
use alloc::{boxed::Box, collections::BTreeSet, vec::Vec};

#[derive(Clone, Copy, Default)]
pub struct FontCalculation {
    pub points: f32,
    pub reads_root: bool,
    pub reads_parent: bool,
    pub reads_viewport: bool,
}

pub type FontResolver = fn(u32, f64, [f32; 2], f32, f32) -> Option<FontCalculation>;
pub(crate) const FONT_VIEWPORT: u8 = 1 << 4;
pub(crate) const FONT_ROOT: u8 = 1 << 5;

/// A session’s environment samples and the boxes whose computed styles read them.
pub(crate) struct Insets {
    font: Option<(FontResolver, [f32; 2])>,
    pub values: [i32; 4],
    pub env: LayoutEnv,
    readers: Box<dyn Readers>,
}

/// Hidden boxes skip physical edges until shown. Their fonts can still be inherited.
trait Readers {
    /// Subscribe a box to the edges its new style reads and unsubscribe it from those it
    /// no longer reads, entered in the turn's journal first.
    fn mark(
        &mut self,
        id: SlotId,
        before: Option<&ComputedStyle>,
        after: Option<&ComputedStyle>,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault>;
    /// Move a box's subscriptions from the edges in `before` to those in `after`: a
    /// mark, or the undo of one.
    fn restore(&mut self, id: SlotId, before: u8, after: u8);
    /// The boxes that read any edge in `edges`, each once, in slot order.
    fn reading(&self, edges: u8) -> Result<Vec<SlotId>, CoreFault>;
}

#[derive(Default)]
struct Subscribed([BTreeSet<SlotId>; 6]);

impl Readers for Subscribed {
    fn mark(
        &mut self,
        id: SlotId,
        before: Option<&ComputedStyle>,
        after: Option<&ComputedStyle>,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        let before = before.map_or(0, ComputedStyle::inset_readers);
        let after = after.map_or(0, ComputedStyle::inset_readers);
        if before != after {
            j.before_inset_reader(id, after, before)?;
            self.restore(id, before, after);
        }
        Ok(())
    }

    fn restore(&mut self, id: SlotId, before: u8, after: u8) {
        for (edge, readers) in self.0.iter_mut().enumerate() {
            let bit = 1 << edge;
            match (before & bit != 0, after & bit != 0) {
                (false, true) => {
                    readers.insert(id);
                }
                (true, false) => {
                    readers.remove(&id);
                }
                _ => {}
            }
        }
    }

    fn reading(&self, edges: u8) -> Result<Vec<SlotId>, CoreFault> {
        let mut readers = BTreeSet::new();
        for (edge, held) in self.0.iter().enumerate() {
            if edges & (1 << edge) != 0 {
                readers.extend(held.iter().copied());
            }
        }
        let mut out = Vec::new();
        out.try_reserve(readers.len())?;
        out.extend(readers);
        Ok(out)
    }
}

impl Insets {
    pub(crate) fn font(
        &self,
        (id, px): (u32, f64),
        root: f32,
        parent: f32,
    ) -> Option<FontCalculation> {
        let (resolve, viewport) = self.font?;
        resolve(id, px, viewport, root, parent)
    }

    fn update_font_viewport(
        &mut self,
        viewport: [f32; 2],
        j: &mut TxnJournal,
    ) -> Result<bool, CoreFault> {
        let Some((_, current)) = &mut self.font else {
            return Ok(false);
        };
        if viewport.iter().any(|v| !v.is_finite() || *v < 0.) {
            return Err(CoreFault::OutOfBounds);
        }
        if *current == viewport {
            return Ok(false);
        }
        j.before_font_viewport(*current)?;
        *current = viewport;
        Ok(true)
    }

    pub(super) fn root_font_readers(&self) -> Result<Vec<SlotId>, CoreFault> {
        self.readers.reading(FONT_ROOT)
    }

    /// The box's subscriptions for its style before and after a change, through the link.
    pub(super) fn mark(
        &mut self,
        id: SlotId,
        before: Option<&ComputedStyle>,
        after: Option<&ComputedStyle>,
        j: &mut TxnJournal,
    ) -> Result<(), CoreFault> {
        self.readers.mark(id, before, after, j)
    }
}

impl LayoutSeam {
    pub(super) fn set_insets(
        &mut self,
        values: [i32; 4],
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        let held = self.insets.as_deref_mut().ok_or(CoreFault::InvalidPlan)?;
        if values == held.values {
            return Ok(());
        }
        let changed = (0..4)
            .filter(|&edge| values[edge] != held.values[edge])
            .fold(0, |edges, edge| edges | 1 << edge);
        let readers = held.readers.reading(changed)?;
        j.before_insets(held.values)?;
        j.before_layout_env(held.env)?;
        held.values = values;
        held.env.safe_area = values.map(|v| v as f32 / 64.0);
        if let Some(driver) = driver.as_deref_mut() {
            driver.set_env(&held.env)?;
        }
        self.clear_mount_memo();
        self.needs_flush = true;
        for id in readers {
            self.restyle(id, j, driver)?;
        }
        Ok(())
    }

    pub(super) fn set_layout_env(
        &mut self,
        env: LayoutEnv,
        j: &mut TxnJournal,
        driver: &mut Option<Box<dyn LayoutDriver>>,
    ) -> Result<(), CoreFault> {
        if env.validate().is_err() {
            return Err(CoreFault::OutOfBounds);
        }
        let values = env.safe_area_units().ok_or(CoreFault::OutOfBounds)?;
        let held = self.insets.as_deref_mut().ok_or(CoreFault::InvalidPlan)?;
        let font_changed = held.update_font_viewport(env.viewport, j)?;
        if held.env == env && held.values == values && !font_changed {
            return Ok(());
        }
        let changed = (0..4)
            .filter(|&edge| values[edge] != held.values[edge])
            .fold(0, |edges, edge| edges | 1 << edge);
        let changed = changed | if font_changed { FONT_VIEWPORT } else { 0 };
        let readers = if changed != 0 {
            held.readers.reading(changed)?
        } else {
            Vec::new()
        };
        if held.values != values {
            j.before_insets(held.values)?;
            held.values = values;
        }
        j.before_layout_env(held.env)?;
        held.env = env;
        if let Some(driver) = driver.as_deref_mut() {
            driver.set_env(&held.env)?;
        }
        self.clear_mount_memo();
        self.needs_flush = true;
        for id in readers {
            self.restyle(id, j, driver)?;
        }
        Ok(())
    }

    pub(crate) fn restore_font_viewport(&mut self, previous: [f32; 2]) {
        if let Some((_, viewport)) = self.insets.as_mut().and_then(|e| e.font.as_mut()) {
            *viewport = previous;
        }
    }

    pub(crate) fn restore_insets(&mut self, values: [i32; 4]) {
        self.insets.as_mut().expect("linked safe-area state").values = values;
    }

    pub(crate) fn restore_layout_env(&mut self, env: LayoutEnv) {
        self.insets.as_mut().expect("linked safe-area state").env = env;
    }

    pub(crate) fn restore_inset_reader(&mut self, id: SlotId, before: u8, after: u8) {
        self.insets
            .as_mut()
            .expect("linked safe-area state")
            .readers
            .restore(id, before, after);
    }

    pub fn layout_env(&self) -> Option<&LayoutEnv> {
        self.insets.as_deref().map(|held| &held.env)
    }
}

pub fn enable(session: &mut crate::CoreSession, values: [i32; 4]) {
    let env = LayoutEnv {
        safe_area: values.map(|v| v as f32 / 64.0),
        ..LayoutEnv::default()
    };
    install(session, env, values);
}

/// Enable session-owned `LayoutEnv` storage with an initial full environment sample.
pub fn enable_with_env(session: &mut crate::CoreSession, env: LayoutEnv) {
    install(session, env, env.safe_area_units().unwrap_or([0; 4]));
}

fn install(session: &mut crate::CoreSession, env: LayoutEnv, values: [i32; 4]) {
    session.layout.clear_mount_memo();
    session.layout.insets = Some(Box::new(Insets {
        values,
        env,
        readers: Box::new(Subscribed::default()),
        font: None,
    }));
    if let Some(driver) = session.layout_links.driver.as_deref_mut() {
        let _ = driver.set_env(&env);
    }
}

impl crate::CoreSession {
    /// Install the font evaluator selected by this product before mounting its first root.
    pub fn link_font_calculations(&mut self, resolve: FontResolver, viewport: [f32; 2]) {
        self.layout.clear_mount_memo();
        if let Some(held) = self.layout.insets.as_mut() {
            held.font = Some((resolve, viewport));
        }
    }
}

impl crate::Turn<'_> {
    pub fn set_font_viewport(&mut self, viewport: [f32; 2]) -> Result<(), CoreFault> {
        self.stage(|s| {
            let Some(held) = s.layout.insets.as_deref_mut() else {
                return Ok(());
            };
            if !held.update_font_viewport(viewport, &mut s.scratch.journal)? {
                return Ok(());
            }
            let readers = held.readers.reading(FONT_VIEWPORT)?;
            s.layout.clear_mount_memo();
            for id in readers {
                s.layout
                    .restyle(id, &mut s.scratch.journal, &mut s.layout_links.driver)?;
            }
            Ok(())
        })
    }

    pub fn set_safe_area(&mut self, values: [i32; 4]) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.layout
                .set_insets(values, &mut s.scratch.journal, &mut s.layout_links.driver)
        })
    }

    pub fn set_layout_env(&mut self, env: LayoutEnv) -> Result<(), CoreFault> {
        self.stage(|s| {
            s.layout
                .set_layout_env(env, &mut s.scratch.journal, &mut s.layout_links.driver)
        })
    }
}
