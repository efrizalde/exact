// Opt-in GPU effects for Solids & Models (`Solids::effects()`):
// GPU smooth growth tracks, procedural wind sway, animated surface effects
// (Rainbow, Gold, Shocked), world-space triplanar procedural PBR patterns
// (Stone, Brick, Planks, Shingles, Stucco, Cobble, Grass, animated Water),
// dithered opacity & distance range fading, procedural world-space grid,
// clearcoat, Fresnel rim, linear fog, warm dusk horizon glow, and sunlit sky clouds.

fn fx_tick() -> f32 {
    let k = exact_globals.time;
    return f32(k.x) + f32(k.z) / 256.0;
}

fn fx_seconds() -> f32 {
    let hz = max(lit_payloads[LIT_ATMO].v[2].w, 1.0);
    return fx_tick() / hz;
}

fn fx_elapsed_ticks(start_lo: u32, start_hi: u32) -> f32 {
    let k = exact_globals.time;
    let d_lo = k.x - start_lo;
    let borrow = select(0u, 1u, k.x < start_lo);
    let d_hi = k.y - start_hi - borrow;
    if (d_hi >= 0x80000000u) {
        return 0.0;
    }
    return f32(d_lo) + f32(d_hi) * 4294967296.0 + f32(k.z) / 256.0;
}

