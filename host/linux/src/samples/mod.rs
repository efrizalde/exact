//! Linked clients for the private sample registries (LLP 1231.000 D19).
mod applications;
mod compiled;
mod drawing;
mod frames;
mod panes;
mod region;
mod service;
mod widgets;

pub use applications::installed;
use exact_core::sub_arena::SubArenaId;
use exact_sdui_host::{RemoteRegion, WidgetHost, WidgetRegion, WidgetRenderState};
use exact_sdui_wire::ScalarValue;
use frames::Request;
use gtk4::{glib, prelude::*};
use region::{label, Input, Region};
use widgets::*;
