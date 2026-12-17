#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PaintField {
    Background,
    ObjectFit,
    SymbolRendering,
    SymbolPalette,
    Tint,
    Shadows,
    Gradient,
    ZIndex,
    Opacity,
    PressHaptic,
    ForegroundBlur,
    Fill,
    Stroke,
    Translate,
    TranslatePercent,
    TranslateZ,
    Scale,
    Rotate,
    Transition,
    TransformOrigin,
    ColorScheme,
    AccentColor,
    CaretColor,
    GlassTint,
    ScrollEdgeEffect,
    PressOpacity,
    PressOpacityTo,
    PressScale,
    PressBackgroundColor,
    Animation,
    ExitAnimation,
    ScrollEdgeHidden,
    Border(u8),
    Corner(u8),
    VectorMetric(u8),
}

impl PaintField {
    #[allow(dead_code)]
    pub fn supports_open_scalar(self) -> bool {
        matches!(
            self,
            Self::Corner(_)
                | Self::VectorMetric(_)
                | Self::ZIndex
                | Self::Opacity
                | Self::Scale
                | Self::Translate
                | Self::TranslatePercent
                | Self::TranslateZ
                | Self::Background
                | Self::AccentColor
                | Self::GlassTint
                | Self::Tint
                | Self::PressOpacity
                | Self::PressOpacityTo
                | Self::PressScale
                | Self::PressBackgroundColor
                | Self::Border(_)
                | Self::Shadows
                | Self::ScrollEdgeEffect
                | Self::ScrollEdgeHidden
        )
    }
}

/// The physical side/corner order used by Paint. The schema supplies every field name.
pub fn field<const VECTOR_METRICS: bool>(name: &str) -> Option<PaintField> {
    const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
    const CORNERS: [&str; 4] = ["top_left", "top_right", "bottom_right", "bottom_left"];
    if name == "background_color" {
        Some(PaintField::Background)
    } else if name == "background_image" {
        Some(PaintField::Gradient)
    } else if name == "box_shadow" {
        Some(PaintField::Shadows)
    } else if name == "tint_color" {
        Some(PaintField::Tint)
    } else if name == "z_index" {
        Some(PaintField::ZIndex)
    } else if name == "filter" {
        Some(PaintField::ForegroundBlur)
    } else if name == "press_haptic" {
        Some(PaintField::PressHaptic)
    } else if name == "opacity" {
        Some(PaintField::Opacity)
    } else if name == "symbol_rendering" {
        Some(PaintField::SymbolRendering)
    } else if name == "symbol_palette" {
        Some(PaintField::SymbolPalette)
    } else if name == "object_fit" {
        Some(PaintField::ObjectFit)
    } else if name == "fill" {
        Some(PaintField::Fill)
    } else if VECTOR_METRICS && name == "r" {
        Some(PaintField::VectorMetric(0))
    } else if VECTOR_METRICS && name == "stroke_width" {
        Some(PaintField::VectorMetric(1))
    } else if VECTOR_METRICS && name == "stroke_opacity" {
        Some(PaintField::VectorMetric(2))
    } else if name == "stroke" {
        Some(PaintField::Stroke)
    } else if name == "translate" {
        Some(PaintField::Translate)
    } else if name == "translate_percent" {
        Some(PaintField::TranslatePercent)
    } else if name == "translate_z" {
        Some(PaintField::TranslateZ)
    } else if name == "rotate" {
        Some(PaintField::Rotate)
    } else if name == "transform_origin" {
        Some(PaintField::TransformOrigin)
    } else if matches!(name, "transition" | "layout_transition") {
        Some(PaintField::Transition)
    } else if name == "scale" {
        Some(PaintField::Scale)
    } else if name == "color_scheme" {
        Some(PaintField::ColorScheme)
    } else if name == "accent_color" {
        Some(PaintField::AccentColor)
    } else if name == "caret_color" {
        Some(PaintField::CaretColor)
    } else if name == "glass_tint" {
        Some(PaintField::GlassTint)
    } else if name == "scroll_edge_effect" {
        Some(PaintField::ScrollEdgeEffect)
    } else if name == "press_opacity" {
        Some(PaintField::PressOpacity)
    } else if name == "press_opacity_to" {
        Some(PaintField::PressOpacityTo)
    } else if name == "press_scale" {
        Some(PaintField::PressScale)
    } else if name == "press_background_color" {
        Some(PaintField::PressBackgroundColor)
    } else if name == "animation" {
        Some(PaintField::Animation)
    } else if name == "exit_animation" {
        Some(PaintField::ExitAnimation)
    } else if name == "scroll_edge_effect_hidden" {
        Some(PaintField::ScrollEdgeHidden)
    } else if let Some(side) = name.strip_prefix("border_color_") {
        SIDES
            .iter()
            .position(|&s| s == side)
            .map(|i| PaintField::Border(i as u8))
    } else {
        let corner = name.strip_prefix("border_radius_")?;
        CORNERS
            .iter()
            .position(|&s| s == corner)
            .map(|i| PaintField::Corner(i as u8))
    }
}
