
fn fx_translucency(
    n: vec3f,
    v: vec3f,
    base: vec3f,
    metallic: f32,
    sun: f32,
    translucency: f32,
) -> vec3f {
    if (translucency <= 0.001 || metallic >= 0.99) {
        return vec3f(0.0);
    }
    let l = lit_payloads[LIT_LIGHTS].v;
    let sun_dir = l[0].xyz;
    let sun_lux = l[1].rgb * l[0].w;
    let tint = base * mix(vec3f(1.0), min(base * 2.4, vec3f(1.35)), 0.45);
    let back_ndotl = clamp(dot(-n, sun_dir) * 0.65 + 0.35, 0.0, 1.0);
    let h_back = normalize(sun_dir + n * 0.35);
    let forward = pow(clamp(dot(v, -h_back), 0.0, 1.0), 4.0);
    let shadow_mix = mix(0.24, 1.0, sun);
    let direct = (back_ndotl * 0.55 + forward * 0.85) * shadow_mix * (sun_lux / LIT_PI);
    let indirect = lit_hemisphere(-n.y) * l[4].w * 0.28;
    return (1.0 - metallic) * translucency * tint * (direct + indirect);
}
