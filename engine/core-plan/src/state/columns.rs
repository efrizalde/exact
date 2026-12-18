//! The carried columns in a plan session: the entry a check seeds a defective link
//! through, and the work a bound column costs.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;

impl<const DATA: bool, const SELECT: u32> Session<DATA, SELECT> {
    /// Replace the carried columns' link, for a check that seeds a defective one.
    #[doc(hidden)]
    pub fn relink_columns(&mut self, link: crate::ColumnLink) {
        if let Some(state) = self.state.as_mut() {
            state.columns = Some(Box::leak(Box::new(link)));
        }
    }
}

#[cfg(test)]
mod tests;
