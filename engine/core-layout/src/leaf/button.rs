use super::*;
use exact_core::layout_seam::{point_units, ButtonMetrics, ButtonRequest};

pub(crate) fn configured(
    style: &ComputedStyle,
    source: &TextSource,
) -> Option<([u32; 2], Rc<ButtonMetrics>)> {
    let [style, size] = style.button_configuration();
    if size == 0 {
        return None;
    }
    let style = exact_core::layout_seam::measured_button_ordinal(style)?;
    Some(([style, size], source.buttons()?.clone()))
}

pub(crate) struct ButtonLeaf {
    metrics: Rc<ButtonMetrics>,
    configuration: [u32; 2],
    title: String,
    symbol: [i32; 2],
    pub(crate) first_line: Cell<i32>,
}

impl ButtonLeaf {
    pub(crate) fn new(
        configuration: [u32; 2],
        metrics: Rc<ButtonMetrics>,
        title: String,
        symbol: Option<(f32, f32)>,
    ) -> Self {
        let (width, height) = symbol.unwrap_or_default();
        Self {
            metrics,
            configuration,
            title,
            symbol: [width, height].map(|v| point_units(v).unwrap_or_default()),
            first_line: Cell::default(),
        }
    }

    fn receipt(&self, width: Option<i32>) -> Result<Measurement, LeafFailure> {
        self.metrics
            .button_receipt(ButtonRequest {
                configuration: self.configuration,
                title: &self.title,
                symbol: self.symbol,
                width,
            })
            .map_err(|_| LeafFailure::InvalidReply)
    }
}

#[cfg(test)]
#[path = "button_tests.rs"]
mod tests;

impl MeasureLeaf for ButtonLeaf {
    fn first_line(&self) -> i32 {
        self.first_line.get()
    }

    fn natural_block_is_final(&self) -> bool {
        true
    }

    fn measure(&self, known: [Option<LayoutUnit>; 2]) -> Result<LeafMetrics, LeafFailure> {
        let u = LayoutUnit::from_raw;
        let natural = self.receipt(None)?;
        let minimum = self.receipt(Some(0))?;
        let offered = match known[0] {
            Some(width) if width.raw() < natural.width => self.receipt(Some(width.raw()))?,
            _ => natural,
        };
        let height = known[1].unwrap_or(u(offered.height));
        let mut result = LeafMetrics::fixed([known[0].unwrap_or(u(natural.width)), height]);
        result.contributions[0] = MinMaxSizes {
            min_content: u(minimum.width.min(natural.width)),
            max_content: u(natural.width),
        };
        result.contributions[1] = MinMaxSizes {
            min_content: u(offered.height),
            max_content: u(offered.height),
        };
        // A constrained face centres the same title in the remaining block space.
        let baseline = offered
            .baseline
            .saturating_add((height.raw() - offered.height) / 2)
            .clamp(0, height.raw());
        self.first_line.set(baseline);
        result.baseline = Some(u(baseline));
        Ok(result)
    }
}
