//! Apple input exports share one captured runner (LLP 1172.006 E8, E12).
//! The build selects the clock and shown-input entries from the plan.
pub mod captured;
#[cfg(not(exact_core_product))]
use captured::ArchiveRegistry;
pub mod entries;
#[cfg(all(test, not(feature = "shown-archive"), not(exact_core_product)))]
mod ibex_clock_tests;
#[cfg(all(test, not(feature = "shown-archive"), not(exact_core_product)))]
mod tests;
#[path = "../transport/carrier.rs"]
pub mod transport;
#[cfg(not(exact_apple_canvas))]
pub mod worker;
