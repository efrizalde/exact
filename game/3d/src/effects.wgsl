// Opt-in GPU effects for Solids & Models (`Solids::effects()`):
// GPU smooth growth tracks, procedural wind sway, animated surface effects
// (Rainbow, Gold, Shocked), world-space triplanar procedural PBR patterns
// (Stone, Brick, Planks, Shingles, Stucco, Cobble, Grass, animated Water),
// distance culling, procedural world-space grid,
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

fn fx_hsv(h: f32, s: f32, v: f32) -> vec3f {
    let k = fract(vec3f(h) + vec3f(0.0, 2.0 / 3.0, 1.0 / 3.0));
    let p = abs(k * 6.0 - vec3f(3.0)) - vec3f(1.0);
    return v * mix(vec3f(1.0), clamp(p, vec3f(0.0), vec3f(1.0)), s);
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

struct FxPatternSample {
    albedo: vec3f,
    rough_delta: f32,
    grad: vec2f,
}

// Evaluates a single 2D procedural PBR pattern plane.
// pat: 1=Stone, 2=Brick, 3=Planks, 4=Shingles, 5=Stucco, 6=Cobble, 7=Grass.
fn fx_pattern_2d(pat: u32, uv: vec2f) -> FxPatternSample {
    var out: FxPatternSample;
    out.albedo = vec3f(1.0);
    out.rough_delta = 0.0;
    out.grad = vec2f(0.0);

    if (pat == 1u) {
        // Coursed cut stone blocks with mortar bevels and subtle tonal variation.
        let p = vec2f(uv.x * 0.95, uv.y * 1.9);
        let row = floor(p.y);
        let stagger = fract(row * 0.5) * 0.5 + fx_hash2(vec2f(row, 13.7)) * 0.28;
        let q = vec2f(p.x + stagger, p.y);
        let cell = floor(q);
        let f = fract(q);
        let h = fx_hash2(cell);
        let grain = fx_noise2(uv * 7.5) - 0.5;
        let edge_x = min(f.x, 1.0 - f.x);
        let edge_y = min(f.y, 1.0 - f.y);
        let mortar = 1.0 - smoothstep(0.025, 0.065, min(edge_x * 1.6, edge_y));
        let bx = (smoothstep(0.09, 0.025, f.x) - smoothstep(0.91, 0.975, f.x)) * 0.55;
        let by = (smoothstep(0.11, 0.03, f.y) - smoothstep(0.89, 0.97, f.y)) * 0.70;
        let tint = vec3f(0.92 + h * 0.16, 0.91 + h * 0.14, 0.89 + (1.0 - h) * 0.14) + vec3f(grain * 0.09);
        out.albedo = mix(tint, vec3f(0.62, 0.60, 0.56), mortar * 0.72);
        out.rough_delta = mortar * 0.14 + (h - 0.5) * 0.08;
        out.grad = vec2f(bx, by);
    } else if (pat == 2u) {
        // Running-bond brickwork with warm kiln variation and recessed pale mortar.
        let p = vec2f(uv.x * 1.45, uv.y * 3.8);
        let row = floor(p.y);
        let q = vec2f(p.x + fract(row * 0.5) * 0.5, p.y);
        let cell = floor(q);
        let f = fract(q);
        let h = fx_hash2(cell);
        let edge_x = min(f.x, 1.0 - f.x) * 2.4;
        let edge_y = min(f.y, 1.0 - f.y);
        let mortar = 1.0 - smoothstep(0.05, 0.10, min(edge_x, edge_y));
        let bx = (smoothstep(0.10, 0.03, f.x) - smoothstep(0.90, 0.97, f.x)) * 0.6;
        let by = (smoothstep(0.16, 0.05, f.y) - smoothstep(0.84, 0.95, f.y)) * 0.8;
        let brick_var = vec3f(0.86 + h * 0.26, 0.84 + h * 0.22, 0.82 + h * 0.18);
        let grain = (fx_noise2(uv * 11.0) - 0.5) * 0.10;
        out.albedo = mix(brick_var + vec3f(grain), vec3f(0.80, 0.78, 0.73), mortar * 0.78);
        out.rough_delta = mortar * 0.18 + (0.5 - h) * 0.08;
        out.grad = vec2f(bx, by);
    } else if (pat == 3u) {
        // Timber planks with wood grain streaks and board seams.
        let p = vec2f(uv.x * 0.65, uv.y * 3.4);
        let row = floor(p.y);
        let q = vec2f(p.x + fx_hash2(vec2f(row, 3.1)) * 3.7, p.y);
        let cell = floor(q);
        let f = fract(q);
        let h = fx_hash2(cell);
        let grain = fx_noise2(vec2f(uv.x * 1.8 + h * 11.0, uv.y * 22.0));
        let seam = 1.0 - smoothstep(0.02, 0.06, min(min(f.y, 1.0 - f.y), min(f.x, 1.0 - f.x) * 4.0));
        let by = (smoothstep(0.09, 0.02, f.y) - smoothstep(0.91, 0.98, f.y)) * 0.65;
        let wood = vec3f(0.84 + h * 0.24, 0.82 + h * 0.22, 0.78 + h * 0.20) * (0.88 + grain * 0.24);
        out.albedo = mix(wood, vec3f(0.36, 0.32, 0.28), seam * 0.75);
        out.rough_delta = seam * 0.16 + (grain - 0.5) * 0.10;
        out.grad = vec2f((grain - 0.5) * 0.14, by);
    } else if (pat == 4u) {
        // Overlapping roof shingles with horizontal overlap shadows and step normals.
        let p = vec2f(uv.x * 2.2, uv.y * 2.8);
        let row = floor(p.y);
        let q = vec2f(p.x + fract(row * 0.5) * 0.5, p.y);
        let cell = floor(q);
        let f = fract(q);
        let h = fx_hash2(cell);
        let under = 1.0 - smoothstep(0.0, 0.18, f.y);
        let split = 1.0 - smoothstep(0.02, 0.065, min(f.x, 1.0 - f.x));
        let tile = vec3f(0.86 + h * 0.24, 0.85 + h * 0.20, 0.84 + h * 0.18);
        let shade = (1.0 - under * 0.34) * (1.0 - split * 0.36);
        let by = -0.35 - under * 0.55;
        let bx = (smoothstep(0.08, 0.02, f.x) - smoothstep(0.92, 0.98, f.x)) * 0.45;
        out.albedo = tile * shade;
        out.rough_delta = under * 0.12 + (h - 0.5) * 0.08;
        out.grad = vec2f(bx, by);
    } else if (pat == 5u) {
        // Organic troweled plaster / stucco micro-variation and bump.
        let n0 = fx_fbm2(uv * 2.4);
        let n1 = fx_noise2(uv * 11.5);
        let gx = fx_noise2(uv * 11.5 + vec2f(0.12, 0.0)) - n1;
        let gy = fx_noise2(uv * 11.5 + vec2f(0.0, 0.12)) - n1;
        let mottle = 0.91 + n0 * 0.16 + (n1 - 0.5) * 0.06;
        out.albedo = vec3f(mottle, mottle * (0.98 + n0 * 0.03), mottle * (0.96 + (1.0 - n0) * 0.05));
        out.rough_delta = (n0 - 0.5) * 0.12;
        out.grad = vec2f(gx, gy) * 1.4;
    } else if (pat == 6u) {
        // Voronoi cobblestone pavers with earthy mortar crevices and domed normals.
        let p = uv * 2.4;
        let ip = floor(p);
        let fp = fract(p);
        var d1 = 8.0;
        var d2 = 8.0;
        var nearest_v = vec2f(0.0);
        var nearest_id = vec2f(0.0);
        for (var j = -1; j <= 1; j = j + 1) {
            for (var i = -1; i <= 1; i = i + 1) {
                let off = vec2f(f32(i), f32(j));
                let id = ip + off;
                let jitter = fx_hash2v(id) * 0.72 + 0.14;
                let diff = off + jitter - fp;
                let dist = length(diff);
                if (dist < d1) {
                    d2 = d1;
                    d1 = dist;
                    nearest_v = diff;
                    nearest_id = id;
                } else if (dist < d2) {
                    d2 = dist;
                }
            }
        }
        let edge = d2 - d1;
        let mortar = 1.0 - smoothstep(0.06, 0.15, edge);
        let h = fx_hash2(nearest_id);
        let pebble = vec3f(0.84 + h * 0.28, 0.83 + h * 0.25, 0.80 + (1.0 - h) * 0.24);
        out.albedo = mix(pebble, vec3f(0.48, 0.45, 0.40), mortar * 0.80);
        out.rough_delta = mortar * 0.20 + (h - 0.5) * 0.10;
        out.grad = nearest_v * (1.0 - mortar) * 0.95;
    } else if (pat == 7u) {
        // Painterly meadow turf: broad moisture patches + crisp directional blade grain.
        let patch_n = fx_fbm2(uv * 0.28);
        let med_n = fx_noise2(uv * 1.6);
        let blade = fx_noise2(vec2f(uv.x * 7.5 + med_n * 0.8, uv.y * 16.0));
        let warm = vec3f(1.12, 1.06, 0.84);
        let cool = vec3f(0.84, 0.98, 0.90);
        let tint = mix(cool, warm, patch_n) * (0.86 + blade * 0.26);
        let gx = fx_noise2(vec2f(uv.x * 7.5 + 0.15, uv.y * 16.0)) - blade;
        let gy = fx_noise2(vec2f(uv.x * 7.5, uv.y * 16.0 + 0.15)) - blade;
        out.albedo = tint;
        out.rough_delta = (0.5 - patch_n) * 0.10;
        out.grad = vec2f(gx, gy) * 0.85;
    }
    return out;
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
        } else {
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
