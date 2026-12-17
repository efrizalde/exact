if (pat == 8u) {
    // Animated dual-scroll water ripples, caustic shimmer, and Fresnel clarity.
    let t = fx_seconds();
    let wind = lit_payloads[LIT_ATMO].v[0];
    let dir_a = normalize(vec2f(wind.x, wind.y) + vec2f(1e-4, 0.0));
    let dir_b = vec2f(-dir_a.y, dir_a.x);
    let p_a = world.xz * (1.85 * inv_s) + dir_a * (t * 0.42);
    let p_b = world.xz * (3.10 * inv_s) + (dir_b * 0.7 - dir_a * 0.4) * (t * 0.34);
    let eps = 0.08;
    let h0 = fx_noise2(p_a) * 0.6 + fx_noise2(p_b) * 0.4;
    let hx = fx_noise2(p_a + vec2f(eps, 0.0)) * 0.6 + fx_noise2(p_b + vec2f(eps, 0.0)) * 0.4;
    let hz = fx_noise2(p_a + vec2f(0.0, eps)) * 0.6 + fx_noise2(p_b + vec2f(0.0, eps)) * 0.4;
    let gx = (hx - h0) / eps;
    let gz = (hz - h0) / eps;
    let wave_n = normalize(n_in + vec3f(-gx, 0.0, -gz) * (0.14 * pat_strength));
    let caustic = pow(clamp(1.0 - abs(h0 - 0.52) * 3.8, 0.0, 1.0), 3.0);
    let water_tint = mix(s.base * 0.76, s.base * 1.24 + vec3f(0.04, 0.08, 0.09), caustic * 0.45);
    s.base = mix(s.base, water_tint, pat_strength);
    s.roughness = mix(s.roughness, min(s.roughness, 0.055), pat_strength);
    s.clearcoat = max(s.clearcoat, 0.90 * pat_strength);
    s.normal = wave_n;
}
