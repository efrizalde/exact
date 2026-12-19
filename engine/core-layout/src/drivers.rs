//! Constructors for the solver sets selected by the link generator.
use super::*;

/// Only a plan that can lay out a column needs to resume one.
pub enum FlexMode {
    Off,
    Rows,
    Full,
}

impl FlexMode {
    const fn factory(self, tier2: bool) -> Option<SolverFactory> {
        use exact_layout_flex::*;
        match (self, tier2) {
            (Self::Off, _) => None,
            (Self::Rows, false) => Some(measured_row_factory),
            (Self::Rows, true) => Some(row_factory),
            (Self::Full, false) => Some(measured_flex_factory),
            (Self::Full, true) => Some(flex_factory),
        }
    }
}

fn registry<const TIER2: bool, const GRID: bool>(flex: Option<SolverFactory>) -> SolverRegistry {
    let mut reg = SolverRegistry::new(if TIER2 {
        exact_layout_block::block_factory
    } else {
        exact_layout_block::block_factory_with_measured_leaves
    });
    if let Some(factory) = flex {
        reg.flex = factory;
    }
    if GRID {
        if TIER2 {
            table::register_inline_grid_and_table(&mut reg);
        } else {
            table::register_grid_and_table(&mut reg);
        }
    }
    reg.register_measured_leaves();
    reg
}

type SpareFlex = Rc<Cell<Option<Box<dyn SolverFrame>>>>;

/// A button can outlive nested buttons. Only the inner solver, once finished,
/// may lend its scratch to the next question in this driver.
struct ButtonFlex {
    frame: Option<Box<dyn SolverFrame>>,
    spare: SpareFlex,
}

impl SolverFrame for ButtonFlex {
    fn step(&mut self, ctx: &mut StepContext<'_>, budget: &mut Budget) -> FrameStep {
        let frame = self.frame.as_mut().unwrap();
        let step = frame.step(ctx, budget);
        if matches!(step, FrameStep::Finish(_)) && frame.prepare_for_pool() {
            self.spare.set(self.frame.take());
        }
        step
    }
}

fn measured<const GRID: bool, const BUTTONS: bool>(
    flex: Option<SolverFactory>,
) -> CoreLayoutDriver {
    let mut reg = registry::<false, GRID>(flex);
    if !BUTTONS {
        return CoreLayoutDriver::new(reg, None);
    }
    let buttons: ButtonMap = Rc::default();
    let button_boxes = buttons.clone();
    let block = reg.block;
    let flex_factory = reg.flex;
    let grid_factory = reg.grid;
    let buttons_active = buttons.clone();
    let spare = core::cell::OnceCell::<SpareFlex>::new();
    reg = reg.with_guarded_configured_factory(
        move || !buttons_active.borrow().is_empty(),
        move |q| {
            let &(fits, inner) = button_boxes.borrow().get(&q.node)?;
            let node = q.node;
            let factory: SolverFactory = match inner {
                Solver::Flex => flex_factory,
                Solver::Grid => grid_factory,
                _ => block,
            };
            let flex = (inner == Solver::Flex).then(|| spare.get_or_init(Default::default).clone());
            Some(Ok(Box::new(exact_layout_block::ButtonFrame::new(
                &q.kind,
                fits,
                move |k| {
                    let Some(spare) = &flex else {
                        return factory(node, k);
                    };
                    let mut frame = spare.take();
                    if !frame.as_mut().is_some_and(|solver| solver.recycle(node, k)) {
                        frame = Some(factory(node, k)?);
                    }
                    Ok(Box::new(ButtonFlex {
                        frame,
                        spare: spare.clone(),
                    }))
                },
            ))))
        },
    );
    CoreLayoutDriver::new(reg, Some(buttons))
}

/// The full solver set as its concrete type for inspecting driver tables.
pub fn inspectable_driver() -> CoreLayoutDriver {
    measured::<true, true>(FlexMode::Full.factory(false))
}

// The generator needs names only. A table of function pointers would retain every solver.
macro_rules! drivers {
    ($(($flex:ident, $grid:literal, $buttons:literal) => $plain:ident, $inline:ident;)*) => {
        $(
            pub fn $plain() -> Box<dyn LayoutDriver> {
                let flex = const { FlexMode::$flex.factory(false) };
                Box::new(measured::<$grid, $buttons>(flex))
            }

            pub fn $inline() -> Box<dyn LayoutDriver> {
                let flex = const { FlexMode::$flex.factory(true) };
                let reg = registry::<true, $grid>(flex);
                inline::finish_tier2::<$buttons>(reg)
            }
        )*

        pub fn solver_link(flex: FlexMode, grid: bool, buttons: bool, tier2: bool) -> &'static str {
            match (flex, grid, buttons) {
                $((FlexMode::$flex, $grid, $buttons) => if tier2 {
                    concat!("Some(exact_core_layout::", stringify!($inline), ")")
                } else {
                    concat!("Some(exact_core_layout::", stringify!($plain), ")")
                },)*
            }
        }
    };
}

drivers! {
    (Off, false, false) => driver_block_without_inline, driver_block_tier2;
    (Rows, false, false) => driver_rows_without_inline, driver_rows_tier2;
    (Full, false, false) => driver_flex_without_inline, driver_flex_tier2;
    (Off, true, false) => driver_grid_without_inline, driver_grid_tier2;
    (Rows, true, false) => driver_grid_rows_without_inline, driver_grid_rows_tier2;
    (Full, true, false) => driver_grid_flex_without_inline, driver_grid_flex_tier2;
    (Off, false, true) => driver_block_buttons_without_inline, driver_block_buttons_tier2;
    (Rows, false, true) => driver_rows_buttons_without_inline, driver_rows_buttons_tier2;
    (Full, false, true) => driver_flex_buttons_without_inline, driver_flex_buttons_tier2;
    (Off, true, true) => driver_grid_buttons_without_inline, driver_grid_buttons_tier2;
    (Rows, true, true) => driver_grid_rows_buttons_without_inline, driver_grid_rows_buttons_tier2;
    (Full, true, true) => driver_all_without_inline, driver_all_tier2;
}
