struct FxPatternSample {
    albedo: vec3f,
    rough_delta: f32,
    grad: vec2f,
}

// Evaluates a single 2D procedural PBR pattern plane.
fn fx_pattern_2d(pat: u32, uv: vec2f) -> FxPatternSample {
    var out: FxPatternSample;
    out.albedo = vec3f(1.0);
    out.rough_delta = 0.0;
    out.grad = vec2f(0.0);

    return out;
}
