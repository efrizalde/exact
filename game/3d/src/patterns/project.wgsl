if (pat < 8u) {
    // Smooth triplanar projection with world-space bump normal perturbation.
    let an = abs(n_in);
    let w3 = an * an * an * an;
    let w_sum = max(w3.x + w3.y + w3.z, 1e-5);
    let w = w3 / w_sum;

    var alb = vec3f(0.0);
    var r_del = 0.0;
    var bump = vec3f(0.0);
    if (w.x > 0.005) {
        let sx = fx_pattern_2d(pat, vec2f(world.z, world.y) * inv_s);
        alb += sx.albedo * w.x;
        r_del += sx.rough_delta * w.x;
        bump += vec3f(0.0, sx.grad.y, sx.grad.x) * w.x;
    }
    if (w.y > 0.005) {
        let sy = fx_pattern_2d(pat, vec2f(world.x, world.z) * inv_s);
        alb += sy.albedo * w.y;
        r_del += sy.rough_delta * w.y;
        bump += vec3f(sy.grad.x, 0.0, sy.grad.y) * w.y;
    }
    if (w.z > 0.005) {
        let sz = fx_pattern_2d(pat, vec2f(world.x, world.y) * inv_s);
        alb += sz.albedo * w.z;
        r_del += sz.rough_delta * w.z;
        bump += vec3f(sz.grad.x, sz.grad.y, 0.0) * w.z;
    }
    s.base = mix(s.base, s.base * alb, pat_strength);
    s.roughness = clamp(s.roughness + r_del * pat_strength, 0.045, 1.0);
    let tangent_bump = bump - n_in * dot(bump, n_in);
    s.normal = normalize(n_in + tangent_bump * (0.28 * pat_strength));
}
