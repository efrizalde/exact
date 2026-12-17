//! Built-in post-processing effects shipped by `exact-game-post`.

use super::{Effect, ParameterKind, Parameters, SnippetField};
use exact_game_core::components;
use exact_game_derive::Data;

/// Darkens the edge outside `radius`, over `softness`, by `strength`.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Vignette {
    pub strength: f32,
    pub radius: f32,
    pub softness: f32,
    pub colour: [u8; 4],
}

impl Default for Vignette {
    fn default() -> Self {
        Self {
            strength: 0.0,
            radius: 0.72,
            softness: 0.28,
            colour: [0, 0, 0, 255],
        }
    }
}

/// Colour grading in linear colour: exposure, contrast, saturation, lift, gain.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Grade {
    pub exposure: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub lift: f32,
    pub gain: f32,
}

impl Default for Grade {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 1.0,
            saturation: 1.0,
            lift: 0.0,
            gain: 1.0,
        }
    }
}

/// No tone mapping, the `x/(1+x)` Reinhard curve, or the fitted Filmic curve.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub enum ToneCurve {
    #[default]
    None,
    Reinhard,
    Filmic,
}

impl ToneCurve {
    /// The curve's scalar definition, used by reports and reference checks.
    pub fn map(self, x: f32) -> f32 {
        match self {
            Self::None => x,
            Self::Reinhard => x / (1.0 + x),
            Self::Filmic => {
                ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
            }
        }
    }
}

/// Selects a tone curve. The selection is stepped at the newer tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Data)]
pub struct ToneMap {
    pub curve: ToneCurve,
}

/// Colours pixels beside a scene-depth discontinuity.
///
/// Outline sees geometry registered for a depth-only pass. Geometry with no such
/// pipeline, including sprites, contributes no depth and is left unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Data)]
pub struct Outline {
    pub width: f32,
    pub colour: [u8; 4],
    pub threshold: f32,
}

impl Default for Outline {
    fn default() -> Self {
        Self {
            width: 1.0,
            colour: [0, 0, 0, 255],
            threshold: 0.01,
        }
    }
}

mod vignette_component {
    use super::*;
    components! { looks: [Vignette], }
}
mod grade_component {
    use super::*;
    components! { looks: [Grade], }
}
mod tone_map_component {
    use super::*;
    components! { looks: [ToneMap], }
}
mod outline_component {
    use super::*;
    components! { looks: [Outline], }
}

pub use grade_component::list as grade_list;
pub use outline_component::list as outline_list;
pub use tone_map_component::list as tone_map_list;
pub use vignette_component::list;

impl Effect for Vignette {
    const NAME: &'static str = "vignette";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    let aspect = size.x / size.y;
    let q = (point - vec2f(0.5)) * vec2f(aspect, 1.0);
    let edge = smoothstep(p[1].x - p[2].x, p[1].x, length(q));
    return mix(colour, vec4f(p[3].rgb, colour.a), edge * clamp(p[0].x, 0.0, 1.0));
}"#;
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "strength",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "radius",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "softness",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "colour",
            blend: ParameterKind::Blend,
        },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.f32(self.strength);
        out.f32(self.radius);
        out.f32(self.softness);
        out.colour(self.colour);
    }
}

impl Effect for Grade {
    const NAME: &'static str = "grade";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    var c = clamp(colour.rgb, vec3f(-65504.0), vec3f(65504.0)) * exp2(p[0].x);
    c = (c - vec3f(0.5)) * p[1].x + vec3f(0.5);
    let luma = dot(c, vec3f(0.2126, 0.7152, 0.0722));
    c = mix(vec3f(luma), c, p[2].x);
    return vec4f((c + vec3f(p[3].x)) * p[4].x, colour.a);
}"#;
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "exposure",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "contrast",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "saturation",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "lift",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "gain",
            blend: ParameterKind::Blend,
        },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.f32(self.exposure);
        out.f32(self.contrast);
        out.f32(self.saturation);
        out.f32(self.lift);
        out.f32(self.gain);
    }
}

impl Effect for ToneMap {
    const NAME: &'static str = "tone-map";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    let mode = u32(p[0].x);
    let r = colour.rgb / (vec3f(1.0) + colour.rgb);
    let f = clamp((colour.rgb * (2.51 * colour.rgb + vec3f(0.03))) / (colour.rgb * (2.43 * colour.rgb + vec3f(0.59)) + vec3f(0.14)), vec3f(0.0), vec3f(1.0));
    return vec4f(select(select(colour.rgb, r, mode == 1u), f, mode == 2u), colour.a);
}"#;
    const FIELDS: &'static [SnippetField] = &[SnippetField {
        name: "curve",
        blend: ParameterKind::Step,
    }];
    fn parameters(&self, out: &mut Parameters) {
        out.step(match self.curve {
            ToneCurve::None => 0,
            ToneCurve::Reinhard => 1,
            ToneCurve::Filmic => 2,
        });
    }
}

impl Effect for Outline {
    const DEPTH: bool = true;
    const NAME: &'static str = "outline";
    const WGSL: &'static str = r#"fn effect(colour: vec4f, depth: vec4f, size: vec2f, point: vec2f, p: array<vec4f, 8>) -> vec4f {
    let edge = select(0.0, 1.0, depth.w > p[2].x && p[0].x > 0.0);
    return mix(colour, vec4f(p[1].rgb, colour.a), edge);
}"#;
    const FIELDS: &'static [SnippetField] = &[
        SnippetField {
            name: "width",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "colour",
            blend: ParameterKind::Blend,
        },
        SnippetField {
            name: "threshold",
            blend: ParameterKind::Blend,
        },
    ];
    fn parameters(&self, out: &mut Parameters) {
        out.f32(self.width);
        out.colour(self.colour);
        out.f32(self.threshold);
    }
}
