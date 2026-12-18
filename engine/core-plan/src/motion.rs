//! Resolved keyframe animations shared across mounts of a declaring node (`#![no_std]`).
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use alloc::borrow::Cow;

/// Whether a relative `press_opacity` multiplier differs from the resting `1.0` default.
pub fn press_opacity_active(v: f32) -> bool {
    v.is_finite() && (v.clamp(0.0, 1.0) - 1.0).abs() > 1e-6
}

/// Whether a `press_scale` factor is positive and differs from the resting `1.0` default.
pub fn press_scale_active(v: f32) -> bool {
    v.is_finite() && v > 0.0 && (v - 1.0).abs() > 1e-6
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnimEasing {
    Linear,
    Ease,
    EaseIn,
    EaseOut,
    EaseInOut,
    /// Binary32 control points `[x1, y1, x2, y2]`.
    CubicBezier([u32; 4]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimStop {
    /// Binary32 offset in `[0.0, 1.0]`.
    pub offset: u32,
    pub easing: Option<AnimEasing>,
    /// Binary32 opacity in `[0.0, 1.0]`.
    pub opacity: Option<u32>,
    /// Binary32 `[tx_px, ty_px, tx_pct, ty_pct]`.
    pub translate: Option<[u32; 4]>,
    /// Binary32 uniform scale factor.
    pub scale: Option<u32>,
    /// Binary32 angle in degrees.
    pub rotate: Option<u32>,
    /// `[light_rgba, dark_rgba]` packed `0xRRGGBBAA`.
    pub background: Option<[u32; 2]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnimEntry {
    pub name: Cow<'static, str>,
    /// Binary32 duration in milliseconds.
    pub duration_ms: u32,
    /// Binary32 delay in milliseconds.
    pub delay_ms: u32,
    /// Binary32 iteration count (`0.0` bits when `infinite == true`).
    pub iterations: u32,
    pub infinite: bool,
    pub paused: bool,
    /// `0=normal, 1=reverse, 2=alternate, 3=alternate-reverse`.
    pub direction: u8,
    /// `0=none, 1=forwards, 2=backwards, 3=both`.
    pub fill_mode: u8,
    pub easing: AnimEasing,
    pub stops: Box<[AnimStop]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnimList {
    entries: Box<[AnimEntry]>,
    exit: bool,
}

impl AnimList {
    pub fn new(entries: Box<[AnimEntry]>, exit: bool) -> Self {
        Self { entries, exit }
    }

    pub fn entries(&self) -> &[AnimEntry] {
        &self.entries
    }

    pub fn is_exit(&self) -> bool {
        self.exit
    }
}