fn fx_hash2(p: vec2f) -> f32 {
    let h = dot(p, vec2f(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn fx_hash2v(p: vec2f) -> vec2f {
    return vec2f(
        fx_hash2(p),
        fx_hash2(p + vec2f(41.3, 289.1)),
    );
}

fn fx_noise2(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = fx_hash2(i);
    let b = fx_hash2(i + vec2f(1.0, 0.0));
    let c = fx_hash2(i + vec2f(0.0, 1.0));
    let d = fx_hash2(i + vec2f(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fx_fbm2(p: vec2f) -> f32 {
    var v = 0.0;
    var a = 0.5;
    var q = p;
    for (var i = 0; i < 3; i = i + 1) {
        v += a * fx_noise2(q);
        q = vec2f(q.x * 1.62 - q.y * 1.24, q.x * 1.24 + q.y * 1.62) + vec2f(17.3, 9.7);
        a *= 0.5;
    }
    return v;
}

fn fx_wind_offset(origin: vec3f, local_y: f32, amp: f32) -> vec3f {
    let wind = lit_payloads[LIT_ATMO].v[0];
    if (amp <= 0.0 || wind.z <= 0.0 || local_y <= 0.0) {
        return vec3f(0.0);
    }
    let t = fx_seconds() * max(wind.w, 0.1);
    let phase = t + origin.x * 0.47 + origin.z * 0.63;
    let wave = sin(phase) + 0.35 * sin(phase * 2.31 + 1.17);
    let bend = amp * wind.z * local_y * sqrt(local_y) * wave;
    return vec3f(wind.x * bend, -abs(bend) * 0.12, wind.y * bend);
}

fn fx_solid_world(pose: ExactPose, at: vec3f, payload: u32) -> vec3f {
    let m = lit_payloads[payload].v;
    let world = exact_world(pose, at);
    return world + fx_wind_offset(pose.translation, at.y, m[7].x);
}

fn fx_model_world(pose: ExactPose, at: vec3f, over: u32) -> vec3f {
    var local = at;
    var sway = 0.0;
    if (over != 0u) {
        let o = lit_payloads[over].v;
        let flags = u32(o[3].x);
        if ((flags & 16u) != 0u) {
            let elapsed = fx_elapsed_ticks(bitcast<u32>(o[5].x), bitcast<u32>(o[5].y));
            let dur = max(o[5].z, 1.0);
            let g = clamp(elapsed / dur, 0.0, 1.0);
            local *= mix(o[5].w, o[6].x, g);
        }
        if ((flags & 32u) != 0u) {
            sway = o[4].y;
        }
    }
    return exact_world(pose, local) + fx_wind_offset(pose.translation, local.y, sway);
}

fn fx_model_culled(pose: ExactPose, over: u32) -> bool {
    if (over == 0u) {
        return false;
    }
    let o = lit_payloads[over].v;
    let max_d = o[6].y;
    let min_d = o[6].z;
    if (max_d <= 0.0 && min_d <= 0.0) {
        return false;
    }
    let e = lit_eye();
    if (e.w <= 0.0) {
        return false;
    }
    let dist = distance(pose.translation, e.xyz / e.w);
    if (max_d > 0.0 && dist > max_d) {
        return true;
    }
    if (min_d > 0.0 && dist < min_d * 0.85) {
        return true;
    }
    return false;
}

fn fx_bayer(px: vec2u) -> f32 {
    let x = px.x & 3u;
    let y = px.y & 3u;
    let table = array<f32, 16>(
        0.0625, 0.5625, 0.1875, 0.6875,
        0.8125, 0.3125, 0.9375, 0.4375,
        0.2500, 0.7500, 0.1250, 0.6250,
        1.0000, 0.5000, 0.8750, 0.3750,
    );
    return table[y * 4u + x];
}

fn fx_hsv(h: f32, s: f32, v: f32) -> vec3f {
    let k = fract(vec3f(h) + vec3f(0.0, 2.0 / 3.0, 1.0 / 3.0));
    let p = abs(k * 6.0 - vec3f(3.0)) - vec3f(1.0);
    return v * mix(vec3f(1.0), clamp(p, vec3f(0.0), vec3f(1.0)), s);
}

fn fx_dither_discard(pos_xy: vec2f, world: vec3f, m: array<vec4f, 8>, over: u32) -> bool {
    var opacity = 1.0 + m[7].z;
    if (over != 0u) {
        let o = lit_payloads[over].v;
        let flags = u32(o[3].x);
        if ((flags & 128u) != 0u) {
            opacity = min(opacity, o[3].w);
        }
        let max_d = o[6].y;
        let min_d = o[6].z;
        if (max_d > 0.0 || min_d > 0.0) {
            let e = lit_eye();
            if (e.w > 0.0) {
                let dist = distance(world, e.xyz / e.w);
                if (max_d > 0.0 && dist > max_d * 0.85) {
                    opacity *= clamp((max_d - dist) / max(max_d * 0.15, 0.001), 0.0, 1.0);
                }
                if (min_d > 0.0 && dist < min_d) {
                    opacity *= clamp((dist - min_d * 0.85) / max(min_d * 0.15, 0.001), 0.0, 1.0);
                }
            }
        }
    }
    if (opacity >= 0.999) {
        return false;
    }
    return opacity <= fx_bayer(vec2u(pos_xy));
}

fn fx_grid_factor(world: vec3f, m: array<vec4f, 8>) -> f32 {
    let footprint = fwidth(world.xz);
    if (m[6].x <= 0.0 || m[6].z <= 0.0) {
        return 1.0;
    }
    let cell = m[6].x;
    let width = m[6].y;
    let strength = m[6].z;
    let coord = world.xz / cell;
    let fw = max(footprint / cell, vec2f(1e-4));
    let half_w = 0.5 * (width / cell);
    let g = abs(fract(coord - 0.5) - 0.5);
    let line_xy = vec2f(1.0) - smoothstep(max(half_w - fw, vec2f(0.0)), half_w + fw, g);
    let line = max(line_xy.x, line_xy.y);
    return 1.0 - line * strength;
}

struct FxSurface {
    base: vec3f,
    emissive: vec3f,
    metallic: f32,
    roughness: f32,
    clearcoat: f32,
    normal: vec3f,
    rim: f32,
}

fn fx_eval_surface(
    world: vec3f,
    n_in: vec3f,
    m: array<vec4f, 8>,
    base_in: vec3f,
    emissive_in: vec3f,
    metallic_in: f32,
    rough_in: f32,
    over: u32,
) -> FxSurface {
    var s: FxSurface;
    s.base = base_in * fx_grid_factor(world, m);
    s.emissive = emissive_in;
    s.metallic = metallic_in;
    s.roughness = rough_in;
    s.clearcoat = m[6].w;
    s.normal = n_in;
    let fx_packed = u32(max(m[7].y, 0.0));
    s.rim = m[7].w;
    var mode = fx_packed & 7u;
    let pat = (fx_packed >> 3u) & 15u;
    let pat_scale = max(f32((fx_packed >> 7u) & 127u) * 0.125, 0.125);
    let pat_strength = f32((fx_packed >> 14u) & 31u) / 31.0;
    var strength = 1.0;

    if (pat != 0u && pat_strength > 0.001) {
        let inv_s = 1.0 / pat_scale;
    }

    if (over != 0u) {
        let o = lit_payloads[over].v;
        let flags = u32(o[3].x);
        if ((flags & 256u) != 0u) {
            s.clearcoat = o[3].y;
        }
        if ((flags & 512u) != 0u) {
            s.rim = o[3].z;
        }
        if ((flags & 64u) != 0u && (o[2].w < 0.0 || m[2].w == o[2].w)) {
            mode = u32(o[4].z);
            strength = o[4].w;
        }
    }
    if (mode != 0u && strength > 0.0) {
        let t = fx_seconds();
        let l = lit_payloads[LIT_LIGHTS].v;
        let em_scale = max(l[0].w * 0.10 + l[2].w * 0.25, 0.75);
        if (mode == 1u) {
            let hue = fract(t * 0.42 + dot(world, vec3f(0.22, 0.35, 0.17)));
            let rgb = fx_hsv(hue, 0.85, 1.0);
            let lin = rgb * rgb;
            s.base = mix(s.base, lin, clamp(0.75 * strength, 0.0, 1.0));
            s.roughness = min(s.roughness, 0.28);
            s.clearcoat = max(s.clearcoat, 0.65 * strength);
            s.emissive += lin * (0.45 * em_scale * strength);
        } else if (mode == 2u) {
            let gold = vec3f(1.0, 0.72, 0.14);
            s.base = mix(s.base, gold, clamp(0.72 * strength, 0.0, 1.0));
            s.metallic = max(s.metallic, 0.72 * strength);
            s.roughness = min(s.roughness, 0.24);
            let glint = pow(max(sin(t * 2.8 + world.x * 2.4 + world.y * 3.5 + world.z * 1.9), 0.0), 6.0);
            s.emissive += vec3f(1.0, 0.82, 0.28) * ((0.22 + 0.95 * glint) * em_scale * strength);
        } else if (mode == 3u) {
            let arc = pow(
                max(sin(t * 14.5 + world.y * 9.5) * cos(t * 11.7 + world.x * 7.3 - world.z * 6.1), 0.0),
                3.0,
            );
            let electric = vec3f(0.28, 0.82, 1.0);
            s.base = mix(s.base, electric, clamp(0.48 * strength, 0.0, 1.0));
            s.emissive += mix(electric, vec3f(0.85, 0.96, 1.0), arc) * ((0.35 + 1.15 * arc) * em_scale * strength);
        }
    }
    return s;
}

fn fx_sky_clouds(d: vec3f) -> vec3f {
    let a = lit_payloads[LIT_ATMO].v;
    let coverage = a[4].x;
    if (coverage <= 0.001 || d.y <= 0.008) {
        return vec3f(0.0);
    }
    let softness = max(a[4].y, 0.08);
    let drift = a[4].z;
    let scale = max(a[4].w, 0.05);
    let wind = normalize(vec2f(a[0].x, a[0].y) + vec2f(1e-4, 0.0));
    let uv = d.xz / (d.y + 0.15) * (scale * 1.35) + wind * (fx_seconds() * drift);
    let density = fx_fbm2(uv);
    let thresh = mix(0.66, 0.30, clamp(coverage, 0.0, 1.0));
    let band = max(softness * 0.34, 0.04);
    let cloud = smoothstep(thresh, thresh + band, density);
    let horizon_fade = smoothstep(0.01, 0.11, d.y);
    let mask = cloud * horizon_fade;
    if (mask <= 0.001) {
        return vec3f(0.0);
    }
    let l = lit_payloads[LIT_LIGHTS].v;
    let sun_h = normalize(vec2f(l[0].x, l[0].z) + vec2f(1e-4, 0.0));
    let toward_sun = fx_fbm2(uv + sun_h * 0.18);
    let lit = clamp(0.48 + (density - toward_sun) * 2.2, 0.08, 1.0);
    let forward = pow(max(dot(d, l[0].xyz), 0.0), 5.0);
    let sky_base = lit_sky(d);
    let sky_lum = max(max(l[5].r, l[5].g), max(l[5].b, max(l[4].r, max(l[4].g, l[4].b))));
    let bright = l[1].rgb * (sky_lum * (1.85 + 0.90 * forward));
    let shadow = mix(l[4].rgb, l[5].rgb, 0.45) * 0.72;
    let cloud_col = mix(shadow, bright, lit);
    return (cloud_col - sky_base) * (mask * 0.85);
}

fn fx_clearcoat_and_rim(
    n: vec3f,
    v: vec3f,
    nv: f32,
    sun: f32,
    clearcoat: f32,
    rim_local: f32,
) -> vec3f {
    var extra = vec3f(0.0);
    let l = lit_payloads[LIT_LIGHTS].v;
    if (clearcoat > 0.001) {
        let nl = dot(n, l[0].xyz);
        if (nl > 0.0) {
            let h = normalize(l[0].xyz + v);
            let nh = max(dot(n, h), 0.0);
            let a2 = 0.0064;
            let dd = nh * nh * (a2 - 1.0) + 1.0;
            let dist = a2 / (LIT_PI * dd * dd);
            let k = 1.0 - max(dot(v, h), 0.0);
            let f = 0.04 + 0.96 * k * k * k * k * k;
            extra += l[1].rgb * (l[0].w * sun * nl * dist * 0.25 * f * clearcoat);
        }
        let r = reflect(-v, n);
        let k = 1.0 - nv;
        let f_env = 0.04 + 0.96 * k * k * k * k * k;
        extra += (lit_sky(r) + fx_sky_clouds(r)) * (f_env * l[4].w * 0.45 * clearcoat);
    }
    let a = lit_payloads[LIT_ATMO].v;
    let rim = max(rim_local, a[3].w);
    if (rim > 0.001) {
        let fresnel = pow(1.0 - nv, 3.0);
        let up = 0.3 + 0.7 * max(n.y, 0.0);
        let tint = select(a[3].rgb, vec3f(1.0), dot(a[3].rgb, a[3].rgb) < 1e-4);
        extra += tint * (fresnel * up * rim);
    }
    return extra;
}

fn fx_fog_factor(optical: f32, far: f32) -> f32 {
    let exp_fog = 1.0 - exp(-optical);
    let lf = lit_payloads[LIT_ATMO].v[2];
    if (lf.y > lf.x && lf.z > 0.0) {
        let lin_fog = clamp((far - lf.x) / (lf.y - lf.x), 0.0, 1.0) * lf.z;
        return max(exp_fog, lin_fog);
    }
    return exp_fog;
}

fn fx_sky_dusk(d: vec3f) -> vec3f {
    let a = lit_payloads[LIT_ATMO].v;
    if (a[1].w <= 0.001) {
        return vec3f(0.0);
    }
    let l = lit_payloads[LIT_LIGHTS].v;
    let band = exp(-abs(d.y) * 7.5);
    let sun_h = normalize(vec3f(l[0].x, 0.0, l[0].z) + vec3f(1e-5, 0.0, 0.0));
    let dir_h = normalize(vec3f(d.x, 0.0, d.z) + vec3f(1e-5, 0.0, 0.0));
    let align = pow(max(dot(dir_h, sun_h), 0.0), 2.5);
    return a[1].rgb * (a[1].w * band * (0.28 + 0.72 * align));
}
