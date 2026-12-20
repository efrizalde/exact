//! The Linux host (LLP 1231): one session's scene painted in whole pixels, into a frame
//! with no display or onto a Wayland surface, and driven by a keyboard, a keypad, a
//! pointer or a finger. What one device's system gives its apps (a keypad's table, an
//! on-screen keyboard, the background) the app gives the host.
//!
//! The Windows CPU trial uses the same display without the Wayland surface (LLP 1197).

pub mod answer;
#[cfg(all(target_os = "linux", feature = "desktop"))]
pub mod desktop;
pub mod font;
pub mod frame;
pub mod host;
#[cfg(all(
    target_os = "linux",
    any(feature = "reads", feature = "signed-network")
))]
mod http_agent;
pub mod keymap;
pub mod keys;
#[cfg(all(target_os = "linux", feature = "queries"))]
pub mod live;
#[cfg(all(target_os = "linux", feature = "local"))]
pub mod local;
mod navigation;
pub mod paint;
#[cfg(all(target_os = "linux", any(test, feature = "providers")))]
pub mod providers;
#[cfg(all(target_os = "linux", feature = "reads"))]
pub mod reads;
pub mod remote;
#[cfg(all(target_os = "linux", feature = "sends"))]
mod sends;
#[cfg(target_os = "linux")]
pub mod wayland;

pub use answer::{Answer, HttpAnswer, Typed};
pub use frame::{Frame, Picture, Rect};
pub use host::{
    After, Calls, Host, Http, Keyboard, Leave, Pictures, Search, TOUCH_SLOP, VectorNodeRow, Vectors,
};
pub use keys::{Held, Key, Keys};
pub use paint::Painted;
pub use remote::Direction;
